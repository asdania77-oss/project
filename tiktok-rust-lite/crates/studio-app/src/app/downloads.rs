use super::*;

const PACK: &str = "addons/viewer-wishes.json";

#[derive(Default)]
pub(super) struct ExtensionHub {
    pub(super) accounts: accounts::Accounts,
    pub open: bool,
    pub wishes_active: bool,
    pub wishes_pending: bool,
    pub mobile_pending: bool,
    pub camera_active: bool,
    pub camera_pending: bool,
    pub camera_busy: bool,
    pub wishes_busy: bool,
    pub message: String,
    pub restart: bool,
    cancel: Arc<AtomicBool>,
}

impl ExtensionHub {
    pub fn load(userdata: &Path, open: bool) -> Self {
        let mut hub = Self {
            accounts: accounts::Accounts::load(userdata),
            open,
            ..Default::default()
        };
        match wishes::load_package(&userdata.join(PACK)) {
            Ok(active) => hub.wishes_active = active,
            Err(err) => hub.message = err,
        }
        hub
    }
}

fn addon_card(
    ui: &mut egui::Ui,
    title: &str,
    summary: &str,
    active: bool,
    pending: bool,
    controls: impl FnOnce(&mut egui::Ui),
) {
    egui::Frame::new()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_CONTROL))
        .corner_radius(7)
        .inner_margin(14)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).strong().size(15.0).color(TEXT_PRIMARY));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (state, color) = if active {
                        ("Installed", STATE_EMERALD)
                    } else if pending {
                        ("Restart required", STATE_AMBER)
                    } else {
                        ("Not installed", TEXT_SECONDARY)
                    };
                    ui.label(RichText::new(state).color(color).size(12.0));
                });
            });
            ui.add_space(2.0);
            ui.label(RichText::new(summary).size(12.0).color(TEXT_SECONDARY));
            if !pending {
                ui.add_space(5.0);
                controls(ui);
            }
        });
    ui.add_space(7.0);
}

impl StudioLiteApp {
    pub(super) fn source_available(&self, kind: LayerKind) -> bool {
        match kind {
            LayerKind::ViewerWishes => self.hub.wishes_active,
            LayerKind::MobileCast => self.mobile_cast_installed,
            LayerKind::Camera => self.hub.camera_active,
            _ => true,
        }
    }

    pub(in crate::app) fn profile_uses_camera(&self) -> bool {
        profile_has_camera_layer(&self.profile)
    }

    // Keep saved scene entries intact even when their optional pack is missing.
    pub(super) fn available_layers(&self, idx: usize) -> Vec<ObsLayer> {
        let mut layers = flatten_scene_layers(&self.profile.scenes, idx);
        layers.retain(|layer| self.source_available(layer.kind));
        layers
    }

