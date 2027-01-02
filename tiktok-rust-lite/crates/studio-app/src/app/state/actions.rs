use super::*;

fn duplicate_scene(source: &ObsScene) -> ObsScene {
    let mut copy = source.clone();
    copy.id = next_unique_id("scene");
    copy.name.push_str(" Copy");
    let mut groups = HashMap::new();
    for layer in &mut copy.layers {
        let prefix = match layer.kind {
            LayerKind::Browser => "browser",
            LayerKind::Group => "group",
            _ => "layer",
        };
        let old_id = std::mem::replace(&mut layer.id, next_unique_id(prefix));
        for flt in &mut layer.filters {
            flt.id = next_unique_id("flt");
        }
        if layer.kind == LayerKind::Browser {
            layer.image_path.clear();
        }
        if layer.kind == LayerKind::Group {
            groups.insert(old_id, layer.id.clone());
        }
    }
    for layer in &mut copy.layers {
        if let Some(group) = &mut layer.group_id
            && let Some(id) = groups.get(group)
        {
            group.clone_from(id);
        }
    }
    copy
}

fn moved_index(index: usize, from: usize, to: usize) -> usize {
    if index == from {
        to
    } else if from < index && index <= to {
        index - 1
    } else if to <= index && index < from {
        index + 1
    } else {
        index
    }
}

fn wrapped_scene_index(current: usize, len: usize, offset: isize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some((current.min(len - 1) as isize + offset).rem_euclid(len as isize) as usize)
}

fn removed_scene_indices(
    preview: usize,
    program: usize,
    removed: usize,
    remaining: usize,
) -> (usize, usize) {
    let preview = (preview - usize::from(preview > removed)).min(remaining - 1);
    let program = if program == removed {
        preview
    } else {
        program - usize::from(program > removed)
    };
    (preview, program)
}

fn restored_scene_indices(
    profile: &ObsProfile,
    program: usize,
    snapshot: &SceneSnapshot,
    studio_mode: bool,
) -> (usize, usize) {
    let active = snapshot.active_scene_idx.min(snapshot.scenes.len() - 1);
    if !studio_mode {
        return (active, active);
    }
    // Undoing an edit is not a transition. Keep each bus on its current scene
    // whenever that scene still exists, even if its row changed.
    let restored = |idx| {
        let old: &ObsScene = profile.scenes.get(idx)?;
        snapshot.scenes.iter().position(|scene| scene.id == old.id)
    };
    let preview = restored(profile.active_scene_idx).unwrap_or(active);
    (preview, restored(program).unwrap_or(preview))
}

fn resize_snapshots(
    history: &mut UndoHistory<SceneSnapshot>,
    baseline: &mut SceneSnapshot,
    old_size: (i32, i32),
    size: (i32, i32),
) {
    for snap in history.snapshots_mut().chain([baseline]) {
        for scene in &mut snap.scenes {
            scene.resize_canvas(old_size, size);
        }
    }
}

struct AlertWebRenderInput<'a> {
    out_path: &'a Path,
    kind: AlertKind,
    username: &'a str,
    body_text: &'a str,
    count: u64,
    diamonds: u64,
    light_card: bool,
    custom_css: &'a str,
    avatar_data_url: &'a str,
    bg_image_data_url: &'a str,
    bg_override_rgba: Option<[u8; 4]>,
}

fn build_render_alert_card_params(input: &AlertWebRenderInput<'_>) -> Value {
    let (kind_str, badge_text) = match input.kind {
        AlertKind::Follow => ("follow", "NEW FOLLOWER"),
        AlertKind::Gift => ("gift", "GIFT"),
        AlertKind::Share => ("share", "SHARED LIVE"),
    };
    json!({
        "outPath": input.out_path.to_string_lossy(),
        "width": ALERT_BOX_DEFAULT_W,
        "height": ALERT_BOX_DEFAULT_H,
        "kind": kind_str,
        "username": input.username,
        "bodyText": input.body_text,
        "badgeText": badge_text,
        "count": input.count.max(1),
        "diamonds": input.diamonds,
        "lightCard": input.light_card,
        "customCss": input.custom_css,
        "avatarDataUrl": input.avatar_data_url,
        "bgImageDataUrl": input.bg_image_data_url,
        "bgOverrideRgba": input.bg_override_rgba.map_or(Value::Null, |rgba| json!(rgba)),
    })
}

fn bump_generated_asset_payload(payload: &mut Value, path: &str) -> u64 {
    let next_rev = payload
        .get("assetRev")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .saturating_add(1);
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("path".into(), Value::String(path.to_owned()));
        obj.insert("assetRev".into(), json!(next_rev));
    } else {
        *payload = json!({
            "path": path,
            "assetRev": next_rev,
        });
    }
    next_rev
}

pub(super) fn repair_color_assets(profile: &mut ObsProfile, dir: &Path) -> Result<(), String> {
    let mut failure = None;
    for layer in profile
        .scenes
        .iter_mut()
        .chain(
            profile
                .other_layout
                .iter_mut()
                .flat_map(|layout| layout.scenes.iter_mut()),
        )
        .flat_map(|scene| scene.layers.iter_mut())
        .filter(|l| l.kind == LayerKind::Color)
    {
        let w = layer.source_width.round().clamp(16., 1920.) as u32;
        let h = layer.source_height.round().clamp(16., 1920.) as u32;
        let path = Path::new(&layer.image_path);
        if path.parent() == Some(dir) && image::image_dimensions(path).ok() == Some((w, h)) {
            continue;
        }
        match render_color_source_png(dir, &layer.id, layer.color_rgba, w, h) {
            Ok((path, rw, rh)) => {
                apply_generated_color_asset(layer, &path.to_string_lossy(), rw, rh);
            }
            Err(err) => failure = Some(err),
        }
    }
    failure.map_or(Ok(()), Err)
}

fn apply_generated_color_asset(layer: &mut ObsLayer, path: &str, rw: u32, rh: u32) -> u64 {
    layer.image_path = path.to_owned();
    layer.source_key = path.to_owned();
    let rev = bump_generated_asset_payload(&mut layer.payload, path);
    layer.source_width = rw as f32;
    layer.source_height = rh as f32;
    rev
}

fn apply_generated_text_asset(
    layer: &mut ObsLayer,
    path: &str,
    rw: u32,
    rh: u32,
    resize: bool,
) -> u64 {
    let old_sw = layer.source_width;
    let old_sh = layer.source_height;
    let new_sw = rw as f32;
    let new_sh = rh as f32;

    layer.image_path = path.to_owned();
    layer.source_key = path.to_owned();
    let rev = bump_generated_asset_payload(&mut layer.payload, path);
    layer.source_width = new_sw;
    layer.source_height = new_sh;

    if resize && !layer.locked {
        if layer.ratio_locked {
            let scale = if old_sh.is_finite()
                && layer.height.is_finite()
                && old_sh > 1.0
                && layer.height > 1.0
            {
                (layer.height / old_sh).clamp(0.05, 32.0)
            } else if old_sw.is_finite()
                && layer.width.is_finite()
                && old_sw > 1.0
                && layer.width > 1.0
            {
                (layer.width / old_sw).clamp(0.05, 32.0)
            } else {
                1.0
            };
            let min_dim = layer.kind.min_display_size();
            let min_scale = if new_sw > 0.0 && new_sh > 0.0 {
                min_dim / new_sw.min(new_sh)
            } else {
                1.0
            };
            let eff_scale = scale.max(min_scale);
            layer.width = (new_sw * eff_scale).max(min_dim);
            layer.height = (new_sh * eff_scale).max(min_dim);
        } else {
            layer.width = new_sw;
            layer.height = new_sh;
        }
    }
    rev
}

impl StudioLiteApp {
    /// Reads `.runtime/resources/app/package.json` (and optional `bridge.ready` version) and
    /// verifies it against `SUPPORTED_RUNTIME_VERSIONS`. Opens a clear dialog and blocks
    /// streaming when an unsupported runtime is detected.
    pub(in crate::app) fn check_staged_runtime_version_guard(
        &mut self,
        bridge_ready_ver: Option<&str>,
    ) -> bool {
        let pkg_path = self
            .project_root
            .join(".runtime")
            .join("resources")
            .join("app")
            .join("package.json");
        let staged_present = self.engine_standalone || pkg_path.is_file();
        if !staged_present && bridge_ready_ver.is_none() {
            self.runtime_version_unsupported = None;
            return true;
        }
        if staged_present {
            let staged_ver = read_staged_package_json_version(&self.project_root);
            if let Err(err) = validate_runtime_version(staged_ver.as_deref()) {
                self.runtime_version_unsupported = Some(err);
                self.show_unsupported_runtime_modal = true;
                return false;
            }
        }
        if let Some(br_ver) = bridge_ready_ver
            && let Err(err) = validate_runtime_version(Some(br_ver))
        {
            self.runtime_version_unsupported = Some(err);
            self.show_unsupported_runtime_modal = true;
            return false;
        }
        self.runtime_version_unsupported = None;
        true
    }

    pub(in crate::app) fn eager_cameras_for_boot(&self) -> bool {
        studio_core::engine_updater::is_camera_installed(&self.project_root)
            && self.profile_uses_camera()
    }

    pub(in crate::app) fn spawn_bridge_boot(
        project_root: PathBuf,
        eager_cameras: bool,
        tx: mpsc::Sender<WorkerMsg>,
    ) {
        thread::spawn(move || {
            studio_core::engine_updater::cleanup_pending_camera_uninstall(&project_root);
            studio_core::engine_updater::cleanup_pending_cdn_pack_uninstalls(&project_root);
            match BridgeClient::spawn_official_headless(&project_root) {
                Ok(client) => {
                    let ping = match wait_for_bridge_readiness(
                        || client.call("bridge.ping", json!({}), Duration::from_secs(10)),
                        BRIDGE_READINESS_TIMEOUT,
                        BRIDGE_READINESS_POLL_INTERVAL,
                    ) {
                        Ok(ping) => ping,
                        Err(err) => {
                            client.shutdown();
                            let _ = tx.send(WorkerMsg::Error(err));
                            return;
                        }
                    };
                    let client = Arc::new(client);
                    optimize_bridge_response_pids(&ping);
                    let auth = client
                        .call("auth.getStatus", json!({}), Duration::from_secs(14))
                        .ok();
                    let _ = tx.send(WorkerMsg::BridgeReady {
                        client: Arc::clone(&client),
                        ping,
                        auth,
                    });
                    let include_cameras = eager_cameras
                        && studio_core::engine_updater::is_camera_installed(&project_root);
                    match client.call(
                        "mediasdk.listSources",
                        json!({"includeCameras":include_cameras}),
                        Duration::from_secs(40),
                    ) {
                        Ok(src) => {
                            optimize_bridge_response_pids(&src);
                            let mut catalog = parse_hardware_catalog(&src);
                            augment_catalog_with_win32_windows(&mut catalog);
                            let _ = tx.send(WorkerMsg::HardwareLoaded {
                                catalog: Box::new(catalog),
                                cameras_enumerated: include_cameras,
                            });
                        }
                        Err(err) => {
                            let _ = tx.send(WorkerMsg::Error(format!("Device scan failed: {err}")));
                        }
                    }
                }
                Err(err) => {
                    studio_core::diagnostic_log::error("bridge/start", &err);
                    if err == ENGINE_NOT_INSTALLED_ERR {
                        let _ = tx.send(WorkerMsg::EngineNotInstalled);
                    } else {
                        let _ = tx.send(WorkerMsg::Error(err));
                    }
                }
            }
        });
    }

