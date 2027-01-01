//! In-app application update: check the published update manifest,
//! download the installer, verify it, and hand it to the caller to run.
//! The manifest lives next to the plug-in catalog (same repo); the
//! installer itself is a release asset. User-facing text never names
//! the host. Nothing here is polled: a check runs only when the user
//! taps the update button.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

/// Update manifest (implementation detail, never shown to the user).
pub const APP_UPDATE_MANIFEST_URL: &str =
    "https://raw.githubusercontent.com/asdania77-oss/dwda-overlay-plugins/main/app-update.json";

const MAX_MANIFEST_BYTES: usize = 256 * 1024;
/// Installer ceiling (current builds are ~16 MB).
const MAX_INSTALLER_BYTES: usize = 256 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppUpdateInfo {
    pub version: String,
    /// HTTPS URL of the installer executable.
    pub download_url: String,
    /// Expected SHA-256 (hex) of the installer; required.
    pub sha256: String,
    #[serde(default)]
    pub notes: String,
}

/// Numeric dotted-version compare ("1.6.23" > "1.6.9"); non-numeric
/// suffixes are ignored per component.
pub fn version_newer(candidate: &str, current: &str) -> bool {
    fn parts(v: &str) -> Vec<u64> {
        v.trim()
            .trim_start_matches(['v', 'V'])
            .split('.')
            .map(|p| {
                p.chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse::<u64>()
                    .unwrap_or(0)
            })
            .collect()
    }
    let (a, b) = (parts(candidate), parts(current));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

pub fn parse_app_update_manifest(bytes: &[u8]) -> Result<AppUpdateInfo, String> {
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err("Info update terlalu besar.".into());
    }
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("Info update tidak valid: {e}"))?;
    let obj = value
        .as_object()
        .ok_or("Info update tidak valid.".to_string())?;
    let get = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| obj.get(*k).and_then(|v| v.as_str()))
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let version = get(&["version"]);
    if version.is_empty() || !version.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return Err("Info update tidak valid: versi tidak ditemukan.".into());
    }
    let download_url = crate::extensions::validate_user_extension_url(&get(&[
        "download_url",
        "downloadUrl",
        "url",
        "installer_url",
    ]))
    .map_err(|_| "Info update tidak valid: alamat download tidak aman.".to_string())?;
    let sha256 = get(&["sha256", "sha_256", "checksum"]).to_ascii_lowercase();
    if sha256.len() != 64 || !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Info update tidak valid: checksum tidak ditemukan.".into());
    }
    Ok(AppUpdateInfo {
        version,
        download_url,
        sha256,
        notes: get(&["notes", "description", "changelog"]),
    })
}

/// Fetches the manifest and returns the update only when it is newer
/// than `current_version`.
pub fn check_app_update(
    current_version: &str,
    cancel: &AtomicBool,
) -> Result<Option<AppUpdateInfo>, String> {
    let url = format!(
        "{APP_UPDATE_MANIFEST_URL}?t={}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    );
    let (status, bytes) = crate::engine_updater::winhttp_client::https_get_bytes_user_url(
        &url,
        MAX_MANIFEST_BYTES,
        Some(cancel),
        |_| {},
    )
    .map_err(|e| format!("Cek update gagal. Periksa koneksi internet. ({e})"))?;
    if cancel.load(Ordering::SeqCst) {
        return Err("Cek update dibatalkan.".into());
    }
    if status != 200 {
        return Err(format!(
            "Cek update gagal (HTTP {status}). Coba lagi nanti."
        ));
    }
    let info = parse_app_update_manifest(&bytes)?;
    Ok(version_newer(&info.version, current_version).then_some(info))
}

/// Downloads the installer into `dir`, verifies its SHA-256, and
/// returns the executable path. A checksum mismatch deletes the file
/// and errors — a tampered installer is never run.
pub fn download_app_update_installer(
    info: &AppUpdateInfo,
    dir: &Path,
    cancel: &AtomicBool,
    progress: impl FnMut(u64, u64),
) -> Result<PathBuf, String> {
    let url = crate::extensions::validate_user_extension_url(&info.download_url)?;
    let mut progress = progress;
    let (status, bytes) = crate::engine_updater::winhttp_client::https_get_bytes_user_url(
        &url,
        MAX_INSTALLER_BYTES,
        Some(cancel),
        |downloaded| progress(downloaded as u64, 0),
    )
    .map_err(|e| format!("Download update gagal. Periksa koneksi internet. ({e})"))?;
    if cancel.load(Ordering::SeqCst) {
        return Err("Download update dibatalkan.".into());
    }
    if status != 200 {
        return Err(format!("Download update gagal (HTTP {status})."));
    }
    let actual = crate::extensions::sha256_hex(&bytes);
    if !actual.eq_ignore_ascii_case(&info.sha256) {
        return Err(
            "Update ditolak: checksum tidak cocok, installer tidak dijalankan.".into(),
        );
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("Folder update gagal dibuat: {e}"))?;
    let safe_version: String = info
        .version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.')
        .collect();
    let path = dir.join(format!("TikTok-Rust-Lite-Setup-v{safe_version}.exe"));
    std::fs::write(&path, &bytes).map_err(|e| format!("Installer gagal disimpan: {e}"))?;
    progress(bytes.len() as u64, bytes.len() as u64);
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_compare_is_numeric() {
        assert!(version_newer("1.6.23", "1.6.22"));
        assert!(version_newer("1.6.10", "1.6.9"));
        assert!(version_newer("v2.0.0", "1.9.9"));
        assert!(!version_newer("1.6.22", "1.6.22"));
        assert!(!version_newer("1.6.11", "1.6.22"));
    }

    #[test]
    fn manifest_requires_https_and_checksum() {
        let sha = "a".repeat(64);
        let ok = format!(
            r#"{{"version":"1.6.23","download_url":"https://example.com/Setup.exe","sha256":"{sha}","notes":"baru"}}"#
        );
        let info = parse_app_update_manifest(ok.as_bytes()).unwrap();
        assert_eq!(info.version, "1.6.23");
        assert_eq!(info.notes, "baru");
        let http = ok.replace("https://", "http://");
        assert!(parse_app_update_manifest(http.as_bytes()).is_err());
        let no_sha = r#"{"version":"1.6.23","download_url":"https://example.com/Setup.exe"}"#;
        assert!(parse_app_update_manifest(no_sha.as_bytes()).is_err());
    }
}
