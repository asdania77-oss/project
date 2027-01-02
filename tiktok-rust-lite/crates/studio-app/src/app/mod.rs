use crate::obs_icons::{
    ICON_IDLE, ObsIcon, icon_button, icon_label_button, paint_icon, segmented_icon_tab,
};
use crate::obs_model::{
    AudioCandidate, AudioChannelKind, AudioDspMode, AudioFilterClipboard, AudioFilterConfig,
    AudioFilterKind, AudioMixerLayout, BoostCard, BrowserContentBounds, CanvasZoomMode,
    DEFAULT_AUDIO_DEVICE_ID, DEFAULT_MIC_ANS_OPTION, DragHandle, FeedCssPreset, GameTag,
    HardwareCatalog, HotkeyAction, HotkeyBinding, HotkeyMap, LayerKind, LinkHealth, LiveFeedFilter,
    LiveFeedItem, LiveFeedKind, LiveFeedState, MAX_TEXT_SCROLL_SPEED, MIN_TEXT_SCROLL_SPEED,
    NoiseSuppressionMethod, ObsAudioChannel, ObsCollectionFile, ObsLayer, ObsProfile, ObsScene,
    ParentTransform, RuntimeCadence, RuntimePowerInput, SceneExportFormat, SceneExportOptions,
    SceneExportSummary, SceneTransitionKind, SnapGuides, SourceCandidate, SourceTreeDrop,
    SourceTreeRow, StreamSyncAction, StreamSyncMonitor, SyncedLayerInfo, TextMotion,
    TransitionComposite, TransitionLayerDraw, UndoHistory, VisualFilterConfig, VisualFilterKind,
    app_target_from_audio_payload, app_target_from_source_payload, apply_browser_auto_fit_bounds,
    apply_drag_step, apply_runtime_layer_resize, apply_source_tree_drop, apply_synced_layer_sizes,
    assign_layer_to_group, boost_use_blocker, browser_auto_fit_enabled, browser_frame_latest_path,
    build_create_room_params, can_move_layer_down, can_move_layer_up, canvas_to_screen_rect,
    compile_feed_theme_css, compute_runtime_cadence, compute_transition_composite,
    compute_zoomed_stage_rect, decode_base64_bytes, default_browser_source_dimensions,
    default_initial_audio_channels, detect_alert_sound_kind, discover_obs_scene_collections,
    displayed_layer_rect, duplicate_layer, effective_preview_target_size, egui_key_to_token,
    filter_game_tags, flatten_scene_layers, format_boost_duration, format_boost_expiry,
    format_compact_count, go_live_blocker, handle_positions, hit_test_handles,
    is_live_stream_genuinely_stressed, layer_display_name, layer_parent_transform,
    linear_gain_to_db_label, linear_peak_to_db, link_health, match_game_tag,
    migrate_audio_defaults, monitor_device_looks_virtual, move_item, move_layer_down,
    move_layer_up, next_audio_filter_id, next_unique_audio_filter_name,
    normalize_group_layer_positions, nudge_layer, parse_boost_cards, parse_game_tags,
    parse_hardware_catalog, parse_json_i64, parse_json_id, parse_scene_collection_with_assets,
    parse_synced_layers, reparent_layer_geometry, reset_layer_crop_preserving_visual_position,
    resolve_audio_channel_device_label, resolve_monitor_device_label,
    resolve_streamlabs_manifest_name, summarize_scene_export, tiktok_safe_area_rect,
    ungroup_layers,
};
use crate::obs_widgets::{
    AddSourceChoice, AudioMenuAction, OBS_BLUE_ACCENT, OBS_BLUE_SELECTED, audio_dots_menu_items,
    obs_horizontal_fader, obs_vertical_fader, paint_obs_db_meter_horizontal,
    paint_obs_db_meter_vertical, sources_add_popup_menu,
};
use crate::source_render::{
    ALERT_BOX_DEFAULT_H, ALERT_BOX_DEFAULT_W, AlertCardSpec, AlertKind, TextRenderSpec,
    render_alert_box_png, render_color_source_png, render_text_source,
    render_transparent_alert_png,
};
use crate::win_preview::{
    BrandIcon, OwnedWin32WindowIcons, PreviewImageCache, WinMultimediaTimerGuard,
    apply_window_transparency_titled, augment_catalog_with_win32_windows,
    compose_local_obs_preview, decode_avatar_bytes_to_color_image,
    decode_image_bytes_to_color_image, disable_current_process_eco_qos, load_app_brand_icon,
    load_image_file_to_color_image, optimize_media_child_processes, play_live_alert_sound,
    preview_frame_fingerprint, recycle_frame_buffer, set_current_thread_below_normal,
    trim_process_working_set,
};
use eframe::egui::{
    self, Align, Color32, ColorImage, CornerRadius, FontId, Id, Layout, Margin, Pos2, Rect,
    RichText, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2,
};
use qrcode::QrCode;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use studio_core::algorithm::{
    AutoAdaptDecision, LiveHealthMetrics, StartStreamInput, build_http_dns_request,
    build_start_stream_config, compute_clock_offset_ms, evaluate_auto_adapt, recommend_profile,
};
use studio_core::bridge_client::{
    BridgeClient, ENGINE_NOT_INSTALLED_ERR, SUPPORTED_RUNTIME_VERSIONS,
    is_standalone_runtime_ready, read_staged_package_json_version, staged_runtime_version,
    validate_runtime_version,
};
use studio_core::engine_updater::{
    EngineDownloadProgress, EngineReleaseInfo, EngineUpdateCheck, MobileCastFirewallStatus,
    check_latest_tiktok_engine, check_mobile_cast_firewall_status,
    ensure_windows_start_menu_shortcut, install_mobile_casting_from_cdn,
    install_or_update_engine_from_cdn, is_mobile_casting_installed, repair_mobile_cast_firewall,
    run_mobile_cast_usb_driver_once, suppress_mobile_cast_auto_uac, uninstall_mobile_casting,
};
use studio_core::runtime_guard::check_no_conflicting_tiktok_studio;
use studio_core::session_import::{
    copy_original_session_storage, default_original_tiktok_appdata, resolve_userdata_dir,
};

