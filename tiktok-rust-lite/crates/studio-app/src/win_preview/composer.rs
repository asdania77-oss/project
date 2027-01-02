use super::*;
use crate::obs_model::{VisualFilterConfig, VisualFilterKind};
use image::{AnimationDecoder, ImageDecoder};
use std::fs::File;
use std::io::BufReader;
use std::time::{Duration, Instant, SystemTime};

pub fn rects_overlap_meaningfully(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    let left = a.0.max(b.0);
    let top = a.1.max(b.1);
    let right = a.2.min(b.2);
    let bottom = a.3.min(b.3);
    (right - left) >= 8 && (bottom - top) >= 8
}

pub fn map_source_rect_for_dc_dpi(
    src_rect: (i32, i32, i32, i32),
    dc_res: (i32, i32),
    desktop_res: (i32, i32),
) -> (i32, i32, i32, i32) {
    let (src_x, src_y, src_w, src_h) = src_rect;
    let (horz_res, vert_res) = dc_res;
    let (desktop_horz_res, desktop_vert_res) = desktop_res;
    if horz_res > 0
        && vert_res > 0
        && desktop_horz_res > 0
        && desktop_vert_res > 0
        && (horz_res != desktop_horz_res || vert_res != desktop_vert_res)
    {
        let sx = (horz_res as f64) / (desktop_horz_res as f64);
        let sy = (vert_res as f64) / (desktop_vert_res as f64);
        let mapped_x = ((src_x as f64) * sx).round() as i32;
        let mapped_y = ((src_y as f64) * sy).round() as i32;
        let mapped_w = (((src_w as f64) * sx).round() as i32).max(1);
        let mapped_h = (((src_h as f64) * sy).round() as i32).max(1);
        (mapped_x, mapped_y, mapped_w, mapped_h)
    } else {
        (src_x, src_y, src_w, src_h)
    }
}

#[cfg(target_os = "windows")]
fn monitor_region(
    layer: &ObsLayer,
    displays: &[win32_gdi::DesktopDisplay],
) -> Option<(i32, i32, i32, i32)> {
    monitor_region_cropped(
        layer,
        displays,
        (
            layer.crop_left,
            layer.crop_top,
            layer.crop_right,
            layer.crop_bottom,
        ),
    )
}

