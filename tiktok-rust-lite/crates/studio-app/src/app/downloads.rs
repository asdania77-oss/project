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
    /// Installed state parallel to `engine_updater::CDN_EXTENSION_PACKS`.
    pub packs_installed: Vec<bool>,
    pub pack_busy: Option<String>,
    pub pack_pending: bool,
    pub pack_message: String,
    pub user_exts: Vec<studio_core::extensions::InstalledExtension>,
    pub user_busy: bool,
    pub user_message: String,
    pub url_input: String,
    pub message: String,
    pub restart: bool,
    /// "Plugin Overlay" catalog cards (fetched on hub open/refresh only).
    pub catalog: Vec<studio_core::extensions::CatalogPlugin>,
    pub catalog_loading: bool,
    pub catalog_loaded: bool,
    pub catalog_error: String,
    pub catalog_busy: Option<String>,
    pub catalog_scanned_at: String,
    pub catalog_was_open: bool,
    pub(super) cancel: Arc<AtomicBool>,
}

impl ExtensionHub {
    pub fn load(userdata: &Path, open: bool) -> Self {
        let mut hub = Self {
            accounts: accounts::Accounts::load(userdata),
            open,
            // Built-in DWDA plug-ins (overlay + soundboard) are visible
            // and installable immediately, before/without the remote
            // catalog fetch — never an empty Plugin DWDA section.
            catalog: studio_core::extensions::builtin_dwda_catalog(),
            ..Default::default()
        };
        match wishes::load_package(&userdata.join(PACK)) {
            Ok(active) => hub.wishes_active = active,
            Err(err) => hub.message = err,
        }
        hub.refresh_user_extensions(userdata);
        hub
    }

    pub fn refresh_packs(&mut self, project_root: &Path) {
        self.packs_installed = studio_core::engine_updater::CDN_EXTENSION_PACKS
            .iter()
            .map(|pack| studio_core::engine_updater::is_cdn_pack_installed(project_root, pack.id))
            .collect();
    }

    pub fn refresh_user_extensions(&mut self, userdata: &Path) {
        self.user_exts = studio_core::extensions::list_installed_extensions(userdata);
    }
}

