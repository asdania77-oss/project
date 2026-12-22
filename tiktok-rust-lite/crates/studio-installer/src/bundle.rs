use flate2::read::DeflateDecoder;
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Component, Path, PathBuf};
use studio_core::engine_updater::installed_start_menu_preference;

#[cfg(test)]
use flate2::{Compression, write::DeflateEncoder};
#[cfg(test)]
use std::io::Write;

pub const BUNDLE_MAGIC: &[u8; 4] = b"TTLB";

fn safe_segment(seg: &std::ffi::OsStr) -> bool {
    let name = seg.to_string_lossy();
    !name.ends_with([' ', '.']) && !name.contains([':', '"', '<', '>', '|', '?', '*', '\0'])
}

/// Validates that a relative path inside a bundle cannot escape the target install directory.
pub fn sanitize_rel_path(rel: &str) -> Result<PathBuf, String> {
    let trimmed = rel.trim().replace('\\', "/");
    if trimmed.is_empty() || trimmed.starts_with('/') {
        return Err(format!("Invalid bundle path: {rel:?}"));
    }
    let mut out = PathBuf::new();
    for comp in Path::new(&trimmed).components() {
        match comp {
            Component::Normal(seg) if safe_segment(seg) => out.push(seg),
            Component::CurDir => {}
            _ => return Err(format!("Unsafe bundle path: {rel:?}")),
        }
    }
    if out.as_os_str().is_empty() {
        return Err(format!("Empty normalized bundle path: {rel:?}"));
    }
    Ok(out)
}

fn reject_link(path: &Path) -> Result<(), String> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("Checking {}: {e}", path.display())),
    };
    #[cfg(windows)]
    let linked = {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    };
    #[cfg(not(windows))]
    let linked = metadata.file_type().is_symlink();
    if linked {
        return Err(format!(
            "Choose a folder without links or junctions: {}",
            path.display()
        ));
    }
    Ok(())
}

fn checked_destination(root: &Path, relative: &Path) -> Result<PathBuf, String> {
    let mut dst = root.to_owned();
    for part in relative.components() {
        dst.push(part);
        reject_link(&dst)?;
    }
    Ok(dst)
}

pub fn is_installation(dir: &Path) -> bool {
    installed_start_menu_preference(dir).is_some()
        || (dir.join("Uninstall.exe").is_file()
            && (dir.join("tiktok-rust-lite.exe").is_file()
                || dir.join("tiktok-studio-lite.exe").is_file())
            && dir.join("bridge/app/bridge.js").is_file())
}

pub enum InstallLocation {
    Ready(PathBuf),
    Suggested(PathBuf),
}

// Only recognize the exact tree left when Windows keeps the capture plugin open.
// Reject extra entries, links and junctions at every level.
const CAPTURE_PLUGIN: &str =
    "resources/app/electron/sdk/lib/MediaSDK_V2/plugins/game_detour_64.dll";

fn capture_remnant(runtime: &Path) -> bool {
    let mut dir = runtime.to_owned();
    for name in CAPTURE_PLUGIN.split('/') {
        if reject_link(&dir).is_err() {
            return false;
        }
        let Ok(mut entries) = fs::read_dir(&dir) else {
            return false;
        };
        let Some(Ok(item)) = entries.next() else {
            return false;
        };
        if entries.next().is_some() || item.file_name() != name {
            return false;
        }
        dir = item.path();
    }
    reject_link(&dir).is_ok() && dir.is_file()
}

