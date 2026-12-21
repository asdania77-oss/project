# Paket SDK TikTok di TikTok Rust Lite

Inventaris SDK/fitur resmi TikTok yang relevan untuk aplikasi desktop
live ini, statusnya di paket compile + installer, dan batas lisensinya.
Manifest mesin: `sdk/sdk-manifest.json` (ikut terinstall, diverifikasi
kelengkapannya saat build installer).

## Tertanam / terinstall bersama aplikasi

| SDK / fitur resmi | Status | Bukti |
|---|---|---|
| TikTok LIVE engine + MediaSDK (capture, encode, canvas, efek) | Terinstall bersama setup: installer mengunduh engine dari sumber resmi TikTok saat install lalu memverifikasi Authenticode-nya. Binary proprietary TikTok/ByteDance TIDAK dibundel/diredistribusi di dalam installer ini (lisensi tidak mengizinkan; lihat NOTICE). Hasil akhir di laptop sama: engine lengkap di `.runtime`. | `crates/studio-installer`, `crates/studio-core/src/engine_updater/`, panel "Install TikTok LIVE engine" |
| Boost Card (webcast boost) | Fitur tertanam: daftar kartu, pakai kartu (consume), ack, boosted users, UI tombol Boost + modal, perintah sisi `boost_status` / `open_boost_cards`. Memakai API webcast resmi yang sama dengan TikTok LIVE Studio dengan akun host yang login. | `bridge/app/rpc/boost.js`, `bridge/app/protocol/boost_feed.js`, UI Boost di dock |
| Webcast IM push (chat/gift/like/share/follow) | Tertanam: WebSocket push real-time murni, tanpa polling. | `bridge/app/runtime/live_im.js` |
| Login akun TikTok (QR / sesi LIVE Studio) | Tertanam: login QR + sesi akun seperti LIVE Studio. Ini bukan Login Kit developer. | `bridge/app/rpc/auth.js` |

## Butuh akses developer TikTok / tidak ada versi desktop

| SDK resmi | Status |
|---|---|
| Login Kit, Share Kit, Display API, Content Posting API (TikTok for Developers / Open SDK) | SDK resmi-nya untuk mobile (iOS/Android) dan web OAuth; tidak ada SDK desktop Windows untuk aplikasi live. Memakainya butuh aplikasi terdaftar + persetujuan TikTok for Developers, dan tidak memberi izin live streaming. Tidak ditanam karena tidak ada paket desktop yang sah untuk dibundel. |
| LIVE guest/co-host (linkmic) API | Tidak tersedia di source publik; fitur guest request dihapus atas perintah host. |
| SDK binary MediaSDK untuk redistribusi | Tidak ada lisensi redistribusi publik; jalur sahnya unduh saat install dari sumber resmi + verifikasi tanda tangan, seperti yang installer lakukan. |

## Verifikasi paket

Build installer gagal bila file wajib hilang, termasuk
`docs/TIKTOK-SDK.md` dan `sdk/sdk-manifest.json`, dan menolak payload
berisi binary proprietary (.dll/.node/.asar/.pak, exe selain aplikasi
ini). Engine resmi diverifikasi Authenticode setelah diunduh installer.
