use super::*;

impl StudioLiteApp {
    pub(in crate::app) fn ui_modal_add_audio(&mut self, ctx: &egui::Context) {
        if !self.show_add_audio_modal {
            return;
        }
        let mut open = self.show_add_audio_modal;
        let mut close_now = false;
        let mut trigger_refresh = false;
        let mut add_selected: Option<AudioCandidate> = None;

        let (audio_modal_title, audio_modal_icon) = if self.add_audio_kind_locked {
            match self.add_audio_kind {
                AudioChannelKind::Mic => ("Create Audio Input Capture", ObsIcon::Mic),
                AudioChannelKind::Speaker => ("Create Audio Output Capture", ObsIcon::SpeakerOn),
                AudioChannelKind::App => ("Create Application Audio Capture", ObsIcon::AppAudio),
            }
        } else {
            ("Add Audio", ObsIcon::SpeakerOn)
        };

        show_studio_modal(
            ctx,
            "obs_add_audio_modal",
            audio_modal_title,
            Some(audio_modal_icon),
            428.0,
            &mut open,
            |ui, inner_w| {
                if !self.add_audio_kind_locked {
                    // Full-width recessed 3-way segmented switcher when opened from Audio Mixer '+'
                    egui::Frame::new()
                        .fill(BG_STAGE)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::same(3))
                        .show(ui, |ui| {
                            ui.set_width((inner_w - 8.0).max(240.0));
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;
                                let seg_w = ((inner_w - 14.0) / 3.0).floor().max(80.0);
                                for (kind, icon, lbl) in [
                                    (AudioChannelKind::Mic, ObsIcon::Mic, "Microphone"),
                                    (
                                        AudioChannelKind::Speaker,
                                        ObsIcon::SpeakerOn,
                                        "Desktop Audio",
                                    ),
                                    (AudioChannelKind::App, ObsIcon::AppAudio, "App Audio"),
                                ] {
                                    if segmented_icon_tab(
                                        ui,
                                        icon,
                                        lbl,
                                        self.add_audio_kind == kind,
                                        seg_w,
                                        28.0,
                                    )
                                    .clicked()
                                    {
                                        self.add_audio_kind = kind;
                                        self.add_audio_idx = 0;
                                        self.add_audio_name = kind.label().to_string();
                                    }
                                }
                            });
                        });
                    ui.add_space(12.0);
                }

