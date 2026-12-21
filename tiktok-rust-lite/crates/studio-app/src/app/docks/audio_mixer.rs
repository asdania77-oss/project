use super::*;

const STRIP_GAP: f32 = 6.0;
const STRIP_BUTTON: f32 = 24.0;
const VSTRIP_BTN: f32 = 22.0;
const VSTRIP_BTN_GAP: f32 = 1.0;
const SCROLL_BAR: f32 = 6.0;

fn audio_strip_filters_button(
    ui: &mut egui::Ui,
    size: f32,
    active_count: usize,
    total_count: usize,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let has_active = active_count > 0;
    if has_active {
        let fill = if resp.hovered() {
            OBS_BLUE_SELECTED
        } else {
            Color32::from_rgba_unmultiplied(58, 102, 214, 46)
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(4),
            fill,
            Stroke::new(1.0_f32, OBS_BLUE_ACCENT),
            StrokeKind::Inside,
        );
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), BG_ROW_HOVER);
    }

    let icon_fg = if has_active {
        if resp.hovered() {
            Color32::WHITE
        } else {
            Color32::from_rgb(132, 176, 255)
        }
    } else if resp.hovered() {
        Color32::WHITE
    } else {
        ICON_IDLE
    };
    let icon_rect = rect.shrink((size * 0.14).max(2.0));
    paint_icon(ui.painter(), icon_rect, ObsIcon::Filters, icon_fg);

    if has_active {
        let dot_pos = Pos2::new(rect.max.x - 3.5, rect.min.y + 3.5);
        ui.painter().circle_filled(dot_pos, 3.1, BG_DOCK);
        ui.painter().circle_filled(dot_pos, 2.1, STATE_EMERALD);
    }

    let tip = if active_count > 0 {
        format!("Audio Filters ({active_count} active — Noise Gate, Compressor, Gain, Anti-Noise)")
    } else if total_count > 0 {
        format!("Audio Filters ({total_count} bypassed — Noise Gate, Compressor, Gain, Anti-Noise)")
    } else {
        "Audio Filters (Noise Gate, Compressor, Gain, Anti-Noise)".to_string()
    };
    resp.on_hover_text(tip)
}

fn mixer_body(inner: Rect) -> Rect {
    let top = inner.top() + 22.0 + 4.0;
    let bottom = (inner.bottom() - 32.0 - 4.0).max(top + 28.0);
    Rect::from_min_max(
        Pos2::new(inner.left(), top),
        Pos2::new(inner.right(), bottom),
    )
}

struct VerticalStrip {
    frame: Rect,
    name: Rect,
    gain: Rect,
    levels: Rect,
    buttons: Rect,
}

impl VerticalStrip {
    fn size(body: Vec2, count: usize) -> Vec2 {
        let share = (body.x + STRIP_GAP) / count as f32 - STRIP_GAP;
        let width = share.floor().clamp(76.0, 152.0);
        // Keep the floating horizontal scrollbar below the button hit targets.
        let bar = if share < width { SCROLL_BAR + 2.0 } else { 0.0 };
        // Two 4-point insets, 30 points of text, two gaps and the widgets' 48-point minimum.
        let min_height = 8.0 + 30.0 + 4.0 + STRIP_BUTTON + 48.0;
        Vec2::new(width, (body.y - bar).max(min_height))
    }

    fn new(frame: Rect) -> Self {
        let inner = frame.shrink(4.0);
        let row = |top, width, height| {
            Rect::from_min_size(
                Pos2::new(inner.center().x - width * 0.5, top),
                Vec2::new(width, height),
            )
        };
        let name = row(inner.top(), inner.width(), 16.0);
        let gain = row(name.bottom(), inner.width(), 14.0);
        let buttons = row(
            inner.bottom() - STRIP_BUTTON,
            3.0 * VSTRIP_BTN + 2.0 * VSTRIP_BTN_GAP,
            STRIP_BUTTON,
        );
        // Stereo meter (16) and fader (20) share the remaining height.
        let levels = row(
            gain.bottom() + 2.0,
            16.0 + STRIP_GAP + 20.0,
            buttons.top() - gain.bottom() - 4.0,
        );
        Self {
            frame,
            name,
            gain,
            levels,
            buttons,
        }
    }
}

