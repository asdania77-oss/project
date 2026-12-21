# Server Sisi (sepaket installer, auto-start)

Server ini **tertanam di dalam `tiktok-rust-lite.exe`**, jadi otomatis ikut
terinstall bersama setup aplikasi — tidak ada file server terpisah yang
harus dipasang manual. Begitu aplikasi dibuka, server langsung jalan
sendiri di **127.0.0.1:8767** (localhost saja, tidak terbuka ke jaringan).

Tujuannya: chat/event live yang masuk ter-push ke sisi (Muse) **seketika**,
tanpa delay dan tanpa sisi harus disuruh membaca. Sisi sendiri yang
membaca dan merespons — tidak ada template balasan dan tidak ada API AI
terpisah. Batas jujurnya: server lokal ini adalah jalur push langsung
aplikasi → sisi; server tidak bisa sendirian memanggil Muse AI, klien
sisi yang connect ke sini.

## Endpoint

| Endpoint | Isi |
|---|---|
| `GET /health` | Status server (tanpa token) |
| `GET /status` | Counter live terakhir (viewer/likes/diamonds/follow/share) + info server |
| `GET /events` | **Server-Sent Events**: replay 500 event terakhir, lalu push event baru seketika |
| `GET /events.json?since=<seq>` | Event ter-buffer sebagai JSON (seq > since) |

Event yang di-push: `chat`, `join`, `gift`, `like`, `share`, `follow`,
`subscribe`. Setiap event punya nomor
urut `seq`, `ts_ms`, `kind`, `name`, `display_id`, `text`, `gift_name`,
`count`, `diamonds`.

## Cara sisi connect

Token lokal dibuat otomatis saat server pertama jalan dan disimpan di:

```
%USERPROFILE%\Downloads\WuwuHost\server-token.txt
```

Connect SSE (replay dulu, lalu live push):

```
curl -N -H "X-Sisi-Token: <isi server-token.txt>" http://127.0.0.1:8767/events
```

Reconnect tanpa kehilangan komentar: simpan `seq` terakhir, lalu
`GET /events?since=<seq-terakhir>` — server me-replay semua event setelah
seq itu sebelum melanjutkan push live.

Jalur lama tetap jalan sebagai cadangan: `events.jsonl` +
UDP push 127.0.0.1:8766 + `live-status.json` di folder WuwuHost.

## Pengaman anti-suspend

Supaya akun/gift tidak cepat kena suspend, ritme aksi otomatis dijaga
manusiawi (default aman, terlihat di panel Server Sisi dan perintah
`status` sisi):

- Fitur guest request **dihapus** (perintah host 2026-12-22): tidak ada
  panel/auto-accept guest; room dibuat tanpa slot guest/RTC, event
  linkmic dari server diabaikan. Semua chat langsung ke server lokal ini.
- Terima kasih gift: sekali per pengirim per gift per 3 detik (combo
  tidak memicu spam terima kasih).
- Aksi keluar (start/stop live, ganti judul): maks
  20/menit, jeda minimum 400ms antar aksi.
- Reconnect/polling bridge: backoff eksponensial + jitter (1s→30s),
  polling fallback dibatasi 1–5 detik (≤60 request/menit) menghormati
  interval dari server TikTok; WebSocket push tetap jalur utama yang instan.
- Server membalas 403/429: permintaan keluar **dijeda** 2 menit
  (naik eksponensial sampai 15 menit), bukan retry membabi buta.

Komentar masuk **tidak pernah diperlambat** oleh pengaman ini — pengaman
hanya mengatur aksi keluar. Dan jujur saja: pengaman mengurangi risiko
terdeteksi spam/abuse, tapi tidak bisa menjamin TikTok tidak akan
mensuspend akun; keputusan itu tetap di TikTok.
