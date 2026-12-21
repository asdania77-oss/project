#[path = "../windows_version.rs"]
mod windows_version;

fn main() {
    println!("cargo:rerun-if-changed=../windows_version.rs");
    println!("cargo:rerun-if-changed=../../assets/tiktok-rust-lite.ico");
    windows_version::embed_with_icon(
        "TikTok Rust Lite",
        Some(std::path::Path::new("../../assets/tiktok-rust-lite.ico")),
    );
}