fn save_remnant(root: &Path) -> bool {
    let runtime = root.join(".runtime");
    if !capture_remnant(&runtime) {
        return false;
    }
    let Some(parent) = root.parent() else {
        return false;
    };
    for number in 1..=100 {
        let backup = parent.join(format!("TikTok Rust Lite runtime backup {number}"));
        match fs::create_dir(&backup) {
            Ok(()) => {
                if fs::rename(&runtime, backup.join(".runtime")).is_ok() {
                    return true;
                }
                let _ = fs::remove_dir(&backup);
                return false;
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(_) => return false,
        }
    }
    false
}

pub fn validate_install_dir(raw: &str) -> Result<PathBuf, String> {
    match inspect_location(raw, false)? {
        InstallLocation::Ready(path) => Ok(path),
        InstallLocation::Suggested(_) => Err("Choose another folder using Browse.".into()),
    }
}

pub fn install_location(raw: &str) -> Result<InstallLocation, String> {
    inspect_location(raw, true)
}

fn inspect_location(raw: &str, installing: bool) -> Result<InstallLocation, String> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Err("Please choose an installation folder.".into());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err("Installation path must be an absolute folder path.".into());
    }
    if path.file_name().is_none()
        || path.components().any(|part| match part {
            Component::ParentDir => true,
            Component::Normal(name) => !safe_segment(name),
            Component::Prefix(prefix) => !matches!(
                prefix.kind(),
                std::path::Prefix::Disk(_) | std::path::Prefix::UNC(..)
            ),
            _ => false,
        })
    {
        return Err("Choose a subfolder without parent references or invalid names.".into());
    }
    for parent in path.ancestors().filter(|p| p.file_name().is_some()) {
        reject_link(parent)?;
    }
    let entries = match fs::read_dir(&path) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(InstallLocation::Ready(path)),
        Err(e) => return Err(format!("Checking installation folder: {e}")),
    };
    if !is_installation(&path) {
        let mut runtime = false;
        let mut occupied = false;
        for entry in entries {
            let entry = entry.map_err(|e| format!("Checking installation folder: {e}"))?;
            match entry.file_name().to_str() {
                Some(".userdata" | "obs_profile.json") => reject_link(&entry.path())?,
                Some(".runtime") => runtime = true,
                _ => occupied = true,
            }
        }
        let named = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case(super::APP_NAME));
        if occupied || (runtime && !(installing && named && save_remnant(&path))) {
            if installing {
                let parent = if named {
                    path.parent().unwrap_or(&path)
                } else {
                    &path
                };
                for n in 1..=100 {
                    let name = if n == 1 {
                        super::APP_NAME.to_string()
                    } else {
                        format!("{} ({n})", super::APP_NAME)
                    };
                    let candidate = parent.join(name);
                    if matches!(fs::symlink_metadata(&candidate), Err(e) if e.kind() == ErrorKind::NotFound)
                    {
                        return Ok(InstallLocation::Suggested(candidate));
                    }
                }
            }
            return Err(
                "This folder contains other files. Click Browse to choose another location.".into(),
            );
        }
    }
    Ok(InstallLocation::Ready(path))
}

/// Encodes `(relative_path, bytes)` entries into a raw-deflate `TTLB` bundle.
#[cfg(test)]
pub fn pack_bundle(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    let mut raw = Vec::new();
    raw.extend_from_slice(BUNDLE_MAGIC);
    raw.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for (rel, data) in entries {
        let _ = sanitize_rel_path(rel)?;
        let path_bytes = rel.as_bytes();
        raw.extend_from_slice(&(path_bytes.len() as u32).to_le_bytes());
        raw.extend_from_slice(path_bytes);
        raw.extend_from_slice(&(data.len() as u32).to_le_bytes());
        raw.extend_from_slice(data);
    }
    let mut enc = DeflateEncoder::new(Vec::new(), Compression::best());
    enc.write_all(&raw)
        .map_err(|e| format!("Bundle compression failed: {e}"))?;
    enc.finish()
        .map_err(|e| format!("Bundle compression finish failed: {e}"))
}

fn read_u32(input: &mut impl Read) -> Result<u32, String> {
    let mut bytes = [0; 4];
    input
        .read_exact(&mut bytes)
        .map_err(|e| format!("Truncated bundle header: {e}"))?;
    Ok(u32::from_le_bytes(bytes))
}