mod accounts;
mod diagnostics;
mod docks;
mod host_notices;
mod hotkeys;
mod live_report;
mod login;
mod memory_guard;
mod menu;
use menu::menu_command;
mod app_update;
use app_update::AppUpdateState;
mod downloads;
mod gift_goal;
use downloads::ExtensionHub;
mod overlay_plugins;
use overlay_plugins::is_frame_layer;
mod settings;
mod sisi_cmd;
mod state;
mod studio_mode;
mod ui_kit;
mod wishes;
use crate::obs_model::ViewerWish;
use wishes::{WishEditor, WishSession};

fn transform_fields(
    ui: &mut egui::Ui,
    layer: &mut ObsLayer,
    parent: Option<ParentTransform>,
    per_row: usize,
) -> bool {
    // Show the rect the user actually sees on canvas. A group/nested
    // child stores raw coordinates that the parent transform scales,
    // offsets and possibly mirrors; editing those raw numbers made
    // Pos X/Y/W/H disagree with the resize box on screen (typing
    // +10 moved the box by 10 * parent scale).
    let raw = [
        layer.x,
        layer.y,
        layer.x + layer.width,
        layer.y + layer.height,
    ];
    let shown = parent.map(|p| p.map_rect(raw)).unwrap_or(raw);
    let (mut x, mut y) = (shown[0], shown[1]);
    let (mut w, mut h) = (shown[2] - shown[0], shown[3] - shown[1]);
    let min_dim = layer.kind.min_display_size();
    let mut changed = false;
    for (i, (label, value)) in [("X", &mut x), ("Y", &mut y), ("W", &mut w), ("H", &mut h)]
        .into_iter()
        .enumerate()
    {
        ui.label(RichText::new(label).color(TEXT_MUTED).size(11.5));
        let mut drag = egui::DragValue::new(value).speed(2.0).fixed_decimals(0);
        if i >= 2 {
            drag = drag.range(min_dim..=7680.0).clamp_existing_to_range(false);
        }
        changed |= ui.add_enabled(i >= 2 || !layer.locked, drag).changed();
        if per_row < 4 && (i + 1) % per_row == 0 {
            ui.end_row();
        }
    }
    if changed {
        match parent {
            None => {
                layer.x = x;
                layer.y = y;
                layer.resize_by(w - layer.width, h - layer.height, 7680.0);
            }
            Some(parent) => {
                // Convert the edited canvas rect back into stored
                // coordinates, then resize (crop/clamp rules) and
                // re-anchor so the displayed top-left stays where the
                // user typed it, including under a mirrored parent.
                let inv = parent.inverse().map_rect([x, y, x + w, y + h]);
                layer.resize_by(
                    (inv[2] - inv[0]) - layer.width,
                    (inv[3] - inv[1]) - layer.height,
                    7680.0,
                );
                layer.x = if parent.scale_x < 0.0 {
                    inv[2] - layer.width
                } else {
                    inv[0]
                };
                layer.y = if parent.scale_y < 0.0 {
                    inv[3] - layer.height
                } else {
                    inv[1]
                };
            }
        }
    }
    changed
}

