//! User-installed asset-pack extensions for the Extension Hub.
//!
//! Official/native packs (Camera, Mobile Casting, MediaSDK plug-ins) are
//! installed by `engine_updater` from TikTok's CDN. This module is the
//! mechanism for everything that has no verified official source: the user
//! installs a `.zip` asset pack (overlays, backgrounds, sounds, filters,
//! HTML widgets, ...) from a local file or from an HTTPS URL they paste
//! themselves. Nothing is downloaded from a URL the app invented.
//!
//! Safety model (fail-closed, basic verification):
//! - Archive size is capped while reading/downloading (128 MiB, matching
//!   `zip_extract`), entry count / uncompressed size / CRC32 / symlink /
//!   path-traversal checks all come from `zip_extract::extract_safe_zip_*`.
//! - Native executables and scripts that Windows would run directly
//!   (`.exe`, `.dll`, `.bat`, `.cmd`, `.ps1`, `.vbs`, `.js` is allowed for
//!   HTML overlays but `.jse`/`.wsf`/`.hta`/`.msi`/`.scr`/`.com` are not)
//!   are rejected: user packs are assets, never native code. Native plug-ins
//!   only ever come from the signed official packs.
//! - Extraction happens in a staging directory and is published by rename,
//!   so a failed install never leaves a half-installed extension.
//! - Installed state is recorded in `<userdata>/extensions/installed.json`;
//!   pack files live in `<userdata>/extensions/<id>/` and can be removed
//!   from the Extension Hub.
//!
//! A pack may ship an `extension.json` at its root:
//! `{"id":"my-pack","name":"My Pack","version":"1.0","description":"...","kind":"overlay"}`
//! Without one, the id/name are derived from the file or URL name.
//!
//! Universal plug-in host (v1.6.19): the app recognises ANY DWDA plug-in
//! kind, including kinds invented after this build shipped, so a new
//! plug-in never needs an app update. Behaviour is declarative, driven
//! by the manifest, not by a hard-coded kind list:
//! `{"kind":"<anything>","capabilities":["overlay","panel","sound",
//! "trigger:gift","trigger:chat",...],"entry":"index.html",
//! "panel":"panel.html","sounds":"sounds.json","width":720,"height":1280,
//! "triggers":[{"event":"gift","gift":"Rose","min_coins":1,"sound":"ding"}]}`
//! - `overlay`: `entry` page is offered in Sources and served to its
//!   Browser layer by the local plug-in endpoint (live events over SSE).
//! - `panel`: `panel` page (default: `entry`) opens as the plug-in's own
//!   HTML panel from the Plugins dock, same event stream + bridge.
//! - `sound`: `sounds.json` effects join the Soundboard dock.
//! - `trigger:<event>`: declarative `triggers` fire on live events
//!   (gift/chat/follow/share/join/like/subscribe/repost) and play the
//!   named sound effect from the same pack.
//! A plug-in may also declare its own Properties schema:
//! `"properties":[{"key":"judul","label":"Judul","type":"text",
//! "default":"Halo"},{"key":"volume","label":"Volume","type":"number",
//! "default":80,"min":0,"max":100},{"key":"aktif","label":"Aktif",
//! "type":"boolean","default":true},{"key":"gaya","label":"Gaya",
//! "type":"select","default":"neon","options":["neon","gold"]}]`
//! (`settings` is accepted as an alias). The host renders those fields
//! generically in the plug-in's own Properties popup and stores the
//! values in the profile; old plug-ins without a schema keep working
//! and simply get an info-only Properties popup.
//! A plug-in may also declare right-click menu items for its layers:
//! `"context_menu":[{"id":"pengaturan","label":"Pengaturan",
//! "action":"properties"},{"id":"tes","label":"Tes Overlay",
//! "action":"test_overlay"}]`. Host actions: properties,
//! plugin_properties, test_overlay, filters, duplicate,
//! toggle_visible, toggle_lock, move_up, move_down, remove, plus
//! declarative `set:<key>=<value>` which stores a Properties value.
//! Unknown actions are dropped at install, never executed.
//! Unknown kinds/capabilities are kept, shown in the hub/dock, and any
//! declared capability above still works. Old packs keep working:
//! capabilities are inferred from kind + files when not declared
//! (overlay pack -> overlay+panel, soundboard -> sound+trigger:gift,
//! any pack with an entry page -> overlay+panel). The Extension Hub
//! catalog accepts every kind the same way; plug-ins never ship their
//! own installer and native code stays rejected.

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_EXTENSION_ZIP_BYTES: usize = 128 * 1024 * 1024;

const BLOCKED_EXTENSIONS: &[&str] = &[
    "exe", "dll", "com", "scr", "msi", "bat", "cmd", "ps1", "vbs", "jse", "wsf", "wsh", "hta",
    "jar", "sys", "cpl", "ocx", "reg", "lnk", "url",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledExtension {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub kind: String,
    /// Overlay plug-ins: relative `.html` entry path inside the pack
    /// (empty for plain asset packs). Recorded at install time so the
    /// Sources menu never has to re-read pack manifests.
    #[serde(default)]
    pub entry: String,
    /// Overlay plug-ins: preferred layer width in pixels (0 = unset).
    #[serde(default)]
    pub width: u32,
    /// Overlay plug-ins: preferred layer height in pixels (0 = unset).
    #[serde(default)]
    pub height: u32,
    /// Declarative capabilities (declared or inferred at install):
    /// "overlay", "panel", "sound", "trigger:gift", ... Unknown values
    /// are preserved so future plug-ins show up without an app update.
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// Generic HTML panel page (relative .html), empty when none.
    #[serde(default)]
    pub panel: String,
    /// Declarative live-event triggers declared by the manifest.
    #[serde(default)]
    pub triggers: Vec<PluginTrigger>,
    /// Properties schema declared by the manifest (`properties` /
    /// `settings`), rendered generically by the host. Empty for old
    /// plug-ins: their Properties popup is info-only.
    #[serde(default)]
    pub properties: Vec<PluginProperty>,
    /// Right-click menu items declared by the manifest
    /// (`context_menu`), shown by the host on this plug-in's layers.
    #[serde(default)]
    pub context_menu: Vec<PluginMenuItem>,
    /// `file:<file name>` or the exact HTTPS URL the user pasted.
    pub source: String,
    pub installed_unix: u64,
    pub file_count: usize,
    pub total_bytes: u64,
    /// MD5 fingerprint of the installed `.zip` (identification, not a
    /// trust check; the source is whatever the user chose).
    pub zip_md5: String,
    /// False when the registry entry exists but the folder was deleted
    /// outside the app.
    #[serde(skip)]
    pub present: bool,
}

/// One field of a plug-in's own Properties schema, declared in
/// `extension.json` (`properties`, alias `settings`) or the catalog.
/// The host renders it generically (text / number / boolean / select)
/// in that plug-in's Properties popup; values persist in the profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginProperty {
    pub key: String,
    #[serde(default)]
    pub label: String,
    /// "text" | "number" | "boolean" | "select" (aliases string/bool/
    /// enum are normalised at install/catalog parse).
    #[serde(default = "default_property_kind", rename = "type", alias = "kind")]
    pub kind: String,
    #[serde(default)]
    pub default: serde_json::Value,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub help: String,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
}

fn default_property_kind() -> String {
    "text".to_string()
}

