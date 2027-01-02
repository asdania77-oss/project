use super::*;
use crate::app::docks::StudioDockTab;
use egui_dock::{DockArea, DockState, NodeIndex, Style, SurfaceIndex, TabIndex, TabViewer};

pub(crate) fn default_dock_state() -> DockState<StudioDockTab> {
    default_dock_state_for_layout(&crate::obs_model::DockLayout::default(), 700.0)
}

fn default_dock_state_for_layout(
    layout: &crate::obs_model::DockLayout,
    available_height: f32,
) -> DockState<StudioDockTab> {
    let mut weights = layout.weights;
    let total_weight: f32 = weights.iter().sum();
    if !weights
        .iter()
        .all(|weight| weight.is_finite() && *weight > 0.0 && *weight <= 1.0)
        || !total_weight.is_finite()
        || total_weight <= 0.0
    {
        weights = crate::obs_model::DockLayout::default().weights;
    }
    let total_weight: f32 = weights.iter().sum();
    weights
        .iter_mut()
        .for_each(|weight| *weight /= total_weight);

    let controls_split = weights[..4].iter().sum::<f32>().clamp(0.05, 0.95);
    let transitions_split =
        (weights[..3].iter().sum::<f32>() / weights[..4].iter().sum::<f32>()).clamp(0.05, 0.95);
    let audio_split =
        (weights[..2].iter().sum::<f32>() / weights[..3].iter().sum::<f32>()).clamp(0.05, 0.95);
    let sources_split = (weights[0] / (weights[0] + weights[1])).clamp(0.05, 0.95);
    let available_height = available_height.max(1.0);
    let bottom_height = layout
        .height
        .clamp(220.0, (available_height - 120.0).max(220.0));
    let preview_split = ((available_height - bottom_height) / available_height).clamp(0.18, 0.85);

    let mut dock_state = DockState::new(vec![StudioDockTab::Preview]);
    let tree = dock_state.main_surface_mut();
    let [main, _live_feed] =
        tree.split_right(NodeIndex::root(), 0.78, vec![StudioDockTab::LiveFeed]);
    let [_, bottom] = tree.split_below(main, preview_split, vec![StudioDockTab::Scenes]);
    let [left, _controls] = tree.split_right(bottom, controls_split, vec![StudioDockTab::Controls]);
    let [left, _transitions] = tree.split_right(
        left,
        transitions_split,
        vec![StudioDockTab::SceneTransitions],
    );
    let [left, _audio] = tree.split_right(
        left,
        audio_split,
        vec![StudioDockTab::AudioMixer, StudioDockTab::Soundboard, StudioDockTab::Plugins],
    );
    tree.split_right(left, sources_split, vec![StudioDockTab::Sources]);
    dock_state
}

pub(crate) fn load_dock_workspace(
    profile: &crate::obs_model::ObsProfile,
) -> Result<DockState<StudioDockTab>, serde_json::Error> {
    let mut state = match profile.dock_layout.state.as_ref() {
        Some(saved) => serde_json::from_value(saved.clone())?,
        None => default_dock_state_for_layout(&profile.dock_layout, 700.0),
    };
    sync_dock_visibility(&mut state, profile);
    Ok(state)
}

fn dock_tab_location(
    state: &DockState<StudioDockTab>,
    target: StudioDockTab,
) -> Option<(SurfaceIndex, NodeIndex, TabIndex)> {
    state
        .iter_surfaces()
        .enumerate()
        .find_map(|(surface_index, surface)| {
            surface
                .iter_nodes()
                .enumerate()
                .find_map(|(node_index, node)| {
                    node.tabs()?
                        .iter()
                        .position(|tab| *tab == target)
                        .map(|tab_index| {
                            (
                                SurfaceIndex::from(surface_index),
                                NodeIndex(node_index),
                                TabIndex::from(tab_index),
                            )
                        })
                })
        })
}

fn sync_dock_visibility(
    state: &mut DockState<StudioDockTab>,
    profile: &crate::obs_model::ObsProfile,
) {
    for tab in StudioDockTab::ALL {
        if tab.is_open(profile) {
            if dock_tab_location(state, tab).is_none() {
                state.push_to_focused_leaf(tab);
            }
        } else {
            while let Some(location) = dock_tab_location(state, tab) {
                state.remove_tab(location);
            }
        }
    }
}

impl StudioLiteApp {
    pub(in crate::app) fn reset_dock_workspace(&mut self) {
        self.dock_state = default_dock_state();
        self.profile.dock_layout = Default::default();
        self.save_profile();
    }

    pub(in crate::app) fn ui_dock_workspace(&mut self, ctx: &egui::Context) {
        let use_legacy_layout = self.profile.dock_layout.state.is_none();
        let legacy_layout = self.profile.dock_layout.clone();
        let mut dock_state = std::mem::replace(&mut self.dock_state, DockState::new(Vec::new()));
        sync_dock_visibility(&mut dock_state, &self.profile);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG_CHROME)
                    .inner_margin(Margin::ZERO),
            )
            .show(ctx, |ui| {
                if use_legacy_layout {
                    dock_state =
                        default_dock_state_for_layout(&legacy_layout, ui.available_height());
                    sync_dock_visibility(&mut dock_state, &self.profile);
                }
                DockArea::new(&mut dock_state)
                    .id(Id::new("studio_dock_workspace"))
                    .style(Style::from_egui(ui.style().as_ref()))
                    .show_inside(ui, &mut StudioDockTabViewer { app: self });
            });
        self.dock_state = dock_state;

        match serde_json::to_value(&self.dock_state) {
            Ok(saved) if self.profile.dock_layout.state.as_ref() != Some(&saved) => {
                self.profile.dock_layout.state = Some(saved);
                self.save_profile();
            }
            Ok(_) => {}
            Err(err) => {
                self.error_banner = Some(format!("Could not save the dock layout: {err}"));
            }
        }
    }
}

struct StudioDockTabViewer<'a> {
    app: &'a mut StudioLiteApp,
}

impl TabViewer for StudioDockTabViewer<'_> {
    type Tab = StudioDockTab;

    fn title(&mut self, tab: &mut Self::Tab) -> egui::WidgetText {
        tab.title().into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Self::Tab) {
        match tab {
            StudioDockTab::Preview => {
                egui::Frame::new()
                    .fill(BG_CHROME)
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| self.app.ui_central_obs_stage(ui));
            }
            StudioDockTab::Scenes
            | StudioDockTab::Sources
            | StudioDockTab::AudioMixer
            | StudioDockTab::SceneTransitions
            | StudioDockTab::Soundboard
            | StudioDockTab::Plugins
            | StudioDockTab::Controls => {
                egui::Frame::new()
                    .fill(BG_DOCK)
                    .inner_margin(Margin::symmetric(8, 6))
                    .stroke(Stroke::new(1.0_f32, BORDER_DOCK))
                    .show(ui, |ui| {
                        let rect = ui.available_rect_before_wrap();
                        match tab {
                            StudioDockTab::Scenes => self.app.ui_dock_scenes(ui, rect),
                            StudioDockTab::Sources => self.app.ui_dock_sources(ui, rect),
                            StudioDockTab::AudioMixer => self.app.ui_dock_audio_mixer(ui, rect),
                            StudioDockTab::SceneTransitions => {
                                self.app.ui_dock_scene_transitions(ui, rect)
                            }
                            StudioDockTab::Soundboard => self.app.ui_dock_soundboard(ui, rect),
                            StudioDockTab::Plugins => self.app.ui_dock_plugins(ui, rect),
                            StudioDockTab::Controls => self.app.ui_dock_controls(ui, rect),
                            _ => unreachable!(),
                        }
                    });
            }
            StudioDockTab::LiveFeed if self.app.live_feed_popped_out => {
                ui.vertical_centered(|ui| {
                    ui.add_space(24.0);
                    ui.label(RichText::new("Live Feed is open in a separate window").strong());
                    ui.add_space(8.0);
                    if ui.button("Dock Live Feed").clicked() {
                        self.app.toggle_feed_popout();
                    }
                });
            }
            StudioDockTab::LiveFeed => {
                egui::Frame::new()
                    .fill(BG_DOCK)
                    .inner_margin(Margin::symmetric(10, 8))
                    .stroke(Stroke::new(1.0_f32, BORDER_DOCK))
                    .show(ui, |ui| {
                        let ctx = ui.ctx().clone();
                        self.app.ui_live_feed_body(&ctx, ui, false);
                    });
            }
        }
    }

    fn on_close(&mut self, tab: &mut Self::Tab) -> bool {
        tab.set_open(&mut self.app.profile, false);
        true
    }
}