pub(crate) use docks::configure_studio_theme;
use docks::{
    dock_button, layer_menu_items, modal_footer_sep, modal_primary_button, modal_secondary_button,
    paint_count_pill, paint_keyboard_focus_ring, paint_status_pill, seed_modal_sizes,
    show_studio_modal, take_modal_sizes_if_dirty, text_input_focused,
};
use login::render_qr_texture;
use state::*;
pub(crate) use state::{
    APP_WINDOW_TITLE, StudioLiteApp, resolve_project_root, run_headless_self_check,
};

impl eframe::App for StudioLiteApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.win32_icons_applied
            && let Some(icons) = &self.win32_window_icons
        {
            self.win32_icons_applied = icons.apply_to_window_titled(APP_WINDOW_TITLE);
        }
        if let Some(shot_path) = self.auto_screenshot_path.clone() {
            let captured = ctx.input(|i| {
                i.events.iter().find_map(|ev| {
                    if let egui::Event::Screenshot { image, .. } = ev {
                        Some(Arc::clone(image))
                    } else {
                        None
                    }
                })
            });
            if let Some(image) = captured {
                if let Some(parent) = shot_path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let raw: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
                if let Some(rgba) =
                    image::RgbaImage::from_raw(image.width() as u32, image.height() as u32, raw)
                {
                    let _ = rgba.save(&shot_path);
                }
                self.auto_screenshot_path = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        }

        // Live comments must reach sisi instantly: wake this UI the moment
        // the bridge reader thread receives an im.events payload, instead
        // of waiting for the next repaint tick.
        if let Some(client) = &self.bridge
            && self.bridge_wake_pid != client.child_pid()
        {
            self.bridge_wake_pid = client.child_pid();
            let wake_ctx = ctx.clone();
            client.set_event_wake(std::sync::Arc::new(move || {
                wake_ctx.request_repaint();
            }));
        }
        self.drain_worker_messages(ctx);
        if self.busy_label.as_deref() == Some("Reconnecting streaming engine...")
            && (self.bridge.is_some() || self.error_banner.is_some())
        {
            self.busy_label = None;
        }
        #[cfg(windows)]
        if let Some(camera) = &mut self.virtual_camera {
            ctx.request_repaint_after(Duration::from_millis(500));
            if let Err(reason) = camera.update(
                self.preview_surface
                    .filter(|_| self.mediasdk_ready && self.scene_synced_once),
            ) {
                self.virtual_camera = None;
                self.error_banner = Some(reason);
            }
        }
        if let Some(sizes) = take_modal_sizes_if_dirty() {
            self.profile.modal_sizes = sizes;
            self.save_profile();
        }
        self.poll_sisi_commands();
        self.tick_alert_box_layers();
        self.tick_wishes();
        self.poll_qr_if_needed();
        self.poll_auto_live_if_needed();

        let (minimized, focused) = ctx.input(|i| {
            let vp = i.viewport();
            (vp.minimized.unwrap_or(false), vp.focused.unwrap_or(true))
        });
        // The 1ms multimedia timer raises the whole system's timer
        // resolution; only the live/record pacing needs it. Holding it
        // while merely Ready kept every sleep/wait in the process (and
        // Windows itself) waking at 1ms granularity for nothing.
        if self.is_live || self.is_recording {
            if self._win_timer_guard.is_none() {
                self._win_timer_guard = Some(WinMultimediaTimerGuard::acquire_1ms());
            }
        } else {
            self._win_timer_guard = None;
        }
        let fullscreen_game_foreground = if !focused && !minimized {
            match self.last_fullscreen_probe {
                Some((at, cached)) if at.elapsed() < Duration::from_millis(500) => cached,
                _ => {
                    let probed = crate::win_preview::foreground_fullscreen_other_process();
                    self.last_fullscreen_probe = Some((Instant::now(), probed));
                    probed
                }
            }
        } else {
            self.last_fullscreen_probe = None;
            false
        };
        let has_visible_layers = self.active_scene().layers.iter().any(|l| l.visible)
            || (self.studio_mode
                && self.profile.scenes[self.program_scene_idx_safe()]
                    .layers
                    .iter()
                    .any(|l| l.visible));
        let live_feed_popped_out = self.live_feed_popped_out && self.profile.show_live_feed;
        let mut cadence = compute_runtime_cadence(RuntimePowerInput {
            minimized,
            focused,
            low_power_preview: self.profile.low_power_preview,
            live_feed_popped_out,
            portrait: self.profile.height > self.profile.width,
            under_load: self.preview_worker.memory_constrained()
                || (self.is_live && Instant::now() < self.preview_load_until),
            preview_enabled: self.profile.preview_enabled,
            has_visible_layers,
            has_audio_channels: !self.profile.audio_channels.is_empty(),
            is_live: self.is_live,
            is_recording: self.is_recording,
            eco_mode: self.profile.eco_mode,
            mode_adem: self.profile.mode_adem,
            fullscreen_game_foreground,
            busy_or_polling: self.qr_token.is_some()
                || self.busy_label.is_some()
                || self.live_chat_sending
                || self.boost_cards_inflight.load(Ordering::SeqCst)
                || self.boost_consume_inflight.load(Ordering::SeqCst)
                || self.engine_check_inflight
                || self.engine_download_inflight,
            // scene_dirty/sync only count as interaction briefly: if a
            // sync stalls (bridge busy, SDK not ready) they would
            // otherwise pin the editor at editing cadence forever and
            // idle capture preview would never drop to its 1 FPS tick
            // (measured 26% CPU idle with one capture overlay).
            interacting: self.active_drag.is_some()
                || self.active_transition.is_some()
                || ctx.input(|i| i.pointer.any_down() || !i.keys_down.is_empty())
                || ((self.scene_dirty || self.sync_inflight.load(Ordering::SeqCst))
                    && self.last_scene_sync.elapsed() < Duration::from_secs(2)),
        });
        let mut capture_scene_idxs = vec![self.profile.active_scene_idx];
        let program_idx = self.program_scene_idx_safe();
        if self.studio_mode && program_idx != self.profile.active_scene_idx {
            capture_scene_idxs.push(program_idx);
        }
        let capture_source_count = capture_scene_idxs
            .into_iter()
            .filter_map(|idx| self.profile.scenes.get(idx))
            .flat_map(|scene| &scene.layers)
            .filter(|layer| {
                layer.visible
                    && matches!(
                        layer.kind,
                        LayerKind::Monitor
                            | LayerKind::Window
                            | LayerKind::Game
                            | LayerKind::Camera
                    )
            })
            .count();
        crate::obs_model::limit_capture_preview_load_counted(
            &mut cadence,
            capture_source_count,
            self.preview_worker.memory_constrained()
                || (self.is_live && Instant::now() < self.preview_load_until),
        );
        self.preview_paused_by_eco = cadence.preview_paused_by_eco;

        // Only the editor needs browser hit-test readbacks. The native capture
        // and encoder clocks are independent of this hint.
        if let Some(client) = &self.bridge {
            let active_idx = self.profile.active_scene_idx;
            let prog_idx = self.program_scene_idx_safe();
            let mut has_visible_browser = false;
            let mut has_auto_fit_browser = false;
            for idx in [active_idx, prog_idx] {
                if let Some(sc) = self.profile.scenes.get(idx) {
                    for l in &sc.layers {
                        if l.visible && l.kind == LayerKind::Browser {
                            has_visible_browser = true;
                            if crate::obs_model::browser_auto_fit_enabled(l) {
                                has_auto_fit_browser = true;
                            }
                        }
                    }
                }
            }
            let interval = if cadence.preview_interval_ms.is_none()
                || !has_visible_browser
                || (!focused && !has_auto_fit_browser)
            {
                0_u64
            } else if !focused {
                1000
            } else if !self.is_live && !self.is_recording {
                // Browser hit-test readbacks only feed editor auto-fit;
                // offline idle does not need them four times a second.
                1000
            } else if self.profile.mode_adem && (self.is_live || self.is_recording) {
                // Mode Adem: readback editor cukup 1x/detik saat live.
                1000
            } else if self.profile.low_power_preview && (self.is_live || self.is_recording) {
                500
            } else {
                250
            };
            let key = (client.child_pid(), interval);
            if self.editor_sampling != Some(key) {
                self.editor_sampling = Some(key);
                self.sampling_seq += 1;
                let seq = self.sampling_seq;
                let client = client.clone();
                thread::spawn(move || {
                    let _ = client.call(
                        "mediasdk.setEditorSampling",
                        json!({"interval":interval, "seq":seq}),
                        Duration::from_secs(5),
                    );
                });
            }
        } else {
            self.editor_sampling = None;
        }

        if cadence.drop_preview_buffers {
            self.preview_texture = None;
            self.program_preview_texture = None;
            self.active_transition = None;
            if !self.preview_buffers_trimmed {
                // Dropped textures must be uploaded again even if the scene is static.
                self.preview_scene_gen = self.preview_scene_gen.wrapping_add(1);
                self.program_scene_gen = self.program_scene_gen.wrapping_add(1);
                self.preview_worker.release_idle_cache();
                self.preview_buffers_trimmed = true;
            }
        } else {
            self.preview_buffers_trimmed = false;
        }

        self.tick_live_preview_and_audio_meters(ctx, cadence);
        if cadence.preview_interval_ms.is_none() {
            studio_mode::release_upload_frames();
        }
        self.handle_shortcuts(ctx);

        if let Some(ms) = cadence.repaint_interval_ms {
            ctx.request_repaint_after(Duration::from_millis(ms));
        }
        if minimized {
            // Keep a popped-out Live Feed window alive and interactive while the main stage sleeps;
            // omitting `show_viewport_immediate` would cause eframe to destroy the secondary viewport.
            if self.live_feed_popped_out && self.profile.show_live_feed {
                self.ui_live_feed_dock(ctx);
            }
            // Do not recalculate a tiny physical stage or animate the hidden UI.
            // Windows sends a viewport event on restore, even without focus.
            self.history_tick(ctx);
            return;
        }

        self.ui_menu_bar(ctx);
        self.ui_bottom_status_bar(ctx);
        self.ui_dock_workspace(ctx);
        self.ui_live_feed_dock(ctx);
        self.ui_modals(ctx);
        if let Some((punish_id, url)) = self.host_notices.take_appeal_request() {
            const APPEAL_FALLBACK_URL: &str = "https://livecenter.tiktok.com/";
            if let Some(client) = self.bridge.clone() {
                let egui_ctx = ctx.clone();
                thread::spawn(move || {
                    let opened = client
                        .call(
                            "auth.openAppealPage",
                            json!({ "url": url, "punishId": punish_id }),
                            Duration::from_secs(15),
                        )
                        .is_ok_and(|res| res.get("ok").and_then(Value::as_bool) != Some(false));
                    if !opened {
                        egui_ctx.open_url(egui::OpenUrl::new_tab(APPEAL_FALLBACK_URL));
                        egui_ctx.request_repaint();
                    }
                });
            } else {
                ctx.open_url(egui::OpenUrl::new_tab(APPEAL_FALLBACK_URL));
            }
        }
        paint_keyboard_focus_ring(ctx);
        self.history_tick(ctx);
        if Instant::now() < self.history_hold_until {
            ctx.request_repaint_after(Duration::from_millis(650));
        }

        if self.auto_screenshot_path.is_some() && !self.auto_screenshot_requested {
            ctx.request_repaint_after(Duration::from_millis(80));
            let elapsed = self.startup_instant.elapsed();
            let boost_ready = !self.show_boost_cards_modal
                || !self.logged_in
                || self.boost_cards_fetched_session
                || (!self.boost_cards_inflight.load(Ordering::SeqCst)
                    && elapsed >= Duration::from_secs(12));
            let avatars_ready =
                self.avatar_pending.is_empty() || elapsed >= Duration::from_secs(12);
            let ready = self.scene_synced_once
                && self.preview_frames_after_sync >= 2
                && boost_ready
                && avatars_ready
                && elapsed >= Duration::from_secs(6);
            let offline_ready = std::env::var_os("TTL_OFFLINE_SCREENSHOT").is_some()
                && elapsed >= Duration::from_secs(2);
            if ready || offline_ready || elapsed >= Duration::from_secs(45) {
                self.auto_screenshot_requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                ctx.request_repaint();
            }
        } else if self.auto_screenshot_path.is_some() {
            ctx.request_repaint_after(Duration::from_millis(40));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.flush_profile_save();
        self.shutdown_outputs_and_bridge();
        if self.hub.restart
            && let Err(err) =
                std::env::current_exe().and_then(|exe| std::process::Command::new(exe).spawn())
        {
            eprintln!("Restart failed: {err}. Reopen TikTok Rust Lite manually.");
        }
    }
}
