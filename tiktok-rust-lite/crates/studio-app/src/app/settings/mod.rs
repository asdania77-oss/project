use super::*;

mod alert_properties;
mod audio;
mod broadcast;
mod preferences;
mod source_edit;
pub(super) mod sources;

fn camera_privacy_hint(ui: &mut egui::Ui) {
    ui.add(egui::Label::new(RichText::new("Camera light on but showing a crossed-out camera? Check the lens shutter and camera privacy key. Close Lite before testing in Windows Camera.").size(11.5).color(TEXT_SECONDARY)).wrap());
}

fn receiver_name(proto: u8) -> &'static str {
    match proto {
        0 | 2 => "TTLiveStudioAndroid",
        _ => "TTLiveStudioIOS",
    }
}

fn mobile_connection_mode(
    ui: &mut egui::Ui,
    proto: &mut u8,
    width: f32,
    bonjour_installed: Option<bool>,
) -> bool {
    let modes = [
        "Android Wireless",
        "iOS Wireless (AirPlay)",
        "Android Wired (USB)",
        "iOS Wired (USB)",
    ];
    let prev = *proto;
    egui::ComboBox::from_id_salt("mobile_cast_protocol")
        .selected_text(
            modes
                .get(*proto as usize)
                .copied()
                .unwrap_or("Select a mode"),
        )
        .width(width)
        .show_ui(ui, |ui| {
            for id in [1, 3, 0, 2] {
                ui.selectable_value(proto, id, modes[id as usize]);
            }
        });
    let help = match *proto {
        0 => {
            "Use the same Wi-Fi as this PC. In TikTok, tap + > LIVE Studio > Cast > Wireless cast, then select this receiver."
        }
        2 => {
            "Use a USB data cable. In TikTok, tap + > LIVE Studio > Cast > Wired cast and approve the connection. For the USB driver, open Tools > Extension Hub."
        }
        1 if bonjour_installed == Some(false) => {
            ui.hyperlink_to(
                "Download Bonjour from Apple",
                "https://support.apple.com/kb/DL999",
            );
            "AirPlay discovery is unavailable. Install Bonjour and restart TikTok Rust Lite, or select iOS Wired."
        }
        1 => {
            "Keep this source visible in the active scene. On the same local network, open Control Center > Screen Mirroring and select the receiver below. Avoid guest Wi-Fi."
        }
        _ => "Connect with a USB data cable, unlock the iPhone and trust this PC when prompted.",
    };
    ui.add(egui::Label::new(RichText::new(help).color(TEXT_SECONDARY).size(11.5)).wrap());
    *proto != prev
}

impl StudioLiteApp {
    pub(in crate::app) fn ui_modals(&mut self, ctx: &egui::Context) {
        let editing = self
            .edit_source_layer_id
            .as_ref()
            .and_then(|id| self.active_scene().layers.iter().find(|l| &l.id == id))
            .map(|l| l.kind);
        if editing.is_some_and(|kind| !self.source_available(kind))
            || (self.show_add_source_modal && !self.source_available(self.add_source_kind))
        {
            self.edit_source_layer_id = None;
            self.show_add_source_modal = false;
            self.hub.open = true;
        }
        self.ui_extension_hub(ctx);
        self.ui_modal_plugin_properties(ctx);
        self.ui_app_update(ctx);
        self.diagnostics
            .show(ctx, self.is_live, &self.preview_worker.metrics);
        let summary_avatars = self
            .live_report
            .show(ctx, &self.project_root, &self.avatar_textures);
        self.enqueue_live_report_avatars(summary_avatars);
        self.ui_modal_account_and_qr(ctx);
        if !self.ui_wish_dialog(ctx) {
            self.ui_modal_add_source(ctx);
            self.ui_modal_edit_source(ctx);
        }
        self.ui_modal_source_filters(ctx);
        self.ui_modal_add_audio(ctx);
        self.ui_modal_edit_audio(ctx);
        self.ui_modal_audio_filters(ctx);
        self.ui_modal_advanced_audio_properties(ctx);
        self.ui_modal_manage_broadcast(ctx);
        self.ui_modal_obs_import(ctx);
        self.ui_modal_export_scenes(ctx);
        self.ui_modal_boost_cards(ctx);
        self.ui_modal_confirm(ctx);
        self.ui_modal_obs_settings(ctx);
        self.ui_modal_engine_bootstrap(ctx);
        self.ui_modal_unsupported_runtime(ctx);
        self.host_notices.show(ctx);
    }

