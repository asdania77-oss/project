use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

const MAX_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ENTRIES: usize = 512;
const MAX_ENTRY_UNCOMPRESSED_BYTES: usize = 64 * 1024 * 1024;
const MAX_TOTAL_UNCOMPRESSED_BYTES: usize = 256 * 1024 * 1024;

const EOCD_SIG: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
const CD_HEADER_SIG: [u8; 4] = [0x50, 0x4b, 0x01, 0x02];
const LFH_SIG: [u8; 4] = [0x50, 0x4b, 0x03, 0x04];

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let slice = buf.get(off..off + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let slice = buf.get(off..off + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Validates a ZIP entry path and converts it into a clean relative `PathBuf`.
/// Rejects path traversal (`..`), absolute paths, Windows drive prefixes, NUL/control characters,
/// and backslashes that could escape `dest_dir`.
fn sanitize_zip_entry_path(raw: &str) -> Result<Option<PathBuf>, String> {
    if raw.is_empty() {
        return Err("ZIP archive contains an empty entry path".into());
    }
    if raw.bytes().any(|b| b < 0x20) {
        return Err(format!(
            "ZIP entry path contains control characters: {raw:?}"
        ));
    }
    let normalized = raw.replace('\\', "/");
    if normalized.ends_with('/') {
        // Pure directory entry.
        return Ok(None);
    }
    if normalized.starts_with('/') {
        return Err(format!("ZIP entry path must be relative: {raw}"));
    }
    let mut clean = PathBuf::new();
    for part in normalized.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains(':') {
            return Err(format!("Unsafe ZIP entry path rejected: {raw}"));
        }
        clean.push(part);
    }
    if clean.as_os_str().is_empty() {
        return Ok(None);
    }
    for comp in clean.components() {
        if !matches!(comp, Component::Normal(_)) {
            return Err(format!("Unsafe ZIP path component rejected: {raw}"));
        }
    }
    Ok(Some(clean))
}

fn find_eocd_offset(data: &[u8]) -> Option<usize> {
    if data.len() < 22 {
        return None;
    }
    let min_start = data.len().saturating_sub(22 + 65_535);
    let mut i = data.len() - 22;
    loop {
        if data.get(i..i + 4) == Some(&EOCD_SIG) {
            let comment_len = read_u16_le(data, i + 20)? as usize;
            if i + 22 + comment_len == data.len() {
                return Some(i);
            }
        }
        if i == min_start {
            break;
        }
        i -= 1;
    }
    None
}

/// Safely extracts a standard ZIP archive (such as a Streamlabs `.overlay` package) into `dest_dir`.
///
/// Uses the Central Directory for entry sizes and CRC32 so streaming ZIPs created with data
/// descriptors (e.g. Node `archiver`) extract reliably. Enforces path traversal protection,
/// symlink rejection, CRC32 validation, and bounded decompression sizes.
pub fn extract_safe_zip_to_dir(zip_path: &Path, dest_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let meta = std::fs::metadata(zip_path)
        .map_err(|e| format!("Cannot read archive {}: {e}", zip_path.display()))?;
    if meta.len() > MAX_ARCHIVE_BYTES {
        return Err(format!(
            "Archive exceeds {} MB safety limit",
            MAX_ARCHIVE_BYTES / (1024 * 1024)
        ));
    }
    let bytes = std::fs::read(zip_path)
        .map_err(|e| format!("Failed reading archive {}: {e}", zip_path.display()))?;
    extract_safe_zip_bytes_to_dir(&bytes, dest_dir)
}

/// Extracts ZIP bytes into `dest_dir` with full bounds, path, symlink, and CRC32 checks.
pub fn extract_safe_zip_bytes_to_dir(data: &[u8], dest_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let eocd_off = find_eocd_offset(data)
        .ok_or_else(|| "File is not a valid ZIP archive (missing EOCD)".to_string())?;

    let disk_num = read_u16_le(data, eocd_off + 4).unwrap_or(0);
    let cd_disk = read_u16_le(data, eocd_off + 6).unwrap_or(0);
    if disk_num != 0 || cd_disk != 0 {
        return Err("Multi-disk ZIP archives are not supported".into());
    }
    let entry_count = read_u16_le(data, eocd_off + 10)
        .ok_or_else(|| "Truncated ZIP EOCD entry count".to_string())?
        as usize;
    let cd_size = read_u32_le(data, eocd_off + 12)
        .ok_or_else(|| "Truncated ZIP EOCD central directory size".to_string())?
        as usize;
    let cd_offset = read_u32_le(data, eocd_off + 16)
        .ok_or_else(|| "Truncated ZIP EOCD central directory offset".to_string())?
        as usize;

    if entry_count == 0xffff || cd_size == 0xffff_ffff || cd_offset == 0xffff_ffff {
        return Err("ZIP64 archives are not supported".into());
    }
    if entry_count > MAX_ENTRIES {
        return Err(format!(
            "ZIP archive has {entry_count} entries (exceeds {MAX_ENTRIES} entry limit)"
        ));
    }
    let cd_end = cd_offset
        .checked_add(cd_size)
        .ok_or_else(|| "ZIP central directory offset overflow".to_string())?;
    if cd_end > eocd_off {
        return Err("ZIP central directory extends past EOCD".into());
    }

    std::fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Failed creating extract directory: {e}"))?;

    let mut extracted = Vec::new();
    let mut total_uncompressed: usize = 0;
    let mut pos = cd_offset;

    for _ in 0..entry_count {
        if pos + 46 > cd_end || data.get(pos..pos + 4) != Some(&CD_HEADER_SIG) {
            return Err("Corrupt ZIP central directory entry".into());
        }
        let version_made_by = read_u16_le(data, pos + 4).unwrap_or(0);
        let flags = read_u16_le(data, pos + 8).unwrap_or(0);
        let method = read_u16_le(data, pos + 10).unwrap_or(0);
        let expected_crc = read_u32_le(data, pos + 16).unwrap_or(0);
        let comp_size = read_u32_le(data, pos + 20).unwrap_or(0) as usize;
        let uncomp_size = read_u32_le(data, pos + 24).unwrap_or(0) as usize;
        let name_len = read_u16_le(data, pos + 28).unwrap_or(0) as usize;
        let extra_len = read_u16_le(data, pos + 30).unwrap_or(0) as usize;
        let comment_len = read_u16_le(data, pos + 32).unwrap_or(0) as usize;
        let external_attr = read_u32_le(data, pos + 38).unwrap_or(0);
        let lfh_offset = read_u32_le(data, pos + 42).unwrap_or(0) as usize;

        if comp_size == 0xffff_ffff || uncomp_size == 0xffff_ffff || lfh_offset == 0xffff_ffff {
            return Err("ZIP64 entry is not supported".into());
        }
        if (flags & 0x0001) != 0 {
            return Err("Encrypted ZIP archives are not supported".into());
        }

        let name_start = pos + 46;
        let name_end = name_start + name_len;
        let next_pos = name_end + extra_len + comment_len;
        if next_pos > cd_end {
            return Err("Truncated ZIP central directory filename/extra".into());
        }
        let raw_name = std::str::from_utf8(&data[name_start..name_end])
            .map_err(|_| "ZIP entry filename is not valid UTF-8".to_string())?;

        // Reject UNIX symlinks (upper 16 bits of external_attr store st_mode when creator OS == 3).
        let creator_os = version_made_by >> 8;
        if creator_os == 3 {
            let unix_mode = (external_attr >> 16) & 0o170000;
            if unix_mode == 0o120000 {
                return Err(format!("Symlink entry rejected in ZIP archive: {raw_name}"));
            }
        }

        let rel_path_opt = sanitize_zip_entry_path(raw_name)?;
        pos = next_pos;

        let Some(rel_path) = rel_path_opt else {
            continue;
        };

        if uncomp_size > MAX_ENTRY_UNCOMPRESSED_BYTES {
            return Err(format!(
                "ZIP entry '{raw_name}' exceeds {} MB limit",
                MAX_ENTRY_UNCOMPRESSED_BYTES / (1024 * 1024)
            ));
        }
        total_uncompressed = total_uncompressed
            .checked_add(uncomp_size)
            .ok_or_else(|| "ZIP uncompressed total size overflow".to_string())?;
        if total_uncompressed > MAX_TOTAL_UNCOMPRESSED_BYTES {
            return Err(format!(
                "ZIP archive exceeds {} MB total uncompressed limit",
                MAX_TOTAL_UNCOMPRESSED_BYTES / (1024 * 1024)
            ));
        }

        if lfh_offset + 30 > data.len() || data.get(lfh_offset..lfh_offset + 4) != Some(&LFH_SIG) {
            return Err(format!("Corrupt local file header for '{raw_name}'"));
        }
        let lfh_name_len = read_u16_le(data, lfh_offset + 26).unwrap_or(0) as usize;
        let lfh_extra_len = read_u16_le(data, lfh_offset + 28).unwrap_or(0) as usize;
        let payload_start = lfh_offset
            .checked_add(30)
            .and_then(|v| v.checked_add(lfh_name_len))
            .and_then(|v| v.checked_add(lfh_extra_len))
            .ok_or_else(|| "ZIP local file header offset overflow".to_string())?;
        let payload_end = payload_start
            .checked_add(comp_size)
            .ok_or_else(|| "ZIP entry payload overflow".to_string())?;
        if payload_end > cd_offset {
            return Err(format!("ZIP entry '{raw_name}' payload is out of bounds"));
        }
        let comp_slice = &data[payload_start..payload_end];

        let out_bytes = match method {
            0 => {
                if comp_size != uncomp_size {
                    return Err(format!("Stored ZIP entry '{raw_name}' size mismatch"));
                }
                comp_slice.to_vec()
            }
            8 => {
                let mut decoder = DeflateDecoder::new(comp_slice);
                let mut out = Vec::with_capacity(uncomp_size.min(1024 * 1024));
                let mut limited = (&mut decoder).take((uncomp_size as u64) + 1);
                limited
                    .read_to_end(&mut out)
                    .map_err(|e| format!("Failed decompressing ZIP entry '{raw_name}': {e}"))?;
                if out.len() != uncomp_size {
                    return Err(format!(
                        "ZIP entry '{raw_name}' uncompressed size mismatch (expected {uncomp_size}, got {})",
                        out.len()
                    ));
                }
                out
            }
            other => {
                return Err(format!(
                    "Unsupported ZIP compression method {other} for '{raw_name}'"
                ));
            }
        };

        let mut crc = Crc::new();
        crc.update(&out_bytes);
        if crc.sum() != expected_crc {
            return Err(format!("ZIP entry '{raw_name}' failed CRC32 verification"));
        }

        let out_path = dest_dir.join(&rel_path);
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating parent directory for '{raw_name}': {e}"))?;
        }
        std::fs::write(&out_path, &out_bytes)
            .map_err(|e| format!("Failed writing extracted file '{raw_name}': {e}"))?;
        extracted.push(out_path);
    }

    Ok(extracted)
}

