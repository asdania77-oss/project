use crate::bridge_client::{
    cleanup_stale_staged_runtime_processes, is_reparse_point, is_supported_runtime_version,
    parse_semver_tuple, ready_runtime_version, runtime_file_ready, runtime_files_ready,
    staged_runtime_version, validate_runtime_version,
};
use flate2::read::DeflateDecoder;
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

mod mobile_cast;

// DirectShow cameras are attached with CreateCanvasItemWithFilter even when no beauty effects are selected.
const CAMERA_FILTER: &str =
    "resources/app/electron/sdk/lib/MediaSDK_V2/plugins/effect_universal_visual_filter.dll";
const CAMERA_EFFECT_DIR: &str = "resources/app/electron/sdk/lib/MediaSDK_V2/libeffect";
const CAMERA_EFFECT: &str = "resources/app/electron/sdk/lib/MediaSDK_V2/libeffect/effect.dll";
const CAMERA_UNINSTALL_PENDING: &str = ".camera_uninstall_pending";

pub(crate) fn camera_support_ready(rt: &Path) -> bool {
    !rt.join(CAMERA_UNINSTALL_PENDING).exists()
        && rt.join(CAMERA_FILTER).is_file()
        && rt.join(CAMERA_EFFECT).is_file()
}

pub fn is_camera_installed(project_root: &Path) -> bool {
    camera_support_ready(&project_root.join(".runtime"))
}

pub fn is_camera_uninstall_pending(project_root: &Path) -> bool {
    project_root
        .join(".runtime")
        .join(CAMERA_UNINSTALL_PENDING)
        .exists()
}

pub fn cleanup_pending_camera_uninstall(project_root: &Path) {
    let rt = project_root.join(".runtime");
    let marker = rt.join(CAMERA_UNINSTALL_PENDING);
    if !marker.exists() || is_reparse_point(&rt) {
        return;
    }
    let filter_path = rt.join(CAMERA_FILTER);
    let effect_dir = rt.join(CAMERA_EFFECT_DIR);
    let _ = std::fs::remove_file(&filter_path);
    let _ = std::fs::remove_dir_all(&effect_dir);
    if !filter_path.exists() && !effect_dir.exists() {
        let _ = std::fs::remove_file(&marker);
    }
}

pub fn uninstall_camera_support(project_root: &Path) -> Result<(), String> {
    let rt = project_root.join(".runtime");
    if !rt.exists() {
        return Ok(());
    }
    if is_reparse_point(&rt) {
        return Err("Refusing to modify a linked .runtime directory".into());
    }
    std::fs::write(rt.join(CAMERA_UNINSTALL_PENDING), b"1")
        .map_err(|e| format!("Marking camera uninstall: {e}"))?;
    cleanup_pending_camera_uninstall(project_root);
    Ok(())
}

/// Used during engine updates when Camera Support was already installed so upgraded
/// runtimes retain matching versioned `CAMERA_FILTER` and `libeffect` DLLs.
#[cfg(test)]
fn classify_engine_or_camera_file(path: &str) -> Option<bool> {
    classify_engine_file(path).or_else(|| camera_file(path).then_some(false))
}

fn camera_file(path: &str) -> bool {
    let p = path.trim_start_matches('/').to_ascii_lowercase();
    !p.contains("..")
        && (p.eq_ignore_ascii_case(CAMERA_FILTER)
            || p.starts_with("resources/app/electron/sdk/lib/mediasdk_v2/libeffect/"))
}

fn move_staged_camera_file(src: &Path, dst: &Path, label: &str) -> Result<(), String> {
    if is_reparse_point(src) || is_reparse_point(dst) {
        return Err(format!(
            "Refusing to install {label} across a linked path: {}",
            dst.display()
        ));
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if dst.is_dir() {
        std::fs::remove_dir_all(dst).map_err(|e| format!("Installing {label}: {e}"))?;
    } else if dst.exists() {
        let _ = std::fs::remove_file(dst);
    }
    match std::fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(e) => {
            if dst.is_file()
                && let (Ok(src_bytes), Ok(dst_bytes)) = (std::fs::read(src), std::fs::read(dst))
                && src_bytes == dst_bytes
            {
                let _ = std::fs::remove_file(src);
                return Ok(());
            }
            Err(format!("Installing {label}: {e}"))
        }
    }
}

fn move_staged_camera_dir(src_dir: &Path, dst_dir: &Path) -> Result<(), String> {
    if is_reparse_point(src_dir) || is_reparse_point(dst_dir) {
        return Err(format!(
            "Refusing to install camera directory across a linked path: {}",
            dst_dir.display()
        ));
    }
    if dst_dir.is_file() {
        std::fs::remove_file(dst_dir)
            .map_err(|e| format!("Installing camera library directory: {e}"))?;
    }
    std::fs::create_dir_all(dst_dir).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(src_dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let src_path = entry.path();
        let dst_path = dst_dir.join(entry.file_name());
        let ft = entry.file_type().map_err(|e| e.to_string())?;
        if ft.is_dir() {
            move_staged_camera_dir(&src_path, &dst_path)?;
        } else {
            move_staged_camera_file(&src_path, &dst_path, "camera library")?;
        }
    }
    Ok(())
}

fn publish_staged_camera_support(stage: &Path, rt: &Path) -> Result<(), String> {
    // Publish the plug-in last so an interrupted install is never treated as ready.
    move_staged_camera_dir(&stage.join(CAMERA_EFFECT_DIR), &rt.join(CAMERA_EFFECT_DIR))?;
    move_staged_camera_file(
        &stage.join(CAMERA_FILTER),
        &rt.join(CAMERA_FILTER),
        "camera filter",
    )?;
    if !camera_support_ready(rt) {
        return Err("Camera filter was not found in the engine package".into());
    }
    Ok(())
}