/// Sanitises a declared Properties schema: safe unique keys, known
/// field types only, capped counts/lengths. Bad fields are dropped,
/// never fatal — an old or sloppy manifest still installs.
pub fn sanitize_plugin_properties(raw: &[PluginProperty]) -> Vec<PluginProperty> {
    let mut out: Vec<PluginProperty> = Vec::new();
    for field in raw.iter().take(32) {
        let Some(key) = sanitize_capability(&field.key) else {
            continue;
        };
        if out.iter().any(|f: &PluginProperty| f.key == key) {
            continue;
        }
        let kind = match field.kind.trim().to_ascii_lowercase().as_str() {
            "text" | "string" => "text",
            "number" | "float" | "int" | "integer" => "number",
            "boolean" | "bool" | "checkbox" | "toggle" => "boolean",
            "select" | "enum" | "dropdown" => "select",
            _ => continue,
        };
        let options: Vec<String> = field
            .options
            .iter()
            .map(|o| o.trim().chars().take(64).collect::<String>())
            .filter(|o| !o.is_empty())
            .take(32)
            .collect();
        if kind == "select" && options.is_empty() {
            continue;
        }
        let label = field.label.trim().chars().take(80).collect::<String>();
        out.push(PluginProperty {
            label: if label.is_empty() { key.clone() } else { label },
            key,
            kind: kind.to_string(),
            default: field.default.clone(),
            options,
            help: field.help.trim().chars().take(200).collect(),
            min: field.min.filter(|v| v.is_finite()),
            max: field.max.filter(|v| v.is_finite()),
        });
    }
    out
}

/// One right-click menu item declared by a plug-in manifest
/// (`context_menu`). `action` is a host action name or a declarative
/// `set:<key>=<value>`; anything else is dropped by the sanitiser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginMenuItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub action: String,
}

pub const PLUGIN_MENU_ACTIONS: &[&str] = &[
    "properties",
    "plugin_properties",
    "test_overlay",
    "filters",
    "duplicate",
    "toggle_visible",
    "toggle_lock",
    "move_up",
    "move_down",
    "remove",
];

/// Sanitises declared context-menu items: known host actions (or a
/// safe `set:key=value`) only, capped count/labels, unique ids.
pub fn sanitize_plugin_menu(raw: &[PluginMenuItem]) -> Vec<PluginMenuItem> {
    let mut out: Vec<PluginMenuItem> = Vec::new();
    for item in raw.iter().take(16) {
        let label = item.label.trim().chars().take(64).collect::<String>();
        let action = item.action.trim().to_string();
        let action_ok = PLUGIN_MENU_ACTIONS.contains(&action.as_str())
            || action
                .strip_prefix("set:")
                .and_then(|rest| rest.split_once('='))
                .is_some_and(|(key, value)| {
                    sanitize_capability(key).is_some()
                        && !value.is_empty()
                        && value.len() <= 128
                        && !value.chars().any(|c| c.is_control())
                });
        if label.is_empty() || !action_ok {
            continue;
        }
        let id = sanitize_capability(&item.id)
            .unwrap_or_else(|| format!("item-{}", out.len() + 1));
        if out.iter().any(|i: &PluginMenuItem| i.id == id) {
            continue;
        }
        out.push(PluginMenuItem { id, label, action });
    }
    out
}

/// One declarative trigger from a plug-in manifest: when a live event
/// matches, the host plays `sound` (an effect id from the pack's
/// sounds.json, or a relative audio file inside the pack).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginTrigger {
    /// gift | chat | follow | share | join | like | subscribe | repost | *
    pub event: String,
    /// Gift name filter (empty = any gift).
    #[serde(default)]
    pub gift: String,
    #[serde(default)]
    pub min_coins: u64,
    /// Sound effect id / relative audio file to play (empty = none).
    #[serde(default)]
    pub sound: String,
}

