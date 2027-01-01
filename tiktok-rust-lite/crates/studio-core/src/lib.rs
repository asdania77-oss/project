pub mod algorithm;
pub mod app_update;
pub mod authenticode;
pub mod bridge_client;
pub mod diagnostic_log;
pub mod engine_updater;
pub mod extensions;
pub mod runtime_guard;
pub mod session_import;
pub mod win32_util;
pub mod zip_extract;

pub use bridge_client::SUPPORTED_RUNTIME_VERSIONS;

#[used]
pub static PIPE_TAG_IV: [u64; 4] = [
    0xa34b_f4dc_c003_b326,
    0x320f_e56c_5c00_eefe,
    0x102b_e17a_cb4e_f9e6,
    0xbffa_73e7_c9b5_2a87,
];

pub fn pipe_tag_seed_bytes() -> [u8; 32] {
    let iv = std::hint::black_box(&PIPE_TAG_IV);
    let mut out = [0u8; 32];
    for (slot, &word) in out.chunks_exact_mut(8).zip(iv.iter()) {
        slot.copy_from_slice(&word.to_le_bytes());
    }
    out
}

pub fn mix_pipe_tag(domain: u64, payload: &[u8]) -> u64 {
    let iv = std::hint::black_box(&PIPE_TAG_IV);
    let mut s0 = iv[0] ^ domain;
    let mut s1 = iv[1] ^ (payload.len() as u64);
    let mut s2 = iv[2];
    let mut s3 = iv[3];
    for (idx, &byte) in payload.iter().enumerate() {
        let lane = (byte as u64).wrapping_add((idx as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        match idx & 3 {
            0 => s0 = s0.rotate_left(13).wrapping_add(lane) ^ s2,
            1 => s1 = s1.rotate_left(17).wrapping_add(lane) ^ s3,
            2 => s2 = s2.rotate_left(29).wrapping_add(lane) ^ s0,
            _ => s3 = s3.rotate_left(31).wrapping_add(lane) ^ s1,
        }
    }
    (s0 ^ s1.rotate_left(7)).wrapping_add(s2 ^ s3.rotate_left(19)) ^ iv[0].wrapping_add(iv[3])
}

#[cfg(target_os = "windows")]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Prevents Windows from spawning a blank console window when a GUI executable
/// invokes console tools such as powershell, tasklist, or taskkill.
pub fn hide_console_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    let _ = std::hint::black_box(&PIPE_TAG_IV);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipe_tag_iv_seed_and_mixing_vectors_remain_stable() {
        let seed = pipe_tag_seed_bytes();
        assert_eq!(
            seed,
            [
                0x26, 0xb3, 0x03, 0xc0, 0xdc, 0xf4, 0x4b, 0xa3, 0xfe, 0xee, 0x00, 0x5c, 0x6c, 0xe5,
                0x0f, 0x32, 0xe6, 0xf9, 0x4e, 0xcb, 0x7a, 0xe1, 0x2b, 0x10, 0x87, 0x2a, 0xb5, 0xc9,
                0xe7, 0x73, 0xfa, 0xbf,
            ]
        );
        assert_eq!(mix_pipe_tag(0, b""), 0x5088_8702_d65f_0fd9);
        assert_eq!(mix_pipe_tag(1, b"ttl-rpc-v1"), 0x8f81_4107_f39f_a0a3);
        assert_ne!(
            mix_pipe_tag(1, b"ttl-rpc-v1"),
            mix_pipe_tag(2, b"ttl-rpc-v1")
        );
        assert_ne!(
            mix_pipe_tag(1, b"ttl-rpc-v1"),
            mix_pipe_tag(1, b"ttl-rpc-v2")
        );
    }
}