    fn start_wishes_download(&mut self, ctx: &egui::Context) {
        self.hub.wishes_busy = true;
        self.hub.message.clear();
        self.hub.cancel.store(false, Ordering::SeqCst);
        let cancel = self.hub.cancel.clone();
        let path = self.userdata_dir().join(PACK);
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let result = studio_core::engine_updater::download_wishes_catalog(&cancel)
                .and_then(|bytes| wishes::install_package(&path, &bytes, &cancel));
            let _ = tx.send(WorkerMsg::WishesInstalled(result));
            ctx.request_repaint();
        });
    }

    /// Download the optional Camera Support pack (DirectShow universal filter
    /// + libeffect, ~135 MB) from the same pinned TikTok CDN release as the
    /// engine. Without it camera sources cannot open at all, so adding a
    /// camera source starts this automatically instead of dead-ending here.
    pub(in crate::app) fn start_camera_download(&mut self) {
        if self.hub.camera_busy
            || self.engine_download_inflight
            || studio_core::engine_updater::is_camera_installed(&self.project_root)
        {
            return;
        }
        self.hub.camera_busy = true;
        self.hub.message.clear();
        self.hub.cancel.store(false, Ordering::SeqCst);
        let cancel = self.hub.cancel.clone();
        let root = self.project_root.clone();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        thread::spawn(move || {
            let progress_tx = tx.clone();
            let progress_ctx = ctx.clone();
            let result =
                studio_core::engine_updater::install_camera_support(&root, &cancel, |prog| {
                    let _ = progress_tx.send(WorkerMsg::CameraProgress(prog));
                    progress_ctx.request_repaint();
                });
            let _ = tx.send(WorkerMsg::CameraInstalled(result));
            ctx.request_repaint();
        });
    }

    pub(super) fn ui_extension_hub(&mut self, ctx: &egui::Context) {
        if !self.hub.open {
            return;
        }
        let mut open = true;
        let idle = !self.is_live
            && !self.is_recording
            && self.busy_label.is_none()
            && !self.engine_download_inflight;
        show_studio_modal(
            ctx,
            "extension_hub",
            "Extension Hub",
            Some(ObsIcon::CloudDownload),
            516.0,
            &mut open,
            |ui, _| {
                ui.label(RichText::new("Optional features").size(18.0).strong());
                ui.label(
                    RichText::new(
                        "Choose what to install. Restart TikTok Rust Lite to activate new features.",
                    )
                    .color(TEXT_SECONDARY)
                    .size(12.0),
                );
                ui.add_space(10.0);
                addon_card(
                    ui,
                    "Viewer Wishes",
                    "Gift catalog and interactive LIVE overlay. Images load only as needed.",
                    self.hub.wishes_active,
                    self.hub.wishes_pending,
                    |ui| {
                        if self.hub.wishes_busy {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Downloading catalog...");
                                if ui.button("Cancel").clicked() {
                                    self.hub.cancel.store(true, Ordering::SeqCst);
                                }
                            });
                        } else if self.hub.wishes_active {
                            if ui
                                .add_enabled(idle, egui::Button::new("Remove"))
                                .on_hover_text("Keep saved wishes in your scenes.")
                                .clicked()
                            {
                                match std::fs::remove_file(self.userdata_dir().join(PACK)) {
                                    Ok(()) => {
                                        self.hub.wishes_active = false;
                                        self.wish_session = WishSession::default();
                                        self.wish_editor = None;
                                        self.mark_scene_dirty();
                                    }
                                    Err(e) => self.hub.message = e.to_string(),
                                }
                            }
                        } else if ui
                            .add_enabled(
                                idle,
                                egui::Button::new("Download Viewer Wishes").fill(OBS_BLUE_SELECTED),
                            )
                            .clicked()
                        {
                            self.start_wishes_download(ctx);
                        }
                        if !self.hub.message.is_empty() {
                            ui.small(&self.hub.message);
                        }
                    },
                );
                addon_card(
                    ui,
                    "Mobile Casting",
                    "Share an iPhone or Android screen over USB or Wi-Fi.",
                    self.mobile_cast_installed,
                    self.hub.mobile_pending,
                    |ui| {
                        if self.mobile_cast_inflight {
                            if let Some(prog) = &self.mobile_cast_progress {
                                let frac =
                                    prog.downloaded_bytes as f32 / prog.total_bytes.max(1) as f32;
                                ui.add(
                                    egui::ProgressBar::new(frac.clamp(0.0, 1.0)).show_percentage(),
                                );
                            }
                            if ui.button("Cancel").clicked() {
                                self.mobile_cast_cancel.store(true, Ordering::SeqCst);
                            }
                        } else if self.mobile_cast_installed {
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(idle, egui::Button::new("Install USB Driver (1x)"))
                                    .on_hover_text("Requires Windows administrator permission")
                                    .clicked()
                                {
                                    self.mobile_cast_status = "Opening USB driver setup...".into();
                                    let root = self.project_root.clone();
                                    let tx = self.tx.clone();
                                    thread::spawn(move || {
                                        if let Err(err) = run_mobile_cast_usb_driver_once(&root) {
                                            let _ = tx.send(WorkerMsg::Error(err));
                                        }
                                    });
                                }
                                if ui.add_enabled(idle, egui::Button::new("Remove")).clicked() {
                                    match uninstall_mobile_casting(&self.project_root) {
                                        Ok(()) => {
                                            self.mobile_cast_installed = false;
                                            self.mobile_cast_status.clear();
                                            self.mark_scene_dirty();
                                        }
                                        Err(e) => self.mobile_cast_status = e,
                                    }
                                }
                            });
                        } else if !self.engine_standalone {
                            ui.small("Install the standalone engine first in Settings > Stream.");
                        } else if ui
                            .add_enabled(
                                idle && !self.hub.camera_busy,
                                egui::Button::new("Download Mobile Casting")
                                    .fill(OBS_BLUE_SELECTED),
                            )
                            .clicked()
                        {
                            self.start_mobile_cast_download(ctx);
                        }
                        if !self.mobile_cast_status.is_empty() {
                            ui.small(&self.mobile_cast_status);
                        }
                    },
                );
                addon_card(
                    ui,
                    "Camera Support",
                    "Open laptop, USB and phone-as-webcam cameras as sources (about 135 MB).",
                    self.hub.camera_active,
                    self.hub.camera_pending,
                    |ui| {
                        if self.hub.camera_busy {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Downloading Camera Support...");
                                if ui.button("Cancel").clicked() {
                                    self.hub.cancel.store(true, Ordering::SeqCst);
                                }
                            });
                        } else if self.hub.camera_active {
                            if ui
                                .add_enabled(idle, egui::Button::new("Remove"))
                                .on_hover_text("Keep saved camera sources in your scenes.")
                                .clicked()
                            {
                                match studio_core::engine_updater::uninstall_camera_support(
                                    &self.project_root,
                                ) {
                                    Ok(()) => {
                                        self.hub.camera_active = false;
                                        self.hub.camera_pending = true;
                                        self.mark_scene_dirty();
                                    }
                                    Err(e) => self.hub.message = e,
                                }
                            }
                        } else if !self.engine_standalone {
                            ui.small("Install the standalone engine first in Settings > Stream.");
                        } else if ui
                            .add_enabled(
                                idle && !self.mobile_cast_inflight,
                                egui::Button::new("Download Camera Support")
                                    .fill(OBS_BLUE_SELECTED),
                            )
                            .clicked()
                        {
                            self.start_camera_download();
                        }
                        if !self.hub.message.is_empty() {
                            ui.small(&self.hub.message);
                        }
                    },
                );
                if !idle {
                    ui.small("Finish streaming, recording or device setup before making changes.");
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if (self.hub.mobile_pending
                        || self.hub.wishes_pending
                        || self.hub.camera_pending)
                        && ui
                            .add_enabled(
                                idle && !self.mobile_cast_inflight
                                    && !self.hub.wishes_busy
                                    && !self.hub.camera_busy,
                                egui::Button::new("Restart TikTok Rust Lite")
                                    .fill(OBS_BLUE_SELECTED),
                            )
                            .clicked()
                    {
                        self.hub.restart = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if ui.button("Close").clicked() {
                        self.hub.open = false;
                    }
                });
            },
        );
        self.hub.open &= open;
    }
}

fn profile_has_camera_layer(profile: &ObsProfile) -> bool {
    let scenes_have_camera = |scenes: &[ObsScene]| {
        scenes
            .iter()
            .any(|s| s.layers.iter().any(|l| l.kind == LayerKind::Camera))
    };
    scenes_have_camera(&profile.scenes)
        || profile
            .other_layout
            .as_ref()
            .is_some_and(|other| scenes_have_camera(&other.scenes))
}