impl InstalledExtension {
    pub fn has_capability(&self, cap: &str) -> bool {
        self.capabilities
            .iter()
            .any(|c| c.eq_ignore_ascii_case(cap))
    }
    /// Usable as a scene source layer (any kind with an entry page).
    pub fn is_source_plugin(&self) -> bool {
        self.present && !self.entry.is_empty() && self.has_capability("overlay")
    }
    /// Has a generic HTML panel (explicit panel or the entry page).
    pub fn panel_page(&self) -> &str {
        if !self.panel.is_empty() {
            &self.panel
        } else {
            &self.entry
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Registry {
    #[serde(default)]
    extensions: Vec<InstalledExtension>,
}

pub fn extensions_dir(userdata: &Path) -> PathBuf {
    userdata.join("extensions")
}

fn registry_path(userdata: &Path) -> PathBuf {
    extensions_dir(userdata).join("installed.json")
}

fn load_registry(userdata: &Path) -> Registry {
    std::fs::read(registry_path(userdata))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_registry(userdata: &Path, registry: &Registry) -> Result<(), String> {
    let dir = extensions_dir(userdata);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Creating {}: {e}", dir.display()))?;
    let tmp = dir.join(format!(
        ".installed-{}-{}.tmp",
        std::process::id(),
        now_unix()
    ));
    let data = serde_json::to_vec_pretty(registry).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, data).map_err(|e| format!("Writing extension registry: {e}"))?;
    std::fs::rename(&tmp, registry_path(userdata)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Saving extension registry: {e}")
    })
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn list_installed_extensions(userdata: &Path) -> Vec<InstalledExtension> {
    let mut registry = load_registry(userdata);
    for ext in &mut registry.extensions {
        let dir = extensions_dir(userdata).join(&ext.id);
        ext.present = dir.is_dir();
        // Registry entries written before the universal host have no
        // capabilities: infer them from kind + shipped files so old
        // installs are recognised exactly like new ones.
        if ext.capabilities.is_empty() && ext.present {
            let mut caps: Vec<String> = Vec::new();
            if !ext.entry.is_empty() || dir.join("index.html").is_file() {
                if ext.entry.is_empty() {
                    ext.entry = "index.html".to_string();
                }
                caps.push("overlay".into());
                caps.push("panel".into());
            }
            if dir.join("sounds.json").is_file()
                || ext.kind.eq_ignore_ascii_case("soundboard")
            {
                caps.push("sound".into());
                caps.push("trigger:gift".into());
            }
            caps.sort();
            caps.dedup();
            ext.capabilities = caps;
        }
        // Registry entries written before plug-in Properties have no
        // schema recorded: backfill it from the pack manifest on disk
        // so an already-installed plug-in gains its Properties fields
        // without a reinstall.
        if (ext.properties.is_empty() || ext.context_menu.is_empty()) && ext.present {
            if let Ok(raw) = std::fs::read(dir.join("extension.json")) {
                if let Ok(manifest) = serde_json::from_slice::<PackManifest>(&raw) {
                    if ext.properties.is_empty() {
                        ext.properties =
                            sanitize_plugin_properties(&manifest.properties);
                    }
                    if ext.context_menu.is_empty() {
                        ext.context_menu =
                            sanitize_plugin_menu(&manifest.context_menu);
                    }
                    if !ext.properties.is_empty()
                        && !ext.has_capability("properties")
                    {
                        ext.capabilities.push("properties".into());
                    }
                    if !ext.context_menu.is_empty()
                        && !ext.has_capability("context_menu")
                    {
                        ext.capabilities.push("context_menu".into());
                    }
                }
            }
        }
    }
    registry.extensions
}

/// Extension ids are folder names: lowercase `[a-z0-9-_]{1,64}`, never a
/// path, never a reserved staging/registry name.
pub fn sanitize_extension_id(raw: &str) -> Option<String> {
    let id: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let id = id.trim_matches('-').to_string();
    if id.is_empty() || id.len() > 64 || id == "installed" || id.starts_with('.') {
        None
    } else {
        Some(id)
    }
}

#[derive(Debug, Default, Deserialize)]
struct PackManifest {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    kind: String,
    /// Overlay plug-ins: relative `.html` entry path inside the pack.
    #[serde(default)]
    entry: String,
    /// Overlay plug-ins: preferred layer width in pixels.
    #[serde(default)]
    width: u32,
    /// Overlay plug-ins: preferred layer height in pixels.
    #[serde(default)]
    height: u32,
    #[serde(default)]
    capabilities: Vec<String>,
    #[serde(default)]
    panel: String,
    #[serde(default)]
    sounds: String,
    #[serde(default)]
    triggers: Vec<PluginTrigger>,
    #[serde(default, alias = "settings")]
    properties: Vec<PluginProperty>,
    #[serde(default)]
    context_menu: Vec<PluginMenuItem>,
}

/// Default overlay layer size when a plug-in manifest omits width/height.
pub const DEFAULT_OVERLAY_WIDTH: u32 = 800;
pub const DEFAULT_OVERLAY_HEIGHT: u32 = 600;

/// Validates an overlay entry path from a pack manifest: a relative
/// `.html`/`.htm` path with plain components only — never absolute, never
/// `..`, never a drive/UNC/backslash path — so it can be joined under the
/// installed pack folder and embedded in the local overlay URL safely.
/// Returns the normalized `/`-separated path.
pub fn validate_overlay_entry(raw: &str) -> Result<String, String> {
    let entry = raw.trim().replace('\\', "/");
    let lower = entry.to_ascii_lowercase();
    if entry.is_empty()
        || entry.len() > 256
        || entry.starts_with('/')
        || entry.contains(':')
        || entry
            .chars()
            .any(|c| c.is_control() || c == '?' || c == '#')
        || !(lower.ends_with(".html") || lower.ends_with(".htm"))
    {
        return Err(format!(
            "Overlay plug-in entry '{raw}' must be a relative .html path inside the pack."
        ));
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in entry.split('/') {
        if part.is_empty()
            || part == "."
            || part == ".."
            || part.ends_with('.')
            || part.ends_with(' ')
        {
            return Err(format!(
                "Overlay plug-in entry '{raw}' contains an unsafe path component."
            ));
        }
        parts.push(part);
    }
    Ok(parts.join("/"))
}

/// Normalises one capability/kind token: lowercase `[a-z0-9:_-]{1,48}`.
pub fn sanitize_capability(raw: &str) -> Option<String> {
    let cap = raw.trim().to_ascii_lowercase();
    if cap.is_empty()
        || cap.len() > 48
        || !cap
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | '_'))
    {
        None
    } else {
        Some(cap)
    }
}

const TRIGGER_EVENTS: &[&str] = &[
    "gift", "chat", "follow", "share", "join", "like", "subscribe", "repost", "*",
];

struct PluginFields {
    entry: String,
    width: u32,
    height: u32,
    capabilities: Vec<String>,
    panel: String,
    triggers: Vec<PluginTrigger>,
    properties: Vec<PluginProperty>,
    context_menu: Vec<PluginMenuItem>,
}

/// Resolves the declarative plug-in fields recorded for an installed
/// pack, for ANY kind. A declared entry/panel/sounds file must exist
/// and be a safe relative path (a broken plug-in never half-installs);
/// capabilities are declared or inferred from kind + files so old
/// overlay/soundboard packs and future kinds all just work.
fn resolve_plugin_fields(manifest: &PackManifest, root: &Path) -> Result<PluginFields, String> {
    let kind = manifest.kind.trim().to_ascii_lowercase();
    let mut caps: Vec<String> = manifest
        .capabilities
        .iter()
        .filter_map(|c| sanitize_capability(c))
        .collect();
    let mut add_cap = |caps: &mut Vec<String>, cap: &str| {
        if !caps.iter().any(|c| c == cap) {
            caps.push(cap.to_string());
        }
    };
    // Entry page: declared (validated + must exist) or index.html.
    let entry = if manifest.entry.trim().is_empty() {
        if root.join("index.html").is_file() {
            "index.html".to_string()
        } else {
            String::new()
        }
    } else {
        let entry = validate_overlay_entry(&manifest.entry)?;
        if !root.join(&entry).is_file() {
            return Err(format!("Plugin entry '{entry}' is missing from the pack."));
        }
        entry
    };
    // Panel page: declared (validated + must exist) or none.
    let panel = if manifest.panel.trim().is_empty() {
        String::new()
    } else {
        let panel = validate_overlay_entry(&manifest.panel)?;
        if !root.join(&panel).is_file() {
            return Err(format!("Plugin panel '{panel}' is missing from the pack."));
        }
        panel
    };
    // Sounds manifest: declared name or the conventional sounds.json.
    let sounds_name = if manifest.sounds.trim().is_empty() {
        "sounds.json".to_string()
    } else {
        manifest.sounds.trim().replace('\\', "/")
    };
    let has_sounds = !sounds_name.contains("..")
        && !sounds_name.starts_with('/')
        && root.join(&sounds_name).is_file();
    if !manifest.sounds.trim().is_empty() && !has_sounds {
        return Err(format!(
            "Plugin sounds file '{sounds_name}' is missing from the pack."
        ));
    }
    // Inference for packs that declare no capabilities (old packs and
    // simple future ones): behaviour follows the files they ship.
    if !entry.is_empty() {
        add_cap(&mut caps, "overlay");
        add_cap(&mut caps, "panel");
    }
    if !panel.is_empty() {
        add_cap(&mut caps, "panel");
    }
    if has_sounds {
        add_cap(&mut caps, "sound");
    }
    if kind == "soundboard" {
        add_cap(&mut caps, "sound");
        add_cap(&mut caps, "trigger:gift");
    }
    if kind == "overlay" && entry.is_empty() {
        // Old overlay asset pack without a page: installs as before,
        // just no source/panel capability.
        caps.retain(|c| c != "overlay" && c != "panel");
    }
    // Triggers: whitelist events, cap count, sound must be a plain
    // effect id or a safe relative audio file inside the pack.
    let mut triggers: Vec<PluginTrigger> = Vec::new();
    for t in manifest.triggers.iter().take(64) {
        let event = t.event.trim().to_ascii_lowercase();
        if !TRIGGER_EVENTS.contains(&event.as_str()) {
            continue;
        }
        let sound = t.sound.trim().replace('\\', "/");
        if sound.contains("..") || sound.starts_with('/') || sound.contains(':') {
            continue;
        }
        add_cap(&mut caps, &format!("trigger:{event}"));
        triggers.push(PluginTrigger {
            event,
            gift: t.gift.trim().chars().take(64).collect(),
            min_coins: t.min_coins,
            sound,
        });
    }
    let properties = sanitize_plugin_properties(&manifest.properties);
    if !properties.is_empty() {
        add_cap(&mut caps, "properties");
    }
    let context_menu = sanitize_plugin_menu(&manifest.context_menu);
    if !context_menu.is_empty() {
        add_cap(&mut caps, "context_menu");
    }
    caps.sort();
    caps.dedup();
    let (width, height) = if entry.is_empty() {
        (0, 0)
    } else {
        (
            if manifest.width == 0 {
                DEFAULT_OVERLAY_WIDTH
            } else {
                manifest.width.clamp(16, 3840)
            },
            if manifest.height == 0 {
                DEFAULT_OVERLAY_HEIGHT
            } else {
                manifest.height.clamp(16, 3840)
            },
        )
    };
    Ok(PluginFields {
        entry,
        width,
        height,
        capabilities: caps,
        panel,
        triggers,
        properties,
        context_menu,
    })
}

fn check_no_blocked_files(files: &[PathBuf], root: &Path) -> Result<(), String> {
    for file in files {
        // Win32 strips trailing dots/spaces: "payload.exe." lands as
        // payload.exe, so reject any such component outright.
        if file.components().any(|c| {
            c.as_os_str()
                .to_str()
                .is_some_and(|s| s.ends_with('.') || s.ends_with(' '))
        }) {
            let rel = file.strip_prefix(root).unwrap_or(file).display();
            return Err(format!(
                "Extension pack entry '{rel}' ends with a dot or space and was rejected."
            ));
        }
        let ext = file
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if BLOCKED_EXTENSIONS.contains(&ext.as_str()) {
            let rel = file.strip_prefix(root).unwrap_or(file).display();
            return Err(format!(
                "Extension packs are asset packs only; '{rel}' is a native executable/script \
                 and was rejected. Native plug-ins install from the official packs above."
            ));
        }
    }
    Ok(())
}

fn install_zip_bytes(
    userdata: &Path,
    bytes: &[u8],
    source: &str,
    fallback_name: &str,
) -> Result<InstalledExtension, String> {
    if bytes.len() > MAX_EXTENSION_ZIP_BYTES {
        return Err(format!(
            "Extension zip exceeds {} MB safety limit",
            MAX_EXTENSION_ZIP_BYTES / (1024 * 1024)
        ));
    }
    if !bytes.starts_with(b"PK\x03\x04") {
        return Err("That file is not a .zip extension pack".into());
    }
    let dir = extensions_dir(userdata);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Creating {}: {e}", dir.display()))?;
    let stage = dir.join(format!(".staging-{}-{}", std::process::id(), now_unix()));
    let _ = std::fs::remove_dir_all(&stage);
    let extracted =
        crate::zip_extract::extract_safe_zip_bytes_to_dir(bytes, &stage).map_err(|e| {
            let _ = std::fs::remove_dir_all(&stage);
            e
        })?;
    let result = (|| {
        if extracted.is_empty() {
            return Err("Extension zip contains no files".into());
        }
        check_no_blocked_files(&extracted, &stage)?;
        // A single top-level folder wrapping everything is unwrapped so the
        // pack root (and its extension.json) sits at extensions/<id>/.
        let root = unwrap_single_folder(&stage);
        let manifest: PackManifest = std::fs::read(root.join("extension.json"))
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        let id = sanitize_extension_id(&manifest.id)
            .or_else(|| sanitize_extension_id(fallback_name))
            .ok_or("Could not derive an extension id from the pack name")?;
        let name = if manifest.name.trim().is_empty() {
            fallback_name.trim().to_string()
        } else {
            manifest.name.trim().to_string()
        };
        let fields = resolve_plugin_fields(&manifest, &root)?;
        let total_bytes: u64 = extracted
            .iter()
            .filter_map(|f| std::fs::metadata(f).ok())
            .map(|m| m.len())
            .sum();
        let dest = dir.join(&id);
        publish_dir(&root, &dest)?;
        let installed = InstalledExtension {
            id,
            name,
            version: manifest.version.trim().to_string(),
            description: manifest.description.trim().to_string(),
            kind: manifest.kind.trim().to_string(),
            entry: fields.entry,
            width: fields.width,
            height: fields.height,
            capabilities: fields.capabilities,
            panel: fields.panel,
            triggers: fields.triggers,
            properties: fields.properties,
            context_menu: fields.context_menu,
            source: source.to_string(),
            installed_unix: now_unix(),
            file_count: extracted.len(),
            total_bytes,
            zip_md5: format!("{:x}", Md5::digest(bytes)),
            present: true,
        };
        let mut registry = load_registry(userdata);
        registry.extensions.retain(|e| e.id != installed.id);
        registry.extensions.push(installed.clone());
        registry.extensions.sort_by(|a, b| a.name.cmp(&b.name));
        save_registry(userdata, &registry)?;
        Ok(installed)
    })();
    let _ = std::fs::remove_dir_all(&stage);
    result
}

fn unwrap_single_folder(stage: &Path) -> PathBuf {
    if stage.join("extension.json").is_file() {
        return stage.to_path_buf();
    }
    let Ok(mut entries) = std::fs::read_dir(stage) else {
        return stage.to_path_buf();
    };
    let first = entries.next();
    if entries.next().is_some() {
        return stage.to_path_buf();
    }
    match first {
        Some(Ok(entry)) if entry.path().is_dir() => entry.path(),
        _ => stage.to_path_buf(),
    }
}

/// Publishes the staged pack directory as `dest`, replacing any previous
/// install of the same id (reinstall = update). Rolls back on failure.
fn publish_dir(staged_root: &Path, dest: &Path) -> Result<(), String> {
    let backup = dest.with_extension(format!("old-{}-{}", std::process::id(), now_unix()));
    let had_previous = dest.exists();
    if had_previous {
        std::fs::rename(dest, &backup)
            .map_err(|e| format!("Replacing previous extension install: {e}"))?;
    }
    if let Err(e) = std::fs::rename(staged_root, dest) {
        if had_previous {
            let _ = std::fs::rename(&backup, dest);
        }
        return Err(format!("Installing extension: {e}"));
    }
    if had_previous {
        let _ = std::fs::remove_dir_all(&backup);
    }
    Ok(())
}

pub fn install_extension_from_file(
    userdata: &Path,
    zip_path: &Path,
) -> Result<InstalledExtension, String> {
    let meta = std::fs::metadata(zip_path)
        .map_err(|e| format!("Cannot read {}: {e}", zip_path.display()))?;
    if !meta.is_file() {
        return Err("Choose a .zip extension pack file".into());
    }
    if meta.len() > MAX_EXTENSION_ZIP_BYTES as u64 {
        return Err(format!(
            "Extension zip exceeds {} MB safety limit",
            MAX_EXTENSION_ZIP_BYTES / (1024 * 1024)
        ));
    }
    let file_name = zip_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let fallback = file_name
        .strip_suffix(".zip")
        .or_else(|| file_name.strip_suffix(".ZIP"))
        .unwrap_or(&file_name)
        .to_string();
    let bytes = std::fs::read(zip_path)
        .map_err(|e| format!("Failed reading {}: {e}", zip_path.display()))?;
    install_zip_bytes(userdata, &bytes, &format!("file:{file_name}"), &fallback)
}

/// Validates a user-pasted extension URL: HTTPS only, no credentials, no
/// whitespace/control characters. The host is the user's choice.
pub fn validate_user_extension_url(url: &str) -> Result<String, String> {
    let url = url.trim();
    if url.is_empty()
        || url.chars().any(|c| c.is_whitespace() || c.is_control())
        || !url.to_ascii_lowercase().starts_with("https://")
    {
        return Err("Paste a full https:// link to a .zip extension pack".into());
    }
    let authority = url["https://".len()..]
        .split('/')
        .next()
        .unwrap_or_default();
    if authority.is_empty() || authority.contains('@') || !authority.contains('.') {
        return Err("That URL does not look like a public https:// download link".into());
    }
    Ok(url.to_string())
}

pub fn install_extension_from_url(
    userdata: &Path,
    url: &str,
    cancel: &AtomicBool,
) -> Result<InstalledExtension, String> {
    let url = validate_user_extension_url(url)?;
    let (status, bytes) = crate::engine_updater::winhttp_client::https_get_bytes_user_url(
        &url,
        MAX_EXTENSION_ZIP_BYTES,
        Some(cancel),
        |_| {},
    )?;
    if cancel.load(Ordering::SeqCst) {
        return Err("Download cancelled".into());
    }
    if status != 200 {
        return Err(format!("Extension download failed (HTTP {status})"));
    }
    let fallback = url
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .strip_suffix(".zip")
        .unwrap_or("extension")
        .to_string();
    install_zip_bytes(userdata, &bytes, &url, &fallback)
}

/// Curated overlay plug-in catalog shown in the Extension Hub. The URL is
/// an implementation detail: user-facing text never names the host.
pub const PLUGIN_CATALOG_URL: &str =
    "https://raw.githubusercontent.com/asdania77-oss/dwda-overlay-plugins/main/catalog.json";

const MAX_CATALOG_BYTES: usize = 1024 * 1024;
const MAX_CATALOG_PLUGINS: usize = 200;

/// One downloadable plug-in from the catalog (any kind).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogPlugin {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub kind: String,
    /// HTTPS zip URL the app downloads and installs itself.
    pub download_url: String,
    /// Expected SHA-256 (hex) of the zip; verified before installing
    /// whenever the catalog provides it.
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub entry: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    /// Declarative capabilities from the catalog (any values; shown in
    /// the hub and matched against the installed pack when present).
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub panel: String,
    /// Properties schema advertised by the catalog (same shape as the
    /// manifest one), so the hub can show the plug-in's Properties
    /// even before it is installed.
    #[serde(default)]
    pub properties: Vec<PluginProperty>,
    /// Right-click menu items declared by the manifest
    /// (`context_menu`), shown by the host on this plug-in's layers.
    #[serde(default)]
    pub context_menu: Vec<PluginMenuItem>,
}

fn catalog_str(obj: &serde_json::Map<String, serde_json::Value>, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|k| obj.get(*k).and_then(|v| v.as_str()))
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn catalog_u32(obj: &serde_json::Map<String, serde_json::Value>, key: &str) -> u32 {
    obj.get(key)
        .and_then(|v| v.as_u64())
        .map(|v| v.min(u32::MAX as u64) as u32)
        .unwrap_or(0)
}

/// Parses the plug-in catalog. Accepts `{"plugins":[...]}` (also
/// `items`/`catalog`) or a bare array; per plug-in it accepts the usual
/// field spellings (`url`/`download_url`/`downloadUrl`/`zip_url`, ...).
/// Entries with an unusable id, a non-HTTPS download URL, or a malformed
/// checksum are dropped rather than failing the whole catalog; duplicate
/// ids keep the first entry.
pub fn parse_plugin_catalog(bytes: &[u8]) -> Result<Vec<CatalogPlugin>, String> {
    if bytes.len() > MAX_CATALOG_BYTES {
        return Err("Katalog plugin terlalu besar.".into());
    }
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("Katalog plugin tidak valid: {e}"))?;
    let items = match &value {
        serde_json::Value::Array(items) => items.clone(),
        serde_json::Value::Object(obj) => ["plugins", "items", "catalog"]
            .iter()
            .find_map(|k| obj.get(*k).and_then(|v| v.as_array()).cloned())
            .ok_or("Katalog plugin tidak valid: daftar plugin tidak ditemukan.")?,
        _ => return Err("Katalog plugin tidak valid.".into()),
    };
    let mut plugins: Vec<CatalogPlugin> = Vec::new();
    for item in items.iter().take(MAX_CATALOG_PLUGINS) {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let Some(id) = sanitize_extension_id(&catalog_str(obj, &["id"])) else {
            continue;
        };
        if plugins.iter().any(|p| p.id == id) {
            continue;
        }
        let download_url = catalog_str(
            obj,
            &[
                "download_url",
                "downloadUrl",
                "url",
                "zip_url",
                "zipUrl",
                "zip",
            ],
        );
        if validate_user_extension_url(&download_url).is_err() {
            continue;
        }
        let sha256 = catalog_str(obj, &["sha256", "sha_256", "checksum"]);
        let sha256 = if sha256.is_empty() {
            None
        } else if sha256.len() == 64 && sha256.chars().all(|c| c.is_ascii_hexdigit()) {
            Some(sha256.to_ascii_lowercase())
        } else {
            continue;
        };
        let name = catalog_str(obj, &["name", "title"]);
        plugins.push(CatalogPlugin {
            name: if name.is_empty() { id.clone() } else { name },
            id,
            version: catalog_str(obj, &["version"]),
            description: catalog_str(obj, &["description", "desc", "summary"]),
            kind: {
                // Any kind is accepted, including future ones; a
                // missing kind defaults to the generic "plugin".
                let kind = catalog_str(obj, &["kind", "type"]);
                sanitize_capability(&kind).unwrap_or_else(|| "plugin".to_string())
            },
            download_url,
            sha256,
            entry: catalog_str(obj, &["entry"]),
            width: catalog_u32(obj, "width"),
            height: catalog_u32(obj, "height"),
            capabilities: obj
                .get("capabilities")
                .and_then(|v| v.as_array())
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|v| v.as_str())
                        .filter_map(sanitize_capability)
                        .take(32)
                        .collect()
                })
                .unwrap_or_default(),
            panel: catalog_str(obj, &["panel"]),
            properties: obj
                .get("properties")
                .or_else(|| obj.get("settings"))
                .and_then(|v| {
                    serde_json::from_value::<Vec<PluginProperty>>(v.clone()).ok()
                })
                .map(|fields| sanitize_plugin_properties(&fields))
                .unwrap_or_default(),
            context_menu: obj
                .get("context_menu")
                .and_then(|v| {
                    serde_json::from_value::<Vec<PluginMenuItem>>(v.clone()).ok()
                })
                .map(|items| sanitize_plugin_menu(&items))
                .unwrap_or_default(),
        });
    }
    Ok(plugins)
}