#[cfg(target_os = "windows")]
fn monitor_region_cropped(
    layer: &ObsLayer,
    displays: &[win32_gdi::DesktopDisplay],
    crop: (f32, f32, f32, f32),
) -> Option<(i32, i32, i32, i32)> {
    // SDK rect.left/top can be zero on *every* output. Never guess the primary monitor.
    let did = layer.payload["did"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(&layer.source_key);
    let (left, top, width, height) = displays
        .iter()
        .find(|d| d.id.eq_ignore_ascii_case(did))?
        .bounds;
    let (x, y, w, h) =
        compute_cropped_source_rect(width, height, layer.source_width, layer.source_height, crop);
    Some((left + x, top + y, w, h))
}

#[cfg(all(test, target_os = "windows"))]
#[test]
fn display_two_stays_bound_while_dragging_another_source() {
    let displays = [
        win32_gdi::DesktopDisplay {
            id: "primary".into(),
            name: "Display 1".into(),
            bounds: (0, 0, 1920, 1080),
        },
        win32_gdi::DesktopDisplay {
            id: "secondary".into(),
            name: "Display 2".into(),
            bounds: (-1920, 72, 1920, 1080),
        },
    ];
    let mut display = ObsLayer {
        kind: LayerKind::Monitor,
        payload: json!({"did":"SECONDARY","index":0,"rect":{"left":0,"top":0}}),
        source_width: 1920.0,
        source_height: 1080.0,
        crop_left: 20.0,
        crop_top: 8.0,
        ..Default::default()
    };
    for x in [0.0, 620.0, -25.0] {
        display.x = x;
        assert_eq!(
            monitor_region(&display, &displays),
            Some((-1900, 80, 1900, 1072))
        );
    }
    assert_eq!(monitor_region(&display, &displays[..1]), None);
    display.payload["did"] = json!("primary");
    assert_eq!(
        monitor_region(&display, &displays),
        Some((20, 8, 1900, 1072))
    );
}

pub fn compute_cropped_source_rect(
    buf_w: i32,
    buf_h: i32,
    layer_src_w: f32,
    layer_src_h: f32,
    crop: (f32, f32, f32, f32),
) -> (i32, i32, i32, i32) {
    let bw = buf_w.max(1);
    let bh = buf_h.max(1);
    let sx = if layer_src_w.is_finite() && layer_src_w > 1.0 {
        f64::from(bw) / f64::from(layer_src_w)
    } else {
        1.0
    };
    let sy = if layer_src_h.is_finite() && layer_src_h > 1.0 {
        f64::from(bh) / f64::from(layer_src_h)
    } else {
        1.0
    };
    // Round the two edges of the visible interval, not the two crop
    // amounts independently: with fractional crops (cursor-follow zoom
    // centers on a half-pixel focus, so its crops are fractional) rounding
    // left and right crops separately can shift the interval's center by a
    // pixel, while rounding both edges keeps the center within half a
    // buffer pixel of the exact fractional center at any DPI scale ratio
    // between buffer pixels and source units.
    //
    // The edge math runs in f64 with a half-pixel snap: crop values are
    // stored as f32, so an edge that is exactly on a half buffer pixel in
    // exact math (the common zoom case, e.g. hi = 435.5 for a 270px-tall
    // window at 125% scaling) can land a hair below the half
    // (435.49994) purely from f32 representation error in the stored crop,
    // shrinking the window by a pixel and shifting its center compared
    // with the same zoom at 100%. Snapping edges within 0.001 buffer
    // pixels of a half back to the half restores the exact-math rect;
    // a genuinely off-half edge that close would move by under a
    // thousandth of a pixel either way. The result is still clamped
    // inside the buffer, so the zoom window never leaves the source.
    let axis = |buf: i32, scale: f64, crop_start: f32, crop_end: f32| {
        let start = if crop_start.is_finite() {
            f64::from(crop_start.max(0.0))
        } else {
            0.0
        };
        let end = if crop_end.is_finite() {
            f64::from(crop_end.max(0.0))
        } else {
            0.0
        };
        let snap_half = |v: f64| {
            let floor = v.floor();
            if ((v - floor) - 0.5).abs() < 0.001 {
                floor + 0.5
            } else {
                v
            }
        };
        let lo = snap_half(start * scale).round() as i32;
        let hi = snap_half(f64::from(buf) - end * scale).round() as i32;
        let lo = lo.clamp(0, buf - 1);
        let hi = hi.clamp(lo + 1, buf);
        (lo, hi - lo)
    };
    let (x, w) = axis(bw, sx, crop.0, crop.2);
    let (y, h) = axis(bh, sy, crop.1, crop.3);
    (x, y, w, h)
}

pub fn is_valid_print_window_bgra(bgra: &[u8], width: usize, height: usize) -> bool {
    let Some(expected_len) = width.checked_mul(height).and_then(|px| px.checked_mul(4)) else {
        return false;
    };
    if width == 0 || height == 0 || bgra.len() < expected_len {
        return false;
    }

    let x_start = (width * 15 / 100).min(width.saturating_sub(1));
    let x_end = (width * 85 / 100).max(x_start + 1).min(width);
    let y_start = (height * 15 / 100).min(height.saturating_sub(1));
    let y_end = (height * 85 / 100).max(y_start + 1).min(height);

    let step_x = ((x_end - x_start) / 48).max(1);
    let step_y = ((y_end - y_start) / 48).max(1);

    let mut total_sampled = 0usize;
    let mut white_sampled = 0usize;
    let mut has_color = false;
    let mut y = y_start;
    while y < y_end {
        let row_offset = y * width;
        let mut x = x_start;
        while x < x_end {
            let idx = (row_offset + x) * 4;
            let b = bgra[idx];
            let g = bgra[idx + 1];
            let r = bgra[idx + 2];
            total_sampled += 1;
            has_color |= r != 0 || g != 0 || b != 0;
            if r >= 252 && g >= 252 && b >= 252 {
                white_sampled += 1;
            }
            x += step_x;
        }
        y += step_y;
    }

    has_color && white_sampled * 100 <= total_sampled * 97
}

pub struct LocalPreviewResult {
    pub image: ColorImage,
    pub needs_mediasdk_fallback: bool,
}

type ResizedImageKey = (u64, u32, u32, (i32, i32, i32, i32), bool);
type FileSignature = (Option<SystemTime>, u64);
pub type CachedAlphaBounds = (u32, u32, u32, u32, u32, u32);

const MAX_PREVIEW_SIDE: u32 = 3840;
// Byte caps trimmed again (16/8/4 MiB): capture/compose already work
// at visible size, so decoded originals only back image/browser/alert
// layers. Entry caps stay generous for overlay stabilization
// (wishes/slideshow/gift/alert icons share this cache; evicting an
// in-use original forces a re-decode and a visible flicker) — the
// byte caps bound memory, entries bound churn.
const MAX_ORIGINAL_BYTES: usize = 16 * 1024 * 1024;
const MAX_RESIZED_BYTES: usize = 8 * 1024 * 1024;
const MAX_ORIGINAL_ENTRIES: usize = 32;
const MAX_RESIZED_ENTRIES: usize = 16;
const MAX_GIF_PREVIEW_FRAMES: usize = 24;
const MAX_GIF_PREVIEW_BYTES: usize = 4 * 1024 * 1024;
const MAX_GIF_DECODE_FRAMES: usize = 512;
// Allow DCI 8K including 16-bit RGBA, but not arbitrary dimensions or file sizes.
const MAX_DECODE_SIDE: u32 = 8192;
const MAX_DECODE_BYTES: u64 = 288 * 1024 * 1024;

struct AnimatedFrame {
    pixels: RgbaImage,
    delay: Duration,
}

struct GifAnimation {
    frames: Vec<AnimatedFrame>,
    total_duration: Duration,
    started_at: Instant,
}

impl GifAnimation {
    fn frame_index_at(&self, now: Instant) -> usize {
        let position = now.saturating_duration_since(self.started_at).as_nanos()
            % self.total_duration.as_nanos();
        let mut elapsed = 0_u128;
        self.frames
            .iter()
            .position(|frame| {
                elapsed += frame.delay.as_nanos();
                position < elapsed
            })
            .unwrap_or(0)
    }

    fn byte_len(&self) -> usize {
        self.frames
            .iter()
            .map(|frame| frame.pixels.as_raw().capacity())
            .sum()
    }
}

struct OriginalInfo {
    id: u64,
    signature: Option<FileSignature>,
    signature_checked_at: Instant,
    native_size: (u32, u32),
    bounds: Option<Option<CachedAlphaBounds>>,
    animation: Option<GifAnimation>,
    active_frame: usize,
}

struct CachedImage<T = ()> {
    pixels: RgbaImage,
    info: T,
    extra_bytes: usize,
    // Access order breaks ties when several layers are touched in one clock tick.
    order: u64,
    last_used: Instant,
}

// Both caches are tiny. Scan only on insertion, so invalidation and pressure
// trimming never need to maintain a second index or a separate byte total.
fn make_room<K: Eq + std::hash::Hash, T>(
    images: &mut HashMap<K, CachedImage<T>>,
    max_entries: usize,
    max_bytes: usize,
    incoming: usize,
    mut on_evict: impl FnMut(&T),
) -> Option<()> {
    let available = max_bytes.checked_sub(incoming)?;
    let mut held: usize = images
        .values()
        .map(|v| v.pixels.as_raw().capacity().saturating_add(v.extra_bytes))
        .sum();
    while images.len() >= max_entries || held > available {
        let oldest = images.values().map(|v| v.order).min()?;
        images.retain(|_, entry| {
            if entry.order != oldest {
                return true;
            }
            held -= entry
                .pixels
                .as_raw()
                .capacity()
                .saturating_add(entry.extra_bytes);
            on_evict(&entry.info);
            false
        });
    }
    Some(())
}

fn bounded_original(mut image: image::DynamicImage) -> RgbaImage {
    if image.width().max(image.height()) > MAX_PREVIEW_SIDE {
        // Area sampling avoids a source-width floating-point resize buffer.
        // Shrink in the decoder's pixel format before expanding to RGBA8.
        image = image.thumbnail(MAX_PREVIEW_SIDE, MAX_PREVIEW_SIDE);
    }
    image.into_rgba8()
}

fn open_gif_decoder(path: &str) -> Option<image::codecs::gif::GifDecoder<BufReader<File>>> {
    image::codecs::gif::GifDecoder::new(BufReader::new(File::open(path).ok()?)).ok()
}

fn decode_gif_animation(path: &str) -> Option<GifAnimation> {
    let decoder = open_gif_decoder(path)?;
    let (width, height) = decoder.dimensions();
    if width == 0
        || height == 0
        || width.max(height) > MAX_DECODE_SIDE
        || u64::from(width)
            .checked_mul(u64::from(height))?
            .checked_mul(4)?
            > MAX_DECODE_BYTES
    {
        return None;
    }

    let mut delays = Vec::new();
    for frame in decoder.into_frames() {
        if delays.len() >= MAX_GIF_DECODE_FRAMES {
            return None;
        }
        let frame = frame.ok()?;
        let (numerator, denominator) = frame.delay().numer_denom_ms();
        let delay_ms = (numerator / denominator.max(1)).max(10);
        delays.push(Duration::from_millis(u64::from(delay_ms)));
    }
    if delays.len() < 2 {
        return None;
    }

    let max_frame_pixels = (MAX_GIF_PREVIEW_BYTES / MAX_GIF_PREVIEW_FRAMES / 4) as u64;
    let stride = delays.len().div_ceil(MAX_GIF_PREVIEW_FRAMES);
    let decoder = open_gif_decoder(path)?;
    let mut frames = Vec::with_capacity(delays.len().div_ceil(stride));
    let mut pending_pixels = None;
    let mut group_delay = Duration::ZERO;
    for (index, frame) in decoder.into_frames().enumerate() {
        let frame = frame.ok()?;
        if index >= delays.len() {
            return None;
        }
        if index % stride == 0 {
            let pixels = frame.into_buffer();
            let pixel_count = u64::from(pixels.width()) * u64::from(pixels.height());
            pending_pixels = Some(if pixel_count > max_frame_pixels {
                let scale = (max_frame_pixels as f64 / pixel_count as f64).sqrt();
                image::imageops::resize(
                    &pixels,
                    (pixels.width() as f64 * scale).round().max(1.0) as u32,
                    (pixels.height() as f64 * scale).round().max(1.0) as u32,
                    FilterType::Lanczos3,
                )
            } else {
                pixels
            });
        }
        group_delay = group_delay.saturating_add(delays[index]);
        if (index + 1) % stride == 0 || index + 1 == delays.len() {
            frames.push(AnimatedFrame {
                pixels: pending_pixels.take()?,
                delay: group_delay,
            });
            group_delay = Duration::ZERO;
        }
    }
    let total_duration: Duration = frames.iter().map(|frame| frame.delay).sum();
    (frames.len() >= 2 && !total_duration.is_zero()).then_some(GifAnimation {
        frames,
        total_duration,
        started_at: Instant::now(),
    })
}

#[derive(Default)]
pub struct PreviewImageCache {
    /// Set by the preview worker per job: Ready and untouched. Capture
    /// layers then throttle hard (see win32 capture); editing/live jobs
    /// always clear it, so quality and responsiveness are unchanged.
    pub idle_offline: bool,
    originals: HashMap<String, CachedImage<OriginalInfo>>,
    resized: HashMap<ResizedImageKey, CachedImage>,
    access_order: u64,
    #[cfg(target_os = "windows")]
    gdi_primary: win32_gdi::GdiScratchDib,
    #[cfg(target_os = "windows")]
    gdi_primary_used: Option<Instant>,
    #[cfg(target_os = "windows")]
    gdi_window_full: win32_gdi::GdiScratchDib,
    #[cfg(target_os = "windows")]
    gdi_window_used: Option<Instant>,
    #[cfg(target_os = "windows")]
    window_capture_cache: win32_gdi::WindowCaptureCache,
    #[cfg(target_os = "windows")]
    displays: Option<(Instant, Vec<win32_gdi::DesktopDisplay>)>,
}

/// Computes the tight non-transparent bounding box `(min_x, min_y, max_x_excl, max_y_excl)` of an
/// RGBA image, ignoring pixels whose alpha is below `min_alpha`.
pub fn compute_image_alpha_bounds(img: &RgbaImage, min_alpha: u8) -> Option<(u32, u32, u32, u32)> {
    let w = img.width();
    let h = img.height();
    if w < 32 || h < 32 {
        return None;
    }
    let raw = img.as_raw();
    let stride = (w as usize) * 4;
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;

    for (y, row) in raw.chunks_exact(stride).enumerate() {
        let mut row_min_x = w;
        let mut row_max_x = 0u32;
        for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
            if px[3] >= min_alpha {
                let xu = x as u32;
                if xu < row_min_x {
                    row_min_x = xu;
                }
                row_max_x = xu + 1;
            }
        }
        if row_max_x > row_min_x {
            let yu = y as u32;
            if yu < min_y {
                min_y = yu;
            }
            max_y = yu + 1;
            if row_min_x < min_x {
                min_x = row_min_x;
            }
            if row_max_x > max_x {
                max_x = row_max_x;
            }
        }
    }

    if max_x > min_x && max_y > min_y {
        Some((min_x, min_y, max_x, max_y))
    } else {
        None
    }
}

impl PreviewImageCache {
    #[cfg(test)]
    pub fn put_original(&mut self, key: String, image: RgbaImage) {
        self.invalidate_path(&key);
        self.insert_original(key, image.into(), None, None).unwrap();
    }

    pub fn invalidate_path(&mut self, path: &str) {
        if let Some(old) = self.originals.remove(path) {
            self.resized.retain(|key, _| key.0 != old.info.id);
        }
    }

    /// Release only inactive assets; retain the current scene even under pressure.
    pub fn trim_inactive(&mut self, critical: bool) {
        self.trim_inactive_at(Instant::now(), critical);
    }

    fn trim_inactive_at(&mut self, now: Instant, critical: bool) {
        if critical {
            super::clear_frame_buffers();
        }
        let idle = Duration::from_secs(if critical { 5 } else { 30 });
        let recent = |used| now.duration_since(used) < idle;
        self.originals.retain(|_, entry| recent(entry.last_used));
        if self.originals.is_empty() {
            self.originals.shrink_to_fit();
        }
        // Resized variants are cheap to rebuild and a resize drag
        // mints a new size per step; drop them sooner than originals.
        let resized_idle = Duration::from_secs(if critical { 5 } else { 10 });
        self.resized
            .retain(|_, entry| now.duration_since(entry.last_used) < resized_idle);
        if self.resized.is_empty() {
            self.resized.shrink_to_fit();
        }
        #[cfg(target_os = "windows")]
        {
            if self.gdi_primary_used.is_some_and(|used| !recent(used)) {
                self.gdi_primary.release();
                self.gdi_primary_used = None;
            }
            if self.gdi_window_used.is_some_and(|used| !recent(used)) {
                self.gdi_window_full.release();
                self.gdi_window_used = None;
                self.window_capture_cache = win32_gdi::WindowCaptureCache::default();
            }
        }
    }