    pub(in crate::app) fn ui_modal_engine_bootstrap(&mut self, ctx: &egui::Context) {
        if !self.engine_bootstrap_open {
            return;
        }
        let mut open = self.engine_bootstrap_open;
        let mut trigger_check = false;
        let mut trigger_install: Option<EngineReleaseInfo> = None;
        let mut trigger_cancel = false;

        show_studio_modal(
            ctx,
            "obs_engine_bootstrap_modal",
            "TikTok LIVE Engine Setup",
            Some(ObsIcon::Refresh),
            440.0,
            &mut open,
            |ui, _inner_w| {
                ui.label(
                    RichText::new(
                        "Install the core streaming engine from TikTok. Add mobile casting later in Extension Hub.",
                    )
                    .color(TEXT_SECONDARY)
                    .size(12.0),
                );
                ui.add_space(8.0);

                if let Some(prog) = &self.engine_download_progress {
                    let frac = if prog.total_bytes > 0 {
                        (prog.downloaded_bytes as f32 / prog.total_bytes as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .desired_width(ui.available_width())
                            .text(if prog.files_total > 0 {
                                format!(
                                    "{:.0}%  ({}/{})",
                                    frac * 100.0,
                                    prog.files_done,
                                    prog.files_total
                                )
                            } else {
                                prog.stage.clone()
                            }),
                    );
                    ui.add_space(4.0);
                }

                if !self.engine_status_text.is_empty() {
                    ui.label(
                        RichText::new(&self.engine_status_text)
                            .color(TEXT_PRIMARY)
                            .size(11.5),
                    );
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if self.engine_download_inflight {
                        if ui.button("Cancel").clicked() {
                            trigger_cancel = true;
                        }
                    } else if let Some(info) = &self.engine_update_info
                        && info.supported
                    {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!("Download v{}", info.latest.version))
                                        .color(Color32::WHITE)
                                        .strong(),
                                )
                                .fill(OBS_BLUE_SELECTED),
                            )
                            .clicked()
                        {
                            trigger_install = Some(info.latest.clone());
                        }
                    } else if !self.engine_check_inflight && ui.button("Retry").clicked() {
                        trigger_check = true;
                    }
                });
            },
        );

        if trigger_cancel {
            self.engine_download_cancel.store(true, Ordering::SeqCst);
        }
        if trigger_check {
            self.check_engine_updates(true);
        }
        if let Some(rel) = trigger_install {
            self.start_engine_cdn_install(rel, ctx);
        }
        self.engine_bootstrap_open = open || self.engine_download_inflight;
    }

    pub(in crate::app) fn ui_modal_obs_import(&mut self, ctx: &egui::Context) {
        if !self.show_obs_import_modal {
            return;
        }
        let mut open = self.show_obs_import_modal;
        let mut trigger_browse = false;
        let mut trigger_refresh = false;
        let mut trigger_import = false;
        let mut should_close = false;

        show_studio_modal(
            ctx,
            "obs_import_scenes_modal",
            "Import Scenes",
            Some(ObsIcon::Scene),
            480.0,
            &mut open,
            |ui, inner_w| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Detected Scene Collections (OBS Studio & Streamlabs)")
                            .color(TEXT_SECONDARY)
                            .size(11.5),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Refresh").clicked() {
                            trigger_refresh = true;
                        }
                    });
                });
                ui.add_space(4.0);

                if self.obs_import_collections.is_empty() {
                    ui.label(
                        RichText::new(
                            "No local OBS Studio or Streamlabs Desktop collections detected. Use Browse to pick a .json scene collection, Streamlabs .overlay package, or TikTok Rust Lite profile.",
                        )
                        .color(TEXT_MUTED)
                        .size(11.5),
                    );
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("obs_import_collections_list")
                        .max_height(130.0)
                        .show(ui, |ui| {
                            for col in &self.obs_import_collections {
                                let col_path = col.path.to_string_lossy().into_owned();
                                let selected = self.obs_import_selected_path == col_path;
                                let row_label = format!("[{}] {}", col.app.label(), col.name);
                                let resp = ui.selectable_label(selected, row_label);
                                if resp.clicked() {
                                    self.obs_import_selected_path = col_path;
                                    self.obs_import_status = None;
                                }
                            }
                        });
                }

                ui.add_space(8.0);
                ui.label(
                    RichText::new("TikTok Rust Lite / OBS (.json) or Streamlabs (.overlay)")
                        .color(TEXT_SECONDARY)
                        .size(11.5),
                );
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add(
                        egui::TextEdit::singleline(&mut self.obs_import_selected_path)
                            .desired_width((inner_w - 92.0).max(160.0))
                            .margin(Margin::symmetric(8, 6)),
                    );
                    if modal_secondary_button(ui, "Browse...").clicked() {
                        trigger_browse = true;
                    }
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.radio_value(
                        &mut self.obs_import_replace_scenes,
                        false,
                        "Add to existing scenes",
                    );
                    ui.radio_value(
                        &mut self.obs_import_replace_scenes,
                        true,
                        "Replace current scenes",
                    );
                });

                if let Some(status) = &self.obs_import_status {
                    let is_ok = status.starts_with("Imported ");
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(status)
                            .color(if is_ok {
                                Color32::from_rgb(74, 222, 128)
                            } else {
                                Color32::from_rgb(248, 113, 113)
                            })
                            .size(11.5),
                    );
                }

                ui.small("Supports TikTok Rust Lite (.ttls bundle / .json), OBS Studio (.json), and Streamlabs (.json / .overlay). Dual-orientation exports restore both layouts automatically.");
                let can_import = !self.obs_import_selected_path.trim().is_empty()
                    && Path::new(self.obs_import_selected_path.trim()).is_file();
                modal_footer_sep(ui, inner_w);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if modal_primary_button(ui, "Import", can_import).clicked() && can_import {
                        trigger_import = true;
                    }
                    if modal_secondary_button(ui, "Close").clicked() {
                        should_close = true;
                    }
                });
            },
        );

        if trigger_refresh {
            self.obs_import_collections = discover_obs_scene_collections();
        }
        if trigger_browse {
            self.spawn_native_obs_scene_picker();
        }
        if trigger_import {
            let path = PathBuf::from(self.obs_import_selected_path.trim());
            let replace = self.obs_import_replace_scenes;
            match self.import_obs_scene_collection_from_path(&path, replace) {
                Ok(summary) => {
                    if summary.contains("skipped ") {
                        self.obs_import_status = Some(summary);
                    } else {
                        self.obs_import_status = None;
                        should_close = true;
                    }
                }
                Err(err) => {
                    self.obs_import_status = Some(err);
                }
            }
        }
        if should_close || !open {
            self.show_obs_import_modal = false;
        }
    }

    pub(in crate::app) fn ui_modal_export_scenes(&mut self, ctx: &egui::Context) {
        if !self.show_scene_export_modal {
            return;
        }
        let mut open = self.show_scene_export_modal;
        let mut should_close = false;
        let mut trigger_export: Option<SceneExportOptions> = None;

        // Prune any stale IDs if scenes changed while the modal was closed.
        let valid_ids: HashSet<String> = self.profile.scenes.iter().map(|s| s.id.clone()).collect();
        self.scene_export_selected_ids
            .retain(|id| valid_ids.contains(id));

        let selected_ordered: Vec<String> = self
            .profile
            .scenes
            .iter()
            .filter(|s| self.scene_export_selected_ids.contains(&s.id))
            .map(|s| s.id.clone())
            .collect();
        let has_other_layout = self
            .profile
            .other_layout
            .as_ref()
            .is_some_and(|l| !l.scenes.is_empty());
        let other_orient_label = if self.profile.is_portrait {
            "Landscape"
        } else {
            "Portrait"
        };
        let other_count = self
            .profile
            .other_layout
            .as_ref()
            .map_or(0, |l| l.scenes.len());

        let current_opts = SceneExportOptions {
            format: self.scene_export_format,
            selected_scene_ids: selected_ordered.clone(),
            include_other_layout: has_other_layout && self.scene_export_include_other_layout,
            strip_browser_urls: self.scene_export_strip_browser_urls,
        };
        let summary = if selected_ordered.is_empty() {
            SceneExportSummary::default()
        } else {
            summarize_scene_export(&self.profile, &current_opts)
        };

        show_studio_modal(
            ctx,
            "obs_scene_export_modal",
            "Export Scenes",
            Some(ObsIcon::Scene),
            480.0,
            &mut open,
            |ui, inner_w| {
                ui.label(
                    RichText::new("Export Format")
                        .color(TEXT_SECONDARY)
                        .size(11.5),
                );
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    ui.radio_value(
                        &mut self.scene_export_format,
                        SceneExportFormat::PortableBundle,
                        "Portable Bundle (.ttls — includes images, media & LUTs)",
                    );
                });
                ui.horizontal(|ui| {
                    ui.radio_value(
                        &mut self.scene_export_format,
                        SceneExportFormat::Json,
                        "Scene JSON (.json — lightweight, file paths only)",
                    );
                });

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Scenes to Export")
                            .color(TEXT_SECONDARY)
                            .size(11.5),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if ui.small_button("Active Only").clicked() {
                            self.scene_export_selected_ids.clear();
                            if let Some(sc) = self.profile.scenes.get(self.profile.active_scene_idx)
                            {
                                self.scene_export_selected_ids.insert(sc.id.clone());
                            }
                        }
                        if ui.small_button("Select All").clicked() {
                            for sc in &self.profile.scenes {
                                self.scene_export_selected_ids.insert(sc.id.clone());
                            }
                        }
                    });
                });
                ui.add_space(4.0);
                egui::Frame::new()
                    .fill(BG_STAGE)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(5))
                    .inner_margin(Margin::same(6))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("export_scenes_checklist")
                            .max_height(150.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                for (idx, sc) in self.profile.scenes.iter().enumerate() {
                                    let mut checked =
                                        self.scene_export_selected_ids.contains(&sc.id);
                                    let src_cnt = sc
                                        .layers
                                        .iter()
                                        .filter(|l| l.kind != LayerKind::Group)
                                        .count();
                                    let active_tag = if idx == self.profile.active_scene_idx {
                                        " (Active)"
                                    } else {
                                        ""
                                    };
                                    let label = format!(
                                        "{}{} — {} source(s)",
                                        sc.name, active_tag, src_cnt
                                    );
                                    if ui.checkbox(&mut checked, label).changed() {
                                        if checked {
                                            self.scene_export_selected_ids.insert(sc.id.clone());
                                        } else {
                                            self.scene_export_selected_ids.remove(&sc.id);
                                        }
                                    }
                                }
                            });
                    });

                if !summary.auto_included_nested.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "Auto-included nested scene(s): {}",
                            summary.auto_included_nested.join(", ")
                        ))
                        .color(TEXT_MUTED)
                        .size(11.0),
                    );
                }

                ui.add_space(8.0);
                ui.add_enabled_ui(has_other_layout, |ui| {
                    let lbl = if has_other_layout {
                        format!("Include {other_orient_label} layout ({other_count} scene(s))")
                    } else {
                        format!("No {other_orient_label} layout saved")
                    };
                    ui.checkbox(&mut self.scene_export_include_other_layout, lbl);
                });

                let strip_lbl = if summary.browser_url_count > 0 {
                    format!(
                        "Strip Browser Source URLs ({} found — hides SociaBuzz / Saweria alert keys)",
                        summary.browser_url_count
                    )
                } else {
                    "Strip Browser Source URLs (for sharing publicly)".to_string()
                };
                ui.checkbox(&mut self.scene_export_strip_browser_urls, strip_lbl);

                ui.add_space(8.0);
                let size_mb = summary.local_asset_bytes as f64 / (1024.0 * 1024.0);
                let asset_text = if self.scene_export_format == SceneExportFormat::PortableBundle {
                    format!(
                        " · {} file(s) bundled ({size_mb:.1} MB)",
                        summary.local_asset_count
                    )
                } else {
                    format!(
                        " · {} local file path(s) referenced",
                        summary.local_asset_count
                    )
                };
                let total_scenes = summary.scene_count + summary.other_layout_scenes;
                ui.label(
                    RichText::new(format!(
                        "Summary: {total_scenes} scene(s) · {} source(s){asset_text}",
                        summary.layer_count
                    ))
                    .color(TEXT_SECONDARY)
                    .size(11.5),
                );
                if summary.missing_asset_count > 0 {
                    ui.label(
                        RichText::new(format!(
                            "Warning: {} referenced local file(s) were not found on disk and will be skipped.",
                            summary.missing_asset_count
                        ))
                        .color(Color32::from_rgb(251, 191, 36))
                        .size(11.0),
                    );
                }

                if let Some(status) = &self.scene_export_status {
                    ui.add_space(6.0);
                    let is_ok = status.starts_with("Exported ");
                    ui.label(
                        RichText::new(status)
                            .color(if is_ok {
                                Color32::from_rgb(74, 222, 128)
                            } else {
                                Color32::from_rgb(248, 113, 113)
                            })
                            .size(11.5),
                    );
                }

                let can_export = !selected_ordered.is_empty() && !self.scene_export_busy;
                let btn_lbl = if self.scene_export_busy {
                    "Exporting..."
                } else {
                    "Export..."
                };
                modal_footer_sep(ui, inner_w);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if modal_primary_button(ui, btn_lbl, can_export).clicked() && can_export {
                        trigger_export = Some(current_opts.clone());
                    }
                    if modal_secondary_button(ui, "Cancel").clicked() {
                        should_close = true;
                    }
                });
            },
        );

        if let Some(opts) = trigger_export {
            self.export_scenes_with_options(opts);
        }
        if should_close || !open {
            self.show_scene_export_modal = false;
        }
    }

    pub(in crate::app) fn ui_modal_unsupported_runtime(&mut self, ctx: &egui::Context) {
        if !self.show_unsupported_runtime_modal {
            return;
        }
        let Some(detail) = self.runtime_version_unsupported.clone() else {
            self.show_unsupported_runtime_modal = false;
            return;
        };
        let detected = read_staged_package_json_version(&self.project_root)
            .or_else(|| self.engine_version.clone())
            .unwrap_or_else(|| "unknown".into());
        let supported = SUPPORTED_RUNTIME_VERSIONS.join(", ");
        let mut open = self.show_unsupported_runtime_modal;
        let mut close_clicked = false;
        show_studio_modal(
            ctx,
            "obs_unsupported_runtime_modal",
            "Unsupported TikTok LIVE Runtime",
            Some(ObsIcon::Gear),
            440.0,
            &mut open,
            |ui, inner_w| {
                ui.label(
                    RichText::new(detail)
                        .color(Color32::from_rgb(248, 113, 113))
                        .size(12.5),
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!("Detected version: {detected}"))
                        .color(TEXT_PRIMARY)
                        .size(12.0),
                );
                ui.label(
                    RichText::new(format!("Supported version(s): {supported}"))
                        .color(TEXT_SECONDARY)
                        .size(12.0),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Streaming is disabled until a supported TikTok LIVE Studio runtime is staged, to prevent MediaSDK/webcast protocol mismatches.",
                    )
                    .color(TEXT_MUTED)
                    .size(11.5),
                );
                modal_footer_sep(ui, inner_w);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if modal_primary_button(ui, "OK", true).clicked() {
                        close_clicked = true;
                    }
                });
            },
        );
        self.show_unsupported_runtime_modal = open && !close_clicked;
    }

    pub(in crate::app) fn ui_modal_confirm(&mut self, ctx: &egui::Context) {
        let Some(action) = self.pending_confirm.clone() else {
            return;
        };
        let (question, confirm_lbl) = match &action {
            ConfirmAction::EndLive => ("End the live stream?".to_string(), "End Live"),
            ConfirmAction::RemoveScene(idx) => {
                let Some(scene) = self.profile.scenes.get(*idx) else {
                    self.pending_confirm = None;
                    return;
                };
                (format!("Remove {}?", scene.name), "Remove")
            }
            ConfirmAction::ConsumeBoostCard { .. } => ("Use boost card?".to_string(), "Confirm"),
        };
        let mut decided = None;
        egui::Window::new("Confirm")
            .id(Id::new("obs_confirm_modal"))
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(RichText::new(question).color(TEXT_PRIMARY).size(13.0));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let confirm = egui::Button::new(
                        RichText::new(confirm_lbl).color(Color32::WHITE).strong(),
                    )
                    .fill(ACCENT_CRIMSON)
                    .min_size(Vec2::new(88.0, 28.0));
                    if ui.add(confirm).clicked() {
                        decided = Some(true);
                    }
                    if ui
                        .add(egui::Button::new("Cancel").min_size(Vec2::new(72.0, 28.0)))
                        .clicked()
                    {
                        decided = Some(false);
                    }
                });
            });
        match decided {
            Some(true) => {
                self.pending_confirm = None;
                match action {
                    ConfirmAction::EndLive => {
                        if self.is_live {
                            self.stop_live_broadcast();
                        }
                    }
                    ConfirmAction::RemoveScene(idx) => self.remove_scene(idx),
                    ConfirmAction::ConsumeBoostCard { card_id, task_id } => {
                        self.consume_boost_card(card_id, task_id);
                    }
                }
            }
            Some(false) => self.pending_confirm = None,
            None => {}
        }
    }
}