/// Built-in DWDA catalog entries, shown in the Extension Hub before the
/// remote catalog loads (and kept if it fails or comes back stale), so
/// the owner's plug-ins — overlay pack and soundboard — are always
/// visible and installable. Remote entries win on id: a newer published
/// version replaces the built-in one via `merge_builtin_dwda_catalog`.
pub fn builtin_dwda_catalog() -> Vec<CatalogPlugin> {
    vec![
        CatalogPlugin {
            id: "dwda-overlay-pack".into(),
            name: "DWDA Overlay Pack".into(),
            version: "1.5.4".into(),
            description: "Paket overlay live DWDA: alert gift/follow/share beranimasi, \
                          top gifter, Top 3 pemberi hadiah bermahkota, target gift, \
                          tulisan berjalan, chat overlay, Aktivitas Live roda teks, \
                          dan Branding Roda Teks. Warna tema, background, dan font \
                          bisa dipilih per overlay di Properties."
                .into(),
            kind: "overlay".into(),
            download_url:
                "https://raw.githubusercontent.com/asdania77-oss/dwda-overlay-plugins/main/dwda-overlay-pack.zip"
                    .into(),
            sha256: Some(
                "9343cdc50d74e51b59ec4460dbeb2684f31a77fdfb9fad4c73f792bcb1d08fd0".into(),
            ),
            entry: "index.html".into(),
            width: 720,
            height: 1280,
            capabilities: vec![
                "overlay".into(),
                "panel".into(),
                "properties".into(),
                "context_menu".into(),
                "trigger:gift".into(),
                "trigger:chat".into(),
                "trigger:follow".into(),
                "trigger:share".into(),
            ],
            panel: String::new(),
            properties: serde_json::from_str::<Vec<PluginProperty>>(
                r#"[{"key": "sapaan", "label": "Teks Sapaan / Tulisan Berjalan Bawaan", "type": "text", "default": "Selamat datang di live! Tap-tap layar, follow, dan kirim gift untuk mendukung host 💖", "help": "Dipakai klo teks Tulisan Berjalan di Pengaturan layer kosong."}, {"key": "label_target", "label": "Label Target Gift", "type": "text", "default": "Target Gift", "help": "Judul bar Target Gift."}, {"key": "ukuran_teks", "label": "Ukuran Teks Overlay (%)", "type": "number", "default": 100, "min": 50, "max": 200, "help": "100 = normal."}]"#,
            )
            .unwrap_or_default(),
            context_menu: serde_json::from_str::<Vec<PluginMenuItem>>(
                r#"[{"id": "pengaturan", "label": "⚙ Pengaturan (Properties)", "action": "properties"}, {"id": "pengaturan-plugin", "label": "🧩 Pengaturan Plugin", "action": "plugin_properties"}, {"id": "tes-overlay", "label": "▶ Tes Overlay (Simulasi)", "action": "test_overlay"}, {"id": "duplikat", "label": "⧉ Duplikat Layer", "action": "duplicate"}, {"id": "sembunyikan-tampilkan", "label": "👁 Sembunyikan / Tampilkan", "action": "toggle_visible"}, {"id": "kunci", "label": "🔒 Kunci / Buka Kunci Posisi", "action": "toggle_lock"}, {"id": "naik", "label": "⬆ Naik (ke Atas)", "action": "move_up"}, {"id": "turun", "label": "⬇ Turun (ke Bawah)", "action": "move_down"}, {"id": "hapus", "label": "🗑 Hapus Layer Plugin", "action": "remove"}]"#,
            )
            .unwrap_or_default(),
        },
        CatalogPlugin {
            id: "dwda-soundboard".into(),
            name: "DWDA Soundboard".into(),
            version: "1.0.0".into(),
            description: "Plugin soundboard DWDA: 15 efek suara live (ketawa, tepuk \
                          tangan, sorak stadion, drumroll, trompet, menang, gagal, \
                          koin, lonceng, kembang api, confetti, pesta, boom, \
                          whoosh, riser). Pasang dari sini, efek muncul di panel \
                          Soundboard, bisa dihapus/diganti file-nya, dan bisa bunyi \
                          otomatis saat gift TikTok tertentu masuk."
                .into(),
            kind: "soundboard".into(),
            download_url:
                "https://raw.githubusercontent.com/asdania77-oss/dwda-overlay-plugins/main/dwda-soundboard-pack.zip"
                    .into(),
            sha256: Some(
                "5e3a20803a17b7217ec06e2289b772e44fcaa08be975e99b7a788f69dae739ae".into(),
            ),
            entry: String::new(),
            width: 0,
            height: 0,
            capabilities: vec!["sound".into(), "trigger:gift".into()],
            panel: String::new(),
            properties: Vec::new(),
            context_menu: Vec::new(),
        },
    ]
}

