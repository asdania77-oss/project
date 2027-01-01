# Overlay Plugin Endpoints — Integration Spec (v1.6.12, worker B → worker A)

## Temuan arsitektur (bukti)

- Server `127.0.0.1:8767` **bukan** di `bridge/`; implementasinya Rust di
  `crates/studio-app/src/sisi_server.rs` (bind di `serve()`, start dari
  `main.rs:51` `sisi_server::start()`). Bridge tidak punya HTTP server
  publik (hanya server ephemeral kamera di `browser_source.js`).
- Karena port dipegang exe Rust dan kepemilikan file worker B hanya
  `bridge/` + `plugins/`, route overlay **wajib di-port ke
  `sisi_server.rs`** oleh pemilik `crates/`. Implementasi referensi lengkap
  + teruji lokal: `bridge/app/overlay_server.js` (jalankan
  `node bridge/app/overlay_server.js --port 18767 --extensions-dir <dir>`).
  Dokumen ini = kontrak persisnya; perilaku Rust harus sama.
- Pack terpasang Extension Hub: `<userdata>/extensions/<id>/`, registry
  `<userdata>/extensions/installed.json`
  (`crates/studio-core/src/extensions.rs`). `userdata` =
  `TTL_USERDATA_DIR` bila terisi, else `<project_root>/.userdata`
  (`session_import::resolve_userdata_dir`). `main.rs` sudah punya
  `project_root`; `sisi_server::start()` perlu menerima `userdata`
  (atau extensions dir) sebagai parameter baru.
- Bentuk event live yang sudah ada (dari `wuwu_emit_event`,
  `obs_model/live_feed.rs`), diteruskan apa adanya ke overlay:
  `{seq, ts, ts_ms, kind: chat|join|gift|like|share|follow|subscribe, id,
  user_id, name, display_id, text, gift_name, count, diamonds}`.
  Tidak ada field gambar gift saat ini; plugin sudah siap memakai
  `gift_image`/`image_url` (https) bila nanti ditambahkan.
- Format zip yang diterima installer: `extension.json` di root zip
  (folder tunggal pembungkus juga di-unwrap), file native/script Windows
  ditolak, `.js` boleh (`extensions.rs`). Paket contoh:
  `plugins/dwda-overlay-pack.zip`, katalog: `plugins/catalog.json`.

## Route yang harus ditambah di sisi_server.rs

Semua di bawah `/overlay/`, localhost saja (bind yang sudah ada),
**tanpa token sisi** — token tidak dibaca, tidak diminta, tidak bocor.
Route lama (`/health`, `/status`, `/events`, `/events.json`) dan perilaku
`/events` utama **tidak berubah** (auth + kuota `MAX_CLIENTS = 4` tetap).

1. `GET /overlay/<plugin-id>/<path...>` — file statis pack terpasang dari
   `<userdata>/extensions/<plugin-id>/`.
   - `plugin-id` harus kanonis: `^[a-z0-9][a-z0-9_-]{0,63}$`, bukan
     `installed`, bukan `_frame` (aturan sama `sanitize_extension_id`,
     tapi tolak, jangan rewrite diam-diam). Selain itu 404.
   - Path kosong / berakhir `/` → `index.html`.
   - Anti-traversal: percent-decode dulu, tolak NUL, backslash, path
     absolut, segmen `..`, segmen berawalan `.` (dotfile) → 403.
     Setelah join, canonicalize dan pastikan hasil di dalam folder pack
     (symlink-safe) → selain itu 403. Tidak ada → 404.
   - Content-Type benar per ekstensi (html/css/js/json/png/jpg/gif/webp/
     svg/ico/mp3/wav/ogg/woff/woff2/ttf/txt; lain
     `application/octet-stream`), `Cache-Control: no-store`,
     `X-Content-Type-Options: nosniff`, CSP di bawah.
