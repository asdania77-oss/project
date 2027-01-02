use super::*;
use crate::obs_model::canonical_avatar_key;

fn highlight_message(result: &str) -> &'static str {
    match result {
        "accepted" => "TikTok accepted the highlight. Check LIVE Center after processing.",
        "offline" => "Highlights require an active TikTok LIVE.",
        "unavailable" => "TikTok has not enabled highlights for this account or LIVE.",
        "early" => "Wait until you have been LIVE for 2 minutes.",
        "busy" => "A highlight was just requested. Please wait.",
        "conflict" => {
            "Global highlight shortcut unavailable. Choose another in Settings > Hotkeys."
        }
        "rejected" => "TikTok declined this highlight.",
        _ => "Highlight unconfirmed. Check LIVE Center before trying again.",
    }
}

/// Converts raw internal/OS/IPC error messages into clean user-facing text without exposing
/// internal pipe paths, OS error codes, or raw exit codes in the UI banner.
fn friendly_user_error(raw: &str) -> String {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("named pipe")
        || lower.contains("\\\\.\\pipe\\")
        || lower.contains("bridge process disconnected")
        || lower.contains("bridge exited")
        || lower.contains("bridge is not connected")
    {
        return "Streaming engine failed to connect. Please restart the app.".into();
    }
    if lower.contains("timed out") {
        return "Request timed out. Please try again.".into();
    }
    let cleaned = if let Some(idx) = trimmed.find(" (os error ") {
        trimmed[..idx].trim_end()
    } else {
        trimmed
    };
    if cleaned.is_empty() {
        "Something went wrong. Please try again.".into()
    } else {
        cleaned.to_string()
    }
}

const FULL_VIEWPORT: Rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

// Coordinates in the part of the original viewport left after the user's crop.
// Keep an empty sample distinct from a browser that has not sent its first frame.
fn browser_hit_uv(layer: &ObsLayer, bounds: Rect) -> Rect {
    let sw = layer.source_width.max(1.0);
    let sh = layer.source_height.max(1.0);
    let left = layer.crop_left.clamp(0.0, sw - 1.0);
    let top = layer.crop_top.clamp(0.0, sh - 1.0);
    let right = sw - layer.crop_right.clamp(0.0, sw - left - 1.0);
    let bottom = sh - layer.crop_bottom.clamp(0.0, sh - top - 1.0);
    let map = |p: Pos2| {
        Pos2::new(
            (p.x * sw - left) / (right - left),
            (p.y * sh - top) / (bottom - top),
        )
    };
    let mut uv = Rect::from_min_max(map(bounds.min), map(bounds.max)).intersect(FULL_VIEWPORT);
    if layer.flip_h {
        (uv.min.x, uv.max.x) = (1.0 - uv.max.x, 1.0 - uv.min.x);
    }
    if layer.flip_v {
        (uv.min.y, uv.max.y) = (1.0 - uv.max.y, 1.0 - uv.min.y);
    }
    uv
}

// Only the selected source gets a fallback frame. Canvas picking must still
// pass through an empty browser to the sources underneath it.
fn selected_frame_uv(layer: &ObsLayer, content: Rect) -> Rect {
    if layer.kind == LayerKind::Browser && !content.is_positive() {
        FULL_VIEWPORT
    } else {
        content
    }
}

fn selection_rect(layer: &ObsLayer, uv: Rect) -> Rect {
    Rect::from_min_size(
        Pos2::new(
            layer.x + uv.min.x * layer.width,
            layer.y + uv.min.y * layer.height,
        ),
        Vec2::new(uv.width() * layer.width, uv.height() * layer.height),
    )
}

/// Selection box in canvas coordinates as the layer is actually drawn:
/// the raw selection rect mapped through its Group header's transform
/// (the same transform `flatten_scene_layers` applies for preview/live).
/// Without this, a child of a moved/resized group kept its selection box
/// at the raw stored coordinates while the child itself was drawn offset
/// and scaled by the header. Mapping the raw rect (instead of building
/// one from the displayed layer) also mirrors the uv sub-rect correctly
/// under a flipped parent.
fn displayed_selection_rect(layers: &[ObsLayer], layer: &ObsLayer, uv: Rect) -> Rect {
    let raw = selection_rect(layer, uv);
    match layer_parent_transform(layers, layer) {
        Some(transform) => {
            let rect = transform.map_rect([raw.left(), raw.top(), raw.right(), raw.bottom()]);
            Rect::from_min_max(Pos2::new(rect[0], rect[1]), Pos2::new(rect[2], rect[3]))
        }
        None => raw,
    }
}

impl ActiveCanvasDrag {
    fn start(mut raw_layer: ObsLayer, handle: DragHandle, hit_uv: Rect) -> Self {
        let bounds = selection_rect(&raw_layer, hit_uv);
        raw_layer.x = bounds.left();
        raw_layer.y = bounds.top();
        raw_layer.width = bounds.width();
        raw_layer.height = bounds.height();
        Self {
            layer_id: raw_layer.id.clone(),
            handle,
            last_bridge_push: Instant::now(),
            raw_layer,
            hit_uv,
            cropping: false,
            parent_transform: None,
            needs_scene_sync: false,
        }
    }
}

const CANVAS_RESIZE_HINT: &str = "Drag to resize one side · Shift+Drag keep ratio · Alt+Drag crop";
const CANVAS_RESIZE_NO_CROP_HINT: &str = "Drag to resize one side · Shift+Drag keep ratio";

fn canvas_handle_hint(kind: LayerKind) -> &'static str {
    if kind.supports_crop() {
        CANVAS_RESIZE_HINT
    } else {
        CANVAS_RESIZE_NO_CROP_HINT
    }
}

// Drag and snap the visible box, then invert its transform for the SDK. Never
// resize the browser's viewport or persist a crop based on a transient alert.
#[cfg(test)]
fn drag_selection(
    drag: &mut ActiveCanvasDrag,
    layer: &mut ObsLayer,
    delta: Vec2,
    cw: f32,
    ch: f32,
    shift: bool,
) -> SnapGuides {
    drag_selection_with_threshold(drag, layer, delta, cw, ch, shift, 12.0)
}

fn drag_selection_with_threshold(
    drag: &mut ActiveCanvasDrag,
    layer: &mut ObsLayer,
    delta: Vec2,
    cw: f32,
    ch: f32,
    shift: bool,
    snap_threshold: f32,
) -> SnapGuides {
    // A child of a moved/resized/flipped group is drawn through the
    // header transform, so canvas-space deltas/handles must be converted
    // into the child's stored coordinates or the box would lag/lead the
    // cursor and resize the wrong edge. Snap guides are canvas-space
    // lines while the stored rect is not, so snapping is disabled for
    // transformed children instead of snapping to the wrong place.
    let (handle, delta, snap_threshold) = match drag.parent_transform {
        Some(transform) => (
            transform.child_handle(drag.handle),
            transform.canvas_delta_to_child(delta),
            0.0,
        ),
        None => (drag.handle, delta, snap_threshold),
    };
    if drag.cropping {
        layer.drag_media_crop(handle, delta);
        return SnapGuides::default();
    }
    let uv = drag.hit_uv;
    let preserve_aspect = crate::obs_model::canvas_resize_preserves_aspect(shift);
    // The canvas handle was already checked against the layer's lock at
    // drag start; under a flipped parent the stored handle is mirrored
    // and would fail that same check, sticking the drag. Unlock for the
    // step (the anchored canvas edge still stays fixed) and restore.
    let was_locked = layer.locked;
    if drag.parent_transform.is_some() {
        layer.locked = false;
    }
    let guides = apply_drag_step(
        &mut drag.raw_layer,
        layer,
        handle,
        delta,
        Vec2::new(cw, ch),
        snap_threshold,
        preserve_aspect,
    );
    if uv != FULL_VIEWPORT {
        layer.width /= uv.width();
        layer.height /= uv.height();
        if !layer.locked {
            layer.x -= uv.min.x * layer.width;
            layer.y -= uv.min.y * layer.height;
        }
    }
    layer.locked = was_locked;
    guides
}

impl ActiveTransitionAnim {
    fn start_deadline(&self) -> Instant {
        self.created_at + Duration::from_secs(5)
    }

    fn progress(&self, now: Instant) -> f32 {
        // An evicted image may take longer to decode than the entire fade.
        // Keep the outgoing texture until upload; never show it indefinitely
        // if an unavailable capture fails to produce its first frame.
        let deadline = self.start_deadline();
        let start = self.started_at.map_or(deadline, |t| t.min(deadline));
        let duration = Duration::from_millis(u64::from(self.duration_ms.max(50)));
        (now.saturating_duration_since(start).as_secs_f32() / duration.as_secs_f32()).min(1.0)
    }

    fn request_next_frame(&self, ctx: &egui::Context) {
        // The worker wakes the UI on upload. Don't spin during a cold decode.
        if self.started_at.is_none()
            && let Some(delay) = self.start_deadline().checked_duration_since(Instant::now())
        {
            ctx.request_repaint_after(delay);
        } else {
            ctx.request_repaint();
        }
    }
}

