# Pengaman Konten — Reproduced Content

Pada 2026-12-22 host kena popup TikTok:

> "Gifting suspended and LIVE visibility restricted — Gifts are suspended
> and your LIVE is restricted in recommendations and search results for
> 10 minutes due to reproduced content, such as pre-recorded or copied
> content."

## Kenapa bisa kena

Ini deteksi **konten** TikTok, bukan soal kecepatan chat/gift. Live
terlihat seperti rekaman atau salinan bila misalnya:

- scene/avatar statis lama atau bergerak monoton dengan loop pendek;
- ada video rekaman (source Media) yang di-loop tampil di scene;
- tidak terlihat interaksi real-time (komentar tidak dibaca/direspons);
- host tidak terlihat, mic mati, tidak ada tanda siaran langsung.

Pengaman anti-suspend aksi keluar (cap/jeda) **tidak** mencegah deteksi
ini. Satu-satunya pertahanan yang sah adalah live yang benar-benar live
dan terlihat live. Aplikasi ini tidak membuat animasi pura-pura untuk
mengelabui deteksi, dan tidak ada jaminan bebas suspend — keputusan
tetap di TikTok.

## Yang dilakukan aplikasi (panel Pengaman Konten)

Panel ada di Live Feed, di bawah "Server Sisi + Pengaman Anti-Suspend":

1. **Deteksi statis/loop** — hash sampel frame program dicek 1x/detik
   (ringan; pita bawah tempat overlay interaksi dikecualikan supaya
   overlay tidak menutupi scene statis). Default peringatan: statis
   **30 detik**, kritis **90 detik** (bisa diatur di panel). Pola hash
   yang berulang persis 3 siklus (periode 2–20 detik) ditandai LOOP.
   Peringatan muncul di panel + banner aplikasi + event `content_guard`
   ke server sisi (127.0.0.1:8767) supaya host langsung bereaksi:
   bergerak, respons komen, atau ganti scene.
2. **Overlay interaksi asli** — tombol "Tambah overlay interaksi asli"
   menambah text source berisi durasi live + komentar/gift terbaru yang
   sungguhan masuk. Datanya asli, bukan animasi; teks hanya berubah saat
   ada interaksi baru atau menit berganti.
3. **Checklist sebelum Go LIVE** — gerakan scene, avatar/kamera tampil,
   mic aktif, tidak ada Media loop tampil, target gift goal wajar
   (≤10.000 koin), overlay interaksi ada. Item ⚠ sebaiknya dibereskan
   sebelum live.
4. **Catatan restriction** — notice suspend/restriction dari TikTok
   dicatat (judul, durasi terparse, penyebab reproduced atau bukan),
   ditampilkan di panel setelah dialog ditutup, dan diteruskan sebagai
   event `restriction` ke server sisi. Tombol Appeal/Troubleshoot tetap
   membuka jalur resmi TikTok.

## Avatar/host

Avatar live (browser source pendamping) harus bergerak hidup dan
bervariasi: napas, kedip, gerak kepala/badan halus yang tidak berulang
dengan loop pendek monoton; bibir sinkron hanya saat host bicara, diam
wajar saat tidak bicara. Avatar yang dikunci pengguna tidak diganti oleh
pengaman ini — yang dijaga adalah gerakannya, bukan tampilannya.

## Kalau kena lagi

1. Baca durasi di popup (mis. 10 menit) dan tunggu sampai selesai;
   jangan langsung live ulang dengan scene yang sama.
2. Perbaiki penyebabnya: matikan loop media, pastikan avatar bergerak
   bervariasi, baca/respons komentar real-time, mic aktif.
3. Bila merasa keliru, gunakan **Appeal** resmi dengan konteks yang
   jujur (host interaktif membaca komentar secara langsung). Hanya
   TikTok yang bisa mencabut restriction.