2. `GET /overlay/<plugin-id>/events` — SSE same-origin khusus overlay.
   - Tanpa token. Kuota koneksi **terpisah**: maks 8 klien overlay;
     penuh → 503 JSON. Klien lambat/mati dibuang (pola `publish_event`).
   - `publish_event()` yang sudah ada juga fan-out ke klien overlay
     (event yang sama, termasuk `seq`). Tanpa replay ring buffer:
     overlay yang baru dimuat tidak boleh memutar ulang alert gift lama.
   - Header SSE sama seperti `/events` + ping komentar tiap 15 detik.
3. `GET /overlay/_frame/<style-id>` — halaman frame full-canvas
   transparan tengah (HTML persis dari `frameHtml()` di
   `overlay_server.js`; boleh di-embed sebagai template string).
   Style: `neon, gold, pink, minimal, gaming, floral` (portrait) dan
   `neon-wide, gold-wide, pink-wide, minimal-wide, gaming-wide,
   floral-wide` (landscape). Selain itu 404 + daftar style.
   Frame memakai `100vw/100vh` + satuan `vmin`, hanya border + ornamen
   sudut, tengah transparan, `pointer-events:none`.
4. `POST /overlay/test` — tombol Test: body JSON maks 4 KB
   `{kind?, name?, text?, gift_name?, count?, diamonds?}`; `kind` hanya
   `gift|follow|share|chat|like|join` (default `gift`), string dipotong
   (name/gift 64, text 200), angka di-clamp. Event hasil ditambah
   `simulated:true`, `user_id:"simulated"`, dan **hanya** dikirim ke
   klien overlay — tidak masuk ring buffer, `/events`, `events.jsonl`,
   atau file mana pun. Respons `{ok:true, simulated:true, delivered_to:n}`.
   Method selain POST → 405. Route overlay lain selain GET → 405.

CSP untuk halaman overlay + frame (plugin pihak ketiga tetap same-origin):

```
default-src 'self'; script-src 'self' 'unsafe-inline';
style-src 'self' 'unsafe-inline'; img-src 'self' data: https:;
media-src 'self' data:; font-src 'self' data:; connect-src 'self';
form-action 'none'; base-uri 'none'; frame-ancestors 'self'
```

## Keamanan — batas apa adanya

- Plugin hanya HTML/CSS/JS di browser source; tidak ada akses Node,
  filesystem, atau token. `/events` + `/status` tetap butuh token → dari
  halaman overlay hasilnya 401. `/health` memang publik sejak awal dan
  hanya berisi info server (tanpa token).
- `POST /overlay/test` tanpa auth, tapi localhost-only, hanya menyuntik
  event berlabel `simulated:true` ke kanal overlay. Proses/halaman lokal
  lain bisa memicunya; dampaknya sebatas alert simulasi tampil. Ini
  disengaja untuk tombol Test; label SIMULASI tampil di plugin contoh.
- CSP di atas memblokir fetch/XHR/WebSocket keluar origin dan form post
  keluar; gambar https diizinkan (gambar gift). Script inline diizinkan
  demi kompatibilitas pack pihak ketiga.
- Tidak ada polling di mana pun: SSE push saja. Tidak ada
  content_guard/guest request baru. Encoder tidak disentuh.

## Yang masih dibutuhkan dari worker A

1. Port 4 route di atas ke `sisi_server.rs` + fan-out di `publish_event`
   + parameter userdata ke `sisi_server::start()` dari `main.rs`.
2. Extension Hub: tombol unduh katalog (`plugins/catalog.json`, verifikasi
   sha256 sebelum install lewat jalur `install_extension_from_url` yang
   sudah ada / varian bytes), lalu plugin terpasang `kind:"overlay"`
   muncul sebagai pilihan Source (browser source ke
   `http://127.0.0.1:8767/overlay/<id>/<entry>` dengan width/height dari
   `extension.json`, plus pilihan frame `…/overlay/_frame/<style-id>`).
3. Uji di exe hasil compile + laptop Dudu (belum terbukti dari sisi B).
