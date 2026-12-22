use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[path = "../windows_version.rs"]
#[allow(dead_code)]
mod windows_version;

fn main() {
    println!("cargo:rerun-if-changed=../windows_version.rs");
    println!("cargo:rerun-if-changed=../../assets/tiktok-rust-lite.ico");
    println!("cargo:rerun-if-changed=../../assets/tiktok-rust-lite-logo.png");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let icon = Path::new("../../assets/tiktok-rust-lite.ico");
    windows_version::embed_with_icon("TikTok Rust Lite Setup", Some(icon));
    println!("cargo:rerun-if-env-changed=TTL_INSTALLER_PAYLOAD");
    let fallback = out_dir.join("empty_payload.bin");

    let resolved = env::var("TTL_INSTALLER_PAYLOAD")
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.is_file());

    let payload_path = if let Some(p) = resolved {
        println!("cargo:rerun-if-changed={}", p.display());
        p
    } else {
        // A release setup with an empty payload only fails on the user's
        // machine; refuse to build it. Dev/test builds keep the fallback.
        if env::var("PROFILE").as_deref() == Ok("release")
            && env::var_os("TTL_ALLOW_EMPTY_PAYLOAD").is_none()
        {
            panic!(
                "TTL_INSTALLER_PAYLOAD is missing or not a file; refusing to build an empty release installer (set TTL_ALLOW_EMPTY_PAYLOAD=1 only for dev)"
            );
        }
        // Minimal valid raw-deflate empty TTLB payload (magic "TTLB" + 0 files) for dev/test builds
        let empty_raw = b"TTLB\x00\x00\x00\x00";
        // Stored deflate block: BFINAL=1, BTYPE=00 (0x01), LEN=8, NLEN=~8, then 8 raw bytes
        let mut stored = vec![0x01, 0x08, 0x00, 0xF7, 0xFF];
        stored.extend_from_slice(empty_raw);
        fs::write(&fallback, &stored).expect("write fallback payload");
        fallback
    };

    println!(
        "cargo:rustc-env=TTL_EMBEDDED_PAYLOAD={}",
        payload_path.display()
    );
}