#[test]
fn vertical_mixer_geometry() {
    for (width, height, count, scroll) in [
        (528.0, 247.0, 2, false),
        (528.0, 247.0, 6, false),
        (528.0, 247.0, 7, true),
        (240.0, 206.0, 5, true),
        (360.0, 366.0, 3, false),
    ] {
        let dock = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height));
        let inner = dock.shrink(8.0);
        let body = mixer_body(inner);
        assert!(body.top() >= inner.top() + 22.0);
        assert!(body.bottom() <= inner.bottom() - 32.0);
        let size = VerticalStrip::size(body.size(), count);
        let strip = VerticalStrip::new(Rect::from_min_size(body.min, size));
        assert!(body.contains_rect(strip.frame));
        for row in [strip.name, strip.gain, strip.levels, strip.buttons] {
            assert!(strip.frame.contains_rect(row));
        }
        assert!(strip.name.bottom() <= strip.gain.top());
        assert!(strip.gain.bottom() < strip.levels.top());
        assert!(strip.levels.height() >= 48.0 && strip.levels.width() >= 42.0);
        assert!(strip.levels.bottom() < strip.buttons.top());
        assert!(strip.buttons.height() >= 24.0 && strip.buttons.width() >= 54.0);
        let total = (size.x + STRIP_GAP) * count as f32 - STRIP_GAP;
        if scroll {
            assert!(total > body.width());
            assert!(strip.frame.bottom() + SCROLL_BAR <= body.bottom());
        } else {
            assert!(total <= body.width());
            assert_eq!(strip.frame.bottom(), body.bottom());
        }
    }
}

impl StudioLiteApp {
    pub(in crate::app) fn toggle_mixer_layout(&mut self) {
        self.profile.mixer_layout = match self.profile.mixer_layout {
            AudioMixerLayout::Horizontal => AudioMixerLayout::Vertical,
            AudioMixerLayout::Vertical => AudioMixerLayout::Horizontal,
        };
        self.save_profile();
    }