    /// Drops cached decoded images and reusable GDI scratch surfaces to reclaim RAM immediately.
    pub fn trim_memory(&mut self) {
        super::clear_frame_buffers();
        self.originals.clear();
        self.originals.shrink_to_fit();
        self.resized.clear();
        self.resized.shrink_to_fit();
        #[cfg(target_os = "windows")]
        {
            self.gdi_primary.release();
            self.gdi_window_full.release();
            self.gdi_primary_used = None;
            self.gdi_window_used = None;
            self.window_capture_cache = win32_gdi::WindowCaptureCache::default();
        }
    }

    fn insert_original(
        &mut self,
        path: String,
        decoded: image::DynamicImage,
        signature: Option<FileSignature>,
        mut animation: Option<GifAnimation>,
    ) -> Option<()> {
        let native_size = (decoded.width(), decoded.height());
        let mut pixels = bounded_original(decoded);
        let mut extra_bytes = animation.as_ref().map_or(0, GifAnimation::byte_len);
        if pixels.as_raw().capacity().saturating_add(extra_bytes) > MAX_ORIGINAL_BYTES {
            animation = None;
            extra_bytes = 0;
        } else if let Some(animated) = &animation {
            pixels = animated.frames.first()?.pixels.clone();
        }
        make_room(
            &mut self.originals,
            MAX_ORIGINAL_ENTRIES,
            MAX_ORIGINAL_BYTES,
            pixels.as_raw().capacity().saturating_add(extra_bytes),
            |old| self.resized.retain(|key, _| key.0 != old.id),
        )?;
        self.access_order += 1;
        self.originals.insert(
            path,
            CachedImage {
                pixels,
                extra_bytes,
                info: OriginalInfo {
                    id: self.access_order,
                    signature,
                    signature_checked_at: Instant::now(),
                    native_size,
                    bounds: None,
                    animation,
                    active_frame: 0,
                },
                order: self.access_order,
                last_used: Instant::now(),
            },
        );
        Some(())
    }

    fn ensure_original_loaded(&mut self, path: &str) -> Option<()> {
        if path.is_empty() {
            return None;
        }
        // This runs once per image/browser layer per preview frame. A stat
        // syscall per layer per frame is wasted work: file-backed frames
        // (browser/alert/text PNGs) only need change detection a few times a
        // second, so reuse the cached signature check for 100ms. A replaced
        // or deleted file is still picked up on the next check.
        if let Some(entry) = self.originals.get_mut(path)
            && (entry.info.signature.is_none()
                || entry.info.signature_checked_at.elapsed() < Duration::from_millis(100))
        {
            self.access_order += 1;
            entry.order = self.access_order;
            entry.last_used = Instant::now();
            return Some(());
        }
        let signature = match std::fs::metadata(path) {
            Ok(meta) => Some((meta.modified().ok(), meta.len())),
            Err(err) => {
                // Browser frames disappear on teardown. Don't replay a deleted alert.
                if err.kind() == std::io::ErrorKind::NotFound
                    && self.originals.get(path)?.info.signature.is_some()
                {
                    self.invalidate_path(path);
                    return None;
                }
                None
            }
        };
        if let Some(entry) = self.originals.get_mut(path)
            && (signature.is_none() || entry.info.signature == signature)
        {
            entry.info.signature_checked_at = Instant::now();
            self.access_order += 1;
            entry.order = self.access_order;
            entry.last_used = Instant::now();
            return Some(());
        }

        let (_, size) = signature?;
        self.invalidate_path(path);
        if size > MAX_DECODE_BYTES {
            return None;
        }
        let animation = Path::new(path)
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("gif"))
            .then(|| decode_gif_animation(path))
            .flatten();
        let mut reader = image::ImageReader::open(path)
            .ok()?
            .with_guessed_format()
            .ok()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_DECODE_SIDE);
        limits.max_image_height = Some(MAX_DECODE_SIDE);
        limits.max_alloc = Some(MAX_DECODE_BYTES);
        reader.limits(limits);
        self.insert_original(path.to_owned(), reader.decode().ok()?, signature, animation)
    }

    fn activate_animated_frame(&mut self, path: &str) -> Option<()> {
        let now = Instant::now();
        let (old_id, frame_index, pixels) = {
            let entry = self.originals.get(path)?;
            let Some(animation) = entry.info.animation.as_ref() else {
                return Some(());
            };
            let frame_index = animation.frame_index_at(now);
            if frame_index == entry.info.active_frame {
                return Some(());
            }
            (
                entry.info.id,
                frame_index,
                animation.frames.get(frame_index)?.pixels.clone(),
            )
        };
        self.access_order += 1;
        self.resized.retain(|key, _| key.0 != old_id);
        let entry = self.originals.get_mut(path)?;
        entry.pixels = pixels;
        entry.info.id = self.access_order;
        entry.info.active_frame = frame_index;
        entry.info.bounds = None;
        entry.order = self.access_order;
        entry.last_used = now;
        Some(())
    }

    /// Returns `(img_w, img_h, min_x, min_y, max_x, max_y)` in the same pixel
    /// space as the cached preview. Browser auto-fit scales it back to the source.
    pub fn visible_content_bounds(&mut self, path: &str) -> Option<CachedAlphaBounds> {
        self.ensure_original_loaded(path)?;
        self.activate_animated_frame(path)?;
        let entry = self.originals.get_mut(path)?;
        let img = &entry.pixels;
        *entry.info.bounds.get_or_insert_with(|| {
            compute_image_alpha_bounds(img, 12)
                .map(|(x0, y0, x1, y1)| (img.width(), img.height(), x0, y0, x1, y1))
        })
    }

    pub fn get_or_resize_filtered(
        &mut self,
        path: &str,
        dst_w: u32,
        dst_h: u32,
        layer_src: (f32, f32),
        crop: (f32, f32, f32, f32),
        fast_scale: bool,
    ) -> Option<&RgbaImage> {
        if dst_w == 0 || dst_h == 0 || dst_w.max(dst_h) > MAX_PREVIEW_SIDE {
            return None;
        }
        self.ensure_original_loaded(path)?;
        self.activate_animated_frame(path)?;
        let entry = self.originals.get(path)?;
        let orig = &entry.pixels;
        // Unset source dimensions mean crop distances are in native file pixels.
        let source_axis = |axis: f32, native: u32| {
            if axis.is_finite() && axis > 1.0 {
                axis
            } else {
                native as f32
            }
        };
        let src_rect = compute_cropped_source_rect(
            orig.width() as i32,
            orig.height() as i32,
            source_axis(layer_src.0, entry.info.native_size.0),
            source_axis(layer_src.1, entry.info.native_size.1),
            crop,
        );
        let (cx, cy, cw, ch) = src_rect;
        let is_full = cx == 0 && cy == 0 && cw == orig.width() as i32 && ch == orig.height() as i32;
        if is_full && orig.dimensions() == (dst_w, dst_h) {
            return Some(orig);
        }
        let cache_key = (entry.info.id, dst_w, dst_h, src_rect, fast_scale);
        if !self.resized.contains_key(&cache_key) {
            let bytes = dst_w as usize * dst_h as usize * 4;
            make_room(
                &mut self.resized,
                MAX_RESIZED_ENTRIES,
                MAX_RESIZED_BYTES,
                bytes,
                |_| {},
            )?;
        }
        let resized = self.resized.entry(cache_key).or_insert_with(|| {
            let filter = if fast_scale {
                FilterType::Triangle
            } else {
                FilterType::CatmullRom
            };
            let pixels = if is_full {
                image::imageops::resize(orig, dst_w, dst_h, filter)
            } else {
                let cropped =
                    image::imageops::crop_imm(orig, cx as u32, cy as u32, cw as u32, ch as u32);
                image::imageops::resize(&*cropped, dst_w, dst_h, filter)
            };
            CachedImage {
                pixels,
                info: (),
                extra_bytes: 0,
                order: entry.order,
                last_used: entry.last_used,
            }
        });
        resized.order = entry.order;
        resized.last_used = entry.last_used;
        Some(&resized.pixels)
    }

    #[cfg(test)]
    pub fn resized_entry_count(&self) -> usize {
        self.resized.len()
    }
}

#[test]
fn preview_lru_keeps_recent_images_and_resize_variants() {
    // Entry caps are the overlay-stabilization values (48 originals /
    // 64 resized variants); the LRU must keep recently used entries and
    // evict the oldest once a cap is exceeded, not before.
    let mut cache = PreviewImageCache::default();
    for index in 0..MAX_ORIGINAL_ENTRIES {
        cache.put_original(format!("mem://{index}"), RgbaImage::new(2, 2));
    }
    assert_eq!(cache.originals.len(), MAX_ORIGINAL_ENTRIES);
    // Touching mem://0 through resize variants makes it most-recent; the
    // variant list itself fills to its cap, re-touches width 1, then one
    // more variant evicts the oldest untouched variant (width 2).
    for width in (1..=MAX_RESIZED_ENTRIES as u32).chain([1, MAX_RESIZED_ENTRIES as u32 + 1]) {
        cache
            .get_or_resize_filtered("mem://0", width, 1, (2.0, 2.0), Default::default(), false)
            .unwrap();
    }
    cache.put_original(
        format!("mem://{MAX_ORIGINAL_ENTRIES}"),
        RgbaImage::new(2, 2),
    );
    assert_eq!(cache.originals.len(), MAX_ORIGINAL_ENTRIES);
    assert!(cache.originals.contains_key("mem://0"));
    assert!(!cache.originals.contains_key("mem://1"));
    assert_eq!(cache.resized.len(), MAX_RESIZED_ENTRIES);
    assert!(cache.resized.keys().any(|key| key.1 == 1));
    assert!(!cache.resized.keys().any(|key| key.1 == 2));
    cache.invalidate_path("mem://0");
    assert!(cache.resized.is_empty());
}