    pub(in crate::app) fn check_engine_updates(&mut self, auto_install: bool) {
        if self.engine_check_inflight || self.engine_download_inflight {
            return;
        }
        self.engine_check_inflight = true;
        self.engine_status_text = "Checking TikTok server...".into();
        let root = self.project_root.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = check_latest_tiktok_engine(&root);
            let _ = tx.send(WorkerMsg::EngineUpdateChecked {
                result,
                auto_install,
            });
        });
    }

    pub(in crate::app) fn start_engine_cdn_install(
        &mut self,
        release: EngineReleaseInfo,
        ctx: &egui::Context,
    ) {
        if self.engine_download_inflight
            || self.mobile_cast_inflight
            || self.hub.camera_busy
            || self.is_live
            || self.is_recording
        {
            return;
        }
        // Gracefully shut down current engine so `.runtime` can be swapped cleanly
        if let Some(client) = self.bridge.take() {
            client.shutdown();
        }
        self.mediasdk_ready = false;
        self.ttnet_ready = false;
        self.metasec_ready = false;
        self.scene_synced_once = false;

        self.engine_download_inflight = true;
        self.engine_download_cancel.store(false, Ordering::SeqCst);
        self.engine_download_progress = Some(EngineDownloadProgress {
            stage: format!("Connecting to TikTok CDN (v{})...", release.version),
            downloaded_bytes: 0,
            total_bytes: 0,
            files_done: 0,
            files_total: 0,
        });
        self.engine_status_text = format!("Downloading engine v{}...", release.version);

        let root = self.project_root.clone();
        let tx = self.tx.clone();
        let cancel = Arc::clone(&self.engine_download_cancel);
        let egui_ctx = ctx.clone();
        thread::spawn(move || {
            let res = install_or_update_engine_from_cdn(&root, &release, &cancel, |prog| {
                let _ = tx.send(WorkerMsg::EngineDownloadProgress(prog));
                egui_ctx.request_repaint();
            });
            let _ = tx.send(WorkerMsg::EngineInstallFinished(res));
            egui_ctx.request_repaint();
        });
    }

    pub(in crate::app) fn start_mobile_cast_download(&mut self, ctx: &egui::Context) {
        if self.mobile_cast_inflight || self.engine_download_inflight || self.hub.camera_busy {
            return;
        }
        self.mobile_cast_inflight = true;
        self.mobile_cast_cancel.store(false, Ordering::SeqCst);
        self.mobile_cast_progress = Some(EngineDownloadProgress {
            stage: "Preparing Mobile Casting pack (~6.5 MB)...".into(),
            downloaded_bytes: 0,
            total_bytes: 0,
            files_done: 0,
            files_total: 0,
        });
        self.mobile_cast_status = "Downloading Mobile Casting (iOS & Android)...".into();

        let root = self.project_root.clone();
        let tx = self.tx.clone();
        let cancel = Arc::clone(&self.mobile_cast_cancel);
        let egui_ctx = ctx.clone();
        thread::spawn(move || {
            let res = install_mobile_casting_from_cdn(&root, &cancel, |prog| {
                let _ = tx.send(WorkerMsg::MobileCastProgress(prog));
                egui_ctx.request_repaint();
            });
            let _ = tx.send(WorkerMsg::MobileCastFinished(res));
            egui_ctx.request_repaint();
        });
    }

    pub(in crate::app) fn spawn_mobile_cast_firewall_check(&mut self, force: bool) {
        if self.mobile_cast_firewall_inflight || (!force && self.mobile_cast_firewall.is_some()) {
            return;
        }
        self.mobile_cast_firewall_inflight = true;
        self.last_mobile_cast_firewall_check = Instant::now();
        let root = self.project_root.clone();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        thread::spawn(move || {
            let status = check_mobile_cast_firewall_status(&root);
            let _ = tx.send(WorkerMsg::MobileCastFirewallChecked(status));
            ctx.request_repaint();
        });
    }

    pub(in crate::app) fn spawn_mobile_cast_firewall_repair(&mut self) {
        if self.mobile_cast_firewall_inflight {
            return;
        }
        self.mobile_cast_firewall_inflight = true;
        self.last_mobile_cast_firewall_check = Instant::now();
        self.mobile_cast_firewall_msg = "Allowing firewall...".into();
        let root = self.project_root.clone();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        thread::spawn(move || {
            let res = repair_mobile_cast_firewall(&root)
                .map(|()| check_mobile_cast_firewall_status(&root));
            let _ = tx.send(WorkerMsg::MobileCastFirewallRepaired(res));
            ctx.request_repaint();
        });
    }

    /// Forces a clean tear-down (`ls_visual.Remove` -> USB `MuxConfiguration` restore) and
    /// recreation of a Mobile Cast receiver without mutating `obs_profile.json` on disk.
    pub(in crate::app) fn reconnect_mobile_cast_layer(&mut self, layer_id: &str) {
        self.diagnostics.trace.reconnect();
        let next = self
            .mobile_cast_reconnect_nonces
            .get(layer_id)
            .copied()
            .unwrap_or(0)
            .wrapping_add(1);
        self.mobile_cast_reconnect_nonces
            .insert(layer_id.to_string(), next);
        if let Some(st) = self.mobile_cast_states.get_mut(layer_id) {
            st.state = "waiting".into();
            st.reason.clear();
            st.message.clear();
        }
        self.error_banner = None;
        self.trigger_scene_sync();
    }

    /// Restarts the headless MediaSDK bridge off the UI thread so `mDNSResponderDLL.dll` and
    /// `acast.dll` re-bind cleanly after Windows Firewall rules are updated.
    pub(in crate::app) fn restart_bridge_for_mobile_cast(&mut self) {
        if self.is_live
            || self.is_recording
            || self.engine_download_inflight
            || self.mobile_cast_inflight
            || self.hub.camera_busy
        {
            return;
        }
        let old_bridge = self.bridge.take();
        self.mediasdk_ready = false;
        self.ttnet_ready = false;
        self.metasec_ready = false;
        self.scene_synced_once = false;
        self.mobile_cast_states.clear();
        self.busy_label = Some("Restarting receiver...".into());
        let root = self.project_root.clone();
        let eager_cameras = self.eager_cameras_for_boot();
        let tx = self.tx.clone();
        thread::spawn(move || {
            if let Some(old) = old_bridge {
                old.shutdown();
            }
            Self::spawn_bridge_boot(root, eager_cameras, tx);
        });
    }

    pub(in crate::app) fn push_monitor_device(&self) {
        let Some(client) = self.bridge.clone() else {
            return;
        };
        let device_id = self.profile.monitor_device_id.clone();
        thread::spawn(move || {
            let _ = client.call(
                "mediasdk.setMonitorDevice",
                json!({ "deviceId": device_id }),
                Duration::from_secs(4),
            );
        });
    }

    pub(in crate::app) fn save_profile(&self) {
        if !self.profile_read_only {
            self.profile_saver.enqueue(&self.profile);
        }
    }

    pub(in crate::app) fn flush_profile_save(&self) {
        if !self.profile_read_only
            && let Err(err) = self.profile_saver.flush_now(&self.profile)
        {
            let _ = self
                .tx
                .send(WorkerMsg::Error(format!("Could not save profile: {err}")));
        }
    }

    pub(in crate::app) fn active_scene(&self) -> &ObsScene {
        let idx = self
            .profile
            .active_scene_idx
            .min(self.profile.scenes.len().saturating_sub(1));
        &self.profile.scenes[idx]
    }

    pub(in crate::app) fn active_scene_mut(&mut self) -> &mut ObsScene {
        let len = self.profile.scenes.len();
        let idx = self.profile.active_scene_idx.min(len.saturating_sub(1));
        &mut self.profile.scenes[idx]
    }

    pub(in crate::app) fn mark_scene_dirty(&mut self) {
        self.scene_dirty = true;
        self.preview_frames_after_sync = 0;
        self.save_profile();
    }

    pub(in crate::app) fn open_add_source_modal_for(&mut self, kind: LayerKind) {
        self.add_source_kind = kind;
        self.open_add_source_modal();
    }

    pub(in crate::app) fn layer_from_candidate(
        &self,
        cand: SourceCandidate,
        name: &str,
    ) -> ObsLayer {
        let cw = self.profile.width as f32;
        let ch = self.profile.height as f32;
        let is_cam = cand.kind == LayerKind::Camera;
        let mut layer = ObsLayer {
            id: next_unique_id("layer"),
            name: if name.trim().is_empty() {
                layer_display_name(&cand.label).to_string()
            } else {
                name.trim().to_string()
            },
            kind: cand.kind,
            source_key: cand.key,
            payload: cand.payload,
            x: if is_cam { cw - 500.0 } else { 0.0 },
            y: if is_cam { ch - 300.0 } else { 0.0 },
            width: if is_cam { 480.0 } else { cw },
            height: if is_cam { 270.0 } else { ch },
            source_width: cand.source_width,
            source_height: cand.source_height,
            ..ObsLayer::default()
        };
        if !is_cam {
            layer.apply_default_framing(cw, ch);
        }
        layer
    }

    pub(in crate::app) fn try_auto_select_game_tag(&mut self, layer: &ObsLayer) {
        if layer.kind != LayerKind::Game {
            return;
        }
        let target = app_target_from_source_payload(&layer.payload, &layer.name);
        let exe_name = target
            .as_ref()
            .map_or_else(String::new, |t| t.exe_name.clone());
        let window_title = target
            .as_ref()
            .map(|t| t.window_title.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| layer_display_name(&layer.name).to_string());
        if self.profile.cached_game_tags.is_empty() {
            self.pending_game_tag_match = Some((exe_name, window_title));
            self.fetch_game_tags();
            return;
        }
        if let Some(tag) = match_game_tag(&self.profile.cached_game_tags, &exe_name, &window_title)
        {
            self.profile.game_tag_id = tag.id.clone();
            self.profile.game_tag_name = tag.name.clone();
        }
    }

    pub(in crate::app) fn fetch_game_tags(&mut self) {
        let Some(client) = self.bridge.clone() else {
            return;
        };
        if self.game_tags_inflight.swap(true, Ordering::SeqCst) {
            return;
        }
        let inflight = Arc::clone(&self.game_tags_inflight);
        let tx = self.tx.clone();
        thread::spawn(move || {
            let res = client.call("webcast.getGameTags", json!({}), Duration::from_secs(20));
            inflight.store(false, Ordering::SeqCst);
            if let Ok(raw) = res {
                let tags = parse_game_tags(&raw);
                let _ = tx.send(WorkerMsg::GameTagsLoaded(tags));
            }
        });
    }

    pub(in crate::app) fn has_active_boost(&self) -> bool {
        self.is_live
            && self
                .active_boost_task_id
                .as_deref()
                .is_some_and(|t| !t.is_empty())
            && now_unix_secs() < self.active_boost_end_time
    }

    pub(in crate::app) fn clear_active_boost(&mut self) {
        self.active_boost_task_id = None;
        self.active_boost_end_time = 0;
        self.boosted_users = 0;
        if let Ok(mut guard) = self.active_boost_shared.lock() {
            *guard = None;
        }
    }

    pub(in crate::app) fn fetch_boost_cards(&mut self, report_error: bool) {
        if !self.logged_in {
            return;
        }
        let Some(client) = self.bridge.clone() else {
            self.boost_cards_error = Some("Studio is still starting.".into());
            if report_error {
                self.error_banner = Some("Studio is still starting.".into());
            }
            return;
        };
        if self.boost_cards_inflight.swap(true, Ordering::SeqCst) {
            return;
        }
        self.boost_cards_error = None;
        let params = if self.is_live && !self.active_room_id.is_empty() {
            json!({ "roomId": self.active_room_id })
        } else {
            json!({})
        };
        let inflight = Arc::clone(&self.boost_cards_inflight);
        let tx = self.tx.clone();
        thread::spawn(move || {
            let res = client.call("webcast.getBoostCards", params, Duration::from_secs(18));
            match res {
                Ok(raw) => {
                    if raw["ok"].as_bool().unwrap_or(false) {
                        let cards = parse_boost_cards(&raw);
                        let _ = tx.send(WorkerMsg::BoostCardsLoaded(cards));
                    } else {
                        let msg = raw["message"]
                            .as_str()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("Could not load boost cards.");
                        let _ = tx.send(WorkerMsg::BoostCardsLoadFailed {
                            message: msg.to_string(),
                            report_error,
                        });
                    }
                }
                Err(err) => {
                    let _ = tx.send(WorkerMsg::BoostCardsLoadFailed {
                        message: format!("Could not load boost cards: {err}"),
                        report_error,
                    });
                }
            }
            inflight.store(false, Ordering::SeqCst);
        });
    }

    pub(in crate::app) fn consume_boost_card(&mut self, card_id: String, task_id: String) {
        let Some(client) = self.bridge.clone() else {
            self.error_banner = Some("Studio is still starting.".into());
            return;
        };
        if !self.is_live || self.active_room_id.is_empty() {
            self.error_banner = Some("Go live first.".into());
            return;
        }
        if self.has_active_boost() {
            self.error_banner = Some("Already active.".into());
            return;
        }
        if self.boost_consume_inflight.swap(true, Ordering::SeqCst) {
            return;
        }
        let fallback_duration = self
            .boost_cards
            .iter()
            .find(|c| c.id == card_id)
            .map_or(0, |c| c.effective_duration_sec);
        let room_id = self.active_room_id.clone();
        self.busy_label = Some("Activating boost...".into());
        self.error_banner = None;

        let inflight = Arc::clone(&self.boost_consume_inflight);
        let tx = self.tx.clone();
        thread::spawn(move || {
            let mut params = json!({
                "roomId": room_id,
                "cardId": card_id,
            });
            if !task_id.is_empty()
                && let Some(obj) = params.as_object_mut()
            {
                obj.insert("taskId".into(), Value::String(task_id.clone()));
            }
            let res = client.call("webcast.consumeBoostCard", params, Duration::from_secs(18));
            inflight.store(false, Ordering::SeqCst);
            match res {
                Ok(raw) => {
                    if raw["ok"].as_bool().unwrap_or(false) {
                        let resp_task_id = parse_json_id(&raw["taskId"]);
                        let effective_task_id = if !resp_task_id.is_empty() {
                            resp_task_id
                        } else if !task_id.is_empty() {
                            task_id
                        } else {
                            card_id
                        };
                        let raw_end = parse_json_i64(&raw["endTime"]);
                        let mut end_time = if raw_end >= 1_000_000_000_000 {
                            raw_end / 1000
                        } else {
                            raw_end
                        };
                        if end_time <= 0 && fallback_duration > 0 {
                            end_time = now_unix_secs() + fallback_duration;
                        }
                        let _ = tx.send(WorkerMsg::BoostCardConsumed {
                            task_id: effective_task_id,
                            end_time,
                        });
                    } else {
                        let msg = raw["message"]
                            .as_str()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("Boost card failed.");
                        let _ = tx.send(WorkerMsg::Error(msg.to_string()));
                    }
                }
                Err(err) => {
                    let _ = tx.send(WorkerMsg::Error(format!("Boost card failed: {err}")));
                }
            }
        });
    }

    pub(in crate::app) fn push_new_layer(&mut self, layer: ObsLayer) {
        let id = layer.id.clone();
        if matches!(
            layer.kind,
            LayerKind::Game | LayerKind::Window | LayerKind::Monitor
        ) {
            self.pending_auto_frame_layers.insert(id.clone());
        }
        if layer.kind == LayerKind::Game {
            self.try_auto_select_game_tag(&layer);
        }
        self.active_scene_mut().layers.push(layer);
        self.selected_layer_id = Some(id);
        self.mark_scene_dirty();
    }

    /// Empty-stage quick add: a Display goes straight in, other kinds open Add Source.
    pub(in crate::app) fn quick_add_source(&mut self, kind: LayerKind) {
        if kind == LayerKind::Camera
            && (!self.hub.camera_active
                || !studio_core::engine_updater::is_camera_installed(&self.project_root))
        {
            self.hub.camera_active = false;
            self.hub.open = true;
            self.start_camera_download();
            return;
        }
        if kind == LayerKind::Monitor
            && let Some(mon) = self.catalog.monitors.first().cloned()
        {
            let layer = self.layer_from_candidate(mon, "");
            self.push_new_layer(layer);
            return;
        }
        self.open_add_source_modal_for(kind);
        if kind == LayerKind::Camera {
            self.refresh_sources_with_cameras();
        } else if matches!(kind, LayerKind::Window | LayerKind::Game) {
            self.refresh_sources_silent();
        }
    }

    pub(in crate::app) fn snapshot(&self) -> SceneSnapshot {
        SceneSnapshot {
            scenes: self.profile.scenes.clone(),
            active_scene_idx: self.profile.active_scene_idx,
        }
    }

    pub(in crate::app) fn history_rebase(&mut self) {
        self.history_baseline = self.snapshot();
    }

    pub(in crate::app) fn switch_scene_mode(&mut self, width: i32, height: i32) {
        if !self.can_switch_scene_mode()
            || width <= 0
            || height <= 0
            || (height > width) == self.profile.is_portrait
        {
            return;
        }
        self.browser_frame_memo.clear();
        self.profile
            .switch_layout(width, height, || next_unique_id("scene"));
        self.program_scene_idx = self.profile.active_scene_idx;
        self.scene_rename_idx = None;
        self.edit_source_layer_id = None;
        self.selected_layer_id = self
            .active_scene()
            .layers
            .last()
            .map(|layer| layer.id.clone());
        self.history.clear();
        self.history_rebase();
        self.invalidate_scene_frames();
        self.last_stage_phys_size = None;
        self.canvas_pan = Vec2::ZERO;
        self.canvas_zoom = CanvasZoomMode::ScaleToWindow;
        self.mark_scene_dirty();
        self.trigger_scene_sync();
    }

    pub(in crate::app) fn resize_scene_history(&mut self, old_size: (i32, i32)) {
        let size = (self.profile.width, self.profile.height);
        // Canvas size isn't undoable. Transform both stacks and the baseline
        // exactly like the current scene, without dropping unrelated edits.
        resize_snapshots(
            &mut self.history,
            &mut self.history_baseline,
            old_size,
            size,
        );
        self.invalidate_scene_frames();
    }

    fn invalidate_scene_frames(&mut self) {
        self.active_drag = None;
        self.snap_guides = SnapGuides::default();
        self.active_transition = None;
        self.preview_scene_gen = self.preview_scene_gen.wrapping_add(1);
        self.program_scene_gen = self.program_scene_gen.wrapping_add(1);
        self.preview_frames_after_sync = 0;
        self.preview_texture = None;
        self.program_preview_texture = None;
        self.last_preview_tick = Instant::now() - Duration::from_secs(1);
    }

    /// Turns a finished edit into one undo step. Waits while the
    /// pointer is held, text is being typed, or a key nudge burst is still going.
    /// The deep scene comparison behind `history_flush` used to run on
    /// every repaint (30x/s live, 4x/s idle) even when nothing changed;
    /// twice a second is plenty to settle an edit into an undo step, and
    /// undo/redo still flush immediately before acting.
    pub(in crate::app) fn history_tick(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.pointer.any_down())
            || text_input_focused(ctx)
            || Instant::now() < self.history_hold_until
        {
            return;
        }
        let now = Instant::now();
        if self
            .last_history_check
            .is_some_and(|at| now.duration_since(at) < Duration::from_millis(500))
        {
            return;
        }
        self.last_history_check = Some(now);
        self.history_flush();
    }

    pub(in crate::app) fn history_flush(&mut self) {
        if self.profile.scenes != self.history_baseline.scenes {
            let now = self.snapshot();
            let before = std::mem::replace(&mut self.history_baseline, now);
            self.history.record(before);
        } else {
            self.history_baseline.active_scene_idx = self.profile.active_scene_idx;
        }
    }

    pub(in crate::app) fn undo(&mut self) {
        self.history_flush();
        let current = self.snapshot();
        if let Some(prev) = self.history.undo(current) {
            self.restore_snapshot(prev);
        }
    }

    pub(in crate::app) fn redo(&mut self) {
        self.history_flush();
        let current = self.snapshot();
        if let Some(next) = self.history.redo(current) {
            self.restore_snapshot(next);
        }
    }

    pub(in crate::app) fn restore_snapshot(&mut self, snap: SceneSnapshot) {
        if snap.scenes.is_empty() {
            return;
        }
        self.invalidate_scene_frames();
        (self.profile.active_scene_idx, self.program_scene_idx) = restored_scene_indices(
            &self.profile,
            self.program_scene_idx,
            &snap,
            self.studio_mode,
        );
        self.browser_frame_memo.retain(|id, _| {
            let url = |scenes: &[ObsScene]| {
                scenes
                    .iter()
                    .flat_map(|s| &s.layers)
                    .find(|l| &l.id == id)
                    .map(|l| l.source_key.clone())
            };
            let previous = url(&self.profile.scenes);
            previous.is_some() && previous == url(&snap.scenes)
        });
        self.profile.scenes = snap.scenes;
        self.history_rebase();
        let keep = self
            .selected_layer_id
            .as_ref()
            .is_some_and(|id| self.active_scene().layers.iter().any(|l| &l.id == id));
        if !keep {
            self.selected_layer_id = self.active_scene().layers.last().map(|l| l.id.clone());
        }
        if self
            .edit_source_layer_id
            .as_ref()
            .is_some_and(|id| !self.active_scene().layers.iter().any(|l| &l.id == id))
        {
            self.edit_source_layer_id = None;
        }
        self.scene_rename_idx = None;
        self.mark_scene_dirty();
        self.trigger_scene_sync();
    }

    pub(in crate::app) fn userdata_dir(&self) -> PathBuf {
        userdata_dir(&self.project_root)
    }

    pub(in crate::app) fn generated_assets_dir(&self) -> PathBuf {
        self.userdata_dir().join("generated")
    }

    pub(in crate::app) fn program_scene_idx_safe(&self) -> usize {
        if self.studio_mode {
            self.program_scene_idx
                .min(self.profile.scenes.len().saturating_sub(1))
        } else {
            self.profile
                .active_scene_idx
                .min(self.profile.scenes.len().saturating_sub(1))
        }
    }

    pub(in crate::app) fn regenerate_generated_layer_asset(&mut self, layer_id: &str) -> bool {
        self.render_generated_asset(layer_id, true)
    }

    pub(in crate::app) fn render_generated_asset(&mut self, layer_id: &str, resize: bool) -> bool {
        let gen_dir = self.generated_assets_dir();
        // Search every layout, not just the active one: an animated text
        // (or color) layer living in `other_layout` must still regenerate
        // when its motion/style is edited or its collection is imported,
        // instead of silently keeping the stale PNG.
        let Some(layer) = self
            .profile
            .scenes
            .iter_mut()
            .chain(
                self.profile
                    .other_layout
                    .iter_mut()
                    .flat_map(|layout| layout.scenes.iter_mut()),
            )
            .flat_map(|scene| &mut scene.layers)
            .find(|l| l.id == layer_id)
        else {
            return false;
        };
        let old_image_path = layer.image_path.clone();
        let updated_path = match layer.kind {
            LayerKind::Color => {
                let w = layer.source_width.round().clamp(16.0, 1920.0) as u32;
                let h = layer.source_height.round().clamp(16.0, 1920.0) as u32;
                render_color_source_png(&gen_dir, &layer.id, layer.color_rgba, w, h)
                    .inspect_err(|err| self.error_banner = Some(err.clone()))
                    .ok()
                    .map(|(path, rw, rh)| {
                        let p_str = path.to_string_lossy().into_owned();
                        apply_generated_color_asset(layer, &p_str, rw, rh);
                        p_str
                    })
            }
            LayerKind::Text => {
                let spec = TextRenderSpec {
                    text: layer.text_content.clone(),
                    font_family: layer.text_font_family.clone(),
                    font_size: layer.text_font_size,
                    bold: layer.text_bold,
                    italic: layer.text_italic,
                    color: layer.text_color,
                    bg_color: layer.text_bg_color,
                    outline: layer.text_outline,
                    outline_color: layer.text_outline_color,
                    motion: layer.text_motion,
                    scroll_speed: layer.text_scroll_speed,
                    canvas_width: self.profile.width.max(320) as u32,
                };
                match render_text_source(&gen_dir, &layer.id, &spec) {
                    Ok((path, rw, rh)) => {
                        let p_str = path.to_string_lossy().into_owned();
                        apply_generated_text_asset(layer, &p_str, rw, rh, resize);
                        Some(p_str)
                    }
                    Err(err) => {
                        let _ = self.tx.send(WorkerMsg::Error(format!(
                            "Could not render text source: {err}"
                        )));
                        None
                    }
                }
            }
            _ => None,
        };
        let Some(p_str) = updated_path else {
            return false;
        };
        if !old_image_path.is_empty() && old_image_path != p_str {
            self.preview_worker.invalidate_image(&old_image_path);
        }
        self.preview_worker.invalidate_image(&p_str);
        self.preview_scene_gen = self.preview_scene_gen.wrapping_add(1);
        self.last_preview_tick = Instant::now()
            .checked_sub(Duration::from_secs(1))
            .unwrap_or_else(Instant::now);
        true
    }

    pub(in crate::app) fn sample_alert_item(kind: LiveFeedKind) -> LiveFeedItem {
        match kind {
            LiveFeedKind::Gift => LiveFeedItem {
                id: "900002".into(),
                kind: LiveFeedKind::Gift,
                user_id: String::new(),
                username: "ZallGaming".into(),
                display_id: "zallgaming".into(),
                text: "Sent Rose x5".into(),
                gift_id: "5655".into(),
                gift_name: "Rose".into(),
                group_id: String::new(),
                count: 5,
                diamonds: 5,
                repeat_end: true,
                avatar_url: String::new(),
                avatar_fallback_urls: Vec::new(),
                is_follower: true,
                badge_level: 12,
                fan_tier: String::new(),
            },
            LiveFeedKind::Share => LiveFeedItem {
                id: "900003".into(),
                kind: LiveFeedKind::Share,
                user_id: String::new(),
                username: "ZallGaming".into(),
                display_id: "zallgaming".into(),
                text: "Shared the LIVE stream!".into(),
                gift_id: String::new(),
                gift_name: String::new(),
                group_id: String::new(),
                count: 1,
                diamonds: 0,
                repeat_end: true,
                avatar_url: String::new(),
                avatar_fallback_urls: Vec::new(),
                is_follower: false,
                badge_level: 0,
                fan_tier: String::new(),
            },
            _ => LiveFeedItem {
                id: "900001".into(),
                kind: LiveFeedKind::Follow,
                user_id: String::new(),
                username: "ZallGaming".into(),
                display_id: "zallgaming".into(),
                text: "Followed your channel".into(),
                gift_id: String::new(),
                gift_name: String::new(),
                group_id: String::new(),
                count: 1,
                diamonds: 0,
                repeat_end: true,
                avatar_url: String::new(),
                avatar_fallback_urls: Vec::new(),
                is_follower: true,
                badge_level: 0,
                fan_tier: String::new(),
            },
        }
    }

    pub(in crate::app) fn enqueue_alert_item(&mut self, item: LiveFeedItem) {
        if self.alert_queue.len() >= 32 {
            self.alert_queue.pop_front();
        }
        self.alert_queue.push_back(item);
    }

    pub(in crate::app) fn trigger_test_alert(&mut self, id: &str, kind: LiveFeedKind) {
        let Some(layer) = self
            .active_scene()
            .layers
            .iter()
            .find(|l| l.id == id && l.kind == LayerKind::AlertBox)
        else {
            return;
        };
        let duration = Duration::from_secs_f32(layer.alert_duration_sec.clamp(2.0, 15.0));
        let mut item = Self::sample_alert_item(kind);
        item.id = next_unique_id("test");
        self.test_alert = Some((id.to_owned(), item, Instant::now() + duration));
    }

    pub(in crate::app) fn tick_alert_box_layers(&mut self) {
        if self.test_alert.as_ref().is_some_and(|(id, _, end)| {
            Instant::now() >= *end || !self.active_scene().layers.iter().any(|l| l.id == *id)
        }) {
            self.test_alert = None;
        }
        let preview = self.profile.active_scene_idx;
        let program = self.program_scene_idx_safe();
        let max_dur_secs = self
            .profile
            .scenes
            .iter()
            .enumerate()
            .filter(|(idx, _)| *idx == preview || *idx == program)
            .flat_map(|(_, scene)| &scene.layers)
            .filter(|l| l.kind == LayerKind::AlertBox)
            .map(|l| l.alert_duration_sec.clamp(2.0, 15.0))
            .fold(0.0_f32, f32::max);

        if max_dur_secs <= 0.0 {
            // No AlertBox layer in active scene; expire stale queue cheaply.
            if let Some((_, started)) = &self.active_alert
                && started.elapsed() >= Duration::from_secs(5)
            {
                self.active_alert = None;
            }
            return;
        }

        if let Some((_, started)) = &self.active_alert
            && started.elapsed() >= Duration::from_secs_f32(max_dur_secs)
        {
            self.active_alert = None;
        }
        if self.active_alert.is_none()
            && let Some(next) = self.alert_queue.pop_front()
        {
            self.active_alert = Some((next, Instant::now()));
        }

        // This tick runs every repaint while an AlertBox layer exists;
        // borrow the settings instead of cloning two strings per frame.
        // Only a changed background path or a non-empty custom CSS (the
        // rare case) allocates.
        let bg_path = self
            .profile
            .live_feed_settings
            .alert_bg_image_path
            .trim()
            .to_owned();
        if !bg_path.is_empty()
            && self
                .alert_bg_cached_image
                .as_ref()
                .is_none_or(|(p, _, _)| p != &bg_path)
        {
            const MAX_ALERT_BG_SIDE: u32 = 1520;
            let decoded = std::fs::read(&bg_path)
                .ok()
                .filter(|b| b.len() <= 32 * 1024 * 1024)
                .and_then(|b| image::load_from_memory(&b).ok())
                .map(|img| {
                    if img.width().max(img.height()) > MAX_ALERT_BG_SIDE {
                        img.thumbnail(MAX_ALERT_BG_SIDE, MAX_ALERT_BG_SIDE)
                            .into_rgba8()
                    } else {
                        img.into_rgba8()
                    }
                });
            let bg_data_url = decoded
                .as_ref()
                .and_then(crate::source_render::encode_rgba_png_data_url)
                .unwrap_or_default();
            self.alert_bg_cached_image = Some((bg_path.clone(), decoded, bg_data_url));
        } else if bg_path.is_empty() && self.alert_bg_cached_image.is_some() {
            self.alert_bg_cached_image = None;
        }
        let alert_css_owned;
        let alert_css: &str = if self
            .profile
            .live_feed_settings
            .alert_custom_css
            .trim()
            .is_empty()
        {
            ""
        } else {
            alert_css_owned = self.profile.live_feed_settings.alert_custom_css.clone();
            &alert_css_owned
        };
        let bg_override_rgba = self
            .profile
            .live_feed_settings
            .alert_use_custom_bg_color
            .then_some(self.profile.live_feed_settings.alert_bg_rgba);
        let style_sig = format!("{alert_css}|{bg_path}|{bg_override_rgba:?}");

        self.render_scene_alerts(program, &style_sig, alert_css, bg_override_rgba);
        if preview != program {
            self.render_scene_alerts(preview, &style_sig, alert_css, bg_override_rgba);
        }
        self.dispatch_due_alert_web_renders();
    }

    pub(in crate::app) fn next_alert_render_seq(&mut self, layer_id: &str) -> u64 {
        let entry = self
            .alert_render_seqs
            .entry(layer_id.to_owned())
            .or_insert(0);
        *entry = entry.wrapping_add(1).max(1);
        *entry
    }

    pub(in crate::app) fn is_alert_layer_displaying_card(&self, layer: &ObsLayer) -> bool {
        if layer.kind != LayerKind::AlertBox {
            return false;
        }
        if layer.alert_preview_always {
            return true;
        }
        let now = Instant::now();
        if self
            .test_alert
            .as_ref()
            .is_some_and(|(id, _, end)| id == &layer.id && now < *end)
        {
            return true;
        }
        self.active_alert.as_ref().is_some_and(|(item, start)| {
            start.elapsed().as_secs_f32() < layer.alert_duration_sec.clamp(2.0, 15.0)
                && match item.kind {
                    LiveFeedKind::Follow => layer.alert_show_follow,
                    LiveFeedKind::Gift => layer.alert_show_gift,
                    LiveFeedKind::Share => layer.alert_show_share,
                    _ => false,
                }
        })
    }

    fn dispatch_due_alert_web_renders(&mut self) {
        if self.alert_pending_web_jobs.is_empty() {
            return;
        }
        let Some(client) = self.bridge.clone() else {
            // Bridge dropped after queueing: these jobs will never render,
            // so fall back to native instead of leaving a blank card whose
            // render key is already recorded.
            for (lid, job) in std::mem::take(&mut self.alert_pending_web_jobs) {
                if self.alert_render_seqs.get(&lid).copied() == Some(job.seq) {
                    self.alert_web_failed_at.insert(lid.clone(), Instant::now());
                    self.alert_last_rendered_key.remove(&lid);
                }
            }
            return;
        };
        let now = Instant::now();
        let mut due_ids = Vec::new();
        let mut earliest_wait: Option<Duration> = None;
        for (lid, job) in &self.alert_pending_web_jobs {
            if now >= job.due_at {
                due_ids.push(lid.clone());
            } else {
                let rem = job.due_at.saturating_duration_since(now);
                earliest_wait = Some(earliest_wait.map_or(rem, |cur| cur.min(rem)));
            }
        }
        if let Some(wait) = earliest_wait {
            self.egui_ctx.request_repaint_after(wait);
        }
        for lid in due_ids {
            let Some(job) = self.alert_pending_web_jobs.remove(&lid) else {
                continue;
            };
            if self.alert_render_seqs.get(&job.layer_id).copied() != Some(job.seq) {
                continue;
            }
            let client = Arc::clone(&client);
            let tx = self.tx.clone();
            let ctx = self.egui_ctx.clone();
            thread::spawn(move || {
                // Single-path custom CSS: the native card was skipped, so a
                // web failure/timeout must report back for native fallback
                // instead of silently leaving a blank alert.
                let failed = |tx: &mpsc::Sender<WorkerMsg>, ctx: &egui::Context| {
                    let _ = tx.send(WorkerMsg::AlertCardFailed {
                        layer_id: job.layer_id.clone(),
                        seq: job.seq,
                    });
                    ctx.request_repaint();
                };
                let Ok(resp) = client.call(
                    "mediasdk.renderAlertCard",
                    job.params,
                    Duration::from_secs(4),
                ) else {
                    failed(&tx, &ctx);
                    return;
                };
                if resp.get("ok").and_then(Value::as_bool) == Some(false) || !job.out_path.is_file()
                {
                    failed(&tx, &ctx);
                    return;
                }
                let width = resp
                    .get("width")
                    .and_then(Value::as_u64)
                    .map(|v| v as u32)
                    .filter(|&w| w >= 16)
                    .unwrap_or(ALERT_BOX_DEFAULT_W);
                let height = resp
                    .get("height")
                    .and_then(Value::as_u64)
                    .map(|v| v as u32)
                    .filter(|&h| h >= 16)
                    .unwrap_or(ALERT_BOX_DEFAULT_H);
                let _ = tx.send(WorkerMsg::AlertCardRendered {
                    layer_id: job.layer_id,
                    path: job.out_path.to_string_lossy().into_owned(),
                    width,
                    height,
                    seq: job.seq,
                });
                ctx.request_repaint();
            });
        }
    }

    /// Custom-CSS web render failed/timed out. The native card is
    /// already on screen (rendered immediately while the web render
    /// ran), so just record the failure — suppressing the web path
    /// for a while — and leave the displayed card untouched.
    pub(in crate::app) fn handle_alert_card_failed(&mut self, layer_id: String, seq: u64) {
        if self.alert_render_seqs.get(&layer_id).copied() != Some(seq) {
            return;
        }
        self.alert_web_failed_at
            .insert(layer_id.clone(), Instant::now());
    }

    pub(in crate::app) fn handle_alert_card_rendered(
        &mut self,
        layer_id: String,
        path: String,
        width: u32,
        height: u32,
        seq: u64,
    ) {
        if self.alert_render_seqs.get(&layer_id).copied() != Some(seq)
            || !Path::new(&path).is_file()
        {
            return;
        }
        self.alert_web_failed_at.remove(&layer_id);
        let preview = self.profile.active_scene_idx;
        let program = self.program_scene_idx_safe();
        let active_on_layer = [program, preview].into_iter().any(|idx| {
            self.profile
                .scenes
                .get(idx)
                .and_then(|sc| sc.layers.iter().find(|l| l.id == layer_id))
                .is_some_and(|layer| self.is_alert_layer_displaying_card(layer))
        });
        if !active_on_layer {
            return;
        }

        let mut updated_any = false;
        let mut in_program = false;
        for (idx, scene) in self.profile.scenes.iter_mut().enumerate() {
            if let Some(layer) = scene
                .layers
                .iter_mut()
                .find(|l| l.id == layer_id && l.kind == LayerKind::AlertBox)
            {
                layer.image_path.clone_from(&path);
                layer.source_key.clone_from(&path);
                bump_generated_asset_payload(&mut layer.payload, &path);
                layer.source_width = width as f32;
                layer.source_height = height as f32;
                updated_any = true;
                if idx == program {
                    in_program = true;
                }
            }
        }
        for scene in &mut self.history_baseline.scenes {
            if let Some(layer) = scene
                .layers
                .iter_mut()
                .find(|l| l.id == layer_id && l.kind == LayerKind::AlertBox)
            {
                layer.image_path.clone_from(&path);
                layer.source_key.clone_from(&path);
                bump_generated_asset_payload(&mut layer.payload, &path);
                layer.source_width = width as f32;
                layer.source_height = height as f32;
            }
        }
        if !updated_any {
            return;
        }

        self.preview_worker.invalidate_image(&path);
        self.alert_preview_texture = None;
        self.preview_scene_gen = self.preview_scene_gen.wrapping_add(1);
        self.preview_frames_after_sync = 0;
        self.last_preview_tick = Instant::now() - Duration::from_secs(1);

        if in_program {
            self.program_scene_gen = self.program_scene_gen.wrapping_add(1);
            self.trigger_scene_sync();
        }
    }

    fn render_scene_alerts(
        &mut self,
        scene_idx: usize,
        style_sig: &str,
        alert_css: &str,
        bg_override_rgba: Option<[u8; 4]>,
    ) {
        let gen_dir = self.generated_assets_dir();
        let mut updates = Vec::new();
        let mut pending_web_specs: Vec<(String, PathBuf, Value)> = Vec::new();
        let mut cancelled_web_layers: Vec<String> = Vec::new();
        let custom_css_active = !alert_css.trim().is_empty();
        let can_render_web_css = custom_css_active && self.bridge.is_some();

        for layer in &self.profile.scenes[scene_idx].layers {
            if layer.kind != LayerKind::AlertBox {
                continue;
            }
            let layer_id = layer.id.clone();
            let light_card = layer.alert_light_card;
            let show_follow = layer.alert_show_follow;
            let show_gift = layer.alert_show_gift;
            let preview_always = layer.alert_preview_always;
            // A manual test is scoped to the edited layer and never consumes a LIVE event.
            let sample = self
                .test_alert
                .as_ref()
                .filter(|(id, _, _)| id == &layer_id)
                .map(|(_, item, _)| item);
            let matched = sample.or_else(|| {
                self.active_alert
                    .as_ref()
                    .filter(|(item, start)| {
                        start.elapsed().as_secs_f32() < layer.alert_duration_sec.clamp(2.0, 15.0)
                            && match item.kind {
                                LiveFeedKind::Follow => show_follow,
                                LiveFeedKind::Gift => show_gift,
                                LiveFeedKind::Share => layer.alert_show_share,
                                _ => false,
                            }
                    })
                    .map(|(item, _)| item)
            });
            // Keep Alert Box cleanly transparent when idle (both offline and LIVE) unless the user
            // clicks Test, receives a real Follow/Gift/Share, or pins "Keep preview visible".
            let show_idle_preview = preview_always;
            let preview_fallback = if matched.is_none() && show_idle_preview {
                let fallback_kind = if show_follow {
                    LiveFeedKind::Follow
                } else if show_gift {
                    LiveFeedKind::Gift
                } else {
                    LiveFeedKind::Share
                };
                Some(Self::sample_alert_item(fallback_kind))
            } else {
                None
            };
            let display_item = matched.or(preview_fallback.as_ref());

            let has_avatar = display_item
                .map(|it| {
                    let canon = crate::obs_model::canonical_avatar_key(&it.avatar_url);
                    !it.avatar_url.is_empty()
                        && (self.avatar_raw_images.contains_key(canon)
                            || self.avatar_raw_images.contains_key(&it.avatar_url))
                })
                .unwrap_or(false);
            let render_key = match display_item {
                Some(it) => format!(
                    "show:{}:{:?}:{}:{}:{}:{}:{}:{style_sig}",
                    it.id, it.kind, it.count, it.diamonds, light_card, has_avatar, self.is_live
                ),
                None => format!("empty:{light_card}:{}", self.is_live),
            };
            if self.alert_last_rendered_key.get(&layer_id) == Some(&render_key)
                && !layer.image_path.is_empty()
            {
                continue;
            }
            // Always switch files per layer, even when several alerts update in the same frame.
            let slot = u8::from(layer.image_path.ends_with("_0.png"));
            let key = layer_id.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "_");
            let out_path = gen_dir.join(format!("alert_{key}_{slot}.png"));
            let result = match display_item {
                Some(it) => {
                    let (alert_kind, body_text) = match it.kind {
                        LiveFeedKind::Gift => {
                            let body = if it.diamonds > 0 {
                                format!(
                                    "Sent {} x{} ({} diamonds)",
                                    it.gift_name, it.count, it.diamonds
                                )
                            } else {
                                format!("Sent {} x{}", it.gift_name, it.count)
                            };
                            (AlertKind::Gift, body)
                        }
                        LiveFeedKind::Share => {
                            (AlertKind::Share, "Shared the LIVE stream!".to_string())
                        }
                        _ => (
                            AlertKind::Follow,
                            "New follower! Followed your channel".to_string(),
                        ),
                    };
                    let av_img = if it.avatar_url.is_empty() {
                        None
                    } else {
                        let canon = crate::obs_model::canonical_avatar_key(&it.avatar_url);
                        self.avatar_raw_images
                            .get(canon)
                            .or_else(|| self.avatar_raw_images.get(&it.avatar_url))
                    };
                    // Custom CSS: the web render is the final card, but
                    // Chromium cold-start + font settle made the alert
                    // blank until it finished. Render the native card
                    // immediately so the alert is visible at once, then
                    // swap in the custom-CSS card when the web render
                    // lands. A recent web failure keeps native as the
                    // only path for a while instead of retrying the web
                    // render every alert.
                    let web_css = can_render_web_css
                        && !self
                            .alert_web_failed_at
                            .get(&layer_id)
                            .is_some_and(|at| at.elapsed() < Duration::from_secs(30));
                    if web_css {
                        let av_data_url = av_img
                            .and_then(crate::source_render::encode_rgba_png_data_url)
                            .unwrap_or_default();
                        let bg_data_url = self
                            .alert_bg_cached_image
                            .as_ref()
                            .map_or("", |(_, _, url)| url.as_str());
                        let web_slot = u8::from(layer.image_path.ends_with("_web_0.png"));
                        let web_path = gen_dir.join(format!("alert_{key}_web_{web_slot}.png"));
                        let params = build_render_alert_card_params(&AlertWebRenderInput {
                            out_path: &web_path,
                            kind: alert_kind,
                            username: &it.username,
                            body_text: &body_text,
                            count: it.count,
                            diamonds: it.diamonds,
                            light_card,
                            custom_css: alert_css,
                            avatar_data_url: &av_data_url,
                            bg_image_data_url: bg_data_url,
                            bg_override_rgba,
                        });
                        pending_web_specs.push((layer_id.clone(), web_path, params));
                        // Native card now; the web card replaces it.
                        let compiled_theme = compile_feed_theme_css(alert_css, light_card);
                        render_alert_box_png(
                            &out_path,
                            &AlertCardSpec {
                                kind: alert_kind,
                                username: &it.username,
                                body_text: &body_text,
                                count: it.count,
                                diamonds: it.diamonds,
                                light_card,
                                avatar: av_img,
                                theme: Some(&compiled_theme),
                                bg_override_rgba,
                                bg_image: self
                                    .alert_bg_cached_image
                                    .as_ref()
                                    .and_then(|(_, im, _)| im.as_ref()),
                            },
                        )
                        .or_else(|_| render_transparent_alert_png(&out_path))
                    } else {
                        let compiled_theme = compile_feed_theme_css(alert_css, light_card);
                        let res = render_alert_box_png(
                            &out_path,
                            &AlertCardSpec {
                                kind: alert_kind,
                                username: &it.username,
                                body_text: &body_text,
                                count: it.count,
                                diamonds: it.diamonds,
                                light_card,
                                avatar: av_img,
                                theme: Some(&compiled_theme),
                                bg_override_rgba,
                                bg_image: self
                                    .alert_bg_cached_image
                                    .as_ref()
                                    .and_then(|(_, im, _)| im.as_ref()),
                            },
                        );
                        if res.is_ok() {
                            cancelled_web_layers.push(layer_id.clone());
                        }
                        res
                    }
                }
                None => {
                    cancelled_web_layers.push(layer_id.clone());
                    render_transparent_alert_png(&out_path)
                }
            };
            if let Err(err) = result {
                self.error_banner = Some(format!("Alert Box: {err}"));
                continue;
            }
            self.alert_last_rendered_key
                .insert(layer_id.clone(), render_key);
            let p_str = out_path.to_string_lossy().into_owned();
            self.preview_worker.invalidate_image(&p_str);
            updates.push((layer_id, p_str));
        }

        for lid in cancelled_web_layers {
            self.next_alert_render_seq(&lid);
            self.alert_pending_web_jobs.remove(&lid);
        }
        let now = Instant::now();
        let due_at = self
            .alert_web_debounce_until
            .filter(|&d| d > now)
            .unwrap_or(now);
        for (lid, web_path, params) in pending_web_specs {
            let seq = self.next_alert_render_seq(&lid);
            self.alert_pending_web_jobs.insert(
                lid.clone(),
                PendingAlertWebRender {
                    seq,
                    layer_id: lid,
                    out_path: web_path,
                    params,
                    due_at,
                },
            );
        }

        if updates.is_empty() {
            return;
        }
        self.alert_preview_texture = None;
        self.preview_scene_gen = self.preview_scene_gen.wrapping_add(1);
        self.preview_frames_after_sync = 0;
        self.last_preview_tick = Instant::now() - Duration::from_secs(1);
        // Only the generated asset changes. Keep transient frames out of undo history.
        for scene in [
            self.profile.scenes.get_mut(scene_idx),
            self.history_baseline.scenes.get_mut(scene_idx),
        ]
        .into_iter()
        .flatten()
        {
            for (id, path) in &updates {
                if let Some(layer) = scene.layers.iter_mut().find(|l| l.id == *id) {
                    layer.image_path.clone_from(path);
                    layer.source_key.clone_from(path);
                    bump_generated_asset_payload(&mut layer.payload, path);
                }
            }
        }
        if scene_idx != self.program_scene_idx_safe() {
            return;
        }
        self.program_scene_gen = self.program_scene_gen.wrapping_add(1);
        if self.sync_inflight.load(Ordering::SeqCst) {
            self.scene_dirty = true;
        }
        if let Some(client) = self.bridge.clone() {
            thread::spawn(move || {
                for (layer_id, p_str) in updates {
                    let _ = client.call(
                        "mediasdk.setImageFile",
                        json!({ "clientId": layer_id, "path": p_str }),
                        Duration::from_secs(3),
                    );
                }
            });
        }
    }

    pub(in crate::app) fn transition_bridge_json(&self) -> Value {
        let tr = &self.profile.transition;
        let rgb = ((tr.color[0] as u32) << 16) | ((tr.color[1] as u32) << 8) | (tr.color[2] as u32);
        json!({
            "kind": tr.kind.bridge_key(),
            "durationMs": tr.duration_ms,
            "direction": tr.direction,
            "color": rgb,
        })
    }

    pub(in crate::app) fn apply_scene_transition_to_bridge(&self) {
        let Some(client) = self.bridge.clone() else {
            return;
        };
        let payload = self.transition_bridge_json();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        thread::spawn(move || {
            let result = client.call(
                "mediasdk.applySceneTransition",
                payload,
                Duration::from_secs(5),
            );
            let error = match result {
                Ok(response) if response["applied"].as_bool() == Some(true) => None,
                Ok(response) => Some(
                    response["error"]
                        .as_str()
                        .unwrap_or("The media engine did not apply the transition settings.")
                        .to_string(),
                ),
                Err(err) => Some(err.to_string()),
            };
            if let Some(err) = error {
                let _ = tx.send(WorkerMsg::Error(format!(
                    "Could not apply scene transition: {err}"
                )));
                ctx.request_repaint();
            }
        });
    }

    pub(in crate::app) fn begin_scene_transition(&mut self, target_program: bool) {
        let incoming_idx = if target_program {
            self.program_scene_idx_safe()
        } else {
            self.profile.active_scene_idx
        };
        let incoming_has_visuals = self
            .available_layers(incoming_idx)
            .iter()
            .any(|l| l.visible && l.kind.is_visual_renderable());

        if target_program {
            self.program_scene_gen = self.program_scene_gen.wrapping_add(1);
        } else {
            self.preview_scene_gen = self.preview_scene_gen.wrapping_add(1);
        }
        // Dispatch an immediate capture of the incoming scene so the transition starts with zero lag
        self.last_preview_tick = Instant::now() - Duration::from_secs(1);

        let tr = self.profile.transition.clone();
        if tr.kind == SceneTransitionKind::Cut {
            self.active_transition = None;
            if !incoming_has_visuals {
                if target_program {
                    self.program_preview_texture = None;
                } else {
                    self.preview_texture = None;
                }
            }
            return;
        }

        // Preserve the last rendered frame as an independent GPU texture handle before swapping slots
        let from_texture = if target_program {
            let old = self.program_preview_texture.take();
            self.program_tex_slot ^= 1;
            old
        } else {
            let old = self.preview_texture.take();
            self.preview_tex_slot ^= 1;
            old
        };

        let now = Instant::now();
        self.active_transition = Some(ActiveTransitionAnim {
            kind: tr.kind,
            duration_ms: tr.duration_ms.clamp(50, 5000),
            direction: tr.direction,
            color: tr.color,
            target_program,
            from_texture,
            created_at: now,
            started_at: if incoming_has_visuals {
                None
            } else {
                Some(now)
            },
        });
    }

    pub(in crate::app) fn execute_studio_transition(&mut self) {
        self.program_scene_idx = self
            .profile
            .active_scene_idx
            .min(self.profile.scenes.len().saturating_sub(1));
        self.begin_scene_transition(true);
        self.scene_dirty = true;
        self.trigger_scene_sync();
    }

    pub(in crate::app) fn switch_scene(&mut self, idx: usize) {
        if idx >= self.profile.scenes.len() || idx == self.profile.active_scene_idx {
            return;
        }
        self.browser_frame_memo.clear();
        self.profile.active_scene_idx = idx;
        if self.hub.wishes_active && self.profile.download_gift_images {
            self.invalidate_visible_wishes();
        }
        self.active_drag = None;
        self.scene_rename_idx = None;
        self.selected_layer_id = self.active_scene().layers.last().map(|l| l.id.clone());
        // Gift overlays in off-screen scenes keep stale text as a dirty
        // marker; render the newly visible scene's copies now instead
        // of leaving old totals up until the next gift/throttle tick.
        self.sync_gift_overlays(true);
        if !self.studio_mode {
            self.program_scene_idx = idx;
            self.begin_scene_transition(false);
            self.mark_scene_dirty();
            self.trigger_scene_sync();
        } else {
            self.preview_scene_gen = self.preview_scene_gen.wrapping_add(1);
            self.preview_frames_after_sync = 0;
            self.preview_texture = None;
            self.last_preview_tick = Instant::now() - Duration::from_secs(1);
            self.save_profile();
        }
    }

    pub(in crate::app) fn switch_scene_relative(&mut self, offset: isize) {
        let len = self.profile.scenes.len();
        if let Some(next) = wrapped_scene_index(self.profile.active_scene_idx, len, offset) {
            self.switch_scene(next);
        }
    }

    pub(in crate::app) fn duplicate_scene(&mut self, idx: usize) {
        if let Some(source) = self.profile.scenes.get(idx) {
            self.profile.scenes.push(duplicate_scene(source));
            self.switch_scene(self.profile.scenes.len() - 1);
        }
    }

    pub(in crate::app) fn move_scene(&mut self, from: usize, to: usize) {
        if move_item(&mut self.profile.scenes, from, to) {
            self.profile.active_scene_idx = moved_index(self.profile.active_scene_idx, from, to);
            self.program_scene_idx = moved_index(self.program_scene_idx, from, to);
            self.scene_rename_idx = self.scene_rename_idx.map(|i| moved_index(i, from, to));
            self.save_profile();
        }
    }

    pub(in crate::app) fn begin_scene_rename(&mut self, idx: usize) {
        if let Some(scene) = self.profile.scenes.get(idx) {
            self.scene_rename_buf = scene.name.clone();
            self.scene_rename_idx = Some(idx);
            self.scene_rename_needs_focus = true;
        }
    }

    pub(in crate::app) fn remove_scene(&mut self, idx: usize) {
        if self.profile.scenes.len() <= 1 || idx >= self.profile.scenes.len() {
            return;
        }
        let preview = self.profile.active_scene_idx;
        let program = self.program_scene_idx_safe();
        self.profile.scenes.remove(idx);
        self.browser_frame_memo.clear();
        (self.profile.active_scene_idx, self.program_scene_idx) =
            removed_scene_indices(preview, program, idx, self.profile.scenes.len());
        self.scene_rename_idx = None;
        if preview == idx {
            self.selected_layer_id = self.active_scene().layers.last().map(|l| l.id.clone());
            self.edit_source_layer_id = None;
            self.edit_source_filters_layer_id = None;
        }
        self.invalidate_scene_frames();
        self.mark_scene_dirty();
        self.trigger_scene_sync();
    }

    pub(in crate::app) fn nudge_selected(&mut self, dx: i32, dy: i32, fast: bool) {
        let Some(sel_id) = self.selected_layer_id.clone() else {
            return;
        };
        let mut moved = None;
        if let Some(l) = self
            .active_scene_mut()
            .layers
            .iter_mut()
            .find(|l| l.id == sel_id && !l.locked)
        {
            nudge_layer(l, dx, dy, fast);
            moved = Some(l.clone());
        }
        if let Some(l) = moved {
            self.pending_auto_frame_layers.remove(&l.id);
            self.history_hold_until = Instant::now() + Duration::from_millis(600);
            self.push_single_layer_transform(&l);
            self.save_profile();
        }
    }

    pub(in crate::app) fn apply_layer_action(&mut self, id: &str, action: LayerAction) {
        let cw = self.profile.width as f32;
        let ch = self.profile.height as f32;
        let Some(pos) = self.active_scene().layers.iter().position(|l| l.id == id) else {
            return;
        };
        match action {
            LayerAction::Properties => {
                self.selected_layer_id = Some(id.to_string());
                self.edit_source_layer_id = Some(id.to_string());
                if self.editing_layer_is_camera() {
                    self.refresh_sources_with_cameras();
                } else {
                    self.refresh_sources_silent();
                }
            }
            LayerAction::Filters => {
                self.selected_layer_id = Some(id.to_string());
                self.edit_source_filters_layer_id = Some(id.to_string());
                self.selected_visual_filter_id = self.active_scene().layers[pos]
                    .filters
                    .first()
                    .map(|f| f.id.clone());
            }
            LayerAction::CopyFilters => {
                self.visual_filter_clipboard = self.active_scene().layers[pos].filters.clone();
            }
            LayerAction::PasteFilters => {
                if !self.visual_filter_clipboard.is_empty() {
                    let cloned: Vec<VisualFilterConfig> = self
                        .visual_filter_clipboard
                        .iter()
                        .map(|f| {
                            let mut c = f.clone();
                            c.id = next_unique_id("vflt");
                            c
                        })
                        .collect();
                    self.active_scene_mut().layers[pos].filters = cloned;
                    self.mark_scene_dirty();
                }
            }
            LayerAction::Fit
            | LayerAction::Fill
            | LayerAction::Stretch
            | LayerAction::Center
            | LayerAction::FlipH
            | LayerAction::FlipV
            | LayerAction::Reset
            | LayerAction::ResetCrop => {
                self.pending_auto_frame_layers.remove(id);
                let layer = &mut self.active_scene_mut().layers[pos];
                match action {
                    LayerAction::Fit => layer.fit_to_canvas(cw, ch),
                    LayerAction::Fill => layer.fill_to_canvas(cw, ch),
                    LayerAction::Stretch => layer.stretch_to_canvas(cw, ch),
                    LayerAction::Center => layer.center_on_canvas(cw, ch),
                    LayerAction::FlipH => layer.flip_h = !layer.flip_h,
                    LayerAction::FlipV => layer.flip_v = !layer.flip_v,
                    LayerAction::Reset => layer.reset_crop_and_transform(cw, ch),
                    LayerAction::ResetCrop => {
                        let _ = layer.set_media_crop([0.0; 4]);
                    }
                    _ => unreachable!(),
                }
                let updated = layer.clone();
                self.push_single_layer_transform(&updated);
                self.save_profile();
            }
            LayerAction::GroupIntoNewGroup => {
                let next_num = self
                    .active_scene()
                    .layers
                    .iter()
                    .filter(|l| l.kind == LayerKind::Group)
                    .count()
                    + 1;
                let grp_id = next_unique_id("group");
                let grp = ObsLayer {
                    id: grp_id.clone(),
                    name: format!("Group {next_num}"),
                    kind: LayerKind::Group,
                    visible: true,
                    ..ObsLayer::default()
                };
                let layers = &mut self.active_scene_mut().layers;
                if layers[pos].kind != LayerKind::Group {
                    // The new header is identity, so bake any old group's
                    // transform first or the layer would jump.
                    assign_layer_to_group(layers, pos, None);
                    layers[pos].group_id = Some(grp_id);
                    layers.insert(pos + 1, grp);
                    crate::obs_model::normalize_group_layer_positions(layers);
                    self.mark_scene_dirty();
                }
            }
            LayerAction::AssignToGroup(target_grp_idx) => {
                let layers = &mut self.active_scene_mut().layers;
                if layers[pos].kind != LayerKind::Group {
                    let next_gid = target_grp_idx.and_then(|gi| {
                        layers
                            .get(gi)
                            .filter(|g| g.kind == LayerKind::Group)
                            .map(|g| g.id.clone())
                    });
                    if let Some(ref gid) = next_gid
                        && let Some(g) = layers.iter_mut().find(|l| l.id == *gid)
                    {
                        g.group_collapsed = false;
                    }
                    assign_layer_to_group(layers, pos, next_gid);
                    crate::obs_model::normalize_group_layer_positions(layers);
                    self.mark_scene_dirty();
                }
            }
            LayerAction::PullIntoThisGroup(child_idx) => {
                let layers = &mut self.active_scene_mut().layers;
                if layers[pos].kind == LayerKind::Group
                    && child_idx < layers.len()
                    && layers[child_idx].kind != LayerKind::Group
                {
                    let gid = layers[pos].id.clone();
                    layers[pos].group_collapsed = false;
                    assign_layer_to_group(layers, child_idx, Some(gid));
                    crate::obs_model::normalize_group_layer_positions(layers);
                    self.mark_scene_dirty();
                }
            }
            LayerAction::Ungroup => {
                let layers = &mut self.active_scene_mut().layers;
                if layers[pos].kind == LayerKind::Group {
                    let gid = layers[pos].id.clone();
                    // Bake the header transform into children before the
                    // header goes away so they stay where they were drawn.
                    ungroup_layers(layers, &gid);
                    layers.remove(pos);
                    self.selected_layer_id = layers.last().map(|l| l.id.clone());
                    self.mark_scene_dirty();
                }
            }
            LayerAction::ToggleVisible => {
                let layer = &mut self.active_scene_mut().layers[pos];
                layer.visible = !layer.visible;
                // Reject in-flight images of the old scene, including hidden group children.
                self.preview_scene_gen = self.preview_scene_gen.wrapping_add(1);
                self.preview_texture = None;
                self.last_preview_tick = Instant::now() - Duration::from_secs(1);
                if !self.studio_mode {
                    self.active_transition = None;
                    self.scene_dirty = true;
                    self.trigger_scene_sync();
                }
                self.save_profile();
            }
            LayerAction::ToggleLock | LayerAction::ToggleRatioLock => {
                let layers = &mut self.active_scene_mut().layers;
                if action == LayerAction::ToggleLock {
                    let new_locked = !layers[pos].locked;
                    layers[pos].locked = new_locked;
                    if layers[pos].kind == LayerKind::Group {
                        let gid = layers[pos].id.clone();
                        for child in layers.iter_mut() {
                            if child.group_id.as_deref() == Some(gid.as_str()) {
                                child.locked = new_locked;
                            }
                        }
                    }
                } else {
                    layers[pos].ratio_locked = !layers[pos].ratio_locked;
                }
                self.pending_auto_frame_layers.remove(id);
                self.save_profile();
            }
            LayerAction::Duplicate => {
                let copy =
                    duplicate_layer(&self.active_scene().layers[pos], next_unique_id("layer"));
                let new_id = copy.id.clone();
                let is_wishes = copy.kind == LayerKind::ViewerWishes;
                let layers = &mut self.active_scene_mut().layers;
                layers.insert(pos + 1, copy);
                normalize_group_layer_positions(layers);
                if is_wishes {
                    self.refresh_wishes(&new_id);
                }
                self.selected_layer_id = Some(new_id);
                self.mark_scene_dirty();
            }
            LayerAction::MoveUp => {
                let layers = &mut self.active_scene_mut().layers;
                if move_layer_up(layers, pos) {
                    self.mark_scene_dirty();
                }
            }
            LayerAction::MoveDown => {
                let layers = &mut self.active_scene_mut().layers;
                if move_layer_down(layers, pos) {
                    self.mark_scene_dirty();
                }
            }
            LayerAction::PluginMenu(menu_action) => {
                self.selected_layer_id = Some(id.to_string());
                self.apply_plugin_menu_action(id, &menu_action);
            }
            LayerAction::Remove => {
                // Removing a Group header ungroups its children; bake the
                // header transform into them first so they do not jump.
                ungroup_layers(&mut self.active_scene_mut().layers, id);
                self.active_scene_mut().layers.remove(pos);
                self.browser_frame_memo.remove(id);
                self.wish_session.rounds.remove(id);
                self.pending_auto_frame_layers.remove(id);
                self.alert_last_rendered_key.remove(id);
                self.alert_render_seqs.remove(id);
                self.alert_pending_web_jobs.remove(id);
                if self.edit_source_layer_id.as_deref() == Some(id) {
                    self.edit_source_layer_id = None;
                }
                if self.edit_source_filters_layer_id.as_deref() == Some(id) {
                    self.edit_source_filters_layer_id = None;
                }
                for l in &mut self.active_scene_mut().layers {
                    if l.group_id.as_deref() == Some(id) {
                        l.group_id = None;
                    }
                }
                if self.active_drag.as_ref().is_some_and(|d| d.layer_id == id) {
                    self.active_drag = None;
                }
                self.selected_layer_id = self.active_scene().layers.last().map(|l| l.id.clone());
                self.mark_scene_dirty();
            }
        }
    }

    pub(in crate::app) fn any_modal_open(&self) -> bool {
        self.pending_confirm.is_some()
            || self.host_notices.is_open()
            || self.feed_css_editor.is_some()
            || self.hub.open
            || self.diagnostics.open
            || self.live_report.open
            || self.show_obs_import_modal
            || self.show_scene_export_modal
            || self.engine_bootstrap_open
            || self.show_unsupported_runtime_modal
            || self.edit_source_layer_id.is_some()
            || self.edit_source_filters_layer_id.is_some()
            || self.edit_audio_channel_id.is_some()
            || self.edit_audio_filters_channel_id.is_some()
            || self.show_add_source_modal
            || self.show_add_audio_modal
            || self.show_manage_broadcast_modal
            || self.show_advanced_audio_modal
            || self.show_boost_cards_modal
            || self.show_settings_modal
            || self.show_account_modal
    }

    pub(in crate::app) fn close_top_modal(&mut self) -> bool {
        if self.host_notices.dismiss() {
            return true;
        }
        if self.pending_confirm.take().is_some() {
            return true;
        }
        if self.edit_source_filters_layer_id.take().is_some() {
            return true;
        }
        if self.edit_audio_filters_channel_id.take().is_some() {
            return true;
        }
        if self.feed_css_editor.take().is_some() {
            return true;
        }
        if self.edit_source_layer_id.take().is_some() {
            return true;
        }
        if self.edit_audio_channel_id.take().is_some() {
            return true;
        }
        for flag in [
            &mut self.hub.open,
            &mut self.diagnostics.open,
            &mut self.live_report.open,
            &mut self.show_obs_import_modal,
            &mut self.show_scene_export_modal,
            &mut self.show_add_source_modal,
            &mut self.show_add_audio_modal,
            &mut self.show_advanced_audio_modal,
            &mut self.show_manage_broadcast_modal,
            &mut self.show_boost_cards_modal,
            &mut self.show_settings_modal,
            &mut self.show_account_modal,
            &mut self.live_feed_settings_open,
        ] {
            if *flag {
                *flag = false;
                return true;
            }
        }
        false
    }

    pub(in crate::app) fn open_scene_export_modal(&mut self, only_scene_id: Option<String>) {
        self.scene_export_selected_ids.clear();
        if let Some(sid) = only_scene_id {
            self.scene_export_selected_ids.insert(sid);
        } else {
            for sc in &self.profile.scenes {
                self.scene_export_selected_ids.insert(sc.id.clone());
            }
        }
        // Landscape and Portrait keep independent scene lists; only bundle the opposite
        // orientation when the user explicitly checks the box in the Export dialog.
        self.scene_export_include_other_layout = false;
        self.scene_export_status = None;
        self.scene_export_busy = false;
        self.show_scene_export_modal = true;
    }

    pub(in crate::app) fn open_add_source_modal(&mut self) {
        self.copy_source_id = None;
        self.source_search.clear();
        self.add_visible = true;
        self.add_source_selection = None;
        self.add_source_capture_audio = false;
        self.add_source_name = format!(
            "{} {}",
            self.add_source_kind.obs_name(),
            self.active_scene().layers.len() + 1
        );
        if self.add_source_kind == LayerKind::Browser {
            let (bw, bh) =
                default_browser_source_dimensions(self.profile.width, self.profile.height);
            self.add_source_browser_url.clear();
            self.add_source_browser_css.clear();
            self.add_source_browser_muted = false;
            self.add_source_browser_w = bw;
            self.add_source_browser_h = bh;
            self.add_source_browser_fps = DEFAULT_BROWSER_SOURCE_FPS;
        }
        self.show_add_source_modal = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(id: &str) -> ObsScene {
        ObsScene {
            id: id.into(),
            name: id.into(),
            layers: Vec::new(),
        }
    }

    #[test]
    fn scene_modes_preserve_separate_lists_sizes_and_selection_after_reload() {
        let mut profile = ObsProfile::default();
        profile.resize_canvas(1920, 1080);
        profile.scenes.push(scene("second"));
        profile.active_scene_idx = 1;
        let original = profile.scenes.clone();
        assert_eq!(profile.alternate_size(), (1080, 1920));
        profile.switch_layout(1080, 1920, || next_unique_id("scene"));
        assert!(profile.is_portrait && profile.lock_orientation);
        assert_eq!(profile.scenes.len(), 1);
        assert!(profile.scenes[0].layers.is_empty());
        assert_ne!(profile.scenes[0].id, original[0].id);
        profile.active_scene_idx = 0;
        profile.scenes[0].name = "Phone".into();
        profile.resize_canvas(720, 1280);
        let mut profile: ObsProfile =
            serde_json::from_slice(&serde_json::to_vec(&profile).unwrap()).unwrap();
        assert_eq!(profile.alternate_size(), (1920, 1080));
        profile.switch_layout(1920, 1080, || next_unique_id("scene"));
        assert!(!profile.is_portrait);
        assert_eq!(profile.scenes, original);
        assert_eq!(profile.active_scene_idx, 1);
        assert_eq!(profile.alternate_size(), (720, 1280));
        profile.switch_layout(720, 1280, || next_unique_id("scene"));
        assert_eq!(profile.scenes.len(), 1);
        assert_eq!(profile.scenes[0].name, "Phone");
        assert_eq!(profile.active_scene_idx, 0);
    }

    #[test]
    fn scene_duplicate_keeps_children_in_their_own_hidden_group() {
        let mut source = scene("original");
        source.layers = vec![
            ObsLayer {
                id: "child".into(),
                group_id: Some("group".into()),
                ..ObsLayer::default()
            },
            ObsLayer {
                id: "group".into(),
                kind: LayerKind::Group,
                visible: false,
                ..ObsLayer::default()
            },
        ];
        let copy = duplicate_scene(&source);
        assert_ne!(source.id, copy.id);
        assert_ne!(source.layers[1].id, copy.layers[1].id);
        assert!(!flatten_scene_layers(&[copy], 0)[0].visible);
    }

    #[test]
    fn duplicate_scene_regenerates_filter_ids_and_clears_browser_image_path() {
        let mut browser = ObsLayer {
            id: "browser_1".into(),
            kind: LayerKind::Browser,
            image_path: "C:\\old\\latest.png".into(),
            ..ObsLayer::default()
        };
        browser.filters.push(VisualFilterConfig::new(
            "flt_orig".into(),
            VisualFilterKind::Sharpen,
        ));
        let mut source = scene("orig");
        source.layers.push(browser);
        let copy = duplicate_scene(&source);
        assert!(copy.layers[0].id.starts_with("browser_"));
        assert!(copy.layers[0].image_path.is_empty());
        assert_ne!(copy.layers[0].filters[0].id, "flt_orig");
    }

    #[test]
    fn switch_layout_keeps_landscape_and_portrait_scenes_completely_independent() {
        let mut profile = ObsProfile {
            scenes: vec![ObsScene {
                id: "sc_landscape".into(),
                name: "PC Gaming".into(),
                layers: vec![ObsLayer {
                    id: "l_game".into(),
                    name: "Minecraft".into(),
                    kind: LayerKind::Game,
                    ..ObsLayer::default()
                }],
            }],
            ..ObsProfile::default()
        };
        profile.switch_layout(1080, 1920, || "sc_portrait_fresh".into());
        assert!(profile.is_portrait);
        assert_eq!((profile.width, profile.height), (1080, 1920));
        assert_eq!(profile.scenes.len(), 1);
        assert_eq!(profile.scenes[0].id, "sc_portrait_fresh");
        assert_eq!(profile.scenes[0].name, "Scene 1");
        assert!(profile.scenes[0].layers.is_empty());

        // Adding Mobile Cast in Portrait never leaks back into Landscape
        profile.scenes[0].layers.push(ObsLayer {
            id: "l_cast".into(),
            name: "Mobile Cast".into(),
            kind: LayerKind::MobileCast,
            ..ObsLayer::default()
        });
        profile.switch_layout(1920, 1080, || "unused".into());
        assert!(!profile.is_portrait);
        assert_eq!(profile.scenes.len(), 1);
        assert_eq!(profile.scenes[0].id, "sc_landscape");
        assert_eq!(profile.scenes[0].layers.len(), 1);
        assert_eq!(profile.scenes[0].layers[0].kind, LayerKind::Game);
    }

    #[test]
    fn scene_order_and_undo_keep_program_independent_from_preview() {
        let mut profile = ObsProfile {
            scenes: vec![scene("a"), scene("b"), scene("c")],
            active_scene_idx: 1,
            ..ObsProfile::default()
        };
        let snapshot = SceneSnapshot {
            scenes: profile.scenes.clone(),
            active_scene_idx: 1,
        };
        move_item(&mut profile.scenes, 0, 2);
        let program = moved_index(0, 0, 2);
        profile.active_scene_idx = moved_index(profile.active_scene_idx, 0, 2);
        assert_eq!(profile.scenes[program].id, "a");
        assert_eq!(profile.scenes[profile.active_scene_idx].id, "b");
        // A subsequent Preview switch isn't part of the move being undone.
        profile.active_scene_idx = 1;
        assert_eq!(
            restored_scene_indices(&profile, program, &snapshot, true),
            (2, 0)
        );
        profile.scenes.push(scene("copy"));
        profile.active_scene_idx = 3;
        assert_eq!(
            restored_scene_indices(&profile, program, &snapshot, true),
            (1, 0)
        );
        assert_eq!(removed_scene_indices(3, 2, 1, 3), (2, 1));
        assert_eq!(removed_scene_indices(0, 2, 2, 3), (0, 0));
        assert_eq!(removed_scene_indices(3, 2, 3, 3), (2, 2));
        assert_eq!(wrapped_scene_index(0, 3, -1), Some(2));
        assert_eq!(wrapped_scene_index(2, 3, 1), Some(0));
        assert_eq!(wrapped_scene_index(0, 0, 1), None);
    }

    #[test]
    fn scene_history_keeps_undo_and_redo_in_the_new_canvas_space() {
        let snapshot = |x| {
            let mut s = scene("a");
            s.layers.push(ObsLayer {
                x,
                width: 300.0,
                height: 200.0,
                locked: true,
                ..ObsLayer::default()
            });
            SceneSnapshot {
                scenes: vec![s],
                active_scene_idx: 0,
            }
        };
        let mut history = UndoHistory::new(3);
        history.record(snapshot(1400.0));
        history.record(snapshot(10.0));
        let mut baseline = history.undo(snapshot(600.0)).unwrap();
        resize_snapshots(&mut history, &mut baseline, (1920, 1080), (720, 1280));
        assert_eq!(baseline.scenes[0].layers[0].x, 10.0);
        let before = history.undo(baseline).unwrap();
        assert!(before.scenes[0].layers[0].x < 720.0);
        let current = history.redo(before).unwrap();
        let after = history.redo(current).unwrap();
        assert_eq!(after.scenes[0].layers[0].x, 420.0);
    }

    #[test]
    fn generated_text_ratio_locked_expands_multiline_without_squashing() {
        let mut layer = ObsLayer {
            id: "text_1".into(),
            kind: LayerKind::Text,
            x: 80.0,
            y: 60.0,
            width: 359.0,
            height: 148.0,
            source_width: 359.0,
            source_height: 148.0,
            ratio_locked: true,
            ..ObsLayer::default()
        };

        let rev = apply_generated_text_asset(&mut layer, "C:\\gen\\text_1.png", 410, 740, true);
        assert_eq!(rev, 1);
        assert_eq!(layer.payload["assetRev"], json!(1));
        assert_eq!(layer.payload["path"], json!("C:\\gen\\text_1.png"));
        assert_eq!((layer.source_width, layer.source_height), (410.0, 740.0));
        assert_eq!((layer.width, layer.height), (410.0, 740.0));
        assert_eq!((layer.x, layer.y), (80.0, 60.0));
    }

    #[test]
    fn generated_text_ratio_locked_preserves_user_scale_across_line_edits() {
        let mut layer = ObsLayer {
            id: "text_scaled".into(),
            kind: LayerKind::Text,
            x: 120.0,
            y: 90.0,
            source_width: 200.0,
            source_height: 50.0,
            width: 300.0,
            height: 75.0,
            ratio_locked: true,
            ..ObsLayer::default()
        };

        let rev =
            apply_generated_text_asset(&mut layer, "C:\\gen\\text_scaled.png", 240, 150, true);
        assert_eq!(rev, 1);
        assert_eq!((layer.source_width, layer.source_height), (240.0, 150.0));
        assert!((layer.width - 360.0).abs() < 1e-3);
        assert!((layer.height - 225.0).abs() < 1e-3);
        assert!((layer.width / layer.height - 240.0 / 150.0).abs() < 1e-4);
    }

    #[test]
    fn generated_text_locked_layer_keeps_position_and_display_size() {
        let mut layer = ObsLayer {
            id: "text_locked".into(),
            kind: LayerKind::Text,
            x: 140.0,
            y: 220.0,
            width: 320.0,
            height: 90.0,
            source_width: 320.0,
            source_height: 90.0,
            locked: true,
            ratio_locked: true,
            ..ObsLayer::default()
        };

        let rev =
            apply_generated_text_asset(&mut layer, "C:\\gen\\text_locked.png", 500, 450, true);
        assert_eq!(rev, 1);
        assert_eq!((layer.source_width, layer.source_height), (500.0, 450.0));
        assert_eq!(
            (layer.x, layer.y, layer.width, layer.height),
            (140.0, 220.0, 320.0, 90.0)
        );
    }

    #[test]
    fn legacy_and_missing_color_files_are_repaired_without_resizing_layer() {
        let dir = std::env::temp_dir().join(format!("ttl_repair_{}", std::process::id()));
        let (file, _, _) = render_color_source_png(&dir, "legacy", [0; 4], 128, 128).unwrap();
        let mut profile = fresh_profile();
        profile.scenes[0].layers = vec![ObsLayer {
            id: "legacy".into(),
            kind: LayerKind::Color,
            image_path: file.to_string_lossy().into_owned(),
            source_width: 640.,
            source_height: 360.,
            width: 1150.,
            height: 647.,
            ..Default::default()
        }];
        for _ in 0..2 {
            repair_color_assets(&mut profile, &dir).unwrap();
            assert_eq!(image::image_dimensions(&file).unwrap(), (640, 360));
            let layer = &profile.scenes[0].layers[0];
            assert_eq!((layer.width, layer.height), (1150., 647.));
            std::fs::remove_file(&file).unwrap();
        }
        let _ = std::fs::remove_dir(dir);
    }
    #[test]
    fn generated_asset_rev_increments_monotonically_for_text_and_color() {
        let mut text = ObsLayer {
            id: "text_rev".into(),
            kind: LayerKind::Text,
            width: 200.0,
            height: 60.0,
            source_width: 200.0,
            source_height: 60.0,
            ..ObsLayer::default()
        };
        for expected in 1..=4_u64 {
            let rev = apply_generated_text_asset(&mut text, "C:\\gen\\text_rev.png", 200, 60, true);
            assert_eq!(rev, expected);
            assert_eq!(text.payload["assetRev"], json!(expected));
            assert_eq!(
                text.to_bridge_json()["payload"]["assetRev"],
                json!(expected)
            );
        }

        let mut color = ObsLayer {
            id: "color_rev".into(),
            kind: LayerKind::Color,
            ..ObsLayer::default()
        };
        for expected in 1..=3_u64 {
            let rev = apply_generated_color_asset(&mut color, "C:\\gen\\color_rev.png", 640, 360);
            assert_eq!(rev, expected);
            assert_eq!(color.payload["assetRev"], json!(expected));
        }
    }

    #[test]
    fn build_render_alert_card_params_matches_bridge_rpc_contract() {
        let p = Path::new(r"C:\userdata\generated\alert_1_web_0.png");
        let css = ":root { --card-bg: rgba(250, 248, 242, 0.96); --follow-color: #10B981; }";
        let params = build_render_alert_card_params(&AlertWebRenderInput {
            out_path: p,
            kind: AlertKind::Follow,
            username: "ZallGaming",
            body_text: "New follower! Followed your channel",
            count: 0,
            diamonds: 0,
            light_card: false,
            custom_css: css,
            avatar_data_url: "data:image/png;base64,AAAA",
            bg_image_data_url: "",
            bg_override_rgba: Some([250, 248, 242, 245]),
        });
        assert_eq!(
            params["outPath"],
            r"C:\userdata\generated\alert_1_web_0.png"
        );
        assert_eq!(params["width"], ALERT_BOX_DEFAULT_W);
        assert_eq!(params["height"], ALERT_BOX_DEFAULT_H);
        assert_eq!(params["kind"], "follow");
        assert_eq!(params["badgeText"], "NEW FOLLOWER");
        assert_eq!(params["username"], "ZallGaming");
        assert_eq!(params["bodyText"], "New follower! Followed your channel");
        assert_eq!(params["count"], 1);
        assert_eq!(params["diamonds"], 0);
        assert_eq!(params["lightCard"], false);
        assert_eq!(params["customCss"], css);
        assert_eq!(params["avatarDataUrl"], "data:image/png;base64,AAAA");
        assert_eq!(params["bgImageDataUrl"], "");
        assert_eq!(params["bgOverrideRgba"], json!([250, 248, 242, 245]));

        let gift_params = build_render_alert_card_params(&AlertWebRenderInput {
            out_path: p,
            kind: AlertKind::Gift,
            username: "Nadia",
            body_text: "Sent Rose x5",
            count: 5,
            diamonds: 5,
            light_card: true,
            custom_css: css,
            avatar_data_url: "",
            bg_image_data_url: "",
            bg_override_rgba: None,
        });
        assert_eq!(gift_params["kind"], "gift");
        assert_eq!(gift_params["badgeText"], "GIFT");
        assert_eq!(gift_params["count"], 5);
        assert_eq!(gift_params["diamonds"], 5);
        assert_eq!(gift_params["lightCard"], true);
        assert_eq!(gift_params["bgOverrideRgba"], Value::Null);
    }
}
