const LOGO_PNG: &[u8] = include_bytes!("../../../assets/tiktok-rust-lite-logo.png");

pub fn render_tiktok_rust_lite_logo_rgba(size: u32) -> Vec<u8> {
    let size = size.max(16);
    image::load_from_memory(LOGO_PNG)
        .expect("embedded TikTok Rust Lite logo is a valid image")
        .resize_exact(size, size, image::imageops::FilterType::Lanczos3)
        .to_rgba8()
        .into_raw()
}