                ui.label(RichText::new("Name").color(TEXT_SECONDARY).size(11.5));
                ui.add_space(2.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.add_audio_name)
                        .desired_width(inner_w)
                        .margin(Margin::symmetric(10, 6)),
                );

                let list: &[AudioCandidate] = match self.add_audio_kind {
                    AudioChannelKind::Mic => &self.catalog.mics,
                    AudioChannelKind::Speaker => &self.catalog.speakers,
                    AudioChannelKind::App => &self.catalog.app_audios,
                };

                ui.add_space(10.0);
                let dev_field_lbl = if self.add_audio_kind == AudioChannelKind::App {
                    "Application"
                } else {
                    "Device"
                };
                ui.label(
                    RichText::new(dev_field_lbl)
                        .color(TEXT_SECONDARY)
                        .size(11.5),
                );
                ui.add_space(2.0);

                let combo_w = (inner_w - 34.0).max(180.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if list.is_empty() {
                        let empty_msg = if self.add_audio_kind == AudioChannelKind::App
                            && !self.catalog.app_audio_supported
                        {
                            "Not supported"
                        } else if self.add_audio_kind == AudioChannelKind::App {
                            "No apps found"
                        } else {
                            "No devices found"
                        };
                        egui::Frame::new()
                            .fill(BG_STAGE)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.set_min_size(Vec2::new((combo_w - 22.0).max(120.0), 18.0));
                                ui.label(RichText::new(empty_msg).color(TEXT_MUTED).size(12.0));
                            });
                    } else {
                        if self.add_audio_idx >= list.len() {
                            self.add_audio_idx = 0;
                        }
                        egui::ComboBox::from_id_salt("add_audio_dev_combo")
                            .selected_text(&list[self.add_audio_idx].label)
                            .width(combo_w)
                            .height(260.0)
                            .show_ui(ui, |ui| {
                                for (i, d) in list.iter().enumerate() {
                                    ui.selectable_value(&mut self.add_audio_idx, i, &d.label);
                                }
                            });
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

                modal_footer_sep(ui, inner_w);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let can_add = !list.is_empty();
                    if modal_primary_button(ui, "Add", can_add).clicked() && can_add {
                        add_selected = Some(list[self.add_audio_idx].clone());
                    }
                    if modal_secondary_button(ui, "Cancel").clicked() {
                        close_now = true;
                    }
                });
            },
        );

        if trigger_refresh {
            self.refresh_sources();
        }
        if let Some(cand) = add_selected {
            let target = (cand.kind == AudioChannelKind::App)
                .then(|| app_target_from_audio_payload(&cand.payload, &cand.id, &cand.label));
            let mut new_ch = ObsAudioChannel {
                id: next_unique_id("aud"),
                name: if self.add_audio_name.trim().is_empty() {
                    cand.label.clone()
                } else {
                    self.add_audio_name.trim().into()
                },
                kind: cand.kind,
                mono: cand.kind == AudioChannelKind::Mic,
                device_id: cand.id,
                device_payload: cand.payload,
                target,
                ans_option: if cand.kind == AudioChannelKind::Mic {
                    DEFAULT_MIC_ANS_OPTION
                } else {
                    0
                },
                agc_option: 1,
                ..ObsAudioChannel::default()
            };
            new_ch.ensure_audio_filters_migrated();
            self.profile.audio_channels.push(new_ch);
            self.mark_scene_dirty();
            close_now = true;
        }
        if close_now {
            open = false;
        }
        self.show_add_audio_modal = open;
    }

    pub(in crate::app) fn ui_modal_edit_audio(&mut self, ctx: &egui::Context) {
        let Some(edit_aid) = self.edit_audio_channel_id.clone() else {
            return;
        };
        let ch_name = self
            .profile
            .audio_channels
            .iter()
            .find(|c| c.id == edit_aid)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "Audio".into());
        let mut open = true;
        let mut close_ok = false;
        let mut open_filters_for: Option<String> = None;
        let mut full_resync = false;
        let mut fast_update = None;
        let catalog_snap = self.catalog.clone();

        // Clean OBS Audio Device Properties layout (Ref Image 4)
        let sys_mic_level = self
            .system_mic_levels
            .get(&edit_aid)
            .copied()
            .or(self.default_system_mic_level);

        show_studio_modal(
            ctx,
            "obs_edit_audio_modal",
            format!("Properties for '{ch_name}'"),
            Some(ObsIcon::Gear),
            480.0,
            &mut open,
            |ui, inner_w| {
                let Some(ch) = self
                    .profile
                    .audio_channels
                    .iter_mut()
                    .find(|c| c.id == edit_aid)
                else {
                    return;
                };
                ch.ensure_audio_filters_migrated();
                let prev_lyrax = (ch.needs_lyrax_dsp(), ch.has_configured_lyrax_dsp());

                let list: &[AudioCandidate] = match ch.kind {
                    AudioChannelKind::Mic => &catalog_snap.mics,
                    AudioChannelKind::Speaker => &catalog_snap.speakers,
                    AudioChannelKind::App => &catalog_snap.app_audios,
                };
                let cur_dev_lbl = if ch.device_id == DEFAULT_AUDIO_DEVICE_ID {
                    let resolved = resolve_audio_channel_device_label(ch, &catalog_snap);
                    if resolved != "Default" && !resolved.is_empty() {
                        format!("Default ({resolved})")
                    } else {
                        "Default".to_string()
                    }
                } else {
                    resolve_audio_channel_device_label(ch, &catalog_snap)
                };
                let cur_app_exe = ch
                    .effective_app_target()
                    .map(|t| t.exe_name)
                    .unwrap_or_default();

                let field_lbl = if ch.kind == AudioChannelKind::App {
                    "Application"
                } else {
                    "Device"
                };
                let lbl_w = 78.0_f32;
                let ctrl_w = (inner_w - lbl_w - 8.0).max(200.0);
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [lbl_w, 24.0],
                        egui::Label::new(RichText::new(field_lbl).color(TEXT_SECONDARY).size(12.0)),
                    );
                    egui::ComboBox::from_id_salt("edit_audio_dev_combo")
                        .selected_text(&cur_dev_lbl)
                        .width(ctrl_w)
                        .height(320.0)
                        .show_ui(ui, |ui| {
                            for d in list {
                                let is_selected = if ch.kind == AudioChannelKind::App {
                                    ch.device_id == d.id
                                        || (!cur_app_exe.is_empty()
                                            && app_target_from_audio_payload(
                                                &d.payload, &d.id, &d.label,
                                            )
                                            .exe_name
                                            .eq_ignore_ascii_case(&cur_app_exe))
                                } else {
                                    ch.device_id == d.id
                                };
                                if ui.selectable_label(is_selected, &d.label).clicked() {
                                    ch.device_id = d.id.clone();
                                    ch.device_payload = d.payload.clone();
                                    ch.target = (ch.kind == AudioChannelKind::App).then(|| {
                                        app_target_from_audio_payload(&d.payload, &d.id, &d.label)
                                    });
                                    full_resync = true;
                                }
                            }
                        });
                });

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [lbl_w, 24.0],
                        egui::Label::new(RichText::new("Name").color(TEXT_SECONDARY).size(12.0)),
                    );
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut ch.name)
                                .desired_width(ctrl_w)
                                .margin(Margin::symmetric(8, 5)),
                        )
                        .changed()
                    {
                        fast_update = Some(ch.clone());
                    }
                });

                if ch.kind == AudioChannelKind::Mic {
                    ui.add_space(6.0);
                    let mut cur_ans = ch.ans_option;
                    let ans_label = match cur_ans {
                        1 => "Low (-15 dB)",
                        2 => "Medium (-30 dB)",
                        3 => "High (-45 dB)",
                        5 => "Auto",
                        _ => "Off",
                    };
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [lbl_w, 24.0],
                            egui::Label::new(
                                RichText::new("Anti-Noise").color(TEXT_SECONDARY).size(12.0),
                            ),
                        );
                        egui::ComboBox::from_id_salt("edit_audio_ans_combo")
                            .selected_text(ans_label)
                            .width(ctrl_w)
                            .show_ui(ui, |ui| {
                                for (val, txt) in [
                                    (0, "Off"),
                                    (5, "Auto"),
                                    (1, "Low (-15 dB)"),
                                    (2, "Medium (-30 dB)"),
                                    (3, "High (-45 dB)"),
                                ] {
                                    if ui.selectable_value(&mut cur_ans, val, txt).changed() {
                                        ch.set_quick_ans_option(cur_ans);
                                        if (ch.needs_lyrax_dsp(), ch.has_configured_lyrax_dsp())
                                            != prev_lyrax
                                        {
                                            full_resync = true;
                                        }
                                        fast_update = Some(ch.clone());
                                    }
                                }
                            });
                    });
                    ui.add_space(6.0);
                    if ui
                        .checkbox(&mut ch.mono, "Downmix to Mono (center left-only mic)")
                        .on_hover_text(
                            "Recommended for single-channel / XLR / Voicemeeter microphones so audio plays equally in left and right ears.",
                        )
                        .changed()
                    {
                        fast_update = Some(ch.clone());
                    }
                    if let Some((pct, sys_muted)) = sys_mic_level
                        && (sys_muted || pct < 20)
                    {
                        let warn_msg = if sys_muted {
                            "Windows microphone is muted".to_string()
                        } else {
                            format!("Windows microphone volume is low ({pct}%)")
                        };
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(warn_msg)
                                .color(Color32::from_rgb(245, 195, 105))
                                .size(11.5),
                        );
                    }
                }

                let active_filters = ch.enabled_audio_filter_count();
                let filters_btn_lbl = if active_filters > 0 {
                    format!("Audio Filters ({active_filters})...")
                } else {
                    "Audio Filters...".to_string()
                };
                modal_footer_sep(ui, inner_w);
                ui.horizontal(|ui| {
                    if icon_label_button(ui, ObsIcon::Filters, &filters_btn_lbl, 132.0, 28.0, true)
                        .on_hover_text(
                            "Open OBS Audio Filters (Noise Gate, Compressor, Limiter, Gain, 3-Band EQ, Anti-Noise)",
                        )
                        .clicked()
                    {
                        open_filters_for = Some(edit_aid.clone());
                        close_ok = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if modal_primary_button(ui, "OK", true).clicked() {
                            close_ok = true;
                        }
                    });
                });
            },
        );

        if full_resync {
            if let Some(ch) = fast_update {
                self.push_single_audio_channel(&ch);
            }
            self.mark_scene_dirty();
        } else if let Some(ch) = fast_update {
            self.push_single_audio_channel(&ch);
            self.save_profile();
        }
        if !open || close_ok {
            self.edit_audio_channel_id = None;
        }
        if let Some(aid) = open_filters_for {
            self.selected_audio_filter_id = self
                .profile
                .audio_channels
                .iter()
                .find(|c| c.id == aid)
                .and_then(|c| c.effective_filters().first().map(|f| f.id.clone()));
            self.edit_audio_filters_channel_id = Some(aid);
        }
    }

    pub(in crate::app) fn ui_modal_audio_filters(&mut self, ctx: &egui::Context) {
        let Some(aid) = self.edit_audio_filters_channel_id.clone() else {
            return;
        };
        let ch_name = self
            .profile
            .audio_channels
            .iter()
            .find(|c| c.id == aid)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "Audio".into());
        let peaks = self.audio_peaks.get(&aid).copied().unwrap_or([0.0, 0.0]);
        let mut open = true;
        let mut close_now = false;
        let mut fast_update: Option<(ObsAudioChannel, bool)> = None;
        let mut sel_flt_id = self.selected_audio_filter_id.clone();

        show_studio_modal(
            ctx,
            "obs_audio_filters_modal",
            format!("Filters for '{ch_name}'"),
            Some(ObsIcon::Filters),
            600.0,
            &mut open,
            |ui, inner_w| {
                let Some(ch) = self.profile.audio_channels.iter_mut().find(|c| c.id == aid) else {
                    return;
                };
                ch.ensure_audio_filters_migrated();
                let prev_lyrax = (ch.needs_lyrax_dsp(), ch.has_configured_lyrax_dsp());

                let changed = render_audio_filters_two_pane_ui(ui, ch, &mut sel_flt_id, peaks);

                modal_footer_sep(ui, inner_w);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if modal_primary_button(ui, "Close", true).clicked() {
                        close_now = true;
                    }
                });

                if changed {
                    ch.sync_legacy_dsp_fields_from_filters();
                    let lyrax_changed = ch.kind == AudioChannelKind::Mic
                        && (ch.needs_lyrax_dsp(), ch.has_configured_lyrax_dsp()) != prev_lyrax;
                    fast_update = Some((ch.clone(), lyrax_changed));
                }
            },
        );

        self.selected_audio_filter_id = sel_flt_id;
        if let Some((ch, lyrax_changed)) = fast_update {
            self.push_single_audio_channel(&ch);
            // Only Lyrax DSP ownership changes on a Mic channel require scene audio reopen.
            if lyrax_changed {
                self.mark_scene_dirty();
            }
            self.save_profile();
        }
        if !open || close_now {
            self.edit_audio_filters_channel_id = None;
        }
    }

    pub(in crate::app) fn ui_modal_advanced_audio_properties(&mut self, ctx: &egui::Context) {
        if !self.show_advanced_audio_modal {
            return;
        }
        let mut open = self.show_advanced_audio_modal;
        let mut updated_indices: Vec<usize> = Vec::new();

        show_studio_modal(
            ctx,
            "obs_advanced_audio_modal",
            "Advanced Audio Properties",
            Some(ObsIcon::Gear),
            780.0,
            &mut open,
            |ui, _inner_w| {
                if self.profile.audio_channels.is_empty() {
                    ui.label(RichText::new("No audio channels").color(TEXT_MUTED));
                    return;
                }
                egui::ScrollArea::horizontal()
                    .id_salt("obs_adv_audio_scroll")
                    .show(ui, |ui| {
                        egui::Grid::new("obs_adv_audio_table")
                            .num_columns(7)
                            .striped(true)
                            .spacing([12.0, 6.0])
                            .show(ui, |ui| {
                                for h in [
                                    "Name",
                                    "Status",
                                    "Volume",
                                    "Mono",
                                    "Balance",
                                    "Sync Offset",
                                    "Audio Monitoring",
                                ] {
                                    ui.label(RichText::new(h).strong().size(12.0));
                                }
                                ui.end_row();

                                for (idx, ch) in self.profile.audio_channels.iter_mut().enumerate()
                                {
                                    let mut ch_mod = false;
                                    ui.label(
                                        RichText::new(&ch.name).color(TEXT_PRIMARY).size(12.0),
                                    );
                                    let status = if ch.hidden {
                                        "Hidden"
                                    } else if ch.muted {
                                        "Muted"
                                    } else {
                                        "Active"
                                    };
                                    ui.label(
                                        RichText::new(status)
                                            .color(if ch.muted || ch.hidden {
                                                TEXT_MUTED
                                            } else {
                                                STATE_EMERALD
                                            })
                                            .size(11.5),
                                    );
                                    let mut pct = (ch.volume * 100.0).round();
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut pct)
                                                    .range(0.0..=200.0)
                                                    .suffix("%"),
                                            )
                                            .changed()
                                        {
                                            ch.volume = (pct / 100.0).clamp(0.0, 2.0);
                                            ch_mod = true;
                                        }
                                        ui.label(
                                            RichText::new(linear_gain_to_db_label(
                                                ch.volume, ch.muted,
                                            ))
                                            .color(TEXT_MUTED)
                                            .size(10.5),
                                        );
                                    });
                                    ch_mod |= ui.checkbox(&mut ch.mono, "").changed();
                                    ch_mod |= ui
                                        .add(
                                            egui::Slider::new(&mut ch.balance, -1.0..=1.0)
                                                .fixed_decimals(2)
                                                .show_value(true),
                                        )
                                        .changed();
                                    ch_mod |= ui
                                        .add(
                                            egui::DragValue::new(&mut ch.sync_offset_ms)
                                                .range(0..=2000)
                                                .suffix(" ms"),
                                        )
                                        .changed();

                                    let mon_lbl = match ch.monitor_type {
                                        2 => "Monitor Only (mute output)",
                                        3 => "Monitor and Output",
                                        _ => "Monitor Off",
                                    };
                                    egui::ComboBox::from_id_salt(("adv_mon_combo", &ch.id))
                                        .selected_text(mon_lbl)
                                        .width(168.0)
                                        .show_ui(ui, |ui| {
                                            for (val, txt) in [
                                                (1, "Monitor Off"),
                                                (2, "Monitor Only (mute output)"),
                                                (3, "Monitor and Output"),
                                            ] {
                                                ch_mod |= ui
                                                    .selectable_value(
                                                        &mut ch.monitor_type,
                                                        val,
                                                        txt,
                                                    )
                                                    .changed();
                                            }
                                        });
                                    ui.end_row();
                                    if ch_mod {
                                        updated_indices.push(idx);
                                    }
                                }
                            });
                    });
            },
        );

        if !updated_indices.is_empty() {
            for idx in updated_indices {
                if let Some(ch) = self.profile.audio_channels.get(idx).cloned() {
                    self.push_single_audio_channel(&ch);
                }
            }
            self.save_profile();
        }
        self.show_advanced_audio_modal = open;
    }
}