#[test]
fn animated_gif_preview_advances_to_the_next_frame() {
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::{Delay, Frame, Rgba};

    let path =
        std::env::temp_dir().join(format!("ttl_preview_animation_{}.gif", std::process::id()));
    let file = File::create(&path).unwrap();
    let mut encoder = GifEncoder::new(file);
    encoder.set_repeat(Repeat::Infinite).unwrap();
    encoder
        .encode_frames([
            Frame::from_parts(
                RgbaImage::from_pixel(2, 2, Rgba([255, 0, 0, 255])),
                0,
                0,
                Delay::from_numer_denom_ms(150, 1),
            ),
            Frame::from_parts(
                RgbaImage::from_pixel(2, 2, Rgba([0, 0, 255, 255])),
                0,
                0,
                Delay::from_numer_denom_ms(150, 1),
            ),
        ])
        .unwrap();
    drop(encoder);

    let mut cache = PreviewImageCache::default();
    let first = *cache
        .get_or_resize_filtered(
            &path.to_string_lossy(),
            2,
            2,
            (2.0, 2.0),
            Default::default(),
            false,
        )
        .unwrap()
        .get_pixel(0, 0);
    assert!(first.0[0] > first.0[2]);

    std::thread::sleep(Duration::from_millis(170));
    let second = *cache
        .get_or_resize_filtered(
            &path.to_string_lossy(),
            2,
            2,
            (2.0, 2.0),
            Default::default(),
            false,
        )
        .unwrap()
        .get_pixel(0, 0);
    assert!(second.0[2] > second.0[0]);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn preview_byte_budget_evicts_only_as_many_old_images_as_needed() {
    let mut cache = PreviewImageCache::default();
    for path in ["mem://a", "mem://b", "mem://c"] {
        cache.put_original(path.into(), RgbaImage::new(2, 1));
    }
    cache
        .get_or_resize_filtered("mem://a", 2, 1, (2.0, 1.0), Default::default(), false)
        .unwrap();
    // With three 8-byte images, a 12-byte newcomer needs two evictions.
    assert!(make_room(&mut cache.originals, 12, 24, 25, |_| {}).is_none());
    assert_eq!(cache.originals.len(), 3);
    make_room(&mut cache.originals, 12, 24, 12, |_| {}).unwrap();
    assert_eq!(cache.originals.len(), 1);
    assert!(cache.originals.contains_key("mem://a"));
}

#[test]
fn preview_pressure_trims_idle_variants_without_dropping_active_sources() {
    let mut cache = PreviewImageCache::default();
    cache.put_original("mem://layer".into(), RgbaImage::new(2, 2));
    cache
        .get_or_resize_filtered("mem://layer", 1, 1, (2.0, 2.0), Default::default(), false)
        .unwrap();
    let last_resize = cache.resized.values().next().unwrap().last_used;
    let now = last_resize + Duration::from_secs(9);
    cache.originals.get_mut("mem://layer").unwrap().last_used = now;
    cache.trim_inactive_at(now, false);
    assert_eq!(cache.resized.len(), 1);
    // Resized variants idle out after 10s even without pressure;
    // originals keep the longer 30s window.
    cache.trim_inactive_at(last_resize + Duration::from_secs(10), false);
    assert!(cache.resized.is_empty());
    cache.trim_inactive_at(now, true);
    assert!(cache.resized.is_empty());
    assert!(cache.originals.contains_key("mem://layer"));
    cache.trim_inactive_at(now + Duration::from_secs(31), false);
    assert!(cache.originals.is_empty());
}

#[test]
fn oversized_preview_preserves_aspect_alpha_and_native_crop_units() {
    let mut cache = PreviewImageCache::default();
    let image = RgbaImage::from_fn(7680, 64, |x, _| {
        let alpha = match x {
            0..3840 => 0,
            3840..5760 => 128,
            _ => 255,
        };
        image::Rgba([10, 20, 30, alpha])
    });
    let path = "mem://wide";
    cache.put_original(path.into(), image);
    assert_eq!(
        cache.visible_content_bounds(path),
        Some((3840, 32, 1920, 0, 3840, 32))
    );
    let crop = (3840.0, 0.0, 0.0, 0.0);
    let right = cache
        .get_or_resize_filtered(path, 1920, 32, (0.0, 0.0), crop, false)
        .unwrap();
    assert_eq!(right.get_pixel(0, 0)[3], 128);
    assert_eq!(right.get_pixel(1919, 0)[3], 255);
    assert!(
        cache
            .get_or_resize_filtered(path, u32::MAX, u32::MAX, (0.0, 0.0), crop, false)
            .is_none()
    );
    cache.put_original(path.into(), RgbaImage::new(64, 64));
    assert_eq!(cache.visible_content_bounds(path), None);
    assert!(cache.resized.is_empty());
}

// Studio Mode's off-air scene and edits awaiting sync cannot read the program
// canvas. Approximate the key before blending each local layer.
fn chroma([r, g, b, _]: [u8; 4]) -> (f32, f32) {
    let (r, g, b) = (r as f32, g as f32, b as f32);
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    ((b - y) / (1.8556 * 255.0), (r - y) / (1.5748 * 255.0))
}

/// True when the key color is (near-)achromatic: black, white, or gray.
/// Chroma-space distance cannot key those — black, white, and every gray
/// share chroma (0,0), so a black key would also erase white/gray subject
/// parts and a white key would erase black ones. Achromatic keys use
/// full RGB distance instead (color key), saturated keys (green/blue/
/// magenta screens) keep chroma distance so shading on the screen still
/// keys cleanly.
pub(crate) fn key_color_is_achromatic(color: [u8; 4]) -> bool {
    let max = color[..3].iter().max().copied().unwrap_or(0) as i32;
    let min = color[..3].iter().min().copied().unwrap_or(0) as i32;
    max - min <= 24
}

fn apply_chroma_key(pixel: &mut [u8; 4], key: &VisualFilterConfig) {
    // Fast path: integer squared distance + early exit. Only pixels in
    // the narrow edge band pay for sqrt; background (keyed out) and
    // subject interior (full coverage) skip all float work. Same
    // similarity/smoothness/opacity math as before, so quality is
    // unchanged while per-pixel CPU drops drastically.
    let achromatic = key_color_is_achromatic(key.color);
    let sim = key.similarity * 0.01;
    let smooth = (key.smoothness * 0.01).max(f32::EPSILON);
    let dist = if achromatic {
        let dr = pixel[0] as i32 - key.color[0] as i32;
        let dg = pixel[1] as i32 - key.color[1] as i32;
        let db = pixel[2] as i32 - key.color[2] as i32;
        let sum_sq = (dr * dr + dg * dg + db * db) as f32;
        // dist = sqrt(sum_sq) / 255 * 1.4
        let lo = sim * 255.0 / 1.4;
        if sum_sq <= lo * lo {
            pixel[3] = 0;
            return;
        }
        let hi = (sim + smooth) * 255.0 / 1.4;
        if sum_sq >= hi * hi {
            // Full coverage; only opacity/contrast/brightness may apply.
            if key.opacity != 100.0 {
                pixel[3] = (pixel[3] as f32 * key.opacity * 0.01).round() as u8;
            }
            if key.contrast != 0.0 || key.brightness != 0.0 {
                for channel in &mut pixel[..3] {
                    let c = (*channel as f32 - 127.5) * (1.0 + key.contrast * 0.01)
                        + 127.5
                        + key.brightness * 2.55;
                    *channel = c.round().clamp(0.0, 255.0) as u8;
                }
            }
            return;
        }
        sum_sq.sqrt() / 255.0 * 1.4
    } else {
        let (u, v) = chroma(*pixel);
        let (ku, kv) = chroma(key.color);
        ((u - ku).powi(2) + (v - kv).powi(2)).sqrt()
    };
    let edge = dist - sim;
    if edge <= 0.0 {
        pixel[3] = 0;
        return;
    }
    let coverage = (edge / smooth).min(1.0);
    pixel[3] = (pixel[3] as f32 * coverage * key.opacity * 0.01).round() as u8;
    if achromatic {
        if key.contrast != 0.0 || key.brightness != 0.0 {
            for channel in &mut pixel[..3] {
                let c = (*channel as f32 - 127.5) * (1.0 + key.contrast * 0.01)
                    + 127.5
                    + key.brightness * 2.55;
                *channel = c.round().clamp(0.0, 255.0) as u8;
            }
        }
        return;
    }
    let saturation = (edge / (key.spill * 0.01).max(f32::EPSILON)).min(1.0);
    let gray = 0.2126 * pixel[0] as f32 + 0.7152 * pixel[1] as f32 + 0.0722 * pixel[2] as f32;
    for channel in &mut pixel[..3] {
        let c = gray + (*channel as f32 - gray) * saturation;
        *channel = ((c - 127.5) * (1.0 + key.contrast * 0.01) + 127.5 + key.brightness * 2.55)
            .round()
            .clamp(0.0, 255.0) as u8;
    }
}

fn active_key(filter: &VisualFilterConfig) -> bool {
    filter.enabled && filter.kind == VisualFilterKind::ChromaKey
}

/// Filters the local preview can approximate per-pixel. LUT, sharpen and
/// background blur are applied by MediaSDK / the camera segmentation path
/// on the live output; the preview leaves those pixels untouched.
fn preview_filter(filter: &VisualFilterConfig) -> bool {
    filter.enabled
        && matches!(
            filter.kind,
            VisualFilterKind::ChromaKey
                | VisualFilterKind::ColorCorrection
                | VisualFilterKind::RoundedCorners
                | VisualFilterKind::Border
        )
}

fn apply_preview_filter(
    pixel: &mut [u8; 4],
    filter: &VisualFilterConfig,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
) {
    match filter.kind {
        VisualFilterKind::ChromaKey => apply_chroma_key(pixel, filter),
        VisualFilterKind::ColorCorrection => {
            let gray =
                0.2126 * pixel[0] as f32 + 0.7152 * pixel[1] as f32 + 0.0722 * pixel[2] as f32;
            for channel in &mut pixel[..3] {
                let mut c = *channel as f32;
                if filter.gamma.abs() > f32::EPSILON {
                    c = 255.0 * (c / 255.0).powf(1.0 + filter.gamma * 0.01);
                }
                c = gray + (c - gray) * (1.0 + filter.saturation * 0.01);
                c = (c - 127.5) * (1.0 + filter.contrast * 0.01) + 127.5 + filter.brightness * 2.55;
                *channel = c.round().clamp(0.0, 255.0) as u8;
            }
            pixel[3] = (pixel[3] as f32 * filter.opacity * 0.01).round() as u8;
        }
        VisualFilterKind::RoundedCorners => {
            let r = filter.radius.max(0.0);
            if r > 0.0 && w > 0 && h > 0 {
                let (x, y, w, h) = (x as f32, y as f32, w as f32, h as f32);
                let cx = if x < r {
                    r
                } else if x > w - r {
                    w - r
                } else {
                    x
                };
                let cy = if y < r {
                    r
                } else if y > h - r {
                    h - r
                } else {
                    y
                };
                if (x - cx).powi(2) + (y - cy).powi(2) > r * r {
                    pixel[3] = 0;
                }
            }
        }
        VisualFilterKind::Border => {
            let bw = filter.border_width.max(0.0) as usize;
            if bw > 0 && (x < bw || y < bw || x + bw >= w || y + bw >= h) {
                *pixel = filter.color;
            }
        }
        _ => {}
    }
}

struct BlitLayer<'a> {
    dst_x: i32,
    dst_y: i32,
    src_w: usize,
    src_h: usize,
    src_rgba: &'a [u8],
    filters: &'a [VisualFilterConfig],
    flip_h: bool,
    flip_v: bool,
    /// Destination clip rect `(left, top, right, bottom)` in canvas pixels,
    /// right/bottom exclusive: the layer's exact resize-box rect. Painting is
    /// intersected with it once per layer, so a source buffer that is larger
    /// than the box (minimum-size capture/resize buffers) can never spill
    /// outside the box.
    clip: (i32, i32, i32, i32),
}

