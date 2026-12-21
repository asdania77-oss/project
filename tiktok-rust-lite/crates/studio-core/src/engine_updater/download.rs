use super::*;
use std::io::Write;
use std::time::{Duration, Instant};

pub(super) fn load_manifest(
    url: &str,
    cancel: &AtomicBool,
    filter: impl FnMut(&str) -> Option<bool>,
) -> Result<(NsisManifest, Md5Manifest), String> {
    let range = |start, end| {
        winhttp_client::https_get_bytes(url, Some((start, end)), Some(cancel), |_| {})
            .map(|(_, data)| data)
    };
    let mut prefix = range(0, 262_143)?;
    let (offset, len, compressed, base, archive_len) = find_nsis_firstheader(&prefix)?;
    if base > prefix.len() as u64 {
        prefix.extend(range(prefix.len() as u64, base - 1)?);
    }
    let header = &prefix[offset as usize..base as usize];
    let inflated;
    let header = if compressed {
        inflated = inflate_raw_deflate(header)?;
        inflated.as_slice()
    } else {
        header
    };
    let manifest = parse_nsis_manifest_with_filter(header, base, archive_len, len, filter)?;
    let hashes = fetch_nsis_md5_manifest(url, header, base, archive_len, len, cancel)?;
    Ok((manifest, hashes))
}

pub(super) fn prepare_stage(dir: &Path) -> Result<StagingDirGuard, String> {
    // Only the worker that successfully creates this directory owns its contents.
    std::fs::create_dir(dir).map_err(|e| format!("Creating {}: {e}", dir.display()))?;
    Ok(StagingDirGuard::new(dir.to_owned()))
}

// Hash as we write. Large DLLs must not occupy a second, inflated buffer in memory.
fn copy_entry(
    mut input: impl Read,
    mut output: impl Write,
    cancel: &AtomicBool,
) -> Result<[u8; 16], String> {
    let mut hasher = Md5::new();
    let mut block = [0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Download cancelled".into());
        }
        let n = input.read(&mut block).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > MAX_NSIS_INFLATED_FILE_BYTES {
            return Err("Decompressed file exceeds safety limit".into());
        }
        let bytes = &block[..n];
        hasher.update(bytes);
        output.write_all(bytes).map_err(|e| e.to_string())?;
    }
    Ok(hasher.finalize().into())
}

pub(super) fn stage_files(
    url: &str,
    manifest: NsisManifest,
    hashes: &Md5Manifest,
    stage: &Path,
    cancel: &AtomicBool,
    label: &str,
    mut emit: impl FnMut(EngineDownloadProgress),
) -> Result<u64, String> {
    let batches = coalesce_range_batches(&manifest, 0, 12 * 1024 * 1024);
    let total_bytes = batches
        .iter()
        .map(|b| b.abs_end_inclusive - b.abs_start + 1)
        .sum();
    let mut downloaded_bytes = 0;
    let mut files_done = 0;
    let mut progress = |downloaded_bytes, files_done| {
        emit(EngineDownloadProgress {
            stage: label.to_owned(),
            downloaded_bytes,
            total_bytes,
            files_done,
            files_total: manifest.files.len(),
        })
    };
    // Publish the total before waiting for the first CDN response. A byte-only
    // threshold can leave slow connections without updates for many seconds.
    progress(0, 0);
    let interval = Duration::from_millis(250);
    let mut last_update = Instant::now();
    for batch in batches {
        let (_, chunk) = winhttp_client::https_get_bytes(
            url,
            Some((batch.abs_start, batch.abs_end_inclusive)),
            Some(cancel),
            |n| {
                downloaded_bytes += n as u64;
                if downloaded_bytes == n as u64 || last_update.elapsed() >= interval {
                    progress(downloaded_bytes, files_done);
                    last_update = Instant::now();
                }
            },
        )?;
        // A large batch can take time to unpack, even after its last byte arrived.
        progress(downloaded_bytes, files_done);
        last_update = Instant::now();
        for idx in batch.file_indices {
            let f = &manifest.files[idx];
            let offset = (manifest.db_abs_base + f.db_offset - batch.abs_start) as usize;
            let (payload, compressed) =
                nsis::entry_payload(&chunk, offset, f.comp_span, &f.rel_path)?;
            let rel = if f.temp_only {
                "_tmp_main_bundle.js"
            } else {
                &f.rel_path
            };
            if !Path::new(rel)
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_)))
            {
                return Err(format!("Unsafe archive path: {rel}"));
            }
            let path = stage.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
            let file = std::fs::File::create(&path).map_err(|e| format!("Creating {rel}: {e}"))?;
            let digest = if compressed {
                copy_entry(DeflateDecoder::new(payload), file, cancel)
            } else {
                copy_entry(payload, file, cancel)
            }
            .map_err(|e| format!("Extracting {rel}: {e}"))?;
            hashes.verify_digest(&f.rel_path, digest)?;
            files_done += 1;
            if last_update.elapsed() >= interval {
                progress(downloaded_bytes, files_done);
                last_update = Instant::now();
            }
        }
        progress(downloaded_bytes, files_done);
    }
    Ok(total_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streamed_extraction_checks_all_blocks_and_honors_cancel() {
        let data = vec![37u8; 150_007];
        let mut out = Vec::new();
        let digest = copy_entry(data.as_slice(), &mut out, &AtomicBool::new(false)).unwrap();
        assert_eq!(out, data);
        let expected = format!(r#"{{"files":{{"main.dll":"{:x}"}}}}"#, Md5::digest(&data));
        let hashes = Md5Manifest::parse(expected.as_bytes()).unwrap();
        hashes.verify_digest("main.dll", digest).unwrap();
        assert!(hashes.verify_digest("main.dll", [0; 16]).is_err());
        out.clear();
        assert!(copy_entry(data.as_slice(), &mut out, &AtomicBool::new(true)).is_err());
        assert!(out.is_empty());
    }
}