pub(in crate::app) fn apply_tiktok_broadcast_loud_preset(ch: &mut ObsAudioChannel) {
    let mut stack = Vec::new();
    if ch.kind == AudioChannelKind::Mic {
        let mut ns =
            AudioFilterConfig::new(next_unique_id("aflt_ns"), AudioFilterKind::NoiseSuppression);
        ns.suppress_db = -24;
        stack.push(ns);
    }
    let mut gain = AudioFilterConfig::new(next_unique_id("aflt_gain"), AudioFilterKind::Gain);
    gain.gain_db = if ch.kind == AudioChannelKind::Mic {
        3.0
    } else {
        2.0
    };
    stack.push(gain);

    let mut comp = AudioFilterConfig::new(next_unique_id("aflt_comp"), AudioFilterKind::Compressor);
    comp.ratio = 3.5;
    comp.threshold_db = -18.0;
    comp.knee_db = 6.0;
    comp.attack_ms = 6.0;
    comp.release_ms = 80.0;
    comp.auto_makeup_gain = true;
    comp.output_gain_db = 4.0;
    stack.push(comp);

    let mut lim = AudioFilterConfig::new(next_unique_id("aflt_lim"), AudioFilterKind::Limiter);
    lim.threshold_db = -1.5;
    lim.release_ms = 60.0;
    stack.push(lim);

    ch.filters = stack;
    ch.filters_migrated = true;
}

