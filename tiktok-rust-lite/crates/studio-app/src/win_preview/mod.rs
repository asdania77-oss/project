use crate::obs_model::{
    HardwareCatalog, LayerKind, ObsLayer, SourceCandidate, browser_frame_latest_path,
    is_self_studio_window,
};
use eframe::egui::{Color32, ColorImage};
use image::RgbaImage;
use image::imageops::FilterType;
#[cfg(test)]
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
mod composer;
mod media;
mod pool;
mod win32;
pub use pool::{clear_frame_buffers, recycle_frame_buffer, take_frame_buffer};

const MAX_ICO_BYTES: u64 = 4 * 1024 * 1024;
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

pub use composer::{PreviewImageCache, compose_local_obs_preview, preview_frame_fingerprint};
#[cfg(any(test, target_os = "windows"))]
use composer::{
    compute_cropped_source_rect, is_valid_print_window_bgra, map_source_rect_for_dc_dpi,
    rects_overlap_meaningfully,
};
#[cfg(test)]
use composer::{compute_image_alpha_bounds, compute_preview_dimensions};
#[cfg(test)]
use media::decode_ico_best_rgba;
pub use media::{
    BrandIcon, decode_avatar_bytes_to_color_image, decode_image_bytes_to_color_image,
    load_app_brand_icon, load_image_file_to_color_image, play_live_alert_sound,
};
#[cfg(target_os = "windows")]
use win32::win32_gdi;
pub use win32::{
    OwnedWin32WindowIcons, WinMultimediaTimerGuard, apply_window_topmost_titled,
    apply_window_transparency_titled, attach_parent_console_if_needed,
    augment_catalog_with_win32_windows, cursor_screen_position, detach_window_owner_titled,
    disable_current_process_eco_qos, enable_per_monitor_dpi_awareness,
    focus_existing_window_titled, foreground_fullscreen_other_process,
    optimize_media_child_processes, set_current_thread_below_normal, trim_process_working_set,
    window_client_screen_bounds,
};

pub(crate) fn desktop_display_bounds() -> Vec<(String, (i32, i32, i32, i32))> {
    // Zoom-follow asks every 50 ms and every preview tick; enumerating
    // monitors+devices that often is pure overhead. Display topology
    // changes are picked up within 2 s, matching the composer cache.
    static CACHE: std::sync::Mutex<
        Option<(std::time::Instant, Vec<(String, (i32, i32, i32, i32))>)>,
    > = std::sync::Mutex::new(None);
    if let Ok(cache) = CACHE.lock() {
        if let Some((at, bounds)) = cache.as_ref() {
            if at.elapsed() < std::time::Duration::from_secs(2) {
                return bounds.clone();
            }
        }
    }
    #[cfg(target_os = "windows")]
    let bounds: Vec<(String, (i32, i32, i32, i32))> = win32_gdi::desktop_displays()
        .into_iter()
        .map(|display| (display.id, display.bounds))
        .collect();
    #[cfg(not(target_os = "windows"))]
    let bounds: Vec<(String, (i32, i32, i32, i32))> = Vec::new();
    if let Ok(mut cache) = CACHE.lock() {
        *cache = Some((std::time::Instant::now(), bounds.clone()));
    }
    bounds
}

/// Fresh HWNDs for bridge resolution, never written back to the saved source.
pub(crate) fn capture_windows() -> Vec<serde_json::Value> {
    #[cfg(target_os = "windows")]
    {
        win32_gdi::enumerate_live_desktop_windows()
            .into_iter()
            .filter(|w| !is_self_studio_window(&w.title, &w.exe_name))
            .map(|w| w.capture_payload())
            .collect()
    }
    #[cfg(not(target_os = "windows"))]
    Vec::new()
}

