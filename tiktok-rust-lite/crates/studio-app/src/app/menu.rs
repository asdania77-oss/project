use super::*;

pub(super) const DOCK_NAMES: [&str; 5] = [
    "Scenes",
    "Sources",
    "Audio Mixer",
    "Scene Transitions",
    "Controls",
];

pub(super) fn menu_command(
    ui: &mut egui::Ui,
    label: &str,
    enabled: bool,
    key: Option<&HotkeyBinding>,
) -> bool {
    let mut button =
        egui::Button::new(RichText::new(label).size(12.5)).min_size(Vec2::new(0.0, 25.0));
    if let Some(key) = key {
        button = button.shortcut_text(
            RichText::new(key.display_label())
                .color(TEXT_SECONDARY)
                .size(11.5),
        );
    }
    if ui.add_enabled(enabled, button).clicked() {
        ui.close_menu();
        return true;
    }
    false
}

fn checked(ui: &mut egui::Ui, label: &str, mut value: bool) -> bool {
    if ui.checkbox(&mut value, label).changed() {
        ui.close_menu();
        return true;
    }
    false
}

fn menu(ui: &mut egui::Ui, label: &str, content: impl FnOnce(&mut egui::Ui)) {
    ui.menu_button(RichText::new(label).size(12.5), |ui| {
        ui.set_min_width(208.0);
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.spacing_mut().interact_size.y = 25.0;
        content(ui);
    });
}

impl StudioLiteApp {
    fn open_log_folder(&mut self) {
        let Some(dir) = studio_core::diagnostic_log::path()
            .and_then(|p| p.parent())
            .filter(|p| p.is_dir())
        else {
            self.error_banner = Some("Log folder unavailable.".into());
            return;
        };
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        if Command::new(std::path::PathBuf::from(windows).join("explorer.exe"))
            .arg(dir)
            .spawn()
            .is_err()
        {
            self.error_banner = Some("Could not open the log folder in File Explorer.".into());
        }
    }

    fn open_error_log(&mut self) {
        let Some(path) = studio_core::diagnostic_log::path().filter(|p| p.is_file()) else {
            self.error_banner = Some(
                "Log unavailable. Check write access to the Studio Lite user data folder.".into(),
            );
            return;
        };
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        if Command::new(
            std::path::PathBuf::from(windows)
                .join("System32")
                .join("notepad.exe"),
        )
        .arg(path)
        .spawn()
        .is_err()
        {
            self.error_banner = Some("Could not open studio-lite.log in Notepad.".into());
        }
    }