fn apply_clean_voice_preset(ch: &mut ObsAudioChannel) {
    let mut ns =
        AudioFilterConfig::new(next_unique_id("aflt_ns"), AudioFilterKind::NoiseSuppression);
    ns.suppress_db = -30;
    let mut gate = AudioFilterConfig::new(next_unique_id("aflt_gate"), AudioFilterKind::NoiseGate);
    gate.close_threshold_db = -36.0;
    gate.open_threshold_db = -30.0;
    let mut comp = AudioFilterConfig::new(next_unique_id("aflt_comp"), AudioFilterKind::Compressor);
    comp.ratio = 2.5;
    comp.threshold_db = -20.0;
    comp.auto_makeup_gain = true;
    comp.output_gain_db = 2.0;
    let mut lim = AudioFilterConfig::new(next_unique_id("aflt_lim"), AudioFilterKind::Limiter);
    lim.threshold_db = -1.5;
    ch.filters = vec![ns, gate, comp, lim];
    ch.filters_migrated = true;
}

fn render_audio_filters_two_pane_ui(
    ui: &mut egui::Ui,
    ch: &mut ObsAudioChannel,
    sel_flt_id: &mut Option<String>,
    peaks: [f32; 2],
) -> bool {
    let mut changed = false;

    if !ch.filters.is_empty()
        && !sel_flt_id
            .as_deref()
            .is_some_and(|sid| ch.filters.iter().any(|f| f.id == sid))
    {
        *sel_flt_id = ch.filters.first().map(|f| f.id.clone());
    } else if ch.filters.is_empty() {
        *sel_flt_id = None;
    }

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(RichText::new("Quick Preset:").color(TEXT_SECONDARY).size(11.5));
        if ui
            .button(RichText::new("TikTok Broadcast Loud").size(11.0).strong())
            .on_hover_text(
                "Adds Auto-Makeup Compressor, -1.5 dB Limiter, and +3 dB broadcast boost so 720p viewers hear loud, clear audio",
            )
            .clicked()
        {
            apply_tiktok_broadcast_loud_preset(ch);
            *sel_flt_id = ch.filters.first().map(|f| f.id.clone());
            changed = true;
        }
        if ch.kind == AudioChannelKind::Mic
            && ui
                .button(RichText::new("Clean Voice").size(11.0))
                .on_hover_text("Noise Suppression + Noise Gate + gentle Compressor for speech")
                .clicked()
        {
            apply_clean_voice_preset(ch);
            *sel_flt_id = ch.filters.first().map(|f| f.id.clone());
            changed = true;
        }
    });
    ui.add_space(6.0);

    ui.horizontal_top(|ui| {
        // Left column: Audio Filters stack (top-to-bottom processing order) + [+][Trash][Up][Down]
        ui.vertical(|ui| {
            ui.set_width(195.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Audio Filters").strong().size(12.0));
                if !ch.filters.is_empty() {
                    let active_cnt = ch.enabled_audio_filter_count();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{active_cnt} active"))
                                .color(if active_cnt > 0 {
                                    STATE_EMERALD
                                } else {
                                    TEXT_MUTED
                                })
                                .size(10.5),
                        );
                    });
                }
            });
            ui.add_space(2.0);

            egui::Frame::new()
                .fill(BG_STAGE)
                .stroke(Stroke::new(1.0_f32, BORDER_DOCK))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::same(4))
                .show(ui, |ui| {
                    ui.set_width(185.0);
                    ui.set_min_height(214.0);
                    if ch.filters.is_empty() {
                        ui.add_space(4.0);
                        ui.label(RichText::new("No audio filters").color(TEXT_MUTED).size(11.5));
                    } else {
                        let mut toggle_en = None;
                        egui::ScrollArea::vertical()
                            .id_salt(("obs_aflt_list_scroll", &ch.id))
                            .max_height(232.0)
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                for (i, flt) in ch.filters.iter().enumerate() {
                                    let is_sel = sel_flt_id.as_deref() == Some(flt.id.as_str());
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 3.0;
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
                                            if flt.enabled {
                                                "Disable filter"
                                            } else {
                                                "Enable filter"
                                            },
                                        )
                                        .clicked()
                                        {
                                            toggle_en = Some(i);
                                        }
                                        let lbl_col = if flt.enabled {
                                            TEXT_PRIMARY
                                        } else {
                                            TEXT_MUTED
                                        };
                                        let resp = ui.add_sized(
                                            [ui.available_width(), 22.0],
                                            egui::SelectableLabel::new(
                                                is_sel,
                                                RichText::new(&flt.name).color(lbl_col).size(12.0),
                                            ),
                                        );
                                        if resp.clicked() {
                                            *sel_flt_id = Some(flt.id.clone());
                                        }
                                    });
                                }
                            });
                        if let Some(i) = toggle_en {
                            ch.filters[i].enabled = !ch.filters[i].enabled;
                            changed = true;
                        }
                    }
                });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let add_flt_id = Id::new(("obs_add_afilter_popup", &ch.id));
                let add_btn = icon_button(
                    ui,
                    ObsIcon::Plus,
                    26.0,
                    TEXT_PRIMARY,
                    BG_ROW_HOVER,
                    "Add audio filter",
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
                        ui.set_min_width(176.0);
                        for kind in AudioFilterKind::ALL {
                            if !kind.supports_channel_kind(ch.kind) {
                                continue;
                            }
                            if ui.button(kind.label()).clicked() {
                                add_kind = Some(kind);
                                ui.close_menu();
                            }
                        }
                    },
                );
                if let Some(kind) = add_kind {
                    let name = next_unique_audio_filter_name(&ch.filters, kind);
                    let nf = AudioFilterConfig::with_name(next_audio_filter_id(), name, kind);
                    *sel_flt_id = Some(nf.id.clone());
                    ch.filters.push(nf);
                    changed = true;
                }

                let sel_pos = sel_flt_id
                    .as_deref()
                    .and_then(|sid| ch.filters.iter().position(|f| f.id == sid));
                let can_remove = sel_pos.is_some();
                let can_up = sel_pos.is_some_and(|p| p > 0);
                let can_down = sel_pos.is_some_and(|p| p + 1 < ch.filters.len());

                if icon_button(
                    ui,
                    ObsIcon::Trash,
                    26.0,
                    if can_remove { ICON_IDLE } else { TEXT_MUTED },
                    BG_ROW_HOVER,
                    "Remove selected filter",
                )
                .clicked()
                    && let Some(p) = sel_pos
                {
                    ch.filters.remove(p);
                    *sel_flt_id = ch
                        .filters
                        .get(p.min(ch.filters.len().saturating_sub(1)))
                        .map(|f| f.id.clone());
                    changed = true;
                }

                if icon_button(
                    ui,
                    ObsIcon::Up,
                    26.0,
                    if can_up { ICON_IDLE } else { TEXT_MUTED },
                    BG_ROW_HOVER,
                    "Move filter up (earlier in chain)",
                )
                .clicked()
                    && let Some(p) = sel_pos
                    && p > 0
                {
                    ch.filters.swap(p, p - 1);
                    changed = true;
                }

                if icon_button(
                    ui,
                    ObsIcon::Down,
                    26.0,
                    if can_down { ICON_IDLE } else { TEXT_MUTED },
                    BG_ROW_HOVER,
                    "Move filter down (later in chain)",
                )
                .clicked()
                    && let Some(p) = sel_pos
                    && p + 1 < ch.filters.len()
                {
                    ch.filters.swap(p, p + 1);
                    changed = true;
                }
            });

            ui.add_space(6.0);
            changed |= ui
                .checkbox(
                    &mut ch.mono,
                    RichText::new("Downmix to Mono").color(TEXT_SECONDARY).size(11.5),
                )
                .on_hover_text(
                    "Mix single-channel / left-only microphone input equally across left and right stereo channels.",
                )
                .changed();
        });

        ui.separator();

        // Right column: Live stereo dB input meter + OBS parameter sliders for selected filter
        ui.vertical(|ui| {
            let right_w = ui.available_width().max(336.0);
            ui.set_min_width(right_w);

            // Real-time stereo dB peak meter so streamers can watch voice/music levels while setting thresholds
            egui::Frame::new()
                .fill(BG_STAGE)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.set_width((right_w - 18.0).max(260.0));
                    let max_pk = peaks[0].max(peaks[1]);
                    let peak_db = linear_peak_to_db(max_pk);
                    let (pk_text, pk_col) = if ch.muted {
                        ("Muted".to_string(), STATE_RED)
                    } else if max_pk <= 0.001 {
                        ("-60.0 dB".to_string(), TEXT_MUTED)
                    } else if peak_db >= -9.0 {
                        (format!("{peak_db:+.1} dB"), STATE_RED)
                    } else if peak_db >= -20.0 {
                        (format!("{peak_db:+.1} dB"), STATE_AMBER)
                    } else {
                        (format!("{peak_db:+.1} dB"), STATE_EMERALD)
                    };
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Input Level")
                                .color(TEXT_SECONDARY)
                                .strong()
                                .size(11.0),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(pk_text).color(pk_col).strong().size(11.0));
                        });
                    });
                    ui.add_space(2.0);
                    paint_obs_db_meter_horizontal(ui, peaks[0], peaks[1], ch.muted);
                });

            ui.add_space(8.0);

            let ch_kind = ch.kind;
            let sel_flt = sel_flt_id
                .as_deref()
                .and_then(|sid| ch.filters.iter_mut().find(|f| f.id == sid));
            let Some(flt) = sel_flt else {
                ui.add_space(12.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Select an audio filter on the left, or click + to add Noise Gate, Compressor, Limiter, Gain, 3-Band Equalizer, or Noise Suppression.",
                        )
                        .color(TEXT_MUTED)
                        .size(12.0),
                    )
                    .wrap(),
                );
                return;
            };

            // Editable Name + Defaults reset button
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new("Name").color(TEXT_SECONDARY).size(11.5));
                let name_w = (ui.available_width() - 72.0).max(120.0);
                let name_resp = ui.add(
                    egui::TextEdit::singleline(&mut flt.name)
                        .desired_width(name_w)
                        .margin(Margin::symmetric(8, 5)),
                );
                if name_resp.changed() {
                    changed = true;
                }
                if name_resp.lost_focus() && flt.name.trim().is_empty() {
                    flt.name = flt.kind.label().to_string();
                    changed = true;
                }
                if ui
                    .button("Defaults")
                    .on_hover_text("Reset parameters to OBS defaults")
                    .clicked()
                {
                    flt.reset_params();
                    changed = true;
                }
            });

            ui.add_space(3.0);
            ui.label(
                RichText::new(flt.kind.description())
                    .color(TEXT_SECONDARY)
                    .size(11.0),
            );
            ui.add_space(3.0);
            ui.separator();
            ui.add_space(4.0);

            let lbl_w = 108.0_f32;
            let slider_w = (right_w - lbl_w - 86.0).max(124.0);
            egui::Grid::new(("obs_aflt_param_grid", &flt.id))
                .num_columns(2)
                .spacing([10.0, 6.0])
                .min_col_width(lbl_w)
                .show(ui, |ui| {
                    ui.spacing_mut().slider_width = slider_w;
                    match flt.kind {
                        AudioFilterKind::NoiseSuppression => {
                            ui.label(RichText::new("Method").color(TEXT_SECONDARY).size(12.0));
                            egui::ComboBox::from_id_salt(("aflt_ns_method", &flt.id))
                                .selected_text(flt.ns_method.label())
                                .width((right_w - lbl_w - 14.0).max(170.0))
                                .show_ui(ui, |ui| {
                                    for m in [
                                        NoiseSuppressionMethod::Auto,
                                        NoiseSuppressionMethod::Ai,
                                        NoiseSuppressionMethod::Speex,
                                    ] {
                                        changed |= ui
                                            .selectable_value(&mut flt.ns_method, m, m.label())
                                            .changed();
                                    }
                                });
                            ui.end_row();

                            ui.label(RichText::new("Preset").color(TEXT_SECONDARY).size(12.0));
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                for (lbl, is_auto, db) in [
                                    ("Auto", true, -30),
                                    ("Low", false, -15),
                                    ("Medium", false, -30),
                                    ("High", false, -45),
                                ] {
                                    let active = if is_auto {
                                        flt.ns_auto_level
                                    } else {
                                        !flt.ns_auto_level && flt.suppress_db == db
                                    };
                                    if ui.selectable_label(active, lbl).clicked() {
                                        flt.ns_auto_level = is_auto;
                                        flt.suppress_db = db;
                                        changed = true;
                                    }
                                }
                            });
                            ui.end_row();

                            ui.label(
                                RichText::new("Suppress Level")
                                    .color(TEXT_SECONDARY)
                                    .size(12.0),
                            );
                            if ui
                                .add(egui::Slider::new(&mut flt.suppress_db, -60..=-1).suffix(" dB"))
                                .changed()
                            {
                                flt.ns_auto_level = false;
                                changed = true;
                            }
                            ui.end_row();
                        }
                        AudioFilterKind::Gain => {
                            ui.label(RichText::new("Gain").color(TEXT_SECONDARY).size(12.0));
                            changed |= ui
                                .add(
                                    egui::Slider::new(&mut flt.gain_db, -30.0..=30.0)
                                        .fixed_decimals(1)
                                        .suffix(" dB"),
                                )
                                .changed();
                            ui.end_row();
                        }
                        AudioFilterKind::NoiseGate => {
                            ui.label(
                                RichText::new("Close Threshold")
                                    .color(TEXT_SECONDARY)
                                    .size(12.0),
                            );
                            if ui
                                .add(
                                    egui::Slider::new(&mut flt.close_threshold_db, -70.0..=0.0)
                                        .fixed_decimals(1)
                                        .suffix(" dB"),
                                )
                                .changed()
                            {
                                if flt.close_threshold_db > flt.open_threshold_db {
                                    flt.open_threshold_db = flt.close_threshold_db;
                                }
                                changed = true;
                            }
                            ui.end_row();

                            ui.label(
                                RichText::new("Open Threshold")
                                    .color(TEXT_SECONDARY)
                                    .size(12.0),
                            );
                            if ui
                                .add(
                                    egui::Slider::new(&mut flt.open_threshold_db, -70.0..=0.0)
                                        .fixed_decimals(1)
                                        .suffix(" dB"),
                                )
                                .changed()
                            {
                                if flt.open_threshold_db < flt.close_threshold_db {
                                    flt.close_threshold_db = flt.open_threshold_db;
                                }
                                changed = true;
                            }
                            ui.end_row();

                            ui.label(
                                RichText::new("Attenuation")
                                    .color(TEXT_SECONDARY)
                                    .size(12.0),
                            );
                            changed |= ui
                                .add(
                                    egui::Slider::new(&mut flt.attenuation_db, -75.0..=0.0)
                                        .fixed_decimals(1)
                                        .suffix(" dB"),
                                )
                                .changed();
                            ui.end_row();

                            ui.label(
                                RichText::new("Attack Time")
                                    .color(TEXT_SECONDARY)
                                    .size(12.0),
                            );
                            changed |= ui
                                .add(
                                    egui::Slider::new(&mut flt.attack_ms, 1.0..=150.0)
                                        .fixed_decimals(0)
                                        .suffix(" ms"),
                                )
                                .changed();
                            ui.end_row();

                            ui.label(RichText::new("Hold Time").color(TEXT_SECONDARY).size(12.0));
                            changed |= ui
                                .add(
                                    egui::Slider::new(&mut flt.hold_ms, 1.0..=1500.0)
                                        .fixed_decimals(0)
                                        .suffix(" ms"),
                                )
                                .changed();
                            ui.end_row();

                            ui.label(
                                RichText::new("Release Time")
                                    .color(TEXT_SECONDARY)
                                    .size(12.0),
                            );
                            changed |= ui
                                .add(
                                    egui::Slider::new(&mut flt.release_ms, 1.0..=3000.0)
                                        .fixed_decimals(0)
                                        .suffix(" ms"),
                                )
                                .changed();
                            ui.end_row();
                        }
                        AudioFilterKind::Compressor => {
                            ui.label(RichText::new("Ratio").color(TEXT_SECONDARY).size(12.0));
                            changed |= ui
                                .add(
                                    egui::Slider::new(&mut flt.ratio, 1.0..=32.0)
                                        .fixed_decimals(1)
                                        .suffix(" : 1"),
                                )
                                .changed();
                            ui.end_row();

                            ui.label(RichText::new("Threshold").color(TEXT_SECONDARY).size(12.0));
                            changed |= ui
                                .add(
                                    egui::Slider::new(&mut flt.threshold_db, -60.0..=0.0)
                                        .fixed_decimals(1)
                                        .suffix(" dB"),
                                )
                                .changed();
                            ui.end_row();

                            ui.label(RichText::new("Knee Width").color(TEXT_SECONDARY).size(12.0));
                            changed |= ui
                                .add(
                                    egui::Slider::new(&mut flt.knee_db, 0.0..=24.0)
                                        .fixed_decimals(1)
                                        .suffix(" dB"),
                                )
                                .changed();
                            ui.end_row();

                            ui.label(RichText::new("Attack").color(TEXT_SECONDARY).size(12.0));
                            changed |= ui
                                .add(
                                    egui::Slider::new(&mut flt.attack_ms, 0.1..=250.0)
                                        .fixed_decimals(1)
                                        .suffix(" ms"),
                                )
                                .changed();
                            ui.end_row();

                            ui.label(RichText::new("Release").color(TEXT_SECONDARY).size(12.0));
                            changed |= ui
                                .add(
                                    egui::Slider::new(&mut flt.release_ms, 1.0..=1000.0)
                                        .fixed_decimals(0)
                                        .suffix(" ms"),
                                )
                                .changed();
                            ui.end_row();

                            ui.label(
                                RichText::new("Output Gain")
                                    .color(TEXT_SECONDARY)
                                    .size(12.0),
                            );
                            changed |= ui
                                .add_enabled(
                                    !flt.auto_makeup_gain,
                                    egui::Slider::new(&mut flt.output_gain_db, -32.0..=32.0)
                                        .fixed_decimals(1)
                                        .suffix(" dB"),
                                )
                                .changed();
                            ui.end_row();

                            ui.label(RichText::new("Makeup").color(TEXT_SECONDARY).size(12.0));
                            changed |= ui
                                .checkbox(&mut flt.auto_makeup_gain, "Auto Makeup Gain")
                                .changed();
                            ui.end_row();
                        }
                        AudioFilterKind::Limiter => {
                            ui.label(RichText::new("Threshold").color(TEXT_SECONDARY).size(12.0));
                            changed |= ui
                                .add(
                                    egui::Slider::new(&mut flt.threshold_db, -24.0..=0.0)
                                        .fixed_decimals(1)
                                        .suffix(" dB"),
                                )
                                .changed();
                            ui.end_row();

                            ui.label(RichText::new("Input Gain").color(TEXT_SECONDARY).size(12.0));
                            changed |= ui
                                .add(
                                    egui::Slider::new(&mut flt.input_gain_db, 0.0..=24.0)
                                        .fixed_decimals(1)
                                        .suffix(" dB"),
                                )
                                .changed();
                            ui.end_row();

                            ui.label(RichText::new("Release").color(TEXT_SECONDARY).size(12.0));
                            changed |= ui
                                .add(
                                    egui::Slider::new(&mut flt.release_ms, 1.0..=1000.0)
                                        .fixed_decimals(0)
                                        .suffix(" ms"),
                                )
                                .changed();
                            ui.end_row();
                        }
                        AudioFilterKind::Equalizer => {
                            for (lbl, val) in [
                                ("Low (100 Hz)", &mut flt.low_gain_db),
                                ("Mid (1000 Hz)", &mut flt.mid_gain_db),
                                ("High (8000 Hz)", &mut flt.high_gain_db),
                            ] {
                                ui.label(RichText::new(lbl).color(TEXT_SECONDARY).size(12.0));
                                changed |= ui
                                    .add(
                                        egui::Slider::new(val, -20.0..=20.0)
                                            .fixed_decimals(1)
                                            .suffix(" dB"),
                                    )
                                    .changed();
                                ui.end_row();
                            }
                        }
                        AudioFilterKind::AutoGain | AudioFilterKind::EchoCancellation => {
                            ui.label(RichText::new("Mode").color(TEXT_SECONDARY).size(12.0));
                            egui::ComboBox::from_id_salt(("aflt_dsp_mode", &flt.id))
                                .selected_text(flt.dsp_mode.label())
                                .width((right_w - lbl_w - 14.0).max(160.0))
                                .show_ui(ui, |ui| {
                                    for mode in [AudioDspMode::On, AudioDspMode::Auto] {
                                        changed |= ui
                                            .selectable_value(
                                                &mut flt.dsp_mode,
                                                mode,
                                                mode.label(),
                                            )
                                            .changed();
                                    }
                                });
                            ui.end_row();
                        }
                    }
                });

            if !flt.kind.supports_channel_kind(ch_kind) {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Note: This hardware DSP filter applies to Microphone channels only.")
                        .color(STATE_AMBER)
                        .size(11.0),
                );
            }
        });
    });

    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect_text_shapes(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Vec(v) => {
                for s in v {
                    collect_text_shapes(s, out);
                }
            }
            egui::Shape::Text(t) => {
                out.push(t.galley.text().to_string());
            }
            _ => {}
        }
    }

    #[test]
    fn headless_two_pane_audio_filters_modal_renders_every_filter_kind_and_live_db_meter() {
        let ctx = egui::Context::default();
        configure_studio_theme(&ctx);

        let mut ch = ObsAudioChannel {
            id: "aud_mic_test".into(),
            name: "Mic/Aux".into(),
            kind: AudioChannelKind::Mic,
            mono: true,
            ..ObsAudioChannel::default()
        };
        ch.ensure_audio_filters_migrated();
        for kind in AudioFilterKind::ALL {
            let name = next_unique_audio_filter_name(&ch.filters, kind);
            ch.filters.push(AudioFilterConfig::with_name(
                next_audio_filter_id(),
                name,
                kind,
            ));
        }

        let expected_labels: [(&[&str], AudioFilterKind); 8] = [
            (
                &["Method", "Preset", "Suppress Level"],
                AudioFilterKind::NoiseSuppression,
            ),
            (&["Gain"], AudioFilterKind::Gain),
            (
                &[
                    "Close Threshold",
                    "Open Threshold",
                    "Attenuation",
                    "Hold Time",
                ],
                AudioFilterKind::NoiseGate,
            ),
            (
                &[
                    "Ratio",
                    "Threshold",
                    "Knee Width",
                    "Output Gain",
                    "Auto Makeup Gain",
                ],
                AudioFilterKind::Compressor,
            ),
            (
                &["Threshold", "Input Gain", "Release"],
                AudioFilterKind::Limiter,
            ),
            (
                &["Low (100 Hz)", "Mid (1000 Hz)", "High (8000 Hz)"],
                AudioFilterKind::Equalizer,
            ),
            (&["Mode"], AudioFilterKind::AutoGain),
            (&["Mode"], AudioFilterKind::EchoCancellation),
        ];

        for (expected, kind) in expected_labels {
            // Fresh context per kind: studio popups are resizable and
            // remember their size, so reusing one context would keep
            // the previous (shorter) filter's height and scroll-cull
            // the labels this test checks for.
            let ctx = egui::Context::default();
            configure_studio_theme(&ctx);
            let target_id = ch
                .filters
                .iter()
                .find(|f| f.kind == kind)
                .map(|f| f.id.clone())
                .expect("filter present");
            let mut sel_id = Some(target_id);
            let mut open = true;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 1600.0))),
                ..Default::default()
            };
            let mut output = egui::FullOutput::default();
            // Resizable popups auto-fit over a few frames.
            for _ in 0..8 {
                output = ctx.run(raw.clone(), |ctx| {
                    show_studio_modal(
                        ctx,
                        "obs_audio_filters_modal",
                        "Filters for 'Mic/Aux'",
                        Some(ObsIcon::Filters),
                        600.0,
                        &mut open,
                        |ui, inner_w| {
                            render_audio_filters_two_pane_ui(
                                ui,
                                &mut ch,
                                &mut sel_id,
                                [0.35, 0.28],
                            );
                            modal_footer_sep(ui, inner_w);
                        },
                    );
                });
            }

            let mut texts = Vec::new();
            for clipped in &output.shapes {
                collect_text_shapes(&clipped.shape, &mut texts);
            }
            assert!(
                texts.iter().any(|t| t == "Filters for 'Mic/Aux'"),
                "missing modal title for {kind:?}"
            );
            assert!(
                texts.iter().any(|t| t == "Audio Filters"),
                "missing left stack header for {kind:?}"
            );
            assert!(
                texts.iter().any(|t| t == "Input Level"),
                "missing live dB meter header for {kind:?}"
            );
            assert!(
                texts.iter().any(|t| t == "Defaults"),
                "missing Defaults reset button for {kind:?}"
            );
            assert!(
                texts.iter().any(|t| t == "Downmix to Mono"),
                "missing Downmix to Mono checkbox for {kind:?}"
            );
            for &lbl in expected {
                assert!(
                    texts.iter().any(|t| t == lbl),
                    "missing parameter label `{lbl}` when rendering {kind:?}; got {texts:?}"
                );
            }
        }
    }
}
