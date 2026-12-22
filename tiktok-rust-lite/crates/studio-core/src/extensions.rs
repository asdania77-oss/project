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
    let tmp = dir.join(format!(".installed-{}-{}.tmp", std::process::id(), now_unix()));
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
        ext.present = extensions_dir(userdata).join(&ext.id).is_dir();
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
    let extracted = crate::zip_extract::extract_safe_zip_bytes_to_dir(bytes, &stage)
        .map_err(|e| {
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
    let authority = url["https://".len()..].split('/').next().unwrap_or_default();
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

pub fn remove_extension(userdata: &Path, id: &str) -> Result<(), String> {
    let id = sanitize_extension_id(id).ok_or("Invalid extension id")?;
    let dest = extensions_dir(userdata).join(&id);
    if dest.exists() {
        std::fs::remove_dir_all(&dest)
            .map_err(|e| format!("Removing extension '{id}': {e}"))?;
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
        assert!(extensions_dir(&userdata).join("neon-overlays/frame.png").is_file());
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
}