    pub(super) fn choose_source(&mut self, choice: AddSourceChoice) {
        match choice {
            AddSourceChoice::Layer(LayerKind::Group) => {
                let grp = ObsLayer {
                    id: next_unique_id("group"),
                    name: format!(
                        "Group {}",
                        self.active_scene()
                            .layers
                            .iter()
                            .filter(|l| l.kind == LayerKind::Group)
                            .count()
                            + 1
                    ),
                    kind: LayerKind::Group,
                    ..ObsLayer::default()
                };
                let id = grp.id.clone();
                self.active_scene_mut().layers.push(grp);
                self.selected_layer_id = Some(id);
                self.save_profile();
            }
            AddSourceChoice::Layer(LayerKind::MobileCast) => {
                if !self.mobile_cast_installed {
                    self.hub.open = true;
                } else if let Some(layer) = self
                    .active_scene()
                    .layers
                    .iter()
                    .find(|layer| layer.kind == LayerKind::MobileCast && layer.visible)
                {
                    self.edit_source_layer_id = Some(layer.id.clone());
                } else {
                    self.open_add_source_modal_for(LayerKind::MobileCast);
                    self.add_source_name =
                        format!("Mobile Cast {}", self.active_scene().layers.len() + 1);
                    self.show_add_source_modal = true;
                }
            }
            AddSourceChoice::Layer(LayerKind::Camera) => {
                if !self.hub.camera_active
                    || !studio_core::engine_updater::is_camera_installed(&self.project_root)
                {
                    self.hub.camera_active = false;
                    self.hub.open = true;
                    self.start_camera_download();
                } else {
                    self.open_add_source_modal_for(LayerKind::Camera);
                    self.refresh_sources_with_cameras();
                }
            }
            AddSourceChoice::Layer(kind) => {
                self.open_add_source_modal_for(kind);
                if matches!(
                    kind,
                    LayerKind::Monitor | LayerKind::Game | LayerKind::Window
                ) {
                    self.refresh_sources_silent();
                }
            }
            AddSourceChoice::PluginOverlay(plugin) => {
                // No modal: the plug-in goes straight into the active scene.
                self.add_overlay_plugin_layer(&plugin);
            }
            AddSourceChoice::GiftGoal => {
                self.add_gift_goal_overlay();
            }
            AddSourceChoice::TopGifters => {
                self.add_top_gifters_overlay();
            }
            AddSourceChoice::Activity => {
                self.add_activity_overlay();
            }
            AddSourceChoice::PackOverlay(show) => {
                self.add_pack_overlay_solo(show);
            }
            AddSourceChoice::PluginProperties(inner) => {
                // Pasang layer-nya klo belum ada (jalur tambah plugin
                // sudah anti-dobel: yang sudah ada cukup dipilih),
                // lalu buka Pengaturan layer terpilih.
                match inner.as_ref() {
                    AddSourceChoice::PluginOverlay(plugin) => {
                        if let Some(id) = self
                            .active_scene()
                            .layers
                            .iter()
                            .find(|l| {
                                crate::app::overlay_plugins::plugin_id_of_layer(l)
                                    .as_deref()
                                    == Some(plugin.id.as_str())
                            })
                            .map(|l| l.id.clone())
                        {
                            self.selected_layer_id = Some(id);
                        } else {
                            self.add_overlay_plugin_layer(plugin);
                        }
                    }
                    other => self.choose_source(other.clone()),
                }
                if let Some(id) = self.selected_layer_id.clone() {
                    self.apply_layer_action(&id, LayerAction::Properties);
                }
            }
            AddSourceChoice::Audio(kind) => {
                self.add_audio_kind = kind;
                self.add_audio_kind_locked = true;
                self.add_audio_idx = 0;
                self.add_audio_name = kind.label().to_string();
                self.refresh_sources_silent();
                self.show_add_audio_modal = true;
            }
        }
    }

    pub(super) fn open_scene_import(&mut self) {
        self.obs_import_collections = discover_obs_scene_collections();
        if self.obs_import_selected_path.is_empty()
            && let Some(first) = self.obs_import_collections.first()
        {
            self.obs_import_selected_path = first.path.to_string_lossy().into_owned();
        }
        self.obs_import_status = None;
        self.show_obs_import_modal = true;
    }

    pub(super) fn add_scene(&mut self) {
        let next_n = self.profile.scenes.len() + 1;
        self.profile.scenes.push(ObsScene {
            id: next_unique_id("scene"),
            name: format!("Scene {next_n}"),
            layers: Vec::new(),
        });
        self.profile.active_scene_idx = self.profile.scenes.len() - 1;
        self.selected_layer_id = None;
        if !self.studio_mode {
            self.program_scene_idx = self.profile.active_scene_idx;
            self.begin_scene_transition(false);
        }
        self.mark_scene_dirty();
    }

    pub(super) fn open_broadcast(&mut self) {
        self.show_manage_broadcast_modal = true;
        if !self.game_tags_fetched_session || self.profile.cached_game_tags.is_empty() {
            self.fetch_game_tags();
        }
        if self.logged_in && !self.boost_cards_fetched_session {
            self.fetch_boost_cards(false);
        }
    }

