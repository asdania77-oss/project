use super::*;

#[derive(Debug, Clone)]
pub struct BrandIcon {
    pub ico_path: PathBuf,
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Decodes the highest-resolution PNG entry from a Windows .ico container.
pub fn decode_ico_best_rgba(ico_bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    if ico_bytes.len() < 6 {
        return None;
    }
    let reserved = u16::from_le_bytes([ico_bytes[0], ico_bytes[1]]);
    let icon_type = u16::from_le_bytes([ico_bytes[2], ico_bytes[3]]);
    let count = u16::from_le_bytes([ico_bytes[4], ico_bytes[5]]) as usize;
    if reserved != 0 || icon_type != 1 || count == 0 {
        return None;
    }
    let capped = count.min(64);
    let mut best: Option<(u32, u16, &[u8])> = None;
    for i in 0..capped {
        let off = 6 + i * 16;
        let Some(entry) = ico_bytes.get(off..off + 16) else {
            break;
        };
        let w = if entry[0] == 0 { 256 } else { entry[0] as u32 };
        let h = if entry[1] == 0 { 256 } else { entry[1] as u32 };
        let bpp = u16::from_le_bytes([entry[6], entry[7]]);
        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let data_off = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        if size < PNG_SIGNATURE.len() {
            continue;
        }
        let Some(end) = data_off.checked_add(size) else {
            continue;
        };
        let Some(slice) = ico_bytes.get(data_off..end) else {
            continue;
        };
        if slice.get(..8) != Some(&PNG_SIGNATURE) {
            continue;
        }
        let rank = (w.max(h), bpp);
        let replace = best.is_none_or(|(bw, bbpp, _)| rank > (bw, bbpp));
        if replace {
            best = Some((rank.0, rank.1, slice));
        }
    }
    let (_, _, png_slice) = best?;
    let rgba = image::load_from_memory(png_slice).ok()?.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    if w == 0 || h == 0 || w > 1024 || h > 1024 {
        return None;
    }
    Some((rgba.into_raw(), w, h))
}

pub fn resolve_app_brand_icon_path(project_root: &Path) -> Option<PathBuf> {
    let path = project_root.join("assets").join("tiktok-rust-lite.ico");
    path.is_file().then_some(path)
}

pub fn load_app_brand_icon(project_root: &Path) -> Option<BrandIcon> {
    let ico_path = resolve_app_brand_icon_path(project_root)?;
    let meta = std::fs::metadata(&ico_path).ok()?;
    if meta.len() == 0 || meta.len() > MAX_ICO_BYTES {
        return None;
    }
    let bytes = std::fs::read(&ico_path).ok()?;
    let (rgba, width, height) = decode_ico_best_rgba(&bytes)?;
    Some(BrandIcon {
        ico_path,
        rgba,
        width,
        height,
    })
}

pub fn decode_image_bytes_to_color_image(bytes: &[u8]) -> Option<ColorImage> {
    let dyn_img = image::load_from_memory(bytes).ok()?;
    let rgba = dyn_img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

pub fn decode_avatar_bytes_to_color_image(bytes: &[u8]) -> Option<ColorImage> {
    let dyn_img = image::load_from_memory(bytes).ok()?;
    let rgba = dyn_img.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    if w == 0 || h == 0 {
        return None;
    }
    let side = w.min(h);
    let square = if w != h {
        let x0 = (w - side) / 2;
        let y0 = (h - side) / 2;
        image::imageops::crop_imm(&rgba, x0, y0, side, side).to_image()
    } else {
        rgba
    };
    let final_img = if square.width() > 64 {
        image::imageops::resize(&square, 64, 64, FilterType::Triangle)
    } else {
        square
    };
    let size = [final_img.width() as usize, final_img.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, final_img.as_raw()))
}

pub fn load_image_file_to_color_image(
    path: &Path,
    _target_phys_size: Option<(u32, u32)>,
) -> Option<ColorImage> {
    let bytes = std::fs::read(path).ok()?;
    let dyn_img = image::load_from_memory(&bytes).ok()?;
    let rgba = dyn_img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

/// Synthesizes a short 16-bit mono PCM WAV chime in memory as a fallback when TikTok OG's
/// default `coins.wav` / `ding.wav` is not yet present in `.runtime/resources/app/static/sound/`.
fn synthesize_fallback_alert_wav(kind: crate::obs_model::LiveFeedKind) -> Vec<u8> {
    let sample_rate: u32 = 22_050;
    let notes: &[(f32, f32)] = match kind {
        crate::obs_model::LiveFeedKind::Gift => &[(987.77, 0.09), (1318.51, 0.16)], // B5 -> E6 coin chime
        crate::obs_model::LiveFeedKind::Follow => &[(880.0, 0.14)], // A5 bright ding
        crate::obs_model::LiveFeedKind::Share => {
            &[(659.25, 0.065), (880.0, 0.065), (1318.51, 0.18)] // E5 -> A5 -> E6 studio share chime
        }
        _ => &[(880.0, 0.12)],
    };
    let mut samples: Vec<i16> = Vec::new();
    for &(freq, dur_s) in notes {
        let count = ((sample_rate as f32) * dur_s) as usize;
        for i in 0..count {
            let t = (i as f32) / (sample_rate as f32);
            let attack = ((i as f32) / 140.0).min(1.0);
            let decay = (1.0 - (i as f32) / (count.max(1) as f32)).powf(1.6);
            let wave = (2.0 * std::f32::consts::PI * freq * t).sin()
                + 0.22 * (4.0 * std::f32::consts::PI * freq * t).sin();
            let sample = (wave * attack * decay * 0.24 * i16::MAX as f32) as i16;
            samples.push(sample);
        }
    }
    let data_bytes = (samples.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for s in samples {
        wav.extend_from_slice(&s.to_le_bytes());
    }
    wav
}

/// Resolves the audio file to play for a Live Feed alert (`Follow`, `Gift`, `Share`):
/// 1. User's custom imported audio file (if configured and exists on disk).
/// 2. TikTok OG's default sound in `.runtime/resources/app/static/sound/{coins.wav,ding.wav}`.
pub fn resolve_live_alert_sound_path(
    kind: crate::obs_model::LiveFeedKind,
    project_root: &Path,
    settings: &crate::obs_model::LiveFeedSettings,
) -> Option<PathBuf> {
    let custom = settings.custom_sound_for(kind);
    if !custom.is_empty() {
        let p = PathBuf::from(custom);
        if p.is_file() {
            return Some(p);
        }
    }
    let default_name = match kind {
        crate::obs_model::LiveFeedKind::Gift => "coins.wav",
        crate::obs_model::LiveFeedKind::Follow => "ding.wav",
        // TikTok LIVE Studio 1.41.2 desktop package only bundles coins.wav and ding.wav;
        // Share uses its own distinct synthesized chime unless the user imports a custom file.
        crate::obs_model::LiveFeedKind::Share => return None,
        _ => return None,
    };
    let og_path = project_root
        .join(".runtime")
        .join("resources")
        .join("app")
        .join("static")
        .join("sound")
        .join(default_name);
    if og_path.is_file() {
        Some(og_path)
    } else {
        None
    }
}

/// Plays a non-blocking alert sound for Follow, Gift, or Share on a background thread.
/// Uses TikTok OG's default `coins.wav`/`ding.wav` (or synthesized chime fallback) unless the
/// user imported a custom `.wav`/`.mp3`/`.m4a`/`.wma` file.
pub fn play_live_alert_sound(
    kind: crate::obs_model::LiveFeedKind,
    project_root: &Path,
    settings: &crate::obs_model::LiveFeedSettings,
) {
    #[cfg(target_os = "windows")]
    {
        #[link(name = "winmm")]
        unsafe extern "system" {
            fn PlaySoundW(
                psz_sound: *const u16,
                hmod: *mut std::ffi::c_void,
                fdw_sound: u32,
            ) -> i32;
            fn mciSendStringW(
                lpsz_command: *const u16,
                lpsz_return_string: *mut u16,
                cch_return: u32,
                hwnd_callback: *mut std::ffi::c_void,
            ) -> u32;
        }
        const SND_SYNC: u32 = 0x0000;
        const SND_NODEFAULT: u32 = 0x0002;
        const SND_MEMORY: u32 = 0x0004;
        const SND_FILENAME: u32 = 0x0002_0000;

        let path_opt = resolve_live_alert_sound_path(kind, project_root, settings);
        std::thread::spawn(move || {
            if let Some(path) = path_opt {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if ext == "wav" {
                    let w = studio_core::win32_util::wide_null_path(&path);
                    // SAFETY: `w` is a NUL-terminated UTF-16 file path that outlives synchronous
                    // `PlaySoundW(..., SND_FILENAME | SND_SYNC | SND_NODEFAULT)`.
                    unsafe {
                        let _ = PlaySoundW(
                            w.as_ptr(),
                            std::ptr::null_mut(),
                            SND_FILENAME | SND_SYNC | SND_NODEFAULT,
                        );
                    }
                    return;
                }
                // Custom MP3 / M4A / WMA via Win32 MCI (cleanly closed after playback)
                let alias = format!(
                    "ttl_alert_{}",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_millis() % 100_000)
                );
                let p_str = path.to_string_lossy().replace('"', "");
                let open_cmd = studio_core::win32_util::wide_null_str(&format!(
                    "open \"{p_str}\" alias {alias}"
                ));
                let play_cmd =
                    studio_core::win32_util::wide_null_str(&format!("play {alias} wait"));
                let close_cmd = studio_core::win32_util::wide_null_str(&format!("close {alias}"));
                // SAFETY: All three MCI command strings are NUL-terminated UTF-16; null return
                // buffer with zero length and null callback HWND are valid per `mciSendStringW`.
                unsafe {
                    if mciSendStringW(
                        open_cmd.as_ptr(),
                        std::ptr::null_mut(),
                        0,
                        std::ptr::null_mut(),
                    ) == 0
                    {
                        let _ = mciSendStringW(
                            play_cmd.as_ptr(),
                            std::ptr::null_mut(),
                            0,
                            std::ptr::null_mut(),
                        );
                        let _ = mciSendStringW(
                            close_cmd.as_ptr(),
                            std::ptr::null_mut(),
                            0,
                            std::ptr::null_mut(),
                        );
                        return;
                    }
                }
            }
            let wav = synthesize_fallback_alert_wav(kind);
            // SAFETY: `wav` contains a complete self-contained RIFF/WAVE header + PCM payload and
            // remains alive for the full duration of synchronous `PlaySoundW(..., SND_MEMORY | SND_SYNC)`.
            unsafe {
                let _ = PlaySoundW(
                    wav.as_ptr().cast::<u16>(),
                    std::ptr::null_mut(),
                    SND_MEMORY | SND_SYNC | SND_NODEFAULT,
                );
            }
        });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (kind, project_root, settings);
    }
}