pub fn install_camera_support(
    project_root: &Path,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(EngineDownloadProgress),
) -> Result<(), String> {
    let rt = project_root.join(".runtime");
    let _ = std::fs::remove_file(rt.join(CAMERA_UNINSTALL_PENDING));
    if camera_support_ready(&rt) {
        return Ok(());
    }
    let marker: Value = serde_json::from_slice(
        &std::fs::read(rt.join(".staged_source.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let url = marker["sourceDir"]
        .as_str()
        .and_then(|s| s.strip_prefix("cdn:"))
        .ok_or("Camera runtime needs restaging from TikTok LIVE Studio")?;
    let version = marker["version"]
        .as_str()
        .ok_or("Missing MediaSDK version")?;
    if !url.contains(&format!("/{version}/"))
        || staged_runtime_version(project_root).as_deref() != Some(version)
    {
        return Err("MediaSDK version mismatch".into());
    }
    if !is_allowed_tiktok_release_url(url) {
        return Err("Invalid camera download URL".into());
    }
    validate_runtime_version(Some(version))?;
    let (manifest, hashes) =
        download::load_manifest(url, cancel, |p| camera_file(p).then_some(false))?;
    let stage = project_root.join(format!(".camera_staging-{}", std::process::id()));
    let _guard = download::prepare_stage(&stage)?;
    download::stage_files(
        url,
        manifest,
        &hashes,
        &stage,
        cancel,
        "Downloading Camera Support...",
        &mut on_progress,
    )?;
    crate::authenticode::verify_staged_directory_authenticode(&stage, true, cancel)?;
    if !camera_support_ready(&stage) {
        return Err("Incomplete camera package".into());
    }
    if cancel.load(Ordering::SeqCst) {
        return Err("Camera download cancelled".into());
    }
    publish_staged_camera_support(&stage, &rt)
}
/// Optional packs carved out of the *same* pinned TikTok LIVE Studio installer
/// package the engine, Camera Support and Mobile Casting already download from
/// TikTok's official CDN. No other download URL is introduced: each pack is a
/// file filter over that package's NSIS manifest, verified against the
/// package `md5.json` and, for PE binaries, Windows Authenticode with the
/// trusted-publisher allowlist before anything is published into `.runtime`.
pub struct CdnExtensionPack {
    pub id: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
}

pub const CDN_EXTENSION_PACKS: &[CdnExtensionPack] = &[
    CdnExtensionPack {
        id: "scene-transitions",
        title: "Scene Transitions FX",
        summary: "MediaSDK canvas transition filter (fade, slide, swipe, fade to color) \
                  used when switching scenes. Official TikTok plug-in from the engine package.",
    },
    CdnExtensionPack {
        id: "graffiti-source",
        title: "Graffiti Drawing Source",
        summary: "Official TikTok graffiti visual-source plug-in from the engine package. \
                  Installs the MediaSDK plug-in; a drawing source UI is not wired up yet.",
    },
    CdnExtensionPack {
        id: "browser-source",
        title: "Browser Source Support",
        summary: "Native browser/overlay capture plug-in. Normally included with the engine; \
                  install here to add or repair it without reinstalling the whole engine.",
    },
    CdnExtensionPack {
        id: "language-pack",
        title: "Language Pack",
        summary: "Extra Chromium/MediaSDK UI languages from the official TikTok package \
                  (the base engine ships English only).",
    },
];

const CANVAS_FILTER: &str =
    "resources/app/electron/sdk/lib/MediaSDK_V2/plugins/effect_universal_canvas_filter.dll";
const GRAFFITI_SOURCE: &str =
    "resources/app/electron/sdk/lib/MediaSDK_V2/plugins/graffiti_visual_source.dll";

fn cdn_pack(id: &str) -> Option<&'static CdnExtensionPack> {
    CDN_EXTENSION_PACKS.iter().find(|pack| pack.id == id)
}

/// Returns `true` when `rel_slash` (a path inside the TikTok installer
/// package) belongs to the named optional pack.
pub fn classify_cdn_pack_file(pack_id: &str, rel_slash: &str) -> bool {
    let clean = rel_slash.trim_start_matches('/');
    if clean.is_empty() || clean.contains("..") {
        return false;
    }
    let low = clean.to_ascii_lowercase();
    match pack_id {
        "scene-transitions" => low == CANVAS_FILTER.to_ascii_lowercase(),
        "graffiti-source" => low == GRAFFITI_SOURCE.to_ascii_lowercase(),
        "browser-source" => BROWSER_FILES.iter().any(|p| low == p.to_ascii_lowercase()),
        "language-pack" => {
            low.starts_with("locales/")
                && low.ends_with(".pak")
                && low != "locales/en-us.pak"
                && !low["locales/".len()..].contains('/')
        }
        _ => false,
    }
}

fn cdn_pack_uninstall_marker(rt: &Path, pack_id: &str) -> PathBuf {
    rt.join(format!(".ext_uninstall_pending-{pack_id}"))
}

fn cdn_pack_ready(rt: &Path, pack_id: &str) -> bool {
    match pack_id {
        "scene-transitions" => runtime_file_ready(&rt.join(CANVAS_FILTER)),
        "graffiti-source" => runtime_file_ready(&rt.join(GRAFFITI_SOURCE)),
        "browser-source" => browser_support_ready(rt),
        "language-pack" => std::fs::read_dir(rt.join("locales"))
            .map(|entries| {
                entries.flatten().any(|entry| {
                    let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    name.ends_with(".pak")
                        && name != "en-us.pak"
                        && runtime_file_ready(&entry.path())
                })
            })
            .unwrap_or(false),
        _ => false,
    }
}

pub fn is_cdn_pack_installed(project_root: &Path, pack_id: &str) -> bool {
    let rt = project_root.join(".runtime");
    cdn_pack(pack_id).is_some()
        && !cdn_pack_uninstall_marker(&rt, pack_id).exists()
        && cdn_pack_ready(&rt, pack_id)
}

fn cdn_pack_files(rt: &Path, pack_id: &str) -> Vec<PathBuf> {
    match pack_id {
        "scene-transitions" => vec![rt.join(CANVAS_FILTER)],
        "graffiti-source" => vec![rt.join(GRAFFITI_SOURCE)],
        "browser-source" => BROWSER_FILES.iter().map(|p| rt.join(p)).collect(),
        "language-pack" => std::fs::read_dir(rt.join("locales"))
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|path| {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_ascii_lowercase())
                            .unwrap_or_default();
                        name.ends_with(".pak") && name != "en-us.pak"
                    })
                    .collect()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Deletes pack files whose uninstall was deferred because the running
/// engine held them open. Called before the bridge boots, mirroring
/// `cleanup_pending_camera_uninstall`.
pub fn cleanup_pending_cdn_pack_uninstalls(project_root: &Path) {
    let rt = project_root.join(".runtime");
    if is_reparse_point(&rt) {
        return;
    }
    for pack in CDN_EXTENSION_PACKS {
        let marker = cdn_pack_uninstall_marker(&rt, pack.id);
        if !marker.exists() {
            continue;
        }
        for file in cdn_pack_files(&rt, pack.id) {
            let _ = std::fs::remove_file(&file);
        }
        if cdn_pack_files(&rt, pack.id).iter().all(|f| !f.exists()) {
            let _ = std::fs::remove_file(&marker);
        }
    }
}

pub fn uninstall_cdn_pack(project_root: &Path, pack_id: &str) -> Result<(), String> {
    let pack = cdn_pack(pack_id).ok_or_else(|| format!("Unknown extension pack: {pack_id}"))?;
    let rt = project_root.join(".runtime");
    if !rt.exists() {
        return Ok(());
    }
    if is_reparse_point(&rt) {
        return Err("Refusing to modify a linked .runtime directory".into());
    }
    let marker = cdn_pack_uninstall_marker(&rt, pack.id);
    std::fs::write(&marker, b"1").map_err(|e| format!("Marking {} uninstall: {e}", pack.title))?;
    cleanup_pending_cdn_pack_uninstalls(project_root);
    // A still-present marker means a file is locked by the running engine;
    // the pack already reads as uninstalled and cleanup finishes on restart.
    Ok(())
}

/// Downloads one optional pack from the same TikTok CDN installer package and
/// version as the staged engine (recorded in `.staged_source.json`), exactly
/// like Camera Support. Fails closed on MD5 or Authenticode mismatch.
pub fn install_cdn_pack(
    project_root: &Path,
    pack_id: &str,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(EngineDownloadProgress),
) -> Result<(), String> {
    let pack = cdn_pack(pack_id).ok_or_else(|| format!("Unknown extension pack: {pack_id}"))?;
    let rt = project_root.join(".runtime");
    if !rt.is_dir() || is_reparse_point(&rt) {
        return Err("Install the standalone engine first in Settings > Stream.".into());
    }
    let _ = std::fs::remove_file(cdn_pack_uninstall_marker(&rt, pack.id));
    if cdn_pack_ready(&rt, pack.id) {
        return Ok(());
    }
    let marker: Value = serde_json::from_slice(
        &std::fs::read(rt.join(".staged_source.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let url = marker["sourceDir"]
        .as_str()
        .and_then(|s| s.strip_prefix("cdn:"))
        .ok_or("This extension needs the engine staged from TikTok LIVE Studio")?;
    let version = marker["version"]
        .as_str()
        .ok_or("Missing MediaSDK version")?;
    if !url.contains(&format!("/{version}/"))
        || staged_runtime_version(project_root).as_deref() != Some(version)
    {
        return Err("MediaSDK version mismatch".into());
    }
    if !is_allowed_tiktok_release_url(url) {
        return Err("Invalid extension download URL".into());
    }
    validate_runtime_version(Some(version))?;
    let pack_id_owned = pack.id.to_owned();
    let (manifest, hashes) = download::load_manifest(url, cancel, |p| {
        classify_cdn_pack_file(&pack_id_owned, p).then_some(false)
    })?;
    let rel_paths: Vec<String> = manifest.files.iter().map(|f| f.rel_path.clone()).collect();
    let has_pe = rel_paths.iter().any(|p| {
        let low = p.to_ascii_lowercase();
        low.ends_with(".exe") || low.ends_with(".dll")
    });
    let stage = project_root.join(format!(".ext_staging-{}-{}", pack.id, std::process::id()));
    let _guard = download::prepare_stage(&stage)?;
    download::stage_files(
        url,
        manifest,
        &hashes,
        &stage,
        cancel,
        &format!("Downloading {}...", pack.title),
        &mut on_progress,
    )?;
    // The language pack contains no PE binaries; MD5 verification against the
    // package manifest (done while staging) is its integrity check.
    if has_pe {
        crate::authenticode::verify_staged_directory_authenticode(&stage, true, cancel)?;
    }
    if !cdn_pack_ready(&stage, pack.id) {
        return Err(format!("Incomplete {} package", pack.title));
    }
    if cancel.load(Ordering::SeqCst) {
        return Err("Download cancelled".into());
    }
    for rel in &rel_paths {
        let dst = rt.join(rel);
        if dst
            .ancestors()
            .take_while(|p| p.starts_with(&rt))
            .any(is_reparse_point)
        {
            return Err(format!(
                "Refusing to install {} across a linked path: {}",
                pack.title,
                dst.display()
            ));
        }
        move_staged_camera_file(&stage.join(rel), &dst, pack.title)?;
    }
    if !cdn_pack_ready(&rt, pack.id) {
        return Err(format!(
            "{} was not found in the engine package",
            pack.title
        ));
    }
    Ok(())
}

mod download;
mod nsis;
mod winhttp;

pub use mobile_cast::{
    MobileCastFirewallStatus, check_mobile_cast_firewall_status, classify_mobile_casting_file,
    commit_verified_mobile_cast_files, encode_powershell_utf16le_base64,
    install_mobile_casting_from_cdn, is_mobile_casting_installed, parse_firewall_check_output,
    repair_mobile_cast_firewall, run_mobile_cast_usb_driver_once, suppress_mobile_cast_auto_uac,
    uninstall_mobile_casting, verify_mobile_cast_binaries_authenticode,
    verify_usb_driver_against_marker, windows_powershell_exe,
};
#[cfg(test)]
use mobile_cast::{USB_DRIVER_INTEGRITY_ERR, compute_md5_hex};
pub use nsis::{
    coalesce_range_batches, extract_and_verify_nsis_entry, find_nsis_firstheader,
    parse_nsis_engine_manifest, parse_nsis_manifest_with_filter,
};
use nsis::{fetch_nsis_md5_manifest, inflate_raw_deflate};
pub(crate) use winhttp::winhttp_client;

/// Pinned to the last upstream commit that touched `gift-ids.json` (fec90fe2, 2026-08-07)
/// so a changed, removed or hijacked upstream repository cannot silently alter the Viewer
/// Wishes gift catalog. Bump the pinned commit deliberately when refreshing the catalog.
const GIFT_CATALOG_URL: &str = "https://raw.githubusercontent.com/WaGi-Coding/tiktok-gift-ids/fec90fe263d9fc9f209043e891bcc097727268f1/gift-ids.json";

/// Catalog data only; no executable content is fetched for Viewer Wishes.
pub fn download_wishes_catalog(cancel: &std::sync::atomic::AtomicBool) -> Result<Vec<u8>, String> {
    let (status, data) =
        winhttp_client::https_get_bytes(GIFT_CATALOG_URL, None, Some(cancel), |_| {})?;
    if status != 200 {
        return Err(format!("Gift catalog download failed (HTTP {status})"));
    }
    Ok(data)
}

const SETTINGS_HOSTS: &[&str] = &[
    "https://webcast.tiktokv.com",
    "https://api16-normal-c-alisg.tiktokv.com",
];

const ALLOWED_DOWNLOAD_HOST_SUFFIXES: &[&str] = &[
    ".tiktok.com",
    ".tiktokv.com",
    ".tiktokcdn.com",
    ".bytelemon.com",
];

const NSIS_SIG: &[u8; 16] = b"\xef\xbe\xad\xdeNullsoftInst";

const EXCLUDED_TOP_LEVEL: &[&str] = &[
    "lynx.dll",
    "lynx_core.js",
    "app_shell_updater.exe",
    "dump_reporter.exe",
    "elevation_service.exe",
    "parfait_crash_handler.exe",
    "tt_crash_reporter.exe",
    "tt_crash_reporter_config.dat",
    "tiktok live studio uninstaller.exe",
    "tiktok live studio launcher.backup",
    "licenses.chromium.html",
    "open source notice",
    "md5.json",
    "graph.json",
    "startup.zip",
];

const EXCLUDED_TOP_EXT: &[&str] = &[".pdb", ".log", ".backup", ".zip", ".html", ".txt"];

const EXCLUDED_MEDIASDK_PLUGINS: &[&str] = &[
    "effect_universal_canvas_filter.dll",
    "graffiti_visual_source.dll",
];

// Publish the dependency first and the native source last.
const BROWSER_FILES: [&str; 2] = [
    "capture_service_client.dll",
    "resources/app/electron/sdk/lib/MediaSDK_V2/plugins/browser_visual_source.dll",
];

fn browser_support_ready(rt: &Path) -> bool {
    BROWSER_FILES
        .iter()
        .all(|p| runtime_file_ready(&rt.join(p)))
}

/// Non-executable static assets omitted from TikTok's own `md5.json` in v1.41.2.
/// Every other extracted file MUST be present in `md5.json` and pass MD5 verification.
const MD5_ALLOWLIST_MISSING: &[&str] = &[
    "locales/en-us.pak",
    "resources/app/assets/icon.ico",
    "resources/app/static/sound/coins.wav",
    "resources/app/static/sound/ding.wav",
];

/// Upper bound on a single decompressed NSIS file (512 MiB) to guard against corrupt streams.
const MAX_NSIS_INFLATED_FILE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Md5Manifest {
    files: HashMap<String, String>,
}

impl Md5Manifest {
    /// Parses TikTok's `md5.json` (`{"criticalFiles": [...], "files": {"rel\\path": "<32-hex>"}}`)
    /// into a normalized lowercase-slash lookup table.
    pub fn parse(raw_json: &[u8]) -> Result<Self, String> {
        let root: Value = serde_json::from_slice(raw_json)
            .map_err(|e| format!("Invalid md5.json in TikTok package: {e}"))?;
        let files_obj = root
            .get("files")
            .and_then(Value::as_object)
            .ok_or_else(|| "md5.json is missing required 'files' object".to_string())?;
        if files_obj.is_empty() {
            return Err("md5.json 'files' map is empty".into());
        }
        let mut files = HashMap::with_capacity(files_obj.len());
        for (raw_path, val) in files_obj {
            let Some(raw_hash) = val.as_str() else {
                return Err(format!(
                    "md5.json entry '{raw_path}' has non-string hash value"
                ));
            };
            let hash = raw_hash.trim().to_ascii_lowercase();
            if hash.len() != 32 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(format!(
                    "md5.json entry '{raw_path}' has invalid MD5 digest '{raw_hash}'"
                ));
            }
            let norm = normalize_manifest_rel_path(raw_path);
            files.insert(norm, hash);
        }
        Ok(Self { files })
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Verifies `bytes` against `md5.json` (fail-closed).
    /// Only the 2 explicitly allowlisted non-executable static assets may be absent from `md5.json`.
    pub fn verify_file_bytes(&self, rel_path: &str, bytes: &[u8]) -> Result<(), String> {
        self.verify_digest(rel_path, Md5::digest(bytes).into())
    }

    fn verify_digest(&self, rel_path: &str, digest: [u8; 16]) -> Result<(), String> {
        let norm = normalize_manifest_rel_path(rel_path);
        let Some(expected) = self.files.get(&norm) else {
            if MD5_ALLOWLIST_MISSING.contains(&norm.as_str()) {
                return Ok(());
            }
            return Err(format!(
                "Integrity check failed: '{rel_path}' is missing from TikTok md5.json"
            ));
        };
        let mut actual = String::with_capacity(32);
        for b in digest {
            use std::fmt::Write;
            let _ = write!(&mut actual, "{b:02x}");
        }
        if actual != *expected {
            return Err(format!(
                "Integrity check failed: MD5 mismatch for '{rel_path}' (expected {expected}, got {actual})"
            ));
        }
        Ok(())
    }
}

fn normalize_manifest_rel_path(rel_path: &str) -> String {
    rel_path
        .replace('\\', "/")
        .trim_start_matches('/')
        .to_ascii_lowercase()
}

/// RAII guard that removes a temporary staging directory on any early error return,
/// ensuring fail-closed installs never leave partial files behind.
struct StagingDirGuard {
    path: PathBuf,
    committed: bool,
}

impl StagingDirGuard {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            committed: false,
        }
    }

    fn mark_committed(&mut self) {
        self.committed = true;
    }
}

impl Drop for StagingDirGuard {
    fn drop(&mut self) {
        if !self.committed && self.path.exists() {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineReleaseInfo {
    pub version: String,
    pub url: String,
    pub md5: String,
    pub pack_size_mb: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineUpdateCheck {
    pub installed_version: Option<String>,
    pub latest: EngineReleaseInfo,
    pub update_available: bool,
    pub supported: bool,
}

const PINNED_VERSION: &str = "1.41.2";
const PINNED_URL: &str = "https://www.tiktok.com/tos-live-studio/releases/979472295/1.41.2/win32-x64/tiktok_live_studio-1.41.2-x64.exe";

fn pinned_release() -> EngineReleaseInfo {
    EngineReleaseInfo {
        version: PINNED_VERSION.into(),
        url: PINNED_URL.into(),
        md5: "c31a4353dbf7b41cd6d630b54106cbd5".into(),
        pack_size_mb: 820,
    }
}

impl EngineUpdateCheck {
    pub fn is_browser_repair(&self) -> bool {
        self.update_available
            && self.supported
            && self.installed_version.as_deref() == Some(self.latest.version.as_str())
    }

    /// A phased rollout can advertise a newer ABI than Lite supports.
    pub fn for_install(mut self) -> Self {
        if !self.supported {
            self.latest = pinned_release();
            self.supported = is_supported_runtime_version(&self.latest.version);
            self.update_available = false;
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineDownloadProgress {
    pub stage: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub files_done: usize,
    pub files_total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NsisEngineFile {
    pub rel_path: String,
    pub db_offset: u64,
    pub comp_span: u64,
    pub temp_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NsisManifest {
    pub db_abs_base: u64,
    pub files: Vec<NsisEngineFile>,
    pub total_download_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeBatch {
    pub abs_start: u64,
    pub abs_end_inclusive: u64,
    pub file_indices: Vec<usize>,
}

/// Validates that a URL is HTTPS, has a non-empty path, and belongs to an official TikTok / ByteDance release domain.
pub fn is_allowed_tiktok_release_url(url: &str) -> bool {
    let trimmed = url.trim();
    let Some(rest) = trimmed.strip_prefix("https://") else {
        return false;
    };
    let Some(slash_idx) = rest.find('/') else {
        return false;
    };
    let authority = &rest[..slash_idx];
    if authority.contains('?') || authority.contains('#') || authority.contains('@') {
        return false;
    }
    let path = &rest[slash_idx..];
    if path.len() <= 1 {
        return false;
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    ALLOWED_DOWNLOAD_HOST_SUFFIXES
        .iter()
        .any(|suf| host.ends_with(suf) || host == suf[1..])
}

/// Parses TikTok's official `/service/settings/v3/` JSON response into an `EngineReleaseInfo`.
pub fn parse_tiktok_settings_release(raw_json: &str) -> Result<EngineReleaseInfo, String> {
    let root: Value =
        serde_json::from_str(raw_json).map_err(|e| format!("Invalid TikTok settings JSON: {e}"))?;
    let settings = root
        .get("data")
        .and_then(|d| d.get("settings"))
        .ok_or_else(|| "Missing data.settings in TikTok update response".to_string())?;

    for key in [
        "live_studio_upgrade_windows",
        "live_studio_downloader_windows",
    ] {
        let Some(entry) = settings.get(key) else {
            continue;
        };
        let enabled = entry.get("enable").and_then(Value::as_bool).unwrap_or(true);
        let version = entry
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let url = entry
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if enabled && parse_semver_tuple(&version).is_some() && is_allowed_tiktok_release_url(&url)
        {
            let md5 = entry
                .get("md5")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let pack_size_mb = entry.get("pack_size").and_then(Value::as_u64).unwrap_or(0);
            return Ok(EngineReleaseInfo {
                version,
                url,
                md5,
                pack_size_mb,
            });
        }
    }
    Err("No valid Windows TikTok LIVE Studio release found in server response".into())
}

/// Decides whether a relative path inside the TikTok LIVE Studio installer is needed for the
/// lean headless standalone engine (`Some(temp_only)` -> `true` for `main-bundle.js` which is
/// deleted immediately after extracting `mediasdk_proto.json`).
pub fn classify_engine_file(rel_slash: &str) -> Option<bool> {
    let clean = rel_slash.trim_start_matches('/');
    if clean.is_empty() || clean.contains("..") {
        return None;
    }
    let low = clean.to_ascii_lowercase();
    let (dir_low, base_low) = match low.rsplit_once('/') {
        Some((d, b)) => (d, b),
        None => ("", low.as_str()),
    };

    if dir_low.is_empty() {
        if EXCLUDED_TOP_LEVEL.contains(&base_low) || base_low.starts_with("license.") {
            return None;
        }
        if EXCLUDED_TOP_EXT.iter().any(|ext| base_low.ends_with(ext)) {
            return None;
        }
        return Some(false);
    }

    if low == "locales/en-us.pak"
        || low == "resources/app/assets/icon.ico"
        || low == "resources/app/static/sound/coins.wav"
        || low == "resources/app/static/sound/ding.wav"
    {
        return Some(false);
    }
    if low == "resources/app/electron/main-bundle.js" {
        return Some(true);
    }
    if low.starts_with("data/") {
        return Some(false);
    }
    if let Some(sub) = low.strip_prefix("resources/app/electron/sdk/lib/") {
        // MediaSDK_Server imports castmate.dll at startup even without a casting source.
        // Keep the SDK's root libraries together; only the plug-ins and drivers are optional.
        if !sub.contains('/') {
            return Some(false);
        }
        if classify_mobile_casting_file(clean) || camera_file(clean) {
            return None;
        }
        if sub.starts_with("ttlh_module/")
            || sub.starts_with("camera/")
            || sub.starts_with("mediasdk_v2/rtcsdk_res/")
        {
            return Some(false);
        }
        if let Some(v2_sub) = sub.strip_prefix("mediasdk_v2/") {
            if !v2_sub.contains('/') {
                return Some(false);
            }
            if let Some(plug_sub) = v2_sub.strip_prefix("plugins/")
                && !plug_sub.contains('/')
                && !EXCLUDED_MEDIASDK_PLUGINS.contains(&base_low)
            {
                return Some(false);
            }
        }
    }
    None
}

// Offer the matching signed package even when the public rollout has moved
// beyond the supported SDK. This is an opt-in update, never a boot prerequisite.
pub(crate) fn browser_repair_offer(project_root: &Path) -> Option<EngineUpdateCheck> {
    if browser_support_ready(&project_root.join(".runtime")) {
        return None;
    }
    let installed = ready_runtime_version(project_root)?;
    (installed == PINNED_VERSION).then(|| EngineUpdateCheck {
        installed_version: Some(installed),
        latest: pinned_release(),
        update_available: true,
        supported: true,
    })
}

/// Checks for a local repair or a newer official Windows engine.
pub fn check_latest_tiktok_engine(project_root: &Path) -> Result<EngineUpdateCheck, String> {
    check_engine_release(project_root, &AtomicBool::new(false))
}

pub fn check_engine_release(
    project_root: &Path,
    cancel: &AtomicBool,
) -> Result<EngineUpdateCheck, String> {
    check_cancelled(cancel)?;
    if let Some(repair) = browser_repair_offer(project_root) {
        return Ok(repair);
    }
    let installed_version = staged_runtime_version(project_root);
    let query_ver = installed_version.as_deref().unwrap_or("1.40.0");
    let mut last_err = String::new();

    for host in SETTINGS_HOSTS {
        check_cancelled(cancel)?;
        let url = format!(
            "{host}/service/settings/v3/?caller_name=live_studio_upgrade_windows&aid=8311&device_platform=win&version_code={query_ver}"
        );
        match winhttp_client::https_get_bytes(&url, None, Some(cancel), |_| {}) {
            Ok((200, bytes)) => {
                let text = String::from_utf8_lossy(&bytes);
                match parse_tiktok_settings_release(&text) {
                    Ok(latest) => {
                        let supported = is_supported_runtime_version(&latest.version);
                        let newer = match (
                            installed_version.as_deref().and_then(parse_semver_tuple),
                            parse_semver_tuple(&latest.version),
                        ) {
                            (Some(cur), Some(new_v)) => new_v > cur,
                            (None, Some(_)) => true,
                            _ => false,
                        };
                        // Never mark an unsupported TikTok version as an available auto-update
                        let update_available = supported && newer;
                        return Ok(EngineUpdateCheck {
                            installed_version,
                            latest,
                            update_available,
                            supported,
                        });
                    }
                    Err(e) => last_err = e,
                }
            }
            Ok((status, _)) => last_err = format!("HTTP {status} from {host}"),
            Err(e) => last_err = e,
        }
    }

    Err(format!("Failed to check TikTok engine updates: {last_err}"))
}

fn check_cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::SeqCst) {
        return Err("Download cancelled".into());
    }
    Ok(())
}

fn copy_bridge_entry(src: &Path, dst: &Path) -> Result<(), String> {
    if is_reparse_point(src) || is_reparse_point(dst) {
        return Err(format!(
            "Refusing to copy a linked bridge path: {}",
            src.display()
        ));
    }
    if src.is_dir() {
        std::fs::create_dir_all(dst).map_err(|e| format!("Creating {}: {e}", dst.display()))?;
        let entries =
            std::fs::read_dir(src).map_err(|e| format!("Reading {}: {e}", src.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("Reading {}: {e}", src.display()))?;
            copy_bridge_entry(&entry.path(), &dst.join(entry.file_name()))?;
        }
    } else {
        std::fs::copy(src, dst)
            .map_err(|e| format!("Copying {} to {}: {e}", src.display(), dst.display()))?;
    }
    Ok(())
}

pub(crate) fn copy_bridge(project_root: &Path, app_dst: &Path) -> Result<(), String> {
    let src = project_root.join("bridge/app");
    for name in [
        "bridge.js",
        "protocol_core.js",
        "browser_source_preload.js",
        "rpc",
        "protocol",
        "runtime",
    ] {
        copy_bridge_entry(&src.join(name), &app_dst.join(name))?;
    }
    if !app_dst
        .join("node_modules/protobufjs/package.json")
        .is_file()
    {
        copy_bridge_entry(&src.join("node_modules"), &app_dst.join("node_modules"))?;
    }
    Ok(())
}

// Stored outside .runtime so an engine replacement or deferred first install retains the choice.
pub const INSTALL_MARKER: &str = ".studio-lite-install";

pub fn installed_start_menu_preference(project_root: &Path) -> Option<bool> {
    match std::fs::read(project_root.join(INSTALL_MARKER))
        .ok()?
        .as_slice()
    {
        b"start-menu=0" => Some(false),
        b"start-menu=1" => Some(true),
        _ => None,
    }
}

/// Creates or refreshes both the Windows Start Menu shortcut (so pressing the Windows key and
/// searching "TikTok Rust Lite" finds the app with its supplied icon) and the local
/// shortcut in `project_root`. Uses a stamp file so subsequent launches take <0.1 ms with zero
/// PowerShell spawn unless the exe moved or the Start Menu shortcut was deleted.
pub fn ensure_windows_start_menu_shortcut(project_root: &Path) {
    #[cfg(target_os = "windows")]
    {
        let target_exe = std::env::current_exe()
            .ok()
            .filter(|p| {
                p.is_file()
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.eq_ignore_ascii_case("tiktok-rust-lite.exe"))
            })
            .unwrap_or_else(|| {
                let root_exe = project_root.join("tiktok-rust-lite.exe");
                if root_exe.is_file() {
                    root_exe
                } else {
                    project_root
                        .join("target")
                        .join("release")
                        .join("tiktok-rust-lite.exe")
                }
            });
        if !target_exe.is_file() {
            return;
        }
        let icon = project_root.join("assets").join("tiktok-rust-lite.ico");
        let legacy_target = project_root.join("tiktok-studio-lite.exe");
        let local_lnk = project_root.join("TikTok Rust Lite.lnk");
        let start_menu_lnk = std::env::var_os("APPDATA")
            .filter(|_| installed_start_menu_preference(project_root) != Some(false))
            .map(|appdata| {
                PathBuf::from(appdata)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Start Menu")
                    .join("Programs")
                    .join("TikTok Rust Lite.lnk")
            });
        let legacy_local_lnk = project_root.join("TikTok LIVE Studio Lite.lnk");
        let legacy_start_menu_lnk = std::env::var_os("APPDATA").map(|appdata| {
            PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join("TikTok LIVE Studio Lite.lnk")
        });

        let stamp_path = project_root.join(".runtime").join(".shortcut_stamp");
        let expected_stamp = format!(
            "{}|{}|{}|{}",
            target_exe.display(),
            icon.is_file(),
            local_lnk.display(),
            start_menu_lnk
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        );
        let start_menu_ok = start_menu_lnk.as_ref().is_none_or(|p| p.is_file());
        let legacy_links_exist = legacy_local_lnk.is_file()
            || legacy_start_menu_lnk.as_ref().is_some_and(|p| p.is_file());
        if start_menu_ok
            && local_lnk.is_file()
            && !legacy_links_exist
            && std::fs::read_to_string(&stamp_path)
                .map(|s| s.trim() == expected_stamp)
                .unwrap_or(false)
        {
            return;
        }

        let esc = |p: &Path| p.to_string_lossy().replace('\'', "''");
        let mut ps = format!(
            "$Wsh = New-Object -ComObject WScript.Shell; \
             $legacyTargets = @('{}','{}'); \
             foreach ($p in @('{}','{}')) {{ \
               if ($p -and (Test-Path -LiteralPath $p)) {{ \
                 $old = $Wsh.CreateShortcut($p); \
                 if ($legacyTargets -contains $old.TargetPath) {{ Remove-Item -LiteralPath $p -Force }} \
               }} \
             }}; \
             $make = {{ param($p) \
               $d = Split-Path -Parent $p; \
               if ($d -and -not (Test-Path $d)) {{ New-Item -ItemType Directory -Force -Path $d | Out-Null }}; \
               $L = $Wsh.CreateShortcut($p); \
               $L.TargetPath = '{}'; \
               $L.WorkingDirectory = '{}'; \
               $L.Description = 'TikTok Rust Lite'; \
               if (Test-Path '{}') {{ $L.IconLocation = '{},0' }}; \
               $L.Save() \
             }}; \
             & $make '{}'",
            esc(&target_exe),
            esc(&legacy_target),
            esc(&legacy_local_lnk),
            esc(legacy_start_menu_lnk.as_deref().unwrap_or(Path::new(""))),
            esc(&target_exe),
            esc(project_root),
            esc(&icon),
            esc(&icon),
            esc(&local_lnk),
        );
        if let Some(sm) = &start_menu_lnk {
            ps.push_str(&format!("; & $make '{}'", esc(sm)));
        }
        let mut cmd = Command::new("powershell");
        crate::hide_console_window(&mut cmd);
        if let Ok(st) = cmd
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            && st.success()
        {
            let _ = std::fs::write(&stamp_path, expected_stamp);
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = project_root;
}

fn require_browser_support(stage: &Path) -> Result<(), String> {
    if !browser_support_ready(stage) {
        return Err("Incomplete Browser Source package; installation not activated.".into());
    }
    Ok(())
}

fn publish_browser_support(stage: &Path, rt: &Path, cancel: &AtomicBool) -> Result<(), String> {
    require_browser_support(stage)?;
    for file in BROWSER_FILES {
        let dst = rt.join(file);
        if dst.is_dir()
            || dst
                .ancestors()
                .take_while(|p| p.starts_with(rt))
                .any(is_reparse_point)
        {
            return Err(format!(
                "Unsafe Browser Source destination: {}",
                dst.display()
            ));
        }
    }
    check_cancelled(cancel)?;
    // Same-version replacements only. Each rename publishes a complete signed DLL;
    // an interruption before the plug-in arrives leaves a retryable legacy engine.
    for file in BROWSER_FILES {
        std::fs::rename(stage.join(file), rt.join(file))
            .map_err(|e| format!("Installing {file}: {e}"))?;
    }
    Ok(())
}

pub struct PreparedBrowserRepair {
    stage: StagingDirGuard,
    runtime: PathBuf,
}

impl PreparedBrowserRepair {
    pub fn activate(self, cancel: &AtomicBool) -> Result<(), String> {
        publish_browser_support(&self.stage.path, &self.runtime, cancel)
    }
}

/// Stage just the missing browser support before Setup commits an existing engine.
pub fn prepare_browser_repair(
    project_root: &Path,
    cancel: &AtomicBool,
    on_progress: impl FnMut(EngineDownloadProgress),
) -> Result<Option<PreparedBrowserRepair>, String> {
    if browser_repair_offer(project_root).is_none() {
        return Ok(None);
    }
    check_cancelled(cancel)?;
    let (manifest, hashes) = download::load_manifest(PINNED_URL, cancel, |path| {
        BROWSER_FILES
            .iter()
            .any(|p| path.eq_ignore_ascii_case(p))
            .then_some(false)
    })?;
    let stage = project_root.join(format!(".browser_staging-{}", std::process::id()));
    let guard = download::prepare_stage(&stage)?;
    download::stage_files(
        PINNED_URL,
        manifest,
        &hashes,
        &stage,
        cancel,
        "Downloading Browser Source...",
        on_progress,
    )?;
    require_browser_support(&stage)?;
    crate::authenticode::verify_staged_directory_authenticode(&stage, true, cancel)?;
    Ok(Some(PreparedBrowserRepair {
        stage: guard,
        runtime: project_root.join(".runtime"),
    }))
}

pub fn install_or_update_engine_from_cdn(
    project_root: &Path,
    release: &EngineReleaseInfo,
    cancel: &AtomicBool,
    on_progress: impl FnMut(EngineDownloadProgress),
) -> Result<String, String> {
    // Do not swap a working same-version engine: that would remove Mobile
    // Casting, its driver marker, and other independently installed extensions.
    if release.version == PINNED_VERSION
        && release.url == PINNED_URL
        && ready_runtime_version(project_root).as_deref() == Some(PINNED_VERSION)
    {
        if let Some(repair) = prepare_browser_repair(project_root, cancel, on_progress)? {
            repair.activate(cancel)?;
        }
        return Ok(release.version.clone());
    }
    prepare_engine_from_cdn(project_root, project_root, release, cancel, on_progress)?
        .activate(cancel)?;
    ensure_windows_start_menu_shortcut(project_root);
    Ok(release.version.clone())
}

pub struct PreparedEngine<'a> {
    project_root: &'a Path,
    stage: StagingDirGuard,
}

/// The bare `tiktok-rust-lite.exe` is not a complete package: engine setup
/// needs the bridge, the protobuf schema extractor, and protobufjs beside it
/// (all shipped by the Setup installer). Fail before downloading the engine
/// with an actionable message instead of a cryptic Node loader error after
/// the download finishes.
fn require_complete_payload(payload_root: &Path) -> Result<(), String> {
    let required = [
        "bridge/app/bridge.js",
        "bridge/app/protocol_core.js",
        "bridge/app/browser_source_preload.js",
        "bridge/app/runtime/preview_surface.js",
        "bridge/app/node_modules/protobufjs/package.json",
        "bridge/app/node_modules/protobufjs/index.js",
        "bridge/app/node_modules/long/package.json",
        "scripts/extract_mediasdk_proto.js",
    ];
    let missing: Vec<&str> = required
        .into_iter()
        .filter(|rel| {
            !payload_root
                .join(rel.replace('/', std::path::MAIN_SEPARATOR_STR))
                .is_file()
        })
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Incomplete TikTok Rust Lite package (missing {}). \
             The bare exe cannot install the TikTok engine by itself; \
             run TikTok-Rust-Lite-Setup instead so the bridge and its \
             supporting files are installed beside the app.",
            missing.join(", ")
        ))
    }
}

/// Verify the engine with the bridge being installed, without changing the active installation.
pub fn prepare_engine_from_cdn<'a>(
    project_root: &'a Path,
    payload_root: &Path,
    release: &EngineReleaseInfo,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(EngineDownloadProgress),
) -> Result<PreparedEngine<'a>, String> {
    if !is_allowed_tiktok_release_url(&release.url) {
        return Err(format!("Refused non-TikTok release URL: {}", release.url));
    }
    validate_runtime_version(Some(&release.version))?;
    require_complete_payload(payload_root)?;

    on_progress(EngineDownloadProgress {
        stage: format!("Reading TikTok LIVE v{} manifest...", release.version),
        downloaded_bytes: 0,
        total_bytes: 0,
        files_done: 0,
        files_total: 0,
    });

    check_cancelled(cancel)?;
    // Independently installed optional packs survive an engine update, the
    // same way Camera Support already does.
    let keep_camera = is_camera_installed(project_root);
    let keep_packs: Vec<&'static str> = CDN_EXTENSION_PACKS
        .iter()
        .map(|pack| pack.id)
        .filter(|id| is_cdn_pack_installed(project_root, id))
        .collect();
    let classifier = |path: &str| {
        classify_engine_file(path)
            .or_else(|| (keep_camera && camera_file(path)).then_some(false))
            .or_else(|| {
                keep_packs
                    .iter()
                    .any(|id| classify_cdn_pack_file(id, path))
                    .then_some(false)
            })
    };
    let (manifest, hashes) = download::load_manifest(&release.url, cancel, classifier)?;
    let files_total = manifest.files.len();
    if !manifest.files.iter().any(|f| f.temp_only) {
        return Err(
            "TikTok package is missing main-bundle.js; cannot verify MediaSDK schema".into(),
        );
    }
    let staging_dir = project_root.join(format!(".runtime_staging-{}", std::process::id()));
    let staging_guard = download::prepare_stage(&staging_dir)?;
    let total_batch_bytes = download::stage_files(
        &release.url,
        manifest,
        &hashes,
        &staging_dir,
        cancel,
        &format!("Downloading TikTok engine v{}...", release.version),
        &mut on_progress,
    )?;
    require_browser_support(&staging_dir)?;
    let files_done = files_total;
    // Verify Windows Authenticode signatures fail-closed on EVERY staged `.exe` and `.dll`
    // BEFORE running `TikTok LIVE Studio.exe` to extract the protobuf schema or committing into
    // `.runtime`. On any failure, `staging_guard` deletes `.runtime_staging` automatically and
    // leaves the existing valid `.runtime` untouched.
    on_progress(EngineDownloadProgress {
        stage: "Verifying digital signatures (Authenticode)...".into(),
        downloaded_bytes: total_batch_bytes,
        total_bytes: total_batch_bytes,
        files_done,
        files_total,
    });
    check_cancelled(cancel)?;
    crate::authenticode::verify_staged_directory_authenticode(&staging_dir, true, cancel)?;
    check_cancelled(cancel)?;

    // 4. Populate headless bridge app & extract MediaSDK protobuf schema from temp main-bundle.js
    on_progress(EngineDownloadProgress {
        stage: "Extracting MediaSDK protocol schema...".into(),
        downloaded_bytes: total_batch_bytes,
        total_bytes: total_batch_bytes,
        files_done,
        files_total,
    });

    let app_dst = staging_dir.join("resources").join("app");
    let proto_dst_dir = app_dst.join("proto");
    std::fs::create_dir_all(&proto_dst_dir)
        .map_err(|e| format!("Failed creating app/proto dir: {e}"))?;

    let runtime_pkg = serde_json::to_string_pretty(&json!({
        "name": "TikTok LIVE Studio",
        "version": release.version,
        "private": true,
        "main": "bridge.js"
    }))
    .unwrap_or_default();
    std::fs::write(app_dst.join("package.json"), runtime_pkg)
        .map_err(|e| format!("Failed writing runtime package.json: {e}"))?;

    check_cancelled(cancel)?;
    copy_bridge(payload_root, &app_dst)?;
    check_cancelled(cancel)?;

    let proto_runtime_file = proto_dst_dir.join("mediasdk_proto.json");
    {
        let mb_path = staging_dir.join("_tmp_main_bundle.js");
        let extractor = payload_root
            .join("scripts")
            .join("extract_mediasdk_proto.js");
        let staged_exe = staging_dir.join("TikTok LIVE Studio.exe");
        let mut cmd = Command::new(&staged_exe);
        crate::hide_console_window(&mut cmd);
        let cur_path = std::env::var("PATH").unwrap_or_default();
        let output = cmd
            .args([
                extractor.to_string_lossy().as_ref(),
                mb_path.to_string_lossy().as_ref(),
                proto_runtime_file.to_string_lossy().as_ref(),
            ])
            .env("ELECTRON_RUN_AS_NODE", "1")
            .env("__COMPAT_LAYER", "RunAsInvoker")
            .env(
                "NODE_PATH",
                format!(
                    "{};{}",
                    app_dst.join("node_modules").display(),
                    payload_root.join("bridge/app/node_modules").display()
                ),
            )
            .current_dir(&staging_dir)
            .env("PATH", format!("{};{cur_path}", staging_dir.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("Failed running schema extractor: {e}"))?;
        // Remove temporary main-bundle.js immediately so zero OG bundle bloat remains on disk
        check_cancelled(cancel)?;
        std::fs::remove_file(&mb_path)
            .map_err(|e| format!("Removing temporary engine bundle: {e}"))?;
        if !output.status.success() || !proto_runtime_file.is_file() {
            // Keep enough stderr to show the real Node error (e.g. the
            // "Cannot find module ..." line) after the crash-reporter noise.
            let stderr_snip = String::from_utf8_lossy(&output.stderr)
                .trim()
                .chars()
                .take(600)
                .collect::<String>();
            let code_desc = output
                .status
                .code()
                .map(|c| format!("0x{:08X}", c as u32))
                .unwrap_or_else(|| "unknown".into());
            let detail = if stderr_snip.is_empty() {
                format!("exit={code_desc}")
            } else {
                format!("exit={code_desc}: {stderr_snip}")
            };
            return Err(format!(
                "Failed extracting MediaSDK protobuf schema ({detail})"
            ));
        }
    }

    let marker = serde_json::to_string_pretty(&json!({
        "sourceDir": format!("cdn:{}", release.url),
        "version": release.version,
        "md5": release.md5,
        "standalone": true
    }))
    .unwrap_or_default();
    std::fs::write(staging_dir.join(".staged_source.json"), marker)
        .map_err(|e| format!("Failed writing .staged_source.json: {e}"))?;

    if !runtime_files_ready(&staging_dir) {
        return Err(
            "Incomplete TikTok LIVE engine or MediaSDK schema; installation not activated.".into(),
        );
    }
    on_progress(EngineDownloadProgress {
        stage: "Finalizing standalone engine...".into(),
        downloaded_bytes: total_batch_bytes,
        total_bytes: total_batch_bytes,
        files_done,
        files_total,
    });

    check_cancelled(cancel)?;
    Ok(PreparedEngine {
        project_root,
        stage: staging_guard,
    })
}

pub fn is_studio_runtime(rt: &Path) -> bool {
    !is_reparse_point(rt)
        && ((rt.join("TikTok LIVE Studio.exe").is_file()
            && rt.join("resources/app/bridge.js").is_file())
            || std::fs::read_to_string(rt.join(".staged_source.json"))
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(s.trim_start_matches('\u{feff}')).ok())
                .is_some_and(|m| m["standalone"] == true && m["version"].is_string()))
}

impl PreparedEngine<'_> {
    pub fn activate(mut self, cancel: &AtomicBool) -> Result<(), String> {
        let runtime = self.project_root.join(".runtime");
        let old = self
            .project_root
            .join(format!(".runtime_old-{}", std::process::id()));
        let replace = runtime
            .try_exists()
            .map_err(|e| format!("Checking .runtime: {e}"))?;
        if is_reparse_point(&runtime)
            || (replace
                && !is_studio_runtime(&runtime)
                && std::fs::read_dir(&runtime)
                    .map_err(|e| format!("Reading .runtime: {e}"))?
                    .next()
                    .is_some())
        {
            return Err("The .runtime folder contains an unknown installation. Move it before installing the engine.".into());
        }
        check_cancelled(cancel)?;
        cleanup_stale_staged_runtime_processes(self.project_root);
        // Last cancellation point. Once the first rename succeeds, finish or roll back.
        check_cancelled(cancel)?;
        if replace {
            std::fs::rename(&runtime, &old).map_err(|e| {
                format!("Close running engine before updating (.runtime locked): {e}")
            })?;
        }
        if let Err(e) = std::fs::rename(&self.stage.path, &runtime) {
            if replace {
                std::fs::rename(&old, &runtime).map_err(|rollback| {
                    format!(
                        "Activating engine: {e}. Could not restore {}: {rollback}",
                        old.display()
                    )
                })?;
            }
            return Err(format!("Failed activating new .runtime: {e}"));
        }
        self.stage.mark_committed();
        if replace {
            std::fs::remove_dir_all(&old)
                .map_err(|e| format!("Removing {}: {e}", old.display()))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bootstrap_uses_a_supported_package_during_a_newer_rollout() {
        let check = EngineUpdateCheck {
            installed_version: Some("1.42.0".into()),
            latest: EngineReleaseInfo {
                version: "1.42.0".into(),
                url: "https://www.tiktok.com/unsupported.exe".into(),
                md5: String::new(),
                pack_size_mb: 0,
            },
            supported: false,
            update_available: false,
        };
        let install = check.for_install();
        assert!(install.supported);
        assert!(is_allowed_tiktok_release_url(&install.latest.url));
        assert!(
            install
                .latest
                .url
                .contains(&format!("/{}/", install.latest.version))
        );
        assert!(validate_runtime_version(Some(&install.latest.version)).is_ok());
        assert_eq!(install.clone().for_install(), install);
    }

    #[test]
    fn parses_official_tiktok_settings_release_and_rejects_untrusted_hosts() {
        let sample = r#"{
            "data": {
                "settings": {
                    "live_studio_downloader_windows": {
                        "enable": true,
                        "pack_size": 820,
                        "md5": "c31a4353dbf7b41cd6d630b54106cbd5",
                        "url": "https://www.tiktok.com/tos-live-studio/releases/979472295/1.41.2/win32-x64/tiktok_live_studio-1.41.2-x64.exe",
                        "version": "1.41.2"
                    }
                }
            }
        }"#;
        let rel = parse_tiktok_settings_release(sample).expect("parse valid release");
        assert_eq!(rel.version, "1.41.2");
        assert_eq!(rel.pack_size_mb, 820);
        assert!(is_allowed_tiktok_release_url(&rel.url));
        assert!(!is_allowed_tiktok_release_url(
            "http://www.tiktok.com/a.exe"
        ));
        assert!(!is_allowed_tiktok_release_url("https://evil.example/a.exe"));
    }

    #[test]
    fn engine_file_classifier_keeps_core_standalone_files_and_strips_all_bloat() {
        assert_eq!(classify_engine_file("TikTok LIVE Studio.exe"), Some(false));
        assert_eq!(
            classify_engine_file("tt_crash_reporter_dylib.dll"),
            Some(false)
        );
        assert_eq!(classify_engine_file("ttnet.json"), Some(false));
        assert_eq!(
            classify_engine_file("capture_service_client.dll"),
            Some(false)
        );
        assert_eq!(classify_engine_file("locales/en-US.pak"), Some(false));
        assert_eq!(classify_engine_file("data/icudtl.dat"), Some(false));
        assert_eq!(
            classify_engine_file("resources/app/assets/icon.ico"),
            Some(false)
        );
        assert_eq!(
            classify_engine_file("resources/app/electron/main-bundle.js"),
            Some(true)
        );
        assert_eq!(
            classify_engine_file("resources/app/electron/sdk/lib/MediaSDK_V2/MediaSDK_Server.exe"),
            Some(false)
        );
        assert_eq!(
            classify_engine_file("resources/app/electron/sdk/lib/ttlh_module/ttlh.dll"),
            Some(false)
        );
        assert_eq!(
            classify_engine_file("resources/app/electron/sdk/lib/camera/cam.dll"),
            Some(false)
        );
        assert_eq!(
            classify_engine_file("resources/app/electron/sdk/lib/MediaSDK_V2/RTCSDK_RES/a.bin"),
            Some(false)
        );
        assert_eq!(
            classify_engine_file(
                "resources/app/electron/sdk/lib/MediaSDK_V2/plugins/win_capture.dll"
            ),
            Some(false)
        );

        for file in [
            "fav_visual_source.dll",
            "image_visual_source.dll",
            "browser_visual_source.dll",
        ] {
            let path = format!("resources/app/electron/sdk/lib/MediaSDK_V2/plugins/{file}");
            assert_eq!(classify_engine_file(&path), Some(false));
        }

        // Bloat must be excluded
        assert_eq!(classify_engine_file("lynx.dll"), None);
        assert_eq!(classify_engine_file("tt_crash_reporter.exe"), None);
        assert_eq!(classify_engine_file("locales/fr.pak"), None);
        assert_eq!(
            classify_engine_file("resources/app/static/js/main.js"),
            None
        );
        assert_eq!(
            classify_engine_file("resources/app/electron/aisdk/a.dll"),
            None
        );
        for path in [
            CAMERA_FILTER,
            CAMERA_EFFECT,
            "resources/app/electron/sdk/lib/MediaSDK_V2/libeffect/models/beauty.bin",
        ] {
            // Base engine installs exclude 135 MB Camera Support (`libeffect` + `CAMERA_FILTER`).
            assert_eq!(classify_engine_file(path), None);
            assert!(camera_file(path));
            // Engine updates preserve Camera Support only when the user already installed it.
            assert_eq!(classify_engine_or_camera_file(path), Some(false));
        }
        assert_eq!(classify_engine_or_camera_file("lynx.dll"), None);
        assert_eq!(
            classify_engine_or_camera_file(
                "resources/app/electron/sdk/lib/MediaSDK_V2/plugins/bytelink_visual_source.dll"
            ),
            None
        );
        for suffix in [
            "acast.dll",
            "QCast.dll",
            "castmate.dll",
            "mDNSResponderDLL.dll",
        ] {
            let path = format!("resources/app/electron/sdk/lib/{suffix}");
            assert_eq!(classify_engine_file(&path), Some(false));
        }
        for suffix in [
            "camera/CastMateAppVirtualCamera.dll",
            "MediaSDK_V2/plugins/bytelink_visual_source.dll",
            "wired/libusb-1.0.dll",
        ] {
            let path = format!("resources/app/electron/sdk/lib/{suffix}");
            assert!(classify_mobile_casting_file(&path));
            assert_eq!(classify_engine_file(&path), None);
        }
        assert_eq!(
            classify_engine_file(
                "resources/app/electron/sdk/lib/MediaSDK_V2/plugins/effect_universal_canvas_filter.dll"
            ),
            None
        );

        // Optional CDN extension packs carved out of the same TikTok package
        assert!(classify_cdn_pack_file(
            "scene-transitions",
            "resources/app/electron/sdk/lib/MediaSDK_V2/plugins/effect_universal_canvas_filter.dll"
        ));
        assert!(classify_cdn_pack_file(
            "graffiti-source",
            "resources/app/electron/sdk/lib/MediaSDK_V2/plugins/graffiti_visual_source.dll"
        ));
        assert!(classify_cdn_pack_file(
            "browser-source",
            "resources/app/electron/sdk/lib/MediaSDK_V2/plugins/browser_visual_source.dll"
        ));
        assert!(classify_cdn_pack_file(
            "browser-source",
            "capture_service_client.dll"
        ));
        assert!(classify_cdn_pack_file("language-pack", "locales/id.pak"));
        assert!(!classify_cdn_pack_file(
            "language-pack",
            "locales/en-US.pak"
        ));
        assert!(!classify_cdn_pack_file(
            "language-pack",
            "locales/sub/fr.pak"
        ));
        assert!(!classify_cdn_pack_file("scene-transitions", "lynx.dll"));
        assert!(!classify_cdn_pack_file("unknown-pack", "locales/id.pak"));
        assert!(!classify_cdn_pack_file(
            "language-pack",
            "../locales/id.pak"
        ));

        // Optional Mobile Casting pack classifier
        assert!(classify_mobile_casting_file(
            "resources/app/electron/sdk/lib/wired/libusb-1.0.dll"
        ));
        assert!(classify_mobile_casting_file(
            "resources/app/electron/sdk/lib/wired/zadig.exe"
        ));
        assert!(classify_mobile_casting_file(
            "resources/app/electron/sdk/lib/acast.dll"
        ));
        assert!(classify_mobile_casting_file(
            "resources/app/electron/sdk/lib/MediaSDK_V2/plugins/bytelink_visual_source.dll"
        ));
        assert!(!classify_mobile_casting_file("lynx.dll"));
        assert!(!classify_mobile_casting_file(
            "resources/app/static/image/ios.png"
        ));
    }

    #[test]
    fn range_coalescer_batches_adjacent_files_and_skips_large_bloat_gaps() {
        let manifest = NsisManifest {
            db_abs_base: 1000,
            files: vec![
                NsisEngineFile {
                    rel_path: "a.dll".into(),
                    db_offset: 0,
                    comp_span: 1000,
                    temp_only: false,
                },
                NsisEngineFile {
                    rel_path: "b.dll".into(),
                    db_offset: 5000, // 4 KB gap -> coalesced
                    comp_span: 2000,
                    temp_only: false,
                },
                NsisEngineFile {
                    rel_path: "c.dll".into(),
                    db_offset: 5_000_000, // ~5 MB bloat gap -> new batch
                    comp_span: 3000,
                    temp_only: false,
                },
            ],
            total_download_bytes: 6000,
        };
        let batches = coalesce_range_batches(&manifest, 192 * 1024, 12 * 1024 * 1024);
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0].abs_start, 1000);
        assert_eq!(batches[0].abs_end_inclusive, 1000 + 7000 - 1);
        assert_eq!(batches[0].file_indices, vec![0, 1]);
        assert_eq!(batches[1].abs_start, 1000 + 5_000_000);
        assert_eq!(batches[1].file_indices, vec![2]);
    }

    #[test]
    fn md5_manifest_verifies_matching_files_rejects_mismatch_and_fails_closed_on_missing() {
        // MD5("hello engine") = 5d0217b7e51d20b67e79a26d437c6677 (computed dynamically to avoid typos)
        let exe_bytes = b"fake-tiktok-live-studio-binary";
        let dll_bytes = b"fake-mediasdk-plugin-bytes";
        let hex_md5 = |data: &[u8]| -> String {
            let mut s = String::with_capacity(32);
            for b in Md5::digest(data) {
                use std::fmt::Write;
                let _ = write!(&mut s, "{b:02x}");
            }
            s
        };
        let exe_hash = hex_md5(exe_bytes);
        let dll_hash = hex_md5(dll_bytes);

        let raw = format!(
            r#"{{
                "criticalFiles": ["TikTok LIVE Studio.exe"],
                "files": {{
                    "TikTok LIVE Studio.exe": "{exe_hash}",
                    "resources\\app\\electron\\sdk\\lib\\MediaSDK_Server.exe": "{}"
                }}
            }}"#,
            dll_hash.to_ascii_uppercase()
        );
        let manifest = Md5Manifest::parse(raw.as_bytes()).expect("parse valid md5.json");
        assert_eq!(manifest.len(), 2);

        // 1. Exact match (both root and Windows-backslash nested path, case-insensitive)
        assert!(
            manifest
                .verify_file_bytes("TikTok LIVE Studio.exe", exe_bytes)
                .is_ok()
        );
        assert!(
            manifest
                .verify_file_bytes(
                    "resources/app/electron/sdk/lib/MediaSDK_Server.exe",
                    dll_bytes
                )
                .is_ok()
        );

        // 2. Hash mismatch -> fail closed
        let mut tampered = exe_bytes.to_vec();
        tampered[0] ^= 0xFF;
        let mismatch_err = manifest
            .verify_file_bytes("TikTok LIVE Studio.exe", &tampered)
            .expect_err("tampered bytes must fail MD5 verification");
        assert!(
            mismatch_err.contains("MD5 mismatch"),
            "unexpected error: {mismatch_err}"
        );

        // 3. Missing entry -> fail closed for normal binaries/DLLs
        let missing_err = manifest
            .verify_file_bytes("resources/app/electron/sdk/lib/evil.dll", b"payload")
            .expect_err("missing non-allowlisted entry must fail closed");
        assert!(
            missing_err.contains("missing from TikTok md5.json"),
            "unexpected error: {missing_err}"
        );

        // 4. Explicitly allowlisted non-executable static assets omitted by TikTok's md5.json
        assert!(
            manifest
                .verify_file_bytes("locales/en-US.pak", b"pak-data")
                .is_ok()
        );
        assert!(
            manifest
                .verify_file_bytes("resources/app/assets/icon.ico", b"ico-data")
                .is_ok()
        );

        // 5. Malformed or empty md5.json must be rejected
        assert!(Md5Manifest::parse(br#"{"files": {}}"#).is_err());
        assert!(Md5Manifest::parse(br#"{"files": {"a.dll": "not-a-valid-md5"}}"#).is_err());
    }

    #[test]
    fn nsis_entry_extraction_verifies_compressed_and_uncompressed_sizes() {
        use flate2::Compression;
        use flate2::write::DeflateEncoder;
        use std::io::Write;

        let plain = b"TikTok LIVE Studio NSIS payload check 1234567890";

        // Uncompressed NSIS block: 4-byte length (bit 31 = 0) + raw payload
        let mut stored_block = Vec::new();
        stored_block.extend_from_slice(&(plain.len() as u32).to_le_bytes());
        stored_block.extend_from_slice(plain);
        let out = extract_and_verify_nsis_entry(
            &stored_block,
            0,
            stored_block.len() as u64,
            "stored.bin",
        )
        .expect("uncompressed entry with matching span");
        assert_eq!(out, plain);

        // Compressed NSIS block: 4-byte length (bit 31 = 1) + raw deflate payload
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(plain).unwrap();
        let deflated = enc.finish().unwrap();
        let mut comp_block = Vec::new();
        let raw_hdr = (deflated.len() as u32) | 0x8000_0000;
        comp_block.extend_from_slice(&raw_hdr.to_le_bytes());
        comp_block.extend_from_slice(&deflated);
        let out_comp = extract_and_verify_nsis_entry(
            &comp_block,
            0,
            comp_block.len() as u64,
            "compressed.bin",
        )
        .expect("compressed entry with matching span");
        assert_eq!(out_comp, plain);

        // Larger manifest span (e.g. non-file NSIS datablock entries like uninstaller/plugins
        // sitting between two EW_EXTRACTFILE entries, as seen after vulkan-1.dll) is valid
        let out_with_gap = extract_and_verify_nsis_entry(
            &comp_block,
            0,
            (comp_block.len() + 1024) as u64,
            "vulkan-1.dll",
        )
        .expect("entry followed by non-file NSIS datablock gap must succeed");
        assert_eq!(out_with_gap, plain);

        // Header declaring more bytes than the manifest span must fail closed
        let span_err = extract_and_verify_nsis_entry(
            &comp_block,
            0,
            (comp_block.len() - 1) as u64,
            "compressed.bin",
        )
        .expect_err("declared span exceeding manifest span must fail");
        assert!(span_err.contains("NSIS size check failed"), "{span_err}");

        // Truncated chunk must fail closed
        let trunc_err = extract_and_verify_nsis_entry(
            &comp_block[..comp_block.len() - 3],
            0,
            comp_block.len() as u64,
            "compressed.bin",
        )
        .expect_err("truncated payload must fail");
        assert!(trunc_err.contains("Truncated NSIS payload"), "{trunc_err}");
    }

    #[test]
    fn staging_dir_guard_cleans_up_on_failure_and_keeps_on_commit() {
        let base =
            std::env::temp_dir().join(format!("ttl_staging_guard_test_{}", std::process::id()));
        let fail_dir = base.join("fail_stage");
        let ok_dir = base.join("ok_stage");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&fail_dir).unwrap();
        std::fs::write(fail_dir.join("partial.dll"), b"bad").unwrap();
        {
            let _guard = StagingDirGuard::new(fail_dir.clone());
        }
        assert!(
            !fail_dir.exists(),
            "uncommitted staging dir must be deleted on drop"
        );

        std::fs::create_dir_all(&ok_dir).unwrap();
        std::fs::write(ok_dir.join("good.dll"), b"ok").unwrap();
        {
            let mut guard = StagingDirGuard::new(ok_dir.clone());
            guard.mark_committed();
        }
        assert!(
            ok_dir.join("good.dll").is_file(),
            "committed staging dir must not be deleted"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cancellation_after_verification_preserves_active_runtime_and_staging_collisions() {
        let root = std::env::temp_dir().join(format!("ttl_commit_test_{}", std::process::id()));
        let runtime = root.join(".runtime");
        let stage = root.join("stage");
        std::fs::create_dir_all(&runtime).unwrap();
        let previous = br#"{"standalone":true,"version":"1.41.2"}"#;
        std::fs::write(runtime.join(".staged_source.json"), previous).unwrap();
        let prepared = PreparedEngine {
            project_root: &root,
            stage: download::prepare_stage(&stage).unwrap(),
        };
        std::fs::write(stage.join("file"), b"verified").unwrap();
        assert!(download::prepare_stage(&stage).is_err());
        assert!(stage.join("file").is_file());
        let error = prepared.activate(&AtomicBool::new(true)).unwrap_err();
        assert!(error.contains("cancelled"));
        assert_eq!(
            std::fs::read(runtime.join(".staged_source.json")).unwrap(),
            previous
        );
        assert!(!stage.exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn browser_repair_rejects_partial_or_cancelled_packages_and_keeps_extensions() {
        let root = std::env::temp_dir().join(format!("ttl_browser_test_{}", std::process::id()));
        let _cleanup = download::prepare_stage(&root).unwrap();
        let rt = root.join(".runtime");
        let stage = root.join("stage");
        let [client, plugin] = BROWSER_FILES;
        for dir in [&rt, &stage] {
            std::fs::create_dir_all(dir.join(plugin).parent().unwrap()).unwrap();
        }
        let marker = rt.join(".mobile_cast_installed");
        std::fs::write(&marker, b"driver hashes").unwrap();
        std::fs::write(rt.join(client), b"old").unwrap();
        std::fs::write(stage.join(client), b"new").unwrap();
        let cancel = AtomicBool::new(false);
        assert!(publish_browser_support(&stage, &rt, &cancel).is_err());
        std::fs::write(stage.join(plugin), b"browser").unwrap();
        assert!(publish_browser_support(&stage, &rt, &AtomicBool::new(true)).is_err());
        assert_eq!(std::fs::read(rt.join(client)).unwrap(), b"old");
        assert!(!rt.join(plugin).exists());
        publish_browser_support(&stage, &rt, &cancel).unwrap();
        assert_eq!(std::fs::read(rt.join(client)).unwrap(), b"new");
        assert_eq!(std::fs::read(rt.join(plugin)).unwrap(), b"browser");
        assert_eq!(std::fs::read(marker).unwrap(), b"driver hashes");
    }

    #[test]
    fn updater_refuses_unsupported_runtime_version_before_download() {
        let rel = EngineReleaseInfo {
            version: "1.99.0".into(),
            url: "https://www.tiktok.com/tos-live-studio/releases/1.99.0/tiktok.exe".into(),
            md5: "00000000000000000000000000000000".into(),
            pack_size_mb: 800,
        };
        let cancel = AtomicBool::new(false);
        let err = install_or_update_engine_from_cdn(Path::new("."), &rel, &cancel, |_| {})
            .expect_err("unsupported runtime version must be refused");
        assert!(err.contains("1.99.0") && err.contains("1.41.2"), "{err}");
    }

    #[test]
    fn mobile_cast_atomic_commit_handles_locked_file_matching_and_mismatched_hash() {
        let hex_md5 = |data: &[u8]| -> String {
            let mut s = String::with_capacity(32);
            for b in Md5::digest(data) {
                use std::fmt::Write;
                let _ = write!(&mut s, "{b:02x}");
            }
            s
        };

        let dll_a = b"valid-acast-dll-v1412";
        let dll_b = b"valid-castmate-dll-v1412";
        let manifest_json = format!(
            r#"{{
                "criticalFiles": [],
                "files": {{
                    "resources\\app\\electron\\sdk\\lib\\acast.dll": "{}",
                    "resources\\app\\electron\\sdk\\lib\\castmate.dll": "{}"
                }}
            }}"#,
            hex_md5(dll_a),
            hex_md5(dll_b)
        );
        let md5_manifest = Md5Manifest::parse(manifest_json.as_bytes()).unwrap();
        let verified = vec![
            (
                "resources/app/electron/sdk/lib/acast.dll".to_string(),
                dll_a.to_vec(),
            ),
            (
                "resources/app/electron/sdk/lib/castmate.dll".to_string(),
                dll_b.to_vec(),
            ),
        ];

        let base = std::env::temp_dir().join(format!(
            "ttl_mobile_cast_atomic_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let sdk_lib = base
            .join("resources")
            .join("app")
            .join("electron")
            .join("sdk")
            .join("lib");
        std::fs::create_dir_all(&sdk_lib).unwrap();

        let acast_path = sdk_lib.join("acast.dll");
        let castmate_path = sdk_lib.join("castmate.dll");

        // Helper: lock a file so reads still succeed (FILE_SHARE_READ) while writes/renames fail
        #[cfg(target_os = "windows")]
        let open_read_only_lock = |p: &Path| -> std::fs::File {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_READ: u32 = 0x0000_0001;
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(p)
                .expect("open with FILE_SHARE_READ lock")
        };

        // Case 1: Locked existing file with MATCHING MD5 -> succeeds and commits sibling file
        std::fs::write(&acast_path, dll_a).unwrap();
        #[cfg(target_os = "windows")]
        {
            let _lock = open_read_only_lock(&acast_path);
            commit_verified_mobile_cast_files(&base, &verified, &md5_manifest)
                .expect("locked file with matching MD5 should succeed");
            assert_eq!(std::fs::read(&castmate_path).unwrap(), dll_b);
            assert!(!sdk_lib.join("acast.dll.tmp").exists());
            assert!(!sdk_lib.join("castmate.dll.tmp").exists());
        }

        // Case 2: Locked existing file with MISMATCHED MD5 -> fails closed before modifying sibling
        let old_castmate = b"old-castmate-must-stay-untouched";
        std::fs::write(&acast_path, b"stale-corrupted-acast-dll").unwrap();
        std::fs::write(&castmate_path, old_castmate).unwrap();
        #[cfg(target_os = "windows")]
        {
            let _lock = open_read_only_lock(&acast_path);
            let err = commit_verified_mobile_cast_files(&base, &verified, &md5_manifest)
                .expect_err("locked file with mismatched MD5 must fail closed");
            assert!(
                err.contains("Stop the stream") && err.contains("MD5"),
                "unexpected error: {err}"
            );
            // Sibling file must NOT have been partially updated, and zero `.tmp` files remain
            assert_eq!(std::fs::read(&castmate_path).unwrap(), old_castmate);
            assert!(!sdk_lib.join("acast.dll.tmp").exists());
            assert!(!sdk_lib.join("castmate.dll.tmp").exists());
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn mobile_cast_suppresses_zadig_auto_uac_without_breaking_install_check() {
        let base =
            std::env::temp_dir().join(format!("ttl_zadig_suppress_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let rt = base.join(".runtime");
        let sdk_lib = rt
            .join("resources")
            .join("app")
            .join("electron")
            .join("sdk")
            .join("lib");
        let wired = sdk_lib.join("wired");
        let plugins = sdk_lib.join("MediaSDK_V2").join("plugins");
        std::fs::create_dir_all(&wired).unwrap();
        std::fs::create_dir_all(&plugins).unwrap();
        std::fs::write(rt.join(".mobile_cast_installed"), "{}").unwrap();
        std::fs::write(wired.join("libusb-1.0.dll"), b"dll").unwrap();
        std::fs::write(wired.join("zadig.exe"), b"exe").unwrap();
        std::fs::write(sdk_lib.join("acast.dll"), b"dll").unwrap();
        std::fs::write(plugins.join("bytelink_visual_source.dll"), b"dll").unwrap();

        suppress_mobile_cast_auto_uac(&base);
        assert!(
            !wired.join("zadig.exe").exists(),
            "zadig.exe must be parked to stop per-launch UAC prompts"
        );
        assert!(
            wired.join("zadig.exe.disabled").is_file(),
            "zadig.exe.disabled must be kept for on-demand 1x driver setup"
        );
        assert!(
            is_mobile_casting_installed(&base),
            "parking zadig.exe must not break is_mobile_casting_installed"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    // Windows named pipes / driver install: cannot run on other OSes.
    #[cfg(target_os = "windows")]
    #[test]
    fn usb_driver_integrity_checks_match_mismatch_missing_hash_and_deletes_on_failure() {
        let zadig_bytes = b"fake-zadig-installer-binary-payload";
        let zadig_hash = compute_md5_hex(zadig_bytes);
        let rel = "resources/app/electron/sdk/lib/wired/zadig.exe";
        let signer_thumb = "AABBCCDD00112233445566778899AABBCCDDEEFF";

        // 1. Matching MD5 in marker -> succeeds and returns recorded signer thumbprint
        let good_marker = json!({
            "version": "1.41.2",
            "file_hashes": {
                rel: zadig_hash,
            },
            "usb_driver_signer": signer_thumb,
        })
        .to_string();
        let signer = verify_usb_driver_against_marker(good_marker.as_bytes(), rel, zadig_bytes)
            .expect("matching MD5 must pass");
        assert_eq!(signer.as_deref(), Some(signer_thumb));

        // 2. Mismatched MD5 -> fails with exact required error message
        let mut tampered = zadig_bytes.to_vec();
        tampered[0] ^= 0xFF;
        let mismatch_err = verify_usb_driver_against_marker(good_marker.as_bytes(), rel, &tampered)
            .expect_err("tampered binary must fail MD5 verification");
        assert_eq!(mismatch_err, USB_DRIVER_INTEGRITY_ERR);

        // 3. Marker without `file_hashes` -> fails with exact required error message
        let legacy_marker = json!({
            "version": "1.41.2",
            "files": 13,
        })
        .to_string();
        let no_hash_err =
            verify_usb_driver_against_marker(legacy_marker.as_bytes(), rel, zadig_bytes)
                .expect_err("marker without file_hashes must fail closed");
        assert_eq!(no_hash_err, USB_DRIVER_INTEGRITY_ERR);

        // 4. End-to-end `run_mobile_cast_usb_driver_once` on tampered file MUST NOT execute it,
        // MUST delete the file, and MUST return the exact integrity error
        let base = std::env::temp_dir().join(format!(
            "ttl_usb_driver_failclosed_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let rt = base.join(".runtime");
        let wired = rt
            .join("resources")
            .join("app")
            .join("electron")
            .join("sdk")
            .join("lib")
            .join("wired");
        std::fs::create_dir_all(&wired).unwrap();
        let disabled_exe = wired.join("zadig.exe.disabled");
        std::fs::write(&disabled_exe, &tampered).unwrap();
        std::fs::write(rt.join(".mobile_cast_installed"), &good_marker).unwrap();

        let err = run_mobile_cast_usb_driver_once(&base)
            .expect_err("tampered zadig must be rejected and deleted");
        assert_eq!(err, USB_DRIVER_INTEGRITY_ERR);
        assert!(
            !disabled_exe.exists() && !wired.join("zadig.exe").exists(),
            "failed integrity check must delete the unverified driver binary"
        );

        // Also test marker without `file_hashes` deletes the binary
        std::fs::write(&disabled_exe, zadig_bytes).unwrap();
        std::fs::write(rt.join(".mobile_cast_installed"), &legacy_marker).unwrap();
        let err2 = run_mobile_cast_usb_driver_once(&base)
            .expect_err("marker without file_hashes must reject and delete zadig");
        assert_eq!(err2, USB_DRIVER_INTEGRITY_ERR);
        assert!(!disabled_exe.exists() && !wired.join("zadig.exe").exists());

        // Absolute PowerShell path check
        let ps = windows_powershell_exe();
        assert!(ps.is_absolute());
        assert!(
            ps.to_string_lossy()
                .to_ascii_lowercase()
                .ends_with(r"system32\windowspowershell\v1.0\powershell.exe")
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn mobile_cast_authenticode_accepts_signed_windows_binary_and_fails_closed_on_unsigned() {
        let sys_root = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let kernel32_bytes = std::fs::read(sys_root.join("System32").join("kernel32.dll"))
            .expect("read Windows kernel32.dll");

        // 1. Valid Microsoft-signed binary passes Authenticode + publisher allowlist
        let good_payload = vec![(
            "resources/app/electron/sdk/lib/acast.dll".to_string(),
            kernel32_bytes.clone(),
        )];
        let thumb = verify_mobile_cast_binaries_authenticode(&good_payload)
            .expect("valid signed binary should pass Mobile Casting Authenticode check");
        assert!(thumb.is_none());

        // 2. Signed wired zadig.exe records its verified thumbprint
        let zadig_payload = vec![(
            "resources/app/electron/sdk/lib/wired/zadig.exe".to_string(),
            kernel32_bytes,
        )];
        let zadig_thumb = verify_mobile_cast_binaries_authenticode(&zadig_payload)
            .expect("signed wired exe should return verified thumbprint");
        assert_eq!(zadig_thumb.as_deref().map(str::len), Some(40));

        // 3. Unsigned or tampered DLL fails closed before commit
        let bad_payload = vec![(
            "resources/app/electron/sdk/lib/acast.dll".to_string(),
            b"MZ-unsigned-trojan-dll".to_vec(),
        )];
        let err = verify_mobile_cast_binaries_authenticode(&bad_payload)
            .expect_err("unsigned DLL must fail closed");
        assert!(err.contains("Authenticode check failed"), "{err}");

        // 4. Empty payload with no PE binaries fails closed
        let empty_err = verify_mobile_cast_binaries_authenticode(&[(
            "resources/app/readme.txt".to_string(),
            b"hello".to_vec(),
        )])
        .expect_err("payload without binaries must fail closed");
        assert!(empty_err.contains("no .exe/.dll"), "{empty_err}");
    }

    #[test]
    fn engine_updater_failure_paths_reject_corrupt_manifest_spoofed_host_and_truncated_archive() {
        // 1. Host allowlist & pre-download guard refuse spoofed / non-allowlisted hosts
        for bad_url in [
            "https://www.tiktok.com.evil.example/release.exe",
            "https://evil-tiktok.com/release.exe",
            "https://evil.example?bypass=.tiktok.com/release.exe",
            "https://evil.example#bypass=.tiktok.com/release.exe",
            "https://www.tiktok.com@evil.example/release.exe",
            "https://127.0.0.1/release.exe",
            "http://www.tiktok.com/release.exe",
            "https://www.tiktok.com",
            "https://www.tiktok.com/",
            "ftp://www.tiktok.com/release.exe",
        ] {
            assert!(
                !is_allowed_tiktok_release_url(bad_url),
                "expected untrusted URL to be rejected: {bad_url}"
            );
        }
        let spoofed_rel = EngineReleaseInfo {
            version: "1.41.2".into(),
            url: "https://www.tiktok.com.evil.example/tiktok.exe".into(),
            md5: "00000000000000000000000000000000".into(),
            pack_size_mb: 800,
        };
        let cancel = AtomicBool::new(false);
        let host_err =
            install_or_update_engine_from_cdn(Path::new("."), &spoofed_rel, &cancel, |_| {})
                .expect_err("spoofed CDN host must be refused before any network request");
        assert!(
            host_err.contains("Refused non-TikTok release URL"),
            "{host_err}"
        );

        // 2. Malformed / disabled / incomplete settings JSON must fail closed
        assert!(parse_tiktok_settings_release("not json {{{").is_err());
        assert!(parse_tiktok_settings_release(r#"{"data":{"settings":{}}}"#).is_err());
        assert!(
            parse_tiktok_settings_release(
                r#"{"data":{"settings":{"live_studio_downloader_windows":{"enable":false,"url":"https://www.tiktok.com/a.exe","version":"1.41.2"}}}}"#
            )
            .is_err()
        );
        assert!(
            parse_tiktok_settings_release(
                r#"{"data":{"settings":{"live_studio_downloader_windows":{"enable":true,"url":"","version":"1.41.2"}}}}"#
            )
            .is_err()
        );

        // 3. Corrupted / truncated NSIS archive & manifest headers fail closed
        assert!(find_nsis_firstheader(b"too short").is_err());
        assert!(find_nsis_firstheader(&vec![0xAA; 4096]).is_err());
        assert!(inflate_raw_deflate(&[0xFF, 0xFF, 0x00, 0x01]).is_err());
        assert!(parse_nsis_engine_manifest(&[0u8; 16], 1024, 4096, 512).is_err());
        assert!(parse_nsis_engine_manifest(&vec![0u8; 512], 1024, 4096, 512).is_err());
        // Truncated NSIS block header (< 4 bytes remaining) fails closed
        assert!(extract_and_verify_nsis_entry(&[0x01, 0x02], 0, 10, "a.dll").is_err());
        // Corrupt compressed NSIS block payload fails deflate cleanly
        let bad_deflate_hdr = (6u32 | 0x8000_0000).to_le_bytes();
        let mut corrupt_comp = Vec::new();
        corrupt_comp.extend_from_slice(&bad_deflate_hdr);
        corrupt_comp.extend_from_slice(&[0xFF, 0xFE, 0xFD, 0xFC, 0xFB, 0xFA]);
        assert!(
            extract_and_verify_nsis_entry(&corrupt_comp, 0, corrupt_comp.len() as u64, "bad.dll")
                .is_err()
        );
    }

    #[test]
    fn mobile_cast_firewall_parser_and_utf16le_encoder_work() {
        assert_eq!(
            parse_firewall_check_output("noise\nreq=4;allow=4;block=0\n"),
            Some((4, 4, false))
        );
        assert_eq!(
            parse_firewall_check_output("req=6;allow=7;block=1"),
            Some((6, 7, true))
        );
        assert_eq!(parse_firewall_check_output("garbage"), None);
        assert_eq!(parse_firewall_check_output("req=8;allow=4;block=0"), None);
        assert_eq!(parse_firewall_check_output("req=4;allow=4;block=2"), None);

        // Active Public network (`req = 4`) allowed on Public (`allow = 4`) needs NO repair
        // even if Private (`2`) has no separate rule.
        let public_active_ok = MobileCastFirewallStatus {
            mediasdk_exe_exists: true,
            required_profile_mask: 4,
            allowed_profile_mask: 4,
            has_block_rule: false,
            checked: true,
        };
        assert!(!public_active_ok.needs_repair());

        // Active Private network (`req = 2`) when only Public (`allow = 4`) is allowed needs repair.
        let missing_active_priv = MobileCastFirewallStatus {
            required_profile_mask: 2,
            allowed_profile_mask: 4,
            ..public_active_ok.clone()
        };
        assert!(missing_active_priv.needs_repair());

        // All-profiles rule (`allow = 7`) covers multi-profile active mask (`req = 6`).
        let all_profiles_ok = MobileCastFirewallStatus {
            required_profile_mask: 6,
            allowed_profile_mask: 7,
            ..public_active_ok.clone()
        };
        assert!(!all_profiles_ok.needs_repair());

        let blocked = MobileCastFirewallStatus {
            has_block_rule: true,
            ..public_active_ok.clone()
        };
        assert!(blocked.needs_repair());

        let unchecked = MobileCastFirewallStatus {
            checked: false,
            ..missing_active_priv
        };
        assert!(!unchecked.needs_repair());

        // "Hi" in UTF-16LE is [0x48, 0x00, 0x69, 0x00] -> base64 "SABpAA=="
        assert_eq!(encode_powershell_utf16le_base64("Hi"), "SABpAA==");

        let missing_dir = std::env::temp_dir().join(format!(
            "ttl_fw_missing_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let st_missing = check_mobile_cast_firewall_status(&missing_dir);
        assert!(!st_missing.mediasdk_exe_exists);
        assert!(st_missing.checked);
        assert!(!st_missing.needs_repair());

        #[cfg(target_os = "windows")]
        {
            let sdk_lib = missing_dir
                .join(".runtime")
                .join("resources")
                .join("app")
                .join("electron")
                .join("sdk")
                .join("lib");
            std::fs::create_dir_all(&sdk_lib).unwrap();
            std::fs::write(sdk_lib.join("MediaSDK_Server.exe"), b"MZdummy").unwrap();
            let st_unallowed = check_mobile_cast_firewall_status(&missing_dir);
            let _ = std::fs::remove_dir_all(&missing_dir);
            assert!(st_unallowed.mediasdk_exe_exists);
            assert!(st_unallowed.checked);
            assert_eq!(st_unallowed.allowed_profile_mask, 0);
            assert!(!st_unallowed.has_block_rule);
        }
    }

    #[test]
    fn camera_support_uninstall_handles_clean_removal_locked_pending_cleanup_and_reinstall() {
        let base = std::env::temp_dir().join(format!(
            "ttl_camera_uninstall_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = std::fs::remove_dir_all(&base);
        let rt = base.join(".runtime");
        let filter_path = rt.join(CAMERA_FILTER);
        let effect_path = rt.join(CAMERA_EFFECT);
        let nested_model = rt.join(CAMERA_EFFECT_DIR).join("models").join("face.bin");

        let populate_camera = |root_dir: &Path| {
            let f = root_dir.join(CAMERA_FILTER);
            let e = root_dir.join(CAMERA_EFFECT);
            let m = root_dir
                .join(CAMERA_EFFECT_DIR)
                .join("models")
                .join("face.bin");
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::create_dir_all(m.parent().unwrap()).unwrap();
            std::fs::write(&f, b"filter-dll-v1412").unwrap();
            std::fs::write(&e, b"effect-dll-v1412").unwrap();
            std::fs::write(&m, b"face-model-v1412").unwrap();
        };

        // 1. Uninstalled when missing, installed once both filter and effect.dll exist
        assert!(!is_camera_installed(&base));
        assert!(!is_camera_uninstall_pending(&base));
        uninstall_camera_support(&base).expect("uninstall on missing .runtime is a no-op");
        assert!(!is_camera_uninstall_pending(&base));

        populate_camera(&rt);
        assert!(is_camera_installed(&base));
        assert!(!is_camera_uninstall_pending(&base));

        // 2. Unlocked uninstall deletes filter + libeffect tree immediately and clears marker
        uninstall_camera_support(&base).expect("clean camera uninstall");
        assert!(!is_camera_installed(&base));
        assert!(!is_camera_uninstall_pending(&base));
        assert!(!filter_path.exists());
        assert!(!rt.join(CAMERA_EFFECT_DIR).exists());

        // 3. Locked `effect.dll` (simulating MediaSDK_Server.exe holding a Windows file mapping)
        populate_camera(&rt);
        assert!(is_camera_installed(&base));
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_READ: u32 = 0x0000_0001;
            let lock = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(&effect_path)
                .expect("lock effect.dll with FILE_SHARE_READ");

            uninstall_camera_support(&base).expect("locked uninstall records pending marker");
            assert!(
                !is_camera_installed(&base),
                "is_camera_installed must immediately become false even while effect.dll is locked"
            );
            assert!(
                is_camera_uninstall_pending(&base),
                "pending marker must stay while effect.dll is locked"
            );
            assert!(!filter_path.exists(), "unlocked filter DLL is removed");
            assert!(
                effect_path.is_file(),
                "locked effect.dll remains until restart"
            );

            // Boot cleanup while still locked keeps pending marker intact
            cleanup_pending_camera_uninstall(&base);
            assert!(is_camera_uninstall_pending(&base));
            assert!(!is_camera_installed(&base));

            // Reinstall over partial lock (with nested subdirs and existing files) succeeds cleanly
            let stage = base.join("stage_reinstall");
            populate_camera(&stage);
            let _ = std::fs::remove_file(rt.join(CAMERA_UNINSTALL_PENDING));
            publish_staged_camera_support(&stage, &rt)
                .expect("reinstalling over partial lock and nested subdirs must not fail");
            assert!(is_camera_installed(&base));
            assert!(nested_model.is_file());

            // Re-run uninstall while locked, then drop lock (next boot before MediaSDK starts)
            uninstall_camera_support(&base).unwrap();
            assert!(is_camera_uninstall_pending(&base));
            drop(lock);

            cleanup_pending_camera_uninstall(&base);
            assert!(!is_camera_installed(&base));
            assert!(!is_camera_uninstall_pending(&base));
            assert!(!filter_path.exists());
            assert!(!rt.join(CAMERA_EFFECT_DIR).exists());
        }

        // 4. Non-locked publish_staged_camera_support overwrites existing files & subdirs cleanly
        populate_camera(&rt);
        let stage2 = base.join("stage_overwrite");
        populate_camera(&stage2);
        std::fs::write(stage2.join(CAMERA_FILTER), b"filter-dll-updated").unwrap();
        publish_staged_camera_support(&stage2, &rt).expect("overwrite existing camera files");
        assert!(is_camera_installed(&base));
        assert_eq!(std::fs::read(&filter_path).unwrap(), b"filter-dll-updated");

        let _ = std::fs::remove_dir_all(&base);
    }
}