    pub(super) fn toggle_feed_popout(&mut self) {
        self.feed_css_editor = None;
        self.live_feed_popped_out = !self.live_feed_popped_out;
        self.live_feed_always_on_top = self.profile.live_feed_settings.popout_always_on_top;
        self.live_feed_settings_open = false;
        self.live_feed_applied_topmost = None;
        self.live_feed_last_topmost_check = None;
        self.live_feed_applied_transparency = None;
        self.live_feed_popout_icon_applied = false;
        self.live_feed_popout_detached = false;
    }

    fn edit_menu(&mut self, ui: &mut egui::Ui) {
        if menu_command(
            ui,
            "Undo",
            self.history.can_undo(),
            self.profile.hotkeys.get(HotkeyAction::Undo),
        ) {
            self.undo();
        }
        if menu_command(
            ui,
            "Redo",
            self.history.can_redo(),
            self.profile.hotkeys.get(HotkeyAction::Redo),
        ) {
            self.redo();
        }
        ui.separator();
        let layers = &self.active_scene().layers;
        if let Some(id) = &self.selected_layer_id
            && let Some(i) = layers.iter().position(|l| &l.id == id)
        {
            let plugin_items = self.plugin_menu_items_for_layer(&layers[i]);
            if let Some(action) = layer_menu_items(
                ui,
                layers,
                i,
                !self.visual_filter_clipboard.is_empty(),
                &self.profile.hotkeys,
                &plugin_items,
            ) {
                let id = id.clone();
                self.apply_layer_action(&id, action);
            }
        } else {
            ui.label(
                RichText::new("Select a source to edit it")
                    .color(TEXT_SECONDARY)
                    .size(12.0),
            );
        }
    }

    fn view_menu(&mut self, ui: &mut egui::Ui) {
        if checked(ui, "Enable Preview", self.profile.preview_enabled) {
            self.execute_hotkey_action(HotkeyAction::TogglePreview);
        }
        if checked(ui, "Show Grid", self.profile.show_canvas_grid) {
            self.profile.show_canvas_grid = !self.profile.show_canvas_grid;
            self.save_profile();
        }
        if checked(
            ui,
            "Garis Area Aman Penonton (Safe Area)",
            self.profile.show_safe_area_guide,
        ) {
            self.profile.show_safe_area_guide = !self.profile.show_safe_area_guide;
            self.save_profile();
        }
        if checked(
            ui,
            "Canvas Magnet (Snap to guides)",
            self.profile.show_canvas_magnet,
        ) {
            self.profile.show_canvas_magnet = !self.profile.show_canvas_magnet;
            self.save_profile();
        }
        if checked(ui, "Studio Mode", self.studio_mode) {
            self.execute_hotkey_action(HotkeyAction::ToggleStudioMode);
        }
        if checked(ui, "Low Power Preview", self.profile.low_power_preview) {
            self.profile.low_power_preview = !self.profile.low_power_preview;
            self.save_profile();
            if self.can_resize_canvas() && !self.studio_mode {
                self.trigger_scene_sync();
            }
        }
        if checked(
            ui,
            "Compatibility Preview (8 FPS)",
            self.profile.compatibility_preview,
        ) {
            self.profile.compatibility_preview = !self.profile.compatibility_preview;
            self.preview_worker.release_idle_cache();
            self.preview_scene_gen = self.preview_scene_gen.wrapping_add(1);
            self.program_scene_gen = self.program_scene_gen.wrapping_add(1);
            self.save_profile();
            studio_core::diagnostic_log::live_sample(if self.profile.compatibility_preview {
                "editor_preview=compatibility"
            } else {
                "editor_preview=normal"
            });
        }
        if checked(
            ui,
            if self.profile.mode_adem {
                "❄ Mode Adem: NYALA (preview hemat, output live tetap)"
            } else {
                "❄ Mode Adem: MATI"
            },
            self.profile.mode_adem,
        ) {
            self.profile.mode_adem = !self.profile.mode_adem;
            self.save_profile();
        }
        if checked(ui, "Eco Mode", self.profile.eco_mode) {
            self.execute_hotkey_action(HotkeyAction::ToggleEcoMode);
        }
        ui.separator();
        let can_flip = self.can_switch_scene_mode() && !self.profile.lock_orientation;
        ui.add_enabled_ui(can_flip, |ui| {
            for (portrait, label) in [(false, "Landscape (16:9)"), (true, "Portrait (9:16)")] {
                let active = self.profile.is_portrait == portrait;
                if ui.radio(active, label).clicked() {
                    if !active {
                        let (width, height) = self.profile.alternate_size();
                        self.switch_scene_mode(width, height);
                    }
                    ui.close_menu();
                }
            }
        });
        ui.separator();
        if menu_command(ui, "Scale to Window", true, None) {
            self.canvas_zoom = CanvasZoomMode::ScaleToWindow;
            self.canvas_pan = Vec2::ZERO;
        }
        if menu_command(ui, "Actual Size (100%)", true, None) {
            self.canvas_zoom = CanvasZoomMode::Manual(1.0);
            self.canvas_pan = Vec2::ZERO;
        }
    }