/// Writes an in-memory standard ZIP archive (UTF-8 filenames, CRC32 verified, Deflate with
/// Stored fallback when already compressed). Rejects unsafe or duplicate entry paths.
pub fn write_zip_entries(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    const UTF8_FLAG: u16 = 0x0800;

    if entries.len() > MAX_ENTRIES {
        return Err(format!(
            "Cannot write ZIP with {} entries (exceeds {MAX_ENTRIES} limit)",
            entries.len()
        ));
    }

    let mut seen = HashSet::with_capacity(entries.len());
    let mut out = Vec::new();
    let mut cd = Vec::new();
    let mut total_uncompressed: usize = 0;

    for (raw_name, content) in entries {
        let Some(clean_rel) = sanitize_zip_entry_path(raw_name)? else {
            return Err(format!("ZIP entry path cannot be a directory: {raw_name}"));
        };
        let norm_name = clean_rel
            .iter()
            .map(|p| p.to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        if norm_name.len() > u16::MAX as usize {
            return Err(format!("ZIP entry path is too long: {norm_name}"));
        }
        if !seen.insert(norm_name.to_ascii_lowercase()) {
            return Err(format!("Duplicate ZIP entry path: {norm_name}"));
        }
        if content.len() > MAX_ENTRY_UNCOMPRESSED_BYTES {
            return Err(format!(
                "ZIP entry '{norm_name}' exceeds {} MB limit",
                MAX_ENTRY_UNCOMPRESSED_BYTES / (1024 * 1024)
            ));
        }
        total_uncompressed = total_uncompressed
            .checked_add(content.len())
            .ok_or_else(|| "ZIP total size overflow".to_string())?;
        if total_uncompressed > MAX_TOTAL_UNCOMPRESSED_BYTES {
            return Err(format!(
                "ZIP archive exceeds {} MB total uncompressed limit",
                MAX_TOTAL_UNCOMPRESSED_BYTES / (1024 * 1024)
            ));
        }

        let lfh_offset = u32::try_from(out.len())
            .map_err(|_| "ZIP archive exceeds 4 GB standard ZIP limit".to_string())?;
        let mut crc = Crc::new();
        crc.update(content);
        let crc32 = crc.sum();

        let (method, payload): (u16, Vec<u8>) = if content.len() >= 64 {
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
            enc.write_all(content)
                .map_err(|e| format!("Failed compressing ZIP entry '{norm_name}': {e}"))?;
            let deflated = enc
                .finish()
                .map_err(|e| format!("Failed finishing ZIP entry '{norm_name}': {e}"))?;
            if deflated.len() < content.len() {
                (8u16, deflated)
            } else {
                (0u16, content.clone())
            }
        } else {
            (0u16, content.clone())
        };

        let comp_len = u32::try_from(payload.len())
            .map_err(|_| format!("ZIP entry '{norm_name}' exceeds 4 GB limit"))?;
        let uncomp_len = u32::try_from(content.len())
            .map_err(|_| format!("ZIP entry '{norm_name}' exceeds 4 GB limit"))?;
        let name_bytes = norm_name.as_bytes();
        let name_len = name_bytes.len() as u16;

        // Local file header
        out.extend_from_slice(&LFH_SIG);
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&UTF8_FLAG.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // time/date
        out.extend_from_slice(&crc32.to_le_bytes());
        out.extend_from_slice(&comp_len.to_le_bytes());
        out.extend_from_slice(&uncomp_len.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&payload);

        // Central directory header
        cd.extend_from_slice(&CD_HEADER_SIG);
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&UTF8_FLAG.to_le_bytes());
        cd.extend_from_slice(&method.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&crc32.to_le_bytes());
        cd.extend_from_slice(&comp_len.to_le_bytes());
        cd.extend_from_slice(&uncomp_len.to_le_bytes());
        cd.extend_from_slice(&name_len.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&lfh_offset.to_le_bytes());
        cd.extend_from_slice(name_bytes);
    }

    let cd_offset = u32::try_from(out.len())
        .map_err(|_| "ZIP archive exceeds 4 GB standard ZIP limit".to_string())?;
    let cd_size = u32::try_from(cd.len())
        .map_err(|_| "ZIP central directory exceeds 4 GB limit".to_string())?;
    let entry_count = u16::try_from(entries.len())
        .map_err(|_| "ZIP entry count exceeds standard ZIP limit".to_string())?;

    out.extend_from_slice(&cd);
    out.extend_from_slice(&EOCD_SIG);
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&entry_count.to_le_bytes());
    out.extend_from_slice(&entry_count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    if out.len() as u64 > MAX_ARCHIVE_BYTES {
        return Err(format!(
            "Archive exceeds {} MB safety limit",
            MAX_ARCHIVE_BYTES / (1024 * 1024)
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::DeflateEncoder;
    use std::io::Write;

    /// Builds a minimal in-memory ZIP archive with optional Deflate compression and optional
    /// streaming bit-3 data descriptor (LFH sizes zeroed, real sizes in Central Directory).
    fn build_test_zip(entries: &[(&str, &[u8], bool, bool)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for &(name, content, deflate, streaming_bit3) in entries {
            let lfh_offset = out.len() as u32;
            let mut crc = Crc::new();
            crc.update(content);
            let crc32 = crc.sum();
            let (method, compressed) = if deflate {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(content).unwrap();
                (8u16, enc.finish().unwrap())
            } else {
                (0u16, content.to_vec())
            };
            let flags: u16 = if streaming_bit3 { 0x0008 } else { 0 };
            let name_bytes = name.as_bytes();

            // Local file header
            out.extend_from_slice(&LFH_SIG);
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&flags.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes()); // time/date
            if streaming_bit3 {
                out.extend_from_slice(&0u32.to_le_bytes());
                out.extend_from_slice(&0u32.to_le_bytes());
                out.extend_from_slice(&0u32.to_le_bytes());
            } else {
                out.extend_from_slice(&crc32.to_le_bytes());
                out.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
                out.extend_from_slice(&(content.len() as u32).to_le_bytes());
            }
            out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name_bytes);
            out.extend_from_slice(&compressed);
            if streaming_bit3 {
                out.extend_from_slice(&crc32.to_le_bytes());
                out.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
                out.extend_from_slice(&(content.len() as u32).to_le_bytes());
            }

            // Central directory header
            cd.extend_from_slice(&CD_HEADER_SIG);
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&flags.to_le_bytes());
            cd.extend_from_slice(&method.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&crc32.to_le_bytes());
            cd.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(content.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&lfh_offset.to_le_bytes());
            cd.extend_from_slice(name_bytes);
        }

        let cd_offset = out.len() as u32;
        let cd_size = cd.len() as u32;
        out.extend_from_slice(&cd);

        // End of central directory
        out.extend_from_slice(&EOCD_SIG);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn extract_safe_zip_handles_stored_deflate_and_streaming_descriptors() {
        let zip_bytes = build_test_zip(&[
            ("config.json", br#"{"nodeType":"RootNode"}"#, true, true),
            ("assets/logo.png", b"\x89PNG\r\n\x1a\ntest", false, false),
        ]);
        let dir = std::env::temp_dir().join(format!(
            "ttl_zip_ok_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let extracted = extract_safe_zip_bytes_to_dir(&zip_bytes, &dir).expect("valid zip");
        assert_eq!(extracted.len(), 2);
        assert_eq!(
            std::fs::read_to_string(dir.join("config.json")).unwrap(),
            r#"{"nodeType":"RootNode"}"#
        );
        assert_eq!(
            std::fs::read(dir.join("assets").join("logo.png")).unwrap(),
            b"\x89PNG\r\n\x1a\ntest"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_safe_zip_rejects_path_traversal_and_bad_crc() {
        let evil = build_test_zip(&[("../escape.txt", b"boom", false, false)]);
        let dir = std::env::temp_dir().join("ttl_zip_traversal_test");
        let err = extract_safe_zip_bytes_to_dir(&evil, &dir).unwrap_err();
        assert!(err.contains("Unsafe ZIP"), "unexpected err: {err}");
        let _ = std::fs::remove_dir_all(&dir);

        let mut bad_crc = build_test_zip(&[("a.txt", b"hello", false, false)]);
        // Flip a byte inside the stored payload ("hello") to break CRC32.
        let payload_pos = bad_crc
            .windows(5)
            .position(|w| w == b"hello")
            .expect("payload bytes");
        bad_crc[payload_pos] ^= 0xff;
        let dir2 = std::env::temp_dir().join("ttl_zip_crc_test");
        let err2 = extract_safe_zip_bytes_to_dir(&bad_crc, &dir2).unwrap_err();
        assert!(err2.contains("CRC32"), "unexpected err2: {err2}");
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[test]
    fn write_zip_entries_roundtrips_deflate_stored_and_rejects_unsafe_paths() {
        let compressible = "TikTok Rust Lite scene payload ".repeat(40).into_bytes();
        let tiny_bin = b"\x89PNG\r\n\x1a\n".to_vec();
        let bytes = write_zip_entries(&[
            ("scenes.json".into(), compressible.clone()),
            ("assets/0_overlay_é.png".into(), tiny_bin.clone()),
        ])
        .expect("write zip");

        let dir = std::env::temp_dir().join(format!(
            "ttl_zip_write_rt_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let extracted = extract_safe_zip_bytes_to_dir(&bytes, &dir).expect("extract zip");
        assert_eq!(extracted.len(), 2);
        assert_eq!(
            std::fs::read(dir.join("scenes.json")).unwrap(),
            compressible
        );
        assert_eq!(
            std::fs::read(dir.join("assets").join("0_overlay_é.png")).unwrap(),
            tiny_bin
        );
        let _ = std::fs::remove_dir_all(&dir);

        assert!(write_zip_entries(&[("../bad.txt".into(), b"x".to_vec())]).is_err());
        assert!(
            write_zip_entries(&[
                ("assets/a.png".into(), b"1".to_vec()),
                ("assets/A.png".into(), b"2".to_vec()),
            ])
            .is_err()
        );
    }
}