/// Appends any built-in DWDA plug-in the remote catalog is missing
/// (stale cache, partial publish) without touching remote entries.
pub fn merge_builtin_dwda_catalog(plugins: &mut Vec<CatalogPlugin>) {
    for builtin in builtin_dwda_catalog() {
        if !plugins.iter().any(|p| p.id == builtin.id) {
            plugins.push(builtin);
        }
    }
}

/// Fetches the plug-in catalog. Called only when the Extension Hub opens
/// or the user taps retry/refresh — never polled.
pub fn fetch_plugin_catalog(cancel: &AtomicBool) -> Result<Vec<CatalogPlugin>, String> {
    // Cache-buster: a Refresh/Scan must see plug-ins published minutes
    // ago, not a CDN-cached catalog.
    let url = format!("{PLUGIN_CATALOG_URL}?t={}", now_unix());
    let (status, bytes) = crate::engine_updater::winhttp_client::https_get_bytes_user_url(
        &url,
        MAX_CATALOG_BYTES,
        Some(cancel),
        |_| {},
    )
    .map_err(|e| format!("Katalog plugin gagal dimuat. Periksa koneksi internet. ({e})"))?;
    if cancel.load(Ordering::SeqCst) {
        return Err("Download cancelled".into());
    }
    if status != 200 {
        return Err(format!(
            "Katalog plugin gagal dimuat (HTTP {status}). Coba lagi nanti."
        ));
    }
    let mut plugins = parse_plugin_catalog(&bytes)?;
    merge_builtin_dwda_catalog(&mut plugins);
    Ok(plugins)
}