    pub(in crate::app) fn ui_dock_audio_mixer(&mut self, ui: &mut egui::Ui, inner_rect: Rect) {
        let hidden_count = self
            .profile
            .audio_channels
            .iter()
            .filter(|c| c.hidden)
            .count();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Audio Mixer")
                    .color(TEXT_PRIMARY)
                    .strong()
                    .size(12.5),
            );
            if hidden_count > 0 {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{hidden_count} hidden"))
                            .color(TEXT_MUTED)
                            .size(10.5),
                    );
                });
            }
        });

        let body_rect = mixer_body(inner_rect);
        let header_line_y = body_rect.top() - 4.0;
        let footer_line_y = body_rect.bottom() + 4.0;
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

        let mut updated_idx = None;
        let mut open_filters_idx = None;
        let mut menu_action: Option<(usize, AudioMenuAction)> = None;
        let mut rename_done: Option<(String, bool)> = None;
        let has_clip = self.audio_filter_clipboard.is_some();
        let vertical_layout = self.profile.mixer_layout == AudioMixerLayout::Vertical;

        let mut body_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(body_rect)
                .layout(Layout::top_down(Align::LEFT)),
        );

        let visible_count = self
            .profile
            .audio_channels
            .iter()
            .filter(|c| !c.hidden)
            .count();

        if visible_count == 0 {
            body_ui.add_space(6.0);
            body_ui.label(
                RichText::new("No active audio")
                    .color(TEXT_MUTED)
                    .size(12.0),
            );
        } else if vertical_layout {
            let size = VerticalStrip::size(body_rect.size(), visible_count);
            body_ui.set_clip_rect(body_ui.clip_rect().intersect(body_rect));
            body_ui.spacing_mut().scroll.floating = true;
            body_ui.spacing_mut().scroll.bar_width = SCROLL_BAR;
            egui::ScrollArea::new([true, size.y > body_rect.height()])
                .id_salt("obs_audio_mixer_hscroll")
                .auto_shrink([false, false])
                .show(&mut body_ui, |ui| {
                    ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.x = STRIP_GAP;
                        for (idx, ch) in self.profile.audio_channels.iter_mut().enumerate() {
                            if ch.hidden {
                                continue;
                            }
                            let peaks = self.audio_peaks.get(&ch.id).copied().unwrap_or([0.0, 0.0]);
                            let (frame, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                            let strip = VerticalStrip::new(frame);
                            ui.painter().rect(
                                strip.frame,
                                CornerRadius::same(4),
                                Color32::from_rgb(23, 28, 37),
                                Stroke::new(1.0_f32, BORDER_SUBTLE),
                                egui::StrokeKind::Inside,
                            );
                            let row = |rect| {
                                egui::UiBuilder::new()
                                    .max_rect(rect)
                                    .layout(Layout::left_to_right(Align::Center))
                            };
                            let mut title = ui.new_child(row(strip.name));
                            title.add(
                                egui::Label::new(
                                    RichText::new(&ch.name).color(TEXT_PRIMARY).size(11.0),
                                )
                                .truncate(),
                            );
                            ui.painter().text(
                                strip.gain.center(),
                                egui::Align2::CENTER_CENTER,
                                linear_gain_to_db_label(ch.volume, ch.muted),
                                FontId::proportional(10.0),
                                TEXT_SECONDARY,
                            );
                            let mut levels = ui.new_child(row(strip.levels));
                            let h = strip.levels.height();
                            paint_obs_db_meter_vertical(
                                &mut levels,
                                h,
                                peaks[0],
                                peaks[1],
                                ch.muted,
                            );
                            if obs_vertical_fader(
                                &mut levels,
                                h,
                                &mut ch.volume,
                                ch.muted,
                                ch.locked,
                            ) {
                                updated_idx = Some(idx);
                            }
                            let mut buttons = ui.new_child(row(strip.buttons));
                            let ui = &mut buttons;
                            ui.spacing_mut().item_spacing.x = VSTRIP_BTN_GAP;
                            let mute_icon = if ch.muted {
                                ObsIcon::SpeakerMuted
                            } else {
                                ObsIcon::SpeakerOn
                            };
                            let mute_col = if ch.muted { STATE_RED } else { TEXT_PRIMARY };
                            if icon_button(
                                ui,
                                mute_icon,
                                VSTRIP_BTN,
                                mute_col,
                                BG_ROW_HOVER,
                                if ch.muted { "Unmute" } else { "Mute" },
                            )
                            .clicked()
                            {
                                ch.muted = !ch.muted;
                                updated_idx = Some(idx);
                            }
                            if audio_strip_filters_button(
                                ui,
                                VSTRIP_BTN,
                                ch.enabled_audio_filter_count(),
                                ch.total_audio_filter_count(),
                            )
                            .clicked()
                            {
                                open_filters_idx = Some(idx);
                            }
                            let dots_id = Id::new(("aud_v_dots", &ch.id));
                            let dots_resp = icon_button(
                                ui,
                                ObsIcon::DotsVertical,
                                VSTRIP_BTN,
                                ICON_IDLE,
                                BG_ROW_HOVER,
                                "Select Device & Noise Suppression",
                            );
                            if dots_resp.clicked() {
                                ui.memory_mut(|m| m.toggle_popup(dots_id));
                            }
                            egui::popup_above_or_below_widget(
                                ui,
                                dots_id,
                                &dots_resp,
                                egui::AboveOrBelow::Above,
                                egui::PopupCloseBehavior::CloseOnClickOutside,
                                |ui| {
                                    if let Some(act) = audio_dots_menu_items(
                                        ui,
                                        ch,
                                        has_clip,
                                        hidden_count,
                                        vertical_layout,
                                    ) {
                                        menu_action = Some((idx, act));
                                    }
                                },
                            );
                        }
                    });
                });
        } else {
            egui::ScrollArea::vertical()
                .id_salt("obs_audio_mixer_scroll")
                .max_height(body_rect.height())
                .show(&mut body_ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let mut rendered_any = false;
                    for (idx, ch) in self.profile.audio_channels.iter_mut().enumerate() {
                        if ch.hidden {
                            continue;
                        }
                        if rendered_any {
                            let sep_y = ui.cursor().min.y + 1.0;
                            ui.painter().line_segment(
                                [
                                    Pos2::new(ui.max_rect().min.x, sep_y),
                                    Pos2::new(ui.max_rect().max.x, sep_y),
                                ],
                                Stroke::new(1.0_f32, BORDER_SUBTLE),
                            );
                            ui.add_space(4.0);
                        }
                        rendered_any = true;
                        let peaks = self.audio_peaks.get(&ch.id).copied().unwrap_or([0.0, 0.0]);
                        let renaming_this = self.audio_rename_id.as_deref() == Some(ch.id.as_str());

                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            // Top row: Channel name left, calibrated dB readout right (Ref Image 1 & 2)
                            ui.horizontal(|ui| {
                                if renaming_this {
                                    let edit = ui.add(
                                        egui::TextEdit::singleline(&mut self.audio_rename_buf)
                                            .desired_width(130.0)
                                            .font(FontId::proportional(11.5)),
                                    );
                                    if self.audio_rename_needs_focus {
                                        edit.request_focus();
                                        self.audio_rename_needs_focus = false;
                                    } else if edit.lost_focus() {
                                        let cancel = ui.input(|i| i.key_pressed(egui::Key::Escape));
                                        rename_done = Some((ch.id.clone(), !cancel));
                                    }
                                } else {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&ch.name).color(TEXT_PRIMARY).size(11.5),
                                        )
                                        .truncate(),
                                    );
                                    if ch.locked {
                                        ui.label(
                                            RichText::new("[Locked]").color(STATE_AMBER).size(9.5),
                                        );
                                    }
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(linear_gain_to_db_label(ch.volume, ch.muted))
                                            .size(11.0)
                                            .color(TEXT_SECONDARY),
                                    );
                                });
                            });

                            // Meter row: `⋮` icon left + calibrated green/amber/red stereo dB meter with ruler
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                let dots_id = Id::new(("aud_h_dots", &ch.id));
                                let dots_resp = icon_button(
                                    ui,
                                    ObsIcon::DotsVertical,
                                    24.0,
                                    ICON_IDLE,
                                    BG_ROW_HOVER,
                                    "Select Device & Noise Suppression",
                                );
                                if dots_resp.clicked() {
                                    ui.memory_mut(|m| m.toggle_popup(dots_id));
                                }
                                egui::popup_above_or_below_widget(
                                    ui,
                                    dots_id,
                                    &dots_resp,
                                    egui::AboveOrBelow::Above,
                                    egui::PopupCloseBehavior::CloseOnClickOutside,
                                    |ui| {
                                        if let Some(act) = audio_dots_menu_items(
                                            ui,
                                            ch,
                                            has_clip,
                                            hidden_count,
                                            vertical_layout,
                                        ) {
                                            menu_action = Some((idx, act));
                                        }
                                    },
                                );
                                if audio_strip_filters_button(
                                    ui,
                                    24.0,
                                    ch.enabled_audio_filter_count(),
                                    ch.total_audio_filter_count(),
                                )
                                .clicked()
                                {
                                    open_filters_idx = Some(idx);
                                }
                                paint_obs_db_meter_horizontal(ui, peaks[0], peaks[1], ch.muted);
                            });

                            // Fader row: Speaker mute button left + OBS blue fader rail
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                let mute_icon = if ch.muted {
                                    ObsIcon::SpeakerMuted
                                } else {
                                    ObsIcon::SpeakerOn
                                };
                                let mute_col = if ch.muted { STATE_RED } else { TEXT_PRIMARY };
                                if icon_button(
                                    ui,
                                    mute_icon,
                                    24.0,
                                    mute_col,
                                    BG_ROW_HOVER,
                                    if ch.muted { "Unmute" } else { "Mute" },
                                )
                                .clicked()
                                {
                                    ch.muted = !ch.muted;
                                    updated_idx = Some(idx);
                                }
                                if obs_horizontal_fader(ui, &mut ch.volume, ch.muted, ch.locked) {
                                    updated_idx = Some(idx);
                                }
                            });
                        });
                    }

                    // Dedicated Audio Mixer strip for Mobile Cast and Media sources in the active scene
                    let active_scene_idx = self
                        .profile
                        .active_scene_idx
                        .min(self.profile.scenes.len().saturating_sub(1));
                    let mut updated_visual_audio: Option<(String, f32, bool, u8)> = None;
                    if let Some(scene) = self.profile.scenes.get_mut(active_scene_idx) {
                        for layer in &mut scene.layers {
                            if !matches!(layer.kind, LayerKind::MobileCast | LayerKind::Media) {
                                continue;
                            }
                            if rendered_any {
                                let sep_y = ui.cursor().min.y + 1.0;
                                ui.painter().line_segment(
                                    [
                                        Pos2::new(ui.max_rect().min.x, sep_y),
                                        Pos2::new(ui.max_rect().max.x, sep_y),
                                    ],
                                    Stroke::new(1.0_f32, BORDER_SUBTLE),
                                );
                                ui.add_space(4.0);
                            }
                            rendered_any = true;
                            let is_media = layer.kind == LayerKind::Media;
                            let mut vol = if is_media {
                                layer.media_volume
                            } else {
                                layer
                                    .payload
                                    .get("volume")
                                    .and_then(Value::as_f64)
                                    .unwrap_or(1.0) as f32
                            };
                            let mut muted = if is_media {
                                layer.media_muted
                            } else {
                                layer
                                    .payload
                                    .get("muted")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false)
                            };
                            let default_mon = if is_media { 1_u8 } else { 3_u8 };
                            let mut mon = layer
                                .payload
                                .get("monitorType")
                                .and_then(Value::as_u64)
                                .map(|v| v.clamp(1, 3) as u8)
                                .unwrap_or(default_mon);
                            let mut changed = false;

                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&layer.name)
                                                .color(TEXT_PRIMARY)
                                                .size(11.5),
                                        )
                                        .truncate(),
                                    );
                                    let mon_lbl = match mon {
                                        1 => "Stream",
                                        2 => "PC Only",
                                        _ => "Stream+PC",
                                    };
                                    if ui
                                        .small_button(mon_lbl)
                                        .on_hover_text(
                                            "Audio monitoring: Stream+PC, PC Only (avoids echo if Desktop Audio captures your monitoring output), or Stream Only",
                                        )
                                        .clicked()
                                    {
                                        mon = match mon {
                                            3 => 2,
                                            2 => 1,
                                            _ => 3,
                                        };
                                        changed = true;
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(linear_gain_to_db_label(vol, muted))
                                                .size(11.0)
                                                .color(TEXT_SECONDARY),
                                        );
                                    });
                                });
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    let mute_icon = if muted {
                                        ObsIcon::SpeakerMuted
                                    } else {
                                        ObsIcon::SpeakerOn
                                    };
                                    let mute_col = if muted { STATE_RED } else { TEXT_PRIMARY };
                                    if icon_button(
                                        ui,
                                        mute_icon,
                                        24.0,
                                        mute_col,
                                        BG_ROW_HOVER,
                                        if muted { "Unmute" } else { "Mute" },
                                    )
                                    .clicked()
                                    {
                                        muted = !muted;
                                        changed = true;
                                    }
                                    if obs_horizontal_fader(ui, &mut vol, muted, false) {
                                        changed = true;
                                    }
                                });
                            });

                            if changed {
                                if is_media {
                                    layer.media_volume = vol;
                                    layer.media_muted = muted;
                                }
                                if !layer.payload.is_object() {
                                    layer.payload = json!({});
                                }
                                if let Some(obj) = layer.payload.as_object_mut() {
                                    obj.insert("volume".into(), json!(vol));
                                    obj.insert("muted".into(), json!(muted));
                                    obj.insert("monitorType".into(), json!(mon));
                                }
                                updated_visual_audio = Some((layer.id.clone(), vol, muted, mon));
                            }
                        }
                    }
                    if let Some((lid, vol, muted, mon)) = updated_visual_audio {
                        if let Some(client) = self.bridge.clone() {
                            thread::spawn(move || {
                                let _ = client.call(
                                    "mediasdk.setVisualAudio",
                                    json!({
                                        "clientId": lid,
                                        "volume": vol,
                                        "muted": muted,
                                        "monitorType": mon,
                                    }),
                                    Duration::from_secs(4),
                                );
                            });
                        }
                        self.save_profile();
                    }
                });
        }

        if let Some((aid, apply)) = rename_done {
            let trimmed = self.audio_rename_buf.trim().to_string();
            if apply
                && !trimmed.is_empty()
                && let Some(ch) = self.profile.audio_channels.iter_mut().find(|c| c.id == aid)
            {
                ch.name = trimmed;
                self.save_profile();
            }
            self.audio_rename_id = None;
        }
        if let Some(idx) = updated_idx
            && let Some(ch) = self.profile.audio_channels.get(idx).cloned()
        {
            self.push_single_audio_channel(&ch);
            self.save_profile();
        }
        if let Some(idx) = open_filters_idx {
            menu_action = Some((idx, AudioMenuAction::OpenFilters));
        }
        if let Some((idx, act)) = menu_action {
            ui.memory_mut(|m| m.close_popup());
            match act {
                AudioMenuAction::ToggleLockVolume => {
                    if let Some(ch) = self.profile.audio_channels.get_mut(idx) {
                        ch.locked = !ch.locked;
                        self.save_profile();
                    }
                }
                AudioMenuAction::UnhideAll => {
                    for c in &mut self.profile.audio_channels {
                        c.hidden = false;
                    }
                    self.save_profile();
                }
                AudioMenuAction::Hide => {
                    if let Some(ch) = self.profile.audio_channels.get_mut(idx) {
                        ch.hidden = true;
                        self.save_profile();
                    }
                }
                AudioMenuAction::Rename => {
                    if let Some(ch) = self.profile.audio_channels.get(idx) {
                        self.audio_rename_id = Some(ch.id.clone());
                        self.audio_rename_buf = ch.name.clone();
                        self.audio_rename_needs_focus = true;
                    }
                }
                AudioMenuAction::CopyFilters => {
                    if let Some(ch) = self.profile.audio_channels.get(idx) {
                        self.audio_filter_clipboard = Some(ch.copy_filters());
                    }
                }
                AudioMenuAction::PasteFilters => {
                    if let Some(clip) = self.audio_filter_clipboard.clone()
                        && let Some(ch) = self.profile.audio_channels.get_mut(idx)
                    {
                        let prev_lyrax = (ch.needs_lyrax_dsp(), ch.has_configured_lyrax_dsp());
                        ch.paste_filters(&clip);
                        let lyrax_changed = ch.kind == AudioChannelKind::Mic
                            && (ch.needs_lyrax_dsp(), ch.has_configured_lyrax_dsp()) != prev_lyrax;
                        let cloned = ch.clone();
                        self.push_single_audio_channel(&cloned);
                        if lyrax_changed {
                            self.mark_scene_dirty();
                        }
                        self.save_profile();
                    }
                }
                AudioMenuAction::ToggleVerticalLayout => self.toggle_mixer_layout(),
                AudioMenuAction::OpenFilters => {
                    if let Some(ch) = self.profile.audio_channels.get_mut(idx) {
                        ch.ensure_audio_filters_migrated();
                        let cid = ch.id.clone();
                        let first_flt = ch.filters.first().map(|f| f.id.clone());
                        if !self
                            .selected_audio_filter_id
                            .as_deref()
                            .is_some_and(|sid| ch.filters.iter().any(|f| f.id == sid))
                        {
                            self.selected_audio_filter_id = first_flt;
                        }
                        self.edit_audio_filters_channel_id = Some(cid);
                    }
                }
                AudioMenuAction::OpenProperties => {
                    if let Some(ch) = self.profile.audio_channels.get(idx) {
                        self.edit_audio_channel_id = Some(ch.id.clone());
                    }
                }
                AudioMenuAction::OpenAdvancedAudioProperties => {
                    self.show_advanced_audio_modal = true;
                }
                AudioMenuAction::Remove => {
                    if idx < self.profile.audio_channels.len() {
                        self.profile.audio_channels.remove(idx);
                        self.mark_scene_dirty();
                    }
                }
            }
        }

        // Bottom Audio Mixer toolbar: [Gear] Advanced Audio Properties + [⋮] Global Mixer Menu + [+] Add Audio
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
            ObsIcon::Gear,
            26.0,
            ICON_IDLE,
            BG_ROW_HOVER,
            "Advanced Audio Properties",
        )
        .clicked()
        {
            self.show_advanced_audio_modal = true;
        }
        let global_dots_id = Id::new("obs_mixer_global_menu");
        let global_dots_resp = icon_button(
            &mut footer_ui,
            ObsIcon::DotsVertical,
            26.0,
            ICON_IDLE,
            BG_ROW_HOVER,
            "Mixer options",
        );
        if global_dots_resp.clicked() {
            footer_ui.memory_mut(|m| m.toggle_popup(global_dots_id));
        }
        let mut unhide_all_now = false;
        let mut toggle_vert_now = false;
        let mut open_add_audio_now = false;
        egui::popup_above_or_below_widget(
            &footer_ui,
            global_dots_id,
            &global_dots_resp,
            egui::AboveOrBelow::Above,
            egui::PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui.set_min_width(172.0);
                if ui
                    .add_enabled(hidden_count > 0, egui::Button::new("Unhide All"))
                    .clicked()
                {
                    unhide_all_now = true;
                    ui.close_menu();
                }
                let mut vertical = vertical_layout;
                if ui.checkbox(&mut vertical, "Vertical Layout").changed() {
                    toggle_vert_now = true;
                    ui.close_menu();
                }
                ui.separator();
                if ui.button("Add Audio Source...").clicked() {
                    open_add_audio_now = true;
                    ui.close_menu();
                }
            },
        );
        if unhide_all_now {
            for c in &mut self.profile.audio_channels {
                c.hidden = false;
            }
            self.save_profile();
        }
        if unhide_all_now || toggle_vert_now || open_add_audio_now {
            footer_ui.memory_mut(|m| m.close_popup());
        }
        if toggle_vert_now {
            self.toggle_mixer_layout();
        }
        if open_add_audio_now {
            self.add_audio_kind_locked = false;
            self.add_audio_idx = 0;
            self.add_audio_name = self.add_audio_kind.label().to_string();
            self.show_add_audio_modal = true;
        }
    }
}

#[test]
fn mixer_strip_filters_button_renders_active_and_idle_states() {
    let ctx = egui::Context::default();
    let out = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let r_idle = audio_strip_filters_button(ui, 24.0, 0, 0);
            let r_active = audio_strip_filters_button(ui, 24.0, 2, 3);
            assert_eq!(r_idle.rect.size(), Vec2::splat(24.0));
            assert_eq!(r_active.rect.size(), Vec2::splat(24.0));
        });
    });
    assert!(!out.shapes.is_empty());
}