pub(super) fn paint_stage_with_transition(
    painter: &egui::Painter,
    stage_rect: Rect,
    from_tex: Option<&TextureHandle>,
    to_tex: Option<&TextureHandle>,
    composite: TransitionComposite,
) {
    let tr_painter = painter.with_clip_rect(stage_rect);
    let draw_surface = |draw: TransitionLayerDraw, tex: Option<&TextureHandle>| {
        let a = (draw.alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        if a == 0 {
            return;
        }
        if let Some(t) = tex {
            tr_painter.image(
                t.id(),
                draw.rect,
                draw.uv,
                Color32::from_rgba_unmultiplied(255, 255, 255, a),
            );
        } else {
            tr_painter.rect_filled(
                draw.rect,
                CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(BG_CANVAS.r(), BG_CANVAS.g(), BG_CANVAS.b(), a),
            );
        }
    };

    if let Some(from_draw) = composite.from {
        draw_surface(from_draw, from_tex);
    }
    if let Some(to_draw) = composite.to {
        draw_surface(to_draw, to_tex);
    }
    if let Some(([r, g, b], alpha)) = composite.overlay_color {
        let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        if a > 0 {
            tr_painter.rect_filled(
                stage_rect,
                CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(r, g, b, a),
            );
        }
    }
}

fn finish_live_room(client: &BridgeClient, room_id: &str) -> Result<(), String> {
    client.call(
        "webcast.finishRoom",
        json!({ "roomId": room_id }),
        Duration::from_secs(6),
    )?;
    Ok(())
}

fn stop_broadcast_output(
    client: &BridgeClient,
    stream_id: &str,
    room_id: &str,
) -> Result<(), String> {
    let stopped = client.call(
        "mediasdk.stopStream",
        json!({ "streamId": stream_id }),
        Duration::from_secs(6),
    );
    // A failed encoder stop must not leave the server-side room open.
    finish_live_room(client, room_id)?;
    stopped.map(|_| ())
}

fn appended_feed_items(feed: &LiveFeedState, added: usize) -> std::ops::Range<usize> {
    // Each insertion can also evict an item from the front of the bounded feed.
    let len = feed.items.len();
    len.saturating_sub(added)..len
}

/// Delay before each reconnect attempt, in milliseconds. The first one is immediate.
const RECONNECT_BACKOFF_MS: [u64; 3] = [0, 2_000, 5_000];

// Cancellation belongs to the Stop handler, even if an earlier attempt failed.
fn retry_reconnect<T, E>(
    stop: &AtomicBool,
    mut prepare_retry: impl FnMut(usize, u64),
    mut start: impl FnMut() -> Result<T, E>,
) -> Option<Result<T, E>> {
    for (index, delay) in RECONNECT_BACKOFF_MS.into_iter().enumerate() {
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        if index > 0 {
            prepare_retry(index + 1, delay);
            if stop.load(Ordering::SeqCst) {
                return None;
            }
        }
        let result = start();
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        if result.is_ok() || index + 1 == RECONNECT_BACKOFF_MS.len() {
            return Some(result);
        }
    }
    None
}

fn sleep_unless_stopped(stop: &AtomicBool, total_ms: u64) {
    let mut left = total_ms;
    while left > 0 && !stop.load(Ordering::SeqCst) {
        let step = left.min(250);
        thread::sleep(Duration::from_millis(step));
        left -= step;
    }
}

// Preview and Program can upload the same Arc. Keep one reference so it
// becomes unique once the renderer releases both texture updates.
fn track_frame(frames: &mut Vec<Arc<ColorImage>>, image: &Arc<ColorImage>) {
    if frames.len() < 4 && !frames.iter().any(|old| Arc::ptr_eq(old, image)) {
        frames.push(image.clone());
    }
}

thread_local! {
    static IN_FLIGHT: std::cell::RefCell<Vec<Arc<ColorImage>>> = const {
        std::cell::RefCell::new(Vec::new())
    };
}

// A paused preview has no next upload to reclaim renderer references.
pub(super) fn release_upload_frames() {
    IN_FLIGHT.with_borrow_mut(|frames| frames.clear());
}

/// Reuses the GPU storage of a same-sized texture. `TextureHandle::set` makes
/// the driver allocate a whole new image for every preview frame.
fn upload_frame(
    ctx: &egui::Context,
    slot: &mut Option<TextureHandle>,
    name: &str,
    image: Arc<ColorImage>,
    options: TextureOptions,
) {
    IN_FLIGHT.with_borrow_mut(|frames| {
        let mut i = 0;
        while i < frames.len() {
            if Arc::strong_count(&frames[i]) == 1 {
                if let Some(done) = Arc::into_inner(frames.swap_remove(i)) {
                    recycle_frame_buffer(done.pixels);
                }
            } else {
                i += 1;
            }
        }
        track_frame(frames, &image);
    });
    let image = egui::ImageData::Color(image);
    match slot {
        Some(texture) if texture.size() == image.size() => {
            texture.set_partial([0, 0], image, options);
        }
        Some(texture) => texture.set(image, options),
        None => *slot = Some(ctx.load_texture(name, image, options)),
    }
}

impl StudioLiteApp {
    pub(super) fn start_recording(&mut self) {
        let Some(client) = self.bridge.clone() else {
            self.error_banner = Some("Studio is still starting.".into());
            return;
        };
        let prog_layers = self.available_layers(self.program_scene_idx_safe());
        if !prog_layers.iter().any(|l| l.visible) {
            self.error_banner = Some("Add a visible source before recording.".into());
            return;
        }
        self.busy_label = Some("Starting recording...".into());
        self.error_banner = None;
        let width = self.profile.width;
        let height = self.profile.height;
        let bitrate = if self.profile.record_bitrate_kbps > 0 {
            self.profile.record_bitrate_kbps
        } else {
            self.profile.bitrate_kbps.max(8000)
        };
        let audio_bitrate = self.profile.audio_bitrate_kbps;
        let video_codec = self.profile.video_codec_name.clone();
        let out_dir = self.profile.record_output_dir.clone();
        let format = self.profile.record_format.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let mut params = json!({
                "width": width,
                "height": height,
                "bitrateKbps": bitrate,
                "audioBitrateKbps": audio_bitrate,
                "videoCodec": video_codec,
                "audioCodec": "FDK_AAC",
                "format": format,
            });
            if !out_dir.trim().is_empty()
                && let Some(obj) = params.as_object_mut()
            {
                obj.insert("outputDir".into(), Value::String(out_dir));
            }
            match client.call("mediasdk.startRecording", params, Duration::from_secs(15)) {
                Ok(raw) => {
                    let sid = raw["streamId"].as_str().unwrap_or("").to_string();
                    let path = raw["outputPath"].as_str().unwrap_or("").to_string();
                    if raw["started"] != true || sid.is_empty() || path.is_empty() {
                        let _ = tx.send(WorkerMsg::Error(
                            "Recording start was not confirmed.".into(),
                        ));
                        return;
                    }
                    let _ = tx.send(WorkerMsg::RecordingStarted {
                        stream_id: sid,
                        output_path: path,
                    });
                }
                Err(err) => {
                    let _ = tx.send(WorkerMsg::Error(format!(
                        "Could not start recording: {err}"
                    )));
                }
            }
        });
    }

    pub(super) fn stop_recording(&mut self) {
        let Some(client) = self.bridge.clone() else {
            self.clear_recording_state();
            self.error_banner = Some("Recording interrupted. The file may be incomplete.".into());
            return;
        };
        self.busy_label = Some("Stopping recording...".into());
        let tx = self.tx.clone();
        thread::spawn(move || {
            let res = client.call("mediasdk.stopRecording", json!({}), Duration::from_secs(10));
            let saved = res.and_then(|v| {
                v["outputPath"]
                    .as_str()
                    .filter(|path| v["stopped"] == true && !path.is_empty())
                    .map(str::to_owned)
                    .ok_or_else(|| "Recording was not finalized.".to_owned())
            });
            let _ = tx.send(WorkerMsg::RecordingStopped(saved));
        });
    }

    pub(super) fn start_live_broadcast(&mut self) {
        if !self.mediasdk_ready {
            self.error_banner =
                Some("The media engine is not ready. Restart TikTok Rust Lite.".into());
            return;
        }
        if !self.check_staged_runtime_version_guard(None) {
            if let Some(ref msg) = self.runtime_version_unsupported {
                self.error_banner = Some(msg.clone());
            }
            self.show_unsupported_runtime_modal = true;
            return;
        }
        let Some(client) = self.bridge.clone() else {
            self.error_banner = Some("Studio is still starting.".into());
            return;
        };
        if !self.logged_in {
            self.show_account_modal = true;
            self.error_banner = Some("Sign in before going live.".into());
            return;
        }
        if self.active_scene().layers.is_empty() {
            self.error_banner = Some("Add a source before going live.".into());
            return;
        }

        self.save_profile();

        let title = self.profile.room_title.clone();
        let game_tag_id = self.profile.game_tag_id.trim().to_string();
        let is_game_topic = self.profile.is_game_topic;
        let width = self.profile.width;
        let height = self.profile.height;
        let is_portrait = height > width;
        let fps = self.profile.fps;
        let bitrate_kbps = self.profile.bitrate_kbps;
        let audio_bitrate_kbps = self.profile.audio_bitrate_kbps;
        // GPU must do the encoding work: a saved software (CPU) encoder
        // selection pins the CPU at 100% while the GPU idles, so when a
        // hardware H.264 encoder exists (NVENC/QSV/AMF) it wins and the
        // profile is corrected for next time.
        if matches!(
            self.profile.video_codec_name.trim().to_ascii_uppercase().as_str(),
            "BYTEVC0" | "H264_SW" | "SOFTWARE" | "CPU" | "X264"
        ) && let Some(gpu) = self.catalog.gpu_h264().map(|e| e.name.clone())
        {
            self.profile.select_video_encoder(&gpu);
            self.save_profile();
        }
        let video_codec_name = self.profile.video_codec_name.clone();
        let preview_enabled = self.profile.preview_enabled;
        let compact_preview = self.profile.low_power_preview;
        let uid = self.uid.clone();
        let auto_adapt_on = self.profile.auto_adapt_enabled;

        let prog_idx = self.program_scene_idx_safe();
        let prog_scene_id = self
            .profile
            .scenes
            .get(prog_idx)
            .map(|s| s.id.clone())
            .unwrap_or_else(|| format!("scene_{prog_idx}"));
        let transition_json = self.transition_bridge_json();
        let flat_live_layers = self.available_layers(prog_idx);
        let layers_json: Vec<Value> = flat_live_layers
            .iter()
            .map(ObsLayer::to_bridge_json)
            .collect();
        let audios_json: Vec<Value> = self
            .profile
            .audio_channels
            .iter()
            .map(ObsAudioChannel::to_bridge_json)
            .collect();

        self.clear_active_boost();
        let active_boost_shared = Arc::clone(&self.active_boost_shared);
        let stop_flag = Arc::new(AtomicBool::new(false));
        self.live_stop_flag = Some(Arc::clone(&stop_flag));
        self.busy_label = Some("Connecting...".into());
        self.error_banner = None;

        let tx = self.tx.clone();
        thread::spawn(move || {
            let native_windows = native_capture_candidates(&layers_json);
            if let Err(e) = client.call(
                "mediasdk.syncObsScene",
                json!({
                    "sceneId": prog_scene_id,
                    "prepareLive": true,
                    "nativeWindows": native_windows,
                    "transition": transition_json,
                    "width": width,
                    "height": height,
                    "fps": fps,
                    "previewEnabled": preview_enabled,
                    "compactPreview": compact_preview,
                    "layers": layers_json,
                    "audioChannels": audios_json,
                }),
                Duration::from_secs(30),
            ) {
                let _ = tx.send(WorkerMsg::Error(format!("Scene sync failed: {e}")));
                return;
            }

            if stop_flag.load(Ordering::SeqCst) {
                return;
            }
            let room_resp = match client.call(
                "webcast.createRoom",
                build_create_room_params(&title, is_game_topic, &game_tag_id),
                Duration::from_secs(25),
            ) {
                Ok(r) => r,
                Err(e) => {
                    // A timed-out response can still create a room in the bridge.
                    let _ = finish_live_room(&client, "");
                    let _ = tx.send(WorkerMsg::Error(format!("Could not create live room: {e}")));
                    return;
                }
            };

            let status_code = room_resp["status_code"].as_i64().unwrap_or(-1);
            if status_code != 0 {
                let prompt = room_resp["data"]["prompts"]
                    .as_str()
                    .or_else(|| room_resp["data"]["message"].as_str())
                    .unwrap_or("Live access required on this account.");
                let _ = tx.send(WorkerMsg::Error(format!(
                    "Live room rejected ({status_code}): {prompt}"
                )));
                return;
            }

            let room_data = &room_resp["data"];
            let room_id = parse_json_id(&room_data["id_str"]);
            if stop_flag.load(Ordering::SeqCst) {
                let _ = finish_live_room(&client, &room_id);
                return;
            }
            let stream_id = room_data["stream_id_str"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or(&room_id)
                .to_string();
            let primary_push = room_data["stream_url"]["push_urls"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let fallback_rtmp = room_data["stream_url"]["rtmp_push_url"]
                .as_str()
                .unwrap_or("")
                .to_string();
            let url_params = room_data["stream_url"]["rtmp_push_url_params"]
                .as_str()
                .unwrap_or("{}")
                .to_string();
            let net_mode = room_data["net_mode"].as_i64().unwrap_or(0) as i32;

            let target_url_for_dns = if !primary_push.is_empty() {
                &primary_push
            } else {
                &fallback_rtmp
            };
            let mut cdn_ips = String::new();
            if let Ok((host, dns_req_json)) = build_http_dns_request(target_url_for_dns, &[])
                && let Ok(dns_resp) = client.call(
                    "webcast.httpDnsSelect",
                    json!({ "requestJson": dns_req_json }),
                    Duration::from_secs(6),
                )
                && let Some(arr) = dns_resp["Result"]["NodeInfos"][&host].as_array()
            {
                let ips: Vec<&str> = arr.iter().filter_map(|item| item["IP"].as_str()).collect();
                cdn_ips = ips.join(";");
            }

            let stream_cfg = match build_start_stream_config(&StartStreamInput {
                stream_id: stream_id.clone(),
                room_id: room_id.clone(),
                uid,
                now_ms: now_unix_ms(),
                primary_push_url: primary_push,
                fallback_rtmp_url: fallback_rtmp,
                rtmp_push_url_params: url_params.clone(),
                bitrate_kbps,
                audio_bitrate_kbps,
                audio_codec_name: "FDK_AAC".into(),
                width,
                height,
                is_game_topic,
                net_mode,
                cdn_ips,
            }) {
                Ok(c) => c,
                Err(e) => {
                    let _ = finish_live_room(&client, &room_id);
                    let _ = tx.send(WorkerMsg::Error(e));
                    return;
                }
            };

            let rtp_token_map = serde_json::from_str::<Value>(&url_params)
                .ok()
                .and_then(|v| {
                    if v["PushBase"]["support_low_latency"]
                        .as_bool()
                        .unwrap_or(false)
                        && !v["PushBase"]["rtp_token_map"].is_null()
                    {
                        Some(v["PushBase"]["rtp_token_map"].to_string())
                    } else {
                        None
                    }
                });

            let mut start_stream_payload = json!({
                "roomId": room_id,
                "width": width,
                "height": height,
                "fps": fps,
                "videoCodecName": video_codec_name,
                "bitrateKbps": bitrate_kbps,
                "audioBitrateKbps": audio_bitrate_kbps,
                "isGameTopic": is_game_topic,
                "streamConfig": stream_cfg,
            });
            if let Some(rtp_map) = rtp_token_map {
                start_stream_payload["rtpTokenMap"] = Value::String(rtp_map);
            }

            if stop_flag.load(Ordering::SeqCst) {
                let _ = finish_live_room(&client, &room_id);
                return;
            }
            let start_resp = match client.call(
                "mediasdk.startStream",
                start_stream_payload.clone(),
                Duration::from_secs(30),
            ) {
                Ok(v) if v["started"] == true && v["streamId"] == stream_id => v,
                Ok(_) => {
                    let _ = stop_broadcast_output(&client, &stream_id, &room_id);
                    let _ = tx.send(WorkerMsg::Error("Stream start was not confirmed.".into()));
                    return;
                }
                Err(e) => {
                    let _ = finish_live_room(&client, &room_id);
                    let _ = tx.send(WorkerMsg::Error(format!("Could not start stream: {e}")));
                    return;
                }
            };
            if stop_flag.load(Ordering::SeqCst) {
                let _ = stop_broadcast_output(&client, &stream_id, &room_id);
                return;
            }
            optimize_bridge_response_pids(&start_resp);

            let _ = tx.send(WorkerMsg::LiveStarted {
                room_id: room_id.clone(),
                stream_id: stream_id.clone(),
            });

            let started = Instant::now();
            let mut cur_w = width;
            let mut cur_h = height;
            let mut cur_fps = fps;
            let mut cur_br = bitrate_kbps;
            let mut adapt_stress_streak: u32 = 0;
            let mut last_reconfig_at = Instant::now() - Duration::from_secs(60);
            let mut last_ping_at = Instant::now() - Duration::from_secs(10);
            let mut last_resync_at = Instant::now() - Duration::from_secs(60);
            let mut sync_monitor = StreamSyncMonitor::default();

            while !stop_flag.load(Ordering::SeqCst) && client.is_connected() {
                thread::sleep(Duration::from_secs(3));
                if stop_flag.load(Ordering::SeqCst) {
                    break;
                }

                if last_ping_at.elapsed() >= Duration::from_secs(5) {
                    last_ping_at = Instant::now();
                    let t0 = now_unix_ms();
                    let ping_res = client.call(
                        "webcast.pingAnchor",
                        json!({ "roomId": room_id, "streamId": stream_id, "status": 2 }),
                        Duration::from_secs(8),
                    );
                    let t1 = now_unix_ms();
                    let _clock_diff = ping_res
                        .ok()
                        .and_then(|r| r["extra"]["now"].as_i64())
                        .and_then(|srv_now| compute_clock_offset_ms(t0, t1, srv_now).ok())
                        .unwrap_or(0);
                }

                let stats = client.call(
                    "mediasdk.getStats",
                    json!({ "streamId": stream_id }),
                    Duration::from_secs(6),
                );
                if stop_flag.load(Ordering::SeqCst) {
                    break;
                }
                let elapsed = started.elapsed().as_secs();
                let output = (cur_w, cur_h, cur_fps, cur_br);
                if let Ok(stats) = stats {
                    let is_streaming_now = stats["isStreaming"].as_bool().unwrap_or(true);
                    let last_err = stats["lastStreamError"]
                        .as_str()
                        .map(str::trim)
                        .unwrap_or("");
                    let rtmp = &stats["rtmp"];
                    let perf = &stats["perf"];
                    let send_br = rtmp["sendBitrate"].as_f64().unwrap_or(0.0);
                    let enc_fps = rtmp["videoEncFps"].as_f64().unwrap_or(0.0);
                    let drops = parse_json_i64(&rtmp["totalDrops"]).max(0);
                    let delay_ms = parse_json_i64(&rtmp["packageDelayMs"]).max(0);

                    let action = sync_monitor.evaluate(
                        is_streaming_now,
                        delay_ms,
                        send_br,
                        enc_fps,
                        last_resync_at.elapsed().as_secs(),
                        last_err,
                    );
                    let _ = tx.send(WorkerMsg::LiveSample(diagnostics::Sample::new(
                        elapsed, output, &stats, &action,
                    )));
                    match action {
                        StreamSyncAction::SetAbrOffset(offset) => {
                            let _ = client.call(
                                "mediasdk.setAbrConfig",
                                json!({ "streamId": stream_id, "offset": offset }),
                                Duration::from_secs(4),
                            );
                        }
                        StreamSyncAction::ResyncStream { reason, .. } => {
                            let _ = tx.send(WorkerMsg::StreamSyncState(Some(format!(
                                "Syncing ({reason})..."
                            ))));
                            let _ = client.call(
                                "mediasdk.stopStream",
                                json!({ "streamId": stream_id }),
                                Duration::from_secs(6),
                            );
                            thread::sleep(Duration::from_millis(350));
                            if stop_flag.load(Ordering::SeqCst) {
                                let _ = tx.send(WorkerMsg::StreamSyncState(None));
                                break;
                            }
                            let mut retry_payload = start_stream_payload.clone();
                            retry_payload["width"] = json!(cur_w);
                            retry_payload["height"] = json!(cur_h);
                            retry_payload["fps"] = json!(cur_fps);
                            retry_payload["bitrateKbps"] = json!(cur_br);
                            let outcome = retry_reconnect(
                                &stop_flag,
                                |attempt, delay| {
                                    let _ = tx.send(WorkerMsg::StreamSyncState(Some(format!(
                                        "Reconnecting (attempt {} of {})...",
                                        attempt,
                                        RECONNECT_BACKOFF_MS.len()
                                    ))));
                                    let _ = client.call(
                                        "mediasdk.stopStream",
                                        json!({ "streamId": stream_id }),
                                        Duration::from_secs(6),
                                    );
                                    sleep_unless_stopped(&stop_flag, delay);
                                },
                                || {
                                    client.call(
                                        "mediasdk.startStream",
                                        retry_payload.clone(),
                                        Duration::from_secs(20),
                                    )
                                },
                            );
                            match outcome {
                                Some(Ok(resp)) => {
                                    optimize_bridge_response_pids(&resp);
                                    sync_monitor.record_resync_attempt(true);
                                    last_resync_at = Instant::now();
                                    let _ = tx.send(WorkerMsg::StreamSyncState(None));
                                    continue;
                                }
                                None => {
                                    let _ = tx.send(WorkerMsg::StreamSyncState(None));
                                    break;
                                }
                                Some(Err(err)) => {
                                    sync_monitor.record_resync_attempt(false);
                                    let _ = tx.send(WorkerMsg::StreamSyncState(None));
                                    stop_flag.store(true, Ordering::SeqCst);
                                    let _ = stop_broadcast_output(&client, &stream_id, &room_id);
                                    let _ = tx.send(WorkerMsg::LiveDropped(format!(
                                        "Auto-sync reconnect failed after {} attempts: {err}",
                                        RECONNECT_BACKOFF_MS.len()
                                    )));
                                    break;
                                }
                            }
                        }
                        StreamSyncAction::GiveUpDisconnect(drop_err) => {
                            let _ = tx.send(WorkerMsg::StreamSyncState(None));
                            stop_flag.store(true, Ordering::SeqCst);
                            let _ = stop_broadcast_output(&client, &stream_id, &room_id);
                            let _ = tx.send(WorkerMsg::LiveDropped(drop_err));
                            break;
                        }
                        StreamSyncAction::None => {}
                    }

                    let cpu_pct = perf["cpuRate"].as_f64().unwrap_or(0.0);
                    let mem_pct = perf["memRate"].as_f64().unwrap_or(0.0);
                    let gpu_pct = perf["gpuRate"].as_f64().unwrap_or(0.0);
                    let fps_ratio = if cur_fps > 0 && enc_fps > 0.0 {
                        (enc_fps / (cur_fps as f64)).clamp(0.0, 1.0)
                    } else {
                        1.0
                    };

                    let mut applied_adapt = None;
                    let genuinely_stressed = is_live_stream_genuinely_stressed(
                        enc_fps, cur_fps, cpu_pct, send_br, cur_br,
                    );
                    if genuinely_stressed {
                        adapt_stress_streak = adapt_stress_streak.saturating_add(1);
                    } else {
                        adapt_stress_streak = 0;
                    }
                    // Require 4 consecutive stressed 3s samples (~12s sustained encoder/CPU/network drop)
                    // plus 45s cooldown so transient 3D shader spikes never recreate the NVENC pipeline.
                    if auto_adapt_on
                        && adapt_stress_streak >= 4
                        && last_reconfig_at.elapsed() >= Duration::from_secs(45)
                        && let Ok(decision) = evaluate_auto_adapt(&LiveHealthMetrics {
                            cpu_usage: cpu_pct / 100.0,
                            memory_usage: mem_pct / 100.0,
                            gpu3d_usage: if enc_fps > 0.5 && enc_fps >= (cur_fps as f64) * 0.82 {
                                0.50
                            } else {
                                gpu_pct / 100.0
                            },
                            render_no_stutter_ratio: fps_ratio,
                            encode_no_stutter_ratio: fps_ratio,
                            push_no_stutter_ratio: if send_br > 0.0 { 1.0 } else { 0.95 },
                            current_width: cur_w,
                            current_height: cur_h,
                            current_fps: cur_fps,
                            current_bitrate_kbps: cur_br,
                            is_portrait,
                        })
                        && decision.action == "downgrade"
                    {
                        let reconfigured = client.call(
                            "mediasdk.reconfigVideo",
                            json!({
                                "streamId": stream_id,
                                "width": decision.width,
                                "height": decision.height,
                                "fps": decision.fps,
                                "reason": decision.reason,
                                "abrStrategy": decision.abr_strategy,
                            }),
                            Duration::from_secs(8),
                        );
                        if reconfigured.is_ok() {
                            cur_w = decision.width;
                            cur_h = decision.height;
                            cur_fps = decision.fps;
                            cur_br = decision.bitrate_kbps;
                            applied_adapt = Some(decision);
                        }
                        adapt_stress_streak = 0;
                        last_reconfig_at = Instant::now();
                    }

                    let _ = tx.send(WorkerMsg::TelemetryTick {
                        send_bitrate_kbps: send_br,
                        enc_fps,
                        total_drops: drops,
                        delay_ms,
                        cpu_percent: cpu_pct,
                        gpu_percent: gpu_pct,
                        adapt: applied_adapt,
                    });
                } else {
                    let _ = tx.send(WorkerMsg::LiveSample(diagnostics::Sample::new(
                        elapsed,
                        output,
                        &Value::Null,
                        &StreamSyncAction::None,
                    )));
                }

                if !stop_flag.load(Ordering::SeqCst) {
                    let active_task = active_boost_shared.lock().ok().and_then(|g| {
                        g.as_ref().and_then(|h| {
                            if !h.task_id.is_empty() && now_unix_secs() < h.end_time {
                                Some(h.task_id.clone())
                            } else {
                                None
                            }
                        })
                    });
                    if let Some(task_id) = active_task
                        && let Ok(boost_res) = client.call(
                            "webcast.getBoostedUsers",
                            json!({ "roomId": room_id, "taskId": task_id }),
                            Duration::from_secs(6),
                        )
                        && boost_res["ok"].as_bool().unwrap_or(false)
                    {
                        let count = parse_json_i64(&boost_res["boostedUsers"]).max(0);
                        let _ = tx.send(WorkerMsg::BoostedUsersUpdated(count));
                    }
                }
            }
        });
    }

    pub(super) fn stop_live_broadcast(&mut self) {
        if let Some(flag) = self.live_stop_flag.take() {
            flag.store(true, Ordering::SeqCst);
        }
        let Some(client) = self.bridge.clone() else {
            self.clear_live_state();
            self.error_banner = Some("Could not confirm the end of the LIVE room.".into());
            return;
        };
        let room_id = self.active_room_id.clone();
        let stream_id = self.active_stream_id.clone();
        self.busy_label = Some("Stopping...".into());
        let tx = self.tx.clone();
        thread::spawn(move || {
            let msg = match stop_broadcast_output(&client, &stream_id, &room_id) {
                Ok(()) => WorkerMsg::LiveStopped,
                Err(err) => WorkerMsg::LiveDropped(format!("Could not confirm LIVE stop: {err}")),
            };
            let _ = tx.send(msg);
        });
    }

    pub(super) fn shutdown_outputs_and_bridge(&mut self) {
        if self.is_live {
            self.live_report
                .finish_session(&self.live_feed, None, &self.project_root, false);
        }
        let live_worker = self.live_stop_flag.take();
        if let Some(flag) = &live_worker {
            flag.store(true, Ordering::SeqCst);
        }
        let Some(client) = self.bridge.take() else {
            return;
        };
        // on_exit cannot rely on another frame to process a worker reply. Finish
        // even while connecting, when the room ID may still be known only to JS.
        if (live_worker.is_some() || !self.active_room_id.is_empty())
            && let Err(err) = finish_live_room(&client, &self.active_room_id)
        {
            eprintln!(
                "Could not confirm LIVE room closure: {}",
                friendly_user_error(&err)
            );
        }
        if self.is_recording
            && let Err(err) =
                client.call("mediasdk.stopRecording", json!({}), Duration::from_secs(6))
        {
            eprintln!(
                "Could not finalize recording: {}",
                friendly_user_error(&err)
            );
        }
        client.shutdown();
    }

    fn clear_recording_state(&mut self) {
        self.is_recording = false;
        self.record_started_at = None;
        self.active_record_stream_id.clear();
        self.record_output_path.clear();
    }

    fn clear_live_state(&mut self) {
        // Stop the chat WebSocket too; otherwise it reconnects forever
        // after live ends and its events are discarded.
        if self.is_live || !self.active_room_id.is_empty() {
            if let Some(client) = self.bridge.clone() {
                thread::spawn(move || {
                    let _ = client.call("im.stop", json!({}), Duration::from_secs(5));
                });
            }
        }
        if let Some(flag) = self.live_stop_flag.take() {
            flag.store(true, Ordering::SeqCst);
        }
        self.is_live = false;
        self.live_started_at = None;
        self.active_room_id.clear();
        self.active_stream_id.clear();
        self.telemetry_bitrate_kbps = 0.0;
        self.telemetry_fps = 0.0;
        self.telemetry_delay_ms = 0;
        self.telemetry_drops = 0;
        self.telemetry_cpu_pct = 0.0;
        self.telemetry_gpu_pct = 0.0;
        self.health_ticks = 0;
        self.health_prev_drops = None;
        self.health_drop_delta = 0;
        self.stream_sync_status = None;
        self.live_chat_sending = false;
        self.live_feed.connected = false;
        self.live_feed.transport.clear();
        self.clear_active_boost();
        self.avatar_failed.clear();
        // Reclaim transient viewer avatar textures & raw buffers that are no longer visible
        // in the retained feed or host header, then advise Windows to trim idle pages.
        let keep: HashSet<String> = self
            .live_feed
            .items
            .iter()
            .filter(|it| !it.avatar_url.is_empty())
            .map(|it| canonical_avatar_key(&it.avatar_url).to_string())
            .chain(
                (!self.host_avatar_url.is_empty())
                    .then(|| canonical_avatar_key(&self.host_avatar_url).to_string()),
            )
            .collect();
        self.avatar_textures.retain(|k, _| keep.contains(k));
        self.avatar_textures.shrink_to_fit();
        self.avatar_raw_images.retain(|k, _| keep.contains(k));
        self.avatar_raw_images.shrink_to_fit();
        self.avatar_lru.retain(|k| keep.contains(k));
        self.avatar_lru.shrink_to_fit();
        trim_process_working_set();
    }

    fn output_disconnected(&mut self, bridge_lost: bool) {
        self.browser_bounds.clear();
        if bridge_lost {
            self.bridge = None;
            self.ttnet_ready = false;
            self.metasec_ready = false;
        }
        self.busy_label = None;
        self.mediasdk_ready = false;
        self.scene_synced_once = false;
        self.audio_peaks.clear();
        if self.is_live {
            self.live_report.finish_session(
                &self.live_feed,
                Some("Media engine disconnected."),
                &self.project_root,
                self.auto_screenshot_path.is_none(),
            );
        }
        self.clear_live_state();
        self.error_banner = Some(if self.is_recording {
            self.clear_recording_state();
            "Media engine disconnected. The recording may be incomplete. Restart TikTok Rust Lite."
                .into()
        } else {
            "Media engine disconnected. Restart TikTok Rust Lite.".into()
        });
    }

    fn show_preview_frame(&mut self, ctx: &egui::Context, img: Arc<ColorImage>) {
        let tex_opts =
            if Some((img.width() as u32, img.height() as u32)) == self.last_stage_phys_size {
                TextureOptions::NEAREST
            } else {
                TextureOptions::LINEAR
            };
        let name = if self.preview_tex_slot == 0 {
            "obs_live_canvas_0"
        } else {
            "obs_live_canvas_1"
        };
        upload_frame(ctx, &mut self.preview_texture, name, img, tex_opts);
        if let Some(tr) = &mut self.active_transition
            && !tr.target_program
            && tr.started_at.is_none()
        {
            tr.started_at = Some(Instant::now());
        }
    }

    fn show_program_frame(&mut self, ctx: &egui::Context, img: Arc<ColorImage>) {
        let tex_opts =
            if Some((img.width() as u32, img.height() as u32)) == self.last_stage_phys_size {
                TextureOptions::NEAREST
            } else {
                TextureOptions::LINEAR
            };
        let name = if self.program_tex_slot == 0 {
            "obs_program_canvas_0"
        } else {
            "obs_program_canvas_1"
        };
        upload_frame(ctx, &mut self.program_preview_texture, name, img, tex_opts);
        if let Some(tr) = &mut self.active_transition
            && tr.target_program
            && tr.started_at.is_none()
        {
            tr.started_at = Some(Instant::now());
        }
    }

    pub(super) fn drain_worker_messages(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                WorkerMsg::BridgeReady { client, ping, auth } => {
                    self.ttnet_ready = ping["ttnetReady"].as_bool().unwrap_or(false);
                    self.metasec_ready = ping["metaSecReady"].as_bool().unwrap_or(false);
                    self.engine_version = read_staged_package_json_version(&self.project_root)
                        .or_else(|| staged_runtime_version(&self.project_root));
                    self.engine_standalone = is_standalone_runtime_ready(&self.project_root);
                    if !self.hub.camera_busy {
                        self.hub.camera_active =
                            studio_core::engine_updater::is_camera_installed(&self.project_root);
                    }
                    self.engine_bootstrap_open = false;
                    let bridge_ready_ver = client
                        .ready_version()
                        .or_else(|| ping["version"].as_str().map(str::to_string));
                    self.check_staged_runtime_version_guard(bridge_ready_ver.as_deref());
                    self.bridge = Some(client);
                    if !self.wish_session.cache_misses.is_empty() {
                        self.wish_session.cache_misses.clear();
                        self.invalidate_visible_wishes();
                    }
                    if let Some(auth_val) = auth {
                        self.apply_auth_json(&auth_val);
                    }
                    self.fetch_game_tags();
                    if self.logged_in && !self.boost_cards_fetched_session {
                        self.fetch_boost_cards(false);
                    }
                    self.busy_label = Some("Loading devices...".into());
                }
                WorkerMsg::AuthUpdated(auth) => {
                    self.apply_auth_json(&auth);
                    self.busy_label = None;
                    if self.logged_in {
                        self.qr_texture = None;
                        self.qr_token = None;
                        self.qr_client_secret.clear();
                        self.qr_scan_status.clear();
                        self.show_account_modal = false;
                        if !self.game_tags_fetched_session {
                            self.fetch_game_tags();
                        }
                        if !self.boost_cards_fetched_session {
                            self.fetch_boost_cards(false);
                        }
                    }
                }
                WorkerMsg::QrReady {
                    qr_url,
                    qr_png_base64,
                    token,
                    client_secret,
                } => {
                    self.busy_label = None;
                    self.qr_texture = if qr_url.starts_with("http") {
                        render_qr_texture(ctx, &qr_url)
                    } else if let Some(png_bytes) = decode_base64_bytes(&qr_png_base64)
                        && let Some(img) = decode_image_bytes_to_color_image(&png_bytes)
                    {
                        Some(ctx.load_texture("tiktok_login_qr_png", img, TextureOptions::LINEAR))
                    } else {
                        None
                    };
                    self.qr_token = Some(token);
                    self.qr_client_secret = client_secret;
                    self.qr_scan_status = "new".into();
                    self.last_qr_poll = Instant::now();
                    self.show_account_modal = true;
                }
                WorkerMsg::QrPollState { status, auth } => {
                    if self.qr_token.is_none() {
                        continue;
                    }
                    self.qr_scan_status = status.clone();
                    if status == "confirmed" {
                        if let Some(auth_val) = auth {
                            self.apply_auth_json(&auth_val);
                        } else {
                            self.logged_in = true;
                        }
                        self.qr_texture = None;
                        self.qr_token = None;
                        self.qr_client_secret.clear();
                        self.show_account_modal = false;
                        self.error_banner = None;
                        if !self.game_tags_fetched_session {
                            self.fetch_game_tags();
                        }
                        if !self.boost_cards_fetched_session {
                            self.fetch_boost_cards(false);
                        }
                    } else if status == "expired" || status == "refuse" {
                        self.qr_token = None;
                        self.qr_client_secret.clear();
                    }
                }
                WorkerMsg::HardwareLoaded {
                    catalog: mut cat,
                    cameras_enumerated,
                } => {
                    if !self
                        .bridge
                        .as_ref()
                        .is_some_and(|client| client.is_connected())
                    {
                        continue;
                    }
                    if !cameras_enumerated && self.hub.camera_active && cat.cameras.is_empty() {
                        cat.cameras = std::mem::take(&mut self.catalog.cameras);
                    }
                    self.busy_label = None;
                    self.mediasdk_ready = true;
                    self.catalog = *cat;
                    self.populate_defaults_if_first_run();
                    self.trigger_scene_sync();
                }
                WorkerMsg::GiftsLoaded(scope, gifts) => self.accept_gifts(scope, gifts),
                WorkerMsg::GameTagsLoaded(tags) => {
                    self.game_tags_fetched_session = true;
                    if !tags.is_empty() {
                        let cache_root = self.project_root.clone();
                        let cache_copy = tags.clone();
                        thread::spawn(move || {
                            let _ = save_cached_game_tags(&cache_root, &cache_copy);
                        });
                        self.profile.cached_game_tags = tags;
                        let mut tag_changed = false;
                        if !self.profile.game_tag_id.is_empty()
                            && self.profile.game_tag_name.is_empty()
                            && let Some(found) = self
                                .profile
                                .cached_game_tags
                                .iter()
                                .find(|t| t.id == self.profile.game_tag_id)
                        {
                            self.profile.game_tag_name = found.name.clone();
                            tag_changed = true;
                        }
                        if let Some((exe, title)) = self.pending_game_tag_match.take()
                            && self.profile.game_tag_id.is_empty()
                            && let Some(tag) =
                                match_game_tag(&self.profile.cached_game_tags, &exe, &title)
                        {
                            self.profile.game_tag_id = tag.id.clone();
                            self.profile.game_tag_name = tag.name.clone();
                            tag_changed = true;
                        }
                        if tag_changed {
                            self.save_profile();
                        }
                    }
                }
                WorkerMsg::BoostCardsLoaded(cards) => {
                    if self.logged_in {
                        self.boost_cards_fetched_session = true;
                        self.boost_cards_error = None;
                        self.boost_cards = cards;
                    }
                }
                WorkerMsg::BoostCardsLoadFailed {
                    message,
                    report_error,
                } => {
                    if self.logged_in {
                        self.boost_cards_error = Some(message.clone());
                        if report_error {
                            self.error_banner = Some(friendly_user_error(&message));
                        }
                    }
                }
                WorkerMsg::BoostCardConsumed { task_id, end_time } => {
                    self.busy_label = None;
                    if self.is_live && !task_id.is_empty() {
                        self.active_boost_task_id = Some(task_id.clone());
                        self.active_boost_end_time = end_time;
                        self.boosted_users = 0;
                        if let Ok(mut guard) = self.active_boost_shared.lock() {
                            *guard = Some(ActiveBoostHandle { task_id, end_time });
                        }
                    }
                    self.fetch_boost_cards(false);
                }
                WorkerMsg::BoostedUsersUpdated(count) => {
                    if self.has_active_boost() {
                        self.boosted_users = count.max(0);
                    }
                }
                WorkerMsg::BrowserContentBoundsReady(bounds_list) => {
                    if self.active_drag.is_some() {
                        continue;
                    }
                    let program = self.program_scene_idx_safe();
                    let preview = self.profile.active_scene_idx;
                    let mut changed = false;
                    for b in &bounds_list {
                        for idx in [program, preview] {
                            let Some(layer) = self.profile.scenes[idx]
                                .layers
                                .iter_mut()
                                .find(|l| l.id == b.layer_id && l.kind == LayerKind::Browser)
                            else {
                                continue;
                            };
                            if apply_browser_auto_fit_bounds(layer, b) {
                                changed = true;
                                if idx == program {
                                    let updated = layer.clone();
                                    self.push_single_layer_transform(&updated);
                                    self.program_scene_gen = self.program_scene_gen.wrapping_add(1);
                                }
                                if idx == preview {
                                    self.preview_scene_gen = self.preview_scene_gen.wrapping_add(1);
                                }
                            }
                            break;
                        }
                    }
                    if changed {
                        self.save_profile();
                    }
                }
                WorkerMsg::AudioPeaksUpdated(peaks) => {
                    self.audio_peaks = peaks;
                }
                WorkerMsg::MediaFilePicked {
                    for_edit_layer_id,
                    path,
                } => {
                    if let Some(edit_id) = for_edit_layer_id {
                        if self.edit_source_layer_id.as_ref() == Some(&edit_id)
                            && let Some(d) = self.decoder_draft.as_mut()
                            && d.id == edit_id
                            && d.kind == LayerKind::Media
                        {
                            d.media_path = path;
                        }
                    } else {
                        self.add_source_media_path = path;
                    }
                }
                WorkerMsg::SlideshowImagesPicked { layer_id, paths } => {
                    if let Some(l) = self
                        .active_scene_mut()
                        .layers
                        .iter_mut()
                        .find(|l| l.id == layer_id)
                    {
                        for p in paths {
                            if !l.slideshow_paths.contains(&p) {
                                l.slideshow_paths.push(p);
                            }
                        }
                        if l.image_path.is_empty()
                            && let Some(first) = l.slideshow_paths.first()
                        {
                            l.image_path = first.clone();
                            if let Ok((w, h)) = image::image_dimensions(first) {
                                l.source_width = w as f32;
                                l.source_height = h as f32;
                            }
                        }
                        self.mark_scene_dirty();
                    }
                }
                WorkerMsg::LutFilePicked {
                    layer_id,
                    filter_id,
                    path,
                } => {
                    if let Some(l) = self
                        .active_scene_mut()
                        .layers
                        .iter_mut()
                        .find(|l| l.id == layer_id)
                        && let Some(flt) = l.filters.iter_mut().find(|f| f.id == filter_id)
                    {
                        flt.lut_path = path;
                        self.mark_scene_dirty();
                    }
                }
                WorkerMsg::RecordFolderPicked(folder) => {
                    self.profile.record_output_dir = folder;
                    self.save_profile();
                }
                WorkerMsg::AlertSoundPicked { kind, path } => {
                    match kind {
                        LiveFeedKind::Follow => {
                            self.profile.live_feed_settings.custom_sound_follow = path;
                        }
                        LiveFeedKind::Gift => {
                            self.profile.live_feed_settings.custom_sound_gift = path;
                        }
                        LiveFeedKind::Share => {
                            self.profile.live_feed_settings.custom_sound_share = path;
                        }
                        _ => {}
                    }
                    self.save_profile();
                    play_live_alert_sound(
                        kind,
                        &self.project_root,
                        &self.profile.live_feed_settings,
                    );
                }
                WorkerMsg::SoundboardFilePicked(path) => {
                    let name = std::path::Path::new(&path)
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| "Suara Saya".to_string());
                    if !self
                        .profile
                        .soundboard_custom
                        .iter()
                        .any(|e| e.path == path)
                    {
                        self.profile
                            .soundboard_custom
                            .push(crate::obs_model::SoundboardCustomSound { name, path });
                        self.save_profile();
                    }
                }
                WorkerMsg::SoundboardReplacePicked(effect_id, path) => {
                    self.profile
                        .soundboard_effect_overrides
                        .retain(|o| o.effect_id != effect_id);
                    self.profile.soundboard_effect_overrides.push(
                        crate::obs_model::SoundboardEffectOverride { effect_id, path },
                    );
                    self.save_profile();
                }
                WorkerMsg::AlertBgImagePicked(path) => {
                    self.profile.live_feed_settings.alert_bg_image_path = path;
                    self.alert_bg_cached_image = None;
                    self.alert_last_rendered_key.clear();
                    self.save_profile();
                    if let Some(id) = self.edit_source_layer_id.clone() {
                        self.trigger_test_alert(&id, LiveFeedKind::Follow);
                    }
                }
                WorkerMsg::AlertCardRendered {
                    layer_id,
                    path,
                    width,
                    height,
                    seq,
                } => {
                    self.handle_alert_card_rendered(layer_id, path, width, height, seq);
                }
                WorkerMsg::AlertCardFailed { layer_id, seq } => {
                    self.handle_alert_card_failed(layer_id, seq);
                }
                WorkerMsg::ScenesExported(path) => {
                    self.scene_export_busy = false;
                    self.obs_import_selected_path = path.clone();
                    self.scene_export_status = Some(format!("Exported to {path}"));
                    self.show_scene_export_modal = false;
                    self.host_notices.show_message("Scene collection exported.");
                }
                WorkerMsg::ScenesExportFailed(err) => {
                    self.scene_export_busy = false;
                    self.scene_export_status = Some(err);
                }
                WorkerMsg::ScenesExportCancelled => {
                    self.scene_export_busy = false;
                }
                WorkerMsg::ObsSceneFilePicked(path) => {
                    self.obs_import_selected_path = path;
                    self.obs_import_status = None;
                }
                WorkerMsg::RecordingStarted {
                    stream_id,
                    output_path,
                } => {
                    if !self.mediasdk_ready {
                        continue;
                    }
                    self.busy_label = None;
                    self.is_recording = true;
                    self.active_record_stream_id = stream_id;
                    self.record_output_path = output_path;
                    self.record_started_at = Some(Instant::now());
                }
                WorkerMsg::RecordingStopped(saved_path) => {
                    if !self.is_recording {
                        continue;
                    }
                    self.busy_label = None;
                    self.clear_recording_state();
                    match saved_path {
                        Ok(path) => self.record_output_path = path,
                        Err(err) => {
                            self.error_banner = Some(format!("Recording failed: {err}"));
                        }
                    }
                }
                WorkerMsg::ImageFilePicked {
                    for_edit_layer_id,
                    path,
                } => {
                    self.preview_worker.invalidate_image(&path);
                    if let Some(edit_id) = for_edit_layer_id {
                        let mut updated_layer = None;
                        for l in &mut self.active_scene_mut().layers {
                            if l.id == edit_id {
                                if let Ok((w, h)) = image::image_dimensions(&path) {
                                    l.source_width = w as f32;
                                    l.source_height = h as f32;
                                }
                                l.image_path = path.clone();
                                updated_layer = Some(l.id.clone());
                                break;
                            }
                        }
                        if updated_layer.is_some() {
                            self.mark_scene_dirty();
                        }
                    } else {
                        self.add_source_image_path = path;
                    }
                }
                WorkerMsg::WindowsProbed { generation, found } => {
                    self.window_probe_inflight = false;
                    if found
                        && generation == self.program_scene_gen
                        && !self.scene_dirty
                        && !self.waiting_windows.is_empty()
                    {
                        self.trigger_scene_sync();
                    }
                }
                WorkerMsg::SceneSynced(result) => {
                    self.sync_inflight.store(false, Ordering::SeqCst);
                    if !self.mediasdk_ready {
                        continue;
                    }
                    if self.scene_sync_pending {
                        self.trigger_scene_sync();
                        continue;
                    }
                    let SyncedScene {
                        layers: synced_layers,
                        waiting,
                        surface,
                    } = match result {
                        Ok(layers) => layers,
                        Err(err) => {
                            self.scene_synced_once = false;
                            self.error_banner = Some(err);
                            continue;
                        }
                    };
                    self.preview_surface = surface;
                    self.waiting_windows = waiting.into();
                    self.last_window_check = Instant::now();
                    self.scene_synced_once = true;
                    self.last_preview_tick = Instant::now()
                        .checked_sub(Duration::from_secs(1))
                        .unwrap_or_else(Instant::now);
                    if !synced_layers.is_empty() {
                        let cw = self.profile.width as f32;
                        let ch = self.profile.height as f32;
                        let scene_idx = self.program_scene_idx_safe();
                        let baseline_matches_ids = self
                            .history_baseline
                            .scenes
                            .get(scene_idx)
                            .is_some_and(|base| {
                                let cur = &self.profile.scenes[scene_idx];
                                base.layers.len() == cur.layers.len()
                                    && base
                                        .layers
                                        .iter()
                                        .zip(&cur.layers)
                                        .all(|(a, b)| a.id == b.id)
                            });
                        let updated = apply_synced_layer_sizes(
                            &mut self.profile.scenes[scene_idx].layers,
                            &synced_layers,
                            &mut self.pending_auto_frame_layers,
                            cw,
                            ch,
                        );
                        if !updated.is_empty() {
                            for layer in &updated {
                                self.push_single_layer_transform(layer);
                            }
                            if baseline_matches_ids {
                                self.history_rebase();
                            }
                            self.save_profile();
                        }
                    }
                    self.preview_windows.clear();
                    self.preview_windows
                        .extend(synced_layers.into_iter().filter_map(|layer| {
                            layer.preview_hwnd.map(|hwnd| {
                                (layer.id, (hwnd, crate::win_preview::window_owner(hwnd)))
                            })
                        }));
                }
                WorkerMsg::ZoomFollowUpdated(result) => {
                    self.zoom_follow_inflight.store(false, Ordering::SeqCst);
                    if result.is_ok() {
                        self.zoom_follow_retry_after = None;
                    }
                    if let Err(err) = result {
                        // Forget what we tried to send so the next tick
                        // retries even if the cursor has not moved;
                        // otherwise the live zoom stays off-center until
                        // the pointer happens to move.
                        self.zoom_follow_last_pointer = None;
                        self.zoom_follow_last_sent.clear();
                        self.zoom_follow_retry_after =
                            Some(Instant::now() + Duration::from_secs(1));
                        self.error_banner = Some(format!("Cursor zoom update failed: {err}"));
                    }
                }
                WorkerMsg::HighlightResult { room, result } => {
                    if self.is_live && self.active_room_id == room {
                        self.host_notices.show_message(highlight_message(&result));
                    }
                }
                WorkerMsg::LiveStarted { room_id, stream_id } => {
                    if !self.mediasdk_ready || self.live_stop_flag.is_none() {
                        continue;
                    }
                    self.busy_label = None;
                    self.is_live = true;
                    self.active_room_id = room_id.clone();
                    self.active_stream_id = stream_id;
                    self.live_started_at = Some(Instant::now());
                    self.diagnostics.reset();
                    self.live_report
                        .begin_session(live_report::LiveSessionInput {
                            room_id: room_id.clone(),
                            title: self.profile.room_title.clone(),
                            category: if self.profile.is_game_topic {
                                self.profile.game_tag_name.clone()
                            } else {
                                String::new()
                            },
                            width: self.profile.width,
                            height: self.profile.height,
                            fps: self.profile.fps,
                            bitrate_kbps: self.profile.bitrate_kbps,
                        });
                    self.telemetry_delay_ms = 0;
                    self.stream_sync_status = None;
                    self.health_ticks = 0;
                    self.health_prev_drops = None;
                    self.health_drop_delta = 0;
                    self.avatar_failed.clear();
                    self.live_feed.reset_for_new_room();
                    self.gift_goal.reset_session();
                    self.host_notices.begin_room(&room_id);
                    self.reset_wishes();
                    self.auto_im_room_id.clear();
                    self.start_live_im_feed(room_id);
                    self.fetch_boost_cards(false);
                }
                WorkerMsg::LiveStopped => {
                    self.busy_label = None;
                    self.live_report.finish_session(
                        &self.live_feed,
                        None,
                        &self.project_root,
                        self.auto_screenshot_path.is_none(),
                    );
                    self.clear_live_state();
                }
                WorkerMsg::LiveDropped(reason) => {
                    self.busy_label = None;
                    let clean_reason = friendly_user_error(&reason);
                    self.live_report.finish_session(
                        &self.live_feed,
                        Some(&clean_reason),
                        &self.project_root,
                        self.auto_screenshot_path.is_none(),
                    );
                    self.clear_live_state();
                    self.error_banner = Some(clean_reason);
                }
                WorkerMsg::LiveSample(sample) => {
                    if self.is_live {
                        self.live_report.record_encoder(sample.encoder_name());
                        self.diagnostics.push(sample);
                    }
                }
                WorkerMsg::StreamSyncState(msg) => {
                    if self.is_live {
                        self.stream_sync_status = msg;
                    }
                }
                WorkerMsg::ChatSent { content, ok, error } => {
                    if !self.is_live {
                        continue;
                    }
                    self.live_chat_sending = false;
                    if ok {
                        self.live_feed.push_host_chat(
                            &self.nickname,
                            &self.host_avatar_url,
                            &content,
                        );
                        self.live_report.record_host_chat(
                            &self.nickname,
                            &content,
                            &self.host_avatar_url,
                        );
                    } else if let Some(err) = error {
                        self.live_chat_draft = content;
                        self.error_banner = Some(err);
                    }
                }
                WorkerMsg::GiftCacheMiss(url) => {
                    let store_key = {
                        let c = canonical_avatar_key(&url);
                        if c.is_empty() {
                            url.clone()
                        } else {
                            c.to_string()
                        }
                    };
                    // A disk miss before BridgeReady isn't a failed network request.
                    if !(self.avatar_pending.remove(&url) | self.avatar_pending.remove(&store_key))
                    {
                        continue;
                    }
                    if self.bridge.is_some() {
                        self.wish_image_ready(&url);
                    } else {
                        self.wish_session.cache_misses.insert(url);
                    }
                }
                WorkerMsg::AvatarLoaded { url, image } => {
                    let canon_key = canonical_avatar_key(&url);
                    let store_key = if canon_key.is_empty() {
                        url.clone()
                    } else {
                        canon_key.to_string()
                    };
                    let was_pending =
                        self.avatar_pending.remove(&url) | self.avatar_pending.remove(&store_key);
                    if !was_pending {
                        continue;
                    }
                    if let Some(img) = image {
                        self.avatar_failed.remove(&url);
                        self.avatar_failed.remove(&store_key);
                        // Store strictly one entry per canonical URL (zero duplicate RgbaImage
                        // clones or rotating-token leaks) and never evict visible avatars.
                        // 64x64 avatars: 256 entries pin at most ~4 MiB of
                        // texture plus the same again as raw pixels, and the
                        // LRU below never evicts a visible avatar.
                        const MAX_AVATAR_TEXTURES: usize = 256;
                        if !self.avatar_textures.contains_key(&store_key)
                            && self.avatar_textures.len() >= MAX_AVATAR_TEXTURES
                        {
                            let active_canon: HashSet<&str> = self
                                .live_feed
                                .items
                                .iter()
                                .filter(|it| !it.avatar_url.is_empty())
                                .map(|it| canonical_avatar_key(&it.avatar_url))
                                .chain(
                                    self.active_alert
                                        .as_ref()
                                        .map(|(it, _)| canonical_avatar_key(&it.avatar_url)),
                                )
                                .chain(
                                    (!self.host_avatar_url.is_empty())
                                        .then(|| canonical_avatar_key(&self.host_avatar_url)),
                                )
                                .collect();
                            let scan_limit = self.avatar_lru.len();
                            for _ in 0..scan_limit {
                                if self.avatar_textures.len() < MAX_AVATAR_TEXTURES {
                                    break;
                                }
                                let Some(candidate) = self.avatar_lru.pop_front() else {
                                    break;
                                };
                                if active_canon.contains(canonical_avatar_key(&candidate)) {
                                    self.avatar_lru.push_back(candidate);
                                } else {
                                    self.avatar_textures.remove(&candidate);
                                    self.avatar_raw_images.remove(&candidate);
                                }
                            }
                        }
                        let raw: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                        if let Some(rgba) =
                            image::RgbaImage::from_raw(img.width() as u32, img.height() as u32, raw)
                        {
                            self.avatar_raw_images.insert(store_key.clone(), rgba);
                        }
                        self.avatar_tex_seq = self.avatar_tex_seq.wrapping_add(1);
                        let tex_name = format!("live_avatar_{}", self.avatar_tex_seq);
                        let tex = ctx.load_texture(tex_name, img, TextureOptions::LINEAR);
                        if !self.avatar_textures.contains_key(&store_key) {
                            self.avatar_lru.push_back(store_key.clone());
                        }
                        self.avatar_textures.insert(store_key.clone(), tex);
                        self.wish_image_ready(&url);
                        if self.active_alert.as_ref().is_some_and(|(it, _)| {
                            it.avatar_url == url
                                || canonical_avatar_key(&it.avatar_url) == store_key
                        }) {
                            self.alert_last_rendered_key.clear();
                        }
                    } else {
                        if self.avatar_failed.len() >= 256 {
                            self.avatar_failed.clear();
                        }
                        let prev_tries = self
                            .avatar_failed
                            .get(&store_key)
                            .or_else(|| self.avatar_failed.get(&url))
                            .map_or(0, |(_, n)| *n);
                        self.avatar_failed
                            .insert(store_key, (Instant::now(), prev_tries.saturating_add(1)));
                    }
                }
                WorkerMsg::TelemetryTick {
                    send_bitrate_kbps,
                    enc_fps,
                    total_drops,
                    delay_ms,
                    cpu_percent,
                    gpu_percent,
                    adapt,
                } => {
                    if !self.is_live {
                        continue;
                    }
                    self.telemetry_bitrate_kbps = send_bitrate_kbps;
                    self.telemetry_fps = enc_fps;
                    self.telemetry_delay_ms = delay_ms;
                    self.health_drop_delta = self
                        .health_prev_drops
                        .map_or(0, |prev| (total_drops - prev).max(0));
                    self.health_prev_drops = Some(total_drops);
                    self.health_ticks = self.health_ticks.saturating_add(1);
                    self.telemetry_drops = total_drops;
                    self.telemetry_cpu_pct = cpu_percent;
                    self.telemetry_gpu_pct = gpu_percent;
                    self.live_report
                        .record_telemetry(live_report::LiveTelemetrySample {
                            send_bitrate_kbps,
                            enc_fps,
                            total_drops,
                            delay_ms,
                            cpu_percent,
                            gpu_percent,
                            adapted: adapt.is_some(),
                        });
                    // Hold the smaller target through brief load dips to avoid texture churn.
                    if gpu_percent >= 85.0 || cpu_percent >= 80.0 {
                        self.preview_load_until = Instant::now() + Duration::from_secs(10);
                    }
                    // Never permanently overwrite the user's saved profile resolution/FPS on a temporary
                    // live Auto-Adapt step so their 1080p@60 profile stays intact for the next stream.
                    let _ = adapt;
                }
                WorkerMsg::EngineNotInstalled => {
                    self.busy_label = None;
                    self.engine_standalone = false;
                    self.engine_bootstrap_open = true;
                    let auto = !self.engine_auto_bootstrap_attempted;
                    self.engine_auto_bootstrap_attempted = true;
                    self.check_engine_updates(auto);
                }
                WorkerMsg::EngineUpdateChecked {
                    result,
                    auto_install,
                } => {
                    self.engine_check_inflight = false;
                    match result {
                        Ok(info) => {
                            let info = if self.engine_standalone || info.is_browser_repair() {
                                info
                            } else {
                                info.for_install()
                            };
                            let ver = info.latest.version.clone();
                            let rel = info.latest.clone();
                            let avail = info.update_available;
                            let supported = info.supported;
                            self.engine_status_text = if !supported {
                                format!(
                                    "Unsupported engine v{ver} (supported: {})",
                                    SUPPORTED_RUNTIME_VERSIONS.join(", ")
                                )
                            } else if info.is_browser_repair() {
                                "Repair Browser Source to enable native video capture.".into()
                            } else if !self.engine_standalone {
                                format!("Compatible engine: v{ver}")
                            } else if avail {
                                format!("Update available: v{ver}")
                            } else {
                                format!("Up to date (v{ver})")
                            };
                            let bootstrap = auto_install
                                && !self.engine_standalone
                                && supported
                                && !info.is_browser_repair();
                            self.engine_update_info = Some(info);
                            if bootstrap {
                                self.start_engine_cdn_install(rel, ctx);
                            }
                        }
                        Err(e) => {
                            self.engine_status_text = format!("Check failed: {e}");
                        }
                    }
                }
                WorkerMsg::EngineDownloadProgress(prog) => {
                    self.engine_status_text = prog.stage.clone();
                    self.engine_download_progress = Some(prog);
                }
                WorkerMsg::EngineInstallFinished(res) => {
                    self.engine_download_inflight = false;
                    self.engine_download_progress = None;
                    match res {
                        Ok(ver) => {
                            self.engine_version =
                                read_staged_package_json_version(&self.project_root)
                                    .or(Some(ver.clone()));
                            self.engine_standalone =
                                is_standalone_runtime_ready(&self.project_root);
                            let present = is_mobile_casting_installed(&self.project_root);
                            self.mobile_cast_installed &= present;
                            self.hub.mobile_pending = present && !self.mobile_cast_installed;
                            self.engine_bootstrap_open = false;
                            self.engine_update_info = None;
                            if !self.check_staged_runtime_version_guard(None) {
                                self.engine_status_text = self
                                    .runtime_version_unsupported
                                    .clone()
                                    .unwrap_or_else(|| format!("Unsupported engine v{ver}"));
                                self.busy_label = None;
                            } else {
                                self.engine_status_text =
                                    format!("Engine v{ver} ready (Standalone)");
                                self.busy_label = Some("Starting engine...".into());
                                if self.win32_window_icons.is_none()
                                    && let Some(icon) = load_app_brand_icon(&self.project_root)
                                {
                                    self.win32_window_icons =
                                        OwnedWin32WindowIcons::load_from_ico(&icon.ico_path);
                                    self.win32_icons_applied = false;
                                }
                                Self::spawn_bridge_boot(
                                    self.project_root.clone(),
                                    self.eager_cameras_for_boot(),
                                    self.tx.clone(),
                                );
                            }
                        }
                        Err(err) => {
                            self.engine_status_text = err;
                            // A cancelled repair leaves the old, usable engine intact.
                            if self
                                .engine_update_info
                                .as_ref()
                                .is_some_and(|info| info.is_browser_repair())
                                && self.bridge.is_none()
                            {
                                self.busy_label = Some("Restarting engine...".into());
                                Self::spawn_bridge_boot(
                                    self.project_root.clone(),
                                    self.eager_cameras_for_boot(),
                                    self.tx.clone(),
                                );
                            }
                        }
                    }
                }
                WorkerMsg::CameraProgress(prog) => {
                    let frac = prog.downloaded_bytes as f32 / prog.total_bytes.max(1) as f32;
                    self.hub.camera_busy = true;
                    self.busy_label = Some(format!(
                        "Preparing camera support... {:.0}%",
                        (frac * 100.0).clamp(0.0, 100.0)
                    ));
                }
                WorkerMsg::CameraInstalled(result) => {
                    self.hub.camera_busy = false;
                    self.hub.camera_active =
                        studio_core::engine_updater::is_camera_installed(&self.project_root);
                    match result {
                        Ok(()) => {
                            self.hub.message.clear();
                            if self.bridge.is_some() {
                                // The running bridge staged its runtime before
                                // the pack landed; restart to load the filter.
                                self.hub.camera_pending = true;
                                self.busy_label = None;
                            }
                        }
                        Err(err) => {
                            self.hub.message = err.clone();
                            self.error_banner = Some(format!(
                                "Camera support could not be prepared ({err}). Open Extension Hub to retry."
                            ));
                            self.busy_label = None;
                        }
                    }
                    if self.bridge.is_none() {
                        self.busy_label = Some("Starting engine...".into());
                    }
                }
                WorkerMsg::CdnPackInstalled { pack_id, result } => {
                    self.hub.pack_busy = None;
                    let root = self.project_root.clone();
                    self.hub.refresh_packs(&root);
                    match result {
                        Ok(()) => {
                            self.hub.pack_message.clear();
                            if self.bridge.is_some() {
                                self.hub.pack_pending = true;
                            }
                        }
                        Err(err) => {
                            self.hub.pack_message = format!("{pack_id}: {err}");
                        }
                    }
                }
                WorkerMsg::UserExtensionInstalled(result) => {
                    self.hub.user_busy = false;
                    self.hub.catalog_busy = None;
                    let userdata = self.userdata_dir();
                    self.hub.refresh_user_extensions(&userdata);
                    match result {
                        Ok(name) => {
                            self.hub.user_message = format!(
                                "Terpasang '{name}'. Plugin overlay bisa ditambah lewat \
                                 menu Sources > PLUGIN DWDA."
                            );
                            self.hub.url_input.clear();
                        }
                        Err(err) => {
                            if err != "Extension install cancelled" && err != "Download cancelled" {
                                self.hub.user_message = err;
                            }
                        }
                    }
                }
                WorkerMsg::PluginCatalogLoaded(result) => {
                    self.hub.catalog_loading = false;
                    match result {
                        Ok(plugins) => {
                            self.hub.catalog_scanned_at =
                                format!("Scan terakhir: {} plugin ditemukan.", plugins.len());
                            self.hub.catalog = plugins;
                            self.hub.catalog_loaded = true;
                            self.hub.catalog_error.clear();
                        }
                        Err(err) => {
                            if err != "Download cancelled" {
                                self.hub.catalog_error = err;
                            }
                        }
                    }
                }
                WorkerMsg::WishesInstalled(result) => {
                    self.hub.wishes_busy = false;
                    self.hub.wishes_pending = result.is_ok();
                    self.hub.message = result.err().unwrap_or_default();
                }
                WorkerMsg::MobileCastProgress(prog) => {
                    self.mobile_cast_status = prog.stage.clone();
                    self.mobile_cast_progress = Some(prog);
                }
                WorkerMsg::MobileCastFinished(res) => {
                    self.mobile_cast_inflight = false;
                    self.mobile_cast_progress = None;
                    match res {
                        Ok(_) => {
                            self.hub.mobile_pending =
                                is_mobile_casting_installed(&self.project_root);
                            self.mobile_cast_status = if self.hub.mobile_pending {
                                String::new()
                            } else {
                                "Incomplete download. Try again.".into()
                            };
                        }
                        Err(err) => {
                            self.mobile_cast_status = err;
                        }
                    }
                }
                WorkerMsg::MobileCastFirewallChecked(status) => {
                    self.mobile_cast_firewall_inflight = false;
                    if !status.needs_repair() {
                        self.mobile_cast_firewall_msg.clear();
                    }
                    self.mobile_cast_firewall = Some(status);
                }
                WorkerMsg::MobileCastFirewallRepaired(res) => {
                    self.mobile_cast_firewall_inflight = false;
                    match res {
                        Ok(status) => {
                            let ok = !status.needs_repair();
                            self.mobile_cast_firewall = Some(status);
                            if ok {
                                self.mobile_cast_firewall_msg.clear();
                                self.restart_bridge_for_mobile_cast();
                            } else {
                                self.mobile_cast_firewall_msg =
                                    "Firewall still blocked. Check Windows Security.".into();
                            }
                        }
                        Err(err) => {
                            self.mobile_cast_firewall_msg = err;
                        }
                    }
                }
                WorkerMsg::Error(err) => {
                    self.busy_label = None;
                    self.error_banner = Some(friendly_user_error(&err));
                }
            }
        }

        if let Some(client) = &self.bridge {
            let bridge_lost = !client.is_connected();
            let mut sdk_lost = false;
            for (evt, data) in client.drain_events() {
                if evt == "mediasdk.disconnected" {
                    sdk_lost = true;
                } else if evt == "audio.defaultDeviceChanged" {
                    if let Some(id) = data["defaultMicId"].as_str()
                        && !id.is_empty()
                    {
                        self.catalog.default_mic_id = id.to_string();
                        if let Some(name) = data["defaultMicName"].as_str()
                            && !name.is_empty()
                            && !self.catalog.mics.iter().any(|m| m.id == id)
                        {
                            self.catalog.mics.push(AudioCandidate {
                                kind: AudioChannelKind::Mic,
                                id: id.to_string(),
                                label: name.to_string(),
                                payload: json!({ "id": id, "name": name }),
                            });
                        }
                    }
                    if let Some(id) = data["defaultSpeakerId"].as_str()
                        && !id.is_empty()
                    {
                        self.catalog.default_speaker_id = id.to_string();
                        if let Some(name) = data["defaultSpeakerName"].as_str()
                            && !name.is_empty()
                            && !self.catalog.speakers.iter().any(|s| s.id == id)
                        {
                            self.catalog.speakers.push(AudioCandidate {
                                kind: AudioChannelKind::Speaker,
                                id: id.to_string(),
                                label: name.to_string(),
                                payload: json!({ "id": id, "name": name }),
                            });
                        }
                    }
                } else if evt == "im.hostNotice" {
                    self.host_notices.receive(&data);
                } else if evt == "im.events" {
                    // Ingest even during start/stop transitions: events already
                    // drained from the bridge must reach sisi, never be dropped.
                    let was_live = self.is_live || !self.auto_im_room_id.is_empty();
                    let added = self.live_feed.ingest_im_events(&data, &self.uid);
                    if was_live {
                        self.live_report.record_im_events(&data, &self.uid);
                    }
                    // Otomatis tandai terhubung saat kita benar-benar menerima event IM,
                    // meski bridge tidak pernah mengirim im.status "connected" secara eksplisit.
                    if added > 0 {
                        self.live_feed.connected = true;
                        if self.live_feed.transport.is_empty() {
                            self.live_feed.transport = "ws".into();
                        }
                    }
                    if was_live {
                        self.receive_wishes(&data);
                    }
                    // Guest request feature removed (host order
                    // 2026-12-22): all chat/events already pushed to
                    // the bundled sisi server inside ingest_im_events.
                    // Gift Goal + Top 3: same gift events, combo deltas only.
                    let gift_added = if was_live {
                        self.gift_goal.ingest_im_events(
                            &data,
                            &mut self.profile.live_feed_settings.gift_goal_collected_coins,
                        )
                    } else {
                        0
                    };
                    if gift_added > 0 {
                        self.save_profile();
                        self.sync_gift_overlays(false);
                    }
                    if was_live && added > 0 {
                        let items: Vec<_> = appended_feed_items(&self.live_feed, added)
                            .map(|index| self.live_feed.items[index].clone())
                            .collect();
                        self.fire_soundboard_gift_triggers(&items);
                    }
                    // Visual & audio alerts only fire when at least one visible Alert Box source
                    // exists in the active scene with that event kind enabled.
                    let mut allow_follow = false;
                    let mut allow_gift = false;
                    let mut allow_share = false;
                    for l in &self.active_scene().layers {
                        if l.visible && l.kind == LayerKind::AlertBox {
                            allow_follow |= l.alert_show_follow;
                            allow_gift |= l.alert_show_gift;
                            allow_share |= l.alert_show_share;
                        }
                        // Sociabuzz Browser Source tanpa AlertBox layer juga harus
                        // memicu suara notifikasi agar user tidak kecewa "alert tidak ada bunyi".
                        if l.visible
                            && l.kind == LayerKind::Browser
                            && crate::obs_model::profile::is_sociabuzz_url(
                                l.payload
                                    .get("url")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or(&l.source_key),
                            )
                        {
                            allow_follow = true;
                            allow_gift = true;
                            allow_share = true;
                        }
                    }
                    let any_alert_source = allow_follow || allow_gift || allow_share;
                    if was_live && added > 0 && any_alert_source {
                        for index in appended_feed_items(&self.live_feed, added) {
                            let item = &self.live_feed.items[index];
                            let enabled = match item.kind {
                                LiveFeedKind::Follow => allow_follow,
                                LiveFeedKind::Gift => allow_gift,
                                LiveFeedKind::Share => allow_share,
                                _ => false,
                            };
                            if enabled {
                                self.enqueue_alert_item(item.clone());
                            }
                        }
                    }
                    if was_live
                        && added > 0
                        && any_alert_source
                        && let Some(alert_kind) =
                            detect_alert_sound_kind(&data, &self.profile.live_feed_settings)
                        && match alert_kind {
                            LiveFeedKind::Follow => allow_follow,
                            LiveFeedKind::Gift => allow_gift,
                            LiveFeedKind::Share => allow_share,
                            _ => false,
                        }
                    {
                        let can_play = self
                            .last_alert_sound_at
                            .is_none_or(|t| t.elapsed() >= Duration::from_millis(250));
                        if can_play {
                            self.last_alert_sound_at = Some(Instant::now());
                            play_live_alert_sound(
                                alert_kind,
                                &self.project_root,
                                &self.profile.live_feed_settings,
                            );
                        }
                    }
                } else if evt == "bridge.warn"
                    && matches!(
                        data["stage"].as_str(),
                        Some("createVisual" | "browserSource")
                    )
                {
                    if let Some(id) = data["layerId"].as_str()
                        && let Some(layer) = self
                            .profile
                            .scenes
                            .iter()
                            .flat_map(|s| &s.layers)
                            .find(|l| l.id == id)
                    {
                        self.browser_loading_layers.remove(id);
                        let hint = data["message"]
                            .as_str()
                            .unwrap_or("Open Properties and select the source again.")
                            .trim_start_matches("Error: ");
                        self.error_banner = Some(format!("Cannot capture {}: {hint}", layer.name));
                    }
                } else if evt == "browser.bounds" {
                    if let Some(id) = data["layerId"].as_str()
                        && let Ok([left, top, right, bottom]) =
                            <[f32; 4] as serde::Deserialize>::deserialize(&data["bounds"])
                    {
                        self.browser_bounds.insert(
                            id.to_owned(),
                            Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, bottom)),
                        );
                    }
                } else if evt == "browser.status" {
                    let layer_id = data["layerId"].as_str().unwrap_or("").trim();
                    let st = data["state"].as_str().unwrap_or("");
                    if !layer_id.is_empty() {
                        if matches!(st, "loading" | "closed" | "error") {
                            self.browser_bounds.remove(layer_id);
                        }
                        if st == "loading" {
                            self.browser_loading_layers
                                .insert(layer_id.to_string(), Instant::now());
                        } else {
                            self.browser_loading_layers.remove(layer_id);
                        }
                    }
                } else if evt == "mobile_cast.status" {
                    let layer_id = data["layerId"].as_str().unwrap_or("").trim();
                    if !layer_id.is_empty() {
                        let st = data["state"].as_str().unwrap_or("waiting").to_string();
                        let protocol = data["protocol"].as_u64().unwrap_or(1) as u8;
                        let event_code = data["eventCode"].as_i64().unwrap_or(0);
                        let cast_name = data["castName"].as_str().unwrap_or("").to_string();
                        let dev_model = data["deviceModel"].as_str().unwrap_or("").to_string();
                        let reason = data["reason"].as_str().unwrap_or("").to_string();
                        let message = data["message"].as_str().unwrap_or("").to_string();
                        let entry = self
                            .mobile_cast_states
                            .entry(layer_id.to_string())
                            .or_default();
                        entry.state = st;
                        entry.protocol = protocol;
                        entry.error_code = event_code;
                        if matches!(entry.state.as_str(), "waiting_video" | "error") {
                            entry.reason = reason;
                            entry.message = message;
                        } else {
                            entry.reason.clear();
                            entry.message.clear();
                        }
                        if !cast_name.is_empty() {
                            entry.cast_name = cast_name;
                        }
                        if !dev_model.is_empty() {
                            entry.device_model = dev_model;
                        } else if entry.state == "waiting" {
                            entry.device_model.clear();
                        }
                    }
                } else if evt == "audio.systemMicVolume" {
                    let pct = data["volumePct"].as_u64().unwrap_or(100).min(100) as u8;
                    let muted = data["muted"].as_bool().unwrap_or(false);
                    let ch_id = data["channelId"].as_str().unwrap_or("").trim();
                    if !ch_id.is_empty() {
                        self.system_mic_levels
                            .insert(ch_id.to_string(), (pct, muted));
                    }
                    self.default_system_mic_level = Some((pct, muted));
                } else if evt == "im.status" && (self.is_live || !self.auto_im_room_id.is_empty()) {
                    let st = data["state"].as_str().unwrap_or("");
                    self.live_feed.connected = st == "connected";
                    if let Some(tr) = data["transport"].as_str() {
                        self.live_feed.transport = tr.to_string();
                    }
                } else if evt == "mediasdk.layerUpdated" {
                    let layer_id = data["id"].as_str().unwrap_or("").trim();
                    let sw = data["sourceWidth"].as_f64().unwrap_or(0.0) as f32;
                    let sh = data["sourceHeight"].as_f64().unwrap_or(0.0) as f32;
                    if !layer_id.is_empty() && sw >= 16.0 && sh >= 16.0 {
                        let cw = self.profile.width as f32;
                        let ch = self.profile.height as f32;
                        let scene_idx = self.program_scene_idx_safe();
                        let mut changed_layer: Option<(ObsLayer, bool)> = None;
                        if let Some(scene) = self.profile.scenes.get_mut(scene_idx)
                            && let Some(layer) = scene.layers.iter_mut().find(|l| l.id == layer_id)
                        {
                            let (src_changed, geom_changed) =
                                apply_runtime_layer_resize(layer, sw, sh, cw, ch);
                            if layer.kind == LayerKind::MobileCast {
                                let entry =
                                    self.mobile_cast_states.entry(layer.id.clone()).or_default();
                                entry.state = "streaming".into();
                            }
                            if src_changed || geom_changed {
                                changed_layer = Some((layer.clone(), geom_changed));
                            }
                        }
                        if let Some((updated_layer, geom_changed)) = changed_layer {
                            if geom_changed {
                                self.push_single_layer_transform(&updated_layer);
                            }
                            self.save_profile();
                        }
                    }
                }
            }
            // Drain final host control notices before releasing a broken bridge.
            if bridge_lost || sdk_lost {
                self.output_disconnected(bridge_lost);
            }
        }

        // Sync and auto-fit messages can invalidate a frame during this UI pass.
        let (preview, program) = self
            .preview_worker
            .take_frames(self.preview_scene_gen, self.program_scene_gen);
        if let Some(image) = preview {
            if self.scene_synced_once {
                self.preview_frames_after_sync = self.preview_frames_after_sync.saturating_add(1);
            }
            self.show_preview_frame(ctx, image);
        }
        if let Some(image) = program {
            self.show_program_frame(ctx, image);
        }
    }

    pub(super) fn start_live_im_feed(&self, room_id: String) {
        if room_id.is_empty() {
            return;
        }
        if let Some(client) = self.bridge.clone() {
            thread::spawn(move || {
                // Chat must never die silently: retry a few times and log.
                for attempt in 0..3 {
                    match client.call(
                        "im.start",
                        json!({ "roomId": room_id.clone() }),
                        Duration::from_secs(10),
                    ) {
                        Ok(_) => return,
                        Err(err) => {
                            eprintln!("[live-im] im.start attempt {} failed: {err}", attempt + 1);
                            thread::sleep(Duration::from_millis(500 * (attempt + 1)));
                        }
                    }
                }
            });
        }
    }

    pub(super) fn send_live_chat_message(&mut self) {
        if !self.is_live || self.active_room_id.is_empty() || self.live_chat_sending {
            return;
        }
        let content = self.live_chat_draft.trim().to_string();
        if content.is_empty() {
            return;
        }
        let Some(client) = self.bridge.clone() else {
            return;
        };
        let room_id = self.active_room_id.clone();
        self.live_chat_draft.clear();
        self.live_chat_sending = true;
        let tx = self.tx.clone();
        thread::spawn(move || {
            match client.call(
                "im.sendChat",
                json!({ "roomId": room_id, "content": content }),
                Duration::from_secs(12),
            ) {
                Ok(v) => {
                    let ok = v["ok"].as_bool().unwrap_or(false);
                    let err = v["error"]
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_string);
                    let _ = tx.send(WorkerMsg::ChatSent {
                        content,
                        ok,
                        error: err,
                    });
                }
                Err(e) => {
                    let _ = tx.send(WorkerMsg::ChatSent {
                        content,
                        ok: false,
                        error: Some(e),
                    });
                }
            }
        });
    }

    fn selection_uv(&self, layer: &ObsLayer) -> Rect {
        if layer.kind != LayerKind::Browser {
            return FULL_VIEWPORT;
        }
        if let Some(drag) = &self.active_drag
            && drag.layer_id == layer.id
        {
            return drag.hit_uv;
        }
        self.browser_bounds
            .get(&layer.id)
            .map_or(FULL_VIEWPORT, |&b| browser_hit_uv(layer, b))
    }

    pub(super) fn ui_central_obs_stage(&mut self, ui: &mut egui::Ui) {
        // Frame layer stays locked full-canvas on top (also after a
        // canvas size/orientation change or a Sources reorder).
        self.enforce_frame_layers();
        let panel_w = ui.available_width();
        if let Some(err) = self.error_banner.clone() {
            egui::Frame::new()
                .fill(Color32::from_rgb(46, 18, 24))
                .stroke(Stroke::new(1.0_f32, STATE_RED))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.set_width((panel_w - 22.0).max(200.0));
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Dismiss").clicked() {
                                self.error_banner = None;
                            }
                            if self.bridge.is_none()
                                && !self.engine_download_inflight
                                && self.busy_label.is_none()
                                && ui.small_button("Retry Engine").clicked()
                            {
                                self.error_banner = None;
                                self.busy_label = Some("Reconnecting streaming engine...".into());
                                Self::spawn_bridge_boot(
                                    self.project_root.clone(),
                                    self.eager_cameras_for_boot(),
                                    self.tx.clone(),
                                );
                            }
                            let text_w = ui.available_width().max(80.0);
                            ui.add_sized(
                                [text_w, 18.0],
                                egui::Label::new(
                                    RichText::new(&err)
                                        .color(Color32::from_rgb(254, 205, 211))
                                        .size(12.0),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&err);
                        });
                    });
                });
            ui.add_space(6.0);
        }

        if self.mediasdk_ready
            && let Some(window) = self.waiting_windows.first()
        {
            let name = window["name"].as_str().unwrap_or("window");
            ui.add(egui::Label::new(RichText::new(format!(
                        "Waiting for {name} — open the game or app to reconnect, or select a window in Properties."
                    )).color(STATE_AMBER).size(12.0)).truncate());
            ui.add_space(4.0);
        }

        let total_avail = ui.available_rect_before_wrap();
        let zoom_bar_h = 24.0_f32;
        let context_bar_h = 38.0_f32;
        let viewport_rect = Rect::from_min_max(
            total_avail.min,
            Pos2::new(
                total_avail.min.x + panel_w,
                (total_avail.max.y - zoom_bar_h - context_bar_h - 14.0)
                    .max(total_avail.min.y + 80.0),
            ),
        );

        let cw = self.profile.width as f32;
        let ch = self.profile.height as f32;
        let ppp = ui.ctx().pixels_per_point();

        let (preview_vp_rect, program_vp_rect, transition_col_rect) = if self.studio_mode {
            let mid_w = 104.0_f32;
            let gap = 8.0_f32;
            let half_w = ((viewport_rect.width() - mid_w - gap * 2.0) * 0.5)
                .floor()
                .max(120.0);
            let left = Rect::from_min_max(
                viewport_rect.min,
                Pos2::new(viewport_rect.min.x + half_w, viewport_rect.max.y),
            );
            let mid = Rect::from_min_max(
                Pos2::new(left.max.x + gap, viewport_rect.min.y),
                Pos2::new(left.max.x + gap + mid_w, viewport_rect.max.y),
            );
            let right = Rect::from_min_max(
                Pos2::new(mid.max.x + gap, viewport_rect.min.y),
                viewport_rect.max,
            );
            (left, Some(right), Some(mid))
        } else {
            (viewport_rect, None, None)
        };

        let stage_empty = self.active_scene().layers.is_empty();
        let sense = if stage_empty {
            Sense::hover()
        } else {
            Sense::click_and_drag()
        };
        // Reserve the whole viewport for painting, but only let the
        // Preview pane capture clicks/drags in Studio Mode. Allocating
        // click_and_drag over the full width put an invisible canvas
        // interact on top of the Transition column and Program pane,
        // so clicking Transition could be swallowed by the canvas and
        // Preview edits never reached Program.
        let (allocated_rect, _) = ui.allocate_exact_size(viewport_rect.size(), Sense::hover());
        let painter = ui.painter_at(allocated_rect);
        let interact_rect = if self.studio_mode {
            preview_vp_rect
        } else {
            allocated_rect
        };
        let vp_resp = ui.interact(interact_rect, ui.id().with("obs_stage"), sense);
        painter.rect(
            preview_vp_rect,
            CornerRadius::same(5),
            BG_STAGE,
            Stroke::new(1.0_f32, BORDER_DOCK),
            StrokeKind::Inside,
        );

        let preview_inner = if self.studio_mode {
            painter.text(
                Pos2::new(preview_vp_rect.center().x, preview_vp_rect.min.y + 11.0),
                egui::Align2::CENTER_CENTER,
                format!("Preview: {}", self.active_scene().name),
                FontId::proportional(11.5),
                TEXT_SECONDARY,
            );
            Rect::from_min_max(
                Pos2::new(preview_vp_rect.min.x, preview_vp_rect.min.y + 20.0),
                preview_vp_rect.max,
            )
        } else {
            preview_vp_rect
        };

        // Middle-mouse drag pans manual zoomed canvas
        if matches!(self.canvas_zoom, CanvasZoomMode::Manual(_))
            && vp_resp.hovered()
            && ui.input(|i| i.pointer.middle_down())
        {
            let d = ui.input(|i| i.pointer.delta());
            self.canvas_pan += d;
        }

        let (stage_rect, stage_phys_size, eff_scale) = compute_zoomed_stage_rect(
            preview_inner,
            cw,
            ch,
            self.canvas_zoom,
            self.canvas_pan,
            ppp,
        );
        self.last_stage_phys_size = Some(stage_phys_size);
        self.last_canvas_scale = eff_scale;

        let stage_painter = painter.with_clip_rect(preview_inner.shrink(2.0));
        stage_painter.rect_filled(stage_rect, CornerRadius::ZERO, BG_CANVAS);

        let mut normal_transition_drawn = false;
        let mut clear_normal_transition = false;
        if self.profile.preview_enabled
            && !self.preview_paused_by_eco
            && !self.studio_mode
            && let Some(tr) = &self.active_transition
            && !tr.target_program
        {
            let raw_t = tr.progress(Instant::now());
            if raw_t < 1.0 {
                let comp = compute_transition_composite(
                    stage_rect,
                    tr.kind,
                    tr.direction,
                    tr.color,
                    raw_t,
                );
                let to_tex = if stage_empty {
                    None
                } else {
                    self.preview_texture.as_ref()
                };
                paint_stage_with_transition(
                    &stage_painter,
                    stage_rect,
                    tr.from_texture.as_ref(),
                    to_tex,
                    comp,
                );
                tr.request_next_frame(ui.ctx());
                normal_transition_drawn = true;
            } else {
                clear_normal_transition = true;
            }
        }
        if clear_normal_transition {
            self.active_transition = None;
        }

        if normal_transition_drawn {
            // Transition frame already composited cleanly across stage_rect
        } else if self.profile.preview_enabled
            && !self.preview_paused_by_eco
            && !stage_empty
            && let Some(tex) = &self.preview_texture
        {
            stage_painter.image(
                tex.id(),
                stage_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        } else if self.preview_paused_by_eco && !stage_empty {
            let banner = Rect::from_center_size(stage_rect.center(), Vec2::new(260.0, 56.0));
            stage_painter.text(
                Pos2::new(banner.center().x, banner.min.y + 12.0),
                egui::Align2::CENTER_CENTER,
                "Eco mode: preview paused while live",
                FontId::proportional(12.0),
                TEXT_SECONDARY,
            );
            let mut resume_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(Rect::from_center_size(
                        Pos2::new(banner.center().x, banner.max.y - 14.0),
                        Vec2::new(112.0, 26.0),
                    ))
                    .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
            );
            if resume_ui.button("Show Preview").clicked() {
                self.profile.eco_mode = false;
                self.save_profile();
            }
        } else {
            for layer in &self.active_scene().layers {
                if !layer.visible || !layer.kind.is_visual_renderable() {
                    continue;
                }
                let shown = displayed_layer_rect(&self.active_scene().layers, layer);
                let lr = canvas_to_screen_rect(
                    stage_rect,
                    cw,
                    ch,
                    shown.left(),
                    shown.top(),
                    shown.width(),
                    shown.height(),
                )
                .intersect(stage_rect);
                if lr.width() > 2.0 && lr.height() > 2.0 {
                    stage_painter.rect_filled(lr, CornerRadius::ZERO, BG_DOCK);
                    stage_painter.text(
                        lr.center(),
                        egui::Align2::CENTER_CENTER,
                        layer_display_name(&layer.name),
                        FontId::proportional(12.5),
                        TEXT_SECONDARY,
                    );
                }
            }
        }

        let mut overlay_card_btn_interacted = false;
        if self.profile.preview_enabled && !self.preview_paused_by_eco && !stage_empty {
            let fw_needs_repair = self
                .mobile_cast_firewall
                .as_ref()
                .is_some_and(MobileCastFirewallStatus::needs_repair);
            let fw_has_block = self
                .mobile_cast_firewall
                .as_ref()
                .is_some_and(|f| f.has_block_rule);
            let mut trigger_firewall_repair = false;
            let mut trigger_firewall_recheck = false;
            let mut reconnect_layer_id: Option<String> = None;
            for layer in &self.active_scene().layers {
                if !layer.visible || layer.kind != LayerKind::MobileCast {
                    continue;
                }
                let st = self.mobile_cast_states.get(&layer.id);
                if st.is_some_and(|s| s.state == "streaming") {
                    continue;
                }
                let shown = displayed_layer_rect(&self.active_scene().layers, layer);
                let lr = canvas_to_screen_rect(
                    stage_rect,
                    cw,
                    ch,
                    shown.left(),
                    shown.top(),
                    shown.width(),
                    shown.height(),
                )
                .intersect(stage_rect);
                if lr.width() < 90.0 || lr.height() < 60.0 {
                    continue;
                }
                let proto = layer
                    .payload
                    .get("protocol")
                    .and_then(Value::as_u64)
                    .unwrap_or(1) as u8;
                let is_wireless = matches!(proto, 0 | 1);
                if is_wireless
                    && (self.mobile_cast_firewall.is_none()
                        || (fw_needs_repair
                            && !self.mobile_cast_firewall_inflight
                            && self.last_mobile_cast_firewall_check.elapsed()
                                >= Duration::from_secs(6)))
                {
                    trigger_firewall_recheck = true;
                }
                let default_rcv = if proto == 0 || proto == 2 {
                    "TTLiveStudioAndroid"
                } else {
                    "TTLiveStudioIOS"
                };
                let rcv = layer
                    .payload
                    .get("castName")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(default_rcv);
                let dev_model = st.map(|s| s.device_model.trim()).filter(|m| !m.is_empty());
                let (title, hint) = match proto {
                    1 => (
                        format!("iOS Wireless ({rcv})"),
                        "Screen Mirroring (same Wi-Fi)",
                    ),
                    3 => (
                        dev_model
                            .map_or_else(|| "iOS Wired (USB)".into(), |m| format!("{m} (USB)")),
                        "Unlock iPhone & connect USB",
                    ),
                    0 => (
                        format!("Android Wireless ({rcv})"),
                        "TikTok > LIVE Studio > Cast",
                    ),
                    _ => (
                        dev_model
                            .map_or_else(|| "Android Wired (USB)".into(), |m| format!("{m} (USB)")),
                        "Connect USB & allow in TikTok",
                    ),
                };
                let needs_fw_action = is_wireless && fw_needs_repair;
                let needs_reconnect = !needs_fw_action
                    && st.is_some_and(|s| matches!(s.state.as_str(), "waiting_video" | "error"));
                let sub: &str = match st.map(|s| s.state.as_str()) {
                    Some("connected") => "Connected, waiting for video...",
                    Some("waiting_video" | "error") => st
                        .map(|s| s.message.trim())
                        .filter(|m| !m.is_empty())
                        .unwrap_or("Reconnect phone to retry"),
                    _ if needs_fw_action => {
                        if self.mobile_cast_firewall_inflight {
                            "Allowing firewall..."
                        } else if fw_has_block {
                            "Blocked by Windows Firewall"
                        } else {
                            "Firewall access required"
                        }
                    }
                    _ => "Waiting for phone...",
                };
                let sub_col = if needs_fw_action || needs_reconnect {
                    Color32::from_rgb(245, 195, 105)
                } else {
                    TEXT_SECONDARY
                };
                let show_action_btn = (needs_fw_action || needs_reconnect)
                    && lr.height() >= 88.0
                    && lr.width() >= 124.0;
                let p = stage_painter.with_clip_rect(lr);
                let card_w = (lr.width() - 12.0).clamp(96.0, 260.0);
                let target_card_h = if show_action_btn { 84.0_f32 } else { 66.0_f32 };
                let card_h = target_card_h.min(lr.height() - 8.0);
                let card = Rect::from_center_size(lr.center(), Vec2::new(card_w, card_h));
                p.rect(
                    card,
                    CornerRadius::same(6),
                    Color32::from_rgba_unmultiplied(15, 18, 26, 220),
                    Stroke::new(1.0_f32, BORDER_CONTROL),
                    StrokeKind::Inside,
                );
                let inner_card = card.shrink2(Vec2::new(8.0, 6.0));
                let mut card_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(inner_card)
                        .id_salt(("mc_wait_card", &layer.id))
                        .layout(Layout::top_down(Align::Center)),
                );
                card_ui.set_clip_rect(inner_card);
                card_ui.spacing_mut().item_spacing.y = 3.0;
                card_ui.add(
                    egui::Label::new(RichText::new(title).color(TEXT_PRIMARY).size(11.5).strong())
                        .truncate(),
                );
                card_ui
                    .add(egui::Label::new(RichText::new(sub).color(sub_col).size(10.5)).truncate());
                if show_action_btn {
                    card_ui.add_space(2.0);
                    if needs_fw_action {
                        let btn_lbl = if self.mobile_cast_firewall_inflight {
                            "Allowing..."
                        } else {
                            "Allow Firewall"
                        };
                        let btn_resp = card_ui.add_enabled(
                            !self.mobile_cast_firewall_inflight,
                            egui::Button::new(
                                RichText::new(btn_lbl).color(Color32::WHITE).size(10.5),
                            )
                            .fill(OBS_BLUE_SELECTED)
                            .min_size(Vec2::new(104.0, 22.0)),
                        );
                        if btn_resp.hovered() || btn_resp.is_pointer_button_down_on() {
                            overlay_card_btn_interacted = true;
                        }
                        if btn_resp.clicked() {
                            overlay_card_btn_interacted = true;
                            trigger_firewall_repair = true;
                        }
                    } else {
                        let btn_resp = card_ui.add(
                            egui::Button::new(
                                RichText::new("Reconnect").color(Color32::WHITE).size(10.5),
                            )
                            .fill(OBS_BLUE_SELECTED)
                            .min_size(Vec2::new(92.0, 22.0)),
                        );
                        if btn_resp.hovered() || btn_resp.is_pointer_button_down_on() {
                            overlay_card_btn_interacted = true;
                        }
                        if btn_resp.clicked() {
                            overlay_card_btn_interacted = true;
                            reconnect_layer_id = Some(layer.id.clone());
                        }
                    }
                } else if card.height() >= 58.0 {
                    card_ui.add(
                        egui::Label::new(RichText::new(hint).color(TEXT_MUTED).size(9.5))
                            .truncate(),
                    );
                }
            }
            if let Some(lid) = reconnect_layer_id {
                self.reconnect_mobile_cast_layer(&lid);
            } else if trigger_firewall_repair {
                self.spawn_mobile_cast_firewall_repair();
            } else if trigger_firewall_recheck {
                self.spawn_mobile_cast_firewall_check(self.mobile_cast_firewall.is_some());
            }
        }

        if self.profile.show_canvas_grid {
            let grid_stroke =
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 16));
            let safe_ppp = if ppp.is_finite() && ppp > 0.0 {
                ppp
            } else {
                1.0
            };
            for frac in [1.0_f32 / 3.0, 2.0 / 3.0] {
                let vx =
                    ((stage_rect.min.x + stage_rect.width() * frac) * safe_ppp).round() / safe_ppp;
                let hy =
                    ((stage_rect.min.y + stage_rect.height() * frac) * safe_ppp).round() / safe_ppp;
                stage_painter.line_segment(
                    [
                        Pos2::new(vx, stage_rect.min.y),
                        Pos2::new(vx, stage_rect.max.y),
                    ],
                    grid_stroke,
                );
                stage_painter.line_segment(
                    [
                        Pos2::new(stage_rect.min.x, hy),
                        Pos2::new(stage_rect.max.x, hy),
                    ],
                    grid_stroke,
                );
            }
        }

        // Viewer safe-area guide (portrait only, guide only — never
        // streamed): the TikTok phone UI covers the canvas edges on the
        // viewer's screen (title top, comments/input/gift bottom,
        // action buttons right), so overlay content out there looks
        // "cut" to viewers even though preview and live output share
        // the exact same canvas geometry.
        if self.profile.show_safe_area_guide && ch > cw {
            let safe_canvas = tiktok_safe_area_rect(cw, ch);
            let safe = canvas_to_screen_rect(
                stage_rect,
                cw,
                ch,
                safe_canvas.left(),
                safe_canvas.top(),
                safe_canvas.width(),
                safe_canvas.height(),
            );
            // No red shading over the canvas (owner found it
            // alarming): just a thin outline + small labels. The
            // canvas background itself stays neutral near-black.
            stage_painter.rect_stroke(
                safe,
                CornerRadius::ZERO,
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(245, 158, 11, 140)),
                StrokeKind::Inside,
            );
            stage_painter.text(
                Pos2::new(safe.min.x + 6.0, safe.min.y + 9.0),
                egui::Align2::LEFT_CENTER,
                "Area aman penonton",
                FontId::proportional(11.0),
                Color32::from_rgb(251, 191, 36),
            );
            stage_painter.text(
                Pos2::new(stage_rect.center().x, (safe.max.y + stage_rect.max.y) * 0.5),
                egui::Align2::CENTER_CENTER,
                "Tertutup UI TikTok penonton\n(komentar / tombol / gift)",
                FontId::proportional(11.0),
                Color32::from_rgba_unmultiplied(254, 205, 211, 140),
            );
        }

        stage_painter.rect_stroke(
            stage_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0_f32, Color32::from_rgb(45, 54, 70)),
            StrokeKind::Outside,
        );

        // Studio Mode: Center Transition column + Right Program canvas
        if let (Some(mid_rect), Some(prog_rect)) = (transition_col_rect, program_vp_rect) {
            painter.rect(
                prog_rect,
                CornerRadius::same(5),
                BG_STAGE,
                Stroke::new(1.0_f32, BORDER_DOCK),
                StrokeKind::Inside,
            );
            let prog_name = self
                .profile
                .scenes
                .get(self.program_scene_idx_safe())
                .map_or("Program", |s| s.name.as_str());
            painter.text(
                Pos2::new(prog_rect.center().x, prog_rect.min.y + 11.0),
                egui::Align2::CENTER_CENTER,
                format!("Program: {prog_name}"),
                FontId::proportional(11.5),
                if self.is_live {
                    ACCENT_CRIMSON
                } else {
                    TEXT_SECONDARY
                },
            );
            let prog_inner = Rect::from_min_max(
                Pos2::new(prog_rect.min.x, prog_rect.min.y + 20.0),
                prog_rect.max,
            );
            let (prog_stage, _, _) = compute_zoomed_stage_rect(
                prog_inner,
                cw,
                ch,
                CanvasZoomMode::ScaleToWindow,
                Vec2::ZERO,
                ppp,
            );
            painter.rect_filled(prog_stage, CornerRadius::ZERO, BG_CANVAS);
            let prog_stage_empty = self
                .available_layers(self.program_scene_idx_safe())
                .iter()
                .all(|l| !l.visible || !l.kind.is_visual_renderable());
            let mut prog_transition_drawn = false;
            let mut clear_prog_transition = false;
            if let Some(tr) = &self.active_transition
                && tr.target_program
            {
                let raw_t = tr.progress(Instant::now());
                if raw_t < 1.0 {
                    let comp = compute_transition_composite(
                        prog_stage,
                        tr.kind,
                        tr.direction,
                        tr.color,
                        raw_t,
                    );
                    let to_tex = if prog_stage_empty {
                        None
                    } else {
                        self.program_preview_texture.as_ref()
                    };
                    paint_stage_with_transition(
                        &painter,
                        prog_stage,
                        tr.from_texture.as_ref(),
                        to_tex,
                        comp,
                    );
                    tr.request_next_frame(ui.ctx());
                    prog_transition_drawn = true;
                } else {
                    clear_prog_transition = true;
                }
            }
            if clear_prog_transition {
                self.active_transition = None;
            }
            if !prog_transition_drawn
                && !prog_stage_empty
                && let Some(tex) = self.program_preview_texture.as_ref()
            {
                painter.image(
                    tex.id(),
                    prog_stage,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            painter.rect_stroke(
                prog_stage,
                CornerRadius::ZERO,
                Stroke::new(
                    1.0_f32,
                    if self.is_live {
                        ACCENT_CRIMSON
                    } else {
                        Color32::from_rgb(45, 54, 70)
                    },
                ),
                StrokeKind::Outside,
            );

            // Center Transition button stack
            let mut mid_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(Rect::from_center_size(
                        mid_rect.center(),
                        Vec2::new(mid_rect.width(), 88.0),
                    ))
                    .layout(Layout::top_down(Align::Center)),
            );
            mid_ui.spacing_mut().item_spacing.y = 6.0;
            if mid_ui
                .add(
                    egui::Button::new(
                        RichText::new("Transition")
                            .color(Color32::WHITE)
                            .strong()
                            .size(12.0),
                    )
                    .fill(OBS_BLUE_SELECTED)
                    .min_size(Vec2::new(mid_rect.width() - 4.0, 28.0)),
                )
                .on_hover_text("Push Preview to live Program")
                .clicked()
            {
                self.execute_studio_transition();
            }
            mid_ui.label(
                RichText::new(format!(
                    "{}\n{} ms",
                    self.profile.transition.kind.label(),
                    self.profile.transition.duration_ms
                ))
                .color(TEXT_MUTED)
                .size(10.5),
            );
        }

        let scale_x = stage_rect.width() / cw.max(1.0);
        let scale_y = stage_rect.height() / ch.max(1.0);
        let on_screen = |bounds: Rect| {
            canvas_to_screen_rect(
                stage_rect,
                cw,
                ch,
                bounds.left(),
                bounds.top(),
                bounds.width(),
                bounds.height(),
            )
        };

        if !stage_empty
            && !overlay_card_btn_interacted
            && (vp_resp.clicked() || vp_resp.secondary_clicked())
            && let Some(pos) = vp_resp.interact_pointer_pos()
        {
            let mut picked = None;
            for layer in self.active_scene().layers.iter().rev() {
                if !layer.visible {
                    continue;
                }
                let uv = self.selection_uv(layer);
                let lr = on_screen(displayed_selection_rect(
                    &self.active_scene().layers,
                    layer,
                    uv,
                ));
                if uv.is_positive() && lr.contains(pos) {
                    picked = Some(layer.id.clone());
                    break;
                }
            }
            self.selected_layer_id = picked;
        }

        if !stage_empty
            && !overlay_card_btn_interacted
            && vp_resp.drag_started()
            && let Some(pos) = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| vp_resp.interact_pointer_pos())
        {
            let mut started_drag = None;
            if let Some(sel_id) = &self.selected_layer_id
                && let Some(sel_layer) = self
                    .active_scene()
                    .layers
                    .iter()
                    .find(|l| &l.id == sel_id && l.visible)
            {
                let uv = selected_frame_uv(sel_layer, self.selection_uv(sel_layer));
                let lr = on_screen(displayed_selection_rect(
                    &self.active_scene().layers,
                    sel_layer,
                    uv,
                ));
                if uv.is_positive()
                    && let Some(handle) = hit_test_handles(lr, pos, 9.0)
                    && sel_layer.allows_drag(handle)
                    && !is_frame_layer(sel_layer)
                {
                    started_drag = Some((sel_layer.id.clone(), handle, uv));
                }
            }

            if started_drag.is_none() {
                for layer in self.active_scene().layers.iter().rev() {
                    if !layer.visible || layer.locked || is_frame_layer(layer) {
                        continue;
                    }
                    let uv = self.selection_uv(layer);
                    let lr = on_screen(displayed_selection_rect(
                        &self.active_scene().layers,
                        layer,
                        uv,
                    ));
                    if uv.is_positive()
                        && let Some(handle) = hit_test_handles(lr, pos, 9.0)
                    {
                        started_drag = Some((layer.id.clone(), handle, uv));
                        break;
                    }
                }
            }

            if let Some((layer_id, handle, hit_uv)) = started_drag {
                let raw_layer = self
                    .active_scene()
                    .layers
                    .iter()
                    .find(|l| l.id == layer_id)
                    .cloned();
                if let Some(raw_layer) = raw_layer {
                    self.pending_auto_frame_layers.remove(&layer_id);
                    self.selected_layer_id = Some(layer_id);
                    let parent_transform =
                        layer_parent_transform(&self.active_scene().layers, &raw_layer);
                    let mut drag = ActiveCanvasDrag::start(raw_layer, handle, hit_uv);
                    drag.parent_transform = parent_transform;
                    // Headers have no bridge layer of their own and a
                    // transformed child's bridge geometry is its flattened
                    // rect, so neither can use the single-layer push; the
                    // drag ends with a scene sync instead (below).
                    drag.needs_scene_sync = matches!(
                        drag.raw_layer.kind,
                        LayerKind::Group | LayerKind::NestedScene
                    ) || parent_transform.is_some();
                    // Latch Alt until mouse-up so releasing Alt first cannot stretch the clip.
                    drag.cropping = drag.raw_layer.kind.supports_crop()
                        && !drag.raw_layer.locked
                        && handle != DragHandle::MoveInside
                        && ui.input(|i| i.modifiers.alt);
                    self.active_drag = Some(drag);
                }
            }
        }

        if vp_resp.dragged()
            && let Some(drag_state) = &mut self.active_drag
        {
            let delta_screen = vp_resp.drag_delta();
            if delta_screen.length_sq() > 0.0 {
                let delta_canvas = Vec2::new(
                    delta_screen.x / scale_x.max(0.01),
                    delta_screen.y / scale_y.max(0.01),
                );
                let target_id = drag_state.layer_id.clone();
                let handle = drag_state.handle;
                let should_push =
                    drag_state.last_bridge_push.elapsed() >= Duration::from_millis(100);
                if should_push {
                    drag_state.last_bridge_push = Instant::now();
                }

                let mut updated_clone = None;
                let mut guides = SnapGuides::default();
                let snap_threshold = if self.profile.show_canvas_magnet {
                    12.0
                } else {
                    0.0
                };
                if let Some(l) = self
                    .profile
                    .scenes
                    .get_mut(self.profile.active_scene_idx)
                    .and_then(|s| s.layers.iter_mut().find(|l| l.id == target_id))
                    && l.allows_drag(handle)
                {
                    guides = drag_selection_with_threshold(
                        drag_state,
                        l,
                        delta_canvas,
                        cw,
                        ch,
                        ui.input(|i| i.modifiers.shift),
                        snap_threshold,
                    );
                    // Header/transformed-child drags update the local
                    // preview through flatten; pushing the raw stored
                    // geometry would make live children jump. They sync
                    // once at drag-end instead.
                    if should_push && !drag_state.needs_scene_sync {
                        updated_clone = Some(l.clone());
                    }
                }
                self.snap_guides = guides;
                ui.ctx().request_repaint();
                if let Some(layer_copy) = updated_clone {
                    self.push_single_layer_transform(&layer_copy);
                }
            }
        }

        if vp_resp.drag_stopped()
            && let Some(done_drag) = self.active_drag.take()
        {
            self.snap_guides = SnapGuides::default();
            let found = self
                .active_scene()
                .layers
                .iter()
                .find(|l| l.id == done_drag.layer_id)
                .cloned();
            if let Some(l) = found {
                if done_drag.needs_scene_sync {
                    // Group/NestedScene header (or transformed child):
                    // sync the flattened scene now so live children move
                    // immediately instead of waiting for the next full
                    // sync. In Studio Mode with Preview != Program the
                    // edit stays in Preview (dirty) until Transition, so
                    // it must not leak into the on-air Program scene.
                    self.mark_scene_dirty();
                    if !self.studio_mode
                        || self.program_scene_idx_safe() == self.profile.active_scene_idx
                    {
                        self.trigger_scene_sync();
                    }
                } else {
                    self.push_single_layer_transform(&l);
                    self.save_profile();
                }
            }
        }

        for layer in &self.active_scene().layers {
            if !layer.visible {
                continue;
            }
            if self.selected_layer_id.as_deref() == Some(layer.id.as_str()) {
                let uv = selected_frame_uv(layer, self.selection_uv(layer));
                if !uv.is_positive() {
                    continue;
                }
                let bounds = displayed_selection_rect(&self.active_scene().layers, layer, uv);
                let lr = on_screen(bounds);
                let cropping = self
                    .active_drag
                    .as_ref()
                    .is_some_and(|d| d.layer_id == layer.id && d.cropping);
                let box_col = if cropping {
                    Color32::from_rgb(60, 216, 145)
                } else if layer.locked {
                    STATE_AMBER
                } else {
                    ACCENT_CRIMSON
                };
                painter.rect_stroke(
                    lr,
                    CornerRadius::ZERO,
                    Stroke::new(1.5_f32, box_col),
                    StrokeKind::Outside,
                );

                for (handle, hp) in handle_positions(lr) {
                    if layer.allows_drag(handle) {
                        let hrect = Rect::from_center_size(hp, Vec2::splat(8.0));
                        painter.rect_filled(hrect, CornerRadius::same(1), Color32::WHITE);
                        painter.rect_stroke(
                            hrect,
                            CornerRadius::same(1),
                            Stroke::new(1.5_f32, box_col),
                            StrokeKind::Outside,
                        );
                    }
                }

                if !overlay_card_btn_interacted
                    && self.active_drag.is_none()
                    && let Some(hover_pos) = vp_resp.hover_pos()
                    && let Some(handle) = hit_test_handles(lr, hover_pos, 9.0)
                    && handle != DragHandle::MoveInside
                    && layer.allows_drag(handle)
                {
                    let cursor = match handle {
                        DragHandle::TopLeft | DragHandle::BottomRight => {
                            egui::CursorIcon::ResizeNwSe
                        }
                        DragHandle::TopRight | DragHandle::BottomLeft => {
                            egui::CursorIcon::ResizeNeSw
                        }
                        DragHandle::Left | DragHandle::Right => egui::CursorIcon::ResizeHorizontal,
                        DragHandle::Top | DragHandle::Bottom => egui::CursorIcon::ResizeVertical,
                        DragHandle::MoveInside => egui::CursorIcon::Default,
                    };
                    ui.ctx().set_cursor_icon(cursor);
                    vp_resp
                        .clone()
                        .on_hover_text(canvas_handle_hint(layer.kind));
                }

                // Shift is a temporary aspect-ratio lock; the persistent
                // "Lock aspect ratio" toggle locks it either way.
                let ratio_locking = !cropping
                    && !layer.locked
                    && (layer.ratio_locked || ui.input(|i| i.modifiers.shift))
                    && self.active_drag.as_ref().is_none_or(|d| {
                        d.layer_id == layer.id && d.handle != DragHandle::MoveInside
                    });
                let tag = format!(
                    "{}  {:.0}x{:.0}{}",
                    layer_display_name(&layer.name),
                    bounds.width(),
                    bounds.height(),
                    if cropping {
                        "  · Crop"
                    } else if ratio_locking {
                        "  · Ratio locked"
                    } else {
                        ""
                    }
                );
                let galley = painter.layout_no_wrap(tag, FontId::proportional(11.0), TEXT_PRIMARY);
                let tag_origin = Pos2::new(
                    lr.min.x.max(stage_rect.min.x + 6.0),
                    (lr.min.y - 22.0).max(stage_rect.min.y + 6.0),
                );
                let pill_rect = Rect::from_min_size(
                    tag_origin,
                    Vec2::new(galley.size().x + 12.0, galley.size().y + 4.0),
                );
                painter.rect_filled(
                    pill_rect,
                    CornerRadius::same(3),
                    Color32::from_rgba_unmultiplied(15, 18, 24, 220),
                );
                painter.galley(
                    Pos2::new(pill_rect.min.x + 6.0, pill_rect.min.y + 2.0),
                    galley,
                    TEXT_PRIMARY,
                );
            }
        }

        if self.active_drag.is_some() {
            let guide = Stroke::new(1.0_f32, ACCENT_CRIMSON);
            if let Some(gx) = self.snap_guides.x {
                let x = stage_rect.min.x + gx * scale_x;
                painter.line_segment(
                    [
                        Pos2::new(x, stage_rect.min.y),
                        Pos2::new(x, stage_rect.max.y),
                    ],
                    guide,
                );
            }
            if let Some(gy) = self.snap_guides.y {
                let y = stage_rect.min.y + gy * scale_y;
                painter.line_segment(
                    [
                        Pos2::new(stage_rect.min.x, y),
                        Pos2::new(stage_rect.max.x, y),
                    ],
                    guide,
                );
            }
        }

        if self.active_drag.is_none() {
            let mut source = None;
            let mut edit = None;
            vp_resp.context_menu(|ui| {
                let layers = &self.active_scene().layers;
                if let Some(id) = &self.selected_layer_id
                    && let Some(pos) = layers.iter().position(|l| &l.id == id)
                {
                    let plugin_items = self.plugin_menu_items_for_layer(&layers[pos]);
                    if let Some(action) = layer_menu_items(
                        ui,
                        layers,
                        pos,
                        !self.visual_filter_clipboard.is_empty(),
                        &self.profile.hotkeys,
                        &plugin_items,
                    ) {
                        edit = Some((id.clone(), action));
                    }
                } else {
                    let plugins = self.overlay_plugin_choices();
                    source = sources_add_popup_menu(ui, |k| self.source_available(k), &plugins);
                }
            });
            if let Some((id, action)) = edit {
                self.apply_layer_action(&id, action);
            }
            if let Some(choice) = source {
                self.choose_source(choice);
            }
        }

        if stage_empty {
            let kinds = [
                LayerKind::Monitor,
                LayerKind::Window,
                LayerKind::Game,
                LayerKind::Camera,
                LayerKind::Image,
            ];
            let btn_w = 84.0_f32;
            let gap = 6.0_f32;
            let row_w = btn_w * kinds.len() as f32 + gap * (kinds.len() - 1) as f32;
            let area = Rect::from_center_size(stage_rect.center(), Vec2::new(row_w, 60.0));
            painter.text(
                Pos2::new(area.center().x, area.min.y + 8.0),
                egui::Align2::CENTER_CENTER,
                "Add a source",
                FontId::proportional(12.5),
                TEXT_SECONDARY,
            );
            let mut empty_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(Rect::from_min_max(
                        Pos2::new(area.min.x, area.min.y + 24.0),
                        area.max,
                    ))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            empty_ui.spacing_mut().item_spacing.x = gap;
            for kind in kinds {
                let btn = egui::Button::new(
                    RichText::new(kind.badge())
                        .color(TEXT_PRIMARY)
                        .strong()
                        .size(12.5),
                )
                .fill(BG_DOCK)
                .stroke(Stroke::new(1.0_f32, BORDER_CONTROL))
                .corner_radius(CornerRadius::same(5))
                .min_size(Vec2::new(btn_w, 32.0));
                if empty_ui.add(btn).clicked() {
                    self.quick_add_source(kind);
                }
            }
        }

        ui.add_space(4.0);
        self.ui_canvas_zoom_bar(ui, panel_w);
        ui.add_space(4.0);
        self.ui_transform_quick_bar(ui, panel_w);
    }

    pub(super) fn ui_canvas_zoom_bar(&mut self, ui: &mut egui::Ui, bar_w: f32) {
        ui.allocate_ui_with_layout(
            Vec2::new(bar_w, 22.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let pct = (self.last_canvas_scale * 100.0).round() as i32;
                if ui
                    .add(egui::Button::new(RichText::new("-").size(12.0)).min_size(Vec2::new(22.0, 20.0)))
                    .on_hover_text("Zoom out")
                    .clicked()
                {
                    let next = (self.last_canvas_scale - 0.1).clamp(0.15, 3.0);
                    self.canvas_zoom = CanvasZoomMode::Manual(next);
                }
                ui.label(
                    RichText::new(format!("{pct}%"))
                        .color(TEXT_SECONDARY)
                        .size(11.5),
                );
                if ui
                    .add(egui::Button::new(RichText::new("+").size(12.0)).min_size(Vec2::new(22.0, 20.0)))
                    .on_hover_text("Zoom in")
                    .clicked()
                {
                    let next = (self.last_canvas_scale + 0.1).clamp(0.15, 3.0);
                    self.canvas_zoom = CanvasZoomMode::Manual(next);
                }

                let cur_mode_lbl = match self.canvas_zoom {
                    CanvasZoomMode::ScaleToWindow => "Scale to Window".to_string(),
                    CanvasZoomMode::Manual(z) => format!("Manual ({}%)", (z * 100.0).round() as i32),
                };
                egui::ComboBox::from_id_salt("obs_canvas_zoom_combo")
                    .selected_text(cur_mode_lbl)
                    .width(126.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                matches!(self.canvas_zoom, CanvasZoomMode::ScaleToWindow),
                                "Scale to Window",
                            )
                            .clicked()
                        {
                            self.canvas_zoom = CanvasZoomMode::ScaleToWindow;
                            self.canvas_pan = Vec2::ZERO;
                        }
                        for (lbl, scale) in [
                            ("Canvas (100%)", 1.0_f32),
                            ("50%", 0.5),
                            ("75%", 0.75),
                            ("150%", 1.5),
                            ("200%", 2.0),
                        ] {
                            let active = matches!(self.canvas_zoom, CanvasZoomMode::Manual(z) if (z - scale).abs() < 0.02);
                            if ui.selectable_label(active, lbl).clicked() {
                                self.canvas_zoom = CanvasZoomMode::Manual(scale);
                                self.canvas_pan = Vec2::ZERO;
                            }
                        }
                    });

                let selected_hint = self
                    .selected_layer_id
                    .as_deref()
                    .and_then(|id| self.active_scene().layers.iter().find(|l| l.id == id))
                    .filter(|l| l.visible && l.kind.is_visual_renderable())
                    .map(|l| canvas_handle_hint(l.kind));

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} x {}  |  {} FPS",
                            self.profile.width, self.profile.height, self.profile.fps
                        ))
                        .size(11.0)
                        .color(TEXT_MUTED),
                    );
                    if let Some(hint) = selected_hint
                        && ui.available_width() >= 260.0
                    {
                        ui.add_space(10.0);
                        ui.add(
                            egui::Label::new(RichText::new(hint).size(11.0).color(TEXT_MUTED))
                                .truncate(),
                        );
                    }
                });
            },
        );
    }

    pub(super) fn ui_transform_quick_bar(&mut self, ui: &mut egui::Ui, bar_w: f32) {
        egui::Frame::new()
            .fill(BG_DOCK)
            .stroke(Stroke::new(1.0_f32, BORDER_DOCK))
            .corner_radius(CornerRadius::same(5))
            .inner_margin(Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.set_width((bar_w - 18.0).max(200.0));
                ui.set_height(DOCK_BUTTON_H);
                let sel_id = self
                    .selected_layer_id
                    .clone()
                    .filter(|id| self.active_scene().layers.iter().any(|l| &l.id == id));

                if sel_id.is_none() {
                    ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(
                            RichText::new("No source selected")
                                .size(12.0)
                                .color(TEXT_MUTED),
                        );
                        icon_label_button(
                            ui,
                            ObsIcon::Gear,
                            "Properties",
                            94.0,
                            DOCK_BUTTON_H,
                            false,
                        );
                        icon_label_button(
                            ui,
                            ObsIcon::Filters,
                            "Filters",
                            78.0,
                            DOCK_BUTTON_H,
                            false,
                        );
                    });
                    return;
                }

                let Some(sel_id) = sel_id else {
                    return;
                };
                let mut changed_layer = None;
                let mut bar_action = None;
                // Pos fields show canvas geometry, so they need the
                // parent transform before the layer is borrowed mutably.
                let parent_transform = {
                    let scene = self.active_scene();
                    scene
                        .layers
                        .iter()
                        .find(|l| l.id == sel_id)
                        .and_then(|layer| layer_parent_transform(&scene.layers, layer))
                };

                if let Some(layer) = self
                    .active_scene_mut()
                    .layers
                    .iter_mut()
                    .find(|l| l.id == sel_id)
                {
                    let is_visual = layer.kind.is_visual_renderable();
                    ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let bar_w = ui.available_width();
                        let (ic_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(19.0), Sense::hover());
                        paint_icon(
                            ui.painter(),
                            ic_rect,
                            ObsIcon::for_layer(layer.kind),
                            TEXT_PRIMARY,
                        );
                        let name_max_w = if bar_w < 860.0 { 105.0 } else { 150.0 };
                        ui.scope(|ui| {
                            ui.set_max_width(name_max_w);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(layer_display_name(&layer.name))
                                        .color(TEXT_PRIMARY)
                                        .strong()
                                        .size(12.0),
                                )
                                .truncate(),
                            );
                        });

                        // Exact Ref Image 1 OBS Source Context Buttons: [Gear Properties] [Filters]
                        if icon_label_button(
                            ui,
                            ObsIcon::Gear,
                            "Properties",
                            94.0,
                            DOCK_BUTTON_H,
                            true,
                        )
                        .clicked()
                        {
                            bar_action = Some(LayerAction::Properties);
                        }
                        let flt_count = layer.filters.len();
                        let flt_lbl = if flt_count > 0 {
                            format!("Filters ({flt_count})")
                        } else {
                            "Filters".to_string()
                        };
                        if icon_label_button(
                            ui,
                            ObsIcon::Filters,
                            &flt_lbl,
                            78.0,
                            DOCK_BUTTON_H,
                            is_visual,
                        )
                        .clicked()
                        {
                            bar_action = Some(LayerAction::Filters);
                        }

                        let mut modified = false;
                        if is_visual {
                            if bar_w >= 930.0 {
                                ui.separator();
                                modified |= transform_fields(ui, layer, parent_transform, 4);
                            } else {
                                ui.menu_button(RichText::new("Pos").size(11.5), |ui| {
                                    ui.set_min_width(150.0);
                                    egui::Grid::new("compact_transform_pos_grid")
                                        .num_columns(2)
                                        .spacing([8.0, 5.0])
                                        .show(ui, |ui| {
                                            modified |=
                                                transform_fields(ui, layer, parent_transform, 1);
                                        });
                                });
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;
                                for ((lbl, tip), action) in TRANSFORM_BAR_BUTTONS
                                    .iter()
                                    .zip(TRANSFORM_BAR_ACTIONS)
                                    .rev()
                                {
                                    if ui
                                        .add_enabled(
                                            action.enabled_for(layer),
                                            egui::Button::new(RichText::new(*lbl).size(11.5))
                                                .min_size(Vec2::new(0.0, DOCK_BUTTON_H)),
                                        )
                                        .on_hover_text(*tip)
                                        .clicked()
                                    {
                                        bar_action = Some(action);
                                    }
                                }
                            });
                        }

                        if modified {
                            changed_layer = Some(layer.clone());
                        }
                    });
                }

                if let Some(action) = bar_action {
                    self.apply_layer_action(&sel_id, action);
                }
                if let Some(updated) = changed_layer {
                    self.pending_auto_frame_layers.remove(&updated.id);
                    self.push_single_layer_transform(&updated);
                    self.save_profile();
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_canvas_drag_resizes_one_side_and_shift_drag_keeps_ratio() {
        let mut l = ObsLayer {
            kind: LayerKind::Monitor,
            x: 100.,
            y: 50.,
            width: 1600.,
            height: 900.,
            ..Default::default()
        };
        // Default corner drag (Shift NOT held): only the right and bottom
        // edges move, each by its own cursor delta; top-left stays put.
        let mut drag = ActiveCanvasDrag::start(l.clone(), DragHandle::BottomRight, FULL_VIEWPORT);
        drag_selection(
            &mut drag,
            &mut l,
            Vec2::new(-400., -450.),
            1920.,
            1080.,
            false,
        );
        assert_eq!((l.x, l.y, l.width, l.height), (100., 50., 1200., 450.));
        assert!(!l.ratio_locked);

        // Default bottom-edge drag: only the bottom edge moves. Width, x
        // and the top edge are unchanged even if the cursor drifts sideways.
        let mut edge_drag = ActiveCanvasDrag::start(l.clone(), DragHandle::Bottom, FULL_VIEWPORT);
        drag_selection(
            &mut edge_drag,
            &mut l,
            Vec2::new(500., 150.),
            1920.,
            1080.,
            false,
        );
        assert_eq!((l.x, l.y, l.width, l.height), (100., 50., 1200., 600.));

        // Holding Shift applies a temporary aspect-ratio lock without
        // mutating the persistent `ratio_locked` toggle.
        let mut drag = ActiveCanvasDrag::start(l.clone(), DragHandle::BottomRight, FULL_VIEWPORT);
        drag_selection(&mut drag, &mut l, Vec2::new(-300., 0.), 1920., 1080., true);
        assert_eq!((l.x, l.y, l.width, l.height), (100., 50., 900., 450.));
        assert!(!l.ratio_locked);

        // With the "Lock aspect ratio" toggle on (e.g. Camera), dragging
        // stays proportional even without Shift.
        l.ratio_locked = true;
        let mut edge_drag = ActiveCanvasDrag::start(l.clone(), DragHandle::Bottom, FULL_VIEWPORT);
        drag_selection(
            &mut edge_drag,
            &mut l,
            Vec2::new(0., 45.),
            1920.,
            1080.,
            false,
        );
        assert_eq!((l.x, l.y, l.width, l.height), (100., 50., 990., 495.));
        assert!(l.ratio_locked);
    }

    #[test]
    fn canvas_magnet_toggle_controls_edge_snapping() {
        let mut layer = ObsLayer {
            kind: LayerKind::Text,
            x: 20.0,
            y: 40.0,
            width: 200.0,
            height: 80.0,
            ..Default::default()
        };
        let mut drag =
            ActiveCanvasDrag::start(layer.clone(), DragHandle::MoveInside, FULL_VIEWPORT);
        drag_selection_with_threshold(
            &mut drag,
            &mut layer,
            Vec2::new(-15.0, 0.0),
            1920.0,
            1080.0,
            false,
            0.0,
        );
        assert_eq!(layer.x, 5.0);

        let mut snap_layer = ObsLayer {
            x: 20.0,
            ..layer.clone()
        };
        let mut snapped =
            ActiveCanvasDrag::start(snap_layer.clone(), DragHandle::MoveInside, FULL_VIEWPORT);
        drag_selection_with_threshold(
            &mut snapped,
            &mut snap_layer,
            Vec2::new(-15.0, 0.0),
            1920.0,
            1080.0,
            false,
            12.0,
        );
        assert_eq!(snap_layer.x, 0.0);
    }

    #[test]
    fn alt_drag_crops_cleanly_without_conflict_with_shift_and_hints_match_crop_support() {
        let mut l = ObsLayer {
            kind: LayerKind::Camera,
            x: 20.,
            y: 30.,
            width: 640.,
            height: 360.,
            source_width: 1280.,
            source_height: 720.,
            ratio_locked: true,
            ..Default::default()
        };
        let mut drag = ActiveCanvasDrag::start(l.clone(), DragHandle::TopLeft, FULL_VIEWPORT);
        drag.cropping = true;
        // Alt+Drag crops cleanly whether Shift is released or pressed during the drag.
        drag_selection(&mut drag, &mut l, Vec2::new(40., 10.), 1920., 1080., false);
        assert_eq!((l.x, l.y, l.width, l.height), (60., 40., 600., 350.));
        assert_eq!(l.crop_edges(), [80., 20., 0., 0.]);

        drag_selection(&mut drag, &mut l, Vec2::new(20., 15.), 1920., 1080., true);
        assert_eq!((l.x, l.y, l.width, l.height), (80., 55., 580., 335.));
        assert_eq!(l.crop_edges(), [120., 50., 0., 0.]);
        assert!(l.ratio_locked);

        assert_eq!(
            canvas_handle_hint(LayerKind::Camera),
            "Drag to resize one side · Shift+Drag keep ratio · Alt+Drag crop"
        );
        assert_eq!(
            canvas_handle_hint(LayerKind::Color),
            "Drag to resize one side · Shift+Drag keep ratio"
        );
    }

    #[test]
    fn media_crop_drag_keeps_scale_and_restores_without_decoder_changes() {
        let mut l = ObsLayer {
            kind: LayerKind::Media,
            x: 10.,
            y: 15.,
            width: 960.,
            height: 540.,
            source_width: 1920.,
            source_height: 1080.,
            media_path: "clip.mp4".into(),
            ..Default::default()
        };
        let original = l.clone();
        let mut drag = ActiveCanvasDrag::start(l.clone(), DragHandle::TopLeft, FULL_VIEWPORT);
        drag.cropping = true;
        drag_selection(&mut drag, &mut l, Vec2::new(80., 20.), 1920., 1080., false);
        assert_eq!((l.x, l.y, l.width, l.height), (90., 35., 880., 520.));
        assert_eq!(l.crop_edges(), [160., 40., 0., 0.]);
        assert_eq!(l.to_bridge_json()["cropLeft"], 160.);
        l.set_media_crop([0.; 4]);
        assert_eq!(l, original);
    }

    #[test]
    fn media_crop_respects_flips_limit_and_position_lock() {
        let mut l = ObsLayer {
            kind: LayerKind::Media,
            x: 0.,
            y: 0.,
            width: 540.,
            height: 960.,
            source_width: 1080.,
            source_height: 1920.,
            flip_h: true,
            flip_v: true,
            ..Default::default()
        };
        l.drag_media_crop(DragHandle::BottomRight, Vec2::new(-50., -100.));
        assert_eq!(l.crop_edges(), [100., 200., 0., 0.]);
        assert_eq!((l.x, l.y), (0., 0.));
        l.drag_media_crop(DragHandle::Left, Vec2::new(5000., 0.));
        assert_eq!((l.x, l.width, l.crop_left), (458., 32., 100.));
        l.locked = true;
        let old = l.clone();
        l.drag_media_crop(DragHandle::Right, Vec2::new(40., 0.));
        assert_eq!(l, old);
    }

    #[test]
    fn idle_browser_is_click_through_but_has_a_selected_transform_frame() {
        for (width, height) in [(1080.0, 1920.0), (1920.0, 1080.0)] {
            let layer = ObsLayer {
                kind: LayerKind::Browser,
                width,
                height,
                source_width: width,
                source_height: height,
                ..Default::default()
            };
            let idle = browser_hit_uv(&layer, Rect::from_min_max(Pos2::ZERO, Pos2::ZERO));
            assert!(!idle.is_positive());
            let frame = selected_frame_uv(&layer, idle);
            assert_eq!(frame, FULL_VIEWPORT);
            let bounds = selection_rect(&layer, frame);
            assert_eq!(bounds.size(), Vec2::new(width, height));
            assert_eq!(
                hit_test_handles(bounds, bounds.center(), 9.0),
                Some(DragHandle::MoveInside)
            );
            for (handle, point) in handle_positions(bounds) {
                assert_eq!(hit_test_handles(bounds, point, 9.0), Some(handle));
            }
            let alert = Rect::from_min_max(Pos2::ZERO, Pos2::new(0.5, 0.25));
            assert_eq!(
                selected_frame_uv(&layer, browser_hit_uv(&layer, alert)),
                alert
            );
        }
    }

    #[test]
    fn browser_selection_tracks_alerts_without_cropping_the_next_one() {
        let mut layer = ObsLayer {
            kind: LayerKind::Browser,
            width: 800.0,
            height: 600.0,
            source_width: 1600.0,
            source_height: 1200.0,
            x: 100.0,
            y: 40.0,
            ..Default::default()
        };
        let alert = Rect::from_min_max(Pos2::new(0.25, 0.0), Pos2::new(0.75, 0.25));
        let uv = browser_hit_uv(&layer, alert);
        let box_rect = selection_rect(&layer, uv);
        assert_eq!(
            box_rect,
            Rect::from_min_max(Pos2::new(300.0, 40.0), Pos2::new(700.0, 190.0))
        );
        assert_eq!(
            hit_test_handles(box_rect, Pos2::new(350.0, 350.0), 9.0),
            None
        );
        assert_eq!(
            hit_test_handles(box_rect, box_rect.center(), 9.0),
            Some(DragHandle::MoveInside)
        );
        let mut drag = ActiveCanvasDrag::start(layer.clone(), DragHandle::BottomRight, uv);
        drag_selection(
            &mut drag,
            &mut layer,
            Vec2::new(80.0, 30.0),
            1280.0,
            720.0,
            false,
        );
        let resized = selection_rect(&layer, uv);
        assert_eq!(resized.min, box_rect.min);
        assert_eq!(resized.max, Pos2::new(780.0, 220.0));
        assert_eq!(
            (layer.source_width, layer.source_height, layer.crop_bottom),
            (1600.0, 1200.0, 0.0)
        );
        let mut drag = ActiveCanvasDrag::start(layer.clone(), DragHandle::MoveInside, uv);
        drag_selection(
            &mut drag,
            &mut layer,
            Vec2::new(-297.0, 55.0),
            1280.0,
            720.0,
            false,
        );
        assert_eq!(selection_rect(&layer, uv).min, Pos2::new(0.0, 95.0));
        let small = Rect::from_min_max(Pos2::new(0.5, 0.5), Pos2::new(0.75, 0.625));
        let next = selection_rect(&layer, browser_hit_uv(&layer, small));
        assert_eq!(next.min, Pos2::new(240.0, 455.0));
        assert_eq!(next.size(), Vec2::new(240.0, 90.0));
        assert!(!browser_hit_uv(&layer, Rect::from_min_max(Pos2::ZERO, Pos2::ZERO)).is_positive());
        assert_eq!(browser_hit_uv(&layer, FULL_VIEWPORT), FULL_VIEWPORT);
    }

    #[test]
    fn browser_selection_respects_manual_crop_and_flipped_video() {
        let layer = ObsLayer {
            kind: LayerKind::Browser,
            source_width: 800.0,
            source_height: 600.0,
            crop_left: 200.0,
            crop_right: 200.0,
            crop_bottom: 300.0,
            flip_h: true,
            flip_v: true,
            ..Default::default()
        };
        let alert = Rect::from_min_max(Pos2::new(0.125, 0.0), Pos2::new(0.5, 0.125));
        assert_eq!(
            browser_hit_uv(&layer, alert),
            Rect::from_min_max(Pos2::new(0.5, 0.75), Pos2::new(1.0, 1.0))
        );
        let outside = Rect::from_min_max(Pos2::new(0.0, 0.625), Pos2::new(1.0, 1.0));
        assert!(!browser_hit_uv(&layer, outside).is_positive());
    }

    #[test]
    fn group_child_selection_and_drag_follow_the_parent_transform() {
        // Header moved to (100, 50), resized to half size: the child
        // stored at (480, 270) 960x540 is drawn at (340, 185) 480x270.
        let header = ObsLayer {
            id: "grp".into(),
            kind: LayerKind::Group,
            x: 100.0,
            y: 50.0,
            width: 960.0,
            height: 540.0,
            source_width: 1920.0,
            source_height: 1080.0,
            ..Default::default()
        };
        let mut child = ObsLayer {
            id: "child".into(),
            kind: LayerKind::Image,
            x: 480.0,
            y: 270.0,
            width: 960.0,
            height: 540.0,
            group_id: Some("grp".into()),
            ..Default::default()
        };
        let layers = vec![child.clone(), header.clone()];
        let bounds = displayed_selection_rect(&layers, &child, FULL_VIEWPORT);
        assert_eq!(bounds.min, Pos2::new(340.0, 185.0));
        assert_eq!(bounds.size(), Vec2::new(480.0, 270.0));

        // Move drag: 20 canvas px = 40 stored px at 0.5 parent scale, so
        // the box tracks the cursor instead of moving at half speed.
        let mut drag =
            ActiveCanvasDrag::start(child.clone(), DragHandle::MoveInside, FULL_VIEWPORT);
        drag.parent_transform = layer_parent_transform(&layers, &child);
        drag_selection(
            &mut drag,
            &mut child,
            Vec2::new(20.0, 10.0),
            1920.0,
            1080.0,
            false,
        );
        assert_eq!((child.x, child.y), (520.0, 290.0));
        let layers = vec![child.clone(), header.clone()];
        assert_eq!(
            displayed_selection_rect(&layers, &child, FULL_VIEWPORT).min,
            Pos2::new(360.0, 195.0)
        );

        // Bottom-edge drag: only the displayed bottom edge moves (per-side
        // resize preserved under the parent transform).
        let mut drag = ActiveCanvasDrag::start(child.clone(), DragHandle::Bottom, FULL_VIEWPORT);
        drag.parent_transform = layer_parent_transform(&layers, &child);
        drag_selection(
            &mut drag,
            &mut child,
            Vec2::new(0.0, 27.0),
            1920.0,
            1080.0,
            false,
        );
        assert_eq!((child.x, child.y, child.width), (520.0, 290.0, 960.0));
        assert_eq!(child.height, 594.0);
        let layers = vec![child.clone(), header.clone()];
        let bounds = displayed_selection_rect(&layers, &child, FULL_VIEWPORT);
        assert_eq!(bounds.min, Pos2::new(360.0, 195.0));
        assert_eq!(bounds.size(), Vec2::new(480.0, 297.0));

        // Flipped parent: canvas Right handle is the stored Left edge.
        // Dragging it right widens the displayed box to the right while
        // its left edge stays anchored.
        let mut flip_header = header;
        flip_header.flip_h = true;
        let mut child = ObsLayer {
            x: 480.0,
            y: 270.0,
            width: 960.0,
            height: 540.0,
            ..child
        };
        let layers = vec![child.clone(), flip_header.clone()];
        let before = displayed_selection_rect(&layers, &child, FULL_VIEWPORT);
        assert_eq!(before.min, Pos2::new(340.0, 185.0));
        let mut drag = ActiveCanvasDrag::start(child.clone(), DragHandle::Right, FULL_VIEWPORT);
        drag.parent_transform = layer_parent_transform(&layers, &child);
        drag_selection(
            &mut drag,
            &mut child,
            Vec2::new(48.0, 0.0),
            1920.0,
            1080.0,
            false,
        );
        let layers = vec![child.clone(), flip_header];
        let after = displayed_selection_rect(&layers, &child, FULL_VIEWPORT);
        assert_eq!(after.min, before.min);
        assert_eq!(after.width(), before.width() + 48.0);
        assert_eq!(after.height(), before.height());
    }

    #[test]
    fn cold_scene_waits_for_upload_but_an_unavailable_source_does_not_stick() {
        let start = Instant::now();
        let mut fade = ActiveTransitionAnim {
            kind: SceneTransitionKind::Fade,
            duration_ms: 500,
            direction: 0,
            color: [0; 4],
            target_program: true,
            from_texture: None,
            created_at: start,
            started_at: None,
        };
        let ready = start + Duration::from_secs(2);
        assert_eq!(fade.progress(ready), 0.0);
        assert_eq!(fade.progress(start + Duration::from_secs(10)), 1.0);
        fade.started_at = Some(ready);
        assert_eq!(fade.progress(ready + Duration::from_millis(250)), 0.5);
    }

    #[test]
    fn consecutive_frames_reuse_storage_but_orientation_changes_resize_it() {
        let ctx = egui::Context::default();
        let mut slot = None;
        for (size, expected_pos) in [
            ([16, 9], None),
            ([16, 9], Some([0, 0])),
            ([9, 16], None),
            ([9, 16], Some([0, 0])),
        ] {
            upload_frame(
                &ctx,
                &mut slot,
                "preview",
                Arc::new(ColorImage::new(size, Color32::BLUE)),
                TextureOptions::LINEAR,
            );
            let texture = slot.as_ref().unwrap();
            assert_eq!(texture.size(), size);
            let delta = ctx.tex_manager().write().take_delta();
            let (_, update) = delta
                .set
                .iter()
                .find(|(id, _)| *id == texture.id())
                .unwrap();
            assert_eq!(update.pos, expected_pos);
        }
    }

    #[test]
    fn alert_batch_survives_feed_eviction_without_replaying_previous_alerts() {
        let mut feed = LiveFeedState::default();
        for _ in 0..crate::obs_model::MAX_LIVE_FEED_ITEMS {
            feed.push_host_chat("Host", "", "chat");
        }
        for (id, kind) in [("a", "follow"), ("b", "gift"), ("c", "share")] {
            let added = feed.ingest_im_events(
                &json!({"events": [{"kind": kind, "msgId": id}, {"kind": "ignored"}]}),
                "",
            );
            let mut batch = appended_feed_items(&feed, added);
            assert_eq!(feed.items[batch.next().unwrap()].id, id);
            assert_eq!(batch.next(), None);
        }
    }

    #[test]
    fn friendly_user_error_redacts_internal_pipes_and_os_error_codes() {
        assert_eq!(
            friendly_user_error(
                r"Timed out connecting to Named Pipe \\.\pipe\ttl_res_abc123: The system cannot find the file specified. (os error 2)"
            ),
            "Streaming engine failed to connect. Please restart the app."
        );
        assert_eq!(
            friendly_user_error("Bridge process disconnected unexpectedly"),
            "Streaming engine failed to connect. Please restart the app."
        );
        assert_eq!(
            friendly_user_error("RPC call timed out after 15s"),
            "Request timed out. Please try again."
        );
        assert_eq!(
            friendly_user_error("Failed reading config (os error 5)"),
            "Failed reading config"
        );
        assert_eq!(
            friendly_user_error("   "),
            "Something went wrong. Please try again."
        );
        assert_eq!(
            friendly_user_error("Add a visible source before recording."),
            "Add a visible source before recording."
        );
    }
}

