use crate::brand_raster::render_tiktok_rust_lite_logo_rgba;
use eframe::egui::{Color32, ColorImage, IconData};

pub fn make_window_icon() -> IconData {
    let size = 64u32;
    IconData {
        rgba: render_tiktok_rust_lite_logo_rgba(size),
        width: size,
        height: size,
    }
}

pub fn make_header_logo_image(size: u32) -> ColorImage {
    let rgba = render_tiktok_rust_lite_logo_rgba(size);
    let pixels = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| Color32::from_rgba_unmultiplied(px[0], px[1], px[2], px[3]))
        .collect();
    ColorImage {
        size: [size as usize, size as usize],
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use crate::brand_raster::render_tiktok_rust_lite_logo_rgba;

    #[test]
    fn setup_logo_preserves_transparency_at_multiple_sizes() {
        let size = 256usize;
        let rgba = render_tiktok_rust_lite_logo_rgba(size as u32);
        assert_eq!(rgba.len(), size * size * 4);
        assert_eq!(rgba[3], 0);
        assert_eq!(rgba[(size / 2 * size + size / 2) * 4 + 3], 255);
        let small = render_tiktok_rust_lite_logo_rgba(64);
        assert_eq!(small.len(), 64 * 64 * 4);
        assert_eq!(small[3], 0);
    }
}