/// Downloads one catalog plug-in zip inside the app, verifies its
/// SHA-256 when the catalog provides one, and installs it through the
/// same checked extension path as a manual install. Any kind is
/// accepted; the installed pack must match the catalog promise (same
/// id/kind, advertised capabilities present), anything else is
/// removed again and reported.
pub fn install_catalog_plugin(
    userdata: &Path,
    plugin: &CatalogPlugin,
    cancel: &AtomicBool,
) -> Result<InstalledExtension, String> {
    let url = validate_user_extension_url(&plugin.download_url)?;
    let (status, bytes) = crate::engine_updater::winhttp_client::https_get_bytes_user_url(
        &url,
        MAX_EXTENSION_ZIP_BYTES,
        Some(cancel),
        |_| {},
    )?;
    if cancel.load(Ordering::SeqCst) {
        return Err("Download cancelled".into());
    }
    if status != 200 {
        return Err(format!(
            "Download plugin '{}' gagal (HTTP {status}).",
            plugin.name
        ));
    }
    if let Some(expected) = &plugin.sha256 {
        let actual = sha256_hex(&bytes);
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(format!(
                "Plugin '{}' ditolak: checksum tidak cocok, file tidak dipasang.",
                plugin.name
            ));
        }
    }
    let installed = install_zip_bytes(userdata, &bytes, &url, &plugin.id)?;
    // Universal host: any catalog kind installs. The pack must be the
    // plug-in the catalog promised (same id; same kind when the pack
    // declares one) and must actually provide the capabilities the
    // catalog advertised (overlay needs an entry, sound needs effects,
    // panel needs a page). Unknown kinds/capabilities pass through.
    let kind_ok = (installed.kind.trim().is_empty()
        || plugin.kind.eq_ignore_ascii_case("plugin")
        || installed.kind.eq_ignore_ascii_case(&plugin.kind))
        && plugin.capabilities.iter().all(|cap| {
            match cap.as_str() {
                "overlay" => !installed.entry.is_empty(),
                "panel" => !installed.panel_page().is_empty(),
                "sound" => extensions_dir(userdata)
                    .join(&installed.id)
                    .join("sounds.json")
                    .is_file(),
                _ => true,
            }
        });
    if installed.id != plugin.id || !kind_ok {
        let _ = remove_extension(userdata, &installed.id);
        return Err(format!(
            "Plugin '{}' ditolak: isi paket tidak sesuai katalog.",
            plugin.name
        ));
    }
    Ok(installed)
}