pub(crate) fn window_owner(hwnd: u64) -> u32 {
    #[cfg(target_os = "windows")]
    {
        win32_gdi::window_owner(hwnd)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = hwnd;
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    use serde_json::json;

    #[test]
    fn preview_buffer_defaults_to_native_1080p_and_matches_snapped_stage_pixels() {
        assert_eq!(
            compute_preview_dimensions(1920, 1080, None),
            Some((1920, 1080))
        );
        assert_eq!(
            compute_preview_dimensions(1080, 1920, None),
            Some((1080, 1920))
        );
        assert_eq!(
            compute_preview_dimensions(1920, 1080, Some((1049, 590))),
            Some((1049, 590))
        );
        assert_eq!(
            compute_preview_dimensions(1920, 1080, Some((2560, 1440))),
            Some((1920, 1080))
        );

        let mut cache = PreviewImageCache::default();
        let res = compose_local_obs_preview(1920, 1080, &[], &mut cache, None, false, None)
            .expect("1080p buffer");
        assert_eq!(res.image.size, [1920, 1080]);
        assert!(!res.needs_mediasdk_fallback);
    }

    #[test]
    fn dpi_source_rect_mapping_preserves_physical_and_scales_virtualized_dc() {
        assert_eq!(
            map_source_rect_for_dc_dpi((0, 0, 1920, 1080), (1920, 1080), (1920, 1080)),
            (0, 0, 1920, 1080)
        );
        assert_eq!(
            map_source_rect_for_dc_dpi((0, 0, 1920, 1080), (1536, 864), (1920, 1080)),
            (0, 0, 1536, 864)
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn live_gdi_desktop_capture_supports_1080p_bitblt_and_halftone_downscale() {
        if let Some(exact) = win32_gdi::capture_desktop_region_rgba(0, 0, 1920, 1080, 1920, 1080) {
            assert_eq!(exact.len(), 1920 * 1080 * 4);
        }
        if let Some(scaled) = win32_gdi::capture_desktop_region_rgba(0, 0, 1920, 1080, 960, 540) {
            assert_eq!(scaled.len(), 960 * 540 * 4);
        }
    }

    #[test]
    fn catmull_rom_image_cache_reuses_pre_resized_overlay() {
        let mut cache = PreviewImageCache::default();
        let src = RgbaImage::from_pixel(320, 180, Rgba([220, 40, 80, 255]));
        cache.put_original("mem://overlay.png".into(), src);

        let layer = ObsLayer {
            id: "img_1".into(),
            name: "Overlay".into(),
            kind: LayerKind::Image,
            source_key: "img".into(),
            image_path: "mem://overlay.png".into(),
            x: 100.0,
            y: 50.0,
            width: 640.0,
            height: 360.0,
            source_width: 320.0,
            source_height: 180.0,
            show_cursor: false,
            force_winrt: false,
            ..ObsLayer::default()
        };

        let res = compose_local_obs_preview(1920, 1080, &[layer], &mut cache, None, false, None)
            .expect("composited frame");
        assert_eq!(res.image.size, [1920, 1080]);
        assert!(!res.needs_mediasdk_fallback);
        assert_eq!(cache.resized_entry_count(), 1);
        assert_eq!(
            res.image.pixels[200 * 1920 + 300],
            Color32::from_rgb(220, 40, 80)
        );
    }

    #[test]
    fn print_window_validator_rejects_zero_and_solid_white_swapchain_buffers() {
        let w = 200usize;
        let h = 120usize;
        let zero_buf = vec![0u8; w * h * 4];
        assert!(!is_valid_print_window_bgra(&zero_buf, w, h));
        let opaque_black = [0, 0, 0, 255].repeat(w * h);
        assert!(!is_valid_print_window_bgra(&opaque_black, w, h));

        let mut white_swapchain = vec![255u8; w * h * 4];
        for y in 0..12 {
            for x in 0..w {
                let idx = (y * w + x) * 4;
                white_swapchain[idx] = 24;
                white_swapchain[idx + 1] = 18;
                white_swapchain[idx + 2] = 15;
                white_swapchain[idx + 3] = 255;
            }
        }
        assert!(!is_valid_print_window_bgra(&white_swapchain, w, h));

        let mut real_ui = vec![0u8; w * h * 4];
        for px in real_ui.as_chunks_mut::<4>().0 {
            px[0] = 40;
            px[1] = 30;
            px[2] = 25;
            px[3] = 255;
        }
        assert!(is_valid_print_window_bgra(&real_ui, w, h));
    }

    #[test]
    fn compose_preview_flags_mediasdk_fallback_when_visible_capture_layer_fails() {
        let mut cache = PreviewImageCache::default();
        cache.put_original(
            "mem://logo.png".into(),
            RgbaImage::from_pixel(64, 64, Rgba([10, 200, 120, 255])),
        );

        let uncapturable_win = ObsLayer {
            id: "win_1".into(),
            name: "DX11 Window".into(),
            kind: LayerKind::Window,
            source_key: "win_0".into(),
            payload: json!({ "hwnd": "0" }),
            ..ObsLayer::default()
        };
        let img_overlay = ObsLayer {
            id: "img_2".into(),
            name: "Logo".into(),
            kind: LayerKind::Image,
            source_key: "img".into(),
            image_path: "mem://logo.png".into(),
            x: 20.0,
            y: 20.0,
            width: 128.0,
            height: 128.0,
            source_width: 64.0,
            source_height: 64.0,
            show_cursor: false,
            force_winrt: false,
            ..ObsLayer::default()
        };

        let res = compose_local_obs_preview(
            1920,
            1080,
            &[uncapturable_win, img_overlay],
            &mut cache,
            Some((960, 540)),
            true,
            None,
        )
        .expect("fallback preview result");
        assert_eq!(res.image.size, [960, 540]);
        assert!(res.needs_mediasdk_fallback);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn closed_game_leaves_moving_background_visible_without_sdk_readback() {
        let mut cache = PreviewImageCache::default();
        let layers = [
            ObsLayer {
                kind: LayerKind::Image,
                image_path: "mem://base".into(),
                ..Default::default()
            },
            ObsLayer {
                kind: LayerKind::Game,
                payload: json!({"hwnd": "18446744073709551615"}),
                ..Default::default()
            },
        ];
        for color in [[180, 30, 50, 255], [20, 190, 40, 255]] {
            cache.put_original(
                "mem://base".into(),
                RgbaImage::from_pixel(64, 64, Rgba(color)),
            );
            let frame = compose_local_obs_preview(
                160,
                90,
                &layers,
                &mut cache,
                Some((160, 90)),
                true,
                None,
            )
            .unwrap();
            assert!(!frame.needs_mediasdk_fallback);
            assert_eq!(frame.image.pixels[0].to_array(), color);
        }
    }

    #[test]
    fn hiding_a_capture_restores_the_underlying_image_and_clears_the_last_frame() {
        let mut cache = PreviewImageCache::default();
        cache.put_original(
            "mem://base".into(),
            RgbaImage::from_pixel(64, 64, Rgba([10, 200, 120, 255])),
        );
        let mut layers = [
            ObsLayer {
                kind: LayerKind::Image,
                image_path: "mem://base".into(),
                ..Default::default()
            },
            ObsLayer {
                kind: LayerKind::Camera,
                ..Default::default()
            },
        ];
        let mut render = |layers: &[ObsLayer]| {
            compose_local_obs_preview(1920, 1080, layers, &mut cache, Some((160, 90)), true, None)
                .unwrap()
        };
        for kind in [LayerKind::Camera, LayerKind::Media, LayerKind::MobileCast] {
            layers[1].kind = kind;
            let fallback = render(&layers);
            assert!(fallback.needs_mediasdk_fallback);
            assert_eq!(fallback.image.pixels[0].to_array(), [10, 200, 120, 255]);
        }
        layers[1].visible = false;
        let frame = render(&layers);
        assert!(!frame.needs_mediasdk_fallback);
        assert_eq!(frame.image.pixels[0].to_array(), [10, 200, 120, 255]);
        layers[0].visible = false;
        assert_eq!(
            render(&layers).image.pixels[0].to_array(),
            [11, 13, 17, 255]
        );
    }

    #[test]
    fn browser_layer_preview_ignores_legacy_image_path_and_resolves_from_userdata_dir() {
        let mut cache = PreviewImageCache::default();
        let fake_userdata = Path::new("mem_userdata_root");
        let expected_path = browser_frame_latest_path(fake_userdata, "browser_42");
        let expected_key = expected_path.to_string_lossy().into_owned();
        cache.put_original(
            expected_key,
            RgbaImage::from_pixel(160, 90, Rgba([30, 180, 240, 255])),
        );
        cache.put_original(
            "C:\\legacy\\stale\\browser_42_latest.png".into(),
            RgbaImage::from_pixel(160, 90, Rgba([255, 0, 0, 255])),
        );

        let browser_layer = ObsLayer {
            id: "browser_42".into(),
            name: "Legacy Browser".into(),
            kind: LayerKind::Browser,
            source_key: "https://sociabuzz.com/test".into(),
            image_path: "C:\\legacy\\stale\\browser_42_latest.png".into(),
            x: 0.0,
            y: 0.0,
            width: 320.0,
            height: 180.0,
            source_width: 160.0,
            source_height: 90.0,
            show_cursor: false,
            force_winrt: false,
            ..ObsLayer::default()
        };

        let res = compose_local_obs_preview(
            640,
            360,
            &[browser_layer],
            &mut cache,
            None,
            true,
            Some(fake_userdata),
        )
        .expect("browser preview frame");
        assert_eq!(
            res.image.pixels[50 * 640 + 50],
            Color32::from_rgb(30, 180, 240)
        );
    }

    #[test]
    fn browser_overlay_crops_and_blends_in_both_canvas_orientations() {
        let mut cache = PreviewImageCache::default();
        let userdata = Path::new("mem_userdata_root");
        let path = browser_frame_latest_path(userdata, "donations");
        let mut overlay = RgbaImage::from_pixel(120, 100, Rgba([0, 0, 0, 0]));
        for y in 25..75 {
            for x in 10..110 {
                overlay.put_pixel(x, y, Rgba([220, 45, 87, 255]));
            }
        }
        cache.put_original(path.to_string_lossy().into_owned(), overlay);
        for (w, h) in [(320, 180), (180, 320)] {
            let layer = ObsLayer {
                id: "donations".into(),
                kind: LayerKind::Browser,
                x: 20.0,
                y: h as f32 - 70.0,
                width: 100.0,
                height: 50.0,
                source_width: 120.0,
                source_height: 100.0,
                crop_left: 10.0,
                crop_right: 10.0,
                crop_top: 25.0,
                crop_bottom: 25.0,
                ..Default::default()
            };
            let frame =
                compose_local_obs_preview(w, h, &[layer], &mut cache, None, true, Some(userdata))
                    .unwrap();
            assert!(!frame.needs_mediasdk_fallback);
            let at = |x, y| frame.image.pixels[(y * w + x) as usize].to_array();
            assert_eq!(at(20, h - 70), [220, 45, 87, 255]);
            assert_eq!(at(119, h - 21), [220, 45, 87, 255]);
            assert_eq!(at(120, h - 21), [11, 13, 17, 255]);
        }
    }

    #[test]
    fn compute_image_alpha_bounds_detects_tight_visible_region_and_ignores_transparent() {
        let empty = RgbaImage::from_pixel(800, 600, Rgba([0, 0, 0, 0]));
        assert_eq!(compute_image_alpha_bounds(&empty, 12), None);

        let mut img = RgbaImage::from_pixel(800, 600, Rgba([0, 0, 0, 0]));
        // Low-alpha speck (< 12) must be ignored
        img.put_pixel(10, 10, Rgba([255, 255, 255, 5]));
        for y in 20..410 {
            for x in 120..680 {
                img.put_pixel(x, y, Rgba([100, 200, 50, 255]));
            }
        }
        assert_eq!(
            compute_image_alpha_bounds(&img, 12),
            Some((120, 20, 680, 410))
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn win32_qos_and_1ms_timer_succeed_on_current_process() {
        let timer = WinMultimediaTimerGuard::acquire_1ms();
        assert!(
            timer.is_active(),
            "timeBeginPeriod(1) should succeed on Windows"
        );
        assert!(
            disable_current_process_eco_qos(),
            "SetProcessInformation(ProcessPowerThrottling) should disable EcoQoS"
        );
        drop(timer);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn win32_enumerate_live_desktop_windows_finds_real_windows_and_excludes_self() {
        let mut cat = HardwareCatalog::default();
        augment_catalog_with_win32_windows(&mut cat);
        assert_eq!(cat.windows.len(), cat.games.len());
        for w in &cat.windows {
            assert!(!w.label.is_empty());
            assert!(!w.label.to_lowercase().contains("tiktok live studio lite"));
            assert!(!w.label.to_lowercase().contains("tiktok studio lite"));
            assert!(w.source_width >= 64.0 && w.source_height >= 64.0);
        }
    }

    #[test]
    fn cropped_source_rect_maps_symmetric_fill_crop_to_client_pixels() {
        assert_eq!(
            compute_cropped_source_rect(2560, 1080, 2560.0, 1080.0, (320.0, 0.0, 320.0, 0.0)),
            (320, 0, 1920, 1080)
        );
        assert_eq!(
            compute_cropped_source_rect(1000, 700, 1000.0, 700.0, (0.0, 68.75, 0.0, 68.75)),
            (0, 69, 1000, 562)
        );
        assert_eq!(
            compute_cropped_source_rect(1280, 720, 2560.0, 1440.0, (320.0, 0.0, 320.0, 0.0)),
            (160, 0, 960, 720)
        );
    }

    #[test]
    fn cropped_source_rect_keeps_fractional_zoom_center_at_any_scale() {
        // Cursor-follow zoom at 4x on 1920x1080 with focus (500.5, 300.5)
        // gives fractional crops; the integer capture rect must stay
        // centered on the focus within half a pixel.
        let (x, y, w, h) = compute_cropped_source_rect(
            1920,
            1080,
            1920.0,
            1080.0,
            (260.5, 165.5, 1179.5, 644.5),
        );
        assert_eq!((x, y, w, h), (261, 166, 480, 270));
        assert!((x as f32 + w as f32 / 2.0 - 500.5).abs() <= 0.5);
        assert!((y as f32 + h as f32 / 2.0 - 300.5).abs() <= 0.5);
        // Same zoom when the buffer is physical 1920x1080 but source units
        // are logical 1536x864 (125% scaling): crop in logical units maps
        // to the same physical rect.
        let logical = compute_cropped_source_rect(
            1920,
            1080,
            1536.0,
            864.0,
            (260.5 * 0.8, 165.5 * 0.8, 1179.5 * 0.8, 644.5 * 0.8),
        );
        assert_eq!(logical, (261, 166, 480, 270));
        // Degenerate/non-finite crops stay inside the buffer.
        assert_eq!(
            compute_cropped_source_rect(
                1920,
                1080,
                1920.0,
                1080.0,
                (f32::NAN, 0.0, f32::INFINITY, 0.0),
            ),
            (0, 0, 1920, 1080)
        );
        assert_eq!(
            compute_cropped_source_rect(100, 100, 100.0, 100.0, (90.0, 90.0, 90.0, 90.0)),
            (90, 90, 1, 1)
        );
    }

    #[test]
    fn decode_ico_best_rgba_picks_largest_png_entry_and_rejects_corrupt_buffers() {
        fn encode_png(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
            let img = RgbaImage::from_pixel(w, h, Rgba(rgba));
            let mut cursor = std::io::Cursor::new(Vec::new());
            img.write_to(&mut cursor, image::ImageFormat::Png)
                .expect("encode png");
            cursor.into_inner()
        }

        let small_png = encode_png(16, 16, [10, 20, 30, 255]);
        let large_png = encode_png(64, 64, [254, 44, 85, 255]);

        let mut ico = Vec::new();
        // ICONDIR: reserved=0, type=1, count=2
        ico.extend_from_slice(&0u16.to_le_bytes());
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&2u16.to_le_bytes());
        let off_small = (6 + 2 * 16) as u32;
        let off_large = off_small + small_png.len() as u32;
        // Entry 0: 16x16
        ico.extend_from_slice(&[16, 16, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(small_png.len() as u32).to_le_bytes());
        ico.extend_from_slice(&off_small.to_le_bytes());
        // Entry 1: 64x64
        ico.extend_from_slice(&[64, 64, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(large_png.len() as u32).to_le_bytes());
        ico.extend_from_slice(&off_large.to_le_bytes());
        ico.extend_from_slice(&small_png);
        ico.extend_from_slice(&large_png);

        let (rgba, w, h) = decode_ico_best_rgba(&ico).expect("decode valid multi-entry ico");
        assert_eq!((w, h), (64, 64));
        assert_eq!(&rgba[..4], &[254, 44, 85, 255]);

        // Corrupt / truncated / non-ICO buffers must fail safely without panicking
        assert!(decode_ico_best_rgba(&[]).is_none());
        assert!(decode_ico_best_rgba(&[0, 0, 2, 0, 1, 0]).is_none());
        assert!(decode_ico_best_rgba(&ico[..18]).is_none());
    }

    #[test]
    fn decode_avatar_bytes_handles_png_jpeg_webp_and_center_crops_to_64x64() {
        let rect_img = RgbaImage::from_pixel(120, 80, Rgba([40, 200, 120, 255]));
        let mut png_buf = std::io::Cursor::new(Vec::new());
        rect_img
            .write_to(&mut png_buf, image::ImageFormat::Png)
            .expect("encode png");
        let decoded_png =
            decode_avatar_bytes_to_color_image(png_buf.get_ref()).expect("decode png avatar");
        assert_eq!(decoded_png.size, [64, 64]);

        let mut webp_buf = std::io::Cursor::new(Vec::new());
        rect_img
            .write_to(&mut webp_buf, image::ImageFormat::WebP)
            .expect("encode webp");
        let decoded_webp =
            decode_avatar_bytes_to_color_image(webp_buf.get_ref()).expect("decode webp avatar");
        assert_eq!(decoded_webp.size, [64, 64]);
        assert!(decode_avatar_bytes_to_color_image(b"not-an-image").is_none());
    }

    #[test]
    fn rects_overlap_meaningfully_separates_dual_monitors_and_detects_covering_windows() {
        // Minecraft on Monitor 1 (0, 31, 1920, 1040) vs Studio on Monitor 2 (-1920, 72, 0, 1152)
        assert!(!rects_overlap_meaningfully(
            (0, 31, 1920, 1040),
            (-1920, 72, 0, 1152)
        ));
        // Tiny 2px border shadow bleed does not count as occlusion
        assert!(!rects_overlap_meaningfully(
            (0, 31, 1920, 1040),
            (-100, 31, 4, 1040)
        ));
        // Real overlapping browser window on top of Monitor 1 triggers PrintWindow fallback
        assert!(rects_overlap_meaningfully(
            (0, 31, 1920, 1040),
            (100, 100, 900, 700)
        ));
    }

    #[test]
    fn preview_frame_fingerprint_is_deterministic_and_detects_pixel_changes() {
        let mut a = ColorImage::new([320, 180], Color32::from_rgb(12, 34, 56));
        let b = a.clone();
        assert_eq!(preview_frame_fingerprint(&a), preview_frame_fingerprint(&b));
        a.pixels[1] = Color32::from_rgb(200, 100, 50);
        assert_ne!(preview_frame_fingerprint(&a), preview_frame_fingerprint(&b));
        let c = ColorImage::new([320, 181], Color32::from_rgb(12, 34, 56));
        assert_ne!(preview_frame_fingerprint(&b), preview_frame_fingerprint(&c));
    }

    #[test]
    fn loads_the_bundled_app_brand_icon() {
        let project_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let icon = load_app_brand_icon(&project_root).expect("load app brand icon");
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }
}