// Uninstall.exe is an exact copy of the installer. Its embedded payload is the
// authoritative list of owned files, not a writable manifest or a whole directory.
fn visit_bundle(
    compressed: &[u8],
    mut visit: impl FnMut(&Path, &mut dyn Read, u64, usize, usize) -> Result<(), String>,
) -> Result<(), String> {
    let mut dec = DeflateDecoder::new(compressed);
    let mut magic = [0; 4];
    if dec.read_exact(&mut magic).is_err() || magic != *BUNDLE_MAGIC {
        return Err("Corrupt installer payload (invalid TTLB header)".into());
    }
    let total = read_u32(&mut dec)? as usize;
    if total == 0 {
        return Err("Installer payload is empty (dev build without embedded app files)".into());
    }

    let mut path_bytes = Vec::new();
    for idx in 0..total {
        let path_len = read_u32(&mut dec)? as usize;
        if path_len > 32768 {
            return Err("Bundle entry path too long".into());
        }
        path_bytes.resize(path_len, 0);
        dec.read_exact(&mut path_bytes)
            .map_err(|_| "Truncated bundle entry path")?;
        let rel_str = std::str::from_utf8(&path_bytes)
            .map_err(|_| "Invalid UTF-8 path in installer payload")?;
        let rel = sanitize_rel_path(rel_str)?;
        let data_len = u64::from(read_u32(&mut dec)?);
        let mut data = dec.by_ref().take(data_len);
        visit(&rel, &mut data, data_len, idx, total)?;
        if data.limit() != 0 {
            return Err(format!("Truncated installer payload: {}", rel.display()));
        }
    }
    Ok(())
}

pub fn extract_bundle(
    compressed: &[u8],
    dest_dir: &Path,
    mut on_file: impl FnMut(usize, usize) -> Result<(), String>,
) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    visit_bundle(compressed, |rel, data, data_len, idx, total| {
        let dst = dest_dir.join(rel);
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating {}: {e}", parent.display()))?;
        }
        // Never truncate an existing executable if this bundle entry is incomplete.
        let tmp = dst.with_file_name(format!(".ttl-setup-{}-{}.tmp", std::process::id(), idx));
        let mut file = std::fs::File::create_new(&tmp)
            .map_err(|e| format!("Creating {}: {e}", tmp.display()))?;
        let copy = std::io::copy(data, &mut file);
        drop(file);
        let result = copy.and_then(|n| {
            if n != data_len {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            std::fs::rename(&tmp, &dst)
        });
        if let Err(e) = result {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("Failed writing {}: {e}", dst.display()));
        }
        paths.push(rel.to_owned());
        on_file(idx + 1, total)
    })?;
    Ok(paths)
}

pub struct SetupStage(pub PathBuf);

impl SetupStage {
    pub fn new(root: &Path) -> Result<Self, String> {
        fs::create_dir_all(root).map_err(|e| format!("Creating {}: {e}", root.display()))?;
        let dir = root.join(format!(".ttl-setup-{}", std::process::id()));
        fs::create_dir(&dir).map_err(|e| format!("Creating {}: {e}", dir.display()))?;
        Ok(Self(dir))
    }