#[cfg(test)]
mod reconnect_and_frame_tests {
    use super::*;

    #[test]
    fn stop_during_backoff_discards_previous_failure() {
        let stop = AtomicBool::new(false);
        let mut calls = 0;
        let result = retry_reconnect(
            &stop,
            |_, _| stop.store(true, Ordering::SeqCst),
            || {
                calls += 1;
                Err::<(), _>("offline")
            },
        );
        assert_eq!(result, None);
        assert_eq!(calls, 1);
    }

    #[test]
    fn stop_while_start_is_running_cancels_result() {
        let stop = AtomicBool::new(false);
        let result = retry_reconnect(
            &stop,
            |_, _| panic!(),
            || {
                stop.store(true, Ordering::SeqCst);
                Ok::<_, ()>(())
            },
        );
        assert_eq!(result, None);
    }

    #[test]
    fn reconnect_stops_at_success_or_third_failure() {
        for success in 1..=4 {
            let mut calls = 0;
            let mut delays = Vec::new();
            let result = retry_reconnect(
                &AtomicBool::new(false),
                |_, delay| delays.push(delay),
                || {
                    calls += 1;
                    if calls == success { Ok(()) } else { Err(calls) }
                },
            );
            assert_eq!(calls, success.min(3));
            assert_eq!(delays, [2000, 5000][..calls - 1]);
            assert_eq!(result, Some(if success <= 3 { Ok(()) } else { Err(3) }));
        }
    }

    #[test]
    fn shared_preview_is_reclaimable_after_both_uploads() {
        let image = Arc::new(ColorImage::new([1, 1], egui::Color32::BLACK));
        let mut frames = Vec::new();
        track_frame(&mut frames, &image);
        track_frame(&mut frames, &image);
        drop(image);
        assert_eq!(frames.len(), 1);
        assert!(Arc::into_inner(frames.pop().unwrap()).is_some());
    }
}
