use super::*;

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let slice = buf.get(off..off + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let slice = buf.get(off..off + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

/// Locates the NSIS `firstheader` inside the initial PE prefix and returns
/// `(hdr_abs_off, hdr_comp_len, hdr_is_compressed, db_abs_base, total_archive_len)`.
pub fn find_nsis_firstheader(prefix: &[u8]) -> Result<(u64, u64, bool, u64, u64), String> {
    let sig_pos = prefix
        .windows(NSIS_SIG.len())
        .position(|w| w == NSIS_SIG)
        .ok_or_else(|| "NSIS NullsoftInst signature not found in installer prefix".to_string())?;
    if sig_pos < 4 {
        return Err("NSIS header offset underflow".into());
    }
    let firstheader_off = sig_pos - 4;
    let total_len = read_u32_le(prefix, firstheader_off + 24)
        .ok_or_else(|| "Truncated NSIS firstheader".to_string())? as u64;
    let raw_hdr_len = read_u32_le(prefix, firstheader_off + 28)
        .ok_or_else(|| "Truncated NSIS header size prefix".to_string())?;
    let hdr_is_compressed = (raw_hdr_len & 0x8000_0000) != 0;
    let hdr_comp_len = (raw_hdr_len & 0x7FFF_FFFF) as u64;
    if !(64..=16 * 1024 * 1024).contains(&hdr_comp_len) {
        return Err(format!("Unexpected NSIS header size: {hdr_comp_len}"));
    }
    let hdr_abs_off = (firstheader_off + 32) as u64;
    let db_abs_base = hdr_abs_off + hdr_comp_len;
    Ok((
        hdr_abs_off,
        hdr_comp_len,
        hdr_is_compressed,
        db_abs_base,
        total_len,
    ))
}

fn decode_nsis_utf16_string(str_buf: &[u8], idx: u32) -> String {
    let mut p = (idx as usize).saturating_mul(2);
    let mut out = String::new();
    while let Some(ch) = read_u16_le(str_buf, p) {
        p += 2;
        if ch == 0 {
            break;
        }
        if (1..=4).contains(&ch) {
            if let Some(v) = read_u16_le(str_buf, p) {
                p += 2;
                out.push_str(&format!("<V{ch}:{v:x}>"));
            }
            continue;
        }
        if let Some(c) = char::from_u32(ch as u32) {
            out.push(c);
        }
    }
    out
}

/// Parses an inflated Unicode NSIS header into a filtered list of files and exact datablock spans.
pub fn parse_nsis_manifest_with_filter<F>(
    inflated_hdr: &[u8],
    db_abs_base: u64,
    total_archive_len: u64,
    hdr_comp_len: u64,
    mut classify: F,
) -> Result<NsisManifest, String>
where
    F: FnMut(&str) -> Option<bool>,
{
    if inflated_hdr.len() < 68 {
        return Err("Inflated NSIS header is too small".into());
    }
    let entries_off = read_u32_le(inflated_hdr, 4 + 2 * 8).unwrap_or(0) as usize;
    let entries_num = read_u32_le(inflated_hdr, 8 + 2 * 8).unwrap_or(0) as usize;
    let strings_off = read_u32_le(inflated_hdr, 4 + 3 * 8).unwrap_or(0) as usize;
    let lang_off = read_u32_le(inflated_hdr, 4 + 4 * 8)
        .map(|v| v as usize)
        .filter(|&v| v > strings_off && v <= inflated_hdr.len())
        .unwrap_or(inflated_hdr.len());

    if entries_off
        .checked_add(entries_num.saturating_mul(28))
        .is_none_or(|end| end > inflated_hdr.len())
    {
        return Err("NSIS entries block exceeds header bounds".into());
    }
    if strings_off >= lang_off {
        return Err("NSIS strings block is empty or invalid".into());
    }
    let str_buf = &inflated_hdr[strings_off..lang_off];

    // First pass: detect saved base-dir variable tag (e.g. `<V3:809f>`) used by SetOutPath sub-blocks
    let mut sub_var_counts: HashMap<String, usize> = HashMap::new();
    for i in 0..entries_num {
        let base = entries_off + i * 28;
        let op = read_u32_le(inflated_hdr, base).unwrap_or(0);
        let p0 = read_u32_le(inflated_hdr, base + 4).unwrap_or(0);
        let p1 = read_u32_le(inflated_hdr, base + 8).unwrap_or(0);
        if op == 11 && p1 == 1 {
            let s = decode_nsis_utf16_string(str_buf, p0);
            if s.starts_with("<V3:")
                && let Some(end) = s.find('>')
            {
                let token = &s[..=end];
                if s[end + 1..].contains("\\sdk\\lib") {
                    *sub_var_counts.entry(token.to_string()).or_insert(0) += 1;
                }
            }
        }
    }
    let saved_base_var = sub_var_counts
        .into_iter()
        .max_by_key(|(_, c)| *c)
        .map(|(k, _)| k);

    // Second pass: walk EW_CREATEDIR (11) and EW_EXTRACTFILE (20) to reconstruct all extracted files
    let mut base_dir = String::new();
    let mut cur_dir = String::new();
    let mut raw_files: Vec<(String, String, u64)> = Vec::new();
    let mut unique_offsets = BTreeSet::new();

    for i in 0..entries_num {
        let base = entries_off + i * 28;
        let op = read_u32_le(inflated_hdr, base).unwrap_or(0);
        let p0 = read_u32_le(inflated_hdr, base + 4).unwrap_or(0);
        let p1 = read_u32_le(inflated_hdr, base + 8).unwrap_or(0);
        let p2 = read_u32_le(inflated_hdr, base + 12).unwrap_or(0) as u64;
        if op == 11 && p1 == 1 {
            let raw = decode_nsis_utf16_string(str_buf, p0);
            if let Some(ref var_tok) = saved_base_var
                && let Some(rest) = raw.strip_prefix(var_tok.as_str())
            {
                cur_dir = format!("{base_dir}{rest}");
            } else {
                base_dir = raw.clone();
                cur_dir = raw;
            }
        } else if op == 20 {
            let name = decode_nsis_utf16_string(str_buf, p1);
            if !name.is_empty() && !name.contains("<V") {
                unique_offsets.insert(p2);
                raw_files.push((cur_dir.clone(), name, p2));
            }
        }
    }

    let root_prefix = raw_files
        .iter()
        .find(|(_, name, _)| name.eq_ignore_ascii_case("TikTok LIVE Studio.exe"))
        .map(|(dir, _, _)| dir.clone())
        .ok_or_else(|| "TikTok LIVE Studio.exe entry not found in NSIS manifest".to_string())?;

    let sorted_offs: Vec<u64> = unique_offsets.into_iter().collect();
    let total_db_len = total_archive_len.saturating_sub(28 + 4 + hdr_comp_len);
    let mut span_by_off: HashMap<u64, u64> = HashMap::with_capacity(sorted_offs.len());
    for (idx, &off) in sorted_offs.iter().enumerate() {
        let next = sorted_offs.get(idx + 1).copied().unwrap_or(total_db_len);
        if next > off {
            span_by_off.insert(off, next - off);
        }
    }

    let mut files = Vec::new();
    let mut seen_paths = HashMap::<String, usize>::new();
    for (dir, name, db_offset) in raw_files {
        let Some(after_root) = dir.strip_prefix(root_prefix.as_str()) else {
            continue;
        };
        let rel_dir = after_root.trim_start_matches(['\\', '/']);
        let rel_path = if rel_dir.is_empty() {
            name
        } else {
            format!("{rel_dir}/{name}").replace('\\', "/")
        };
        let Some(temp_only) = classify(&rel_path) else {
            continue;
        };
        let Some(&comp_span) = span_by_off.get(&db_offset) else {
            continue;
        };
        if comp_span < 4 {
            continue;
        }
        let key = rel_path.to_ascii_lowercase();
        if let Some(&prev_idx) = seen_paths.get(&key) {
            files[prev_idx] = NsisEngineFile {
                rel_path,
                db_offset,
                comp_span,
                temp_only,
            };
        } else {
            seen_paths.insert(key, files.len());
            files.push(NsisEngineFile {
                rel_path,
                db_offset,
                comp_span,
                temp_only,
            });
        }
    }

    files.sort_by_key(|f| f.db_offset);
    let total_download_bytes: u64 = files.iter().map(|f| f.comp_span).sum();
    if files.is_empty() {
        return Err("Filtered NSIS manifest contained zero engine files".into());
    }

    Ok(NsisManifest {
        db_abs_base,
        files,
        total_download_bytes,
    })
}

/// Parses an inflated Unicode NSIS header into the filtered list of core engine files and exact
/// datablock byte spans.
pub fn parse_nsis_engine_manifest(
    inflated_hdr: &[u8],
    db_abs_base: u64,
    total_archive_len: u64,
    hdr_comp_len: u64,
) -> Result<NsisManifest, String> {
    parse_nsis_manifest_with_filter(
        inflated_hdr,
        db_abs_base,
        total_archive_len,
        hdr_comp_len,
        classify_engine_file,
    )
}

/// Coalesces nearby wanted NSIS files into bounded HTTP Range batches so we avoid hundreds of tiny
/// round-trips while still skipping hundreds of megabytes of unused TikTok UI/AI/AR bloat.
pub fn coalesce_range_batches(
    manifest: &NsisManifest,
    max_gap_bytes: u64,
    max_batch_bytes: u64,
) -> Vec<RangeBatch> {
    let mut batches: Vec<RangeBatch> = Vec::new();
    for (idx, file) in manifest.files.iter().enumerate() {
        let start = manifest.db_abs_base + file.db_offset;
        let end_inc = start + file.comp_span - 1;
        if let Some(last) = batches.last_mut() {
            let gap = start.saturating_sub(last.abs_end_inclusive + 1);
            let next_span = (end_inc.max(last.abs_end_inclusive) - last.abs_start) + 1;
            if gap <= max_gap_bytes && next_span <= max_batch_bytes {
                last.abs_end_inclusive = last.abs_end_inclusive.max(end_inc);
                last.file_indices.push(idx);
                continue;
            }
        }
        batches.push(RangeBatch {
            abs_start: start,
            abs_end_inclusive: end_inc,
            file_indices: vec![idx],
        });
    }
    batches
}

fn inflate_raw_deflate_bounded(bytes: &[u8], max_bytes: u64) -> Result<Vec<u8>, String> {
    let mut dec = DeflateDecoder::new(bytes).take(max_bytes.saturating_add(1));
    let mut out = Vec::new();
    dec.read_to_end(&mut out)
        .map_err(|e| format!("Raw deflate decompression failed: {e}"))?;
    if out.len() as u64 > max_bytes {
        return Err(format!(
            "Decompressed NSIS entry exceeded safety limit ({max_bytes} bytes)"
        ));
    }
    Ok(out)
}

pub(super) fn inflate_raw_deflate(bytes: &[u8]) -> Result<Vec<u8>, String> {
    inflate_raw_deflate_bounded(bytes, MAX_NSIS_INFLATED_FILE_BYTES)
}

/// Extracts a single NSIS datablock entry and validates its size against NSIS block metadata:
/// - `4 + payload_len <= comp_span` (fits within the NSIS manifest span; gaps can exist when
///   non-`EW_EXTRACTFILE` datablock entries such as uninstaller/plugin blobs sit between files)
/// - uncompressed entries have `out.len() == payload_len`
/// - compressed entries inflate cleanly within `MAX_NSIS_INFLATED_FILE_BYTES`.
pub fn extract_and_verify_nsis_entry(
    chunk: &[u8],
    rel_off: usize,
    comp_span: u64,
    rel_path: &str,
) -> Result<Vec<u8>, String> {
    let (payload, compressed) = entry_payload(chunk, rel_off, comp_span, rel_path)?;
    if compressed {
        inflate_raw_deflate_bounded(payload, MAX_NSIS_INFLATED_FILE_BYTES)
            .map_err(|e| format!("Failed decompressing {rel_path}: {e}"))
    } else {
        Ok(payload.to_vec())
    }
}

pub(super) fn entry_payload<'a>(
    chunk: &'a [u8],
    rel_off: usize,
    comp_span: u64,
    rel_path: &str,
) -> Result<(&'a [u8], bool), String> {
    let raw_len = read_u32_le(chunk, rel_off)
        .ok_or_else(|| format!("Truncated NSIS entry header for {rel_path}"))?;
    let compressed = (raw_len & 0x8000_0000) != 0;
    let payload_len = (raw_len & 0x7FFF_FFFF) as u64;
    let declared_span = 4u64
        .checked_add(payload_len)
        .ok_or_else(|| format!("NSIS entry length overflow for {rel_path}"))?;
    if declared_span > comp_span {
        return Err(format!(
            "NSIS size check failed for '{rel_path}': block header declares {declared_span} bytes (4 + {payload_len}), exceeding manifest span of {comp_span} bytes"
        ));
    }
    let payload_end = rel_off
        .checked_add(4)
        .and_then(|s| s.checked_add(payload_len as usize))
        .ok_or_else(|| format!("NSIS slice offset overflow for {rel_path}"))?;
    let payload = chunk
        .get(rel_off + 4..payload_end)
        .ok_or_else(|| format!("Truncated NSIS payload for {rel_path}"))?;
    Ok((payload, compressed))
}

/// Fetches and parses `md5.json` from the NSIS archive over HTTP Range before any engine files
/// are staged. `md5.json` is kept only in memory and never written to the staged runtime.
pub(super) fn fetch_nsis_md5_manifest(
    release_url: &str,
    inflated_hdr: &[u8],
    db_abs_base: u64,
    total_archive_len: u64,
    hdr_comp_len: u64,
    cancel: &AtomicBool,
) -> Result<Md5Manifest, String> {
    let md5_only = parse_nsis_manifest_with_filter(
        inflated_hdr,
        db_abs_base,
        total_archive_len,
        hdr_comp_len,
        |p| p.eq_ignore_ascii_case("md5.json").then_some(true),
    )
    .map_err(|e| format!("Integrity check failed: md5.json not found in TikTok package ({e})"))?;

    let md5_file = md5_only
        .files
        .first()
        .ok_or_else(|| "Integrity check failed: md5.json entry missing in manifest".to_string())?;
    let start = md5_only.db_abs_base + md5_file.db_offset;
    let end_inc = start + md5_file.comp_span - 1;
    let (_, chunk) =
        winhttp_client::https_get_bytes(release_url, Some((start, end_inc)), Some(cancel), |_| {})?;
    let raw_json =
        extract_and_verify_nsis_entry(&chunk, 0, md5_file.comp_span, &md5_file.rel_path)?;
    Md5Manifest::parse(&raw_json)
}