/// Source-pixel range of `b` that lands inside both the canvas and the
/// layer clip rect, as `(x_start, x_end, y_start, y_end)`.
fn clipped_src_range(
    b: &BlitLayer<'_>,
    out_w: usize,
    out_h: usize,
) -> (usize, usize, usize, usize) {
    let x_start = 0.max(-b.dst_x).max(b.clip.0 - b.dst_x) as usize;
    let x_end = (b.src_w as i32)
        .min(out_w as i32 - b.dst_x)
        .min(b.clip.2 - b.dst_x)
        .max(0) as usize;
    let y_start = 0.max(-b.dst_y).max(b.clip.1 - b.dst_y) as usize;
    let y_end = (b.src_h as i32)
        .min(out_h as i32 - b.dst_y)
        .min(b.clip.3 - b.dst_y)
        .max(0) as usize;
    (x_start, x_end, y_start, y_end)
}

fn blit_bgra_onto_canvas(
    canvas_pixels: &mut [Color32],
    out_w: usize,
    out_h: usize,
    b: &BlitLayer<'_>,
) {
    if b.filters.iter().any(preview_filter) {
        return blend_layer::<true>(canvas_pixels, out_w, out_h, b);
    }
    let (x_start, x_end, y_start, y_end) = clipped_src_range(b, out_w, out_h);
    if y_start >= y_end || x_start >= x_end {
        return;
    }

    let copy_w = x_end - x_start;
    for sy in y_start..y_end {
        let cy = (b.dst_y + sy as i32) as usize;
        let sample_y = if b.flip_v { b.src_h - 1 - sy } else { sy };
        let dst_x0 = (b.dst_x + x_start as i32) as usize;
        let dst_slice = &mut canvas_pixels[cy * out_w + dst_x0..cy * out_w + dst_x0 + copy_w];
        let src_row_off = sample_y * b.src_w;
        if !b.flip_h {
            let src_start = (src_row_off + x_start) * 4;
            let src_slice = &b.src_rgba[src_start..src_start + copy_w * 4];
            // BGRA -> RGBA is a byte swap of lanes 0/2 plus opaque
            // alpha. Do it two pixels at a time with SWAR masks
            // instead of per-channel Color32 construction: this blit
            // runs over every capture pixel of every preview frame
            // and was a measurable slice of idle capture CPU.
            let mut dst_chunks = dst_slice.as_chunks_mut::<2>().0.iter_mut();
            let mut src_chunks = src_slice.as_chunks::<8>().0.iter();
            for (dst_px, src_px) in dst_chunks.by_ref().zip(src_chunks.by_ref()) {
                let v = u64::from_le_bytes(*src_px);
                let swapped = ((v & 0x0000_00ff_0000_00ff) << 16)
                    | (v & 0x0000_ff00_0000_ff00)
                    | ((v & 0x00ff_0000_00ff_0000) >> 16)
                    | 0xff00_0000_ff00_0000;
                dst_px[0] = Color32::from_rgba_unmultiplied(
                    swapped as u8,
                    (swapped >> 8) as u8,
                    (swapped >> 16) as u8,
                    255,
                );
                dst_px[1] = Color32::from_rgba_unmultiplied(
                    (swapped >> 32) as u8,
                    (swapped >> 40) as u8,
                    (swapped >> 48) as u8,
                    255,
                );
            }
            for (dst_px, src_px) in dst_slice
                .iter_mut()
                .skip(copy_w & !1)
                .zip(src_slice.as_chunks::<4>().0.iter().skip(copy_w & !1))
            {
                *dst_px = Color32::from_rgb(src_px[2], src_px[1], src_px[0]);
            }
        } else {
            for (i, dst_px) in dst_slice.iter_mut().enumerate() {
                let sample_x = b.src_w - 1 - (x_start + i);
                let idx = (src_row_off + sample_x) * 4;
                *dst_px =
                    Color32::from_rgb(b.src_rgba[idx + 2], b.src_rgba[idx + 1], b.src_rgba[idx]);
            }
        }
    }
}

fn blend_layer<const GDI_BGRA: bool>(
    canvas_pixels: &mut [Color32],
    out_w: usize,
    out_h: usize,
    b: &BlitLayer<'_>,
) {
    let (x_start, x_end, y_start, y_end) = clipped_src_range(b, out_w, out_h);
    if y_start >= y_end || x_start >= x_end {
        return;
    }
    // Decide once per layer, not once per pixel, whether any filter applies.
    let has_filters = b.filters.iter().any(preview_filter);

    for sy in y_start..y_end {
        let cy = (b.dst_y + sy as i32) as usize;
        let sample_y = if b.flip_v { b.src_h - 1 - sy } else { sy };
        let dst_row = cy * out_w;
        let src_row = sample_y * b.src_w;
        for sx in x_start..x_end {
            let cx = (b.dst_x + sx as i32) as usize;
            let sample_x = if b.flip_h { b.src_w - 1 - sx } else { sx };
            let idx = (src_row + sample_x) * 4;
            let src = &b.src_rgba[idx..idx + 4];
            let mut pixel = if GDI_BGRA {
                [src[2], src[1], src[0], 255]
            } else {
                [src[0], src[1], src[2], src[3]]
            };
            if has_filters {
                for filter in b.filters {
                    if preview_filter(filter) {
                        apply_preview_filter(&mut pixel, filter, sx, sy, b.src_w, b.src_h);
                    }
                }
            }
            let [r, g, blue, a] = pixel;
            if a == 0 {
                continue;
            }
            let dst = &mut canvas_pixels[dst_row + cx];
            if a == 255 {
                *dst = Color32::from_rgb(r, g, blue);
            } else {
                let af = a as u32;
                // Exact division by 255 for t <= 255*255 without a divide
                // instruction per channel per pixel.
                let mix = |fg: u8, bg: u8| {
                    let t = fg as u32 * af + bg as u32 * (255 - af);
                    ((t + (t >> 8) + 1) >> 8) as u8
                };
                *dst = Color32::from_rgb(mix(r, dst.r()), mix(g, dst.g()), mix(blue, dst.b()));
            }
        }
    }
}

#[test]
fn blend_mix_div255_matches_plain_division_for_every_alpha() {
    for af in 1..255u32 {
        for fg in [0u8, 1, 63, 127, 200, 254, 255] {
            for bg in [0u8, 1, 63, 127, 200, 254, 255] {
                let t = fg as u32 * af + bg as u32 * (255 - af);
                assert_eq!((t + (t >> 8) + 1) >> 8, t / 255);
            }
        }
    }
}