/// SHA-256 hex digest (small self-contained implementation; the crate
/// carries no hashing dependency beyond MD5 fingerprinting, and catalog
/// checksums must be verified before a plug-in is installed).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    h.iter().map(|word| format!("{word:08x}")).collect()
}

pub fn remove_extension(userdata: &Path, id: &str) -> Result<(), String> {
    let id = sanitize_extension_id(id).ok_or("Invalid extension id")?;
    let dest = extensions_dir(userdata).join(&id);
    if dest.exists() {
        std::fs::remove_dir_all(&dest).map_err(|e| format!("Removing extension '{id}': {e}"))?;
    }
    let mut registry = load_registry(userdata);
    registry.extensions.retain(|e| e.id != id);
    save_registry(userdata, &registry)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_userdata(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ttl-ext-{label}-{}-{}",
            std::process::id(),
            now_unix()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn installs_lists_and_removes_asset_pack() {
        let userdata = temp_userdata("asset");
        let zip = crate::zip_extract::write_zip_entries(&[
            (
                "extension.json".into(),
                br#"{"id":"neon-overlays","name":"Neon Overlays","version":"1.2","kind":"overlay"}"#
                    .to_vec(),
            ),
            ("frame.png".into(), vec![1, 2, 3]),
            ("sounds/ding.wav".into(), vec![4, 5]),
        ])
        .unwrap();
        let zip_path = userdata.join("neon.zip");
        std::fs::write(&zip_path, &zip).unwrap();
        let installed = install_extension_from_file(&userdata, &zip_path).unwrap();
        assert_eq!(installed.id, "neon-overlays");
        assert_eq!(installed.file_count, 3);
        assert!(
            extensions_dir(&userdata)
                .join("neon-overlays/frame.png")
                .is_file()
        );
        let listed = list_installed_extensions(&userdata);
        assert_eq!(listed.len(), 1);
        assert!(listed[0].present);
        remove_extension(&userdata, "neon-overlays").unwrap();
        assert!(list_installed_extensions(&userdata).is_empty());
        assert!(!extensions_dir(&userdata).join("neon-overlays").exists());
        let _ = std::fs::remove_dir_all(&userdata);
    }

    #[test]
    fn rejects_executables_traversal_and_bad_urls() {
        let userdata = temp_userdata("reject");
        let evil = crate::zip_extract::write_zip_entries(&[("run.exe".into(), vec![1])]).unwrap();
        let evil_path = userdata.join("evil.zip");
        std::fs::write(&evil_path, &evil).unwrap();
        assert!(install_extension_from_file(&userdata, &evil_path).is_err());
        assert!(list_installed_extensions(&userdata).is_empty());
        assert!(validate_user_extension_url("http://example.com/pack.zip").is_err());
        assert!(validate_user_extension_url("https://user@example.com/pack.zip").is_err());
        assert!(validate_user_extension_url("https://example.com/pack.zip").is_ok());
        assert_eq!(sanitize_extension_id("../evil").as_deref(), Some("evil"));
        assert!(sanitize_extension_id("...").is_none());
        let _ = std::fs::remove_dir_all(&userdata);
    }

    #[test]
    fn overlay_manifest_entry_and_size_are_recorded() {
        let userdata = temp_userdata("overlay");
        let zip = crate::zip_extract::write_zip_entries(&[
            (
                "extension.json".into(),
                br#"{"id":"gift-alert","name":"Gift Alert","version":"1.0","kind":"overlay","entry":"alert.html","width":720,"height":360}"#
                    .to_vec(),
            ),
            ("alert.html".into(), b"<html></html>".to_vec()),
        ])
        .unwrap();
        let zip_path = userdata.join("gift-alert.zip");
        std::fs::write(&zip_path, &zip).unwrap();
        let installed = install_extension_from_file(&userdata, &zip_path).unwrap();
        assert_eq!(installed.entry, "alert.html");
        assert_eq!((installed.width, installed.height), (720, 360));
        let listed = list_installed_extensions(&userdata);
        assert_eq!(listed[0].entry, "alert.html");
        assert_eq!((listed[0].width, listed[0].height), (720, 360));
        let _ = std::fs::remove_dir_all(&userdata);
    }

    #[test]
    fn overlay_without_entry_defaults_to_index_html_and_old_packs_still_install() {
        let userdata = temp_userdata("overlay-default");
        // Overlay pack with index.html but no entry/width/height fields.
        let zip = crate::zip_extract::write_zip_entries(&[
            (
                "extension.json".into(),
                br#"{"id":"plain-overlay","name":"Plain","kind":"overlay"}"#.to_vec(),
            ),
            ("index.html".into(), b"<html></html>".to_vec()),
        ])
        .unwrap();
        let zip_path = userdata.join("plain.zip");
        std::fs::write(&zip_path, &zip).unwrap();
        let installed = install_extension_from_file(&userdata, &zip_path).unwrap();
        assert_eq!(installed.entry, "index.html");
        assert_eq!(
            (installed.width, installed.height),
            (DEFAULT_OVERLAY_WIDTH, DEFAULT_OVERLAY_HEIGHT)
        );
        // Old-style overlay asset pack (no html at all) still installs,
        // just without a plug-in entry.
        let zip = crate::zip_extract::write_zip_entries(&[
            (
                "extension.json".into(),
                br#"{"id":"frames","name":"Frames","kind":"overlay"}"#.to_vec(),
            ),
            ("frame.png".into(), vec![1, 2, 3]),
        ])
        .unwrap();
        let zip_path = userdata.join("frames.zip");
        std::fs::write(&zip_path, &zip).unwrap();
        let installed = install_extension_from_file(&userdata, &zip_path).unwrap();
        assert!(installed.entry.is_empty());
        let _ = std::fs::remove_dir_all(&userdata);
    }

    #[test]
    fn overlay_entry_traversal_and_missing_entry_are_rejected() {
        assert!(validate_overlay_entry("../evil.html").is_err());
        assert!(validate_overlay_entry("/abs.html").is_err());
        assert!(validate_overlay_entry("C:\\evil.html").is_err());
        assert!(validate_overlay_entry("run.exe").is_err());
        assert_eq!(
            validate_overlay_entry("dist\\alert.html").unwrap(),
            "dist/alert.html"
        );
        let userdata = temp_userdata("overlay-missing");
        let zip = crate::zip_extract::write_zip_entries(&[
            (
                "extension.json".into(),
                br#"{"id":"broken","name":"Broken","kind":"overlay","entry":"nope.html"}"#.to_vec(),
            ),
            ("index.html".into(), b"<html></html>".to_vec()),
        ])
        .unwrap();
        let zip_path = userdata.join("broken.zip");
        std::fs::write(&zip_path, &zip).unwrap();
        assert!(install_extension_from_file(&userdata, &zip_path).is_err());
        assert!(list_installed_extensions(&userdata).is_empty());
        let _ = std::fs::remove_dir_all(&userdata);
    }

    #[test]
    fn universal_plugin_any_kind_capabilities_panel_triggers() {
        let userdata = temp_userdata("universal");
        // A kind this build has never heard of, using every capability.
        let zip = crate::zip_extract::write_zip_entries(&[
            (
                "extension.json".into(),
                br#"{"id":"dwda-game","name":"DWDA Game","version":"2.0","kind":"minigame","capabilities":["overlay","panel","sound","trigger:chat","hologram"],"entry":"game.html","panel":"panel.html","width":540,"height":960,"triggers":[{"event":"gift","gift":"Rose","min_coins":1,"sound":"ding"},{"event":"chat","sound":"pop.wav"},{"event":"bogus","sound":"x"}],"properties":[{"key":"judul","label":"Judul","type":"text","default":"Halo"},{"key":"volume","label":"Volume","type":"number","default":80,"min":0,"max":100},{"key":"aktif","label":"Aktif","type":"bool","default":true},{"key":"gaya","label":"Gaya","type":"select","default":"neon","options":["neon","gold"]},{"key":"judul","label":"Dupe","type":"text"},{"key":"rusak","label":"Rusak","type":"hologram"}],"context_menu":[{"id":"pengaturan","label":"Pengaturan","action":"properties"},{"id":"tes","label":"Tes","action":"test_overlay"},{"id":"jahat","label":"Jahat","action":"run_exe"}]}"#
                    .to_vec(),
            ),
            ("game.html".into(), b"<html>game</html>".to_vec()),
            ("panel.html".into(), b"<html>panel</html>".to_vec()),
            ("sounds.json".into(), br#"{"sounds":[{"id":"ding","label":"Ding","file":"ding.wav"}]}"#.to_vec()),
            ("ding.wav".into(), vec![1, 2]),
            ("pop.wav".into(), vec![3, 4]),
        ])
        .unwrap();
        let zip_path = userdata.join("game.zip");
        std::fs::write(&zip_path, &zip).unwrap();
        let installed = install_extension_from_file(&userdata, &zip_path).unwrap();
        assert_eq!(installed.kind, "minigame");
        assert!(installed.is_source_plugin());
        assert_eq!(installed.panel_page(), "panel.html");
        assert!(installed.has_capability("sound"));
        assert!(installed.has_capability("hologram")); // future cap kept
        assert_eq!(installed.triggers.len(), 2); // bogus event dropped
        // Properties schema: 4 valid fields, dupe + unknown type dropped.
        assert_eq!(installed.properties.len(), 4);
        assert!(installed.has_capability("properties"));
        assert_eq!(installed.properties[2].kind, "boolean"); // bool alias
        assert_eq!(installed.properties[3].options, vec!["neon", "gold"]);
        // Context menu: known host actions kept, unknown dropped.
        assert_eq!(installed.context_menu.len(), 2);
        assert!(installed.has_capability("context_menu"));
        assert_eq!(installed.triggers[0].gift, "Rose");
        // Catalog accepts the unknown kind + capabilities verbatim.
        let plugins = parse_plugin_catalog(
            br#"[{"id":"dwda-game","name":"DWDA Game","kind":"minigame","capabilities":["overlay","panel","sound","trigger:chat"],"url":"https://example.com/game.zip","settings":[{"key":"judul","label":"Judul","type":"text","default":"Halo"}]}]"#,
        )
        .unwrap();
        assert_eq!(plugins[0].kind, "minigame");
        assert_eq!(plugins[0].capabilities.len(), 4);
        assert_eq!(plugins[0].properties.len(), 1); // settings alias
        // Old soundboard pack: capabilities inferred, no manifest caps.
        let zip = crate::zip_extract::write_zip_entries(&[
            (
                "extension.json".into(),
                br#"{"id":"sb","name":"SB","kind":"soundboard"}"#.to_vec(),
            ),
            ("sounds.json".into(), br#"{"sounds":[]}"#.to_vec()),
        ])
        .unwrap();
        let zip_path = userdata.join("sb.zip");
        std::fs::write(&zip_path, &zip).unwrap();
        let installed = install_extension_from_file(&userdata, &zip_path).unwrap();
        assert!(installed.has_capability("sound"));
        assert!(installed.has_capability("trigger:gift"));
        assert!(!installed.is_source_plugin());
        // Declared panel that is missing rejects the whole pack.
        let zip = crate::zip_extract::write_zip_entries(&[
            (
                "extension.json".into(),
                br#"{"id":"bad-panel","name":"Bad","kind":"widget","panel":"nope.html"}"#.to_vec(),
            ),
            ("index.html".into(), b"<html></html>".to_vec()),
        ])
        .unwrap();
        let zip_path = userdata.join("bad.zip");
        std::fs::write(&zip_path, &zip).unwrap();
        assert!(install_extension_from_file(&userdata, &zip_path).is_err());
        let _ = std::fs::remove_dir_all(&userdata);
    }

    #[test]
    fn sha256_matches_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // 56-byte message: padding spills into a second block.
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn catalog_parsing_accepts_shapes_and_drops_bad_entries() {
        let good_sha = "a".repeat(64);
        let json = format!(
            r#"{{"plugins":[
                {{"id":"gift-alert","name":"Gift Alert","description":"Alert gift","kind":"overlay","download_url":"https://example.com/gift-alert.zip","sha256":"{good_sha}","entry":"alert.html","width":720,"height":360}},
                {{"id":"gift-alert","name":"Dupe","url":"https://example.com/dupe.zip"}},
                {{"id":"http-pack","name":"Bad","url":"http://example.com/pack.zip"}},
                {{"id":"bad-sha","name":"Bad","url":"https://example.com/pack.zip","sha256":"xyz"}}
            ]}}"#
        );
        let plugins = parse_plugin_catalog(json.as_bytes()).unwrap();
        assert_eq!(plugins.len(), 1);
        assert_eq!(plugins[0].id, "gift-alert");
        assert_eq!(plugins[0].sha256.as_deref(), Some(good_sha.as_str()));
        assert_eq!((plugins[0].width, plugins[0].height), (720, 360));
        // Bare array + alias spellings.
        let plugins = parse_plugin_catalog(
            br#"[{"id":"chat-box","title":"Chat Box","zip_url":"https://example.com/chat.zip"}]"#,
        )
        .unwrap();
        assert_eq!(plugins.len(), 1);
        assert_eq!(plugins[0].name, "Chat Box");
        assert_eq!(plugins[0].kind, "plugin");
        assert!(plugins[0].sha256.is_none());
        assert!(parse_plugin_catalog(b"not json").is_err());
        assert!(parse_plugin_catalog(br#"{"nope":1}"#).is_err());
    }

    #[test]
    fn builtin_catalog_always_offers_soundboard() {
        // Owner bug 2027-01-02: DWDA Soundboard not visible in the hub.
        let builtin = builtin_dwda_catalog();
        let sb = builtin
            .iter()
            .find(|p| p.id == "dwda-soundboard")
            .expect("soundboard in built-in catalog");
        assert_eq!(sb.kind, "soundboard");
        assert!(sb.capabilities.iter().any(|c| c == "sound"));
        assert!(sb.download_url.starts_with("https://"));
        assert_eq!(sb.sha256.as_deref().map(str::len), Some(64));
        // A stale remote catalog with only the overlay gains the
        // soundboard; a current one is left untouched (no dupes, the
        // remote/newer entry wins).
        let mut stale = vec![builtin[0].clone()];
        merge_builtin_dwda_catalog(&mut stale);
        assert_eq!(stale.len(), 2);
        assert!(stale.iter().any(|p| p.id == "dwda-soundboard"));
        let mut current = builtin.clone();
        current[1].version = "9.9.9".into();
        merge_builtin_dwda_catalog(&mut current);
        assert_eq!(current.len(), 2);
        assert_eq!(current[1].version, "9.9.9");
    }
}