    fn docks_menu(&mut self, ui: &mut egui::Ui) {
        if checked(ui, "Preview", self.profile.show_preview_panel) {
            self.profile.show_preview_panel = !self.profile.show_preview_panel;
            self.save_profile();
        }
        for (i, name) in DOCK_NAMES.iter().enumerate() {
            if checked(ui, name, !self.profile.hidden_docks[i]) {
                self.profile.hidden_docks[i] = !self.profile.hidden_docks[i];
                self.save_profile();
            }
        }
        if checked(ui, "Soundboard", self.profile.show_soundboard) {
            self.profile.show_soundboard = !self.profile.show_soundboard;
            self.save_profile();
        }
        if checked(ui, "Plugins DWDA", self.profile.show_plugins) {
            self.profile.show_plugins = !self.profile.show_plugins;
            self.save_profile();
        }
        if checked(ui, "Live Feed", self.profile.show_live_feed) {
            self.feed_css_editor = None;
            self.profile.show_live_feed = !self.profile.show_live_feed;
            self.save_profile();
        }
        ui.separator();
        if checked(
            ui,
            "Vertical Audio Mixer",
            self.profile.mixer_layout == AudioMixerLayout::Vertical,
        ) {
            self.toggle_mixer_layout();
        }
        if menu_command(
            ui,
            if self.live_feed_popped_out {
                "Dock Live Feed"
            } else {
                "Pop Out Live Feed"
            },
            self.profile.show_live_feed,
            None,
        ) {
            self.toggle_feed_popout();
        }
        ui.separator();
        if menu_command(ui, "Reset Docks", true, None) {
            self.profile.hidden_docks = [false; 5];
            self.profile.show_preview_panel = true;
            self.profile.show_live_feed = true;
            self.profile.show_soundboard = true;
            self.profile.show_plugins = true;
            self.profile.mixer_layout = AudioMixerLayout::Horizontal;
            if self.live_feed_popped_out {
                self.toggle_feed_popout();
            }
            self.reset_dock_workspace();
        }
    }

    fn scenes_menu(&mut self, ui: &mut egui::Ui) {
        if menu_command(ui, "New Scene", true, None) {
            self.add_scene();
            self.execute_hotkey_action(HotkeyAction::RenameScene);
        }
        if menu_command(
            ui,
            "Rename Scene",
            true,
            self.profile.hotkeys.get(HotkeyAction::RenameScene),
        ) {
            self.execute_hotkey_action(HotkeyAction::RenameScene);
        }
        if menu_command(ui, "Export Scenes...", true, None) {
            self.open_scene_export_modal(None);
        }
        if menu_command(ui, "Import Scenes...", true, None) {
            self.open_scene_import();
        }
        ui.separator();
        let mut target = None;
        egui::ScrollArea::vertical()
            .max_height(290.0)
            .min_scrolled_height(290.0)
            .show(ui, |ui| {
                ui.set_width(222.0);
                for (i, scene) in self.profile.scenes.iter().enumerate() {
                    let mut button = egui::Button::new(&scene.name)
                        .selected(i == self.profile.active_scene_idx)
                        .truncate();
                    if i < 9 {
                        button = button.shortcut_text((i + 1).to_string());
                    }
                    if ui.add(button).on_hover_text(&scene.name).clicked() {
                        target = Some(i);
                        ui.close_menu();
                    }
                }
            });
        if let Some(i) = target {
            self.switch_scene(i);
        }
    }