/// Fingerprint for publish dedupe only (skip re-uploading an unchanged
/// preview). A full-frame CRC32 over ~2 MB every publish was a wasted
/// pass while a capture overlay moves; sample ~16k pixels spread over
/// the whole frame instead. A moving capture/avatar changes sampled
/// pixels with overwhelming probability; the worst case of a miss is
/// one skipped upload of a frame that differs only between samples,
/// corrected by the next publish. Quality of published frames is
/// unaffected.
pub fn preview_frame_fingerprint(img: &ColorImage) -> u64 {
    let raw = img.as_raw();
    let pixels = raw.len() / 4;
    let step = (pixels / 16384).max(1);
    let mut hash = 0xcbf2_9ce4_8422_2325u64 ^ (raw.len() as u64);
    // Dense head/tail (cursor, clocks, counters live at edges) plus
    // the strided body sample.
    for i in (0..pixels.min(64)).chain(pixels.saturating_sub(64)..pixels) {
        let px = u32::from_le_bytes([raw[i * 4], raw[i * 4 + 1], raw[i * 4 + 2], raw[i * 4 + 3]]);
        hash ^= u64::from(px);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let mut i = 0;
    while i < pixels {
        let px = u32::from_le_bytes([raw[i * 4], raw[i * 4 + 1], raw[i * 4 + 2], raw[i * 4 + 3]]);
        hash ^= u64::from(px);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        i += step;
    }
    ((img.size[0] as u64) << 48) | ((img.size[1] as u64) << 32) | (hash & 0xffff_ffff)
}

pub fn compute_preview_dimensions(
    canvas_w: i32,
    canvas_h: i32,
    target_phys_size: Option<(u32, u32)>,
) -> Option<(usize, usize)> {
    if canvas_w <= 0 || canvas_h <= 0 {
        return None;
    }
    let max_scale =
        (crate::obs_model::MAX_PREVIEW_DIM as f32 / (canvas_w.max(canvas_h) as f32)).min(1.0);
    let max_w = ((canvas_w as f32 * max_scale).round() as usize).max(64);
    let max_h = ((canvas_h as f32 * max_scale).round() as usize).max(64);

    if let Some((phys_w, phys_h)) = target_phys_size
        && phys_w > 0
        && phys_h > 0
    {
        let pw = (phys_w as usize).max(64);
        let ph = (phys_h as usize).max(64);
        if pw <= max_w && ph <= max_h {
            return Some((pw, ph));
        }
    }

    Some((max_w, max_h))
}

#[test]
fn keyed_color_reveals_background_without_altering_cached_pixels() {
    let mut cache = PreviewImageCache::default();
    let mut layers = Vec::new();
    for (path, rgba) in [
        ("mem://back", [11, 80, 210, 255]),
        ("mem://front", [0, 255, 0, 255]),
    ] {
        cache.put_original(
            path.into(),
            RgbaImage::from_pixel(64, 64, image::Rgba(rgba)),
        );
        layers.push(ObsLayer {
            kind: LayerKind::Color,
            width: 64.0,
            height: 64.0,
            image_path: path.into(),
            color_rgba: rgba,
            ..Default::default()
        });
    }
    let mut key = VisualFilterConfig::new("key".into(), VisualFilterKind::ChromaKey);
    for (enabled, color, expected) in [
        (true, [0, 255, 0, 255], layers[0].color_rgba),
        (false, [0, 255, 0, 255], layers[1].color_rgba),
        (true, [0, 0, 255, 255], layers[1].color_rgba),
    ] {
        key.enabled = enabled;
        key.color = color;
        layers[1].filters = vec![key.clone()];
        let frame =
            compose_local_obs_preview(64, 64, &layers, &mut cache, None, false, None).unwrap();
        assert_eq!(frame.image.pixels[0].to_array(), expected);
    }
}

#[test]
fn keyed_gdi_frame_uses_bgra_and_ignores_unused_alpha_byte() {
    let mut pixels = [Color32::BLUE; 2];
    let key = VisualFilterConfig::new("key".into(), VisualFilterKind::ChromaKey);
    blit_bgra_onto_canvas(
        &mut pixels,
        2,
        1,
        &BlitLayer {
            dst_x: 0,
            dst_y: 0,
            src_w: 2,
            src_h: 1,
            src_rgba: &[0, 255, 0, 0, 0, 0, 255, 0],
            filters: &[key],
            flip_h: true,
            flip_v: false,
            clip: (0, 0, 2, 1),
        },
    );
    assert_eq!(pixels, [Color32::RED, Color32::BLUE]);
}

#[test]
fn black_and_white_backgrounds_key_out_without_erasing_the_subject() {
    // Acceptance: black background gone, white background gone, the
    // layer behind shows through — and opposite-tone subject parts
    // survive (chroma-only distance would erase them: black, white,
    // and gray all share chroma (0,0)).
    let mut cache = PreviewImageCache::default();
    cache.put_original(
        "mem://behind".into(),
        RgbaImage::from_pixel(64, 64, image::Rgba([11, 80, 210, 255])),
    );
    let behind = ObsLayer {
        kind: LayerKind::Color,
        width: 64.0,
        height: 64.0,
        image_path: "mem://behind".into(),
        color_rgba: [11, 80, 210, 255],
        ..Default::default()
    };
    for (bg, key_color, subject) in [
        // Near-black video background, white subject.
        ([14, 14, 16, 255], [0, 0, 0, 255], [245, 245, 245, 255]),
        // Near-white video background, black subject.
        (
            [242, 242, 240, 255],
            [255, 255, 255, 255],
            [18, 18, 20, 255],
        ),
        // Pure green screen still keys, subject preserved.
        ([0, 255, 0, 255], [0, 255, 0, 255], [200, 40, 40, 255]),
    ] {
        let mut img = RgbaImage::from_pixel(64, 64, image::Rgba(bg));
        for y in 24..40 {
            for x in 24..40 {
                img.put_pixel(x, y, image::Rgba(subject));
            }
        }
        cache.put_original("mem://front".into(), img);
        let mut key = VisualFilterConfig::new("key".into(), VisualFilterKind::ChromaKey);
        key.color = key_color;
        let front = ObsLayer {
            kind: LayerKind::Color,
            width: 64.0,
            height: 64.0,
            image_path: "mem://front".into(),
            color_rgba: bg,
            filters: vec![key],
            ..Default::default()
        };
        let frame = compose_local_obs_preview(
            64,
            64,
            &[behind.clone(), front],
            &mut cache,
            None,
            false,
            None,
        )
        .unwrap();
        assert_eq!(
            frame.image.pixels[0].to_array(),
            [11, 80, 210, 255],
            "background {bg:?} keyed by {key_color:?} must reveal the layer behind"
        );
        assert_eq!(
            frame.image.pixels[32 * 64 + 32].to_array(),
            subject,
            "subject {subject:?} must survive key {key_color:?}"
        );
    }
    assert!(key_color_is_achromatic([0, 0, 0, 255]));
    assert!(key_color_is_achromatic([255, 255, 255, 255]));
    assert!(!key_color_is_achromatic([0, 255, 0, 255]));
}

#[test]
fn preview_content_is_clipped_to_the_exact_layer_rect() {
    // A 2x2 layer still gets a 4x4 minimum resize buffer; painting must stay
    // inside the 2x2 resize box instead of spilling to 4x4.
    let mut cache = PreviewImageCache::default();
    cache.put_original(
        "mem://tiny".into(),
        RgbaImage::from_pixel(8, 8, image::Rgba([220, 45, 87, 255])),
    );
    let layer = ObsLayer {
        kind: LayerKind::Color,
        x: 10.0,
        y: 12.0,
        width: 2.0,
        height: 2.0,
        image_path: "mem://tiny".into(),
        ..Default::default()
    };
    let frame = compose_local_obs_preview(64, 64, &[layer], &mut cache, None, true, None).unwrap();
    let at = |x: usize, y: usize| frame.image.pixels[y * 64 + x].to_array();
    assert_eq!(at(10, 12), [220, 45, 87, 255]);
    assert_eq!(at(11, 13), [220, 45, 87, 255]);
    assert_eq!(at(12, 12), [11, 13, 17, 255]);
    assert_eq!(at(10, 14), [11, 13, 17, 255]);
}

#[test]
fn parent_clip_keeps_child_content_inside_the_parent_resize_box() {
    let mut cache = PreviewImageCache::default();
    cache.put_original(
        "mem://child".into(),
        RgbaImage::from_pixel(64, 64, image::Rgba([220, 45, 87, 255])),
    );
    // Child spans 10..50 on both axes; the parent box cuts it to
    // x 20..35, y 0..30, so only that intersection may paint.
    let layer = ObsLayer {
        kind: LayerKind::Color,
        x: 10.0,
        y: 10.0,
        width: 40.0,
        height: 40.0,
        image_path: "mem://child".into(),
        parent_clip: Some([20.0, 0.0, 35.0, 30.0]),
        ..Default::default()
    };
    let frame = compose_local_obs_preview(64, 64, &[layer], &mut cache, None, true, None).unwrap();
    let at = |x: usize, y: usize| frame.image.pixels[y * 64 + x].to_array();
    assert_eq!(at(20, 10), [220, 45, 87, 255]);
    assert_eq!(at(34, 29), [220, 45, 87, 255]);
    assert_eq!(at(19, 10), [11, 13, 17, 255]);
    assert_eq!(at(35, 10), [11, 13, 17, 255]);
    assert_eq!(at(20, 30), [11, 13, 17, 255]);
    assert_eq!(at(10, 10), [11, 13, 17, 255]);
}

#[test]
fn parent_clipped_full_canvas_layer_does_not_occlude_beneath_it() {
    let mut cache = PreviewImageCache::default();
    cache.put_original(
        "mem://below".into(),
        RgbaImage::from_pixel(64, 64, image::Rgba([20, 120, 220, 255])),
    );
    cache.put_original(
        "mem://above".into(),
        RgbaImage::from_pixel(64, 64, image::Rgba([220, 45, 87, 255])),
    );
    let below = ObsLayer {
        kind: LayerKind::Color,
        width: 64.0,
        height: 64.0,
        image_path: "mem://below".into(),
        color_rgba: [20, 120, 220, 255],
        ..Default::default()
    };
    // Opaque and full-canvas, but its parent only lets the left half paint;
    // the layer beneath must still compose on the right half.
    let above = ObsLayer {
        kind: LayerKind::Color,
        width: 64.0,
        height: 64.0,
        image_path: "mem://above".into(),
        color_rgba: [220, 45, 87, 255],
        parent_clip: Some([0.0, 0.0, 32.0, 64.0]),
        ..Default::default()
    };
    let frame =
        compose_local_obs_preview(64, 64, &[below, above], &mut cache, None, true, None).unwrap();
    let at = |x: usize, y: usize| frame.image.pixels[y * 64 + x].to_array();
    assert_eq!(at(10, 32), [220, 45, 87, 255]);
    assert_eq!(at(50, 32), [20, 120, 220, 255]);
}

#[test]
fn child_clipped_away_by_parent_needs_no_mediasdk_fallback() {
    let mut cache = PreviewImageCache::default();
    // On-canvas, but the parent clip rect does not intersect the layer.
    let layer = ObsLayer {
        kind: LayerKind::Camera,
        x: 10.0,
        y: 10.0,
        width: 40.0,
        height: 40.0,
        parent_clip: Some([50.0, 50.0, 64.0, 64.0]),
        ..Default::default()
    };
    let frame = compose_local_obs_preview(64, 64, &[layer], &mut cache, None, true, None).unwrap();
    assert!(!frame.needs_mediasdk_fallback);
}

/// Painting clip for one layer in preview pixels: the layer's exact resize
/// box intersected with its parent Group/NestedScene clip rect (canvas
/// coordinates, set by `flatten_scene_layers`). Edges round the same way as
/// the layer rect itself, so content can never spill past the parent's
/// resize line by a rounding pixel. A non-finite parent clip is ignored
/// rather than clipping the layer away.
fn layer_paint_clip(
    layer: &ObsLayer,
    dst_rect: (i32, i32, i32, i32),
    scale_x: f32,
    scale_y: f32,
) -> (i32, i32, i32, i32) {
    let Some(clip) = layer
        .parent_clip
        .filter(|c| c.iter().all(|v| v.is_finite()))
    else {
        return dst_rect;
    };
    (
        dst_rect.0.max((clip[0] * scale_x).round() as i32),
        dst_rect.1.max((clip[1] * scale_y).round() as i32),
        dst_rect.2.min((clip[2] * scale_x).round() as i32),
        dst_rect.3.min((clip[3] * scale_y).round() as i32),
    )
}

#[test]
fn parent_clip_intersects_the_layer_rect_in_preview_pixels() {
    let mut layer = ObsLayer {
        x: 10.0,
        y: 10.0,
        width: 40.0,
        height: 40.0,
        parent_clip: Some([20.0, 0.0, 35.0, 30.0]),
        ..Default::default()
    };
    assert_eq!(
        layer_paint_clip(&layer, (10, 10, 50, 50), 1.0, 1.0),
        (20, 10, 35, 30)
    );
    // Scaled preview: parent edges round like layer edges.
    assert_eq!(
        layer_paint_clip(&layer, (5, 5, 25, 25), 0.5, 0.5),
        (10, 5, 18, 15)
    );
    layer.parent_clip = Some([f32::NAN, 0.0, 35.0, 30.0]);
    assert_eq!(
        layer_paint_clip(&layer, (10, 10, 50, 50), 1.0, 1.0),
        (10, 10, 50, 50)
    );
    layer.parent_clip = None;
    assert_eq!(
        layer_paint_clip(&layer, (10, 10, 50, 50), 1.0, 1.0),
        (10, 10, 50, 50)
    );
}

/// Capture geometry for only the part of a layer that can actually be
/// seen: the resize box intersected with the canvas and the parent
/// clip. A cropped/resized overlay must be captured and composed at
/// its visible size, never at the source's original size — a layer
/// hanging mostly off-canvas or cut down by its parent used to pay a
/// full-box capture + scale + blit every preview frame for pixels
/// that were then clipped away. The returned crop is the layer crop
/// tightened by the hidden fractions (mirrored under flip), so the
/// visible content lands exactly where the full-box capture put it.
struct VisibleCapture {
    dst_x: i32,
    dst_y: i32,
    dst_w: usize,
    dst_h: usize,
    crop: (f32, f32, f32, f32),
}

fn visible_capture_geometry(
    layer: &ObsLayer,
    dst_rect: (i32, i32, i32, i32),
    paint_clip: (i32, i32, i32, i32),
    out_w: usize,
    out_h: usize,
) -> Option<VisibleCapture> {
    let vis = (
        paint_clip.0.max(0),
        paint_clip.1.max(0),
        paint_clip.2.min(out_w as i32),
        paint_clip.3.min(out_h as i32),
    );
    if vis.2 <= vis.0 || vis.3 <= vis.1 {
        return None;
    }
    let box_w = (dst_rect.2 - dst_rect.0).max(1) as f32;
    let box_h = (dst_rect.3 - dst_rect.1).max(1) as f32;
    let fx0 = ((vis.0 - dst_rect.0) as f32 / box_w).clamp(0.0, 1.0);
    let fx1 = ((vis.2 - dst_rect.0) as f32 / box_w).clamp(0.0, 1.0);
    let fy0 = ((vis.1 - dst_rect.1) as f32 / box_h).clamp(0.0, 1.0);
    let fy1 = ((vis.3 - dst_rect.1) as f32 / box_h).clamp(0.0, 1.0);
    let src_w = layer.source_width.max(1.0);
    let src_h = layer.source_height.max(1.0);
    let clip_w = (src_w - layer.crop_left.max(0.0) - layer.crop_right.max(0.0)).max(1.0);
    let clip_h = (src_h - layer.crop_top.max(0.0) - layer.crop_bottom.max(0.0)).max(1.0);
    // Hidden fraction on the painted left cuts the source left, or the
    // source right when flipped (the blit mirrors the captured buffer).
    let (cut_l, cut_r) = if layer.flip_h {
        ((1.0 - fx1) * clip_w, fx0 * clip_w)
    } else {
        (fx0 * clip_w, (1.0 - fx1) * clip_w)
    };
    let (cut_t, cut_b) = if layer.flip_v {
        ((1.0 - fy1) * clip_h, fy0 * clip_h)
    } else {
        (fy0 * clip_h, (1.0 - fy1) * clip_h)
    };
    Some(VisibleCapture {
        dst_x: vis.0,
        dst_y: vis.1,
        // 4px floor for capture buffers; painting stays clipped to the
        // exact visible rect, so the floor can never spill.
        dst_w: ((vis.2 - vis.0).max(4) as usize).min(out_w.max(4)),
        dst_h: ((vis.3 - vis.1).max(4) as usize).min(out_h.max(4)),
        crop: (
            layer.crop_left.max(0.0) + cut_l,
            layer.crop_top.max(0.0) + cut_t,
            layer.crop_right.max(0.0) + cut_r,
            layer.crop_bottom.max(0.0) + cut_b,
        ),
    })
}

#[test]
fn visible_capture_uses_resized_cropped_size_not_original() {
    // Box 398x594 (already cropped+resized), half hanging off the left
    // edge of a 1280x720 preview: capture only the visible 199px and
    // tighten the crop by the hidden half of the clipped source.
    let layer = ObsLayer {
        kind: LayerKind::Window,
        x: -199.0,
        y: 0.0,
        width: 398.0,
        height: 594.0,
        source_width: 798.0,
        source_height: 594.0,
        crop_left: 200.0,
        crop_right: 200.0,
        ..Default::default()
    };
    let vis = visible_capture_geometry(&layer, (-199, 0, 199, 594), (-199, 0, 199, 594), 1280, 720)
        .unwrap();
    assert_eq!(
        (vis.dst_x, vis.dst_y, vis.dst_w, vis.dst_h),
        (0, 0, 199, 594)
    );
    assert_eq!(vis.crop, (399.0, 0.0, 200.0, 0.0));
    // Fully visible: geometry and crop are untouched.
    let vis = visible_capture_geometry(&layer, (10, 20, 408, 614), (10, 20, 408, 614), 1280, 720)
        .unwrap();
    assert_eq!(
        (vis.dst_x, vis.dst_y, vis.dst_w, vis.dst_h),
        (10, 20, 398, 594)
    );
    assert_eq!(vis.crop, (200.0, 0.0, 200.0, 0.0));
    // Parent clip cutting the right half mirrors under flip_h.
    let mut flipped = layer.clone();
    flipped.flip_h = true;
    let vis =
        visible_capture_geometry(&flipped, (0, 0, 398, 594), (0, 0, 199, 594), 1280, 720).unwrap();
    assert_eq!(vis.crop, (399.0, 0.0, 200.0, 0.0));
}

pub fn compose_local_obs_preview(
    canvas_w: i32,
    canvas_h: i32,
    layers: &[ObsLayer],
    image_cache: &mut PreviewImageCache,
    target_phys_size: Option<(u32, u32)>,
    fast_scale: bool,
    userdata_dir: Option<&Path>,
) -> Option<LocalPreviewResult> {
    let (out_w, out_h) = compute_preview_dimensions(canvas_w, canvas_h, target_phys_size)?;
    let scale_x = (out_w as f32) / (canvas_w as f32);
    let scale_y = (out_h as f32) / (canvas_h as f32);
    let mut pixels = take_frame_buffer(out_w * out_h);
    pixels.resize(out_w * out_h, Color32::from_rgb(11, 13, 17));
    let mut needs_mediasdk_fallback = false;

    // Skip layers completely occluded beneath a full-canvas opaque layer (e.g. Display Capture
    // stacked above a Game Capture) so hidden sources never waste GDI captures or trigger slow
    // MediaSDK fallback snapshots.
    let mut start_idx = 0usize;
    for (idx, layer) in layers.iter().enumerate().rev() {
        if !layer.visible {
            continue;
        }
        let is_opaque_full = match layer.kind {
            LayerKind::Monitor | LayerKind::Window | LayerKind::Game => true,
            LayerKind::Color => layer.color_rgba[3] == 255,
            _ => false,
        };
        if !is_opaque_full || layer.filters.iter().any(preview_filter) {
            continue;
        }
        let lx0 = (layer.x * scale_x).round() as i32;
        let ly0 = (layer.y * scale_y).round() as i32;
        let lx1 = ((layer.x + layer.width) * scale_x).round() as i32;
        let ly1 = ((layer.y + layer.height) * scale_y).round() as i32;
        // A parent clip can cut a full-canvas layer down to part of the
        // canvas; only the painted region occludes layers beneath it.
        let (lx0, ly0, lx1, ly1) = layer_paint_clip(layer, (lx0, ly0, lx1, ly1), scale_x, scale_y);
        if lx0 <= 0 && ly0 <= 0 && lx1 >= out_w as i32 && ly1 >= out_h as i32 {
            start_idx = idx;
            break;
        }
    }

    for layer in &layers[start_idx..] {
        if !layer.visible {
            continue;
        }
        let dst_x = (layer.x * scale_x).round() as i32;
        let dst_y = (layer.y * scale_y).round() as i32;
        let dst_right = ((layer.x + layer.width) * scale_x).round() as i32;
        let dst_bottom = ((layer.y + layer.height) * scale_y).round() as i32;
        if dst_right <= dst_x || dst_bottom <= dst_y {
            continue;
        }
        // Fully off-canvas or fully transparent: never capture/composite.
        // Painting would be clipped to nothing anyway, so this cannot
        // change what is visible inside any resize box.
        if dst_right <= 0 || dst_bottom <= 0 || dst_x >= out_w as i32 || dst_y >= out_h as i32 {
            continue;
        }
        // Painting stays inside both the layer's resize box and any parent
        // Group/NestedScene clip rect. The capture/resize buffer below still
        // spans the full layer rect so content scaling is unchanged; only
        // painting is cut. A layer clipped away entirely by its parent is
        // invisible, so it needs no capture and no MediaSDK fallback.
        let paint_clip = layer_paint_clip(
            layer,
            (dst_x, dst_y, dst_right, dst_bottom),
            scale_x,
            scale_y,
        );
        if paint_clip.2 <= paint_clip.0 || paint_clip.3 <= paint_clip.1 {
            continue;
        }
        // Capture/compose only the visible part of the resized+cropped
        // box (canvas ∩ parent clip), at that visible size — never the
        // source's original size and never the off-canvas remainder.
        let Some(vis) = visible_capture_geometry(
            layer,
            (dst_x, dst_y, dst_right, dst_bottom),
            paint_clip,
            out_w,
            out_h,
        ) else {
            continue;
        };
        let (dst_x, dst_y, dst_w, dst_h) = (vis.dst_x, vis.dst_y, vis.dst_w, vis.dst_h);
        let eff_crop = vis.crop;

        match layer.kind {
            LayerKind::Monitor => {
                #[cfg(target_os = "windows")]
                {
                    if image_cache.displays.as_ref().is_none_or(|(time, _)| {
                        time.elapsed()
                            >= Duration::from_secs(if image_cache.idle_offline { 10 } else { 2 })
                    }) {
                        image_cache.displays =
                            Some((Instant::now(), win32_gdi::desktop_displays()));
                    }
                    // No layer.clone() here: ObsLayer carries a JSON
                    // payload, and deep-cloning it every preview frame
                    // for a crop override was pure allocator traffic.
                    let Some(region) = image_cache.displays.as_ref().and_then(|(_, displays)| {
                        monitor_region_cropped(layer, displays, eff_crop)
                    }) else {
                        needs_mediasdk_fallback = true;
                        continue;
                    };
                    image_cache.gdi_primary_used = Some(Instant::now());
                    let ok = win32_gdi::capture_desktop_region_into(
                        &mut image_cache.gdi_primary,
                        region,
                        dst_w as u32,
                        dst_h as u32,
                        fast_scale,
                        layer.show_cursor,
                        |bgra| {
                            blit_bgra_onto_canvas(
                                &mut pixels,
                                out_w,
                                out_h,
                                &BlitLayer {
                                    dst_x,
                                    dst_y,
                                    src_w: dst_w,
                                    src_h: dst_h,
                                    src_rgba: bgra,
                                    filters: &layer.filters,
                                    flip_h: layer.flip_h,
                                    flip_v: layer.flip_v,
                                    clip: paint_clip,
                                },
                            );
                        },
                    );
                    if !ok {
                        needs_mediasdk_fallback = true;
                    }
                }
                #[cfg(not(target_os = "windows"))]
                {
                    needs_mediasdk_fallback = true;
                }
            }
            LayerKind::Window | LayerKind::Game => {
                #[cfg(target_os = "windows")]
                {
                    let hwnd = layer.payload["hwnd"]
                        .as_str()
                        .and_then(|s| s.parse::<u64>().ok())
                        .or_else(|| layer.payload["hwnd"].as_u64())
                        .unwrap_or(0);
                    // Never preview an unrelated app that inherited the saved HWND,
                    // including frames captured before the bridge has synchronized.
                    let pid = crate::obs_model::parse_json_u64(&layer.payload["pid"]);
                    if pid != 0 && pid != u64::from(win32_gdi::window_owner(hwnd)) {
                        continue;
                    }
                    image_cache.gdi_primary_used = Some(Instant::now());
                    image_cache.gdi_window_used = image_cache.gdi_primary_used;
                    let ok = win32_gdi::capture_hwnd_into(
                        &mut image_cache.gdi_window_full,
                        &mut image_cache.gdi_primary,
                        &mut image_cache.window_capture_cache,
                        hwnd,
                        (dst_w as u32, dst_h as u32),
                        (layer.source_width, layer.source_height),
                        eff_crop,
                        fast_scale,
                        layer.show_cursor,
                        image_cache.idle_offline,
                        |bgra| {
                            blit_bgra_onto_canvas(
                                &mut pixels,
                                out_w,
                                out_h,
                                &BlitLayer {
                                    dst_x,
                                    dst_y,
                                    src_w: dst_w,
                                    src_h: dst_h,
                                    src_rgba: bgra,
                                    filters: &layer.filters,
                                    flip_h: layer.flip_h,
                                    flip_v: layer.flip_v,
                                    clip: paint_clip,
                                },
                            );
                        },
                    );
                    // A destroyed window has no frame to recover. Keep the layers beneath
                    // it moving instead of blocking every frame on a full-canvas JPEG.
                    // Unknown targets and live windows that GDI cannot read still need the SDK.
                    if !ok && (hwnd == 0 || win32_gdi::window_exists(hwnd)) {
                        needs_mediasdk_fallback = true;
                    }
                }
                #[cfg(not(target_os = "windows"))]
                {
                    needs_mediasdk_fallback = true;
                }
            }
            LayerKind::Image
            | LayerKind::Color
            | LayerKind::Text
            | LayerKind::ImageSlideshow
            | LayerKind::Browser
            | LayerKind::AlertBox
            | LayerKind::ViewerWishes => {
                let runtime_browser_path = if layer.kind == LayerKind::Browser {
                    userdata_dir.map(|dir| {
                        browser_frame_latest_path(dir, &layer.id)
                            .to_string_lossy()
                            .into_owned()
                    })
                } else {
                    None
                };
                let effective_path = if layer.kind == LayerKind::Browser {
                    runtime_browser_path.as_deref().unwrap_or("")
                } else {
                    layer.image_path.as_str()
                };
                if !effective_path.is_empty()
                    && let Some(resized) = image_cache.get_or_resize_filtered(
                        effective_path,
                        dst_w as u32,
                        dst_h as u32,
                        (layer.source_width, layer.source_height),
                        eff_crop,
                        fast_scale,
                    )
                {
                    blend_layer::<false>(
                        &mut pixels,
                        out_w,
                        out_h,
                        &BlitLayer {
                            dst_x,
                            dst_y,
                            src_w: dst_w,
                            src_h: dst_h,
                            src_rgba: resized.as_raw(),
                            filters: &layer.filters,
                            flip_h: layer.flip_h,
                            flip_v: layer.flip_v,
                            clip: paint_clip,
                        },
                    );
                } else if layer.kind == LayerKind::Browser {
                    needs_mediasdk_fallback = true;
                }
            }
            LayerKind::Camera | LayerKind::Media | LayerKind::MobileCast => {
                // Never cover working layers with a synthetic video rectangle
                // when this is the off-air scene or an SDK capture failed.
                needs_mediasdk_fallback = true;
            }
            LayerKind::Group | LayerKind::NestedScene => {}
        }
    }

    Some(LocalPreviewResult {
        image: ColorImage {
            size: [out_w, out_h],
            pixels,
        },
        needs_mediasdk_fallback,
    })
}
