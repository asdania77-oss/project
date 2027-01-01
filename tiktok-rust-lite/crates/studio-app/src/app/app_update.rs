use super::*;

use std::sync::mpsc::{Receiver, channel};
use studio_core::app_update::AppUpdateInfo;

enum AppUpdateEvent {
    Checked(Result<Option<AppUpdateInfo>, String>),
    Progress(u64),
    Downloaded(Result<std::path::PathBuf, String>),
}

#[derive(Default)]
pub(super) struct AppUpdateState {
    pub open: bool,
    checking: bool,
    downloading: bool,
    downloaded_bytes: u64,
    available: Option<AppUpdateInfo>,
    message: String,
    error: String,
    rx: Option<Receiver<AppUpdateEvent>>,
    cancel: Arc<AtomicBool>,
}

impl StudioLiteApp {
    pub(super) fn open_app_update(&mut self, ctx: &egui::Context) {
        self.app_update.open = true;
        if !self.app_update.checking && !self.app_update.downloading {
            self.start_app_update_check(ctx);
        }
    }

    fn start_app_update_check(&mut self, ctx: &egui::Context) {
        self.app_update.checking = true;
        self.app_update.error.clear();
        self.app_update.message = "Mengecek update terbaru...".into();
        self.app_update.cancel.store(false, Ordering::SeqCst);
        let (tx, rx) = channel();
        self.app_update.rx = Some(rx);
        let cancel = Arc::clone(&self.app_update.cancel);
        let egui_ctx = ctx.clone();
        thread::spawn(move || {
            let result =
                studio_core::app_update::check_app_update(env!("CARGO_PKG_VERSION"), &cancel);
            let _ = tx.send(AppUpdateEvent::Checked(result));
            egui_ctx.request_repaint();
        });
    }

    fn start_app_update_download(&mut self, ctx: &egui::Context) {
        let Some(info) = self.app_update.available.clone() else {
            return;
        };
        self.app_update.downloading = true;
        self.app_update.downloaded_bytes = 0;
        self.app_update.error.clear();
        self.app_update.message = format!("Mengunduh update v{}...", info.version);
        self.app_update.cancel.store(false, Ordering::SeqCst);
        let (tx, rx) = channel();
        self.app_update.rx = Some(rx);
        let cancel = Arc::clone(&self.app_update.cancel);
        let egui_ctx = ctx.clone();
        thread::spawn(move || {
            let dir = std::env::temp_dir().join("dwda-app-update");
            let tx_progress = tx.clone();
            let ctx_progress = egui_ctx.clone();
            let result = studio_core::app_update::download_app_update_installer(
                &info,
                &dir,
                &cancel,
                move |downloaded, _| {
                    let _ = tx_progress.send(AppUpdateEvent::Progress(downloaded));
                    ctx_progress.request_repaint();
                },
            );
            let _ = tx.send(AppUpdateEvent::Downloaded(result));
            egui_ctx.request_repaint();
        });
    }

    fn poll_app_update(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.app_update.rx else {
            return;
        };
        while let Ok(event) = rx.try_recv() {
            match event {
                AppUpdateEvent::Checked(Ok(Some(info))) => {
                    self.app_update.checking = false;
                    self.app_update.message =
                        format!("Update v{} tersedia.", info.version);
                    self.app_update.available = Some(info);
                }
                AppUpdateEvent::Checked(Ok(None)) => {
                    self.app_update.checking = false;
                    self.app_update.available = None;
                    self.app_update.message = format!(
                        "Sudah versi terbaru (v{}).",
                        env!("CARGO_PKG_VERSION")
                    );
                }
                AppUpdateEvent::Checked(Err(err)) => {
                    self.app_update.checking = false;
                    self.app_update.error = err;
                    self.app_update.message.clear();
                }
                AppUpdateEvent::Progress(bytes) => {
                    self.app_update.downloaded_bytes = bytes;
                }
                AppUpdateEvent::Downloaded(Ok(installer)) => {
                    self.app_update.downloading = false;
                    // The installer runs itself (--update-auto: no clicks,
                    // relaunches the app when done); this copy must close
                    // so its files can be replaced.
                    match std::process::Command::new(&installer)
                        .arg("--update-auto")
                        .spawn()
                    {
                        Ok(_) => {
                            self.app_update.message =
                                "Update terunduh. Aplikasi ditutup, update dipasang otomatis..."
                                    .into();
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        Err(err) => {
                            self.app_update.error =
                                format!("Installer update gagal dijalankan: {err}");
                            self.app_update.message.clear();
                        }
                    }
                }
                AppUpdateEvent::Downloaded(Err(err)) => {
                    self.app_update.downloading = false;
                    self.app_update.error = err;
                    self.app_update.message.clear();
                }
            }
        }
    }

    pub(super) fn ui_app_update(&mut self, ctx: &egui::Context) {
        self.poll_app_update(ctx);
        if !self.app_update.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Update Aplikasi")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!(
                        "TikTok Rust Lite v{}",
                        env!("CARGO_PKG_VERSION")
                    ))
                    .strong()
                    .size(15.0),
                );
                ui.add_space(6.0);
                if !self.app_update.message.is_empty() {
                    ui.label(&self.app_update.message);
                }
                if let Some(info) = &self.app_update.available {
                    if !info.notes.is_empty() {
                        ui.add_space(4.0);
                        ui.label(RichText::new(&info.notes).size(12.0));
                    }
                }
                if self.app_update.downloading {
                    ui.add_space(6.0);
                    ui.label(format!(
                        "Terunduh {:.1} MB...",
                        self.app_update.downloaded_bytes as f64 / (1024.0 * 1024.0)
                    ));
                    ui.spinner();
                } else if self.app_update.checking {
                    ui.spinner();
                }
                if !self.app_update.error.is_empty() {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(&self.app_update.error)
                            .color(Color32::from_rgb(248, 113, 113)),
                    );
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let busy = self.app_update.checking || self.app_update.downloading;
                    if self.app_update.available.is_some() {
                        let blocked = self.is_live || self.is_recording;
                        if ui
                            .add_enabled(
                                !busy && !blocked,
                                egui::Button::new("⬇ Download & Install Update"),
                            )
                            .clicked()
                        {
                            self.start_app_update_download(ctx);
                        }
                        if blocked {
                            ui.label("Akhiri live/recording dulu untuk update.");
                        }
                    }
                    if ui
                        .add_enabled(!busy, egui::Button::new("🔄 Cek Update Lagi"))
                        .clicked()
                    {
                        self.start_app_update_check(ctx);
                    }
                    if busy && ui.button("Batal").clicked() {
                        self.app_update.cancel.store(true, Ordering::SeqCst);
                    }
                });
            });
        self.app_update.open &= open;
    }
}