fn format_pack_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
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

    /// Download one optional pack from the same official TikTok CDN package
    /// as the engine (Scene Transitions FX, Graffiti, Browser Source,
    /// Language Pack). Verified in `studio_core::engine_updater`.
    fn start_pack_download(&mut self, pack_id: &'static str) {
        if self.hub.pack_busy.is_some()
            || self.hub.camera_busy
            || self.mobile_cast_inflight
            || self.engine_download_inflight
        {
            return;
        }
        self.hub.pack_busy = Some(pack_id.to_string());
        self.hub.pack_message.clear();
        self.hub.cancel.store(false, Ordering::SeqCst);
        let cancel = self.hub.cancel.clone();
        let root = self.project_root.clone();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        thread::spawn(move || {
            let result =
                studio_core::engine_updater::install_cdn_pack(&root, pack_id, &cancel, |_| {});
            let _ = tx.send(WorkerMsg::CdnPackInstalled {
                pack_id: pack_id.to_string(),
                result,
            });
            ctx.request_repaint();
        });
    }

    fn start_user_url_install(&mut self) {
        let url = self.hub.url_input.trim().to_string();
        if url.is_empty() || self.hub.user_busy {
            return;
        }
        self.hub.user_busy = true;
        self.hub.user_message.clear();
        self.hub.cancel.store(false, Ordering::SeqCst);
        let cancel = self.hub.cancel.clone();
        let userdata = self.userdata_dir();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        thread::spawn(move || {
            let result =
                studio_core::extensions::install_extension_from_url(&userdata, &url, &cancel)
                    .map(|ext| ext.name);
            let _ = tx.send(WorkerMsg::UserExtensionInstalled(result));
            ctx.request_repaint();
        });
    }

    fn start_user_file_install(&mut self) {
        if self.hub.user_busy {
            return;
        }
        self.hub.user_busy = true;
        self.hub.user_message.clear();
        let userdata = self.userdata_dir();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        thread::spawn(move || {
            let ps_cmd = "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); \
                Add-Type -AssemblyName System.Windows.Forms; \
                $d = New-Object System.Windows.Forms.OpenFileDialog; \
                $d.Filter = 'Extension pack (*.zip)|*.zip|All files (*.*)|*.*'; \
                if ($d.ShowDialog() -eq 'OK') { [Console]::Write($d.FileName) }";
            let picked = Command::new(studio_core::engine_updater::windows_powershell_exe())
                .args(["-NoProfile", "-NonInteractive", "-Sta", "-Command", ps_cmd])
                .output()
                .map_err(|err| format!("Could not open the file picker: {err}"))
                .and_then(|out| {
                    if !out.status.success() {
                        return Err(format!(
                            "File picker failed: {}",
                            String::from_utf8_lossy(&out.stderr).trim()
                        ));
                    }
                    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
                });
            let result = match picked {
                Ok(path) if path.is_empty() => Err("Extension install cancelled".to_string()),
                Ok(path) => studio_core::extensions::install_extension_from_file(
                    &userdata,
                    Path::new(&path),
                )
                .map(|ext| ext.name),
                Err(err) => Err(err),
            };
            let _ = tx.send(WorkerMsg::UserExtensionInstalled(result));
            ctx.request_repaint();
        });
    }

    pub(super) fn ui_extension_hub(&mut self, ctx: &egui::Context) {
        if !self.hub.open {
            self.hub.catalog_was_open = false;
            return;
        }
        if !self.hub.catalog_was_open {
            // Catalog is fetched when the hub opens (and on manual
            // refresh/retry) — never polled in the background.
            self.hub.catalog_was_open = true;
            let userdata = self.userdata_dir();
            self.hub.refresh_user_extensions(&userdata);
            self.start_catalog_fetch();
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
                // The modal window is auto-sized (fixed width, height 0), so a
                // ScrollArea with only max_height collapses to a sliver and the
                // card list is clipped mid-scroll. Pin an explicit height
                // (same max/min pattern as the add-source menu), sized to the
                // screen so the whole modal still fits.
                let hub_scroll_h = (ctx.screen_rect().height() - 280.0).clamp(280.0, 540.0);
                egui::ScrollArea::vertical()
                    .id_salt("extension_hub_scroll")
                    .max_height(hub_scroll_h)
                    .min_scrolled_height(hub_scroll_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                // Plugin DWDA first (owner bug 2027-01-02: soundboard
                // "nggak ada" — it was buried under seven add-on cards,
                // a long scroll down on a 768p screen).
                self.ui_plugin_catalog_section(ui, idle);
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

                for (idx, pack) in studio_core::engine_updater::CDN_EXTENSION_PACKS
                    .iter()
                    .enumerate()
                {
                    let active = self.hub.packs_installed.get(idx).copied().unwrap_or(false);
                    let busy = self.hub.pack_busy.as_deref() == Some(pack.id);
                    addon_card(ui, pack.title, pack.summary, active, false, |ui| {
                        if busy {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(format!("Downloading {}...", pack.title));
                                if ui.button("Cancel").clicked() {
                                    self.hub.cancel.store(true, Ordering::SeqCst);
                                }
                            });
                        } else if active {
                            if ui
                                .add_enabled(idle, egui::Button::new("Remove"))
                                .on_hover_text(if pack.id == "browser-source" {
                                    "Browser/overlay sources stop working until reinstalled."
                                } else {
                                    "Takes effect after restarting TikTok Rust Lite."
                                })
                                .clicked()
                            {
                                match studio_core::engine_updater::uninstall_cdn_pack(
                                    &self.project_root,
                                    pack.id,
                                ) {
                                    Ok(()) => {
                                        let root = self.project_root.clone();
                                        self.hub.refresh_packs(&root);
                                        self.hub.pack_pending = true;
                                        self.mark_scene_dirty();
                                    }
                                    Err(e) => self.hub.pack_message = e,
                                }
                            }
                        } else if !self.engine_standalone {
                            ui.small("Install the standalone engine first in Settings > Stream.");
                        } else if ui
                            .add_enabled(
                                idle
                                    && !self.hub.camera_busy
                                    && !self.mobile_cast_inflight
                                    && self.hub.pack_busy.is_none(),
                                egui::Button::new(format!("Download {}", pack.title))
                                    .fill(OBS_BLUE_SELECTED),
                            )
                            .clicked()
                        {
                            self.start_pack_download(pack.id);
                        }
                    });
                }
                if !self.hub.pack_message.is_empty() {
                    ui.small(&self.hub.pack_message);
                    ui.add_space(7.0);
                }
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .stroke(Stroke::new(1.0_f32, BORDER_CONTROL))
                    .corner_radius(7)
                    .inner_margin(14)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new("Your extensions")
                                .strong()
                                .size(15.0)
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(
                                "Install asset packs (overlays, backgrounds, sounds, HTML widgets)                                  from a .zip file or an https:// link you choose. Packs are checked                                  for size and safe contents; native executables are rejected.                                  Files land in your extensions folder, ready to pick as sources.",
                            )
                            .size(12.0)
                            .color(TEXT_SECONDARY),
                        );
                        ui.add_space(6.0);
                        if self.hub.user_exts.is_empty() {
                            ui.small("No extensions installed from file or URL yet.");
                        }
                        let user_exts = self.hub.user_exts.clone();
                        for ext in &user_exts {
                            ui.horizontal(|ui| {
                                let mut title = ext.name.clone();
                                if !ext.version.is_empty() {
                                    title.push_str(&format!(" {}", ext.version));
                                }
                                ui.label(RichText::new(title).strong().size(13.0));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui
                                        .add_enabled(idle && !self.hub.user_busy, egui::Button::new("Remove"))
                                        .clicked()
                                    {
                                        match studio_core::extensions::remove_extension(
                                            &self.userdata_dir(),
                                            &ext.id,
                                        ) {
                                            Ok(()) => {
                                                let userdata = self.userdata_dir();
                                                self.hub.refresh_user_extensions(&userdata);
                                                self.hub.user_message =
                                                    format!("Removed '{}'.", ext.name);
                                            }
                                            Err(e) => self.hub.user_message = e,
                                        }
                                    }
                                    if ext.present && ui.button("Open folder").clicked() {
                                        let folder = studio_core::extensions::extensions_dir(
                                            &self.userdata_dir(),
                                        )
                                        .join(&ext.id);
                                        let _ = Command::new("explorer.exe").arg(folder).spawn();
                                    }
                                });
                            });
                            let mut detail = format!(
                                "{} files \u{b7} {} \u{b7} {}",
                                ext.file_count,
                                format_pack_size(ext.total_bytes),
                                ext.source
                            );
                            if !ext.kind.is_empty() {
                                detail = format!("{} \u{b7} {}", ext.kind, detail);
                            }
                            if !ext.present {
                                detail.push_str(" \u{b7} folder missing");
                            }
                            ui.small(detail);
                            if !ext.description.is_empty() {
                                ui.small(&ext.description);
                            }
                            ui.add_space(4.0);
                        }
                        ui.add_space(2.0);
                        if self.hub.user_busy {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Installing extension...");
                                if ui.button("Cancel").clicked() {
                                    self.hub.cancel.store(true, Ordering::SeqCst);
                                }
                            });
                        } else {
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        idle,
                                        egui::Button::new("Install from .zip file...")
                                            .fill(OBS_BLUE_SELECTED),
                                    )
                                    .clicked()
                                {
                                    self.start_user_file_install();
                                }
                            });
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.hub.url_input)
                                        .hint_text("https://.../pack.zip")
                                        .desired_width(300.0),
                                );
                                if ui
                                    .add_enabled(
                                        idle && !self.hub.url_input.trim().is_empty(),
                                        egui::Button::new("Install from URL"),
                                    )
                                    .clicked()
                                {
                                    self.start_user_url_install();
                                }
                            });
                        }
                        if !self.hub.user_message.is_empty() {
                            ui.add_space(4.0);
                            ui.small(&self.hub.user_message);
                        }
                    });
                ui.add_space(7.0);
                    });
                if !idle {
                    ui.small("Finish streaming, recording or device setup before making changes.");
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if (self.hub.mobile_pending
                        || self.hub.wishes_pending
                        || self.hub.camera_pending
                        || self.hub.pack_pending)
                        && ui
                            .add_enabled(
                                idle && !self.mobile_cast_inflight
                                    && !self.hub.wishes_busy
                                    && !self.hub.camera_busy
                                    && self.hub.pack_busy.is_none()
                                    && !self.hub.user_busy,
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