    pub(super) fn ui_menu_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("studio_menus")
            .exact_height(31.0)
            .frame(
                egui::Frame::new()
                    .fill(BG_DOCK)
                    .inner_margin(Margin::symmetric(8, 2))
                    .stroke(Stroke::new(1.0_f32, BORDER_DOCK)),
            )
            .show(ctx, |ui| {
                if self.any_modal_open() {
                    ui.disable();
                }
                egui::menu::bar(ui, |ui| {
                    ui.spacing_mut().button_padding = Vec2::new(9.0, 4.0);
                    ui.spacing_mut().item_spacing.x = 2.0;
                    menu(ui, "File", |ui| {
                        if menu_command(ui, "Manage Broadcast...", true, None) {
                            self.open_broadcast();
                        }
                        if menu_command(ui, "TikTok Account...", true, None) {
                            self.show_account_modal = true;
                        }
                        ui.separator();
                        if menu_command(ui, "Settings...", true, None) {
                            self.show_settings_modal = true;
                        }
                        if menu_command(
                            ui,
                            "Exit",
                            !self.is_live && !self.is_recording && self.busy_label.is_none(),
                            None,
                        ) {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                    menu(ui, "Edit", |ui| self.edit_menu(ui));
                    menu(ui, "View", |ui| self.view_menu(ui));
                    menu(ui, "Docks", |ui| self.docks_menu(ui));
                    menu(ui, "Scenes", |ui| self.scenes_menu(ui));
                    menu(ui, "Sources", |ui| {
                        let plugins = self.overlay_plugin_choices();
                        if let Some(choice) = sources_add_popup_menu(
                            ui,
                            |k| self.source_available(k),
                            &plugins,
                        ) {
                            self.choose_source(choice);
                        }
                    });
                    self.ui_frame_menu(ui);
                    #[cfg(windows)]
                    if self.virtual_camera.is_some() && ui.button(RichText::new("CAM ON • Stop").color(Color32::LIGHT_RED)).clicked() {
                        self.virtual_camera = None;
                    }
                    if self.live_feed_popped_out && self.profile.live_feed_settings.popout_click_through {
                        let unlock_btn = egui::Button::new(
                            RichText::new("Unlock Live Chat (Ctrl+Shift+L)")
                                .color(Color32::WHITE)
                                .strong()
                                .size(11.0),
                        )
                        .fill(Color32::from_rgb(185, 28, 28))
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(248, 113, 113)))
                        .corner_radius(CornerRadius::same(4));
                        if ui.add(unlock_btn).clicked() {
                            self.profile.live_feed_settings.popout_click_through = false;
                            self.live_feed_applied_click_through = None;
                            self.save_profile();
                        }
                    }
                    menu(ui, "Tools", |ui| {
                        if menu_command(ui,"Mark LIVE Highlight", self.is_live,self.profile.hotkeys.get(HotkeyAction::Highlight)) {
                            self.execute_hotkey_action(HotkeyAction::Highlight);
                        }
                        #[cfg(windows)]
                        if self.virtual_camera.is_some() {
                            if menu_command(ui, "Stop Virtual Camera", true, None) {
                                self.virtual_camera = None;
                            }
                        } else if menu_command(ui, "Start OBS Virtual Camera (Program)", true, None) {
                            match self.preview_surface.filter(|_| self.mediasdk_ready && self.scene_synced_once) {
                                Some(surface) => match VirtualCamera::start(surface, self.profile.is_portrait) {
                                    Ok(cam) => self.virtual_camera = Some(cam),
                                    Err(err) => self.error_banner = Some(err),
                                },
                                None => self.error_banner = Some("Virtual Camera needs a confirmed MediaSDK Program surface. Enable preview and sync a scene first.".into()),
                            }
                        }
                        if menu_command(ui, "Advanced Audio Properties...", true, None) {
                            self.show_advanced_audio_modal = true;
                        }
                        ui.separator();
                        if menu_command(
                            ui,
                            "Refresh Devices",
                            self.busy_label.is_none() && self.bridge.is_some(),
                            None,
                        ) {
                            self.refresh_sources();
                        }
                        ui.separator();
                        if icon_label_button(
                            ui,
                            ObsIcon::CloudDownload,
                            "Extension Hub...",
                            ui.available_width(),
                            25.0,
                            true,
                        )
                        .clicked()
                        {
                            ui.close_menu();
                            self.hub.open = true;
                        }
                        if self.mobile_cast_installed
                            && menu_command(ui, "Mobile Cast...", true, None)
                        {
                            self.choose_source(AddSourceChoice::Layer(LayerKind::MobileCast));
                        }
                        if self.hub.wishes_active
                            && menu_command(ui, "Viewer Wishes...", true, None)
                        {
                            if let Some(layer) = self
                                .active_scene()
                                .layers
                                .iter()
                                .find(|l| l.kind == LayerKind::ViewerWishes)
                            {
                                self.edit_source_layer_id = Some(layer.id.clone());
                            } else {
                                self.choose_source(AddSourceChoice::Layer(LayerKind::ViewerWishes));
                            }
                        }
                        if menu_command(ui, "Boost Cards...", true, None) {
                            self.open_boost_cards();
                        }
                    });
                    menu(ui, "Help", |ui| {
                        if menu_command(ui, "⬆ Cek Update Aplikasi...", true, None) {
                            self.open_app_update(ctx);
                        }
                        ui.separator();
                        if menu_command(ui, "LIVE Summary...", true, None) {
                            self.live_report.open = true;
                        }
                        if menu_command(ui, "LIVE Diagnostics...", true, None) {
                            self.diagnostics.open = true;
                        }
                        if menu_command(ui, "Open Error Log", true, None) {
                            self.open_error_log();
                        }
                        if menu_command(ui, "Open Log Folder", true, None) {
                            self.open_log_folder();
                        }
                        for (label, tab) in [
                            ("Keyboard Shortcuts...", SettingsTab::Hotkeys),
                            ("Engine & Updates...", SettingsTab::Stream),
                            ("About / Legal", SettingsTab::About),
                        ] {
                            if menu_command(ui, label, true, None) {
                                self.settings_tab = tab;
                                self.show_settings_modal = true;
                            }
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button(RichText::new("⬆ Update").size(12.0))
                            .on_hover_text("Cek update aplikasi terbaru")
                            .clicked()
                        {
                            self.open_app_update(ctx);
                        }
                        ui.add_space(6.0);
                        if icon_button(
                            ui,
                            ObsIcon::CloudDownload,
                            26.0,
                            Color32::from_rgb(53, 226, 225),
                            BG_ROW_SELECTED,
                            "Extension Hub",
                        )
                        .clicked()
                        {
                            self.hub.open = true;
                        }
                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(&self.active_scene().name)
                                    .color(TEXT_SECONDARY)
                                    .size(12.0),
                            )
                            .truncate(),
                        );
                        let (icon, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                        paint_icon(ui.painter(), icon, ObsIcon::Scene, TEXT_MUTED);
                    });
                });
            });
    }

    pub(super) fn open_boost_cards(&mut self) {
        self.show_boost_cards_modal = true;
        if self.logged_in && !self.boost_cards_fetched_session {
            self.fetch_boost_cards(false);
        }
    }
}
