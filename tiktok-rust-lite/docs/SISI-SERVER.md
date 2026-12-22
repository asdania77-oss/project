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
| `GET /events` | **Server-Sent Events**: replay 128 event terakhir, lalu push event baru seketika |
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

