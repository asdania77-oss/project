use super::*;

impl StudioLiteApp {
    pub(in crate::app) fn ui_modal_manage_broadcast(&mut self, ctx: &egui::Context) {
        if !self.show_manage_broadcast_modal {
            return;
        }
        let mut open = self.show_manage_broadcast_modal;
        let mut close_now = false;
        let mut trigger_tag_refresh = false;
        let mut open_boost_now = false;
        let mut open_account_now = false;
        let mut picked_tag: Option<(String, String)> = None;

        show_studio_modal(
            ctx,
            "obs_manage_broadcast_modal",
            "Manage Broadcast",
            None,
            440.0,
            &mut open,
            |ui, inner_w| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Stream Title")
                            .color(TEXT_SECONDARY)
                            .size(11.5),
                    );
                    let title_chars = self.profile.room_title.chars().count();
                    let counter_col = if title_chars > crate::obs_model::ROOM_TITLE_MAX_CHARS {
                        STATE_RED
                    } else if title_chars == crate::obs_model::ROOM_TITLE_MAX_CHARS {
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
                ui.add_space(2.0);
                if ui
                    .add_enabled(
                        !self.is_live,
                        egui::TextEdit::singleline(&mut self.profile.room_title)
                            .hint_text("Live Stream")
                            .char_limit(crate::obs_model::ROOM_TITLE_MAX_CHARS)
                            .desired_width(inner_w)
                            .margin(Margin::symmetric(10, 6)),
                    )
                    .changed()
                {
                    crate::obs_model::clamp_room_title_input(&mut self.profile.room_title);
                    self.save_profile();
                }
                if self.profile.room_title.chars().count() > crate::obs_model::ROOM_TITLE_MAX_CHARS
                    && !self.is_live
                {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("TikTok allows at most 32 characters for stream titles.")
                                .color(STATE_AMBER)
                                .size(11.0),
                        );
                        if ui.small_button("Trim to 32").clicked() {
                            crate::obs_model::clamp_room_title_input(&mut self.profile.room_title);
                            self.save_profile();
                        }
                    });
                }

                ui.add_space(10.0);
                if ui
                    .add_enabled(
                        !self.is_live,
                        egui::Checkbox::new(&mut self.profile.is_game_topic, "Gaming Category"),
                    )
                    .changed()
                {
                    self.save_profile();
                }

                ui.add_space(8.0);
                ui.label(RichText::new("Game").color(TEXT_SECONDARY).size(11.5));
                ui.add_space(2.0);

                let combo_w = (inner_w - 34.0).max(180.0);
                let popup_id = Id::new("manage_bc_game_dropdown_popup");
                let selected_label = if self.profile.game_tag_name.is_empty() {
                    "Select game...".to_string()
                } else {
                    self.profile.game_tag_name.clone()
                };
                let has_game = !self.profile.game_tag_name.is_empty();
                let is_open = ui.memory(|m| m.is_popup_open(popup_id));

                let mut dropdown_resp_opt = None;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let sense = if self.is_live {
                        Sense::hover()
                    } else {
                        Sense::click()
                    };
                    let (dd_rect, dd_resp) =
                        ui.allocate_exact_size(Vec2::new(combo_w, 28.0), sense);
                    let dd_fill = if is_open {
                        Color32::from_rgb(32, 40, 56)
                    } else if dd_resp.hovered() && !self.is_live {
                        Color32::from_rgb(35, 43, 60)
                    } else {
                        BG_SURFACE
                    };
                    let dd_stroke = if is_open {
                        OBS_BLUE_ACCENT
                    } else {
                        BORDER_CONTROL
                    };
                    ui.painter().rect(
                        dd_rect,
                        CornerRadius::same(5),
                        dd_fill,
                        Stroke::new(1.0_f32, dd_stroke),
                        StrokeKind::Inside,
                    );
                    let text_col = if self.is_live {
                        TEXT_MUTED
                    } else if has_game {
                        TEXT_PRIMARY
                    } else {
                        TEXT_MUTED
                    };
                    let galley = ui.painter().layout(
                        selected_label.clone(),
                        FontId::proportional(12.0),
                        text_col,
                        (combo_w - 32.0).max(60.0),
                    );
                    ui.painter()
                        .with_clip_rect(dd_rect.shrink2(Vec2::new(10.0, 2.0)))
                        .galley(
                            Pos2::new(
                                dd_rect.min.x + 10.0,
                                dd_rect.center().y - galley.size().y * 0.5,
                            ),
                            galley,
                            text_col,
                        );
                    let chev_rect = Rect::from_center_size(
                        Pos2::new(dd_rect.max.x - 14.0, dd_rect.center().y),
                        Vec2::splat(15.0),
                    );
                    paint_icon(
                        ui.painter(),
                        chev_rect,
                        ObsIcon::Down,
                        if self.is_live { TEXT_MUTED } else { ICON_IDLE },
                    );
                    if dd_resp.clicked() && !self.is_live {
                        ui.memory_mut(|m| m.toggle_popup(popup_id));
                        self.game_tag_search.clear();
                    }
                    dropdown_resp_opt = Some(dd_resp);

                    let refreshing = self.game_tags_inflight.load(Ordering::SeqCst);
                    let (ref_rect, ref_resp) = ui.allocate_exact_size(
                        Vec2::splat(28.0),
                        if refreshing {
                            Sense::hover()
                        } else {
                            Sense::click()
                        },
                    );
                    let ref_fill = if ref_resp.hovered() && !refreshing {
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
                        if refreshing {
                            TEXT_MUTED
                        } else if ref_resp.hovered() {
                            Color32::WHITE
                        } else {
                            ICON_IDLE
                        },
                    );
                    if ref_resp.on_hover_text("Refresh games").clicked() && !refreshing {
                        trigger_tag_refresh = true;
                    }
                });

                if let Some(dd_resp) = dropdown_resp_opt {
                    let filtered =
                        filter_game_tags(&self.profile.cached_game_tags, &self.game_tag_search);
                    egui::popup_below_widget(
                        ui,
                        popup_id,
                        &dd_resp,
                        egui::PopupCloseBehavior::CloseOnClickOutside,
                        |ui| {
                            ui.set_width((combo_w - 8.0).max(200.0));
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.add(
                                egui::TextEdit::singleline(&mut self.game_tag_search)
                                    .hint_text("Search game...")
                                    .desired_width(f32::INFINITY)
                                    .margin(Margin::symmetric(8, 5)),
                            );
                            ui.separator();
                            egui::ScrollArea::vertical()
                                .id_salt("manage_bc_games_scroll")
                                .max_height(190.0)
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    if has_game
                                        && ui
                                            .add_sized(
                                                [ui.available_width(), 24.0],
                                                egui::Button::new(
                                                    RichText::new("None")
                                                        .color(TEXT_MUTED)
                                                        .size(12.0),
                                                )
                                                .fill(Color32::TRANSPARENT)
                                                .stroke(Stroke::NONE),
                                            )
                                            .clicked()
                                    {
                                        picked_tag = Some((String::new(), String::new()));
                                        self.game_tag_search.clear();
                                        ui.memory_mut(|m| m.close_popup());
                                    }
                                    if filtered.is_empty() {
                                        ui.label(
                                            RichText::new(
                                                if self.game_tags_inflight.load(Ordering::SeqCst) {
                                                    "Loading..."
                                                } else {
                                                    "No games"
                                                },
                                            )
                                            .color(TEXT_MUTED)
                                            .size(11.5),
                                        );
                                    } else {
                                        for tag in filtered.into_iter().take(100) {
                                            let selected = self.profile.game_tag_id == tag.id;
                                            let row_btn = egui::Button::new(
                                                RichText::new(&tag.name)
                                                    .color(if selected {
                                                        Color32::WHITE
                                                    } else {
                                                        TEXT_PRIMARY
                                                    })
                                                    .size(12.0),
                                            )
                                            .fill(if selected {
                                                OBS_BLUE_SELECTED
                                            } else {
                                                Color32::TRANSPARENT
                                            })
                                            .stroke(Stroke::NONE)
                                            .corner_radius(CornerRadius::same(4));
                                            if ui
                                                .add_sized([ui.available_width(), 24.0], row_btn)
                                                .clicked()
                                            {
                                                picked_tag =
                                                    Some((tag.id.clone(), tag.name.clone()));
                                                self.game_tag_search.clear();
                                                ui.memory_mut(|m| m.close_popup());
                                            }
                                        }
                                    }
                                });
                        },
                    );
                }

                modal_footer_sep(ui, inner_w);
                ui.horizontal(|ui| {
                    let boost_cnt = self.boost_cards.len();
                    let boost_lbl = if boost_cnt > 0 {
                        format!("Boost Cards ({boost_cnt})")
                    } else {
                        "Boost Cards".to_string()
                    };
                    if ui
                        .add(egui::Button::new(boost_lbl).min_size(Vec2::new(0.0, 28.0)))
                        .clicked()
                    {
                        open_boost_now = true;
                    }
                    let acct_lbl = if self.logged_in {
                        format_account_handle(&self.nickname, &self.uid)
                    } else {
                        "Sign In".to_string()
                    };
                    if ui
                        .add(egui::Button::new(acct_lbl).min_size(Vec2::new(0.0, 28.0)))
                        .clicked()
                    {
                        open_account_now = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if modal_primary_button(ui, "Done", true).clicked() {
                            close_now = true;
                        }
                    });
                });
            },
        );

        if trigger_tag_refresh {
            self.fetch_game_tags();
        }
        if let Some((tid, tname)) = picked_tag {
            self.profile.game_tag_id = tid;
            self.profile.game_tag_name = tname;
            self.save_profile();
        }
        if open_boost_now {
            self.show_boost_cards_modal = true;
            if self.logged_in && !self.boost_cards_fetched_session {
                self.fetch_boost_cards(false);
            }
        }
        if open_account_now {
            self.show_account_modal = true;
        }
        if close_now {
            open = false;
        }
        self.show_manage_broadcast_modal = open;
    }

    pub(in crate::app) fn ui_modal_boost_cards(&mut self, ctx: &egui::Context) {
        if !self.show_boost_cards_modal {
            return;
        }
        let mut open = self.show_boost_cards_modal;
        let mut trigger_refresh = false;
        let mut pending_use: Option<(String, String)> = None;

        let loading = self.boost_cards_inflight.load(Ordering::SeqCst);
        let consume_busy = self.boost_consume_inflight.load(Ordering::SeqCst);
        let active_boost = self.has_active_boost();
        let now = now_unix_secs();
        show_studio_modal(
            ctx,
            "obs_boost_cards_modal",
            "Boost Cards",
            None,
            416.0,
            &mut open,
            |ui, _inner_w| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Cards").color(TEXT_SECONDARY).size(12.0));
                    paint_count_pill(ui, self.boost_cards.len());
                    if active_boost {
                        let pill_label = if self.boosted_users > 0 {
                            format!("+{} boosted", self.boosted_users)
                        } else {
                            let rem = (self.active_boost_end_time - now).max(0);
                            if rem > 0 {
                                format!("Active ({})", format_boost_duration(rem))
                            } else {
                                "Active".to_string()
                            }
                        };
                        paint_status_pill(
                            ui,
                            STATE_EMERALD,
                            Color32::from_rgb(17, 34, 28),
                            Color32::from_rgb(26, 58, 46),
                            STATE_EMERALD,
                            &pill_label,
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let can_refresh =
                            self.logged_in && self.bridge.is_some() && !loading && !consume_busy;
                        if dock_button(ui, can_refresh, "Refresh").clicked() {
                            trigger_refresh = true;
                        }
                        if loading {
                            ui.spinner();
                        }
                    });
                });

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);

                if !self.logged_in {
                    egui::Frame::new()
                        .fill(BG_STAGE)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(12, 18))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new("Sign in first").color(TEXT_MUTED).size(12.5),
                                );
                            });
                        });
                } else if self.boost_cards.is_empty() {
                    let (msg, detail, is_error) = if loading {
                        ("Loading...", None, false)
                    } else if let Some(error) = &self.boost_cards_error {
                        ("Couldn't load Boost Cards", Some(error.as_str()), true)
                    } else {
                        (
                            "No Boost Cards available",
                            Some("This TikTok account doesn't currently have any Boost Cards."),
                            false,
                        )
                    };
                    egui::Frame::new()
                        .fill(BG_STAGE)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(12, 18))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new(msg)
                                        .color(if is_error { STATE_RED } else { TEXT_MUTED })
                                        .size(12.5),
                                );
                                if let Some(detail) = detail {
                                    ui.add_space(4.0);
                                    ui.label(RichText::new(detail).color(TEXT_MUTED).size(11.5));
                                }
                            });
                        });
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("obs_boost_cards_scroll")
                        .max_height(280.0)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 5.0;
                            for card in &self.boost_cards {
                                let expired = card.expire_time > 0 && card.expire_time <= now;
                                let dur = format_boost_duration(card.effective_duration_sec);
                                let exp = format_boost_expiry(card.expire_time, now);
                                let meta = match (dur.is_empty(), exp.is_empty()) {
                                    (false, false) => format!("{dur}  ·  {exp}"),
                                    (false, true) => dur,
                                    (true, false) => exp,
                                    (true, true) => String::new(),
                                };
                                let blocker = boost_use_blocker(
                                    self.logged_in,
                                    self.is_live,
                                    active_boost,
                                    expired,
                                );
                                let can_use =
                                    blocker.is_none() && !consume_busy && self.bridge.is_some();

                                egui::Frame::new()
                                    .fill(BG_STAGE)
                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                    .corner_radius(CornerRadius::same(5))
                                    .inner_margin(Margin::symmetric(10, 8))
                                    .show(ui, |ui| {
                                        let row_w = ui.available_width();
                                        let btn_w = 56.0_f32;
                                        let left_w = (row_w - btn_w - 10.0).max(120.0);
                                        ui.horizontal(|ui| {
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(left_w, 0.0),
                                                Layout::top_down(Align::LEFT),
                                                |ui| {
                                                    ui.set_max_width(left_w);
                                                    ui.spacing_mut().item_spacing.y = 2.0;
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(&card.name)
                                                                .color(if expired {
                                                                    TEXT_MUTED
                                                                } else {
                                                                    TEXT_PRIMARY
                                                                })
                                                                .strong()
                                                                .size(12.5),
                                                        )
                                                        .truncate(),
                                                    );
                                                    if !meta.is_empty() {
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(meta)
                                                                    .color(TEXT_MUTED)
                                                                    .size(11.0),
                                                            )
                                                            .truncate(),
                                                        );
                                                    }
                                                },
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    let btn = if can_use {
                                                        egui::Button::new(
                                                            RichText::new("Use")
                                                                .color(Color32::WHITE)
                                                                .strong()
                                                                .size(12.0),
                                                        )
                                                        .fill(ACCENT_CRIMSON)
                                                        .stroke(Stroke::NONE)
                                                        .min_size(Vec2::new(btn_w, DOCK_BUTTON_H))
                                                    } else {
                                                        egui::Button::new(
                                                            RichText::new("Use")
                                                                .color(TEXT_MUTED)
                                                                .size(12.0),
                                                        )
                                                        .min_size(Vec2::new(btn_w, DOCK_BUTTON_H))
                                                    };
                                                    let resp = ui.add_enabled(can_use, btn);
                                                    if can_use {
                                                        if resp.clicked() {
                                                            pending_use = Some((
                                                                card.id.clone(),
                                                                card.task_id.clone(),
                                                            ));
                                                        }
                                                    } else {
                                                        let tip =
                                                            blocker.unwrap_or(if consume_busy {
                                                                "Please wait"
                                                            } else {
                                                                "Starting"
                                                            });
                                                        resp.on_disabled_hover_text(tip);
                                                    }
                                                },
                                            );
                                        });
                                    });
                            }
                        });
                }
            },
        );

        if trigger_refresh {
            self.fetch_boost_cards(true);
        }
        if let Some((card_id, task_id)) = pending_use {
            self.pending_confirm = Some(ConfirmAction::ConsumeBoostCard { card_id, task_id });
        }
        self.show_boost_cards_modal = open;
    }
}