impl StudioLiteApp {
    pub(in crate::app) fn ui_bottom_status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("obs_status_strip")
            .exact_height(34.0)
            .frame(
                egui::Frame::new()
                    .fill(BG_CHROME)
                    .inner_margin(Margin::symmetric(10, 0))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;

                    // Real runtime status pill (LIVE / Ready / Starting / Offline)
                    let bridge_ok = self.bridge.as_ref().is_some_and(|b| b.is_connected());
                    if self.is_live {
                        let secs = self.live_started_at.map_or(0, |t| t.elapsed().as_secs());
                        let live_lbl = format!(
                            "LIVE {:02}:{:02}:{:02}",
                            secs / 3600,
                            (secs % 3600) / 60,
                            secs % 60
                        );
                        let health = link_health(
                            self.telemetry_bitrate_kbps,
                            self.profile.bitrate_kbps,
                            self.health_drop_delta,
                            self.health_ticks,
                        );
                        let (dot, tip) = match health {
                            LinkHealth::Good => (STATE_EMERALD, "Connection good"),
                            LinkHealth::Fair => (STATE_AMBER, "Connection unstable"),
                            LinkHealth::Poor => (STATE_RED, "Connection poor"),
                            LinkHealth::Unknown => (Color32::WHITE, "Checking connection"),
                        };
                        paint_status_pill(
                            ui,
                            dot,
                            ACCENT_CRIMSON,
                            ACCENT_CRIMSON,
                            Color32::WHITE,
                            &live_lbl,
                        )
                        .on_hover_text(tip);
                    } else if bridge_ok
                        && self.ttnet_ready
                        && self.metasec_ready
                        && self.mediasdk_ready
                    {
                        paint_status_pill(
                            ui,
                            STATE_EMERALD,
                            Color32::from_rgb(17, 34, 28),
                            Color32::from_rgb(26, 58, 46),
                            STATE_EMERALD,
                            "Ready",
                        );
                    } else if self.busy_label.is_some() {
                        paint_status_pill(
                            ui,
                            STATE_AMBER,
                            Color32::from_rgb(36, 29, 16),
                            Color32::from_rgb(66, 51, 24),
                            STATE_AMBER,
                            "Starting",
                        );
                    } else {
                        paint_status_pill(
                            ui,
                            STATE_RED,
                            Color32::from_rgb(38, 19, 24),
                            Color32::from_rgb(72, 32, 40),
                            STATE_RED,
                            "Offline",
                        );
                    }

                    if self.is_recording {
                        let rsecs = self.record_started_at.map_or(0, |t| t.elapsed().as_secs());
                        let rec_lbl = format!(
                            "REC {:02}:{:02}:{:02}",
                            rsecs / 3600,
                            (rsecs % 3600) / 60,
                            rsecs % 60
                        );
                        paint_status_pill(
                            ui,
                            STATE_RED,
                            Color32::from_rgb(56, 18, 22),
                            Color32::from_rgb(120, 32, 38),
                            Color32::from_rgb(254, 202, 202),
                            &rec_lbl,
                        )
                        .on_hover_text(&self.record_output_path);
                    }

                    if let Some(busy) = &self.busy_label {
                        ui.spinner();
                        ui.label(RichText::new(busy).color(TEXT_MUTED).size(11.0));
                    }

                    // Right cluster: Settings icon, Account / Sign In, Telemetry pills
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;

                        if icon_button(ui, ObsIcon::Gear, 26.0, ICON_IDLE, BG_ROW_HOVER, "Settings")
                            .clicked()
                        {
                            self.show_settings_modal = true;
                        }

                        if self.logged_in {
                            let handle = format_account_handle(&self.nickname, &self.uid);
                            let acc_btn = egui::Button::new(
                                RichText::new(handle)
                                    .color(TEXT_PRIMARY)
                                    .strong()
                                    .size(11.5),
                            )
                            .fill(Color32::from_rgb(20, 35, 31))
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(32, 68, 56)))
                            .min_size(Vec2::new(0.0, 22.0));
                            if ui.add(acc_btn).clicked() {
                                self.show_account_modal = true;
                            }
                        } else if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Sign In")
                                        .color(Color32::WHITE)
                                        .strong()
                                        .size(11.5),
                                )
                                .fill(ACCENT_CRIMSON)
                                .stroke(Stroke::NONE)
                                .min_size(Vec2::new(0.0, 22.0)),
                            )
                            .clicked()
                        {
                            self.show_account_modal = true;
                        }

                        ui.separator();

                        paint_telemetry_pill(
                            ui,
                            &format!("GPU {:.0}%", self.telemetry_gpu_pct),
                            TEXT_SECONDARY,
                        );
                        paint_telemetry_pill(
                            ui,
                            &format!("CPU {:.0}%", self.telemetry_cpu_pct),
                            TEXT_SECONDARY,
                        );
                        let drop_col = if self.telemetry_drops > 0 {
                            STATE_AMBER
                        } else {
                            TEXT_SECONDARY
                        };
                        paint_telemetry_pill(
                            ui,
                            &format!("Drops {}", self.telemetry_drops),
                            drop_col,
                        );
                        paint_telemetry_pill(
                            ui,
                            &format!(
                                "Target {} kbps · {} FPS",
                                self.profile.bitrate_kbps, self.profile.fps
                            ),
                            TEXT_SECONDARY,
                        );
                        if self.is_live {
                            if self.health_ticks == 0 {
                                paint_telemetry_pill(ui, "Awaiting stats", TEXT_SECONDARY);
                            } else {
                                paint_telemetry_pill(
                                    ui,
                                    &format!(
                                        "{:.0} kbps · {:.1} FPS",
                                        self.telemetry_bitrate_kbps, self.telemetry_fps
                                    ),
                                    TEXT_PRIMARY,
                                );
                            }
                        }
                        if let Some(sync_msg) = &self.stream_sync_status {
                            paint_telemetry_pill(ui, sync_msg, STATE_AMBER);
                        } else if self.is_live && self.telemetry_delay_ms >= 800 {
                            let delay_col = if self.telemetry_delay_ms >= 2500 {
                                STATE_AMBER
                            } else {
                                TEXT_SECONDARY
                            };
                            paint_telemetry_pill(
                                ui,
                                &format!("Delay {:.1}s", self.telemetry_delay_ms as f64 / 1000.0),
                                delay_col,
                            );
                        }
                        if self.has_active_boost() && self.boosted_users > 0 {
                            paint_telemetry_pill(
                                ui,
                                &format!("+{} boosted", self.boosted_users),
                                STATE_EMERALD,
                            );
                        }
                    });
                });
            });
    }

    pub(in crate::app) fn ui_dock_scenes(&mut self, ui: &mut egui::Ui, inner_rect: Rect) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Scenes")
                    .color(TEXT_PRIMARY)
                    .strong()
                    .size(12.5),
            );
        });

        let header_line_y = inner_rect.min.y + 51.0;
        let wide = inner_rect.width() >= 156.0;
        let tab_width = (inner_rect.width() - 4.0) * 0.5;
        for (portrait, title, ratio) in [(false, "Landscape", "16:9"), (true, "Portrait", "9:16")] {
            let active = self.profile.is_portrait == portrait;
            let enabled = self.can_switch_scene_mode();
            let x = inner_rect.left() + if portrait { tab_width + 4.0 } else { 0.0 };
            let rect = Rect::from_min_size(
                Pos2::new(x, inner_rect.top() + 22.0),
                Vec2::new(tab_width, 24.0),
            );
            let label = if wide { title } else { ratio };
            let mut tab = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            if !enabled {
                tab.disable();
            }
            let response = tab
                .put(
                    rect,
                    egui::Button::new(RichText::new(label).size(11.5)).selected(active),
                )
                .on_hover_text(format!(
                    "{title} ({ratio}) — separate scenes and resolution"
                ))
                .on_disabled_hover_text(
                    "Stop recording, close Virtual Camera, and wait for pending tasks to finish.",
                );
            if response.clicked() && !active {
                let (width, height) = self.profile.alternate_size();
                self.switch_scene_mode(width, height);
            }
        }

        let footer_line_y = (inner_rect.max.y - 32.0).max(header_line_y + 36.0);
        ui.painter().line_segment(
            [
                Pos2::new(inner_rect.min.x, header_line_y),
                Pos2::new(inner_rect.max.x, header_line_y),
            ],
            Stroke::new(1.0_f32, BORDER_SUBTLE),
        );
        ui.painter().line_segment(
            [
                Pos2::new(inner_rect.min.x, footer_line_y),
                Pos2::new(inner_rect.max.x, footer_line_y),
            ],
            Stroke::new(1.0_f32, BORDER_SUBTLE),
        );

        let body_rect = Rect::from_min_max(
            Pos2::new(inner_rect.min.x, header_line_y + 4.0),
            Pos2::new(inner_rect.max.x, footer_line_y - 4.0),
        );
        let mut switch_to = None;
        let mut rename_start = None;
        let mut rename_done = None;
        let mut duplicate_idx = None;
        let mut export_scene_id: Option<String> = None;
        let mut remove_idx = None;
        let mut move_dir: Option<(usize, isize)> = None;
        let scene_count = self.profile.scenes.len();

        let mut body_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(body_rect)
                .layout(Layout::top_down(Align::LEFT)),
        );
        egui::ScrollArea::vertical()
            .id_salt(("obs_scenes_scroll", self.profile.is_portrait))
            .max_height(body_rect.height())
            .show(&mut body_ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (idx, scene) in self.profile.scenes.iter().enumerate() {
                    let is_active = idx == self.profile.active_scene_idx;
                    let is_program = self.studio_mode && idx == self.program_scene_idx;
                    if self.scene_rename_idx == Some(idx) {
                        let (row_rect, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 24.0),
                            Sense::hover(),
                        );
                        let edit = ui.put(
                            row_rect,
                            egui::TextEdit::singleline(&mut self.scene_rename_buf)
                                .margin(Margin::symmetric(6, 3))
                                .font(FontId::proportional(12.0)),
                        );
                        if self.scene_rename_needs_focus {
                            edit.request_focus();
                            self.scene_rename_needs_focus = false;
                        } else if edit.lost_focus() {
                            let cancel = ui.input(|i| i.key_pressed(egui::Key::Escape));
                            rename_done = Some((idx, !cancel));
                        }
                        continue;
                    }
                    let (row_rect, resp) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::click());
                    let bg = if is_active {
                        OBS_BLUE_SELECTED
                    } else if resp.hovered() {
                        BG_ROW_HOVER
                    } else {
                        Color32::TRANSPARENT
                    };
                    ui.painter()
                        .rect_filled(row_rect, CornerRadius::same(3), bg);
                    if is_program {
                        ui.painter().circle_filled(
                            Pos2::new(row_rect.max.x - 8.0, row_rect.center().y),
                            3.0,
                            ACCENT_CRIMSON,
                        );
                    }
                    ui.painter().text(
                        Pos2::new(row_rect.min.x + 8.0, row_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        &scene.name,
                        FontId::proportional(12.0),
                        if is_active {
                            Color32::WHITE
                        } else {
                            TEXT_SECONDARY
                        },
                    );
                    if resp.double_clicked() {
                        rename_start = Some(idx);
                    } else if resp.clicked() && !is_active {
                        switch_to = Some(idx);
                    }
                    resp.context_menu(|ui| {
                        ui.set_min_width(140.0);
                        if ui.button("Rename").clicked() {
                            rename_start = Some(idx);
                            ui.close_menu();
                        }
                        if ui.button("Duplicate").clicked() {
                            duplicate_idx = Some(idx);
                            ui.close_menu();
                        }
                        if ui.button("Export Scene...").clicked() {
                            export_scene_id = Some(scene.id.clone());
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui
                            .add_enabled(idx > 0, egui::Button::new("Move Up"))
                            .clicked()
                        {
                            move_dir = Some((idx, -1));
                            ui.close_menu();
                        }
                        if ui
                            .add_enabled(idx + 1 < scene_count, egui::Button::new("Move Down"))
                            .clicked()
                        {
                            move_dir = Some((idx, 1));
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui
                            .add_enabled(scene_count > 1, egui::Button::new("Remove"))
                            .clicked()
                        {
                            remove_idx = Some(idx);
                            ui.close_menu();
                        }
                    });
                }
            });

        if let Some(new_idx) = switch_to {
            self.switch_scene(new_idx);
        }
        if let Some(idx) = rename_start {
            self.switch_scene(idx);
            self.begin_scene_rename(idx);
        }
        if let Some((idx, apply)) = rename_done {
            let new_name = self.scene_rename_buf.trim().to_string();
            if apply
                && !new_name.is_empty()
                && let Some(scene) = self.profile.scenes.get_mut(idx)
            {
                scene.name = new_name;
                self.save_profile();
            }
            self.scene_rename_idx = None;
        }
        if let Some(idx) = duplicate_idx {
            self.duplicate_scene(idx);
        }
        if let Some(sid) = export_scene_id {
            self.open_scene_export_modal(Some(sid));
        }
        if let Some((idx, delta)) = move_dir {
            self.move_scene(idx, (idx as isize + delta) as usize);
        }
        if let Some(idx) = remove_idx {
            self.pending_confirm = Some(ConfirmAction::RemoveScene(idx));
        }

        let footer_rect = Rect::from_min_max(
            Pos2::new(inner_rect.min.x, footer_line_y + 3.0),
            inner_rect.max,
        );
        let mut footer_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(footer_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        footer_ui.spacing_mut().item_spacing.x = 3.0;

        if icon_button(
            &mut footer_ui,
            ObsIcon::Plus,
            26.0,
            TEXT_PRIMARY,
            BG_ROW_HOVER,
            "Add scene",
        )
        .clicked()
        {
            self.add_scene();
        }
        let can_del = self.profile.scenes.len() > 1;
        if icon_button(
            &mut footer_ui,
            ObsIcon::Trash,
            26.0,
            if can_del { ICON_IDLE } else { TEXT_MUTED },
            BG_ROW_HOVER,
            "Remove scene",
        )
        .clicked()
            && can_del
        {
            self.pending_confirm = Some(ConfirmAction::RemoveScene(self.profile.active_scene_idx));
        }
        let cur_idx = self.profile.active_scene_idx;
        if icon_button(
            &mut footer_ui,
            ObsIcon::Up,
            26.0,
            if cur_idx > 0 { ICON_IDLE } else { TEXT_MUTED },
            BG_ROW_HOVER,
            "Move scene up",
        )
        .clicked()
            && cur_idx > 0
        {
            self.move_scene(cur_idx, cur_idx - 1);
        }
        let can_down = cur_idx + 1 < self.profile.scenes.len();
        if icon_button(
            &mut footer_ui,
            ObsIcon::Down,
            26.0,
            if can_down { ICON_IDLE } else { TEXT_MUTED },
            BG_ROW_HOVER,
            "Move scene down",
        )
        .clicked()
            && can_down
        {
            self.move_scene(cur_idx, cur_idx + 1);
        }
        footer_ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if ui.available_width() < 50.0 {
                return;
            }
            let obs_btn = egui::Button::new(
                RichText::new("Import")
                    .color(TEXT_SECONDARY)
                    .size(10.5)
                    .strong(),
            )
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_CONTROL))
            .corner_radius(CornerRadius::same(4))
            .min_size(Vec2::new(50.0, 22.0));
            if ui
                .add(obs_btn)
                .on_hover_text(
                    "Import scenes (OBS Studio, Streamlabs, TikTok Rust Lite .ttls / .json)",
                )
                .clicked()
            {
                self.open_scene_import();
            }
            if ui.available_width() >= 52.0 {
                let exp_btn = egui::Button::new(
                    RichText::new("Export")
                        .color(TEXT_SECONDARY)
                        .size(10.5)
                        .strong(),
                )
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_CONTROL))
                .corner_radius(CornerRadius::same(4))
                .min_size(Vec2::new(50.0, 22.0));
                if ui
                    .add(exp_btn)
                    .on_hover_text("Export scenes to portable bundle (.ttls) or JSON (.json)")
                    .clicked()
                {
                    self.open_scene_export_modal(None);
                }
            }
        });
    }

    pub(in crate::app) fn ui_dock_sources(&mut self, ui: &mut egui::Ui, inner_rect: Rect) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Sources")
                    .color(TEXT_PRIMARY)
                    .strong()
                    .size(12.5),
            );
        });

        let header_line_y = inner_rect.min.y + 22.0;
        let footer_line_y = (inner_rect.max.y - 32.0).max(header_line_y + 36.0);
        ui.painter().line_segment(
            [
                Pos2::new(inner_rect.min.x, header_line_y),
                Pos2::new(inner_rect.max.x, header_line_y),
            ],
            Stroke::new(1.0_f32, BORDER_SUBTLE),
        );
        ui.painter().line_segment(
            [
                Pos2::new(inner_rect.min.x, footer_line_y),
                Pos2::new(inner_rect.max.x, footer_line_y),
            ],
            Stroke::new(1.0_f32, BORDER_SUBTLE),
        );

        let body_rect = Rect::from_min_max(
            Pos2::new(inner_rect.min.x, header_line_y + 4.0),
            Pos2::new(inner_rect.max.x, footer_line_y - 4.0),
        );
        let mut pending_action: Option<(String, LayerAction)> = None;
        let mut clicked_select_id = None;
        let mut drag_start_id: Option<String> = None;
        let mut pending_tree_drop: Option<(Vec<SourceTreeRow>, SourceTreeDrop)> = None;
        let mut toggle_group_collapse: Option<String> = None;
        let dragging_id = self.source_row_drag.clone();
        let has_vflt_clip = !self.visual_filter_clipboard.is_empty();

        let mut body_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(body_rect)
                .layout(Layout::top_down(Align::LEFT)),
        );
        egui::ScrollArea::vertical()
            .id_salt("obs_sources_scroll")
            .max_height(body_rect.height())
            .show(&mut body_ui, |ui| {
                let layers = &self.active_scene().layers;
                if layers.is_empty() {
                    ui.add_space(6.0);
                    ui.label(RichText::new("No sources").color(TEXT_MUTED).size(12.0));
                    return;
                }
                let collapsed_groups: HashSet<&str> = layers
                    .iter()
                    .filter(|l| l.kind == LayerKind::Group && l.group_collapsed)
                    .map(|l| l.id.as_str())
                    .collect();

                ui.spacing_mut().item_spacing.y = 2.0;
                let len = layers.len();
                let mut visible_rows: Vec<(SourceTreeRow, Rect)> = Vec::with_capacity(len);
                for (pos, layer) in layers.iter().enumerate().rev() {
                    if let Some(gid) = layer.group_id.as_deref()
                        && collapsed_groups.contains(gid)
                    {
                        continue;
                    }
                    let is_sel = self.selected_layer_id.as_deref() == Some(layer.id.as_str());
                    let is_dragged = dragging_id.as_deref() == Some(layer.id.as_str());
                    let (row_rect, row_resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 27.0),
                        Sense::click_and_drag(),
                    );
                    visible_rows.push((
                        SourceTreeRow {
                            id: layer.id.clone(),
                            kind: layer.kind,
                            group_id: layer.group_id.clone(),
                            group_collapsed: layer.group_collapsed,
                        },
                        row_rect,
                    ));
                    let row_fill = if is_sel {
                        OBS_BLUE_SELECTED
                    } else if is_dragged || row_resp.hovered() {
                        BG_ROW_HOVER
                    } else {
                        Color32::TRANSPARENT
                    };
                    ui.painter()
                        .rect_filled(row_rect, CornerRadius::same(3), row_fill);

                    let indent = if layer.group_id.is_some() {
                        ui.painter().line_segment(
                            [
                                Pos2::new(row_rect.min.x + 13.0, row_rect.min.y + 1.0),
                                Pos2::new(row_rect.min.x + 13.0, row_rect.max.y - 1.0),
                            ],
                            Stroke::new(1.0_f32, BORDER_CONTROL),
                        );
                        16.0
                    } else {
                        0.0
                    };
                    let icon_col = if is_sel {
                        Color32::WHITE
                    } else if layer.visible {
                        TEXT_PRIMARY
                    } else {
                        TEXT_MUTED
                    };
                    let mut x = row_rect.min.x + 6.0 + indent;

                    if layer.kind == LayerKind::Group {
                        let chev_rect = Rect::from_min_size(
                            Pos2::new(x, row_rect.center().y - 7.0),
                            Vec2::splat(14.0),
                        );
                        let chev_resp =
                            ui.interact(chev_rect, row_resp.id.with("grp_chev"), Sense::click());
                        paint_icon(
                            ui.painter(),
                            chev_rect,
                            if layer.group_collapsed {
                                ObsIcon::ChevronRight
                            } else {
                                ObsIcon::Down
                            },
                            icon_col,
                        );
                        if chev_resp.clicked() {
                            toggle_group_collapse = Some(layer.id.clone());
                        }
                        x += 16.0;
                    }

                    let kind_icon_rect = Rect::from_min_size(
                        Pos2::new(x, row_rect.center().y - 8.75),
                        Vec2::splat(17.5),
                    );
                    let kind_icon_col = if layer.kind == LayerKind::Color {
                        Color32::from_rgba_unmultiplied(
                            layer.color_rgba[0],
                            layer.color_rgba[1],
                            layer.color_rgba[2],
                            255,
                        )
                    } else {
                        icon_col
                    };
                    paint_icon(
                        ui.painter(),
                        kind_icon_rect,
                        ObsIcon::for_layer(layer.kind),
                        kind_icon_col,
                    );
                    x += 23.0;

                    // Right-aligned Eye & Lock vector icon buttons (exact OBS Sources dock)
                    let lock_rect = Rect::from_min_size(
                        Pos2::new(row_rect.max.x - 25.0, row_rect.center().y - 11.5),
                        Vec2::splat(23.0),
                    );
                    let eye_rect = Rect::from_min_size(
                        Pos2::new(row_rect.max.x - 50.0, row_rect.center().y - 11.5),
                        Vec2::splat(23.0),
                    );
                    // Tombol ⚙ kecil khusus layer plugin (jalur utama
                    // tetap klik kanan layer -> menu Pengaturan/Hapus).
                    let is_plugin_layer =
                        crate::app::overlay_plugins::is_overlay_plugin_layer(layer);
                    let gear_rect = Rect::from_min_size(
                        Pos2::new(row_rect.max.x - 75.0, row_rect.center().y - 11.5),
                        Vec2::splat(23.0),
                    );

                    let browser_is_loading = layer.kind == LayerKind::Browser
                        && self
                            .browser_loading_layers
                            .get(&layer.id)
                            .is_some_and(|t| t.elapsed() < Duration::from_secs(8));
                    let mobile_cast_status_tag =
                        if layer.kind == LayerKind::MobileCast && layer.visible {
                            match self
                                .mobile_cast_states
                                .get(&layer.id)
                                .map(|s| s.state.as_str())
                            {
                                Some("streaming") => None,
                                Some("error") => Some("Error"),
                                Some("connected" | "waiting_video") => Some("Connecting..."),
                                _ => Some("Waiting..."),
                            }
                        } else {
                            None
                        };
                    let row_status_tag = if browser_is_loading {
                        Some("Loading...")
                    } else {
                        mobile_cast_status_tag
                    };
                    let name_right = if is_plugin_layer {
                        gear_rect.min.x
                    } else {
                        eye_rect.min.x
                    };
                    let name_max_x = if row_status_tag.is_some() {
                        (name_right - 64.0).max(x + 12.0)
                    } else {
                        (name_right - 4.0).max(x + 12.0)
                    };
                    let name_clip = Rect::from_min_max(
                        Pos2::new(x, row_rect.min.y),
                        Pos2::new(name_max_x, row_rect.max.y),
                    );
                    let name_col = if is_sel {
                        Color32::WHITE
                    } else if layer.visible {
                        TEXT_PRIMARY
                    } else {
                        TEXT_MUTED
                    };
                    let galley = ui.painter().layout_no_wrap(
                        layer_display_name(&layer.name).to_string(),
                        FontId::proportional(12.0),
                        name_col,
                    );
                    ui.painter().with_clip_rect(name_clip).galley(
                        Pos2::new(name_clip.min.x, row_rect.center().y - galley.size().y * 0.5),
                        galley,
                        name_col,
                    );
                    if let Some(tag) = row_status_tag {
                        let load_col = if tag == "Error" {
                            STATE_RED
                        } else if is_sel {
                            Color32::from_rgba_unmultiplied(255, 255, 255, 200)
                        } else {
                            TEXT_MUTED
                        };
                        let load_galley = ui.painter().layout_no_wrap(
                            tag.to_string(),
                            FontId::proportional(10.0),
                            load_col,
                        );
                        let lx = (name_right - load_galley.size().x - 6.0)
                            .max(name_clip.max.x + 2.0);
                        ui.painter().galley(
                            Pos2::new(lx, row_rect.center().y - load_galley.size().y * 0.5),
                            load_galley,
                            load_col,
                        );
                    }

                    let gear_clicked = if is_plugin_layer {
                        let gear_resp = ui
                            .interact(gear_rect, row_resp.id.with("plugin_gear"), Sense::click())
                            .on_hover_text(
                                "⚙ Pengaturan (Properties) — atau klik kanan layer ini buat menu plugin",
                            );
                        if gear_resp.hovered() {
                            ui.painter()
                                .rect_filled(gear_rect, CornerRadius::same(4), BG_SURFACE);
                        }
                        paint_icon(
                            ui.painter(),
                            gear_rect.shrink(2.2),
                            ObsIcon::Gear,
                            if is_sel { Color32::WHITE } else { ICON_IDLE },
                        );
                        gear_resp.clicked()
                    } else {
                        false
                    };
                    if gear_clicked {
                        pending_action = Some((layer.id.clone(), LayerAction::Properties));
                    }
                    let eye_resp = ui
                        .interact(eye_rect, row_resp.id.with("eye"), Sense::click())
                        .on_hover_text(if layer.visible { "Hide" } else { "Show" });
                    if eye_resp.hovered() {
                        ui.painter()
                            .rect_filled(eye_rect, CornerRadius::same(4), BG_SURFACE);
                    }
                    paint_icon(
                        ui.painter(),
                        eye_rect.shrink(2.2),
                        if layer.visible {
                            ObsIcon::EyeOpen
                        } else {
                            ObsIcon::EyeClosed
                        },
                        if layer.visible {
                            if is_sel { Color32::WHITE } else { TEXT_PRIMARY }
                        } else {
                            TEXT_MUTED
                        },
                    );
                    if eye_resp.clicked() {
                        pending_action = Some((layer.id.clone(), LayerAction::ToggleVisible));
                    }

                    let lock_resp = ui
                        .interact(lock_rect, row_resp.id.with("lock"), Sense::click())
                        .on_hover_text(if layer.locked {
                            "Unlock position"
                        } else {
                            "Lock position"
                        });
                    if lock_resp.hovered() {
                        ui.painter()
                            .rect_filled(lock_rect, CornerRadius::same(4), BG_SURFACE);
                    }
                    paint_icon(
                        ui.painter(),
                        lock_rect.shrink(2.2),
                        if layer.locked {
                            ObsIcon::LockClosed
                        } else {
                            ObsIcon::LockOpen
                        },
                        if layer.locked {
                            STATE_AMBER
                        } else if is_sel {
                            Color32::from_rgb(218, 228, 246)
                        } else {
                            ICON_IDLE
                        },
                    );
                    if lock_resp.clicked() {
                        pending_action = Some((layer.id.clone(), LayerAction::ToggleLock));
                    }

                    if !gear_clicked && !eye_resp.clicked() && !lock_resp.clicked() {
                        if row_resp.double_clicked() {
                            pending_action = Some((layer.id.clone(), LayerAction::Properties));
                        } else if row_resp.clicked() || row_resp.secondary_clicked() {
                            clicked_select_id = Some(layer.id.clone());
                        }
                        if row_resp.drag_started() {
                            drag_start_id = Some(layer.id.clone());
                        }
                    }
                    row_resp.context_menu(|ui| {
                        let plugin_items = self.plugin_menu_items_for_layer(layer);
                        if let Some(action) = layer_menu_items(
                            ui,
                            layers,
                            pos,
                            has_vflt_clip,
                            &self.profile.hotkeys,
                            &plugin_items,
                        ) {
                            pending_action = Some((layer.id.clone(), action));
                        }
                    });
                }

                if let Some(ref drag_id) = dragging_id
                    && let Some(p) = ui.ctx().pointer_interact_pos()
                    && let (Some((_, first_rect)), Some((_, last_rect))) =
                        (visible_rows.first(), visible_rows.last())
                {
                    let dragging_is_group = layers
                        .iter()
                        .find(|l| l.id == *drag_id)
                        .is_some_and(|l| l.kind == LayerKind::Group);
                    let hovered_group = (!dragging_is_group)
                        .then(|| {
                            visible_rows.iter().find(|(r, rect)| {
                                r.kind == LayerKind::Group
                                    && r.id != *drag_id
                                    && p.y >= rect.min.y + 5.5
                                    && p.y <= rect.max.y - 5.5
                            })
                        })
                        .flatten();
                    if let Some((grp_row, grp_rect)) = hovered_group {
                        ui.painter().rect(
                            *grp_rect,
                            CornerRadius::same(3),
                            Color32::from_rgba_unmultiplied(46, 125, 255, 44),
                            Stroke::new(1.5_f32, OBS_BLUE_ACCENT),
                            StrokeKind::Inside,
                        );
                        let tree_rows = visible_rows.iter().map(|(r, _)| r.clone()).collect();
                        pending_tree_drop =
                            Some((tree_rows, SourceTreeDrop::IntoGroup(grp_row.id.clone())));
                    } else {
                        let slot = visible_rows
                            .iter()
                            .position(|(_, r)| p.y < r.center().y)
                            .unwrap_or(visible_rows.len());
                        let above = slot
                            .checked_sub(1)
                            .and_then(|i| visible_rows.get(i))
                            .map(|(r, _)| r);
                        let below = visible_rows.get(slot).map(|(r, _)| r);
                        let slot_group_id = if dragging_is_group {
                            None
                        } else if let Some(gid) = below.and_then(|r| r.group_id.clone()) {
                            if p.x >= first_rect.min.x + 18.0
                                || above.is_some_and(|a| {
                                    a.kind == LayerKind::Group
                                        || a.group_id.as_deref() == Some(gid.as_str())
                                })
                            {
                                Some(gid)
                            } else {
                                None
                            }
                        } else if let Some(a) = above {
                            if a.kind == LayerKind::Group
                                && !a.group_collapsed
                                && p.x >= first_rect.min.x + 18.0
                            {
                                Some(a.id.clone())
                            } else if let Some(ref gid) = a.group_id
                                && p.x >= first_rect.min.x + 22.0
                            {
                                Some(gid.clone())
                            } else {
                                None
                            }
                        } else {
                            None
                        };
                        let line_y = if slot < visible_rows.len() {
                            visible_rows[slot].1.min.y - 1.5
                        } else {
                            last_rect.max.y + 1.5
                        };
                        let line_x_min = if slot_group_id.is_some() {
                            first_rect.min.x + 16.0
                        } else {
                            first_rect.min.x
                        };
                        ui.painter().line_segment(
                            [
                                Pos2::new(line_x_min, line_y),
                                Pos2::new(first_rect.max.x, line_y),
                            ],
                            Stroke::new(2.0_f32, OBS_BLUE_ACCENT),
                        );
                        let tree_rows = visible_rows.iter().map(|(r, _)| r.clone()).collect();
                        pending_tree_drop = Some((
                            tree_rows,
                            SourceTreeDrop::AtSlot {
                                slot,
                                group_id: slot_group_id,
                            },
                        ));
                    }
                }
            });

        if let Some(gid) = toggle_group_collapse
            && let Some(g) = self
                .active_scene_mut()
                .layers
                .iter_mut()
                .find(|l| l.id == gid)
        {
            g.group_collapsed = !g.group_collapsed;
            self.save_profile();
        }
        if let Some(id) = clicked_select_id {
            self.selected_layer_id = Some(id);
        }
        if let Some(id) = drag_start_id {
            self.selected_layer_id = Some(id.clone());
            self.source_row_drag = Some(id);
        } else if let Some(drag_id) = dragging_id
            && !ui.input(|i| i.pointer.primary_down())
        {
            self.source_row_drag = None;
            if let Some((tree_rows, drop)) = pending_tree_drop {
                let layers = &mut self.active_scene_mut().layers;
                if apply_source_tree_drop(layers, &tree_rows, &drag_id, drop) {
                    self.mark_scene_dirty();
                }
            }
        }
        if let Some((id, action)) = pending_action {
            if action != LayerAction::Remove {
                self.selected_layer_id = Some(id.clone());
            }
            self.apply_layer_action(&id, action);
        }

        let footer_rect = Rect::from_min_max(
            Pos2::new(inner_rect.min.x, footer_line_y + 3.0),
            inner_rect.max,
        );
        let mut footer_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(footer_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        footer_ui.spacing_mut().item_spacing.x = 3.0;

        // OBS-style `+` popup menu (Ref Image 3)
        let add_popup_id = Id::new("obs_sources_add_popup");
        let add_resp = icon_button(
            &mut footer_ui,
            ObsIcon::Plus,
            26.0,
            TEXT_PRIMARY,
            BG_ROW_HOVER,
            "Add source",
        );
        if add_resp.clicked() {
            footer_ui.memory_mut(|m| m.toggle_popup(add_popup_id));
        }
        let mut picked_source_choice = None;
        let overlay_plugins = self.overlay_plugin_choices();
        egui::popup_above_or_below_widget(
            &footer_ui,
            add_popup_id,
            &add_resp,
            egui::AboveOrBelow::Above,
            egui::PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                picked_source_choice =
                    sources_add_popup_menu(ui, |k| self.source_available(k), &overlay_plugins);
            },
        );
        if let Some(choice) = picked_source_choice {
            footer_ui.memory_mut(|m| m.close_popup());
            if choice == AddSourceChoice::Layer(LayerKind::MobileCast)
                && (!self.mobile_cast_installed || !is_mobile_casting_installed(&self.project_root))
            {
                if !is_mobile_casting_installed(&self.project_root) {
                    self.mobile_cast_installed = false;
                }
                self.hub.open = true;
            } else {
                self.choose_source(choice);
            }
        }

        let sel_id = self
            .selected_layer_id
            .clone()
            .filter(|id| self.active_scene().layers.iter().any(|l| &l.id == id));
        let has_sel = sel_id.is_some();
        let mut footer_action = None;
        if icon_button(
            &mut footer_ui,
            ObsIcon::Trash,
            26.0,
            if has_sel { ICON_IDLE } else { TEXT_MUTED },
            BG_ROW_HOVER,
            "Remove (Del)",
        )
        .clicked()
            && has_sel
        {
            footer_action = Some(LayerAction::Remove);
        }
        if icon_button(
            &mut footer_ui,
            ObsIcon::Gear,
            26.0,
            if has_sel { ICON_IDLE } else { TEXT_MUTED },
            BG_ROW_HOVER,
            "Properties",
        )
        .clicked()
            && has_sel
        {
            footer_action = Some(LayerAction::Properties);
        }
        let sel_pos = sel_id
            .as_deref()
            .and_then(|id| self.active_scene().layers.iter().position(|l| l.id == id));
        let can_up = sel_pos.is_some_and(|p| can_move_layer_up(&self.active_scene().layers, p));
        let can_down = sel_pos.is_some_and(|p| can_move_layer_down(&self.active_scene().layers, p));
        if icon_button(
            &mut footer_ui,
            ObsIcon::Up,
            26.0,
            if can_up { ICON_IDLE } else { TEXT_MUTED },
            BG_ROW_HOVER,
            "Move up",
        )
        .clicked()
            && can_up
        {
            footer_action = Some(LayerAction::MoveUp);
        }
        if icon_button(
            &mut footer_ui,
            ObsIcon::Down,
            26.0,
            if can_down { ICON_IDLE } else { TEXT_MUTED },
            BG_ROW_HOVER,
            "Move down",
        )
        .clicked()
            && can_down
        {
            footer_action = Some(LayerAction::MoveDown);
        }
        if let (Some(action), Some(id)) = (footer_action, sel_id) {
            self.apply_layer_action(&id, action);
        }
    }

    pub(in crate::app) fn ui_dock_scene_transitions(
        &mut self,
        ui: &mut egui::Ui,
        inner_rect: Rect,
    ) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Scene Transitions")
                    .color(TEXT_PRIMARY)
                    .strong()
                    .size(12.5),
            );
        });

        let header_line_y = inner_rect.min.y + 22.0;
        ui.painter().line_segment(
            [
                Pos2::new(inner_rect.min.x, header_line_y),
                Pos2::new(inner_rect.max.x, header_line_y),
            ],
            Stroke::new(1.0_f32, BORDER_SUBTLE),
        );

        let body_rect = Rect::from_min_max(
            Pos2::new(inner_rect.min.x, header_line_y + 6.0),
            inner_rect.max,
        );
        let mut body_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(body_rect)
                .layout(Layout::top_down(Align::LEFT)),
        );
        body_ui.spacing_mut().item_spacing.y = 6.0;
        let w = body_rect.width();

        let mut changed = false;
        egui::ComboBox::from_id_salt("obs_scene_transition_combo")
            .selected_text(self.profile.transition.kind.label())
            .width(w)
            .show_ui(&mut body_ui, |ui| {
                for kind in SceneTransitionKind::ALL {
                    if ui
                        .selectable_value(&mut self.profile.transition.kind, kind, kind.label())
                        .changed()
                    {
                        changed = true;
                    }
                }
            });

        body_ui.horizontal(|ui| {
            ui.label(RichText::new("Duration").color(TEXT_SECONDARY).size(11.5));
            let is_cut = self.profile.transition.kind == SceneTransitionKind::Cut;
            let dur_w = (w - 58.0).max(64.0);
            if ui
                .add_enabled_ui(!is_cut, |ui| {
                    ui.add_sized(
                        [dur_w, 22.0],
                        egui::DragValue::new(&mut self.profile.transition.duration_ms)
                            .range(50..=5000)
                            .speed(25)
                            .suffix(" ms"),
                    )
                })
                .inner
                .changed()
            {
                changed = true;
            }
        });

        if self.profile.transition.kind == SceneTransitionKind::FadeToColor {
            body_ui.horizontal(|ui| {
                ui.label(RichText::new("Color").color(TEXT_SECONDARY).size(11.5));
                if ui
                    .color_edit_button_srgba_unmultiplied(&mut self.profile.transition.color)
                    .changed()
                {
                    changed = true;
                }
            });
        }

        if matches!(
            self.profile.transition.kind,
            SceneTransitionKind::Slide | SceneTransitionKind::Swipe
        ) {
            let dir_labels = ["Left", "Right", "Up", "Down"];
            let cur_dir = dir_labels
                .get(self.profile.transition.direction as usize)
                .copied()
                .unwrap_or("Left");
            body_ui.horizontal(|ui| {
                ui.label(RichText::new("Direction").color(TEXT_SECONDARY).size(11.5));
                egui::ComboBox::from_id_salt("obs_trans_dir_combo")
                    .selected_text(cur_dir)
                    .width((w - 64.0).max(60.0))
                    .show_ui(ui, |ui| {
                        for (i, lbl) in dir_labels.iter().enumerate() {
                            if ui
                                .selectable_value(
                                    &mut self.profile.transition.direction,
                                    i as i32,
                                    *lbl,
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
            });
        }

        body_ui.label(
            RichText::new("Applied on the next scene switch")
                .color(TEXT_MUTED)
                .size(10.5),
        );

        if changed {
            self.save_profile();
            self.apply_scene_transition_to_bridge();
        }
    }

    pub(in crate::app) fn ui_dock_controls(&mut self, ui: &mut egui::Ui, inner_rect: Rect) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Controls")
                    .color(TEXT_PRIMARY)
                    .strong()
                    .size(12.5),
            );
        });

        let header_line_y = inner_rect.min.y + 22.0;
        ui.painter().line_segment(
            [
                Pos2::new(inner_rect.min.x, header_line_y),
                Pos2::new(inner_rect.max.x, header_line_y),
            ],
            Stroke::new(1.0_f32, BORDER_SUBTLE),
        );

        let body_rect = Rect::from_min_max(
            Pos2::new(inner_rect.min.x, header_line_y + 6.0),
            inner_rect.max,
        );
        let mut body_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(body_rect)
                .layout(Layout::top_down(Align::LEFT)),
        );
        body_ui.spacing_mut().item_spacing = Vec2::new(4.0, 5.0);
        let w = body_rect.width();
        let row_h = 26.0_f32;
        let pair_gap = 4.0_f32;
        let half_w = ((w - pair_gap) * 0.5).floor().max(48.0);
        let right_half_w = (w - half_w - pair_gap).max(48.0);
        let compact = w < 222.0;

        // Row 1 (Ref Image 1): [Start Streaming] | [Manage Broadcast]
        body_ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = pair_gap;
            ui.spacing_mut().button_padding = Vec2::new(4.0, 2.0);
            if !self.is_live {
                let engine_ready = self.bridge.as_ref().is_some_and(|b| b.is_connected());
                let prog_layers = self.available_layers(self.program_scene_idx_safe());
                let blocker = go_live_blocker(
                    engine_ready,
                    self.busy_label.is_some(),
                    self.logged_in,
                    &prog_layers,
                );
                let btn = egui::Button::new(
                    RichText::new(if compact {
                        "Go LIVE"
                    } else {
                        "Start Streaming"
                    })
                    .color(Color32::WHITE)
                    .strong()
                    .size(11.5),
                )
                .fill(ACCENT_CRIMSON)
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(4));
                let resp = ui
                    .add_enabled_ui(blocker.is_none(), |ui| ui.add_sized([half_w, row_h], btn))
                    .inner;
                if let Some(reason) = blocker {
                    resp.on_disabled_hover_text(reason);
                } else if resp.clicked() {
                    self.start_live_broadcast();
                }
            } else {
                let btn = egui::Button::new(
                    RichText::new(if compact {
                        "End LIVE"
                    } else {
                        "Stop Streaming"
                    })
                    .color(Color32::WHITE)
                    .strong()
                    .size(11.5),
                )
                .fill(Color32::from_rgb(56, 20, 28))
                .stroke(Stroke::new(1.0_f32, ACCENT_CRIMSON))
                .corner_radius(CornerRadius::same(4));
                if ui.add_sized([half_w, row_h], btn).clicked() {
                    self.pending_confirm = Some(ConfirmAction::EndLive);
                }
            }

            if ui
                .add_sized(
                    [right_half_w, row_h],
                    egui::Button::new(
                        RichText::new(if compact {
                            "Broadcast"
                        } else {
                            "Manage Broadcast"
                        })
                        .size(11.5),
                    ),
                )
                .on_hover_text("Stream title, game category, and boost cards")
                .clicked()
            {
                self.open_broadcast();
            }
        });

        // Row 2 (Ref Image 1): [Start Recording] / [Stop Recording]
        if !self.is_recording {
            let can_rec = self.mediasdk_ready && self.busy_label.is_none();
            if body_ui
                .add_enabled_ui(can_rec, |ui| {
                    ui.add_sized(
                        [w, row_h],
                        egui::Button::new(RichText::new("Start Recording").size(12.0)),
                    )
                })
                .inner
                .on_hover_text("Record local video file")
                .clicked()
            {
                self.start_recording();
            }
        } else {
            let btn = egui::Button::new(
                RichText::new("Stop Recording")
                    .color(Color32::WHITE)
                    .strong()
                    .size(12.0),
            )
            .fill(OBS_BLUE_SELECTED)
            .stroke(Stroke::new(1.0_f32, OBS_BLUE_ACCENT));
            if body_ui
                .add_sized([w, row_h], btn)
                .on_hover_text(&self.record_output_path)
                .clicked()
            {
                self.stop_recording();
            }
        }

        // Row 3 (Ref Image 1): [Studio Mode]
        let studio_btn = if self.studio_mode {
            egui::Button::new(
                RichText::new("Studio Mode")
                    .color(Color32::WHITE)
                    .strong()
                    .size(12.0),
            )
            .fill(OBS_BLUE_SELECTED)
            .stroke(Stroke::new(1.0_f32, OBS_BLUE_ACCENT))
        } else {
            egui::Button::new(RichText::new("Studio Mode").size(12.0))
        };
        if body_ui
            .add_sized([w, row_h], studio_btn)
            .on_hover_text("Dual Preview / Program mode")
            .clicked()
        {
            self.execute_hotkey_action(HotkeyAction::ToggleStudioMode);
        }

        // Row 4 (Ref Image 1): [Settings]
        if body_ui
            .add_sized(
                [w, row_h],
                egui::Button::new(RichText::new("Settings").size(12.0)),
            )
            .clicked()
        {
            self.show_settings_modal = true;
        }

        // Row 5: compact quick strip [Boost] | [Refresh] | [Account]
        let tri_gap = 4.0_f32;
        let tri_w = ((w - tri_gap * 2.0) / 3.0).floor().max(40.0);
        let tri_last_w = (w - tri_w * 2.0 - tri_gap * 2.0).max(40.0);
        let boost_count = self.boost_cards.len();
        let boost_label = if boost_count > 0 {
            format!("Boost ({boost_count})")
        } else {
            "Boost".to_string()
        };
        let boost_active = self.has_active_boost();

        body_ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = tri_gap;
            ui.spacing_mut().button_padding = Vec2::new(3.0, 2.0);
            let boost_btn = if boost_active {
                egui::Button::new(
                    RichText::new(&boost_label)
                        .color(STATE_EMERALD)
                        .strong()
                        .size(11.5),
                )
                .fill(Color32::from_rgb(17, 36, 29))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(26, 58, 46)))
            } else {
                egui::Button::new(RichText::new(&boost_label).size(11.5))
            };
            if ui
                .add_sized(Vec2::new(tri_w, DOCK_BUTTON_H), boost_btn)
                .on_hover_text("Boost cards")
                .clicked()
            {
                self.open_boost_cards();
            }
            if ui
                .add_enabled_ui(self.busy_label.is_none(), |ui| {
                    ui.add_sized(
                        Vec2::new(tri_w, DOCK_BUTTON_H),
                        egui::Button::new(RichText::new("Refresh").size(11.5)),
                    )
                })
                .inner
                .on_hover_text("Refresh devices")
                .clicked()
            {
                self.refresh_sources();
            }
            if ui
                .add_sized(
                    Vec2::new(tri_last_w, DOCK_BUTTON_H),
                    egui::Button::new(RichText::new("Account").size(11.5)),
                )
                .on_hover_text("TikTok account")
                .clicked()
            {
                self.show_account_modal = true;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDockViewer;

    impl TabViewer for TestDockViewer {
        type Tab = StudioDockTab;

        fn title(&mut self, tab: &mut Self::Tab) -> egui::WidgetText {
            tab.title().into()
        }

        fn ui(&mut self, _ui: &mut egui::Ui, _tab: &mut Self::Tab) {}
    }

    fn tab_count(state: &DockState<StudioDockTab>, target: StudioDockTab) -> usize {
        state
            .iter_surfaces()
            .flat_map(|surface| surface.iter_all_tabs())
            .filter(|(_, tab)| **tab == target)
            .count()
    }

    #[test]
    fn default_dock_workspace_round_trips_every_panel() {
        let mut state = default_dock_state();
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 900.0))),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            DockArea::new(&mut state).show(ctx, &mut TestDockViewer);
        });
        let saved = serde_json::to_value(&state).expect("dock state should serialize");
        let restored: DockState<StudioDockTab> =
            serde_json::from_value(saved).expect("dock state should deserialize");

        for tab in StudioDockTab::ALL {
            assert_eq!(
                tab_count(&restored, tab),
                1,
                "{tab:?} should be present once"
            );
        }

        let mut profile = crate::obs_model::ObsProfile::default();
        profile.show_preview_panel = false;
        profile.hidden_docks[2] = true;
        profile.show_live_feed = false;
        sync_dock_visibility(&mut state, &profile);
        assert_eq!(tab_count(&state, StudioDockTab::Preview), 0);
        assert_eq!(tab_count(&state, StudioDockTab::AudioMixer), 0);
        assert_eq!(tab_count(&state, StudioDockTab::LiveFeed), 0);

        profile.show_preview_panel = true;
        profile.hidden_docks[2] = false;
        profile.show_live_feed = true;
        sync_dock_visibility(&mut state, &profile);
        assert_eq!(tab_count(&state, StudioDockTab::Preview), 1);
        assert_eq!(tab_count(&state, StudioDockTab::AudioMixer), 1);
        assert_eq!(tab_count(&state, StudioDockTab::LiveFeed), 1);
    }
}
