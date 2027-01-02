use super::*;

pub(in crate::app) struct BrowserSourceInput<'a> {
    pub(in crate::app) id: String,
    pub(in crate::app) name: &'a str,
    pub(in crate::app) raw_url: &'a str,
    pub(in crate::app) width: u32,
    pub(in crate::app) height: u32,
    pub(in crate::app) fps: u32,
    pub(in crate::app) muted: bool,
    pub(in crate::app) custom_css: &'a str,
    pub(in crate::app) canvas_w: f32,
    pub(in crate::app) canvas_h: f32,
}

pub(in crate::app) fn build_browser_source_layer(
    input: BrowserSourceInput<'_>,
) -> Option<ObsLayer> {
    let url = input.raw_url.trim().to_string();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return None;
    }
    let bw = input.width.clamp(16, 1920) as f32;
    let bh = input.height.clamp(16, 1920) as f32;
    let bfps = input.fps.clamp(5, 60);
    let scale = (input.canvas_w / bw).min(input.canvas_h / bh).min(1.0);
    let fit_w = bw * scale;
    let fit_h = bh * scale;
    Some(ObsLayer {
        id: input.id,
        name: if input.name.trim().is_empty() {
            "Browser".into()
        } else {
            input.name.trim().into()
        },
        kind: LayerKind::Browser,
        source_key: url.clone(),
        // Never persist an absolute frame path for Browser layers;
        // preview resolves `_latest.png` from `layer.id` + `userdata_dir()`.
        image_path: String::new(),
        payload: json!({
            "url": url,
            "muted": input.muted,
            "customCss": input.custom_css.trim(),
            "autoFitBounds": false,
        }),
        width: fit_w,
        height: fit_h,
        x: ((input.canvas_w - fit_w) * 0.5).round(),
        y: ((input.canvas_h - fit_h) * 0.5).round(),
        source_width: bw,
        source_height: bh,
        camera_fps: bfps as i32,
        show_cursor: false,
        force_winrt: false,
        ..ObsLayer::default()
    })
}

pub(in crate::app) struct AlertBoxLayerInput<'a> {
    id: String,
    name: &'a str,
    show_follow: bool,
    show_gift: bool,
    show_share: bool,
    duration_sec: f32,
    light_card: bool,
    canvas_w: f32,
    canvas_h: f32,
}

pub(in crate::app) fn build_alert_box_layer(input: AlertBoxLayerInput<'_>) -> ObsLayer {
    let w = (ALERT_BOX_DEFAULT_W as f32 * 0.85)
        .round()
        .min(input.canvas_w);
    let h = (ALERT_BOX_DEFAULT_H as f32 * 0.85)
        .round()
        .min(input.canvas_h);
    ObsLayer {
        id: input.id,
        name: if input.name.trim().is_empty() {
            "Alert Box".into()
        } else {
            input.name.trim().into()
        },
        kind: LayerKind::AlertBox,
        width: w,
        height: h,
        x: ((input.canvas_w - w) * 0.5).round(),
        y: (input.canvas_h * 0.08).round(),
        source_width: ALERT_BOX_DEFAULT_W as f32,
        source_height: ALERT_BOX_DEFAULT_H as f32,
        show_cursor: false,
        force_winrt: false,
        alert_show_follow: input.show_follow,
        alert_show_gift: input.show_gift,
        alert_show_share: input.show_share,
        alert_duration_sec: input.duration_sec.clamp(2.0, 15.0),
        alert_light_card: input.light_card,
        alert_preview_always: false,
        ..ObsLayer::default()
    }
}

// Adapted from OBSBasicSourceSelect::getNewSourceName and setupExistingSource
// (Lain Bailey 2023, Taylor Giampaolo 2025, GPL-2.0-or-later). See docs/PROVENANCE.md.
fn unique_source_name(scenes: &[ObsScene], base: &str) -> String {
    let mut name = base.to_string();
    let mut suffix = 1;
    while scenes
        .iter()
        .flat_map(|s| &s.layers)
        .any(|l| l.name == name)
    {
        suffix += 1;
        name = format!("{base} {suffix}");
    }
    name
}

fn source_copy(
    src: &ObsLayer,
    src_header: Option<&ObsLayer>,
    name: String,
    visible: bool,
) -> ObsLayer {
    let mut copy = duplicate_layer(src, next_unique_id("layer"));
    copy.name = name;
    copy.group_id = None;
    copy.visible = visible;
    copy.x = src.x;
    copy.y = src.y;
    // The copy is ungrouped: bake the source's group transform so it
    // lands where the source is actually drawn, not at raw coordinates.
    reparent_layer_geometry(&mut copy, src_header, None);
    copy
}

fn source_pid(item: &SourceCandidate) -> u64 {
    crate::obs_model::parse_json_u64(&item.payload["pid"])
        .max(crate::obs_model::parse_json_u64(&item.payload["processId"]))
}

// Device scans can reorder rows between selecting a window and clicking Add.
fn selected_source(list: &[SourceCandidate], selection: &Option<(String, u64)>) -> Option<usize> {
    let Some((key, pid)) = selection else {
        return (!list.is_empty()).then_some(0);
    };
    list.iter()
        .position(|item| item.key == *key && (*pid == 0 || source_pid(item) == *pid))
}

