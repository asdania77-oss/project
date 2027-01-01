use super::*;

pub(super) fn render_qr_texture(ctx: &egui::Context, content: &str) -> Option<TextureHandle> {
    let code = QrCode::new(content.as_bytes()).ok()?;
    let width = code.width();
    let quiet = 4usize;
    let scale = 6usize;
    let side = (width + quiet * 2) * scale;
    let mut pixels = vec![Color32::WHITE; side * side];

    for y in 0..width {
        for x in 0..width {
            if code[(x, y)] == qrcode::Color::Dark {
                for dy in 0..scale {
                    for dx in 0..scale {
                        let px = (x + quiet) * scale + dx;
                        let py = (y + quiet) * scale + dy;
                        pixels[py * side + px] = Color32::from_rgb(12, 14, 18);
                    }
                }
            }
        }
    }

    let img = ColorImage {
        size: [side, side],
        pixels,
    };
    Some(ctx.load_texture("tiktok_login_qr", img, TextureOptions::NEAREST))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedQrPayload {
    token: String,
    client_secret: String,
    qr_url: String,
    qr_png_base64: String,
}

fn parse_qr_response_payload(res: &Value) -> Option<ParsedQrPayload> {
    let data = &res["data"];
    let token = data["token"].as_str().unwrap_or("").trim().to_string();
    let client_secret = data["clientSecret"].as_str().unwrap_or("").to_string();
    let qr_url = data["qrcode_index_url"].as_str().unwrap_or("").to_string();
    let qr_png_base64 = data["qrPngBase64"]
        .as_str()
        .or_else(|| data["qrcode"].as_str().filter(|s| !s.starts_with("http")))
        .unwrap_or("")
        .to_string();
    if token.is_empty() || (qr_url.is_empty() && qr_png_base64.is_empty()) {
        None
    } else {
        Some(ParsedQrPayload {
            token,
            client_secret,
            qr_url,
            qr_png_base64,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedAuthFields {
    logged_in: bool,
    uid: String,
    nickname: String,
    avatar_url: String,
    live_room_id: String,
}

fn parse_auth_status_fields(auth: &Value) -> ParsedAuthFields {
    let logged_in = auth["loggedIn"].as_bool().unwrap_or(false);
    if !logged_in {
        return ParsedAuthFields {
            logged_in: false,
            uid: String::new(),
            nickname: String::new(),
            avatar_url: String::new(),
            live_room_id: String::new(),
        };
    }
    ParsedAuthFields {
        logged_in: true,
        uid: auth["uid"].as_str().unwrap_or("").trim().to_string(),
        nickname: auth["nickname"].as_str().unwrap_or("").trim().to_string(),
        avatar_url: auth["avatarUrl"].as_str().unwrap_or("").trim().to_string(),
        live_room_id: auth["liveRoomId"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AccountEngineActions {
    can_retry_engine: bool,
    can_import_session: bool,
    can_bridge_login: bool,
}

fn compute_account_engine_actions(
    bridge_connected: bool,
    busy: bool,
    engine_download_inflight: bool,
    is_live: bool,
    is_recording: bool,
) -> AccountEngineActions {
    let can_act = !busy && !engine_download_inflight && !is_live;
    AccountEngineActions {
        can_retry_engine: !bridge_connected && can_act && !is_recording,
        can_import_session: can_act && !is_recording,
        can_bridge_login: bridge_connected && can_act,
    }
}

impl StudioLiteApp {
    pub(in crate::app) fn retry_engine_connection(&mut self) {
        if self.engine_download_inflight
            || self.busy_label.is_some()
            || self.is_live
            || self.is_recording
        {
            return;
        }
        if let Some(old) = self.bridge.take() {
            old.shutdown();
        }
        self.mediasdk_ready = false;
        self.ttnet_ready = false;
        self.metasec_ready = false;
        self.scene_synced_once = false;
        self.error_banner = None;
        self.busy_label = Some("Reconnecting streaming engine...".into());
        Self::spawn_bridge_boot(
            self.project_root.clone(),
            self.eager_cameras_for_boot(),
            self.tx.clone(),
        );
    }

    pub(super) fn import_original_session(&mut self) {
        if self.engine_download_inflight || self.busy_label.is_some() {
            return;
        }
        let own_pid = self.bridge.as_ref().map_or(0, |b| b.child_pid());
        let allowed = if own_pid > 0 { vec![own_pid] } else { vec![] };
        if let Err(e) = check_no_conflicting_tiktok_studio(&allowed) {
            self.error_banner = Some(e);
            return;
        }
        let Some(orig_dir) = default_original_tiktok_appdata() else {
            self.error_banner = Some("AppData folder not found.".into());
            return;
        };
        if let Some(old) = self.bridge.take() {
            old.shutdown();
        }
        self.mediasdk_ready = false;
        self.ttnet_ready = false;
        self.metasec_ready = false;
        self.scene_synced_once = false;
        let dst = studio_core::session_import::account_dir(&self.userdata_dir());
        match copy_original_session_storage(&orig_dir, &dst) {
            Ok(_) => {
                self.error_banner = None;
                self.busy_label = Some("Importing session...".into());
                Self::spawn_bridge_boot(
                    self.project_root.clone(),
                    self.eager_cameras_for_boot(),
                    self.tx.clone(),
                );
            }
            Err(e) => {
                self.error_banner = Some(e);
                Self::spawn_bridge_boot(
                    self.project_root.clone(),
                    self.eager_cameras_for_boot(),
                    self.tx.clone(),
                );
            }
        }
    }

    pub(super) fn start_browser_login(&mut self) {
        let Some(client) = self.bridge.clone() else {
            return;
        };
        self.busy_label = Some("Signing in...".into());
        self.error_banner = None;
        let tx = self.tx.clone();
        thread::spawn(move || {
            match client.call("auth.openBrowserLogin", json!({}), Duration::from_secs(300)) {
                Ok(_) => {
                    let auth = client
                        .call("auth.getStatus", json!({}), Duration::from_secs(14))
                        .unwrap_or_else(|_| json!({"loggedIn": false}));
                    let _ = tx.send(WorkerMsg::AuthUpdated(auth));
                }
                Err(e) => {
                    let _ = tx.send(WorkerMsg::Error(format!("Sign-in failed: {e}")));
                }
            }
        });
    }

    pub(super) fn request_qr_login(&mut self) {
        let Some(client) = self.bridge.clone() else {
            return;
        };
        self.busy_label = Some("Loading QR...".into());
        self.error_banner = None;
        self.qr_scan_status = "loading".into();
        let tx = self.tx.clone();
        thread::spawn(move || {
            match client.call("auth.getQrCode", json!({}), Duration::from_secs(18)) {
                Ok(res) => match parse_qr_response_payload(&res) {
                    Some(parsed) => {
                        let _ = tx.send(WorkerMsg::QrReady {
                            qr_url: parsed.qr_url,
                            qr_png_base64: parsed.qr_png_base64,
                            token: parsed.token,
                            client_secret: parsed.client_secret,
                        });
                    }
                    None => {
                        let _ = tx.send(WorkerMsg::Error(
                            "QR code unavailable. Try Browser Login or Import Session.".into(),
                        ));
                    }
                },
                Err(e) => {
                    let _ = tx.send(WorkerMsg::Error(format!("QR request failed: {e}")));
                }
            }
        });
    }

    /// Cek berkala ringan (20 detik, hanya saat login & tidak live dari
    /// aplikasi ini): apakah akun login sedang live di tempat lain?
    /// Hasilnya masuk apply_auth_json yang auto-nyambungkan overlay.
    pub(super) fn poll_auto_live_if_needed(&mut self) {
        if !self.logged_in || self.is_live || self.qr_token.is_some() {
            return;
        }
        if self.last_auto_live_check.elapsed() < Duration::from_secs(20) {
            return;
        }
        if self.auto_live_check_inflight.swap(true, Ordering::SeqCst) {
            return;
        }
        self.last_auto_live_check = Instant::now();
        let Some(client) = self.bridge.clone() else {
            self.auto_live_check_inflight.store(false, Ordering::SeqCst);
            return;
        };
        let inflight = Arc::clone(&self.auto_live_check_inflight);
        let tx = self.tx.clone();
        thread::spawn(move || {
            if let Ok(auth) = client.call("auth.getStatus", json!({}), Duration::from_secs(14)) {
                let _ = tx.send(WorkerMsg::AuthUpdated(auth));
            }
            inflight.store(false, Ordering::SeqCst);
        });
    }

    pub(super) fn poll_qr_if_needed(&mut self) {
        let Some(token) = self.qr_token.clone() else {
            return;
        };
        if self.last_qr_poll.elapsed() < Duration::from_millis(1600) {
            return;
        }
        if self.qr_poll_inflight.swap(true, Ordering::SeqCst) {
            return;
        }
        self.last_qr_poll = Instant::now();
        let Some(client) = self.bridge.clone() else {
            self.qr_poll_inflight.store(false, Ordering::SeqCst);
            return;
        };
        let secret = self.qr_client_secret.clone();
        let inflight = Arc::clone(&self.qr_poll_inflight);
        let tx = self.tx.clone();

        thread::spawn(move || {
            if let Ok(res) = client.call(
                "auth.checkQrConnect",
                json!({ "token": token, "clientSecret": secret }),
                Duration::from_secs(12),
            ) {
                let status = res["data"]["status"].as_str().unwrap_or("new").to_string();
                let auth = if status == "confirmed" {
                    if res["auth"].is_object() {
                        Some(res["auth"].clone())
                    } else {
                        client
                            .call("auth.getStatus", json!({}), Duration::from_secs(12))
                            .ok()
                    }
                } else {
                    None
                };
                let _ = tx.send(WorkerMsg::QrPollState { status, auth });
            }
            inflight.store(false, Ordering::SeqCst);
        });
    }

    pub(super) fn logout_account(&mut self) {
        let Some(client) = self.bridge.clone() else {
            self.error_banner = Some("Restart TikTok Rust Lite to complete sign out.".into());
            return;
        };
        self.busy_label = Some("Signing out...".into());
        self.error_banner = None;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let msg = match client.call("auth.logout", json!({}), Duration::from_secs(15)) {
                Ok(auth) if auth["loggedIn"] == false => WorkerMsg::AuthUpdated(auth),
                Ok(_) => WorkerMsg::Error("Sign out was not confirmed. Please retry.".into()),
                Err(err) => WorkerMsg::Error(format!("Sign out failed: {err}")),
            };
            let _ = tx.send(msg);
        });
    }

    pub(super) fn clear_account_cache(&mut self) {
        self.uid.clear();
        self.nickname.clear();
        self.host_avatar_url.clear();
        self.qr_token = None;
        self.qr_client_secret.clear();
        self.qr_scan_status.clear();
        self.qr_texture = None;
        self.show_boost_cards_modal = false;
        self.boost_cards.clear();
        self.boost_cards_error = None;
        self.boost_cards_fetched_session = false;
        self.clear_active_boost();
        self.live_feed.reset_for_new_room();
        self.gift_goal.reset_session();
        self.host_notices.begin_room("");
        self.live_chat_draft.clear();
        self.live_chat_sending = false;
        self.avatar_pending.clear();
        self.avatar_failed.clear();
        self.avatar_lru.clear();
        self.avatar_textures.clear();
        self.avatar_raw_images.clear();
        self.alert_queue.clear();
        self.active_alert = None;
        self.last_alert_sound_at = None;
        self.alert_preview_texture = None;
        self.alert_last_rendered_key.clear();
        self.wish_session = WishSession::default();
        self.invalidate_visible_wishes();
    }

    pub(super) fn apply_auth_json(&mut self, auth: &Value) {
        let parsed = parse_auth_status_fields(auth);
        let account_changed = !parsed.uid.is_empty() && self.uid != parsed.uid;
        if self.logged_in && (!parsed.logged_in || account_changed) {
            self.clear_account_cache();
            self.live_report = live_report::LiveReportTracker::new();
        }
        self.logged_in = parsed.logged_in;
        if parsed.logged_in {
            if !parsed.uid.is_empty() {
                self.uid = parsed.uid;
            }
            if !parsed.nickname.is_empty() {
                self.nickname = parsed.nickname;
            }
            if !parsed.avatar_url.is_empty() {
                self.host_avatar_url = parsed.avatar_url.clone();
                for item in &mut self.live_feed.items {
                    if item.kind == LiveFeedKind::HostChat && item.avatar_url.is_empty() {
                        item.avatar_url = parsed.avatar_url.clone();
                    }
                }
            }
        }
        // Auto-nyambung overlay: akun yang login ternyata sedang live
        // (live dimulai dari HP / aplikasi restart saat live) -> langsung
        // sambungkan feed event ke room itu tanpa setting manual.
        if parsed.logged_in && !self.is_live {
            if !parsed.live_room_id.is_empty()
                && parsed.live_room_id != self.auto_im_room_id
            {
                self.auto_im_room_id = parsed.live_room_id.clone();
                self.live_feed.reset_for_new_room();
                self.host_notices.begin_room(&parsed.live_room_id);
                self.start_live_im_feed(parsed.live_room_id);
            } else if parsed.live_room_id.is_empty() && !self.auto_im_room_id.is_empty() {
                // Live akun login sudah selesai: putuskan feed otomatis.
                self.auto_im_room_id.clear();
                self.live_feed.connected = false;
                if let Some(client) = self.bridge.clone() {
                    thread::spawn(move || {
                        let _ = client.call("im.stop", json!({}), Duration::from_secs(5));
                    });
                }
            }
        }
        let root = self.userdata_dir();
        self.hub.accounts.remember(&root, &self.nickname, &self.uid);
        if self.profile.last_nickname != self.nickname || self.profile.last_uid != self.uid {
            self.profile.last_nickname.clone_from(&self.nickname);
            self.profile.last_uid.clone_from(&self.uid);
            self.save_profile();
        }
    }

    pub(super) fn ui_modal_account_and_qr(&mut self, ctx: &egui::Context) {
        if !self.show_account_modal {
            return;
        }
        let mut open = self.show_account_modal;
        show_studio_modal(
            ctx,
            "obs_account_modal",
            "Account",
            None,
            390.0,
            &mut open,
            |ui, _inner_w| {
                self.account_switcher(ui);
                let actions = compute_account_engine_actions(
                    self.bridge.is_some(),
                    self.busy_label.is_some(),
                    self.engine_download_inflight,
                    self.is_live,
                    self.is_recording,
                );

                if self.bridge.is_none() {
                    let status_text = if self.engine_download_inflight {
                        "Installing streaming engine..."
                    } else {
                        self.busy_label
                            .as_deref()
                            .unwrap_or("Streaming engine offline")
                    };
                    let is_busy = self.engine_download_inflight || self.busy_label.is_some();
                    let (dot_col, bg_col, border_col) = if is_busy {
                        (
                            STATE_AMBER,
                            Color32::from_rgb(36, 29, 16),
                            Color32::from_rgb(66, 51, 24),
                        )
                    } else {
                        (
                            STATE_RED,
                            Color32::from_rgb(38, 19, 24),
                            Color32::from_rgb(72, 32, 40),
                        )
                    };
                    let mut retry_clicked = false;
                    egui::Frame::new()
                        .fill(bg_col)
                        .stroke(Stroke::new(1.0_f32, border_col))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                paint_status_pill(
                                    ui,
                                    dot_col,
                                    BG_STAGE,
                                    border_col,
                                    dot_col,
                                    status_text,
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let fill = if actions.can_retry_engine {
                                        OBS_BLUE_SELECTED
                                    } else {
                                        Color32::from_rgb(36, 44, 62)
                                    };
                                    let fg = if actions.can_retry_engine {
                                        Color32::WHITE
                                    } else {
                                        TEXT_MUTED
                                    };
                                    let stroke_col = if actions.can_retry_engine {
                                        OBS_BLUE_ACCENT
                                    } else {
                                        BORDER_SUBTLE
                                    };
                                    if ui
                                        .add_enabled(
                                            actions.can_retry_engine,
                                            egui::Button::new(
                                                RichText::new("Retry Engine")
                                                    .color(fg)
                                                    .strong()
                                                    .size(12.0),
                                            )
                                            .fill(fill)
                                            .stroke(Stroke::new(1.0_f32, stroke_col))
                                            .corner_radius(CornerRadius::same(5)),
                                        )
                                        .clicked()
                                    {
                                        retry_clicked = true;
                                    }
                                });
                            });
                        });
                    if retry_clicked {
                        self.retry_engine_connection();
                    }
                    ui.add_space(8.0);
                }

                if self.logged_in {
                    egui::Frame::new()
                        .fill(BG_STAGE)
                        .stroke(Stroke::new(1.0_f32, BORDER_DOCK))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                paint_status_pill(
                                    ui,
                                    STATE_EMERALD,
                                    Color32::from_rgb(17, 34, 28),
                                    Color32::from_rgb(26, 58, 46),
                                    STATE_EMERALD,
                                    "Connected",
                                );
                                ui.label(
                                    RichText::new(format_account_handle(&self.nickname, &self.uid))
                                        .color(TEXT_PRIMARY)
                                        .strong()
                                        .size(13.5),
                                );
                            });
                            if !self.uid.is_empty() {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!("ID {}", self.uid))
                                        .color(TEXT_MUTED)
                                        .size(11.5),
                                );
                            }
                        });
                    ui.add_space(8.0);
                    if ui
                        .add_enabled(
                            !self.is_live
                                && !self.is_recording
                                && self.busy_label.is_none()
                                && !self.qr_poll_inflight.load(Ordering::SeqCst)
                                && !self.game_tags_inflight.load(Ordering::SeqCst)
                                && !self.boost_cards_inflight.load(Ordering::SeqCst)
                                && !self.boost_consume_inflight.load(Ordering::SeqCst),
                            egui::Button::new("Sign Out"),
                        )
                        .clicked()
                    {
                        self.logout_account();
                    }
                } else {
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(
                                actions.can_import_session,
                                egui::Button::new("Import Session"),
                            )
                            .clicked()
                        {
                            self.import_original_session();
                        }
                        let browser_resp = ui.add_enabled(
                            actions.can_bridge_login,
                            egui::Button::new("Browser Login"),
                        );
                        let browser_clicked = browser_resp.clicked();
                        if self.bridge.is_none() {
                            browser_resp.on_disabled_hover_text("Click Retry Engine first");
                        }
                        if browser_clicked {
                            self.start_browser_login();
                        }
                        let qr_btn_lbl = if self.qr_texture.is_some() {
                            "Reload QR"
                        } else {
                            "QR Code"
                        };
                        let qr_resp =
                            ui.add_enabled(actions.can_bridge_login, egui::Button::new(qr_btn_lbl));
                        let qr_clicked = qr_resp.clicked();
                        if self.bridge.is_none() {
                            qr_resp.on_disabled_hover_text("Click Retry Engine first");
                        }
                        if qr_clicked {
                            self.request_qr_login();
                        }
                    });

                    if let Some(tex_id) = self.qr_texture.as_ref().map(TextureHandle::id) {
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(6.0);
                        ui.vertical_centered(|ui| {
                            ui.image((tex_id, Vec2::new(200.0, 200.0)));
                            ui.add_space(6.0);
                            match self.qr_scan_status.as_str() {
                                "scanned" => {
                                    ui.label(
                                        RichText::new("Confirm on your phone")
                                            .color(STATE_EMERALD)
                                            .strong(),
                                    );
                                }
                                "expired" | "refuse" => {
                                    ui.label(
                                        RichText::new("Code expired").color(STATE_RED).strong(),
                                    );
                                }
                                _ => {
                                    ui.label(
                                        RichText::new("Scan with TikTok app").color(TEXT_SECONDARY),
                                    );
                                }
                            }
                        });
                    }
                }
            },
        );
        self.show_account_modal = open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_qr_response_payload_handles_index_url_base64_fallback_and_rejects_incomplete() {
        let with_url = json!({
            "data": {
                "token": "tok_123",
                "clientSecret": "sec_abc",
                "qrcode_index_url": "https://www.tiktok.com/qr?token=tok_123",
                "qrcode": "https://ignored-when-http"
            }
        });
        let p = parse_qr_response_payload(&with_url).expect("valid qr url");
        assert_eq!(p.token, "tok_123");
        assert_eq!(p.client_secret, "sec_abc");
        assert_eq!(p.qr_url, "https://www.tiktok.com/qr?token=tok_123");
        assert!(p.qr_png_base64.is_empty());

        let with_b64 = json!({
            "data": {
                "token": "tok_456",
                "qrcode": "iVBORw0KGgoAAAANSUhEUg=="
            }
        });
        let p2 = parse_qr_response_payload(&with_b64).expect("valid qr base64 fallback");
        assert_eq!(p2.qr_png_base64, "iVBORw0KGgoAAAANSUhEUg==");

        assert!(parse_qr_response_payload(&json!({ "data": { "token": "" } })).is_none());
        assert!(
            parse_qr_response_payload(
                &json!({ "data": { "token": "t", "qrcode": "http://only-link" } })
            )
            .is_none()
        );
    }

    #[test]
    fn parse_auth_status_fields_trims_signed_in_and_clears_signed_out() {
        let signed_in = parse_auth_status_fields(&json!({
            "loggedIn": true,
            "uid": "  7012345  ",
            "nickname": "  hayzeed ",
            "avatarUrl": " https://p16-sign.tiktokcdn.com/a.jpg ",
            "liveRoomId": "  7312345678901234567  "
        }));
        assert!(signed_in.logged_in);
        assert_eq!(signed_in.uid, "7012345");
        assert_eq!(signed_in.nickname, "hayzeed");
        assert_eq!(signed_in.avatar_url, "https://p16-sign.tiktokcdn.com/a.jpg");
        assert_eq!(signed_in.live_room_id, "7312345678901234567");

        let signed_out = parse_auth_status_fields(&json!({
            "loggedIn": false,
            "uid": "stale_uid",
            "nickname": "stale_name"
        }));
        assert!(!signed_out.logged_in);
        assert!(signed_out.uid.is_empty());
        assert!(signed_out.nickname.is_empty());
    }

    #[test]
    fn account_engine_actions_keep_retry_and_import_session_unlocked_when_bridge_is_none() {
        // Bridge disconnected, idle: Retry Engine and Import Session enabled; Browser/QR disabled.
        let offline = compute_account_engine_actions(false, false, false, false, false);
        assert!(offline.can_retry_engine);
        assert!(offline.can_import_session);
        assert!(!offline.can_bridge_login);

        // Busy reconnecting or downloading engine: all actions guarded against double-boot.
        let reconnecting = compute_account_engine_actions(false, true, false, false, false);
        assert!(!reconnecting.can_retry_engine);
        assert!(!reconnecting.can_import_session);
        assert!(!reconnecting.can_bridge_login);

        let downloading = compute_account_engine_actions(false, false, true, false, false);
        assert!(!downloading.can_retry_engine);
        assert!(!downloading.can_import_session);
        assert!(!downloading.can_bridge_login);

        // Bridge connected, idle: Browser/QR and Import Session enabled; Retry hidden/disabled.
        let connected = compute_account_engine_actions(true, false, false, false, false);
        assert!(!connected.can_retry_engine);
        assert!(connected.can_import_session);
        assert!(connected.can_bridge_login);
    }
}
