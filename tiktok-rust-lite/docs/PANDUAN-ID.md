# Panduan TikTok LIVE Studio Lite

[Unduh versi terbaru](https://github.com/hayzeedsukacuking/tiktok-studio-lite/releases/latest) · [Perubahan di source publik](../CHANGELOG.md#unreleased) · [English guide](USER_GUIDE.md)

Studio Lite berjalan di Windows 10 dan 11 64-bit. Aplikasi ini dikembangkan secara independen. TikTok menentukan akses LIVE untuk setiap akun.

## Mulai siaran

1. Unduh installer dari GitHub Releases. Tutup Studio Lite jika masih berjalan, lalu jalankan installer. Tunggu sampai pemasangan engine selesai.
2. Masuk ke akun TikTok dan pilih **Landscape** atau **Portrait** di panel **Scenes**.
3. Klik **+** di **Sources**. Pilih **Game Capture** untuk game atau **Window Capture** untuk satu jendela. Untuk menampilkan layar HP, pasang **Mobile Casting** lewat **Tools > Extension Hub**.
4. Periksa volume game dan mikrofon di **Audio Mixer**. Rekam sebentar untuk mengecek suara dan posisi overlay.
5. Buka **Manage Broadcast**, isi judul dan kategori, lalu klik **Start Streaming**.

Di Studio Mode, penonton melihat **Program**. Klik **Transition** saat susunan di **Preview** sudah siap ditayangkan.

## Yang bisa dicoba dari source terbaru

Installer v1.6.4 tetap tersedia di Releases. Fitur berikut ada di cabang `main`.

- **Ganti akun** lewat **Account** saat siaran dan rekaman berhenti. Lite menyimpan hingga 12 profil login. Semua akun menggunakan scene dan pengaturan yang sama.
- **Tandai highlight** dengan **Ctrl+H** setelah dua menit LIVE jika TikTok mengizinkannya. Ubah tombolnya di **Settings > Hotkeys**.
- **Atur tampilan chat dan alert** dengan preset Comic Pop, Royal Gold, atau Signal HUD.
- **Request tamu (guest/co-host)**: panel **Guest Requests (Tamu)** di Live Feed mengantrekan penonton yang minta naik lewat chat ("request tamu", "minta naik", "co-host") dengan status Pending/Accepted/Rejected dan tombol Accept/Reject. Ini antrean lokal saja — source publik ini belum punya API guest/co-host MediaSDK/bridge (Multi-Guest hanya ada di installer beta tertutup), jadi Accept belum menaikkan tamu ke layar.
- **Periksa kendala** lewat **Help > Open Error Log**. Untuk laporan setelah restart, buka **Help > Open Log Folder** dan pilih log sebelum aplikasi dibuka ulang.

## Sebelum melaporkan masalah

Catat jam kejadian, versi aplikasi, encoder, resolusi, dan FPS. Kalau tampilan membesar atau macet, cek juga dari HP penonton. Jelaskan apakah masalah muncul di preview, hasil siaran, atau keduanya. Hapus data pribadi dan informasi login sebelum membagikan potongan log.
