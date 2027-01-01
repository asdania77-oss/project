use super::*;
use crate::obs_model::classify_hardware_tier;

/// Ordered, coalescing queue for `mediasdk.updateLayerTransform`
/// pushes (see `push_single_layer_transform`).
fn transform_push_sender()
-> &'static std::sync::mpsc::SyncSender<(Arc<BridgeClient>, String, Value)> {
    use std::sync::OnceLock;
    static SENDER: OnceLock<std::sync::mpsc::SyncSender<(Arc<BridgeClient>, String, Value)>> =
        OnceLock::new();
    SENDER.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<(Arc<BridgeClient>, String, Value)>(256);
        thread::Builder::new()
            .name("transform-push".into())
            .spawn(move || {
                while let Ok(first) = rx.recv() {
                    let mut batch = vec![first];
                    while let Ok(item) = rx.try_recv() {
                        batch.push(item);
                    }
                    // Keep only the newest update per layer id,
                    // preserving the order of last occurrence.
                    let mut order: Vec<usize> = Vec::new();
                    for (i, (_, id, _)) in batch.iter().enumerate() {
                        if batch[i + 1..].iter().all(|(_, other, _)| other != id) {
                            order.push(i);
                        }
                    }
                    for i in order {
                        let (client, id, layer_json) = &batch[i];
                        let _ = client.call(
                            "mediasdk.updateLayerTransform",
                            json!({ "id": id, "layer": layer_json }),
                            Duration::from_secs(5),
                        );
                    }
                }
            })
            .expect("spawn transform-push thread");
        tx
    })
}

// Arm the worker one frame early rather than waiting for the first UI repaint
// after the deadline. Don't hold an Eco Mode job (and its scene) for hundreds of ms.
fn preview_tick(last: Instant, now: Instant, interval: Duration) -> Option<Instant> {
    let due = last + interval;
    if now < last || (now < due && interval > Duration::from_millis(33)) {
        return None;
    }
    Some(if now.saturating_duration_since(due) < interval / 2 {
        due
    } else {
        now
    })
}

/// Whether a layer is actually shown inside its scene: its own visibility
/// plus its group's (mirrors `flatten_scene_layers` group handling).
pub(in crate::app) fn layer_shown_in_scene(scene: &ObsScene, layer: &ObsLayer) -> bool {
    layer.visible
        && layer.group_id.as_ref().is_none_or(|group| {
            scene
                .layers
                .iter()
                .find(|l| l.id == *group && l.kind == LayerKind::Group)
                .is_none_or(|g| g.visible)
        })
}