impl StudioLiteApp {
    pub(in crate::app) fn ui_modal_add_source(&mut self, ctx: &egui::Context) {
        if !self.show_add_source_modal {
            return;
        }
        if self.add_source_kind == LayerKind::MobileCast
            && (!self.mobile_cast_installed || !is_mobile_casting_installed(&self.project_root))
        {
            if !is_mobile_casting_installed(&self.project_root) {
                self.mobile_cast_installed = false;
            }
            self.show_add_source_modal = false;
            self.hub.open = true;
            return;
        }
        let mut open = self.show_add_source_modal;
        let mut should_close = false;
        let mut confirm_add = false;
        let mut selected_index = None;
        let mut trigger_refresh = false;
        let mut browse_image = false;
        let mut browse_media = false;
        let mut created_generated_id: Option<String> = None;

        let cur_scene_id = self.active_scene().id.clone();
        let other_scenes: Vec<(String, String)> = if self.add_source_kind == LayerKind::NestedScene
        {
            self.profile
                .scenes
                .iter()
                .filter(|s| s.id != cur_scene_id)
                .map(|s| (s.id.clone(), s.name.clone()))
                .collect()
        } else {
            Vec::new()
        };

        let add_src_title = format!("Add {}", self.add_source_kind.obs_name());
        let add_src_icon = ObsIcon::for_layer(self.add_source_kind);
        show_studio_modal(
            ctx,
            "obs_add_source_modal",
            add_src_title,
            Some(add_src_icon),
            428.0,
            &mut open,
            |ui, inner_w| {
                let kind = self.add_source_kind;
                let existing = self
                    .profile
                    .scenes
                    .iter()
                    .flat_map(|scene| {
                        scene
                            .layers
                            .iter()
                            .filter(move |l| {
                                l.kind == kind
                                    && !matches!(
                                        kind,
                                        LayerKind::MobileCast
                                            | LayerKind::AlertBox
                                            | LayerKind::NestedScene
                                            | LayerKind::Group
                                            | LayerKind::ViewerWishes
                                    )
                            })
                            .map(move |l| (l.id.clone(), format!("{} / {}", scene.name, l.name)))
                    })
                    .collect::<Vec<_>>();
                if !existing.is_empty() {
                    let title = existing
                        .iter()
                        .find(|(id, _)| self.copy_source_id.as_ref() == Some(id))
                        .map_or("Create new".to_string(), |(_, label)| {
                            format!("Copy • {label}")
                        });
                    egui::ComboBox::from_id_salt("source_origin")
                        .width(inner_w)
                        .selected_text(title)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.copy_source_id, None, "Create new");
                            for (id, label) in &existing {
                                ui.selectable_value(
                                    &mut self.copy_source_id,
                                    Some(id.clone()),
                                    format!("Copy • {label}"),
                                );
                            }
                        });
                }
                ui.label(RichText::new("Name").color(TEXT_SECONDARY).size(11.5));
                ui.add_space(2.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.add_source_name)
                        .desired_width(inner_w)
                        .margin(Margin::symmetric(10, 6)),
                );

                let can_add = if let Some(id) = &self.copy_source_id {
                    ui.small(
                        "Independent copy. Changes to the original will not affect this source.",
                    );
                    existing.iter().any(|(key, _)| key == id)
                } else {
                    match self.add_source_kind {
                        LayerKind::Image => {
                            ui.add_space(10.0);
                            ui.label(RichText::new("Image File").color(TEXT_SECONDARY).size(11.5));
                            ui.add_space(2.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.add_source_image_path)
                                        .desired_width((inner_w - 82.0).max(160.0))
                                        .margin(Margin::symmetric(10, 6)),
                                );
                                if modal_secondary_button(ui, "Browse").clicked() {
                                    browse_image = true;
                                }
                            });
                            !self.add_source_image_path.trim().is_empty()
                                && Path::new(self.add_source_image_path.trim()).is_file()
                        }
                        LayerKind::Media => {
                            ui.add_space(10.0);
                            ui.label(RichText::new("Local File").color(TEXT_SECONDARY).size(11.5));
                            ui.add_space(2.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.add_source_media_path)
                                        .desired_width((inner_w - 82.0).max(160.0))
                                        .margin(Margin::symmetric(10, 6)),
                                );
                                if modal_secondary_button(ui, "Browse").clicked() {
                                    browse_media = true;
                                }
                            });
                            let path = self.add_source_media_path.trim().trim_matches('"');
                            let valid = !path.is_empty() && Path::new(path).is_file();
                            if !valid && !path.is_empty() {
                                ui.small("File not found. Browse to a local video or audio file.");
                            }
                            valid
                        }
                        LayerKind::Color => {
                            ui.add_space(10.0);
                            ui.label(RichText::new("Color").color(TEXT_SECONDARY).size(11.5));
                            ui.add_space(2.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                ui.color_edit_button_srgba_unmultiplied(&mut self.add_source_color);
                                let [r, g, b, _] = self.add_source_color;
                                ui.label(
                                    RichText::new(format!("#{r:02X}{g:02X}{b:02X}"))
                                        .color(TEXT_SECONDARY)
                                        .size(12.0),
                                );
                            });
                            true
                        }
                        LayerKind::Text => {
                            ui.add_space(10.0);
                            ui.label(RichText::new("Text").color(TEXT_SECONDARY).size(11.5));
                            ui.add_space(2.0);
                            egui::Frame::new()
                                .fill(BG_STAGE)
                                .stroke(Stroke::new(1.0_f32, BORDER_CONTROL))
                                .corner_radius(CornerRadius::same(5))
                                .inner_margin(Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    egui::ScrollArea::vertical()
                                        .id_salt("add_text_source_scroll")
                                        .max_height(100.0)
                                        .auto_shrink([false, true])
                                        .show(ui, |ui| {
                                            ui.add(
                                                egui::TextEdit::multiline(
                                                    &mut self.add_source_text,
                                                )
                                                .desired_rows(3)
                                                .desired_width(f32::INFINITY)
                                                .frame(false),
                                            );
                                        });
                                });
                            true
                        }
                        LayerKind::ImageSlideshow => true,
                        LayerKind::NestedScene => {
                            ui.add_space(10.0);
                            ui.label(RichText::new("Scene").color(TEXT_SECONDARY).size(11.5));
                            ui.add_space(2.0);
                            if other_scenes.is_empty() {
                                egui::Frame::new()
                                    .fill(BG_STAGE)
                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                    .corner_radius(CornerRadius::same(5))
                                    .inner_margin(Margin::symmetric(10, 5))
                                    .show(ui, |ui| {
                                        ui.set_min_size(Vec2::new(
                                            (inner_w - 22.0).max(120.0),
                                            18.0,
                                        ));
                                        ui.label(
                                            RichText::new("No other scenes")
                                                .color(TEXT_MUTED)
                                                .size(12.0),
                                        );
                                    });
                                false
                            } else {
                                if self.add_source_nested_scene_idx >= other_scenes.len() {
                                    self.add_source_nested_scene_idx = 0;
                                }
                                egui::ComboBox::from_id_salt("add_nested_scene_combo")
                                    .selected_text(
                                        &other_scenes[self.add_source_nested_scene_idx].1,
                                    )
                                    .width(inner_w)
                                    .height(260.0)
                                    .show_ui(ui, |ui| {
                                        for (i, (_, sname)) in other_scenes.iter().enumerate() {
                                            ui.selectable_value(
                                                &mut self.add_source_nested_scene_idx,
                                                i,
                                                sname,
                                            );
                                        }
                                    });
                                true
                            }
                        }
                        LayerKind::Browser => {
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("URL (SociaBuzz, Saweria, StreamElements, etc.)")
                                    .color(TEXT_SECONDARY)
                                    .size(11.5),
                            );
                            ui.add_space(2.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut self.add_source_browser_url)
                                    .desired_width(inner_w)
                                    .margin(Margin::symmetric(10, 6)),
                            );
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Width").color(TEXT_SECONDARY).size(11.5));
                                ui.add(
                                    egui::DragValue::new(&mut self.add_source_browser_w)
                                        .range(16..=1920)
                                        .suffix(" px"),
                                );
                                ui.add_space(6.0);
                                ui.label(RichText::new("Height").color(TEXT_SECONDARY).size(11.5));
                                ui.add(
                                    egui::DragValue::new(&mut self.add_source_browser_h)
                                        .range(16..=1920)
                                        .suffix(" px"),
                                );
                                ui.add_space(6.0);
                                ui.label(RichText::new("FPS").color(TEXT_SECONDARY).size(11.5));
                                ui.add(
                                    egui::DragValue::new(&mut self.add_source_browser_fps)
                                        .range(5..=60),
                                );
                            });
                            ui.add_space(6.0);
                            ui.checkbox(&mut self.add_source_browser_muted, "Mute browser audio");
                            ui.small("Paste the overlay link. Alerts stay transparent until you send a test from the provider.");
                            let trimmed = self.add_source_browser_url.trim();
                            trimmed.starts_with("http://") || trimmed.starts_with("https://")
                        }
                        LayerKind::AlertBox => {
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("On-screen Alert Box (separate from Live Feed)")
                                    .color(TEXT_SECONDARY)
                                    .size(11.5),
                            );
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.add_source_alert_follow, "Follow");
                                ui.checkbox(&mut self.add_source_alert_gift, "Gift");
                                ui.checkbox(&mut self.add_source_alert_share, "Share");
                            });
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Display duration")
                                        .color(TEXT_SECONDARY)
                                        .size(11.5),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut self.add_source_alert_duration)
                                        .range(2.0..=15.0)
                                        .speed(0.5)
                                        .suffix(" s"),
                                );
                            });
                            ui.add_space(4.0);
                            ui.checkbox(&mut self.add_source_alert_light, "Light card style");
                            self.add_source_alert_follow
                                || self.add_source_alert_gift
                                || self.add_source_alert_share
                        }
                        LayerKind::MobileCast => {
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("Connection Mode")
                                    .color(TEXT_SECONDARY)
                                    .size(11.5),
                            );
                            ui.add_space(4.0);
                            mobile_connection_mode(
                                ui,
                                &mut self.add_source_mobile_proto,
                                inner_w,
                                self.catalog.bonjour_installed,
                            );
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Cast Receiver Name")
                                    .color(TEXT_SECONDARY)
                                    .size(11.5),
                            );
                            ui.add_space(2.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut self.add_source_mobile_name)
                                    .hint_text(receiver_name(self.add_source_mobile_proto))
                                    .desired_width(inner_w)
                                    .margin(Margin::symmetric(10, 6)),
                            );
                            self.add_source_mobile_proto != 1
                                || self.catalog.bonjour_installed != Some(false)
                        }
                        _ => {
                            let (list, field_lbl, empty_msg) = match self.add_source_kind {
                                LayerKind::Monitor => {
                                    (&self.catalog.monitors, "Display", "No displays found")
                                }
                                LayerKind::Game => {
                                    (&self.catalog.games, "Window", "No games found")
                                }
                                LayerKind::Window => {
                                    (&self.catalog.windows, "Window", "No windows found")
                                }
                                LayerKind::Camera => {
                                    (&self.catalog.cameras, "Device", "No cameras found")
                                }
                                _ => (&self.catalog.monitors, "Source", "No sources found"),
                            };

                            ui.add_space(10.0);
                            ui.label(RichText::new(field_lbl).color(TEXT_SECONDARY).size(11.5));
                            ui.add_space(2.0);

                            let combo_w = (inner_w - 34.0).max(180.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if list.is_empty() {
                                    egui::Frame::new()
                                        .fill(BG_STAGE)
                                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                        .corner_radius(CornerRadius::same(5))
                                        .inner_margin(Margin::symmetric(10, 5))
                                        .show(ui, |ui| {
                                            ui.set_min_size(Vec2::new(
                                                (combo_w - 22.0).max(120.0),
                                                18.0,
                                            ));
                                            ui.label(
                                                RichText::new(empty_msg)
                                                    .color(TEXT_MUTED)
                                                    .size(12.0),
                                            );
                                        });
                                } else {
                                    selected_index =
                                        selected_source(list, &self.add_source_selection);
                                    let previous = selected_index;
                                    egui::ComboBox::from_id_salt("add_source_target_combo")
                                        .selected_text(
                                            selected_index.map_or("Select a source", |i| {
                                                list[i].label.as_str()
                                            }),
                                        )
                                        .width(combo_w)
                                        .height(260.0)
                                        .show_ui(ui, |ui| {
                                            ui.add(
                                                egui::TextEdit::singleline(&mut self.source_search)
                                                    .hint_text("Filter devices and windows"),
                                            );
                                            let filter = self.source_search.trim().to_lowercase();
                                            for (i, item) in list.iter().enumerate() {
                                                if !item.label.to_lowercase().contains(&filter) {
                                                    continue;
                                                }
                                                ui.selectable_value(
                                                    &mut selected_index,
                                                    Some(i),
                                                    &item.label,
                                                );
                                            }
                                        });
                                    if let Some(i) = selected_index
                                        && (self.add_source_selection.is_none()
                                            || selected_index != previous)
                                    {
                                        let item = &list[i];
                                        self.add_source_selection =
                                            Some((item.key.clone(), source_pid(item)));
                                    }
                                }

                                let (ref_rect, ref_resp) =
                                    ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                                let ref_fill = if ref_resp.hovered() {
                                    Color32::from_rgb(38, 46, 64)
                                } else {
                                    BG_SURFACE
                                };
                                ui.painter().rect(
                                    ref_rect,
                                    CornerRadius::same(5),
                                    ref_fill,
                                    Stroke::new(1.0_f32, BORDER_CONTROL),
                                    StrokeKind::Inside,
                                );
                                paint_icon(
                                    ui.painter(),
                                    ref_rect.shrink(4.5),
                                    ObsIcon::Refresh,
                                    if ref_resp.hovered() {
                                        Color32::WHITE
                                    } else {
                                        ICON_IDLE
                                    },
                                );
                                if ref_resp.on_hover_text("Refresh").clicked() {
                                    trigger_refresh = true;
                                }
                            });
                            if matches!(self.add_source_kind, LayerKind::Game | LayerKind::Window) {
                                ui.add_space(10.0);
                                let label = if self.add_source_kind == LayerKind::Game {
                                    "Capture Game Audio"
                                } else {
                                    "Capture Window Audio"
                                };
                                ui.add_enabled(
                                    self.catalog.app_audio_supported,
                                    egui::Checkbox::new(&mut self.add_source_capture_audio, label),
                                )
                                .on_disabled_hover_text(
                                    "Application audio capture is unavailable.",
                                );
                                ui.add_space(3.0);
                                if self.add_source_capture_audio
                                    && self.profile.audio_channels.iter().any(|ch| {
                                        ch.kind == AudioChannelKind::Speaker
                                            && !ch.muted
                                            && ch.volume > 0.0
                                    })
                                {
                                    ui.label(RichText::new("Desktop Audio is active. Mute it in the mixer if it captures the same sound.").size(11.5).color(STATE_AMBER));
                                } else {
                                    ui.small("Leave off if Desktop Audio already captures this app. Enable for a separate mixer channel.");
                                }
                            }
                            if self.add_source_kind == LayerKind::Camera {
                                ui.add_space(8.0);
                                ui.label("Capture mode");
                                ui.horizontal_wrapped(|ui| {
                                    for (w, h, hz) in [
                                        (1280, 720, 30),
                                        (1280, 720, 60),
                                        (1920, 1080, 30),
                                        (1920, 1080, 60),
                                    ] {
                                        ui.selectable_value(
                                            &mut self.camera_mode,
                                            (w, h, hz),
                                            format!("{h}p{hz}"),
                                        );
                                    }
                                });
                                ui.small("Choose a mode supported by your camera. For a busy device, close other camera apps and refresh.");
                                camera_privacy_hint(ui);
                            }
                            selected_index.is_some()
                        }
                    }
                };
                ui.checkbox(&mut self.add_visible, "Make source visible");
                modal_footer_sep(ui, inner_w);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if modal_primary_button(ui, "Add", can_add).clicked() && can_add {
                        confirm_add = true;
                    }
                    if modal_secondary_button(ui, "Cancel").clicked() {
                        should_close = true;
                    }
                });
            },
        );

        if trigger_refresh {
            if self.add_source_kind == LayerKind::Camera {
                self.refresh_sources_with_cameras();
            } else {
                self.refresh_sources();
            }
        }
        if browse_image {
            self.spawn_native_image_picker(None);
        }
        if browse_media {
            self.spawn_native_media_picker(None);
        }

        if confirm_add {
            let base = self.add_source_name.trim();
            let base = if base.is_empty() {
                self.add_source_kind.obs_name()
            } else {
                base
            };
            self.add_source_name = unique_source_name(&self.profile.scenes, base);
        }
        if confirm_add && let Some(id) = &self.copy_source_id {
            if let Some((src, src_header)) = self.profile.scenes.iter().find_map(|scene| {
                let src = scene
                    .layers
                    .iter()
                    .find(|l| &l.id == id && l.kind == self.add_source_kind)?;
                let header = src.group_id.as_deref().and_then(|gid| {
                    scene
                        .layers
                        .iter()
                        .find(|l| l.id == gid && l.kind == LayerKind::Group)
                });
                Some((src, header))
            }) {
                let copy = source_copy(
                    src,
                    src_header,
                    self.add_source_name.clone(),
                    self.add_visible,
                );
                let key = copy.id.clone();
                if matches!(copy.kind, LayerKind::Color | LayerKind::Text) {
                    created_generated_id = Some(key.clone());
                }
                self.active_scene_mut().layers.push(copy);
                self.selected_layer_id = Some(key);
                self.mark_scene_dirty();
                should_close = true;
            }
        } else if confirm_add {
            let cw = self.profile.width as f32;
            let ch = self.profile.height as f32;
            match self.add_source_kind {
                LayerKind::Browser => {
                    let id = next_unique_id("browser");
                    if let Some(layer) = build_browser_source_layer(BrowserSourceInput {
                        id: id.clone(),
                        name: &self.add_source_name,
                        raw_url: &self.add_source_browser_url,
                        width: self.add_source_browser_w,
                        height: self.add_source_browser_h,
                        fps: self.add_source_browser_fps,
                        muted: self.add_source_browser_muted,
                        custom_css: &self.add_source_browser_css,
                        canvas_w: cw,
                        canvas_h: ch,
                    }) {
                        let layer = ObsLayer {
                            visible: self.add_visible,
                            ..layer
                        };
                        self.active_scene_mut().layers.push(layer);
                        if self.add_visible {
                            self.browser_loading_layers
                                .insert(id.clone(), Instant::now());
                        }
                        self.selected_layer_id = Some(id);
                        self.add_source_browser_url.clear();
                        self.add_source_browser_css.clear();
                        self.mark_scene_dirty();
                        if !self.studio_mode {
                            self.trigger_scene_sync();
                        }
                        should_close = true;
                    }
                }
                LayerKind::AlertBox => {
                    let id = next_unique_id("alert");
                    let layer = build_alert_box_layer(AlertBoxLayerInput {
                        id: id.clone(),
                        name: &self.add_source_name,
                        show_follow: self.add_source_alert_follow,
                        show_gift: self.add_source_alert_gift,
                        show_share: self.add_source_alert_share,
                        duration_sec: self.add_source_alert_duration,
                        light_card: self.add_source_alert_light,
                        canvas_w: cw,
                        canvas_h: ch,
                    });
                    let layer = ObsLayer {
                        visible: self.add_visible,
                        ..layer
                    };
                    self.active_scene_mut().layers.push(layer);
                    // The alert tick creates the first asset before scene sync.
                    let test_kind = if self.add_source_alert_follow {
                        LiveFeedKind::Follow
                    } else if self.add_source_alert_gift {
                        LiveFeedKind::Gift
                    } else {
                        LiveFeedKind::Share
                    };
                    if self.add_visible {
                        self.trigger_test_alert(&id, test_kind);
                    }
                    self.selected_layer_id = Some(id);
                    self.mark_scene_dirty();
                    should_close = true;
                }
                LayerKind::MobileCast => {
                    if !self.mobile_cast_installed
                        || !is_mobile_casting_installed(&self.project_root)
                    {
                        if !is_mobile_casting_installed(&self.project_root) {
                            self.mobile_cast_installed = false;
                        }
                        self.hub.open = true;
                        should_close = true;
                    } else {
                        let proto = self.add_source_mobile_proto;
                        let cast_name = if self.add_source_mobile_name.trim().is_empty() {
                            receiver_name(proto).to_string()
                        } else {
                            self.add_source_mobile_name.trim().to_string()
                        };
                        let layer = ObsLayer {
                            id: next_unique_id("layer"),
                            name: if self.add_source_name.trim().is_empty() {
                                "Mobile Cast".into()
                            } else {
                                self.add_source_name.trim().into()
                            },
                            kind: LayerKind::MobileCast,
                            source_key: format!("mobile_cast:{proto}:{cast_name}"),
                            payload: json!({
                                "protocol": proto,
                                "castName": cast_name,
                                "monitorType": 3,
                            }),
                            width: (ch * 9.0 / 16.0).min(cw).round(),
                            height: ch,
                            x: ((cw - (ch * 9.0 / 16.0).min(cw)) * 0.5).round(),
                            y: 0.0,
                            source_width: 720.0,
                            source_height: 1280.0,
                            show_cursor: false,
                            force_winrt: false,
                            ..ObsLayer::default()
                        };
                        let id = layer.id.clone();
                        let layer = ObsLayer {
                            visible: self.add_visible,
                            ..layer
                        };
                        self.active_scene_mut().layers.push(layer);
                        self.selected_layer_id = Some(id);
                        if proto == 0 || proto == 1 {
                            self.spawn_mobile_cast_firewall_check(false);
                        }
                        self.mark_scene_dirty();
                        should_close = true;
                    }
                }
                LayerKind::Image => {
                    let p = self.add_source_image_path.trim().to_string();
                    if Path::new(&p).is_file() {
                        let (iw, ih) = image::image_dimensions(&p)
                            .map(|(w, h)| (w as f32, h as f32))
                            .unwrap_or((512.0, 512.0));
                        let disp_w = iw.min(cw * 0.5);
                        let disp_h = (ih * (disp_w / iw.max(1.0))).round();
                        let layer = ObsLayer {
                            id: next_unique_id("layer"),
                            name: if self.add_source_name.trim().is_empty() {
                                "Image".into()
                            } else {
                                self.add_source_name.trim().into()
                            },
                            kind: LayerKind::Image,
                            source_key: p.clone(),
                            payload: json!({ "path": p }),
                            image_path: p,
                            x: ((cw - disp_w) * 0.5).round(),
                            y: ((ch - disp_h) * 0.5).round(),
                            width: disp_w,
                            height: disp_h,
                            source_width: iw,
                            source_height: ih,
                            show_cursor: false,
                            force_winrt: false,
                            ..ObsLayer::default()
                        };
                        let id = layer.id.clone();
                        let layer = ObsLayer {
                            visible: self.add_visible,
                            ..layer
                        };
                        self.active_scene_mut().layers.push(layer);
                        self.selected_layer_id = Some(id);
                        self.mark_scene_dirty();
                        should_close = true;
                    }
                }
                LayerKind::Media => {
                    let p = self
                        .add_source_media_path
                        .trim()
                        .trim_matches('"')
                        .to_string();
                    if Path::new(&p).is_file() {
                        let layer = ObsLayer {
                            id: next_unique_id("layer"),
                            name: if self.add_source_name.trim().is_empty() {
                                "Media Source".into()
                            } else {
                                self.add_source_name.trim().into()
                            },
                            kind: LayerKind::Media,
                            source_key: p.clone(),
                            payload: json!({ "path": p }),
                            media_path: p,
                            width: cw,
                            height: ch,
                            source_width: cw,
                            source_height: ch,
                            show_cursor: false,
                            force_winrt: false,
                            ..ObsLayer::default()
                        };
                        let id = layer.id.clone();
                        let layer = ObsLayer {
                            visible: self.add_visible,
                            ..layer
                        };
                        self.active_scene_mut().layers.push(layer);
                        self.selected_layer_id = Some(id);
                        self.add_source_media_path.clear();
                        self.mark_scene_dirty();
                        if !self.studio_mode {
                            self.trigger_scene_sync();
                        }
                        should_close = true;
                    }
                }
                LayerKind::Color => {
                    let layer = ObsLayer {
                        id: next_unique_id("layer"),
                        name: if self.add_source_name.trim().is_empty() {
                            "Color Source".into()
                        } else {
                            self.add_source_name.trim().into()
                        },
                        kind: LayerKind::Color,
                        color_rgba: self.add_source_color,
                        x: ((cw - 640.0) * 0.5).max(0.0).round(),
                        y: ((ch - 360.0) * 0.5).max(0.0).round(),
                        width: 640.0_f32.min(cw),
                        height: 360.0_f32.min(ch),
                        source_width: 640.0,
                        source_height: 360.0,
                        show_cursor: false,
                        force_winrt: false,
                        ..ObsLayer::default()
                    };
                    let id = layer.id.clone();
                    let layer = ObsLayer {
                        visible: self.add_visible,
                        ..layer
                    };
                    self.active_scene_mut().layers.push(layer);
                    self.selected_layer_id = Some(id.clone());
                    created_generated_id = Some(id);
                    should_close = true;
                }
                LayerKind::Text => {
                    let layer = ObsLayer {
                        id: next_unique_id("layer"),
                        name: if self.add_source_name.trim().is_empty() {
                            "Text (GDI+)".into()
                        } else {
                            self.add_source_name.trim().into()
                        },
                        kind: LayerKind::Text,
                        text_content: self.add_source_text.clone(),
                        x: 80.0,
                        y: 80.0,
                        width: 420.0,
                        height: 96.0,
                        source_width: 420.0,
                        source_height: 96.0,
                        show_cursor: false,
                        force_winrt: false,
                        ..ObsLayer::default()
                    };
                    let id = layer.id.clone();
                    let layer = ObsLayer {
                        visible: self.add_visible,
                        ..layer
                    };
                    self.active_scene_mut().layers.push(layer);
                    self.selected_layer_id = Some(id.clone());
                    created_generated_id = Some(id);
                    should_close = true;
                }
                LayerKind::ImageSlideshow => {
                    let layer = ObsLayer {
                        id: next_unique_id("layer"),
                        name: if self.add_source_name.trim().is_empty() {
                            "Image Slide Show".into()
                        } else {
                            self.add_source_name.trim().into()
                        },
                        kind: LayerKind::ImageSlideshow,
                        x: ((cw - 640.0) * 0.5).max(0.0).round(),
                        y: ((ch - 360.0) * 0.5).max(0.0).round(),
                        width: 640.0_f32.min(cw),
                        height: 360.0_f32.min(ch),
                        source_width: 640.0,
                        source_height: 360.0,
                        show_cursor: false,
                        force_winrt: false,
                        ..ObsLayer::default()
                    };
                    let id = layer.id.clone();
                    let layer = ObsLayer {
                        visible: self.add_visible,
                        ..layer
                    };
                    self.active_scene_mut().layers.push(layer);
                    self.selected_layer_id = Some(id.clone());
                    self.edit_source_layer_id = Some(id);
                    self.mark_scene_dirty();
                    should_close = true;
                }
                LayerKind::NestedScene => {
                    if let Some((sid, sname)) =
                        other_scenes.get(self.add_source_nested_scene_idx).cloned()
                    {
                        let layer = ObsLayer {
                            id: next_unique_id("layer"),
                            name: if self.add_source_name.trim().is_empty() {
                                sname
                            } else {
                                self.add_source_name.trim().into()
                            },
                            kind: LayerKind::NestedScene,
                            nested_scene_id: sid,
                            ..ObsLayer::default()
                        };
                        let id = layer.id.clone();
                        let layer = ObsLayer {
                            visible: self.add_visible,
                            ..layer
                        };
                        self.active_scene_mut().layers.push(layer);
                        self.selected_layer_id = Some(id);
                        self.mark_scene_dirty();
                        should_close = true;
                    }
                }
                _ => {
                    let list = match self.add_source_kind {
                        LayerKind::Monitor => &self.catalog.monitors,
                        LayerKind::Game => &self.catalog.games,
                        LayerKind::Window => &self.catalog.windows,
                        LayerKind::Camera => &self.catalog.cameras,
                        _ => &self.catalog.monitors,
                    };
                    if let Some(cand) = selected_index.and_then(|i| list.get(i)).cloned() {
                        let mut layer = self.layer_from_candidate(cand, &self.add_source_name);
                        if layer.kind == LayerKind::Camera {
                            let (w, h, hz) = self.camera_mode;
                            layer.source_width = w as f32;
                            layer.source_height = h as f32;
                            layer.camera_fps = hz;
                            layer.ratio_locked = false;
                        }
                        if let Some(channel) = self.catalog.source_audio_channel(
                            &layer,
                            &self.profile.audio_channels,
                            self.add_visible && self.add_source_capture_audio,
                            || next_unique_id("aud_app"),
                        ) {
                            self.profile.audio_channels.push(channel);
                        }
                        layer.visible = self.add_visible;
                        self.push_new_layer(layer);
                        should_close = true;
                    }
                }
            }
        }

        if let Some(lid) = created_generated_id {
            self.regenerate_generated_layer_asset(&lid);
            self.mark_scene_dirty();
        }
        if should_close {
            open = false;
        }
        self.show_add_source_modal = open;
    }

    pub(in crate::app) fn ui_modal_source_filters(&mut self, ctx: &egui::Context) {
        let Some(layer_id) = self.edit_source_filters_layer_id.clone() else {
            return;
        };
        let layer_name = self
            .active_scene()
            .layers
            .iter()
            .find(|l| l.id == layer_id)
            .map(|l| layer_display_name(&l.name).to_string())
            .unwrap_or_else(|| "Source".into());

        let mut open = true;
        let mut changed = false;
        let mut browse_lut: Option<(String, String)> = None;

        let mut sel_flt_id = self.selected_visual_filter_id.clone();

        show_studio_modal(
            ctx,
            "obs_source_filters_modal",
            format!("Filters for '{layer_name}'"),
            Some(ObsIcon::Filters),
            572.0,
            &mut open,
            |ui, _inner_w| {
                let Some(layer) = self
                    .active_scene_mut()
                    .layers
                    .iter_mut()
                    .find(|l| l.id == layer_id)
                else {
                    return;
                };

                ui.horizontal_top(|ui| {
                    // Left column: Effect Filters stack + [+] [Trash]
                    ui.vertical(|ui| {
                        ui.set_width(185.0);
                        ui.label(RichText::new("Effect Filters").strong().size(12.0));
                        egui::Frame::new()
                            .fill(BG_STAGE)
                            .stroke(Stroke::new(1.0_f32, BORDER_DOCK))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::same(4))
                            .show(ui, |ui| {
                                ui.set_min_height(210.0);
                                if layer.filters.is_empty() {
                                    ui.label(
                                        RichText::new("No filters").color(TEXT_MUTED).size(11.5),
                                    );
                                }
                                let mut toggle_en = None;
                                for (i, flt) in layer.filters.iter().enumerate() {
                                    let is_sel = sel_flt_id.as_deref() == Some(flt.id.as_str());
                                    ui.horizontal(|ui| {
                                        let eye_icon = if flt.enabled {
                                            ObsIcon::EyeOpen
                                        } else {
                                            ObsIcon::EyeClosed
                                        };
                                        if icon_button(
                                            ui,
                                            eye_icon,
                                            22.0,
                                            if flt.enabled {
                                                TEXT_PRIMARY
                                            } else {
                                                TEXT_MUTED
                                            },
                                            BG_ROW_HOVER,
                                            if flt.enabled { "Disable" } else { "Enable" },
                                        )
                                        .clicked()
                                        {
                                            toggle_en = Some(i);
                                        }
                                        if ui.selectable_label(is_sel, &flt.name).clicked() {
                                            sel_flt_id = Some(flt.id.clone());
                                        }
                                    });
                                }
                                if let Some(i) = toggle_en {
                                    layer.filters[i].enabled = !layer.filters[i].enabled;
                                    changed = true;
                                }
                            });

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let add_flt_id = Id::new("obs_add_vfilter_popup");
                            let add_btn = icon_button(
                                ui,
                                ObsIcon::Plus,
                                26.0,
                                TEXT_PRIMARY,
                                BG_ROW_HOVER,
                                "Add filter",
                            );
                            if add_btn.clicked() {
                                ui.memory_mut(|m| m.toggle_popup(add_flt_id));
                            }
                            let mut add_kind = None;
                            egui::popup_above_or_below_widget(
                                ui,
                                add_flt_id,
                                &add_btn,
                                egui::AboveOrBelow::Above,
                                egui::PopupCloseBehavior::CloseOnClickOutside,
                                |ui| {
                                    ui.set_min_width(160.0);
                                    for kind in VisualFilterKind::ALL {
                                        if ui.button(kind.label()).clicked() {
                                            add_kind = Some(kind);
                                            ui.close_menu();
                                        }
                                    }
                                },
                            );
                            if let Some(kind) = add_kind {
                                let nf = VisualFilterConfig::new(next_unique_id("vflt"), kind);
                                sel_flt_id = Some(nf.id.clone());
                                layer.filters.push(nf);
                                changed = true;
                            }

                            let sel_pos = sel_flt_id
                                .as_deref()
                                .and_then(|sid| layer.filters.iter().position(|f| f.id == sid));
                            if icon_button(
                                ui,
                                ObsIcon::Trash,
                                26.0,
                                if sel_pos.is_some() {
                                    ICON_IDLE
                                } else {
                                    TEXT_MUTED
                                },
                                BG_ROW_HOVER,
                                "Remove filter",
                            )
                            .clicked()
                                && let Some(p) = sel_pos
                            {
                                layer.filters.remove(p);
                                sel_flt_id = layer.filters.first().map(|f| f.id.clone());
                                changed = true;
                            }
                        });
                    });

                    ui.separator();

                    // Right column: live MediaSDK parameters for selected filter
                    ui.vertical(|ui| {
                        ui.set_min_width(330.0);
                        let sel_flt = sel_flt_id
                            .as_deref()
                            .and_then(|sid| layer.filters.iter_mut().find(|f| f.id == sid));
                        let Some(flt) = sel_flt else {
                            ui.label(
                                RichText::new("Select or add a filter")
                                    .color(TEXT_MUTED)
                                    .size(12.0),
                            );
                            return;
                        };
                        ui.label(RichText::new(&flt.name).strong().size(13.0));
                        ui.separator();

                        match flt.kind {
                            VisualFilterKind::ChromaKey => {
                                ui.horizontal(|ui| {
                                    ui.label("Key Color Type (kotak warna = Custom)");
                                    changed |= ui
                                        .color_edit_button_srgba_unmultiplied(&mut flt.color)
                                        .changed();
                                    for (lbl, rgb) in [
                                        ("Green", [0, 255, 0, 255]),
                                        ("Blue", [0, 0, 255, 255]),
                                        ("Magenta", [255, 0, 255, 255]),
                                        ("Hitam", [0, 0, 0, 255]),
                                        ("Putih", [255, 255, 255, 255]),
                                        ("Abu", [128, 128, 128, 255]),
                                        ("Merah", [255, 0, 0, 255]),
                                        ("Cyan", [0, 255, 255, 255]),
                                        ("Kuning", [255, 255, 0, 255]),
                                    ] {
                                        if ui.small_button(lbl).clicked() {
                                            flt.color = rgb;
                                            changed = true;
                                        }
                                    }
                                });
                                ui.label(
                                    RichText::new(
                                        "Pilih warna latar yang mau dihilangkan — \
                                         warna apa pun: hijau/biru/putih/abu/dll, \
                                         atau klik kotak warna buat ambil warna persis (eyedropper). Urutan atur: \
                                         Similarity dulu naikkan pelan-pelan sampai latar hilang lalu berhenti \
                                         (kegedean subjek ikut hilang), Smoothness buat tepi potongan, \
                                         Spill Reduction terakhir buat sisa warna di tepi rambut/bahu.",
                                    )
                                    .color(TEXT_MUTED)
                                    .size(11.0),
                                );
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut flt.similarity, 0.0..=100.0)
                                            .text("Similarity"),
                                    )
                                    .changed();
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut flt.smoothness, 0.0..=100.0)
                                            .text("Smoothness"),
                                    )
                                    .changed();
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut flt.spill, 0.0..=100.0)
                                            .text("Spill Reduction"),
                                    )
                                    .changed();
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut flt.opacity, 0.0..=100.0)
                                            .text("Opacity"),
                                    )
                                    .changed();
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut flt.contrast, -100.0..=100.0)
                                            .text("Contrast"),
                                    )
                                    .changed();
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut flt.brightness, -100.0..=100.0)
                                            .text("Brightness"),
                                    )
                                    .changed();
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut flt.gamma, -100.0..=100.0)
                                            .text("Gamma"),
                                    )
                                    .changed();
                            }
                            VisualFilterKind::ColorCorrection => {
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut flt.gamma, -100.0..=100.0)
                                            .text("Gamma"),
                                    )
                                    .changed();
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut flt.contrast, -100.0..=100.0)
                                            .text("Contrast"),
                                    )
                                    .changed();
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut flt.brightness, -100.0..=100.0)
                                            .text("Brightness"),
                                    )
                                    .changed();
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut flt.saturation, -100.0..=100.0)
                                            .text("Saturation"),
                                    )
                                    .changed();
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut flt.hue_shift, -180.0..=180.0)
                                            .text("Hue Shift"),
                                    )
                                    .changed();
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut flt.opacity, 0.0..=100.0)
                                            .text("Opacity"),
                                    )
                                    .changed();
                            }
                            VisualFilterKind::Sharpen => {
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut flt.sharpness, 0.0..=1.0)
                                            .text("Sharpness"),
                                    )
                                    .changed();
                            }
                            VisualFilterKind::RoundedCorners => {
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut flt.radius, 0.0..=240.0)
                                            .suffix(" px")
                                            .text("Radius"),
                                    )
                                    .changed();
                            }
                            VisualFilterKind::Border => {
                                ui.horizontal(|ui| {
                                    ui.label("Color");
                                    changed |= ui
                                        .color_edit_button_srgba_unmultiplied(&mut flt.color)
                                        .changed();
                                });
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut flt.border_width, 0.0..=48.0)
                                            .suffix(" px")
                                            .text("Width"),
                                    )
                                    .changed();
                            }
                            VisualFilterKind::BackgroundBlur => {
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut flt.blur_amount, 0.0..=40.0)
                                            .suffix(" px")
                                            .text("Blur Strength"),
                                    )
                                    .changed();
                                ui.label(
                                    RichText::new(
                                        "Camera sources only: the person stays sharp, \
                                         only the background is blurred (person segmentation). \
                                         Needs internet on first use to load the segmentation model.",
                                    )
                                    .color(TEXT_MUTED)
                                    .size(11.0),
                                );
                            }
                            VisualFilterKind::ApplyLut => {
                                ui.label("LUT File (.cube / .png)");
                                ui.horizontal(|ui| {
                                    changed |= ui.text_edit_singleline(&mut flt.lut_path).changed();
                                    if ui.button("Browse").clicked() {
                                        browse_lut = Some((layer_id.clone(), flt.id.clone()));
                                    }
                                });
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut flt.lut_amount, 0.0..=1.0)
                                            .text("Amount"),
                                    )
                                    .changed();
                            }
                        }
                    });
                });
            },
        );

        self.selected_visual_filter_id = sel_flt_id;
        if let Some((lid, fid)) = browse_lut {
            self.spawn_native_lut_picker(lid, fid);
        }
        if changed {
            self.mark_scene_dirty();
        }
        if !open {
            self.edit_source_filters_layer_id = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_selection_survives_refresh_but_not_reused_handles() {
        let mut list = parse_hardware_catalog(&json!({"windows": [
            {"hwnd": "10", "pid": 1, "titleName": "scrcpy", "executeName": "explorer.exe"},
            {"hwnd": "11", "pid": 2, "titleName": "scrcpy.exe", "executeName": "cmd.exe"},
            {"hwnd": "12", "pid": "3", "titleName": "Device", "className": "SDL_app", "executeName": "C:\\Tools\\SCRCPY.exe"}
        ]})).windows;
        assert_eq!(
            list.iter()
                .filter(|w| w.label.starts_with("Phone screen"))
                .count(),
            1
        );
        assert!(list[2].label.contains("Device"));
        let selected = Some((list[2].key.clone(), source_pid(&list[2])));
        list.swap(0, 2);
        assert_eq!(selected_source(&list, &selected), Some(0));
        list[0].payload["pid"] = json!(4);
        assert_eq!(selected_source(&list, &selected), None);
        list.remove(0);
        assert_eq!(selected_source(&list, &selected), None);
    }

    #[test]
    fn browser_source_layer_builder_validates_url_clamps_bounds_and_keeps_image_path_empty() {
        assert!(
            build_browser_source_layer(BrowserSourceInput {
                id: "b1".into(),
                name: "",
                raw_url: "javascript:alert(1)",
                width: 800,
                height: 600,
                fps: 30,
                muted: false,
                custom_css: "",
                canvas_w: 1920.0,
                canvas_h: 1080.0,
            })
            .is_none()
        );
        assert!(
            build_browser_source_layer(BrowserSourceInput {
                id: "b2".into(),
                name: "",
                raw_url: "file:///C:/Windows/win.ini",
                width: 800,
                height: 600,
                fps: 30,
                muted: false,
                custom_css: "",
                canvas_w: 1920.0,
                canvas_h: 1080.0,
            })
            .is_none()
        );

        let portrait = build_browser_source_layer(BrowserSourceInput {
            id: "browser_99".into(),
            name: "  ",
            raw_url: "  https://sociabuzz.com/pro/tribe/alert1  ",
            width: 5000,
            height: 5000,
            fps: 120,
            muted: true,
            custom_css: " body { margin: 0; } ",
            canvas_w: 1080.0,
            canvas_h: 1920.0,
        })
        .expect("https browser layer");
        assert_eq!(portrait.name, "Browser");
        assert_eq!(
            portrait.source_key,
            "https://sociabuzz.com/pro/tribe/alert1"
        );
        assert!(portrait.image_path.is_empty());
        assert_eq!(portrait.source_width, 1920.0);
        assert_eq!(portrait.source_height, 1920.0);
        assert_eq!(portrait.width, 1080.0);
        assert_eq!(portrait.height, 1080.0);
        assert_eq!(portrait.y, 420.0);
        assert_eq!(portrait.camera_fps, 60);
        assert_eq!(portrait.payload["muted"], Value::Bool(true));
        assert_eq!(portrait.payload["customCss"], "body { margin: 0; }");
        assert_eq!(portrait.payload["autoFitBounds"], Value::Bool(false));

        let thin_hud = build_browser_source_layer(BrowserSourceInput {
            id: "browser_hud".into(),
            name: "HUD Bar",
            raw_url: "https://example.org/hud",
            width: 980,
            height: 54,
            fps: 60,
            muted: false,
            custom_css: "",
            canvas_w: 1920.0,
            canvas_h: 1080.0,
        })
        .expect("thin HUD browser layer");
        assert_eq!(thin_hud.source_width, 980.0);
        assert_eq!(thin_hud.source_height, 54.0);
        assert_eq!(thin_hud.width, 980.0);
        assert_eq!(thin_hud.height, 54.0);

        let min_clamped = build_browser_source_layer(BrowserSourceInput {
            id: "browser_tiny".into(),
            name: "Tiny",
            raw_url: "https://example.org/tiny",
            width: 4,
            height: 8,
            fps: 30,
            muted: false,
            custom_css: "",
            canvas_w: 1920.0,
            canvas_h: 1080.0,
        })
        .expect("min clamped browser layer");
        assert_eq!(min_clamped.source_width, 16.0);
        assert_eq!(min_clamped.source_height, 16.0);

        // New Browser Sources default to 30 FPS (while still permitting 60 FPS in Properties).
        assert_eq!(crate::app::state::DEFAULT_BROWSER_SOURCE_FPS, 30);
        let default_fps = build_browser_source_layer(BrowserSourceInput {
            id: "browser_default_fps".into(),
            name: "Alerts",
            raw_url: "https://example.org/alerts",
            width: 1920,
            height: 1080,
            fps: crate::app::state::DEFAULT_BROWSER_SOURCE_FPS,
            muted: false,
            custom_css: "",
            canvas_w: 1920.0,
            canvas_h: 1080.0,
        })
        .expect("default fps browser layer");
        assert_eq!(default_fps.camera_fps, 30);
    }

    #[test]
    fn alert_box_layer_builder_clamps_duration_and_centers_horizontally() {
        let layer = build_alert_box_layer(AlertBoxLayerInput {
            id: "alert_1".into(),
            name: " ",
            show_follow: true,
            show_gift: true,
            show_share: false,
            duration_sec: 99.0,
            light_card: true,
            canvas_w: 1920.0,
            canvas_h: 1080.0,
        });
        assert_eq!(layer.name, "Alert Box");
        assert_eq!(layer.kind, LayerKind::AlertBox);
        assert_eq!(layer.alert_duration_sec, 15.0);
        assert!(layer.alert_show_follow);
        assert!(layer.alert_show_gift);
        assert!(!layer.alert_show_share);
        assert!(layer.alert_light_card);
        assert!(!layer.alert_preview_always);
        assert_eq!(layer.x, ((1920.0 - layer.width) * 0.5).round());
    }
}

#[test]
fn copy_is_independent_hidden_and_not_bound_to_previous_group() {
    let original = ObsLayer {
        id: "a".into(),
        name: "Display".into(),
        group_id: Some("old".into()),
        ..Default::default()
    };
    let scenes = [ObsScene {
        id: "scene".into(),
        name: "Main".into(),
        layers: vec![original.clone()],
    }];
    let copy = source_copy(
        &original,
        None,
        unique_source_name(&scenes, "Display"),
        false,
    );
    assert_ne!(copy.id, original.id);
    assert!(!copy.visible && original.visible);
    assert_eq!(copy.group_id, None);
    assert_eq!(copy.name, "Display 2");
    assert_eq!(copy.x, original.x);
    // A source inside a moved group is drawn offset by the header; the
    // ungrouped copy must land at that displayed position, not raw.
    let header = ObsLayer {
        id: "old".into(),
        kind: LayerKind::Group,
        x: 100.0,
        y: 50.0,
        ..Default::default()
    };
    let grouped = ObsLayer {
        x: 200.0,
        y: 150.0,
        ..original.clone()
    };
    let copy = source_copy(&grouped, Some(&header), "Display 3".into(), false);
    assert_eq!((copy.x, copy.y), (300.0, 200.0));
}