    pub fn publish(&self, root: &Path, files: &[PathBuf]) -> Result<(), String> {
        // Preflight everything before touching the install: a missing
        // staged file or a directory where a file belongs must fail
        // with the old install still intact.
        let mut todo: Vec<&PathBuf> = Vec::new();
        for file in files {
            checked_destination(root, file)?;
            let dst = root.join(file);
            if matches!(file.to_str(), Some("README.md" | "LICENSE" | "NOTICE")) && dst.exists() {
                continue;
            }
            if dst.exists() && !dst.is_file() {
                return Err(format!(
                    "Installing {}: path exists and is not a file. Close TikTok Rust Lite and retry.",
                    dst.display()
                ));
            }
            if !self.0.join(file).is_file() {
                return Err(format!(
                    "Installing {}: staged file is missing. Close TikTok Rust Lite and retry.",
                    dst.display()
                ));
            }
            todo.push(file);
        }
        // Back up every file being replaced, then publish. If any
        // rename fails mid-way (e.g. the running exe is locked), roll
        // back the files already published so the install is never a
        // mix of old and new versions. Backups live inside the stage
        // dir and are cleaned up with it on success.
        let backup_root = self.0.join(".ttl-backup");
        let mut published: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
        let publish_all = |published: &mut Vec<(PathBuf, Option<PathBuf>)>| -> Result<(), String> {
            for file in &todo {
                let dst = root.join(file);
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("Creating {}: {e}", parent.display()))?;
                }
                let backup = if dst.is_file() {
                    let backup_path = backup_root.join(file);
                    if let Some(parent) = backup_path.parent() {
                        fs::create_dir_all(parent)
                            .map_err(|e| format!("Creating {}: {e}", parent.display()))?;
                    }
                    fs::copy(&dst, &backup_path).map_err(|e| {
                        format!(
                            "Installing {}: {e}. Close TikTok Rust Lite and retry.",
                            dst.display()
                        )
                    })?;
                    Some(backup_path)
                } else {
                    None
                };
                fs::rename(self.0.join(file), &dst).map_err(|e| {
                    format!(
                        "Installing {}: {e}. Close TikTok Rust Lite and retry.",
                        dst.display()
                    )
                })?;
                published.push(((*file).clone(), backup));
            }
            Ok(())
        };
        if let Err(err) = publish_all(&mut published) {
            for (file, backup) in published.iter().rev() {
                let dst = root.join(file);
                let _ = fs::remove_file(&dst);
                if let Some(backup_path) = backup {
                    let _ = fs::rename(backup_path, &dst)
                        .or_else(|_| fs::copy(backup_path, &dst).map(|_| ()));
                }
            }
            return Err(err);
        }
        Ok(())
    }
}

impl Drop for SetupStage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn matches_bundle_file(dst: &Path, data: &mut dyn Read, len: u64) -> std::io::Result<bool> {
    let mut file = match fs::File::open(dst) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if file.metadata()?.len() != len {
        return Ok(false);
    }
    let mut expected = [0; 16 * 1024];
    let mut actual = [0; 16 * 1024];
    let mut remaining = len;
    while remaining > 0 {
        let n = remaining.min(expected.len() as u64) as usize;
        data.read_exact(&mut expected[..n])?;
        file.read_exact(&mut actual[..n])?;
        if actual[..n] != expected[..n] {
            return Ok(false);
        }
        remaining -= n as u64;
    }
    Ok(true)
}