/// Scene indices whose contents can reach the screen right now: the
/// Preview (active) scene, the Program scene, and — transitively, depth
/// capped like `flatten_scene_layers` — scenes nested into either through
/// a shown NestedScene layer. Periodic/event work that only matters
/// on-screen (slideshow advance, Gift Goal / Top 3 / interaction overlay
/// renders) is restricted to these scenes; everything else catches up
/// from its stale state the next time it becomes visible.
pub(in crate::app) fn visible_scene_idxs(
    scenes: &[ObsScene],
    preview_idx: usize,
    program_idx: usize,
) -> HashSet<usize> {
    let mut visible: HashSet<usize> = HashSet::new();
    let mut frontier: Vec<usize> = Vec::new();
    for idx in [preview_idx, program_idx] {
        if idx < scenes.len() && visible.insert(idx) {
            frontier.push(idx);
        }
    }
    // Breadth-first over nested scenes; `visible` doubles as the cycle guard.
    for _ in 0..4 {
        let mut next = Vec::new();
        for idx in frontier.drain(..) {
            for layer in &scenes[idx].layers {
                if layer.kind != LayerKind::NestedScene
                    || !layer_shown_in_scene(&scenes[idx], layer)
                {
                    continue;
                }
                if let Some(nested) = scenes.iter().position(|s| s.id == layer.nested_scene_id)
                    && visible.insert(nested)
                {
                    next.push(nested);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    visible
}

#[test]
fn visible_scene_idxs_cover_preview_program_and_shown_nested_only() {
    let scene = |id: &str, layers: Vec<ObsLayer>| ObsScene {
        id: id.into(),
        name: id.into(),
        layers,
    };
    let nested = |target: &str, visible: bool| ObsLayer {
        kind: LayerKind::NestedScene,
        nested_scene_id: target.into(),
        visible,
        ..ObsLayer::default()
    };
    let scenes = vec![
        scene("preview", vec![nested("inner", true)]),
        scene("program", vec![nested("hidden_inner", false)]),
        scene("inner", vec![nested("deep", true)]),
        scene("deep", vec![]),
        scene("hidden_inner", vec![]),
        scene("offscreen", vec![]),
    ];
    let visible = visible_scene_idxs(&scenes, 0, 1);
    assert_eq!(visible, HashSet::from([0, 1, 2, 3]));
    // Same scene on both buses, out-of-range indices tolerated.
    assert_eq!(visible_scene_idxs(&scenes, 5, 5), HashSet::from([5]));
    assert!(visible_scene_idxs(&scenes, 99, 99).is_empty());
    // A layer in a hidden group is not shown.
    let group = ObsLayer {
        id: "g".into(),
        kind: LayerKind::Group,
        visible: false,
        ..ObsLayer::default()
    };
    let child = ObsLayer {
        group_id: Some("g".into()),
        visible: true,
        ..ObsLayer::default()
    };
    let grouped = scene("grouped", vec![group, child]);
    assert!(!layer_shown_in_scene(&grouped, &grouped.layers[1]));
}

/// Maps a screen-space cursor position into source coordinates for
/// cursor-follow zoom. `bounds` is the captured area in physical screen
/// pixels `(left, top, width, height)` — a display rect or a window client
/// rect, both read under a per-monitor-DPI-aware thread context, so they
/// share the cursor's physical-pixel space at any Windows display scaling
/// (100%/125%/150%...). The source size may be in different units (e.g. a
/// logical 1536x864 source for a physical 1920x1080 display at 125%), so
/// the mapping is by ratio, never by raw offset: the same fraction across
/// the bounds is the same fraction across the source, and crop values stay
/// in the source units the bridge/compositor expect.
///
/// The `+ 0.5` uses the center of the cursor's hotspot pixel: Win32 reports
/// the integer pixel the hotspot is in, and that pixel spans
/// `[n, n + 1)` in continuous coordinates, so its center is `n + 0.5`.
/// Without it the zoom window centers half a source pixel up-left of the
/// cursor (magnified by the zoom scale on the canvas).
///
/// Returns `None` when the cursor is outside `bounds`.
#[cfg(any(test, target_os = "windows"))]
fn pointer_focus_in_source(
    pointer: (i32, i32),
    bounds: (i32, i32, i32, i32),
    source_w: f32,
    source_h: f32,
) -> Option<(f32, f32)> {
    let (left, top, width, height) = bounds;
    if width <= 0
        || height <= 0
        || !source_w.is_finite()
        || !source_h.is_finite()
        || source_w <= 0.0
        || source_h <= 0.0
        || pointer.0 < left
        || pointer.1 < top
        || pointer.0 >= left + width
        || pointer.1 >= top + height
    {
        return None;
    }
    let dx = (pointer.0 - left) as f32 + 0.5;
    let dy = (pointer.1 - top) as f32 + 0.5;
    // Multiply before dividing so the common 1:1 case (source size equals
    // bounds size) is exact instead of accumulating division rounding.
    Some((dx * source_w / width as f32, dy * source_h / height as f32))
}

#[cfg(target_os = "windows")]
fn apply_zoom_follow_to_layer(
    layer: &mut ObsLayer,
    pointer: (i32, i32),
    displays: &[(String, (i32, i32, i32, i32))],
    preview_windows: &HashMap<String, (u64, u32)>,
) {
    if !layer.visible || !layer.zoom_follow_enabled() {
        return;
    }
    let bounds = match layer.kind {
        LayerKind::Monitor => {
            let did = layer.payload["did"]
                .as_str()
                .filter(|did| !did.is_empty())
                .unwrap_or(&layer.source_key);
            displays
                .iter()
                .find(|(id, _)| id.eq_ignore_ascii_case(did))
                .or_else(|| {
                    displays
                        .iter()
                        .find(|(id, _)| id.eq_ignore_ascii_case(&layer.source_key))
                })
                .map(|(_, bounds)| *bounds)
        }
        LayerKind::Window | LayerKind::Game => {
            let hwnd = preview_windows
                .get(&layer.id)
                .map(|(hwnd, _)| *hwnd)
                .filter(|hwnd| *hwnd != 0)
                .unwrap_or_else(|| crate::obs_model::parse_json_u64(&layer.payload["hwnd"]));
            crate::win_preview::window_client_screen_bounds(hwnd)
        }
        _ => None,
    };
    let Some(bounds) = bounds.filter(|(_, _, width, height)| *width > 0 && *height > 0) else {
        return;
    };
    let Some((focus_x, focus_y)) =
        pointer_focus_in_source(pointer, bounds, layer.source_width, layer.source_height)
    else {
        return;
    };
    if let Some((crop_left, crop_top, crop_right, crop_bottom)) =
        crate::obs_model::zoom_follow_crop(layer, focus_x, focus_y, layer.zoom_follow_scale())
    {
        layer.crop_left = crop_left;
        layer.crop_top = crop_top;
        layer.crop_right = crop_right;
        layer.crop_bottom = crop_bottom;
    }
}

#[test]
fn early_repaints_and_late_frames_do_not_shift_every_following_preview() {
    let start = Instant::now();
    let ms = Duration::from_millis;
    let at = |n| start + ms(n);
    let armed = preview_tick(start, at(6), ms(16)).unwrap();
    assert_eq!(armed, at(16));
    assert_eq!(preview_tick(armed, at(10), ms(16)), None);
    let tick = preview_tick(start, at(19), ms(16)).unwrap();
    assert_eq!(preview_tick(tick, at(32), ms(16)), Some(at(32)));
    let resumed = preview_tick(tick, at(300), ms(16)).unwrap();
    assert_eq!(preview_tick(resumed, at(301), ms(16)), Some(at(316)));
    assert_eq!(preview_tick(start, at(6), ms(200)), None);
    let armed = preview_tick(start, at(17), ms(33)).unwrap();
    assert_eq!(armed, at(33));
    assert_eq!(preview_tick(armed, at(25), ms(33)), None);
    assert_eq!(preview_tick(armed, at(36), ms(33)), Some(at(66)));
}

#[cfg(target_os = "windows")]
#[test]
fn zoom_follow_applies_source_crop_around_the_pointer_at_selected_scale() {
    let mut layer = ObsLayer {
        kind: LayerKind::Monitor,
        source_width: 1920.0,
        source_height: 1080.0,
        payload: json!({"did":"display-1"}),
        ..ObsLayer::default()
    };
    layer.set_zoom_follow_enabled(true);
    layer.set_zoom_follow_scale(4.0);
    apply_zoom_follow_to_layer(
        &mut layer,
        (500, 300),
        &[("display-1".into(), (0, 0, 1920, 1080))],
        &HashMap::new(),
    );
    let actual = [
        layer.crop_left,
        layer.crop_top,
        layer.crop_right,
        layer.crop_bottom,
    ];
    // Focus is the center of hotspot pixel (500, 300), i.e. (500.5, 300.5);
    // the 480x270 zoom window (1920x1080 at 4x) centers exactly on it.
    let expected = [260.5, 165.5, 1179.5, 644.5];
    assert!(
        actual
            .into_iter()
            .zip(expected)
            .all(|(actual, expected)| (actual - expected).abs() < 0.001)
    );
}

#[test]
fn pointer_focus_maps_screen_to_source_by_ratio_with_pixel_center() {
    let close = |actual: Option<(f32, f32)>, expected: (f32, f32)| {
        let (x, y) = actual.expect("focus inside bounds");
        assert!(
            (x - expected.0).abs() < 0.001 && (y - expected.1).abs() < 0.001,
            "({x}, {y}) != {expected:?}"
        );
    };
    // 1:1 physical source: focus is the hotspot pixel's center.
    close(
        pointer_focus_in_source((500, 300), (0, 0, 1920, 1080), 1920.0, 1080.0),
        (500.5, 300.5),
    );
    // Secondary display left of primary (negative origin), same size.
    close(
        pointer_focus_in_source((-1420, 372), (-1920, 72, 1920, 1080), 1920.0, 1080.0),
        (500.5, 300.5),
    );
    // 125% Windows scaling: physical bounds 1920x1080, logical source
    // 1536x864. Center of the display maps to center of the source, and a
    // quarter across maps to a quarter across — ratio, not raw offset.
    close(
        pointer_focus_in_source((959, 539), (0, 0, 1920, 1080), 1536.0, 864.0),
        (767.6, 431.6),
    );
    close(
        pointer_focus_in_source((479, 269), (0, 0, 1920, 1080), 1536.0, 864.0),
        (383.6, 215.6),
    );
    // Window client area offset on screen, source smaller than client
    // (capture downscaled): fractions still line up.
    close(
        pointer_focus_in_source((300, 250), (100, 50, 800, 600), 400.0, 300.0),
        (100.25, 100.25),
    );
    // Outside the bounds (each side), degenerate bounds/source: no focus.
    for pointer in [(-1, 300), (1920, 300), (500, -1), (500, 1080)] {
        assert_eq!(
            pointer_focus_in_source(pointer, (0, 0, 1920, 1080), 1920.0, 1080.0),
            None
        );
    }
    assert_eq!(
        pointer_focus_in_source((0, 0), (0, 0, 0, 1080), 1920.0, 1080.0),
        None
    );
    assert_eq!(
        pointer_focus_in_source((0, 0), (0, 0, 1920, 1080), f32::NAN, 1080.0),
        None
    );
}

fn media_picker_path(bytes: &[u8]) -> Result<Option<&str>, String> {
    let path = std::str::from_utf8(bytes)
        .map_err(|_| "The media picker returned an invalid UTF-8 path.".to_string())?
        .trim_start_matches('\u{feff}')
        .trim_end_matches(['\r', '\n']);
    if path.trim().is_empty() {
        return Ok(None);
    }
    if path.contains(['\r', '\n', '\0']) {
        return Err("The media picker did not return a single file path.".into());
    }
    Ok(Some(path))
}

#[test]
fn media_picker_preserves_unicode_and_distinguishes_cancel_from_invalid_output() {
    for path in [
        r"C:\動画 & 音楽\L'été [1].mp4",
        r"\\server\共享\clip #2.mov",
    ] {
        let output = format!("\u{feff}{path}\r\n");
        assert_eq!(media_picker_path(output.as_bytes()).unwrap(), Some(path));
    }
    assert_eq!(media_picker_path(b"").unwrap(), None);
    assert_eq!(media_picker_path(b" \r\n").unwrap(), None);
    assert!(media_picker_path(b"a.mp4\r\nb.mp4").is_err());
    assert!(media_picker_path(b"C:\\bad\xff.mp4").is_err());
}

impl StudioLiteApp {
    pub(in crate::app) fn populate_defaults_if_first_run(&mut self) {
        let mut changed = false;

        let all_scenes_empty = !self.scene_synced_once
            && self.profile.other_layout.is_none()
            && self.profile.scenes.len() == 1
            && self.profile.scenes[0].layers.is_empty();

        if !self.profile.universal_tier_migrated && !self.catalog.encoders.is_empty() {
            let has_hw_encoder = self.catalog.encoders.iter().any(|e| {
                let up = e.name.to_ascii_uppercase();
                !up.starts_with("BYTEVC") && !up.ends_with("_SW")
            });
            let cpu_threads = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4);
            let total_ram = crate::app::memory_guard::total_system_ram_bytes();
            let tier = classify_hardware_tier(has_hw_encoder, cpu_threads, total_ram);
            if self
                .profile
                .apply_universal_hardware_tier(tier, all_scenes_empty)
            {
                changed = true;
            }
        }

        if all_scenes_empty && let Some(mon) = self.catalog.monitors.first().cloned() {
            let layer = self.layer_from_candidate(mon, "");
            let id = layer.id.clone();
            self.active_scene_mut().layers.push(layer);
            self.selected_layer_id = Some(id);
            self.history_rebase();
            changed = true;
        } else if self.selected_layer_id.is_none() {
            self.selected_layer_id = self.active_scene().layers.last().map(|l| l.id.clone());
        }

        if self.profile.audio_channels.is_empty() {
            self.profile.audio_channels = default_initial_audio_channels();
            self.profile.audio_default_migrated = true;
            self.profile.mic_mono_migrated = true;
            self.profile.mic_ans_default_migrated = true;
            self.profile.mobile_cast_monitor_migrated = true;
            changed = true;
        } else if migrate_audio_defaults(&mut self.profile) {
            changed = true;
        }

        if changed {
            self.save_profile();
        }
        self.scene_dirty = true;
    }

    pub(in crate::app) fn trigger_scene_sync(&mut self) {
        // HardwareLoaded issues the first sync after listSources initializes MediaSDK.
        if !self.mediasdk_ready {
            return;
        }
        let Some(client) = self.bridge.clone() else {
            return;
        };
        if self.sync_inflight.swap(true, Ordering::SeqCst) {
            // Studio Mode does not auto-sync ordinary edits. Remember an explicit
            // transition separately and send the newest scene after completion.
            self.scene_sync_pending = true;
            return;
        }
        self.scene_sync_pending = false;
        self.scene_dirty = false;
        self.program_scene_gen = self.program_scene_gen.wrapping_add(1);
        if !self.studio_mode || self.program_scene_idx_safe() == self.profile.active_scene_idx {
            self.preview_scene_gen = self.preview_scene_gen.wrapping_add(1);
        }
        self.last_scene_sync = Instant::now();

        let width = self.profile.width;
        let height = self.profile.height;
        let fps = self.profile.fps;
        let preview_enabled = self.profile.preview_enabled;
        let compact_preview = self.profile.low_power_preview;
        let prog_idx = self.program_scene_idx_safe();
        let prog_scene_id = self
            .profile
            .scenes
            .get(prog_idx)
            .map(|s| s.id.clone())
            .unwrap_or_else(|| format!("scene_{prog_idx}"));
        let transition_json = self.transition_bridge_json();
        let flat_layers = self.available_layers(prog_idx);
        let has_wireless_mobile_cast = flat_layers.iter().any(|l| {
            l.kind == LayerKind::MobileCast
                && matches!(
                    l.payload
                        .get("protocol")
                        .and_then(Value::as_u64)
                        .unwrap_or(1),
                    0 | 1
                )
        });
        if has_wireless_mobile_cast {
            self.spawn_mobile_cast_firewall_check(false);
        }
        let mut layers_json: Vec<Value> =
            flat_layers.iter().map(ObsLayer::to_bridge_json).collect();
        for lj in &mut layers_json {
            if lj["kind"] == "mobile_cast"
                && let Some(id) = lj["id"].as_str()
                && let Some(&nonce) = self.mobile_cast_reconnect_nonces.get(id)
            {
                lj["payload"]["reconnectNonce"] = json!(nonce);
            }
        }
        let audios_json: Vec<Value> = self
            .profile
            .audio_channels
            .iter()
            .map(ObsAudioChannel::to_bridge_json)
            .collect();
        let monitor_device_id = self.profile.monitor_device_id.clone();

        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        thread::spawn(move || {
            let native_windows = native_capture_candidates(&layers_json);
            let res = client.call(
                "mediasdk.syncObsScene",
                json!({
                    "sceneId": prog_scene_id,
                    "nativeWindows": native_windows,
                    "transition": transition_json,
                    "width": width,
                    "height": height,
                    "fps": fps,
                    "previewEnabled": preview_enabled,
                    "compactPreview": compact_preview,
                    "layers": layers_json,
                    "audioChannels": audios_json,
                    "monitorDeviceId": monitor_device_id,
                }),
                Duration::from_secs(30),
            );
            let result = res
                .map(|mut raw| {
                    optimize_bridge_response_pids(&raw);
                    let waiting = raw
                        .get_mut("waitingWindows")
                        .and_then(Value::as_array_mut)
                        .map(std::mem::take)
                        .unwrap_or_default();
                    SyncedScene {
                        layers: parse_synced_layers(&raw),
                        waiting,
                        surface: raw
                            .get_mut("previewSurface")
                            .and_then(|value| serde_json::from_value(value.take()).ok()),
                    }
                })
                .map_err(|err| format!("Scene sync failed: {err}"));
            // Only the UI releases sync_inflight, after receiving this result.
            let _ = tx.send(WorkerMsg::SceneSynced(result));
            ctx.request_repaint();
        });
    }

    pub(in crate::app) fn push_single_layer_transform(&mut self, layer: &ObsLayer) {
        // A Group/NestedScene header has no bridge layer of its own, a
        // child of a moved/resized group is on the bridge at its
        // flattened (transformed) geometry, and a child of a scene
        // nested into Program carries a prefixed bridge id. Pushing the
        // raw stored geometry for any of those would move the live layer
        // to the wrong place (or nowhere), so mark the scene dirty and
        // let the flattened scene sync carry the change instead (the
        // 250 ms auto-sync outside Studio Mode, Transition inside it;
        // canvas drag-end triggers the sync immediately).
        let program_idx = self.program_scene_idx_safe();
        let nested_into_program =
            visible_scene_idxs(&self.profile.scenes, program_idx, program_idx);
        let needs_scene_sync = matches!(layer.kind, LayerKind::Group | LayerKind::NestedScene)
            || self.profile.scenes.iter().enumerate().any(|(idx, scene)| {
                scene.layers.iter().any(|l| l.id == layer.id)
                    && (layer_parent_transform(&scene.layers, layer).is_some()
                        || (idx != program_idx && nested_into_program.contains(&idx)))
            });
        if needs_scene_sync {
            self.scene_dirty = true;
            return;
        }
        let Some(client) = self.bridge.clone() else {
            return;
        };
        // One ordered queue for transform pushes. Spawning a thread
        // per push let drag updates race: a later crop/resize could
        // reach the bridge before an earlier one and then be
        // overwritten by it, leaving the live layer at stale geometry
        // (Alt+drag crop appearing to do nothing). The worker calls
        // sequentially and coalesces queued updates per layer, so
        // only the newest geometry per layer is ever sent.
        let _ = transform_push_sender().send((client, layer.id.clone(), layer.to_bridge_json()));
    }

    pub(in crate::app) fn push_single_audio_channel(&self, ch: &ObsAudioChannel) {
        let Some(client) = self.bridge.clone() else {
            return;
        };
        let payload = json!({
            "id": ch.id,
            "volume": ch.volume,
            "muted": ch.muted,
            "syncOffsetMs": ch.sync_offset_ms,
            "mono": ch.mono,
            "ansOption": ch.ans_option,
            "agcOption": ch.agc_option,
            "aecOption": ch.aec_option,
            "balance": ch.balance,
            "monitorType": ch.monitor_type,
        });
        thread::spawn(move || {
            let _ = client.call(
                "mediasdk.updateAudioChannel",
                payload,
                Duration::from_secs(5),
            );
        });
    }

    fn check_capture_windows(&mut self, ctx: &egui::Context) {
        if !self.mediasdk_ready
            || self.window_probe_inflight
            || self.sync_inflight.load(Ordering::SeqCst)
            || self.active_drag.is_some()
            || (self.studio_mode && self.scene_dirty)
            || (self.waiting_windows.is_empty() && self.preview_windows.is_empty())
        {
            return;
        }
        // Window-owner probe: 2s on air (a closed capture window must be
        // noticed fast), 5s while merely Ready.
        let interval = if self.is_live || self.is_recording {
            Duration::from_secs(2)
        } else {
            Duration::from_secs(5)
        };
        let remaining = interval.saturating_sub(self.last_window_check.elapsed());
        if !remaining.is_zero() {
            ctx.request_repaint_after(remaining);
            return;
        }
        self.last_window_check = Instant::now();
        ctx.request_repaint_after(interval);
        if self
            .preview_windows
            .values()
            .any(|&(hwnd, pid)| pid == 0 || crate::win_preview::window_owner(hwnd) != pid)
        {
            self.trigger_scene_sync();
            return;
        }
        if self.waiting_windows.is_empty() {
            return;
        }
        let Some(client) = self.bridge.clone() else {
            return;
        };
        let waiting = self.waiting_windows.clone();
        let generation = self.program_scene_gen;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.window_probe_inflight = true;
        thread::spawn(move || {
            let found = client
                .call(
                    "mediasdk.probeWindows",
                    json!({
                        "waitingWindows": waiting.as_ref(),
                        "nativeWindows": crate::win_preview::capture_windows(),
                    }),
                    Duration::from_secs(5),
                )
                .is_ok_and(|raw| raw["found"] == true);
            let _ = tx.send(WorkerMsg::WindowsProbed { generation, found });
            ctx.request_repaint();
        });
    }

    /// Scenes currently reaching Preview/Program (see `visible_scene_idxs`).
    pub(in crate::app) fn visible_scene_idxs_now(&self) -> HashSet<usize> {
        visible_scene_idxs(
            &self.profile.scenes,
            self.profile.active_scene_idx,
            self.program_scene_idx_safe(),
        )
    }

    pub(in crate::app) fn tick_live_preview_and_audio_meters(
        &mut self,
        ctx: &egui::Context,
        cadence: RuntimeCadence,
    ) {
        self.tick_zoom_follow_cursor(ctx);

        if let Some(peaks_ms) = cadence.peaks_interval_ms
            && self.last_peaks_tick.elapsed() >= Duration::from_millis(peaks_ms)
            && let Some(client) = self.bridge.clone()
            && !self.peaks_inflight.swap(true, Ordering::SeqCst)
        {
            self.last_peaks_tick = Instant::now();
            if self.peaks_worker_tx.try_send(client).is_err() {
                self.peaks_inflight.store(false, Ordering::SeqCst);
            }
        }

        if self.last_slideshow_tick.elapsed() >= Duration::from_secs(1) {
            self.last_slideshow_tick = Instant::now();
            let mut advanced = false;
            // Only Preview/Program (plus scenes nested into them) tick. The
            // index derives from the wall-clock bucket, so a scene that
            // becomes visible later lands on the correct slide within 1 s
            // instead of needing catch-up ticks while off-screen.
            let visible_scenes = self.visible_scene_idxs_now();
            for (scene_idx, scene) in self.profile.scenes.iter_mut().enumerate() {
                if !visible_scenes.contains(&scene_idx)
                    || !scene
                        .layers
                        .iter()
                        .any(|layer| layer.kind == LayerKind::ImageSlideshow)
                {
                    continue;
                }
                let shown: Vec<bool> = scene
                    .layers
                    .iter()
                    .map(|layer| layer_shown_in_scene(scene, layer))
                    .collect();
                for (layer, shown) in scene.layers.iter_mut().zip(shown) {
                    if layer.kind == LayerKind::ImageSlideshow
                        && shown
                        && layer.slideshow_paths.len() > 1
                    {
                        let interval = layer.slideshow_interval_sec.max(1.0);
                        let tick_bucket = (now_unix_secs() as f32 / interval).floor() as usize;
                        let target_idx = if layer.slideshow_loop {
                            tick_bucket % layer.slideshow_paths.len()
                        } else {
                            tick_bucket.min(layer.slideshow_paths.len() - 1)
                        };
                        if target_idx != layer.slideshow_index {
                            layer.slideshow_index = target_idx;
                            layer.image_path = layer.slideshow_paths[target_idx].clone();
                            advanced = true;
                        }
                    }
                }
            }
            if advanced {
                self.scene_dirty = true;
            }
        }

        self.check_capture_windows(ctx);

        if self.scene_dirty
            && !self.studio_mode
            && self.active_drag.is_none()
            && !self.sync_inflight.load(Ordering::SeqCst)
        {
            let delay = Duration::from_millis(250).saturating_sub(self.last_scene_sync.elapsed());
            if delay.is_zero() {
                self.trigger_scene_sync();
            } else {
                ctx.request_repaint_after(delay);
            }
        }

        let is_dragging = self.active_drag.is_some();
        if let Some(preview_ms) = cadence.preview_interval_ms {
            // Dragging used to force a 16ms preview clock, doubling capture +
            // composite + upload work exactly while the user is moving a source,
            // which made the cursor stutter. The selection box itself is drawn
            // from egui input repaints, so while dragging the preview content
            // drops to 10 FPS: the box tracks the cursor at input rate, the
            // captured pixels catch up behind it.
            let interval = Duration::from_millis(if is_dragging {
                preview_ms.max(100)
            } else {
                preview_ms
            });
            // Compatibility Preview caps the editor preview at 8 FPS.
            let interval = if self.profile.compatibility_preview {
                interval.max(Duration::from_millis(125))
            } else {
                interval
            };
            let now = Instant::now();
            let Some(tick) = preview_tick(self.last_preview_tick, now, interval) else {
                let wake = if now < self.last_preview_tick {
                    self.last_preview_tick
                } else {
                    self.last_preview_tick + interval
                };
                ctx.request_repaint_after(wake - now);
                return;
            };
            self.last_preview_tick = tick;
            // Wake at capture start so the UI can prepare the next scene while GDI
            // is busy, rather than adding a UI round trip after every completed frame.
            if tick > now {
                ctx.request_repaint_after(tick - now);
            }
            let cw = self.profile.width;
            let ch = self.profile.height;
            let target_phys_size = effective_preview_target_size(
                self.last_stage_phys_size,
                cw,
                ch,
                if self.profile.compatibility_preview {
                    cadence.max_preview_dim.min(640)
                } else {
                    cadence.max_preview_dim
                },
            );
            let active = self.profile.active_scene_idx;
            let program_idx = self.program_scene_idx_safe();
            // A shared Program frame already contains every source. Skip cloning
            // the scene tree unless the editor needs an independent Preview or auto-fit.
            let output_active = self.is_live || self.is_recording;
            let independent_preview =
                self.studio_mode && (active != program_idx || self.scene_dirty);
            let program_layers = |idx: usize| {
                if output_active
                    && !self.profile.scenes[idx].layers.iter().any(|l| {
                        l.visible
                            && (l.kind == LayerKind::NestedScene
                                || (l.kind == LayerKind::Browser && browser_auto_fit_enabled(l)))
                    })
                {
                    Vec::new()
                } else {
                    self.available_layers(idx)
                }
            };
            let mut layers = if independent_preview {
                self.available_layers(active)
            } else {
                program_layers(active)
            };
            let mut program = if !self.studio_mode {
                ProgramPreview::Single
            } else if program_idx != active {
                ProgramPreview::Separate(program_layers(program_idx))
            } else if self.scene_dirty {
                // Preview edits have not been transitioned to the on-air canvas.
                ProgramPreview::OnAirOnly
            } else {
                ProgramPreview::Shared
            };
            #[cfg(target_os = "windows")]
            {
                let preview_zoom_enabled = layers
                    .iter()
                    .any(|layer| layer.visible && layer.zoom_follow_enabled());
                let program_zoom_enabled = match &program {
                    ProgramPreview::Separate(program_layers) => program_layers
                        .iter()
                        .any(|layer| layer.visible && layer.zoom_follow_enabled()),
                    ProgramPreview::Single | ProgramPreview::Shared | ProgramPreview::OnAirOnly => {
                        false
                    }
                };
                if (preview_zoom_enabled || program_zoom_enabled)
                    && let Some(pointer) = crate::win_preview::cursor_screen_position()
                {
                    let displays = crate::win_preview::desktop_display_bounds();
                    for layer in &mut layers {
                        apply_zoom_follow_to_layer(
                            layer,
                            pointer,
                            &displays,
                            &self.preview_windows,
                        );
                    }
                    if let ProgramPreview::Separate(program_layers) = &mut program {
                        for layer in program_layers {
                            apply_zoom_follow_to_layer(
                                layer,
                                pointer,
                                &displays,
                                &self.preview_windows,
                            );
                        }
                    }
                }
            }
            let remote_ready = self.mediasdk_ready
                && self.scene_synced_once
                && (self.studio_mode || !self.scene_dirty)
                && !self.sync_inflight.load(Ordering::SeqCst);
            let client_opt = if remote_ready {
                // Only the program scene has been resolved by the bridge. Never persist
                // transient HWNDs or apply them to a different Studio Mode preview.
                let resolved = match &mut program {
                    ProgramPreview::Single | ProgramPreview::Shared => &mut layers[..],
                    ProgramPreview::Separate(program_layers) => &mut program_layers[..],
                    ProgramPreview::OnAirOnly => &mut [],
                };
                for layer in resolved {
                    if matches!(layer.kind, LayerKind::Game | LayerKind::Window) {
                        if let Some(&(hwnd, pid)) = self.preview_windows.get(&layer.id) {
                            layer.payload["hwnd"] = Value::from(hwnd);
                            layer.payload["pid"] = Value::from(pid);
                        } else {
                            layer.visible = false;
                        }
                    }
                }
                self.bridge.clone()
            } else {
                None
            };
            let job = PreviewJob {
                capture_at: tick,
                cadence_interval: interval,
                // In background mode the scheduled UI tick can consume the previous
                // result. Avoid a second full-window render for every worker reply.
                repaint_on_publish: is_dragging
                    || self.active_transition.is_some()
                    || !cadence.fast_preview_scale
                    || preview_ms >= 250
                    || self.profile.eco_mode,
                preview_gen: self.preview_scene_gen,
                program_gen: self.program_scene_gen,
                canvas_w: cw,
                canvas_h: ch,
                target_phys_size,
                surface: self.preview_surface,
                userdata_dir: self.userdata_dir(),
                layers,
                program,
                output_active,
                idle_offline: cadence.idle_offline,
                awaiting_scene: self.mediasdk_ready
                    && (self.sync_inflight.load(Ordering::SeqCst) || self.scene_dirty),
                allow_mediasdk_snapshot: cadence.allow_mediasdk_snapshot,
                fast_scale: cadence.fast_preview_scale || is_dragging,
                is_dragging,
                client_opt,
            };
            self.preview_worker.submit(job);
        } else {
            self.preview_worker.pause();
        }
    }

    #[cfg(target_os = "windows")]
    fn tick_zoom_follow_cursor(&mut self, ctx: &egui::Context) {
        let program_idx = self.program_scene_idx_safe();
        if !self.mediasdk_ready
            || (self.scene_dirty && self.profile.active_scene_idx == program_idx)
            || self.sync_inflight.load(Ordering::SeqCst)
        {
            return;
        }
        if !self
            .profile
            .scenes
            .iter()
            .flat_map(|scene| &scene.layers)
            .any(ObsLayer::zoom_follow_enabled)
        {
            self.zoom_follow_last_pointer = None;
            self.zoom_follow_last_sent.clear();
            self.zoom_follow_last_scene_gen = self.program_scene_gen;
            return;
        }
        let layers: Vec<ObsLayer> = self
            .available_layers(program_idx)
            .into_iter()
            .filter(|layer| {
                layer.visible
                    && layer.zoom_follow_enabled()
                    && matches!(
                        layer.kind,
                        LayerKind::Monitor | LayerKind::Window | LayerKind::Game
                    )
            })
            .collect();
        if layers.is_empty() {
            self.zoom_follow_last_pointer = None;
            self.zoom_follow_last_sent.clear();
            self.zoom_follow_last_scene_gen = self.program_scene_gen;
            return;
        }

        ctx.request_repaint_after(Duration::from_millis(50));
        if self.last_zoom_follow_check.elapsed() < Duration::from_millis(50) {
            return;
        }
        self.last_zoom_follow_check = Instant::now();
        if self.zoom_follow_inflight.load(Ordering::SeqCst) {
            return;
        }
        if self
            .zoom_follow_retry_after
            .is_some_and(|retry_after| Instant::now() < retry_after)
        {
            return;
        }
        let Some(pointer) = crate::win_preview::cursor_screen_position() else {
            return;
        };
        // Compute the zoom crop first, then dedupe on the geometry that
        // would be sent — not on the pointer alone. A game/window moving
        // or resizing under a stationary cursor (or a display mode change)
        // changes the correct crop even though the pointer never moved;
        // pointer-only dedupe left the live zoom centered on the old spot.
        let displays = crate::win_preview::desktop_display_bounds();
        let mut zoomed_layers = Vec::with_capacity(layers.len());
        for mut layer in layers {
            apply_zoom_follow_to_layer(&mut layer, pointer, &displays, &self.preview_windows);
            zoomed_layers.push(layer);
        }
        let signature: Vec<(String, [u32; 10])> = zoomed_layers
            .iter()
            .map(|layer| {
                (
                    layer.id.clone(),
                    [
                        layer.x.to_bits(),
                        layer.y.to_bits(),
                        layer.width.to_bits(),
                        layer.height.to_bits(),
                        layer.source_width.to_bits(),
                        layer.source_height.to_bits(),
                        layer.crop_left.to_bits(),
                        layer.crop_top.to_bits(),
                        layer.crop_right.to_bits(),
                        layer.crop_bottom.to_bits(),
                    ],
                )
            })
            .collect();
        if signature == self.zoom_follow_last_sent
            && self.zoom_follow_last_scene_gen == self.program_scene_gen
        {
            self.zoom_follow_last_pointer = Some(pointer);
            return;
        }
        let Some(client) = self.bridge.clone() else {
            return;
        };
        if self.zoom_follow_inflight.swap(true, Ordering::SeqCst) {
            return;
        }

        let updates: Vec<Value> = zoomed_layers
            .iter()
            .map(|layer| json!({ "id": layer.id, "layer": layer.to_bridge_json() }))
            .collect();

        self.zoom_follow_last_pointer = Some(pointer);
        self.zoom_follow_last_sent = signature;
        self.zoom_follow_last_scene_gen = self.program_scene_gen;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = updates.into_iter().try_for_each(|update| {
                client
                    .call(
                        "mediasdk.updateLayerTransform",
                        update,
                        Duration::from_secs(5),
                    )
                    .and_then(|response| {
                        if response["updated"] == true {
                            Ok(())
                        } else {
                            Err("The capture source is not active in the Program scene.".into())
                        }
                    })
            });
            let _ = tx.send(WorkerMsg::ZoomFollowUpdated(result));
        });
    }

    #[cfg(not(target_os = "windows"))]
    fn tick_zoom_follow_cursor(&mut self, _ctx: &egui::Context) {}

    pub(in crate::app) fn refresh_sources(&mut self) {
        let Some(client) = self.bridge.clone() else {
            self.error_banner = Some("Studio is still starting.".into());
            return;
        };
        self.busy_label = Some("Scanning devices...".into());
        let tx = self.tx.clone();
        let include_cameras = self.should_enumerate_cameras();
        thread::spawn(move || {
            match client.call(
                "mediasdk.listSources",
                json!({"includeCameras":include_cameras}),
                Duration::from_secs(35),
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
                Err(e) => {
                    let _ = tx.send(WorkerMsg::Error(format!("Device scan failed: {e}")));
                }
            }
        });
    }

    pub(in crate::app) fn editing_layer_is_camera(&self) -> bool {
        let Some(edit_id) = self.edit_source_layer_id.as_deref() else {
            return false;
        };
        self.profile.scenes.iter().any(|s| {
            s.layers
                .iter()
                .any(|l| l.id == edit_id && l.kind == LayerKind::Camera)
        })
    }

    pub(in crate::app) fn should_enumerate_cameras(&self) -> bool {
        self.hub.camera_active
            && (self.profile_uses_camera()
                || (self.show_add_source_modal && self.add_source_kind == LayerKind::Camera)
                || self.editing_layer_is_camera())
    }

    pub(in crate::app) fn refresh_sources_with_cameras(&mut self) {
        self.refresh_sources_silent_inner(self.hub.camera_active);
    }

    pub(in crate::app) fn refresh_sources_silent(&mut self) {
        self.refresh_sources_silent_inner(self.should_enumerate_cameras());
    }

    fn refresh_sources_silent_inner(&mut self, include_cameras: bool) {
        // Immediately pick up newly opened/minimized Win32 windows on frame 1
        augment_catalog_with_win32_windows(&mut self.catalog);
        let Some(client) = self.bridge.clone() else {
            return;
        };
        let tx = self.tx.clone();
        thread::spawn(move || {
            if let Ok(src) = client.call(
                "mediasdk.listSources",
                json!({"includeCameras":include_cameras}),
                Duration::from_secs(20),
            ) {
                optimize_bridge_response_pids(&src);
                let mut catalog = parse_hardware_catalog(&src);
                augment_catalog_with_win32_windows(&mut catalog);
                let _ = tx.send(WorkerMsg::HardwareLoaded {
                    catalog: Box::new(catalog),
                    cameras_enumerated: include_cameras,
                });
            }
        });
    }

    pub(in crate::app) fn spawn_native_media_picker(&self, for_edit_layer_id: Option<String>) {
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        thread::spawn(move || {
            let ps_cmd = r#"
                $ErrorActionPreference = 'Stop'
                [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
                Add-Type -AssemblyName System.Windows.Forms
                $d = New-Object System.Windows.Forms.OpenFileDialog
                $d.Filter = 'Media (*.mp4;*.mkv;*.mov;*.webm;*.flv;*.gif;*.mp3;*.wav)|*.mp4;*.mkv;*.mov;*.webm;*.flv;*.gif;*.mp3;*.wav|All (*.*)|*.*'
                if ($d.ShowDialog() -eq 'OK') { [Console]::Write($d.FileName) }
            "#;
            let mut cmd = Command::new(studio_core::engine_updater::windows_powershell_exe());
            studio_core::hide_console_window(&mut cmd);
            let picked = cmd
                .args(["-NoProfile", "-NonInteractive", "-Sta", "-Command", ps_cmd])
                .output()
                .map_err(|err| format!("Could not open the media picker: {err}"))
                .and_then(|out| {
                    if !out.status.success() {
                        return Err(format!(
                            "Media picker failed: {}",
                            String::from_utf8_lossy(&out.stderr).trim()
                        ));
                    }
                    media_picker_path(&out.stdout).map(|path| path.map(str::to_owned))
                });
            let msg = match picked {
                Ok(Some(path)) => WorkerMsg::MediaFilePicked {
                    for_edit_layer_id,
                    path,
                },
                Ok(None) => return,
                Err(err) => WorkerMsg::Error(err),
            };
            let _ = tx.send(msg);
            ctx.request_repaint();
        });
    }

    pub(in crate::app) fn spawn_native_slideshow_picker(&self, layer_id: String) {
        let tx = self.tx.clone();
        thread::spawn(move || {
            let ps_cmd = "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Multiselect = $true; $d.Filter = 'Images (*.png;*.jpg;*.jpeg)|*.png;*.jpg;*.jpeg'; if ($d.ShowDialog() -eq 'OK') { $d.FileNames | ForEach-Object { Write-Output $_ } }";
            let mut cmd = Command::new("powershell");
            studio_core::hide_console_window(&mut cmd);
            if let Ok(out) = cmd
                .args(["-NoProfile", "-NonInteractive", "-Sta", "-Command", ps_cmd])
                .output()
            {
                let paths: Vec<String> = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect();
                if !paths.is_empty() {
                    let _ = tx.send(WorkerMsg::SlideshowImagesPicked { layer_id, paths });
                }
            }
        });
    }

    pub(in crate::app) fn spawn_native_lut_picker(&self, layer_id: String, filter_id: String) {
        let tx = self.tx.clone();
        thread::spawn(move || {
            let ps_cmd = "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Filter = 'LUT (*.cube;*.png)|*.cube;*.png|All (*.*)|*.*'; if ($d.ShowDialog() -eq 'OK') { Write-Output $d.FileName }";
            let mut cmd = Command::new("powershell");
            studio_core::hide_console_window(&mut cmd);
            if let Ok(out) = cmd
                .args(["-NoProfile", "-NonInteractive", "-Sta", "-Command", ps_cmd])
                .output()
            {
                let picked = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !picked.is_empty() {
                    let _ = tx.send(WorkerMsg::LutFilePicked {
                        layer_id,
                        filter_id,
                        path: picked,
                    });
                }
            }
        });
    }

    pub(in crate::app) fn spawn_native_record_folder_picker(&self) {
        let tx = self.tx.clone();
        thread::spawn(move || {
            let ps_cmd = "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.FolderBrowserDialog; if ($d.ShowDialog() -eq 'OK') { Write-Output $d.SelectedPath }";
            let mut cmd = Command::new("powershell");
            studio_core::hide_console_window(&mut cmd);
            if let Ok(out) = cmd
                .args(["-NoProfile", "-NonInteractive", "-Sta", "-Command", ps_cmd])
                .output()
            {
                let picked = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !picked.is_empty() {
                    let _ = tx.send(WorkerMsg::RecordFolderPicked(picked));
                }
            }
        });
    }

    pub(in crate::app) fn spawn_native_image_picker(&self, for_edit_layer_id: Option<String>) {
        let tx = self.tx.clone();
        thread::spawn(move || {
            let ps_cmd = "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Filter = 'Images (*.png;*.jpg;*.jpeg)|*.png;*.jpg;*.jpeg'; if ($d.ShowDialog() -eq 'OK') { Write-Output $d.FileName }";
            let mut cmd = Command::new("powershell");
            studio_core::hide_console_window(&mut cmd);
            if let Ok(out) = cmd
                .args(["-NoProfile", "-NonInteractive", "-Sta", "-Command", ps_cmd])
                .output()
            {
                let picked = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !picked.is_empty() {
                    let _ = tx.send(WorkerMsg::ImageFilePicked {
                        for_edit_layer_id,
                        path: picked,
                    });
                }
            }
        });
    }

    pub(in crate::app) fn spawn_native_sound_picker(&self, kind: LiveFeedKind) {
        let tx = self.tx.clone();
        thread::spawn(move || {
            let ps_cmd = "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Filter = 'Audio (*.wav;*.mp3;*.m4a;*.wma)|*.wav;*.mp3;*.m4a;*.wma'; if ($d.ShowDialog() -eq 'OK') { Write-Output $d.FileName }";
            let mut cmd = Command::new(studio_core::engine_updater::windows_powershell_exe());
            studio_core::hide_console_window(&mut cmd);
            if let Ok(out) = cmd
                .args(["-NoProfile", "-NonInteractive", "-Sta", "-Command", ps_cmd])
                .output()
            {
                let picked = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !picked.is_empty() {
                    let _ = tx.send(WorkerMsg::AlertSoundPicked { kind, path: picked });
                }
            }
        });
    }

    pub(in crate::app) fn spawn_native_soundboard_picker(&self) {
        self.spawn_native_soundboard_picker_for(None);
    }

    pub(in crate::app) fn spawn_native_soundboard_picker_for(&self, replace_effect: Option<String>) {
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        thread::spawn(move || {
            let ps_cmd = "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Filter = 'Audio (*.wav;*.mp3;*.ogg;*.m4a;*.flac;*.wma;*.aac)|*.wav;*.mp3;*.ogg;*.m4a;*.flac;*.wma;*.aac|All files (*.*)|*.*'; if ($d.ShowDialog() -eq 'OK') { Write-Output $d.FileName }";
            let mut cmd = Command::new(studio_core::engine_updater::windows_powershell_exe());
            studio_core::hide_console_window(&mut cmd);
            if let Ok(out) = cmd
                .args(["-NoProfile", "-NonInteractive", "-Sta", "-Command", ps_cmd])
                .output()
            {
                let picked = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !picked.is_empty() {
                    let _ = tx.send(match replace_effect {
                        Some(id) => WorkerMsg::SoundboardReplacePicked(id, picked),
                        None => WorkerMsg::SoundboardFilePicked(picked),
                    });
                    ctx.request_repaint();
                }
            }
        });
    }

    pub(in crate::app) fn spawn_native_alert_bg_picker(&self) {
        let tx = self.tx.clone();
        thread::spawn(move || {
            let ps_cmd = "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Filter = 'Images (*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.gif)|*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.gif|All files (*.*)|*.*'; if ($d.ShowDialog() -eq 'OK') { Write-Output $d.FileName }";
            let mut cmd = Command::new(studio_core::engine_updater::windows_powershell_exe());
            studio_core::hide_console_window(&mut cmd);
            if let Ok(out) = cmd
                .args(["-NoProfile", "-NonInteractive", "-Sta", "-Command", ps_cmd])
                .output()
            {
                let picked = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !picked.is_empty() {
                    let _ = tx.send(WorkerMsg::AlertBgImagePicked(picked));
                }
            }
        });
    }

    pub(in crate::app) fn export_scenes_with_options(&mut self, opts: SceneExportOptions) {
        if self.scene_export_busy {
            return;
        }
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        let profile = self.profile.clone();
        let format = opts.format;
        self.scene_export_busy = true;
        self.scene_export_status = None;
        thread::spawn(move || {
            let save = || -> Result<Option<String>, String> {
                let data = crate::obs_model::export_lite_scenes_with_options(&profile, &opts)?;
                let script = match format {
                    SceneExportFormat::PortableBundle => {
                        r#"
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName System.Windows.Forms
$d = New-Object System.Windows.Forms.SaveFileDialog
$d.Title = 'Export TikTok Rust Lite Portable Scene Bundle (.ttls)'
$d.FileName = 'TikTok-Rust-Lite-Scenes.ttls'
$d.Filter = 'TikTok Rust Lite Scene Bundle (*.ttls)|*.ttls'
$d.DefaultExt = 'ttls'
$d.OverwritePrompt = $true
if ($d.ShowDialog() -eq 'OK') { Write-Output $d.FileName }
"#
                    }
                    SceneExportFormat::Json => {
                        r#"
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName System.Windows.Forms
$d = New-Object System.Windows.Forms.SaveFileDialog
$d.Title = 'Export TikTok Rust Lite Scenes (.json)'
$d.FileName = 'TikTok-Rust-Lite-Scenes.json'
$d.Filter = 'TikTok Rust Lite Scenes (*.json)|*.json'
$d.DefaultExt = 'json'
$d.OverwritePrompt = $true
if ($d.ShowDialog() -eq 'OK') { Write-Output $d.FileName }
"#
                    }
                };
                let mut cmd = Command::new(studio_core::engine_updater::windows_powershell_exe());
                studio_core::hide_console_window(&mut cmd);
                let output = cmd
                    .args(["-NoProfile", "-NonInteractive", "-Sta", "-Command", script])
                    .output()
                    .map_err(|e| e.to_string())?;
                if !output.status.success() {
                    return Err("Cannot open the export dialog.".into());
                }
                let Some(name) = media_picker_path(&output.stdout)? else {
                    return Ok(None);
                };
                let expected_ext = format.extension();
                let path = Path::new(name);
                if !path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case(expected_ext))
                    || path
                        .file_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case("obs_studio_profile.json"))
                {
                    return Err(format!("Choose a separate .{expected_ext} scene file."));
                }
                let tmp =
                    path.with_extension(format!("{}-{}.tmp", std::process::id(), now_unix_ms()));
                write_new_profile_file(&tmp, &data).map_err(|e| e.to_string())?;
                if let Err(e) = std::fs::rename(&tmp, path) {
                    let _ = std::fs::remove_file(tmp);
                    return Err(e.to_string());
                }
                Ok(Some(name.to_owned()))
            };
            let msg = match save() {
                Ok(Some(path)) => WorkerMsg::ScenesExported(path),
                Ok(None) => WorkerMsg::ScenesExportCancelled,
                Err(e) => WorkerMsg::ScenesExportFailed(format!("Export failed: {e}")),
            };
            let _ = tx.send(msg);
            ctx.request_repaint();
        });
    }

    pub(in crate::app) fn spawn_native_obs_scene_picker(&self) {
        let tx = self.tx.clone();
        thread::spawn(move || {
            let ps_cmd = "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $obs = Join-Path $env:APPDATA 'obs-studio\\basic\\scenes'; $sl = Join-Path $env:APPDATA 'slobs-client\\SceneCollections'; if (Test-Path $obs) { $d.InitialDirectory = $obs } elseif (Test-Path $sl) { $d.InitialDirectory = $sl }; $d.Filter = 'Scene Collections (*.ttls;*.json;*.overlay)|*.ttls;*.json;*.overlay|TikTok Rust Lite Bundle (*.ttls)|*.ttls|OBS / Streamlabs / TikTok Rust Lite JSON (*.json)|*.json|Streamlabs Overlay (*.overlay)|*.overlay|All files (*.*)|*.*'; if ($d.ShowDialog() -eq 'OK') { Write-Output $d.FileName }";
            let mut cmd = Command::new(studio_core::engine_updater::windows_powershell_exe());
            studio_core::hide_console_window(&mut cmd);
            if let Ok(out) = cmd
                .args(["-NoProfile", "-NonInteractive", "-Sta", "-Command", ps_cmd])
                .output()
            {
                let picked = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !picked.is_empty() {
                    let _ = tx.send(WorkerMsg::ObsSceneFilePicked(picked));
                }
            }
        });
    }

    pub(in crate::app) fn import_obs_scene_collection_from_path(
        &mut self,
        path: &Path,
        replace_scenes: bool,
    ) -> Result<String, String> {
        let meta = std::fs::metadata(path).map_err(|e| format!("Cannot open scene file: {e}"))?;
        let is_overlay = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("overlay"));
        let is_lite_bundle = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ttls") || e.eq_ignore_ascii_case("zip"));
        let stem_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let cw = self.profile.width as f32;
        let ch = self.profile.height as f32;
        let mut make_id = |prefix: &str| next_unique_id(prefix);

        let report = if is_overlay || is_lite_bundle {
            let safe_stem: String = stem_name
                .as_deref()
                .unwrap_or(if is_lite_bundle { "bundle" } else { "overlay" })
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                        c
                    } else {
                        '_'
                    }
                })
                .take(40)
                .collect();
            let folder = if is_lite_bundle {
                "imported_scenes"
            } else {
                "imported_overlays"
            };
            let extract_dir = self
                .userdata_dir()
                .join(folder)
                .join(format!("{safe_stem}_{}", now_unix_secs()));
            if let Err(err) = studio_core::zip_extract::extract_safe_zip_to_dir(path, &extract_dir)
            {
                let _ = std::fs::remove_dir_all(&extract_dir);
                return Err(format!("Failed extracting scene package: {err}"));
            }
            let manifest_path = if extract_dir.join("scenes.json").is_file() {
                extract_dir.join("scenes.json")
            } else {
                extract_dir.join("config.json")
            };
            let raw = match std::fs::read_to_string(&manifest_path) {
                Ok(s) => s,
                Err(e) => {
                    let _ = std::fs::remove_dir_all(&extract_dir);
                    return Err(format!(
                        "Scene package is missing scenes.json / config.json: {e}"
                    ));
                }
            };
            match parse_scene_collection_with_assets(
                &raw,
                cw,
                ch,
                &self.catalog,
                Some(&extract_dir),
                stem_name.as_deref(),
                &mut make_id,
            ) {
                Ok(rep) => rep,
                Err(err) => {
                    let _ = std::fs::remove_dir_all(&extract_dir);
                    return Err(err);
                }
            }
        } else {
            if meta.len() > 16 * 1024 * 1024 {
                return Err("Scene file exceeds 16 MB limit".into());
            }
            let raw = std::fs::read_to_string(path)
                .map_err(|e| format!("Failed reading scene file: {e}"))?;
            let friendly_name = resolve_streamlabs_manifest_name(path).or(stem_name);
            parse_scene_collection_with_assets(
                &raw,
                cw,
                ch,
                &self.catalog,
                path.parent(),
                friendly_name.as_deref(),
                &mut make_id,
            )?
        };
        if report.scenes.is_empty() {
            return Err("Scene collection contains no importable scenes".into());
        }

        let mut generated_ids: Vec<String> = Vec::new();
        let mut browser_ids: Vec<String> = Vec::new();
        let mut wish_ids: Vec<String> = Vec::new();
        let mut alert_ids: Vec<String> = Vec::new();
        for sc in &report.scenes {
            for layer in &sc.layers {
                match layer.kind {
                    LayerKind::Color | LayerKind::Text => generated_ids.push(layer.id.clone()),
                    LayerKind::Browser => browser_ids.push(layer.id.clone()),
                    LayerKind::ViewerWishes => wish_ids.push(layer.id.clone()),
                    LayerKind::AlertBox => alert_ids.push(layer.id.clone()),
                    _ => {}
                }
            }
        }

        let scene_count = report.scenes.len();
        // Generated assets (text incl. animated motion, color) in the other
        // layout need the same regeneration as the main layout's.
        let other_generated_ids: Vec<String> = report
            .other_layout
            .iter()
            .flat_map(|layout| &layout.scenes)
            .flat_map(|scene| &scene.layers)
            .filter(|layer| matches!(layer.kind, LayerKind::Color | LayerKind::Text))
            .map(|layer| layer.id.clone())
            .collect();
        let restored_other_count = if let Some(other) = report.other_layout {
            let count = other.scenes.len();
            if replace_scenes || self.profile.other_layout.is_none() {
                self.profile.other_layout = Some(other);
                generated_ids.extend(other_generated_ids);
                count
            } else {
                0
            }
        } else {
            0
        };
        let first_added_idx = if replace_scenes {
            self.profile.scenes = report.scenes;
            report
                .active_scene_index
                .min(self.profile.scenes.len().saturating_sub(1))
        } else {
            let base = self.profile.scenes.len();
            self.profile.scenes.extend(report.scenes);
            (base + report.active_scene_index).min(self.profile.scenes.len().saturating_sub(1))
        };

        for lid in generated_ids {
            self.render_generated_asset(&lid, false);
        }
        for wid in wish_ids {
            self.refresh_wishes(&wid);
        }
        for aid in alert_ids {
            self.alert_last_rendered_key.remove(&aid);
        }
        for bid in browser_ids {
            self.browser_loading_layers.insert(bid, Instant::now());
        }

        self.profile.active_scene_idx = first_added_idx;
        self.selected_layer_id = self.active_scene().layers.last().map(|l| l.id.clone());
        self.sync_gift_overlays(true);
        if replace_scenes {
            self.history.clear();
        }
        if !self.studio_mode || replace_scenes {
            self.program_scene_idx = first_added_idx;
            self.begin_scene_transition(self.studio_mode);
        }
        self.history_rebase();
        self.mark_scene_dirty();
        if !self.studio_mode || replace_scenes {
            self.trigger_scene_sync();
        }

        let mut msg = format!(
            "Imported {} scene(s) and {} source(s) from '{}' ({})",
            scene_count,
            report.imported_sources,
            report.collection_name,
            report.source_app.label()
        );
        if restored_other_count > 0 {
            msg.push_str(&format!(
                " + {restored_other_count} alternate-orientation scene(s)"
            ));
        }
        if !report.skipped_sources.is_empty() {
            let preview: Vec<&str> = report
                .skipped_sources
                .iter()
                .take(3)
                .map(String::as_str)
                .collect();
            let extra = report.skipped_sources.len().saturating_sub(preview.len());
            if extra > 0 {
                msg.push_str(&format!(
                    " (skipped {} unsupported: {}, +{} more)",
                    report.skipped_sources.len(),
                    preview.join(", "),
                    extra
                ));
            } else {
                msg.push_str(&format!(
                    " (skipped {} unsupported: {})",
                    report.skipped_sources.len(),
                    preview.join(", ")
                ));
            }
        }
        Ok(msg)
    }

    pub(in crate::app) fn can_resize_canvas(&self) -> bool {
        #[cfg(windows)]
        if self.virtual_camera.is_some() {
            return false;
        }
        !self.is_live && !self.is_recording && self.busy_label.is_none()
    }

    pub(in crate::app) fn can_switch_scene_mode(&self) -> bool {
        #[cfg(windows)]
        if self.virtual_camera.is_some() {
            return false;
        }
        !self.is_recording && self.busy_label.is_none()
    }

    pub(in crate::app) fn apply_canvas_size(&mut self, width: i32, height: i32) {
        let old_size = (self.profile.width, self.profile.height);
        // Every scene shares this canvas, so its size and orientation cannot change on air.
        if (width, height) != old_size && !self.can_resize_canvas() {
            #[cfg(windows)]
            let vcam_active = self.virtual_camera.is_some();
            #[cfg(not(windows))]
            let vcam_active = false;
            self.error_banner = Some(if vcam_active {
                "Stop Virtual Camera, streaming, and recording before changing the canvas size."
                    .into()
            } else {
                "Stop streaming and recording before changing the canvas size.".into()
            });
            return;
        }
        if !self.profile.allows_canvas_size(width, height) {
            self.error_banner = Some(
                "Orientation is locked. Turn off Lock Orientation in Settings > Video to switch between landscape and portrait."
                    .into(),
            );
            return;
        }
        if (height > width) != self.profile.is_portrait {
            self.switch_scene_mode(width, height);
            return;
        }
        let resized = self.profile.resize_canvas(width, height);
        if resized {
            self.last_stage_phys_size = None;
            self.resize_scene_history(old_size);
        }
        self.mark_scene_dirty();
        if resized && self.studio_mode {
            self.trigger_scene_sync();
        }
    }

    pub(in crate::app) fn apply_speedtest_recommendation(&mut self) {
        let bps = self.profile.probe_upload_mbps * 1_000_000.0;
        match recommend_profile(bps, self.profile.is_portrait) {
            Ok(prof) => {
                self.profile.fps = prof.fps;
                self.profile.bitrate_kbps = prof.bitrate_kbps;
                self.apply_canvas_size(prof.width, prof.height);
            }
            Err(e) => {
                self.error_banner = Some(e);
            }
        }
    }
}
