use super::*;

impl StudioLiteApp {
    fn ui_video_encoder(&mut self, ui: &mut egui::Ui) {
        if self.catalog.encoders.is_empty() {
            return;
        }
        let preference = self.profile.video_codec_name.trim();
        let selected = self.catalog.video_encoder(preference);
        let auto = preference.eq_ignore_ascii_case("h264");
        let auto_label = "H.264 (Auto)";
        let label = if auto {
            auto_label
        } else if preference.eq_ignore_ascii_case("hevc") {
            "HEVC (Auto)"
        } else {
            selected.map_or(preference, |enc| enc.label.as_str())
        };
        let mut choice = None;
        ui.add_enabled_ui(
            !self.is_live && !self.is_recording && self.busy_label.is_none(),
            |ui| {
                egui::ComboBox::from_label("Video Encoder")
                    .selected_text(label)
                    .width(240.0)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(auto, auto_label).clicked() {
                            choice = Some("h264");
                        }
                        for enc in &self.catalog.encoders {
                            let active = selected.is_some_and(|s| s.name == enc.name);
                            if ui.selectable_label(active, &enc.label).clicked() {
                                choice = Some(enc.name.as_str());
                            }
                        }
                    });
            },
        );
        if let Some(name) = choice
            && name != preference
        {
            self.profile.select_video_encoder(name);
            self.save_profile();
        }
    }

    pub(in crate::app) fn ui_modal_obs_settings(&mut self, ctx: &egui::Context) {
        if !self.show_settings_modal {
            return;
        }
        let mut open = self.show_settings_modal;
        let mut clicked_done_settings = false;
        let mut canvas_size = None;
        let mut run_speedtest_calc = false;
        let mut browse_record_dir = false;
        let mut open_adv_audio = false;
        let mut monitor_device_changed = false;
        let mut check_engine_now = false;
        let mut install_engine_rel: Option<EngineReleaseInfo> = None;
        let mut cancel_engine_dl = false;
        let mut open_hub = false;

        show_studio_modal(
            ctx,
            "obs_settings_modal",
            "Settings",
            Some(ObsIcon::Gear),
            584.0,
            &mut open,
            |ui, _inner_w| {
                ui.horizontal_top(|ui| {
                    // OBS-style left sidebar navigation
                    ui.vertical(|ui| {
                        ui.set_width(120.0);
                        for (tab, lbl) in [
                            (SettingsTab::Stream, "Stream"),
                            (SettingsTab::Output, "Output"),
                            (SettingsTab::Audio, "Audio"),
                            (SettingsTab::Video, "Video"),
                            (SettingsTab::AutoAdapt, "Adaptive"),
                            (SettingsTab::Hotkeys, "Hotkeys"),
                            (SettingsTab::About, "About / Legal"),
                        ] {
                            let sel = self.settings_tab == tab;
                            let btn = egui::Button::new(
                                RichText::new(lbl)
                                    .color(if sel { Color32::WHITE } else { TEXT_SECONDARY })
                                    .size(12.0),
                            )
                            .fill(if sel {
                                OBS_BLUE_SELECTED
                            } else {
                                Color32::TRANSPARENT
                            })
                            .stroke(Stroke::NONE)
                            .min_size(Vec2::new(116.0, 26.0));
                            if ui.add(btn).clicked() {
                                self.settings_tab = tab;
                            }
                        }
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_min_width(400.0);
                        match self.settings_tab {
                            SettingsTab::Stream => {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Title").color(TEXT_SECONDARY).size(12.0),
                                    );
                                    let title_chars = self.profile.room_title.chars().count();
                                    let counter_col =
                                        if title_chars > crate::obs_model::ROOM_TITLE_MAX_CHARS {
                                            STATE_RED
                                        } else if title_chars
                                            == crate::obs_model::ROOM_TITLE_MAX_CHARS
                                        {
                                            STATE_AMBER
                                        } else {
                                            TEXT_MUTED
                                        };
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "{title_chars} / {}",
                                                crate::obs_model::ROOM_TITLE_MAX_CHARS
                                            ))
                                            .color(counter_col)
                                            .size(11.0),
                                        );
                                    });
                                });
                                if ui
                                    .add_enabled(
                                        !self.is_live,
                                        egui::TextEdit::singleline(&mut self.profile.room_title)
                                            .hint_text("Live Stream")
                                            .char_limit(crate::obs_model::ROOM_TITLE_MAX_CHARS)
                                            .desired_width(f32::INFINITY),
                                    )
                                    .changed()
                                {
                                    crate::obs_model::clamp_room_title_input(
                                        &mut self.profile.room_title,
                                    );
                                    self.save_profile();
                                }
                                ui.add_space(6.0);
                                if ui
                                    .checkbox(&mut self.profile.is_game_topic, "Gaming Category")
                                    .changed()
                                {
                                    self.save_profile();
                                }
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Game Tag").color(TEXT_SECONDARY).size(12.0),
                                    );
                                    if ui
                                        .add_enabled(
                                            !self.is_live,
                                            egui::TextEdit::singleline(
                                                &mut self.profile.game_tag_id,
                                            )
                                            .hint_text("Optional")
                                            .desired_width(160.0),
                                        )
                                        .changed()
                                    {
                                        self.profile.game_tag_name = self
                                            .profile
                                            .cached_game_tags
                                            .iter()
                                            .find(|t| t.id == self.profile.game_tag_id.trim())
                                            .map_or_else(String::new, |t| t.name.clone());
                                        self.save_profile();
                                    }
                                    if !self.profile.game_tag_name.is_empty() {
                                        ui.label(
                                            RichText::new(&self.profile.game_tag_name)
                                                .color(TEXT_MUTED)
                                                .size(11.5),
                                        );
                                    }
                                });

                                ui.add_space(12.0);
                                ui.separator();
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new("TikTok LIVE Engine")
                                        .color(TEXT_PRIMARY)
                                        .strong()
                                        .size(12.5),
                                );
                                let ver_lbl = match (
                                    self.engine_version.as_deref(),
                                    self.engine_standalone,
                                ) {
                                    (Some(v), true) => format!("v{v}  ·  Standalone"),
                                    (Some(v), false) => format!("v{v}  ·  Linked"),
                                    (None, _) => "Not installed".to_string(),
                                };
                                ui.label(RichText::new(ver_lbl).color(TEXT_SECONDARY).size(11.5));

                                if let Some(prog) = &self.engine_download_progress {
                                    let frac = if prog.total_bytes > 0 {
                                        (prog.downloaded_bytes as f32 / prog.total_bytes as f32)
                                            .clamp(0.0, 1.0)
                                    } else {
                                        0.0
                                    };
                                    ui.add_space(4.0);
                                    ui.add(
                                        egui::ProgressBar::new(frac)
                                            .desired_width(ui.available_width())
                                            .text(format!("{:.0}%", frac * 100.0)),
                                    );
                                }
                                if !self.engine_status_text.is_empty() {
                                    ui.label(
                                        RichText::new(&self.engine_status_text)
                                            .color(TEXT_MUTED)
                                            .size(11.0),
                                    );
                                }
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    if self.engine_download_inflight {
                                        if ui.button("Cancel").clicked() {
                                            cancel_engine_dl = true;
                                        }
                                    } else {
                                        let can_check =
                                            !self.engine_check_inflight && !self.is_live;
                                        if ui
                                            .add_enabled(
                                                can_check,
                                                egui::Button::new("Check Update"),
                                            )
                                            .clicked()
                                        {
                                            check_engine_now = true;
                                        }
                                        if let Some(info) = &self.engine_update_info
                                            && info.supported
                                            && (info.update_available || !self.engine_standalone)
                                        {
                                            let lbl = if info.is_browser_repair() {
                                                "Repair Browser Source".to_owned()
                                            } else if info.update_available {
                                                format!("Update to v{}", info.latest.version)
                                            } else {
                                                format!(
                                                    "Install Standalone v{}",
                                                    info.latest.version
                                                )
                                            };
                                            if ui
                                                .add_enabled(
                                                    !self.is_live && !self.is_recording,
                                                    egui::Button::new(
                                                        RichText::new(lbl)
                                                            .color(Color32::WHITE)
                                                            .strong(),
                                                    )
                                                    .fill(OBS_BLUE_SELECTED),
                                                )
                                                .clicked()
                                            {
                                                install_engine_rel = Some(info.latest.clone());
                                            }
                                        }
                                    }
                                });

                                ui.add_space(12.0);
                                ui.separator();
                                ui.add_space(6.0);
                                ui.label(RichText::new("Optional features").strong());
                                ui.small(
                                    "Manage Viewer Wishes, Mobile Casting, Camera Support, official plug-in packs and your own asset-pack extensions in Extension Hub.",
                                );
                                open_hub = icon_label_button(
                                    ui,
                                    ObsIcon::CloudDownload,
                                    "Open Extension Hub",
                                    0.0,
                                    26.0,
                                    true,
                                )
                                .clicked();
                            }
                            SettingsTab::Output => {
                                ui.label(RichText::new("Streaming").strong().size(12.5));
                                self.ui_video_encoder(ui);
                                if let Some(gpu) = self.catalog.gpu_h264() {
                                    let enabled = !self.is_live && !self.is_recording && self.busy_label.is_none();
                                    if ui.add_enabled(enabled, egui::Button::new(format!("Use GPU H.264 ({})", gpu.name))).clicked() {
                                        self.profile.select_video_encoder(&gpu.name);
                                        self.save_profile();
                                    }
                                    ui.small("GPU encodes, CPU stays free. Recommended.");
                                }
                                if let Some(cpu) = self.catalog.cpu_h264() {
                                    let enabled = !self.is_live && !self.is_recording && self.busy_label.is_none();
                                    if ui.add_enabled(enabled, egui::Button::new("Use CPU H.264")).clicked() {
                                        self.profile.select_video_encoder(&cpu.name);
                                        self.save_profile();
                                    }
                                    ui.small("Uses more CPU. Canvas, sources and FPS stay unchanged.");
                                }

                                ui.horizontal(|ui| {
                                    ui.label("Video Bitrate");
                                    if ui
                                        .add_enabled(
                                            !self.is_live,
                                            egui::Slider::new(
                                                &mut self.profile.bitrate_kbps,
                                                800..=12_000,
                                            )
                                            .suffix(" kbps"),
                                        )
                                        .changed()
                                    {
                                        self.save_profile();
                                    }
                                });

                                egui::ComboBox::from_label("Audio Bitrate")
                                    .selected_text(format!(
                                        "{} kbps",
                                        self.profile.audio_bitrate_kbps
                                    ))
                                    .show_ui(ui, |ui| {
                                        for abr in [128, 160, 192, 256] {
                                            if ui
                                                .selectable_value(
                                                    &mut self.profile.audio_bitrate_kbps,
                                                    abr,
                                                    format!("{abr} kbps"),
                                                )
                                                .changed()
                                            {
                                                self.save_profile();
                                            }
                                        }
                                    });

                                ui.separator();
                                ui.label(RichText::new("Recording").strong().size(12.5));
                                ui.horizontal(|ui| {
                                    ui.label("Path");
                                    if ui
                                        .add(
                                            egui::TextEdit::singleline(
                                                &mut self.profile.record_output_dir,
                                            )
                                            .hint_text("Default Videos\\TikTok Rust Lite")
                                            .desired_width(240.0),
                                        )
                                        .changed()
                                    {
                                        self.save_profile();
                                    }
                                    if ui.button("Browse").clicked() {
                                        browse_record_dir = true;
                                    }
                                });
                                ui.horizontal(|ui| {
                                    egui::ComboBox::from_label("Format")
                                        .selected_text(self.profile.record_format.to_uppercase())
                                        .width(90.0)
                                        .show_ui(ui, |ui| {
                                            for fmt in ["mp4", "mkv", "flv"] {
                                                if ui
                                                    .selectable_value(
                                                        &mut self.profile.record_format,
                                                        fmt.to_string(),
                                                        fmt.to_uppercase(),
                                                    )
                                                    .changed()
                                                {
                                                    self.save_profile();
                                                }
                                            }
                                        });
                                    ui.label("Bitrate");
                                    if ui
                                        .add(
                                            egui::DragValue::new(
                                                &mut self.profile.record_bitrate_kbps,
                                            )
                                            .range(0..=30_000)
                                            .speed(250)
                                            .suffix(" kbps"),
                                        )
                                        .on_hover_text("0 = Match stream (min 8000 kbps)")
                                        .changed()
                                    {
                                        self.save_profile();
                                    }
                                });

                                ui.separator();
                                ui.label(RichText::new("Bandwidth Preset").strong().size(12.5));
                                ui.horizontal(|ui| {
                                    ui.label("Upload Speed");
                                    ui.add(
                                        egui::DragValue::new(&mut self.profile.probe_upload_mbps)
                                            .range(0.5..=200.0)
                                            .speed(0.5)
                                            .suffix(" Mbps"),
                                    );
                                    if ui
                                        .add_enabled(
                                            self.can_resize_canvas(),
                                            egui::Button::new("Apply Preset"),
                                        )
                                        .clicked()
                                    {
                                        run_speedtest_calc = true;
                                    }
                                });
                            }
                            SettingsTab::Audio => {
                                ui.label(RichText::new("Audio Mixer").strong().size(12.5));
                                ui.horizontal(|ui| {
                                    let is_vert =
                                        self.profile.mixer_layout == AudioMixerLayout::Vertical;
                                    let mut v = is_vert;
                                    if ui.checkbox(&mut v, "Vertical Mixer Layout").changed() {
                                        self.profile.mixer_layout = if v {
                                            AudioMixerLayout::Vertical
                                        } else {
                                            AudioMixerLayout::Horizontal
                                        };
                                        self.save_profile();
                                    }
                                });
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new("Audio Monitoring Output").strong().size(12.5),
                                );
                                let mon_dev_lbl = resolve_monitor_device_label(
                                    &self.profile.monitor_device_id,
                                    &self.catalog,
                                );
                                let cur_is_default = self.profile.monitor_device_id.trim().is_empty()
                                    || self.profile.monitor_device_id.trim()
                                        == DEFAULT_AUDIO_DEVICE_ID;
                                egui::ComboBox::from_id_salt("settings_audio_monitor_device")
                                    .selected_text(&mon_dev_lbl)
                                    .width(340.0)
                                    .show_ui(ui, |ui| {
                                        let def_lbl =
                                            resolve_monitor_device_label("", &self.catalog);
                                        if ui.selectable_label(cur_is_default, def_lbl).clicked()
                                            && !cur_is_default
                                        {
                                            self.profile.monitor_device_id.clear();
                                            monitor_device_changed = true;
                                        }
                                        for spk in &self.catalog.speakers {
                                            if spk.id == DEFAULT_AUDIO_DEVICE_ID {
                                                continue;
                                            }
                                            let sel = self.profile.monitor_device_id == spk.id;
                                            if ui.selectable_label(sel, &spk.label).clicked()
                                                && !sel
                                            {
                                                self.profile.monitor_device_id = spk.id.clone();
                                                monitor_device_changed = true;
                                            }
                                        }
                                    });
                                if monitor_device_looks_virtual(
                                    &self.profile.monitor_device_id,
                                    &self.catalog,
                                ) {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(
                                                "Using a virtual output (e.g. Voicemeeter) for monitoring can stutter or echo into Desktop Audio. Select your physical Headphones/Speakers here for smooth Mobile Cast monitoring.",
                                            )
                                            .color(Color32::from_rgb(245, 195, 105))
                                            .size(11.0),
                                        )
                                        .wrap(),
                                    );
                                }
                                ui.add_space(6.0);
                                if ui.button("Open Advanced Audio Properties").clicked() {
                                    open_adv_audio = true;
                                }
                            }
                            SettingsTab::Video => {
                                ui.label(
                                    RichText::new("Resolution").color(TEXT_SECONDARY).size(12.0),
                                );
                                let res_presets: &[(i32, i32, &str)] = &[
                                    (1920, 1080, "1080p (1920×1080)"),
                                    (1280, 720, "720p (1280×720)"),
                                    (854, 480, "480p (854×480)"),
                                    (640, 360, "360p (640×360)"),
                                    (256, 144, "144p (256×144)"),
                                    (720, 1600, "720p Portrait Full Layar HP (720×1600)"),
                                    (1080, 2400, "1080p Portrait Full Layar HP (1080×2400)"),
                                    (1080, 1920, "1080p Portrait 9:16 (1080×1920)"),
                                    (720, 1280, "720p Portrait 9:16 (720×1280)"),
                                    (480, 854, "480p Portrait (480×854)"),
                                    (360, 640, "360p Portrait (360×640)"),
                                    (144, 256, "144p Portrait (144×256)"),
                                ];
                                let cur_res_label = res_presets
                                    .iter()
                                    .find(|(w, h, _)| {
                                        *w == self.profile.width && *h == self.profile.height
                                    })
                                    .map(|(_, _, lbl)| (*lbl).to_string())
                                    .unwrap_or_else(|| {
                                        format!("{} × {}", self.profile.width, self.profile.height)
                                    });
                                ui.add_enabled_ui(self.can_resize_canvas(), |ui| {
                                    egui::ComboBox::from_id_salt("settings_video_resolution")
                                        .selected_text(cur_res_label)
                                        .width(240.0)
                                        .show_ui(ui, |ui| {
                                            for &(w, h, label) in res_presets {
                                                if !self.profile.allows_canvas_size(w, h) {
                                                    continue;
                                                }
                                                let current = self.profile.width == w
                                                    && self.profile.height == h;
                                                if ui.selectable_label(current, label).clicked()
                                                    && !current
                                                {
                                                    canvas_size = Some((w, h));
                                                }
                                            }
                                        });
                                });

                                if ui
                                    .checkbox(
                                        &mut self.profile.lock_orientation,
                                        "Lock orientation outside the Scenes tabs",
                                    )
                                    .changed()
                                {
                                    self.save_profile();
                                }

                                ui.add_space(6.0);
                                egui::ComboBox::from_label("Frame Rate")
                                    .selected_text(format!("{} FPS", self.profile.fps))
                                    .show_ui(ui, |ui| {
                                        for f in [60, 50, 30] {
                                            if ui
                                                .selectable_value(
                                                    &mut self.profile.fps,
                                                    f,
                                                    format!("{f} FPS"),
                                                )
                                                .changed()
                                            {
                                                canvas_size = Some((self.profile.width, self.profile.height));
                                            }
                                        }
                                    });
                                ui.add_space(6.0);
                                if ui
                                    .checkbox(
                                        &mut self.profile.mode_adem,
                                        "❄ Mode Adem (hemat laptop: preview lokal diperlambat/dikecilkan, kualitas live ke penonton tetap)",
                                    )
                                    .changed()
                                {
                                    self.save_profile();
                                }
                                ui.small("Saat tidak live preview jalan pelan, saat live yang dihemat cuma preview di layar ini. Canvas, encoder, dan bitrate tidak berubah.");
                                if ui
                                    .checkbox(
                                        &mut self.profile.eco_mode,
                                        "Eco mode (pause preview while live, cap offline preview)",
                                    )
                                    .changed()
                                {
                                    self.save_profile();
                                }
                            }
                            SettingsTab::AutoAdapt => {
                                ui.small("Applies on the next LIVE. Keeps canvas resolution fixed and never increases FPS.");
                                if ui
                                    .checkbox(
                                        &mut self.profile.auto_adapt_enabled,
                                        "Adaptive bitrate and frame rate",
                                    )
                                    .changed()
                                {
                                    self.save_profile();
                                }
                            }
                            SettingsTab::Hotkeys => {
                                ui.small("LIVE highlights require TikTok access and 2 minutes on air. For games, use Ctrl or Alt with a key, or F1–F12.");
                                let mut reset_defaults = false;
                                let mut clear_action = None;
                                egui::ScrollArea::vertical()
                                    .id_salt("obs_hotkeys_scroll")
                                    .max_height(265.0)
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing.y = 4.0;
                                        for action in HotkeyAction::ALL {
                                            let is_capturing =
                                                self.capturing_hotkey == Some(action);
                                            let cur_binding = self.profile.hotkeys.get(action);
                                            let key_text = if is_capturing {
                                                "Press key...".to_string()
                                            } else if let Some(b) = cur_binding {
                                                b.display_label()
                                            } else {
                                                "Unbound".to_string()
                                            };

                                            ui.horizontal(|ui| {
                                                ui.add_sized(
                                                    [195.0, 24.0],
                                                    egui::Label::new(
                                                        RichText::new(action.label())
                                                            .color(TEXT_PRIMARY)
                                                            .size(12.0),
                                                    )
                                                    .truncate(),
                                                );
                                                let bind_btn = egui::Button::new(
                                                    RichText::new(&key_text)
                                                        .color(if is_capturing {
                                                            Color32::WHITE
                                                        } else if cur_binding.is_some() {
                                                            TEXT_PRIMARY
                                                        } else {
                                                            TEXT_MUTED
                                                        })
                                                        .size(11.5),
                                                )
                                                .fill(if is_capturing {
                                                    OBS_BLUE_SELECTED
                                                } else {
                                                    BG_STAGE
                                                })
                                                .stroke(Stroke::new(
                                                    1.0_f32,
                                                    if is_capturing {
                                                        OBS_BLUE_ACCENT
                                                    } else {
                                                        BORDER_CONTROL
                                                    },
                                                ))
                                                .corner_radius(CornerRadius::same(4));
                                                if ui
                                                    .add_sized([132.0, 24.0], bind_btn)
                                                    .on_hover_text("Click to bind key")
                                                    .clicked()
                                                {
                                                    self.capturing_hotkey = if is_capturing {
                                                        None
                                                    } else {
                                                        Some(action)
                                                    };
                                                }
                                                let has_bind = cur_binding.is_some();
                                                if icon_button(
                                                    ui,
                                                    ObsIcon::Close,
                                                    24.0,
                                                    if has_bind {
                                                        ICON_IDLE
                                                    } else {
                                                        Color32::from_rgb(66, 74, 90)
                                                    },
                                                    BG_ROW_HOVER,
                                                    "Clear",
                                                )
                                                .clicked()
                                                    && has_bind
                                                {
                                                    clear_action = Some(action);
                                                }
                                            });
                                        }
                                    });

                                ui.add_space(6.0);
                                ui.separator();
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(
                                            "Arrows: Nudge  |  1-9: Scenes  |  Esc: Cancel",
                                        )
                                        .color(TEXT_MUTED)
                                        .size(10.5),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.button("Reset Defaults").clicked() {
                                            reset_defaults = true;
                                        }
                                    });
                                });

                                if let Some(act) = clear_action {
                                    self.profile.hotkeys.set(act, None);
                                    if self.capturing_hotkey == Some(act) {
                                        self.capturing_hotkey = None;
                                    }
                                    self.save_profile();
                                }
                                if reset_defaults {
                                    self.profile.hotkeys = HotkeyMap::default();
                                    self.capturing_hotkey = None;
                                    self.save_profile();
                                }
                            }
                            SettingsTab::About => {
                                const NOTICE_TEXT: &str = include_str!("../../../../../NOTICE");
                                const REPO_URL: &str =
                                    "https://github.com/hayzeedsukacuking/tiktok-studio-lite";
                                ui.label(
                                    RichText::new(concat!("TikTok Rust Lite v", env!("CARGO_PKG_VERSION")))
                                        .strong()
                                        .color(TEXT_PRIMARY)
                                        .size(14.0),
                                );
                                ui.label(
                                    RichText::new(
                                        "License: GNU General Public License v3.0 (GPL-3.0-only)",
                                    )
                                    .color(TEXT_SECONDARY)
                                    .size(11.5),
                                );
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Repository:")
                                            .color(TEXT_SECONDARY)
                                            .size(11.5),
                                    );
                                    ui.hyperlink(REPO_URL);
                                });
                                ui.add_space(6.0);
                                egui::Frame::new()
                                    .fill(BG_STAGE)
                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(Margin::same(10))
                                    .show(ui, |ui| {
                                        egui::ScrollArea::vertical()
                                            .id_salt("settings_about_notice_scroll")
                                            .max_height(280.0)
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(NOTICE_TEXT)
                                                            .monospace()
                                                            .color(TEXT_SECONDARY)
                                                            .size(10.5),
                                                    )
                                                    .wrap(),
                                                );
                                            });
                                    });
                            }
                        }
                    });
                });
                ui.add_space(6.0);
                ui.separator();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let done_btn = egui::Button::new(
                        RichText::new("Done")
                            .color(Color32::WHITE)
                            .strong()
                            .size(12.0),
                    )
                    .fill(OBS_BLUE_SELECTED)
                    .stroke(Stroke::new(1.0_f32, OBS_BLUE_ACCENT))
                    .corner_radius(CornerRadius::same(4))
                    .min_size(Vec2::new(84.0, 28.0));
                    if ui.add(done_btn).clicked() {
                        clicked_done_settings = true;
                    }
                });
            },
        );

        if browse_record_dir {
            self.spawn_native_record_folder_picker();
        }
        if open_adv_audio {
            self.show_advanced_audio_modal = true;
        }
        if monitor_device_changed {
            self.push_monitor_device();
            self.save_profile();
        }
        if run_speedtest_calc {
            self.apply_speedtest_recommendation();
        }
        if cancel_engine_dl {
            self.engine_download_cancel.store(true, Ordering::SeqCst);
        }
        if check_engine_now {
            self.check_engine_updates(false);
        }
        if let Some(rel) = install_engine_rel {
            self.start_engine_cdn_install(rel, ctx);
        }
        if open_hub {
            self.hub.open = true;
            open = false;
            self.save_profile();
        }
        if let Some((width, height)) = canvas_size {
            self.apply_canvas_size(width, height);
        }
        if clicked_done_settings {
            self.save_profile();
            open = false;
        }
        if !open {
            self.capturing_hotkey = None;
        }
        self.show_settings_modal = open;
    }
}