pub fn remove_bundle(compressed: &[u8], root: &Path) -> Result<(), String> {
    visit_bundle(compressed, |rel, data, len, _, _| {
        let dst = checked_destination(root, rel)?;
        if !matches_bundle_file(&dst, data, len)
            .map_err(|e| format!("Checking {}: {e}", dst.display()))?
        {
            std::io::copy(data, &mut std::io::sink()).map_err(|e| e.to_string())?;
            return Ok(());
        }
        fs::remove_file(&dst).map_err(|e| {
            format!(
                "Removing {}: {e}. Close TikTok Rust Lite and retry.",
                dst.display()
            )
        })?;
        for parent in dst.ancestors().skip(1).take_while(|p| *p != root) {
            match fs::remove_dir(parent) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::DirectoryNotEmpty => break,
                Err(e) => return Err(format!("Removing {}: {e}", parent.display())),
            }
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::engine_updater::INSTALL_MARKER;

    #[test]
    fn reinstall_preserves_accounts_and_isolates_capture_remnant() {
        let parent = std::env::temp_dir().join(format!("ttl_remnant_{}", std::process::id()));
        fs::create_dir(&parent).unwrap();
        let root = parent.join(crate::APP_NAME);
        let plugin = root.join(".runtime").join(CAPTURE_PLUGIN);
        fs::create_dir_all(plugin.parent().unwrap()).unwrap();
        fs::write(&plugin, b"plugin").unwrap();
        fs::create_dir(root.join(".userdata")).unwrap();
        let profile = root.join(".userdata/obs_studio_profile.json");
        fs::write(&profile, b"profile").unwrap();
        let first = parent.join("TikTok Rust Lite runtime backup 1");
        fs::create_dir(&first).unwrap();
        fs::write(first.join("keep"), b"existing").unwrap();
        let raw = root.to_str().unwrap();
        assert!(validate_install_dir(raw).is_err());
        assert!(plugin.is_file());
        assert!(matches!(install_location(raw), Ok(InstallLocation::Ready(p)) if p == root));
        assert!(!root.join(".runtime").exists());
        assert_eq!(
            fs::read(
                parent
                    .join("TikTok Rust Lite runtime backup 2/.runtime")
                    .join(CAPTURE_PLUGIN)
            )
            .unwrap(),
            b"plugin"
        );
        assert_eq!(fs::read(first.join("keep")).unwrap(), b"existing");
        assert_eq!(fs::read(profile).unwrap(), b"profile");
        assert_eq!(validate_install_dir(raw).unwrap(), root);
        fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn unknown_contents_offer_an_unused_folder_without_writing() {
        let parent = std::env::temp_dir().join(format!("ttl_offer_{}", std::process::id()));
        fs::create_dir(&parent).unwrap();
        let root = parent.join(crate::APP_NAME);
        let plugin = root.join(".runtime").join(CAPTURE_PLUGIN);
        fs::create_dir_all(plugin.parent().unwrap()).unwrap();
        fs::write(&plugin, b"plugin").unwrap();
        let extra = plugin.with_file_name("personal.txt");
        fs::write(&extra, b"keep").unwrap();
        fs::create_dir(parent.join(format!("{} (2)", crate::APP_NAME))).unwrap();
        let Ok(InstallLocation::Suggested(next)) = install_location(root.to_str().unwrap()) else {
            panic!("expected a suggestion");
        };
        assert_eq!(next, parent.join(format!("{} (3)", crate::APP_NAME)));
        assert!(!next.exists());
        assert_eq!(fs::read(&extra).unwrap(), b"keep");
        assert!(plugin.exists());
        assert!(
            matches!(install_location(next.to_str().unwrap()),Ok(InstallLocation::Ready(p)) if p == next)
        );
        assert!(install_location("relative/path").is_err());
        fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn upgrade_and_removal_preserve_unowned_and_edited_files() {
        let root = std::env::temp_dir().join(format!("ttl_ownership_{}", std::process::id()));
        fs::create_dir_all(root.join("scripts")).unwrap();
        fs::create_dir_all(root.join("bridge/app")).unwrap();
        fs::write(root.join("scripts/user.js"), b"user").unwrap();
        fs::write(root.join("bridge/app/other.js"), b"mine").unwrap();
        fs::write(root.join("README.md"), b"mine").unwrap();
        assert!(validate_install_dir(&root.to_string_lossy()).is_err());
        fs::write(root.join(INSTALL_MARKER), b"start-menu=0").unwrap();
        assert!(validate_install_dir(&root.to_string_lossy()).is_ok());
        assert_eq!(installed_start_menu_preference(&root), Some(false));
        let blob = pack_bundle(&[
            ("scripts/extract.js", b"owned"),
            ("bridge/app/bridge.js", b"owned"),
            ("bridge/app/runtime/visual_sources.js", b"owned"),
            ("README.md", b"app docs"),
        ])
        .unwrap();
        let stage = SetupStage::new(&root).unwrap();
        let files = extract_bundle(&blob, &stage.0, |_, _| Ok(())).unwrap();
        stage.publish(&root, &files).unwrap();
        drop(stage);
        fs::write(root.join("bridge/app/bridge.js"), b"edits").unwrap();
        remove_bundle(&blob, &root).unwrap();
        assert!(!root.join("scripts/extract.js").exists());
        assert!(!root.join("bridge/app/runtime").exists());
        assert_eq!(fs::read(root.join("scripts/user.js")).unwrap(), b"user");
        assert_eq!(
            fs::read(root.join("bridge/app/bridge.js")).unwrap(),
            b"edits"
        );
        assert_eq!(fs::read(root.join("bridge/app/other.js")).unwrap(), b"mine");
        assert_eq!(fs::read(root.join("README.md")).unwrap(), b"mine");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn truncated_entry_preserves_installed_file() {
        let dir = std::env::temp_dir().join(format!("ttl_short_bundle_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let old = dir.join("app.exe");
        std::fs::write(&old, b"working").unwrap();
        let blob = pack_bundle(&[("app.exe", &[5; 100_000])]).unwrap();
        assert!(extract_bundle(&blob[..blob.len() - 5], &dir, |_, _| Ok(())).is_err());
        assert_eq!(std::fs::read(old).unwrap(), b"working");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bundle_roundtrips_and_rejects_path_traversal() {
        assert!(sanitize_rel_path("../evil.exe").is_err());
        assert!(sanitize_rel_path("/abs/path").is_err());
        assert!(sanitize_rel_path("C:/abs/path").is_err());
        assert!(validate_install_dir("").is_err());
        assert!(validate_install_dir("relative/path").is_err());
        assert!(validate_install_dir(r"C:\").is_err());
        assert!(validate_install_dir(r"C:\Apps\..").is_err());
        assert!(validate_install_dir(r"C:\Apps\..\Windows").is_err());
        assert!(sanitize_rel_path("bridge/.. /other").is_err());
        assert!(sanitize_rel_path("bridge/file:other").is_err());

        let blob = pack_bundle(&[
            ("tiktok-rust-lite.exe", b"MZ_STUB"),
            ("bridge/app/bridge.js", b"console.log(1);"),
        ])
        .expect("pack bundle");

        let tmp = std::env::temp_dir().join(format!("ttl_bundle_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        assert!(validate_install_dir(&tmp.to_string_lossy()).is_ok());
        let mut last = (0, 0);
        let files = extract_bundle(&blob, &tmp, |d, t| {
            last = (d, t);
            Ok(())
        })
        .expect("extract");
        assert_eq!(files.len(), 2);
        assert_eq!(last, (2, 2));
        assert_eq!(
            std::fs::read(tmp.join("tiktok-rust-lite.exe")).unwrap(),
            b"MZ_STUB"
        );
        assert_eq!(
            std::fs::read(tmp.join("bridge").join("app").join("bridge.js")).unwrap(),
            b"console.log(1);"
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn legacy_install_is_recognized_for_in_place_rebranding_upgrade() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("ttl_legacy_install_{unique}"));
        let bridge = dir.join("bridge/app");
        std::fs::create_dir_all(&bridge).unwrap();
        std::fs::write(dir.join("Uninstall.exe"), b"MZ_STUB").unwrap();
        std::fs::write(dir.join("tiktok-studio-lite.exe"), b"MZ_STUB").unwrap();
        std::fs::write(bridge.join("bridge.js"), b"").unwrap();

        assert!(is_installation(&dir));

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn publish_failure_rolls_back_already_published_files() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time")
            .as_nanos();
        let root = std::env::temp_dir().join(format!("ttl_publish_rollback_{unique}"));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.txt"), b"old-a").unwrap();
        // `sub` is a file, so publishing sub/b.txt fails mid-way,
        // after a.txt has already been replaced.
        fs::write(root.join("sub"), b"not a dir").unwrap();
        let stage = SetupStage::new(&root).unwrap();
        fs::write(stage.0.join("a.txt"), b"new-a").unwrap();
        fs::create_dir_all(stage.0.join("sub")).unwrap();
        fs::write(stage.0.join("sub/b.txt"), b"new-b").unwrap();
        let files = vec![PathBuf::from("a.txt"), PathBuf::from("sub/b.txt")];
        assert!(stage.publish(&root, &files).is_err());
        // a.txt is back to the old contents: no mixed install.
        assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"old-a");
        drop(stage);
        fs::remove_dir_all(root).unwrap();
    }
}
