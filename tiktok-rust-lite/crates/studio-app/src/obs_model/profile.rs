use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashSet, VecDeque};

/// One user-added soundboard button: a display name plus the audio file
/// on this PC (wav/mp3/ogg/m4a/flac/wma/aac). Stored in the profile so
/// the button survives restarts; the file itself is referenced, not copied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundboardCustomSound {
    pub name: String,
    pub path: String,
}

/// Automatic soundboard rule: when a matching gift arrives live, the
/// chosen effect plays by itself. `effect` is a builtin soundboard id
/// or `custom:<path>` for a user file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundboardGiftTrigger {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub gift_name: String,
    #[serde(default)]
    pub min_coins: u64,
    pub effect: String,
}

/// A gift actually seen arriving in this user's live, remembered so the
/// soundboard trigger dropdown can offer it without manual typing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundboardSeenGift {
    pub name: String,
    #[serde(default)]
    pub coins: u64,
}

/// User replacement file for one soundboard plug-in effect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundboardEffectOverride {
    pub effect_id: String,
    pub path: String,
}

fn default_soundboard_volume() -> f32 {
    0.8
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameTag {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoostCard {
    pub id: String,
    pub task_id: String,
    pub name: String,
    pub status: i64,
    pub expire_time: i64,
    pub effective_duration_sec: i64,
    pub card_source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockLayout {
    pub weights: [f32; 5],
    pub height: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<Value>,
}

impl Default for DockLayout {
    fn default() -> Self {
        Self {
            weights: [0.145, 0.195, 0.285, 0.155, 0.220],
            height: 254.0,
            state: None,
        }
    }
}

#[cfg(test)]
mod dock_layout_tests {
    use super::*;

    #[test]
    fn legacy_dock_layout_loads_without_serialized_workspace() {
        let legacy = json!({
            "weights": [0.145, 0.195, 0.285, 0.155, 0.220],
            "height": 254.0
        });
        let layout: DockLayout = serde_json::from_value(legacy).unwrap();

        assert_eq!(layout.height, 254.0);
        assert!(layout.state.is_none());
    }
}

fn deserialize_scene_index<'de, D: serde::Deserializer<'de>>(de: D) -> Result<usize, D::Error> {
    // A negative selection means no active scene, not an invalid scene collection.
    i64::deserialize(de).map(|idx| usize::try_from(idx).unwrap_or_default())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneLayout {
    pub width: i32,
    pub height: i32,
    pub scenes: Vec<ObsScene>,
    pub active_scene_idx: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObsProfile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_layout: Option<SceneLayout>,
    pub scenes: Vec<ObsScene>,
    #[serde(default, deserialize_with = "deserialize_scene_index")]
    pub active_scene_idx: usize,
    pub audio_channels: Vec<ObsAudioChannel>,
    #[serde(default)]
    pub audio_default_migrated: bool,
    #[serde(default)]
    pub mic_mono_migrated: bool,
    #[serde(default)]
    pub mic_ans_default_migrated: bool,
    #[serde(default)]
    pub mobile_cast_monitor_migrated: bool,
    #[serde(default)]
    pub universal_tier_migrated: bool,
    /// One-time move of the 9:16 portrait canvas (720x1280 / 1080x1920)
    /// to the 9:20 full-phone canvas (720x1600 / 1080x2400). A 9:16
    /// stream letterboxes with a big black bar on top of tall (9:20)
    /// viewer phones; the taller canvas fills the phone screen edge to
    /// edge. Set once, so switching back to 9:16 by hand sticks.
    #[serde(default)]
    pub portrait_full_screen_migrated: bool,
    #[serde(default)]
    pub monitor_device_id: String,
    pub room_title: String,
    pub is_game_topic: bool,
    pub game_tag_id: String,
    #[serde(default)]
    pub game_tag_name: String,
    #[serde(default, skip_serializing)]
    pub cached_game_tags: Vec<GameTag>,
    pub is_portrait: bool,
    pub width: i32,
    pub height: i32,
    pub fps: i32,
    pub bitrate_kbps: i32,
    pub audio_bitrate_kbps: i32,
    pub video_codec_name: String,
    pub auto_adapt_enabled: bool,
    pub preview_enabled: bool,
    pub probe_upload_mbps: f64,
    #[serde(default)]
    pub last_nickname: String,
    #[serde(default)]
    pub last_uid: String,
    #[serde(default)]
    pub transition: SceneTransitionConfig,
    #[serde(default)]
    pub mixer_layout: AudioMixerLayout,
    #[serde(default)]
    pub record_output_dir: String,
    #[serde(default = "default_record_format")]
    pub record_format: String,
    #[serde(default)]
    pub record_bitrate_kbps: i32,
    #[serde(default)]
    pub eco_mode: bool,
    /// Mode Adem: hemat CPU/GPU lokal (preview/capture editor) tanpa
    /// menurunkan kualitas output live. Default nyala.
    #[serde(default = "default_true")]
    pub mode_adem: bool,
    #[serde(default = "default_true")]
    pub low_power_preview: bool,
    #[serde(default)]
    pub compatibility_preview: bool,
    #[serde(default = "default_true")]
    pub show_preview_panel: bool,
    #[serde(default = "default_true")]
    pub show_live_feed: bool,
    #[serde(default = "default_true")]
    pub show_soundboard: bool,
    #[serde(default = "default_true")]
    pub show_plugins: bool,
    #[serde(default = "default_soundboard_volume")]
    pub soundboard_volume: f32,
    #[serde(default)]
    pub soundboard_custom: Vec<SoundboardCustomSound>,
    #[serde(default)]
    pub soundboard_gift_triggers: Vec<SoundboardGiftTrigger>,
    /// Gifts seen in live, newest first, for the trigger dropdown.
    #[serde(default)]
    pub soundboard_seen_gifts: Vec<SoundboardSeenGift>,
    /// Plug-in effect ids the user deleted from the soundboard.
    #[serde(default)]
    pub soundboard_hidden_effects: Vec<String>,
    /// Plug-in effects whose file the user replaced with their own.
    #[serde(default)]
    pub soundboard_effect_overrides: Vec<SoundboardEffectOverride>,
    #[serde(default)]
    pub hidden_docks: [bool; 5],
    #[serde(default)]
    pub dock_layout: DockLayout,
    #[serde(default = "default_true")]
    pub download_gift_images: bool,
    #[serde(default)]
    pub show_canvas_grid: bool,
    /// Portrait canvas guide showing the area the TikTok viewer UI
    /// covers (comments/buttons/title), so overlays are not placed
    /// where viewers cannot see them. Guide only; never streamed.
    #[serde(default = "default_true")]
    pub show_safe_area_guide: bool,
    #[serde(default = "default_true")]
    pub show_canvas_magnet: bool,
    /// Protects against orientation changes outside the explicit Scenes tabs.
    #[serde(default = "default_true")]
    pub lock_orientation: bool,
    #[serde(default)]
    pub live_feed_settings: LiveFeedSettings,
    #[serde(default)]
    pub hotkeys: HotkeyMap,
    /// User-resized studio popup sizes by modal id: [width, height].
    #[serde(default)]
    pub modal_sizes: std::collections::HashMap<String, [f32; 2]>,
    /// Nilai Properties tiap plugin DWDA (plugin id -> key -> nilai),
    /// diisi dari popup Properties plugin itu sendiri. Plugin lama
    /// tanpa schema tidak punya entri di sini.
    #[serde(default)]
    pub plugin_properties:
        std::collections::HashMap<String, std::collections::HashMap<String, serde_json::Value>>,
}

impl ObsProfile {
    pub fn select_video_encoder(&mut self, name: &str) {
        name.clone_into(&mut self.video_codec_name);
    }

    pub(crate) fn normalize_video_settings(&mut self) {
        if self.width <= 0 || self.height <= 0 {
            (self.width, self.height) = if self.is_portrait {
                (1080, 1920)
            } else {
                (1920, 1080)
            };
        }
        self.is_portrait = self.height > self.width;
        if self.fps <= 0 {
            self.fps = 60;
        }
        if !self.portrait_full_screen_migrated {
            self.portrait_full_screen_migrated = true;
            // 9:16 portrait -> 9:20 full-phone portrait, once. Layers are
            // reframed by resize_canvas: full-canvas layers stay full (no
            // black bar), bottom overlays stay on the bottom edge.
            let full_phone = |w: i32, h: i32| match (w, h) {
                (720, 1280) => Some((720, 1600)),
                (1080, 1920) => Some((1080, 2400)),
                _ => None,
            };
            if let Some((w, h)) = full_phone(self.width, self.height) {
                self.resize_canvas(w, h);
            }
            if let Some(other) = &mut self.other_layout
                && let Some((w, h)) = full_phone(other.width, other.height)
            {
                let old = (other.width, other.height);
                other.width = w;
                other.height = h;
                for scene in &mut other.scenes {
                    scene.resize_canvas(old, (w, h));
                }
            }
        }
        let normalize_layers = |scenes: &mut [ObsScene]| {
            for scene in scenes.iter_mut() {
                normalize_group_layer_positions(&mut scene.layers);
                for layer in &mut scene.layers {
                    // Jaga agar layer tidak mati saat ganti ukuran canvas.
                    if layer.width <= 0.0 {
                        layer.width = 320.0;
                    }
                    if layer.height <= 0.0 {
                        layer.height = 240.0;
                    }
                    // Sociabuzz selalu di-auto-fit agar crop lama tidak sembunyikan alert.
                    if layer.kind == LayerKind::Browser
                        && is_sociabuzz_url(
                            layer.payload["url"].as_str().unwrap_or(&layer.source_key),
                        )
                    {
                        layer.payload["autoFitBounds"] = Value::Bool(true);
                        layer.payload["autoFitExplicit"] = json!(true);
                        reset_layer_crop_preserving_visual_position(layer);
                    }
                }
            }
        };
        normalize_layers(&mut self.scenes);
        if let Some(other) = &mut self.other_layout {
            normalize_layers(&mut other.scenes);
        }
    }

    /// A size change inside the same orientation is always fine; flipping between
    /// landscape and portrait needs the orientation lock to be off.
    pub(crate) fn allows_canvas_size(&self, width: i32, height: i32) -> bool {
        !self.lock_orientation || (height > width) == (self.height > self.width)
    }

    pub(crate) fn alternate_size(&self) -> (i32, i32) {
        if let Some(other) = &self.other_layout
            && other.width > 0
            && other.height > 0
            && (other.height > other.width) != self.is_portrait
        {
            return (other.width, other.height);
        }
        if self.width == self.height {
            (1080, 1920)
        } else {
            (self.height, self.width)
        }
    }

    pub(crate) fn switch_layout(
        &mut self,
        width: i32,
        height: i32,
        new_scene_id: impl FnOnce() -> String,
    ) {
        let target_portrait = height > width;
        // Landscape (16:9) and Portrait (9:16) maintain completely independent scene collections.
        // Never duplicate or copy scenes/sources from one orientation into the other.
        let mut incoming = self
            .other_layout
            .take()
            .filter(|layout| {
                !layout.scenes.is_empty()
                    && layout.width > 0
                    && layout.height > 0
                    && (layout.height > layout.width) == target_portrait
            })
            .unwrap_or_else(|| SceneLayout {
                width,
                height,
                active_scene_idx: 0,
                scenes: vec![ObsScene {
                    id: new_scene_id(),
                    name: "Scene 1".into(),
                    layers: Vec::new(),
                }],
            });
        std::mem::swap(&mut self.scenes, &mut incoming.scenes);
        std::mem::swap(&mut self.active_scene_idx, &mut incoming.active_scene_idx);
        std::mem::swap(&mut self.width, &mut incoming.width);
        std::mem::swap(&mut self.height, &mut incoming.height);
        self.other_layout = Some(incoming);
        self.active_scene_idx = self
            .active_scene_idx
            .min(self.scenes.len().saturating_sub(1));
        self.is_portrait = self.height > self.width;
        self.resize_canvas(width, height);
    }

    pub(crate) fn resize_canvas(&mut self, width: i32, height: i32) -> bool {
        let old_size = (self.width, self.height);
        if old_size == (width, height) || width <= 0 || height <= 0 {
            return false;
        }
        self.width = width;
        self.height = height;
        self.is_portrait = height > width;
        for scene in &mut self.scenes {
            scene.resize_canvas(old_size, (width, height));
        }
        true
    }
}

pub(crate) fn is_sociabuzz_url(url: &str) -> bool {
    let Some((scheme, rest)) = url.trim().split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return false;
    }
    let authority = rest.split(['/', '\\', '?', '#']).next().unwrap_or_default();
    let host_port = authority.rsplit('@').next().unwrap_or_default();
    let host = host_port.split(':').next().unwrap_or_default();
    let mut labels = host.trim_end_matches('.').rsplit('.');
    labels.next().is_some_and(|s| s.eq_ignore_ascii_case("com"))
        && labels
            .next()
            .is_some_and(|s| s.eq_ignore_ascii_case("sociabuzz"))
}

impl Default for ObsProfile {
    fn default() -> Self {
        Self {
            other_layout: None,
            scenes: vec![ObsScene {
                id: "scene_1".into(),
                name: "Scene 1".into(),
                layers: Vec::new(),
            }],
            active_scene_idx: 0,
            audio_channels: Vec::new(),
            audio_default_migrated: false,
            mic_mono_migrated: false,
            mic_ans_default_migrated: false,
            mobile_cast_monitor_migrated: false,
            universal_tier_migrated: false,
            portrait_full_screen_migrated: false,
            monitor_device_id: String::new(),
            room_title: "Live Stream".into(),
            is_game_topic: true,
            game_tag_id: String::new(),
            game_tag_name: String::new(),
            cached_game_tags: Vec::new(),
            is_portrait: false,
            width: 1920,
            height: 1080,
            fps: 60,
            bitrate_kbps: 6000,
            audio_bitrate_kbps: 256,
            video_codec_name: "h264".into(),
            auto_adapt_enabled: true,
            preview_enabled: true,
            probe_upload_mbps: 10.0,
            last_nickname: String::new(),
            last_uid: String::new(),
            transition: SceneTransitionConfig::default(),
            mixer_layout: AudioMixerLayout::Horizontal,
            record_output_dir: String::new(),
            record_format: default_record_format(),
            record_bitrate_kbps: 0,
            eco_mode: false,
            mode_adem: true,
            low_power_preview: false,
            compatibility_preview: false,
            show_preview_panel: true,
            show_live_feed: true,
            show_soundboard: true,
            show_plugins: true,
            soundboard_volume: default_soundboard_volume(),
            soundboard_custom: Vec::new(),
            soundboard_gift_triggers: Vec::new(),
            soundboard_seen_gifts: Vec::new(),
            soundboard_hidden_effects: Vec::new(),
            soundboard_effect_overrides: Vec::new(),
            hidden_docks: [false; 5],
            dock_layout: DockLayout::default(),
            download_gift_images: true,
            show_canvas_grid: false,
            show_safe_area_guide: true,
            show_canvas_magnet: true,
            lock_orientation: true,
            live_feed_settings: LiveFeedSettings::default(),
            hotkeys: HotkeyMap::default(),
            modal_sizes: std::collections::HashMap::new(),
            plugin_properties: std::collections::HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardwareTier {
    /// Dedicated/modern hardware GPU encoder + >= 8 CPU threads + >= ~7 GB RAM:
    /// 1080p60 @ 8000 kbps video, 256 kbps AAC-LC audio, native 60 FPS preview.
    High,
    /// Hardware GPU encoder on < 8 CPU threads or < ~7 GB RAM (entry laptop / iGPU):
    /// 720p60 @ 4500 kbps video, 192 kbps AAC-LC audio, native 60 FPS preview offline & adaptive live.
    Balanced,
    /// Software CPU-only encoder (`ByteVC0`, no hardware GPU encoder):
    /// 720p30 @ 3200 kbps video, 160 kbps AAC-LC audio, Low Power Preview enabled by default.
    LowSpec,
}

const HIGH_TIER_MIN_RAM_BYTES: u64 = 7_200_000_000;

pub fn classify_hardware_tier(
    has_hw_encoder: bool,
    cpu_threads: usize,
    total_ram_bytes: u64,
) -> HardwareTier {
    if !has_hw_encoder {
        return HardwareTier::LowSpec;
    }
    if cpu_threads >= 8 && (total_ram_bytes == 0 || total_ram_bytes >= HIGH_TIER_MIN_RAM_BYTES) {
        HardwareTier::High
    } else {
        HardwareTier::Balanced
    }
}

impl ObsProfile {
    pub fn apply_universal_hardware_tier(
        &mut self,
        tier: HardwareTier,
        is_fresh_install: bool,
    ) -> bool {
        if self.universal_tier_migrated {
            return false;
        }
        self.universal_tier_migrated = true;
        if is_fresh_install {
            let (long_side, short_side, fps, v_kbps, a_kbps, low_power) = match tier {
                HardwareTier::High => (1920, 1080, 60, 8000, 256, false),
                HardwareTier::Balanced => (1280, 720, 60, 4500, 192, false),
                HardwareTier::LowSpec => (1280, 720, 30, 3200, 160, true),
            };
            let (target_w, target_h) = if self.is_portrait {
                (short_side, long_side)
            } else {
                (long_side, short_side)
            };
            self.resize_canvas(target_w, target_h);
            self.fps = fps;
            self.bitrate_kbps = v_kbps;
            self.audio_bitrate_kbps = a_kbps;
            self.low_power_preview = low_power;
        } else {
            match tier {
                HardwareTier::High => {
                    self.low_power_preview = false;
                    if self.bitrate_kbps == 6000
                        && self.fps >= 60
                        && self.width.max(self.height) >= 1920
                    {
                        self.bitrate_kbps = 8000;
                    }
                    if self.audio_bitrate_kbps == 160 {
                        self.audio_bitrate_kbps = 256;
                    }
                }
                HardwareTier::Balanced => {
                    self.low_power_preview = false;
                    if self.audio_bitrate_kbps == 160 {
                        self.audio_bitrate_kbps = 192;
                    }
                }
                HardwareTier::LowSpec => {
                    self.low_power_preview = true;
                }
            }
        }
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimePowerInput {
    pub portrait: bool,
    pub minimized: bool,
    pub focused: bool,
    pub preview_enabled: bool,
    pub has_visible_layers: bool,
    pub has_audio_channels: bool,
    pub is_live: bool,
    pub is_recording: bool,
    pub eco_mode: bool,
    pub mode_adem: bool,
    pub busy_or_polling: bool,
    /// Another process owns a fullscreen foreground window (a game covering a monitor).
    /// The editor preview then yields the GPU to it instead of snapshotting at full rate.
    pub fullscreen_game_foreground: bool,
    /// Editor-only signal. Never change the encoder or profile from this policy.
    pub under_load: bool,
    pub low_power_preview: bool,
    /// True when the detached Live Feed pop-out window is currently open.
    pub live_feed_popped_out: bool,
    /// True while the user is actively editing (dragging, scene dirty,
    /// transition running, pointer/key held). Offline idle without this
    /// signal must stay near-zero CPU: the editor preview and the whole
    /// egui repaint clock drop to a slow tick instead of running 30 FPS
    /// forever just because the window is focused.
    pub interacting: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeCadence {
    pub preview_interval_ms: Option<u64>,
    pub peaks_interval_ms: Option<u64>,
    pub repaint_interval_ms: Option<u64>,
    pub drop_preview_buffers: bool,
    pub preview_paused_by_eco: bool,
    pub allow_mediasdk_snapshot: bool,
    pub fast_preview_scale: bool,
    pub max_preview_dim: u32,
    /// Ready and untouched: not live/record/busy/interacting. The
    /// preview stays smooth in this state (user requirement: idle
    /// preview must not stutter); lightness comes from the capture
    /// path itself, not from dropping frames or resolution.
    pub idle_offline: bool,
}

pub const MAX_PREVIEW_DIM: u32 = 1920;

/// Focus is independent of visibility: a second monitor can show the live stage.
pub fn compute_runtime_cadence(input: RuntimePowerInput) -> RuntimeCadence {
    let fullscreen_game_unfocused =
        input.fullscreen_game_foreground && !input.focused && !input.minimized;
    let preview_paused_by_eco = input.eco_mode
        && input.preview_enabled
        && (input.is_live || input.is_recording || fullscreen_game_unfocused);
    let drop_preview_buffers = !input.preview_enabled || preview_paused_by_eco;

    // A fullscreen game owns the GPU while Lite is unfocused. When Eco mode is ON (or preview is
    // disabled), offline mode pauses preview snapshots and drops buffers entirely (with a 1s
    // repaint to recover on alt-tab). When Eco mode is OFF and preview is enabled, keep the
    // canvas texture alive at a gentle 500ms refresh so tab-switching or dual-monitor setup
    // never blanks the stage into empty wireframes. While LIVE or recording, only the editor
    // preview copy is throttled while the encoder keeps its own cadence.
    if fullscreen_game_unfocused {
        if input.is_live || input.is_recording || input.busy_or_polling {
            let snapshot_active = input.has_visible_layers && !drop_preview_buffers;
            let game_ms = if input.under_load { 250 } else { 100 };
            return RuntimeCadence {
                preview_interval_ms: snapshot_active.then_some(game_ms),
                peaks_interval_ms: input.has_audio_channels.then_some(500),
                repaint_interval_ms: Some(if snapshot_active { game_ms } else { 500 }),
                drop_preview_buffers,
                preview_paused_by_eco,
                allow_mediasdk_snapshot: snapshot_active,
                fast_preview_scale: true,
                max_preview_dim: 640,
                idle_offline: false,
            };
        }
        if !input.preview_enabled || input.eco_mode {
            return RuntimeCadence {
                preview_interval_ms: None,
                peaks_interval_ms: None,
                repaint_interval_ms: Some(1000),
                drop_preview_buffers: true,
                preview_paused_by_eco,
                allow_mediasdk_snapshot: false,
                fast_preview_scale: true,
                max_preview_dim: 0,
                idle_offline: false,
            };
        }
        let snapshot_active = input.has_visible_layers;
        return RuntimeCadence {
            preview_interval_ms: snapshot_active.then_some(500),
            peaks_interval_ms: input.has_audio_channels.then_some(500),
            repaint_interval_ms: Some(500),
            drop_preview_buffers: false,
            preview_paused_by_eco: false,
            allow_mediasdk_snapshot: snapshot_active,
            fast_preview_scale: true,
            max_preview_dim: 640,
            idle_offline: false,
        };
    }

    if input.minimized {
        let repaint = if input.live_feed_popped_out {
            Some(150)
        } else if input.is_live || input.is_recording || input.busy_or_polling {
            Some(1000)
        } else {
            None
        };
        return RuntimeCadence {
            preview_interval_ms: None,
            peaks_interval_ms: None,
            repaint_interval_ms: repaint,
            // Keep the last texture across minimize/restore. Discarding it also
            // forces a working-set trim while the encoder is still running.
            drop_preview_buffers,
            preview_paused_by_eco,
            allow_mediasdk_snapshot: false,
            fast_preview_scale: true,
            max_preview_dim: 0,
            idle_offline: false,
        };
    }

    let preview_active = input.has_visible_layers && !drop_preview_buffers;
    let active_ui = input.focused || input.live_feed_popped_out;

    let saving = input.low_power_preview && (input.is_live || input.is_recording);
    // Offline and untouched: nothing on air, nobody editing. The user
    // requires the idle preview to stay smooth and full quality, so
    // cadence matches offline editing (15 FPS focused); CPU is saved
    // in the capture/compose/upload path, never by stuttering here.
    let idle_offline =
        !input.is_live && !input.is_recording && !input.busy_or_polling && !input.interacting;
    let preview_interval_ms = if !preview_active {
        None
    } else if input.mode_adem {
        // Mode Adem: yang dihemat cuma preview lokal. Output live
        // (canvas/encoder/bitrate) tidak disentuh sama sekali.
        Some(if input.is_live || input.is_recording {
            if active_ui { 100 } else { 250 }
        } else if idle_offline {
            if active_ui { 250 } else { 500 }
        } else if active_ui {
            100
        } else {
            250
        })
    } else if input.eco_mode {
        Some(if active_ui { 200 } else { 600 })
    } else if idle_offline {
        Some(if active_ui { 67 } else { 100 })
    } else if saving {
        // Keep time between frames consistent across orientations. Cut pixels
        // before sacrificing motion, leaving the SDK encoder on its own clock.
        Some(match (active_ui, input.under_load) {
            (true, false) => 33,
            (true, true) => 50,
            (false, false) => 67,
            (false, true) => 100,
        })
    } else if input.is_live || input.is_recording {
        // The on-air encoder keeps its configured cadence; the editor's duplicate
        // Preview and Program canvases only need 30 FPS while output is active.
        Some(if active_ui {
            if input.under_load { 50 } else { 33 }
        } else if input.under_load {
            100
        } else {
            33
        })
    } else if !active_ui {
        // Offline but interacting via pop-out / second monitor.
        Some(100)
    } else {
        // Offline editing: 15 FPS preview is plenty; the selection box
        // itself tracks input-rate egui repaints, and drag content is
        // already capped at 10 FPS in the preview tick.
        Some(67)
    };

    let peaks_interval_ms = if !input.has_audio_channels {
        None
    } else if idle_offline {
        // Nobody is watching the meter bounce at 10 Hz while Ready;
        // it still updates twice a second and instantly on interaction.
        Some(500)
    } else if input.mode_adem {
        Some(if active_ui { 500 } else { 1000 })
    } else if input.eco_mode {
        Some(if active_ui { 250 } else { 500 })
    } else if saving && !active_ui {
        Some(250)
    } else if !active_ui {
        Some(180)
    } else {
        Some(100)
    };

    let mut repaint_ms: Option<u64> = None;
    for candidate in [
        preview_interval_ms,
        peaks_interval_ms,
        if input.busy_or_polling {
            Some(150)
        } else {
            None
        },
        if input.is_live || input.is_recording {
            Some(500)
        } else {
            None
        },
    ]
    .into_iter()
    .flatten()
    {
        repaint_ms = Some(repaint_ms.map_or(candidate, |cur| cur.min(candidate)));
    }

    // Preserve detail for editing. Off-focus copies only need monitor-size previews.
    let max_preview_dim = match (input.eco_mode || input.mode_adem, active_ui, input.under_load) {
        (true, _, _) | (_, false, true) => 640,
        _ => 1280,
    };
    let max_preview_dim = if saving && input.portrait {
        max_preview_dim.min(if active_ui && !input.under_load {
            720
        } else {
            480
        })
    } else if saving {
        max_preview_dim.min(match (active_ui, input.under_load) {
            (true, false) => 960,
            (true, true) | (false, false) => 640,
            (false, true) => 480,
        })
    } else {
        max_preview_dim
    };
    // Older adapters without a shared surface still need the canvas when visible.
    let allow_mediasdk_snapshot = preview_active;

    RuntimeCadence {
        preview_interval_ms,
        peaks_interval_ms,
        repaint_interval_ms: repaint_ms,
        drop_preview_buffers,
        preview_paused_by_eco,
        allow_mediasdk_snapshot,
        fast_preview_scale: input.eco_mode || input.mode_adem || !active_ui,
        max_preview_dim,
        idle_offline,
    }
}

pub fn limit_capture_preview_load(
    cadence: &mut RuntimeCadence,
    capture_source_visible: bool,
    under_load: bool,
) {
    limit_capture_preview_load_counted(
        cadence,
        if capture_source_visible { 1 } else { 0 },
        under_load,
    );
}

/// Shared preview frame budget: every visible capture overlay pays capture +
/// composite in the same serial worker, so the editor preview (never the
/// live output) steps down as more capture sources stack up, and steps back
/// up when they are removed/hidden. Tiers: 1 -> 50ms/960px, 2-3 -> 67/854,
/// 4-5 -> 100/720, 6+ -> 125/640. Under load shifts one tier down.
pub fn limit_capture_preview_load_counted(
    cadence: &mut RuntimeCadence,
    capture_source_count: usize,
    under_load: bool,
) {
    let Some(interval_ms) = cadence.preview_interval_ms else {
        return;
    };
    if capture_source_count == 0 {
        return;
    }

    // A visible capture source makes every editor frame pay for a desktop/window
    // blit (or PrintWindow), a CPU composite, a fingerprint and a texture upload.
    // One overlay already made the cursor stutter at 20 FPS/960px on the
    // user's laptop, so the editor copy runs 15 FPS/854px for one capture
    // and steps down from there; the encoder cadence/resolution are
    // untouched. Under load (memory pressure or a stressed LIVE output)
    // drop further instead of stuttering.
    let base_tier = match capture_source_count {
        0 | 1 => 0,
        2 | 3 => 1,
        4 | 5 => 2,
        _ => 3,
    };
    let tier = if under_load {
        (base_tier + 1).max(2)
    } else {
        base_tier
    };
    // Idle uses the same tiers as editing: the preview must stay
    // smooth and full quality while Ready. The tiers only bound how
    // many capture overlays share one serial compose worker; the
    // per-frame capture cost itself is cut in the GDI/compose/upload
    // path (see win_preview), not by stuttering the idle preview.
    let minimum_interval_ms = [67, 100, 125, 167, 200][tier.min(4)];
    let interval_ms = interval_ms.max(minimum_interval_ms);
    cadence.preview_interval_ms = Some(interval_ms);
    cadence.repaint_interval_ms = Some(
        cadence
            .repaint_interval_ms
            .map_or(interval_ms, |current| current.max(interval_ms)),
    );
    cadence.max_preview_dim = cadence
        .max_preview_dim
        .min([854, 720, 640, 540, 480][tier.min(4)]);
    cadence.fast_preview_scale = true;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamSyncAction {
    None,
    /// Temporarily adjust MediaSDK ABR offset (negative kbps drains send queue; 0 restores full target).
    SetAbrOffset(i32),
    /// Flush stale RTMP/RTMPQ send buffer by reconnecting ingest on the exact same LIVE room.
    ResyncStream {
        reason: String,
        delay_ms: i64,
    },
    /// Auto-resync exhausted after repeated network drops; end live cleanly.
    GiveUpDisconnect(String),
}

#[derive(Debug, Clone, Default)]
pub struct StreamSyncMonitor {
    delay_high_streak: u32,
    stall_streak: u32,
    healthy_streak: u32,
    abr_throttled: bool,
    consecutive_resyncs: u32,
}

impl StreamSyncMonitor {
    pub const MAX_CONSECUTIVE_RESYNCS: u32 = 5;
    pub const RESYNC_COOLDOWN_SECS: u64 = 25;

    pub fn evaluate(
        &mut self,
        is_streaming: bool,
        package_delay_ms: i64,
        send_bitrate_kbps: f64,
        enc_fps: f64,
        last_resync_elapsed_secs: u64,
        last_error: &str,
    ) -> StreamSyncAction {
        let can_resync = last_resync_elapsed_secs >= Self::RESYNC_COOLDOWN_SECS
            && self.consecutive_resyncs < Self::MAX_CONSECUTIVE_RESYNCS;

        if !is_streaming {
            self.delay_high_streak = 0;
            self.stall_streak = 0;
            self.healthy_streak = 0;
            if self.consecutive_resyncs < Self::MAX_CONSECUTIVE_RESYNCS {
                return StreamSyncAction::ResyncStream {
                    reason: if last_error.trim().is_empty() {
                        "signal drop".into()
                    } else {
                        last_error.trim().to_string()
                    },
                    delay_ms: package_delay_ms.max(0),
                };
            }
            return StreamSyncAction::GiveUpDisconnect(if last_error.trim().is_empty() {
                "Stream disconnected after retry limit".into()
            } else {
                last_error.trim().to_string()
            });
        }

        let delay = package_delay_ms.max(0);
        let stalled = enc_fps >= 5.0 && send_bitrate_kbps < 80.0;

        if delay >= 4000 {
            self.delay_high_streak = self.delay_high_streak.saturating_add(1);
            self.healthy_streak = 0;
        } else {
            self.delay_high_streak = 0;
        }

        if stalled {
            self.stall_streak = self.stall_streak.saturating_add(1);
            self.healthy_streak = 0;
        } else {
            self.stall_streak = 0;
        }

        // Immediate flush on extreme send-queue backlog (>=7s), sustained backlog (>=4s for 2 ticks),
        // or stalled upload (<80 kbps for 3 ticks while encoder keeps producing frames).
        if can_resync && (delay >= 7000 || self.delay_high_streak >= 2) {
            self.delay_high_streak = 0;
            self.stall_streak = 0;
            return StreamSyncAction::ResyncStream {
                reason: format!("high delay ({:.1}s)", delay as f64 / 1000.0),
                delay_ms: delay,
            };
        }
        if can_resync && self.stall_streak >= 3 {
            self.stall_streak = 0;
            self.delay_high_streak = 0;
            return StreamSyncAction::ResyncStream {
                reason: "upload stall".into(),
                delay_ms: delay,
            };
        }

        // Stage 1: shed bitrate proactively via ABRConfig when backlog hits >=1.5s, restore once <0.8s.
        if delay >= 1500 && !self.abr_throttled {
            self.abr_throttled = true;
            return StreamSyncAction::SetAbrOffset(-600);
        }
        if delay < 800 && !stalled {
            self.healthy_streak = self.healthy_streak.saturating_add(1);
            if self.healthy_streak >= 10 {
                self.consecutive_resyncs = 0;
            }
            if self.abr_throttled {
                self.abr_throttled = false;
                return StreamSyncAction::SetAbrOffset(0);
            }
        }

        StreamSyncAction::None
    }

    pub fn record_resync_attempt(&mut self, succeeded: bool) {
        self.delay_high_streak = 0;
        self.stall_streak = 0;
        self.healthy_streak = 0;
        self.abr_throttled = false;
        if succeeded {
            self.consecutive_resyncs = self.consecutive_resyncs.saturating_add(1);
        } else {
            self.consecutive_resyncs = Self::MAX_CONSECUTIVE_RESYNCS;
        }
    }
}

/// Returns true only when live stream telemetry indicates real sustained encoding/CPU/network
/// stress (not merely 95-99% 3D shader GPU usage while dedicated NVENC hardware holds full FPS).
pub fn is_live_stream_genuinely_stressed(
    enc_fps: f64,
    target_fps: i32,
    cpu_pct: f64,
    send_bitrate_kbps: f64,
    target_bitrate_kbps: i32,
) -> bool {
    let fps_stressed = target_fps > 0 && enc_fps > 0.5 && enc_fps < (target_fps as f64) * 0.82;
    let cpu_stressed = cpu_pct >= 93.0;
    let net_stressed = target_bitrate_kbps > 0
        && send_bitrate_kbps > 1.0
        && send_bitrate_kbps < (target_bitrate_kbps as f64) * 0.45;
    fps_stressed || cpu_stressed || net_stressed
}

/// Scales the stage physical preview target down to `max_dim` when Eco mode caps preview resolution.
pub fn effective_preview_target_size(
    stage_phys: Option<(u32, u32)>,
    canvas_w: i32,
    canvas_h: i32,
    max_dim: u32,
) -> Option<(u32, u32)> {
    let base = stage_phys.or(if canvas_w > 0 && canvas_h > 0 {
        Some((canvas_w as u32, canvas_h as u32))
    } else {
        None
    })?;
    let cap = max_dim.max(64);
    let longest = base.0.max(base.1);
    if longest <= cap {
        return Some(base);
    }
    let scale = (cap as f32) / (longest as f32);
    let w = ((base.0 as f32 * scale).round() as u32).max(64);
    let h = ((base.1 as f32 * scale).round() as u32).max(64);
    Some((w, h))
}

#[derive(Debug, Clone)]
pub struct SourceCandidate {
    pub kind: LayerKind,
    pub key: String,
    pub label: String,
    pub source_width: f32,
    pub source_height: f32,
    pub payload: Value,
}

#[derive(Debug, Clone)]
pub struct AudioCandidate {
    pub kind: AudioChannelKind,
    pub id: String,
    pub label: String,
    pub payload: Value,
}

#[derive(Debug, Clone)]
pub struct EncoderCandidate {
    pub label: String,
    pub name: String,
}

#[derive(Debug, Clone, Default)]
pub struct HardwareCatalog {
    pub monitors: Vec<SourceCandidate>,
    pub games: Vec<SourceCandidate>,
    pub windows: Vec<SourceCandidate>,
    pub cameras: Vec<SourceCandidate>,
    pub mics: Vec<AudioCandidate>,
    pub speakers: Vec<AudioCandidate>,
    pub app_audios: Vec<AudioCandidate>,
    pub encoders: Vec<EncoderCandidate>,
    pub default_mic_id: String,
    pub default_speaker_id: String,
    pub app_audio_supported: bool,
    pub bonjour_installed: Option<bool>,
}

impl HardwareCatalog {
    pub fn gpu_h264(&self) -> Option<&EncoderCandidate> {
        // Hardware first: NVENC (dedicated), then Intel QSV (iGPU, e.g.
        // laptops whose NVIDIA MX has no NVENC), then AMD AMF / generic HW.
        // H264_QSV_EX is disabled in the bridge, so it is not offered here.
        ["H264_NVENC_EX", "H264_NVENC", "H264_QSV", "H264_AMF_EX", "H264_AMF", "H264_HW"]
            .into_iter()
            .find_map(|name| self.video_encoder(name))
    }

    pub fn cpu_h264(&self) -> Option<&EncoderCandidate> {
        ["ByteVC0", "H264_SW"]
            .into_iter()
            .find_map(|name| self.video_encoder(name))
    }

    pub fn video_encoder(&self, name: &str) -> Option<&EncoderCandidate> {
        let name = name.trim();
        self.encoders
            .iter()
            .find(|enc| enc.name.eq_ignore_ascii_case(name))
    }
}

pub fn go_live_blocker(
    engine_ready: bool,
    busy: bool,
    logged_in: bool,
    layers: &[ObsLayer],
) -> Option<&'static str> {
    if !engine_ready {
        Some("Starting")
    } else if busy {
        Some("Please wait")
    } else if !logged_in {
        Some("Sign in first")
    } else if !layers.iter().any(|l| l.visible) {
        Some("Add a source")
    } else {
        None
    }
}

pub fn boost_use_blocker(
    logged_in: bool,
    is_live: bool,
    active_boost: bool,
    card_expired: bool,
) -> Option<&'static str> {
    if !logged_in {
        Some("Sign in first")
    } else if card_expired {
        Some("Expired")
    } else if active_boost {
        Some("Already active")
    } else if !is_live {
        Some("Go live first")
    } else {
        None
    }
}

pub fn format_boost_duration(secs: i64) -> String {
    if secs <= 0 {
        return String::new();
    }
    if secs < 60 {
        return format!("{secs}s");
    }
    if secs < 3600 {
        return format!("{}m", secs / 60);
    }
    let hours = secs / 3600;
    let rem_mins = (secs % 3600) / 60;
    if rem_mins == 0 {
        format!("{hours}h")
    } else {
        format!("{hours}h {rem_mins}m")
    }
}

pub fn format_boost_expiry(expire_unix: i64, now_unix: i64) -> String {
    if expire_unix <= 0 {
        return String::new();
    }
    let remaining = expire_unix.saturating_sub(now_unix);
    if remaining <= 0 {
        "Expired".to_string()
    } else if remaining < 60 {
        "<1m left".to_string()
    } else if remaining < 3600 {
        format!("{}m left", remaining / 60)
    } else if remaining < 86_400 {
        format!("{}h left", remaining / 3600)
    } else {
        format!("{}d left", remaining / 86_400)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkHealth {
    Unknown,
    Good,
    Fair,
    Poor,
}

/// Health from the latest stats tick: send bitrate against the target and frames dropped
/// since the previous tick. No ticks yet means no verdict.
pub fn link_health(
    send_kbps: f64,
    target_kbps: i32,
    drops_since_last: i64,
    ticks: u32,
) -> LinkHealth {
    if ticks == 0 || target_kbps <= 0 || !send_kbps.is_finite() {
        return LinkHealth::Unknown;
    }
    let ratio = send_kbps / f64::from(target_kbps);
    if ratio < 0.4 || drops_since_last > 30 {
        LinkHealth::Poor
    } else if ratio < 0.7 || drops_since_last > 0 {
        LinkHealth::Fair
    } else {
        LinkHealth::Good
    }
}

/// Bounded undo/redo of whole snapshots. `record` takes the state from before an edit.
pub struct UndoHistory<T> {
    undo: VecDeque<T>,
    redo: Vec<T>,
    cap: usize,
}

impl<T> UndoHistory<T> {
    pub fn new(cap: usize) -> Self {
        Self {
            undo: VecDeque::new(),
            redo: Vec::new(),
            cap: cap.max(1),
        }
    }

    pub(crate) fn snapshots_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.undo.iter_mut().chain(&mut self.redo)
    }

    pub(crate) fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    pub fn record(&mut self, before: T) {
        self.undo.push_back(before);
        while self.undo.len() > self.cap {
            self.undo.pop_front();
        }
        self.redo.clear();
    }

    pub fn undo(&mut self, current: T) -> Option<T> {
        let prev = self.undo.pop_back()?;
        self.redo.push(current);
        Some(prev)
    }

    pub fn redo(&mut self, current: T) -> Option<T> {
        let next = self.redo.pop()?;
        self.undo.push_back(current);
        while self.undo.len() > self.cap {
            self.undo.pop_front();
        }
        Some(next)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

pub fn encode_base64_bytes(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    if input.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
        let b2 = chunk.get(2).copied().unwrap_or(0) as usize;
        out.push(TABLE[b0 >> 2] as char);
        out.push(TABLE[((b0 & 0x03) << 4) | (b1 >> 4)] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((b1 & 0x0F) << 2) | (b2 >> 6)] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[b2 & 0x3F] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub const ROOM_TITLE_MAX_CHARS: usize = 32;

/// Live UI input clamping for Stream Title fields: converts newlines/tabs to spaces,
/// strips control characters, and clamps to `ROOM_TITLE_MAX_CHARS` Unicode `.chars()`
/// without eating an interactive trailing space while the user is typing words.
pub fn clamp_room_title_input(buf: &mut String) {
    let mut filtered = String::with_capacity(buf.len());
    let mut prev_space = false;
    let mut count = 0_usize;
    for ch in buf.chars() {
        if count >= ROOM_TITLE_MAX_CHARS {
            break;
        }
        if matches!(ch, '\r' | '\n' | '\t') || ch.is_whitespace() {
            if !prev_space && !filtered.is_empty() {
                filtered.push(' ');
                prev_space = true;
                count += 1;
            }
        } else if !ch.is_control() {
            filtered.push(ch);
            prev_space = false;
            count += 1;
        }
    }
    if *buf != filtered {
        *buf = filtered;
    }
}

pub fn decode_base64_bytes(input: &str) -> Option<Vec<u8>> {
    let clean = input
        .trim()
        .strip_prefix("data:image/png;base64,")
        .or_else(|| input.trim().strip_prefix("data:image/jpeg;base64,"))
        .unwrap_or_else(|| input.trim());
    if clean.is_empty() {
        return None;
    }

    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;

    for b in clean.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            break;
        }
        let val = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        buf = (buf << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Some(out)
}

pub fn parse_json_u64(v: &Value) -> u64 {
    if let Some(n) = v.as_u64() {
        return n;
    }
    if let Some(n) = v.as_i64()
        && n >= 0
    {
        return n as u64;
    }
    v.as_str()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

pub fn parse_json_i64(v: &Value) -> i64 {
    if let Some(n) = v.as_i64() {
        return n;
    }
    if let Some(n) = v.as_u64() {
        return i64::try_from(n).unwrap_or(i64::MAX);
    }
    if let Some(f) = v.as_f64()
        && f.is_finite()
    {
        return f.round() as i64;
    }
    v.as_str()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(0)
}

pub fn parse_json_id(v: &Value) -> String {
    v.as_str()
        .map(str::trim)
        .map(str::to_string)
        .or_else(|| v.as_i64().map(|n| n.to_string()))
        .or_else(|| v.as_u64().map(|n| n.to_string()))
        .unwrap_or_default()
}

pub fn parse_boost_cards(raw: &Value) -> Vec<BoostCard> {
    let Some(arr) = raw.get("cards").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let id = parse_json_id(&item["id"]);
        if id.is_empty() || !seen.insert(id.clone()) {
            continue;
        }
        let task_id = parse_json_id(&item["taskId"]);
        let raw_name = item["name"].as_str().unwrap_or("").trim();
        let name = if raw_name.is_empty() {
            "Boost Card".to_string()
        } else {
            raw_name.to_string()
        };
        let status = parse_json_i64(&item["status"]);
        let raw_expire = parse_json_i64(&item["expireTime"]);
        let expire_time = if raw_expire >= 1_000_000_000_000 {
            raw_expire / 1000
        } else {
            raw_expire.max(0)
        };
        let effective_duration_sec = parse_json_i64(&item["effectiveDurationSec"]).max(0);
        let card_source = parse_json_id(&item["cardSource"]);
        out.push(BoostCard {
            id,
            task_id,
            name,
            status,
            expire_time,
            effective_duration_sec,
            card_source,
        });
    }
    out
}

pub fn parse_game_tags(raw: &Value) -> Vec<GameTag> {
    let Some(arr) = raw.get("tags").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let id = item["id"]
            .as_str()
            .map(str::trim)
            .map(str::to_string)
            .or_else(|| item["id"].as_i64().map(|n| n.to_string()))
            .or_else(|| item["id"].as_u64().map(|n| n.to_string()))
            .unwrap_or_default();
        let name = item["name"].as_str().unwrap_or("").trim().to_string();
        if id.is_empty() || name.is_empty() || !seen.insert(id.clone()) {
            continue;
        }
        out.push(GameTag { id, name });
    }
    out
}

pub fn filter_game_tags<'a>(tags: &'a [GameTag], query: &str) -> Vec<&'a GameTag> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return tags.iter().collect();
    }
    let mut prefix = Vec::new();
    let mut contains = Vec::new();
    for tag in tags {
        let lower = tag.name.to_ascii_lowercase();
        if lower.starts_with(&q) {
            prefix.push(tag);
        } else if lower.contains(&q) {
            contains.push(tag);
        }
    }
    prefix.extend(contains);
    prefix
}

fn normalize_match_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last_space = true;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim().to_string()
}

fn contains_whole_phrase(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    let bytes = haystack.as_bytes();
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(needle) {
        let abs = start + pos;
        let end = abs + needle.len();
        let left_ok = abs == 0 || bytes[abs - 1] == b' ';
        let right_ok = end == bytes.len() || bytes[end] == b' ';
        if left_ok && right_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

fn levenshtein_distance(a: &str, b: &str) -> usize {
    let a_bytes = a.as_bytes();
    let b_bytes = b.as_bytes();
    if a_bytes.is_empty() {
        return b_bytes.len();
    }
    if b_bytes.is_empty() {
        return a_bytes.len();
    }
    let mut prev: Vec<usize> = (0..=b_bytes.len()).collect();
    let mut curr = vec![0usize; b_bytes.len() + 1];
    for (i, &ca) in a_bytes.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &cb) in b_bytes.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b_bytes.len()]
}

fn known_exe_tag_alias(exe_lower: &str) -> Option<&'static str> {
    match exe_lower {
        "javaw.exe" | "minecraft.windows.exe" | "minecraft.exe" => Some("minecraft"),
        "cs2.exe" => Some("counter strike 2"),
        "gta5.exe" => Some("grand theft auto v"),
        "r5apex.exe" => Some("apex legends"),
        "robloxplayerbeta.exe" => Some("roblox"),
        "tslgame.exe" => Some("pubg battlegrounds"),
        _ => None,
    }
}

pub fn match_game_tag<'a>(
    tags: &'a [GameTag],
    exe_name: &str,
    window_title: &str,
) -> Option<&'a GameTag> {
    if tags.is_empty() {
        return None;
    }
    let exe_base = normalize_exe_name(exe_name);
    let exe_lower = exe_base.to_ascii_lowercase();
    let exe_stem = exe_lower.strip_suffix(".exe").unwrap_or(&exe_lower);
    let exe_norm = normalize_match_text(exe_stem);
    let exe_compact = exe_norm.replace(' ', "");
    let title_norm = normalize_match_text(window_title);
    let title_compact = title_norm.replace(' ', "");
    let title_tokens: Vec<&str> = title_norm.split_whitespace().collect();
    let alias = known_exe_tag_alias(&exe_lower);

    let mut best: Option<(usize, &'a GameTag)> = None;
    for tag in tags {
        let tag_norm = normalize_match_text(&tag.name);
        if tag_norm.is_empty() {
            continue;
        }
        let tag_compact = tag_norm.replace(' ', "");
        let mut score = 0usize;

        if let Some(target_alias) = alias {
            if tag_norm == target_alias {
                score = score.max(1000);
            } else if tag_norm.starts_with(target_alias)
                && tag_norm.as_bytes().get(target_alias.len()) == Some(&b' ')
            {
                score = score.max(900);
            }
        }

        if !title_norm.is_empty() && title_norm == tag_norm {
            score = score.max(850);
        }
        if !exe_norm.is_empty() && exe_norm == tag_norm {
            score = score.max(820);
        }
        if tag_compact.len() >= 4 && !exe_compact.is_empty() && exe_compact == tag_compact {
            score = score.max(820);
        }
        if tag_norm.len() >= 3 && !title_norm.is_empty() {
            if title_norm.starts_with(&tag_norm)
                && title_norm
                    .as_bytes()
                    .get(tag_norm.len())
                    .is_none_or(|&b| b == b' ')
            {
                score = score.max(700 + tag_norm.len().min(50));
            } else if contains_whole_phrase(&title_norm, &tag_norm) {
                score = score.max(600 + tag_norm.len().min(50));
            }
        }
        if tag_compact.len() >= 4 && !exe_compact.is_empty() && exe_compact.contains(&tag_compact) {
            score = score.max(550 + tag_compact.len().min(50));
        }
        if title_norm.len() >= 4 && contains_whole_phrase(&tag_norm, &title_norm) {
            score = score.max(450 + title_norm.len().min(50));
        }

        if score == 0 && tag_compact.len() >= 5 {
            let tag_tokens: Vec<&str> = tag_norm.split_whitespace().collect();
            if !title_tokens.is_empty() && !tag_tokens.is_empty() {
                let matched_chars: usize = tag_tokens
                    .iter()
                    .filter(|tt| title_tokens.contains(tt))
                    .map(|tt| tt.len())
                    .sum();
                let total_chars: usize = tag_tokens.iter().map(|tt| tt.len()).sum();
                if total_chars > 0 && matched_chars >= 4 {
                    let ratio = (matched_chars as f32) / (total_chars as f32);
                    if ratio >= 0.70 {
                        score = score.max(300 + (ratio * 100.0) as usize);
                    }
                }
            }

            let candidates = [
                title_compact.as_str(),
                exe_compact.as_str(),
                title_tokens.first().copied().unwrap_or(""),
            ];
            for cand in candidates {
                if cand.len() < 5 {
                    continue;
                }
                let max_len = cand.len().max(tag_compact.len());
                if cand.len().abs_diff(tag_compact.len()) > 2 {
                    continue;
                }
                let dist = levenshtein_distance(cand, &tag_compact);
                let sim = 1.0 - (dist as f32) / (max_len as f32);
                if dist <= 2 && sim >= 0.80 {
                    score = score.max(250 + (sim * 100.0) as usize);
                }
            }
        }

        if score > 0 && best.is_none_or(|(best_score, _)| score > best_score) {
            best = Some((score, tag));
        }
    }
    best.map(|(_, tag)| tag)
}

pub fn build_create_room_params(title: &str, is_game_topic: bool, game_tag_id: &str) -> Value {
    let trimmed_tag = game_tag_id.trim();
    if is_game_topic {
        json!({
            "title": title,
            "isGameTopic": true,
            "hashtagId": GAMING_HASHTAG_ID,
            "gameTagId": if trimmed_tag.is_empty() { Value::Null } else { Value::String(trimmed_tag.to_string()) },
        })
    } else {
        json!({
            "title": title,
            "isGameTopic": false,
            "hashtagId": Value::Null,
            "gameTagId": Value::Null,
        })
    }
}

pub fn is_self_studio_window(title: &str, execute_name: &str) -> bool {
    let t = title.trim().to_ascii_lowercase();
    if t.contains("tiktok rust lite")
        || t.contains("tiktok studio lite")
        || t.contains("tiktok live studio lite")
    {
        return true;
    }
    let base = execute_name
        .trim()
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    base == "tiktok-rust-lite.exe"
        || base.starts_with("tiktok-rust-lite.")
        || base == "tiktok-studio-lite.exe"
        || base.starts_with("tiktok-studio-lite.")
        || base == "mediasdk_server.exe"
        || base == "tiktok live studio.exe"
}

/// Helper/engine windows only. The studio's own main window is a valid
/// Window Capture target (user request), so it must stay listed and
/// resolvable; only these helpers stay hidden.
pub fn is_self_studio_helper_window(execute_name: &str) -> bool {
    let base = execute_name
        .trim()
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    base == "mediasdk_server.exe" || base == "tiktok live studio.exe"
}

// Explorer folders and terminal titles can also contain "scrcpy". Only the
// renderer belongs to scrcpy.exe; SDL_app alone also matches unrelated games.
pub(crate) fn is_scrcpy_window(payload: &Value) -> bool {
    let exe = payload["executeName"]
        .as_str()
        .or_else(|| payload["exeName"].as_str())
        .unwrap_or("")
        .trim_matches('"')
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("");
    let class = payload["className"].as_str().unwrap_or("");
    (exe.eq_ignore_ascii_case("scrcpy.exe") || exe.eq_ignore_ascii_case("scrcpy"))
        && (class.is_empty()
            || class
                .get(..3)
                .is_some_and(|s| s.eq_ignore_ascii_case("SDL")))
}

pub(crate) fn window_capture_label(payload: &Value, exe: &str, title: &str) -> String {
    if is_scrcpy_window(payload) {
        format!("Phone screen [scrcpy.exe] {title}")
    } else if exe.is_empty() {
        title.to_string()
    } else {
        format!("[{exe}] {title}")
    }
}

pub fn parse_hardware_catalog(raw: &Value) -> HardwareCatalog {
    let mut cat = HardwareCatalog {
        bonjour_installed: raw.get("bonjourInstalled").and_then(Value::as_bool),
        default_mic_id: raw
            .get("defaultMicId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string(),
        default_speaker_id: raw
            .get("defaultSpeakerId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string(),
        ..Default::default()
    };

    if let Some(monitors) = raw.get("monitors").and_then(Value::as_array) {
        for (i, m) in monitors.iter().enumerate() {
            // SDK monitor rects carry width/height, but some payloads use
            // Win32-style left/top/right/bottom. Falling back to a guessed
            // 1920x1080 makes the first fit use the wrong aspect, so the
            // capture looks zoomed/stretched inside its resize box until
            // the live size syncs.
            let rect = &m["rect"];
            let w = rect["width"].as_f64().unwrap_or_else(|| {
                rect["right"].as_f64().unwrap_or(1920.0) - rect["left"].as_f64().unwrap_or(0.0)
            }) as f32;
            let h = rect["height"].as_f64().unwrap_or_else(|| {
                rect["bottom"].as_f64().unwrap_or(1080.0) - rect["top"].as_f64().unwrap_or(0.0)
            }) as f32;
            let key = m["did"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map_or_else(|| format!("monitor_{i}"), str::to_string);
            cat.monitors.push(SourceCandidate {
                kind: LayerKind::Monitor,
                key,
                label: format!("Display {} ({}x{})", i + 1, w as i32, h as i32),
                source_width: w.max(64.0),
                source_height: h.max(64.0),
                payload: m.clone(),
            });
        }
    }

    if let Some(games) = raw.get("games").and_then(Value::as_array) {
        for (i, g) in games.iter().enumerate() {
            let exe = g["executeName"].as_str().unwrap_or("");
            let title = g["titleName"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| (!exe.trim().is_empty()).then_some(exe))
                .unwrap_or("Game")
                .trim();
            if is_self_studio_window(title, exe) {
                continue;
            }
            let w = g["windowSize"]["x"].as_f64().unwrap_or(1920.0) as f32;
            let h = g["windowSize"]["y"].as_f64().unwrap_or(1080.0) as f32;
            let hwnd = g["hwnd"]
                .as_str()
                .map(str::to_string)
                .or_else(|| g["hwnd"].as_u64().map(|n| n.to_string()))
                .unwrap_or_else(|| format!("game_{i}"));
            let exe_short = exe.rsplit(['\\', '/']).next().unwrap_or(exe).trim();
            let game_label = if exe_short.is_empty() || title.eq_ignore_ascii_case(exe_short) {
                title.to_string()
            } else {
                format!("[{exe_short}] {title}")
            };
            cat.games.push(SourceCandidate {
                kind: LayerKind::Game,
                key: format!("game_{hwnd}"),
                label: game_label,
                source_width: if w > 32.0 { w } else { 1920.0 },
                source_height: if h > 32.0 { h } else { 1080.0 },
                payload: g.clone(),
            });
        }
    }

    if let Some(windows) = raw.get("windows").and_then(Value::as_array) {
        for (i, wobj) in windows.iter().enumerate() {
            let title = wobj["titleName"].as_str().unwrap_or("").trim();
            let exe = wobj["executeName"].as_str().unwrap_or("");
            if title.is_empty() || is_self_studio_helper_window(exe) {
                continue;
            }
            let w = wobj["windowSize"]["x"].as_f64().unwrap_or(1280.0) as f32;
            let h = wobj["windowSize"]["y"].as_f64().unwrap_or(720.0) as f32;
            let hwnd = wobj["hwnd"]
                .as_str()
                .map(str::to_string)
                .or_else(|| wobj["hwnd"].as_u64().map(|n| n.to_string()))
                .unwrap_or_else(|| format!("win_{i}"));
            let exe_short = exe.rsplit(['\\', '/']).next().unwrap_or(exe).trim();
            let label = window_capture_label(wobj, exe_short, title);
            cat.windows.push(SourceCandidate {
                kind: LayerKind::Window,
                key: format!("win_{hwnd}"),
                label,
                source_width: if w > 32.0 { w } else { 1280.0 },
                source_height: if h > 32.0 { h } else { 720.0 },
                payload: wobj.clone(),
            });
        }
    }

    if let Some(cameras) = raw.get("cameras").and_then(Value::as_array) {
        for (i, cam) in cameras.iter().enumerate() {
            let name = cam["name"].as_str().unwrap_or("Camera").trim();
            let id = cam["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map_or_else(|| format!("cam_{i}"), str::to_string);
            cat.cameras.push(SourceCandidate {
                kind: LayerKind::Camera,
                key: format!("cam_{id}"),
                label: name.to_string(),
                source_width: 1280.0,
                source_height: 720.0,
                payload: cam.clone(),
            });
        }
    }

    if let Some(mics) = raw.get("microphones").and_then(Value::as_array) {
        for (i, m) in mics.iter().enumerate() {
            let name = m["name"].as_str().unwrap_or("Microphone").trim();
            let id = m["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map_or_else(|| format!("mic_{i}"), str::to_string);
            if id == DEFAULT_AUDIO_DEVICE_ID {
                continue;
            }
            cat.mics.push(AudioCandidate {
                kind: AudioChannelKind::Mic,
                id,
                label: name.to_string(),
                payload: m.clone(),
            });
        }
    }
    if !cat.mics.is_empty() || !cat.default_mic_id.is_empty() {
        cat.mics.insert(
            0,
            AudioCandidate {
                kind: AudioChannelKind::Mic,
                id: DEFAULT_AUDIO_DEVICE_ID.to_string(),
                label: "Default".to_string(),
                payload: default_audio_device_payload("Default"),
            },
        );
    }

    if let Some(speakers) = raw.get("speakers").and_then(Value::as_array) {
        for (i, s) in speakers.iter().enumerate() {
            let name = s["name"].as_str().unwrap_or("Speakers").trim();
            let id = s["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map_or_else(|| format!("spk_{i}"), str::to_string);
            if id == DEFAULT_AUDIO_DEVICE_ID {
                continue;
            }
            cat.speakers.push(AudioCandidate {
                kind: AudioChannelKind::Speaker,
                id,
                label: name.to_string(),
                payload: s.clone(),
            });
        }
    }
    if !cat.speakers.is_empty() || !cat.default_speaker_id.is_empty() {
        cat.speakers.insert(
            0,
            AudioCandidate {
                kind: AudioChannelKind::Speaker,
                id: DEFAULT_AUDIO_DEVICE_ID.to_string(),
                label: "Default".to_string(),
                payload: default_audio_device_payload("Default"),
            },
        );
    }

    if let Some(apps) = raw.get("appAudios").and_then(Value::as_array) {
        for (i, a) in apps.iter().enumerate() {
            let exe_name = normalize_exe_name(
                a["exeName"]
                    .as_str()
                    .or_else(|| a["exe"].as_str())
                    .unwrap_or(""),
            );
            let title = a["windowTitle"]
                .as_str()
                .or_else(|| a["name"].as_str())
                .unwrap_or("")
                .trim();
            let display = if !title.is_empty() {
                title
            } else if !exe_name.is_empty() {
                exe_name.as_str()
            } else {
                continue;
            };
            let label = if !exe_name.is_empty()
                && !display
                    .to_ascii_lowercase()
                    .contains(&exe_name.to_ascii_lowercase())
            {
                format!("{display} ({exe_name})")
            } else {
                display.to_string()
            };
            let pid = parse_json_u64(&a["pid"]);
            let id = a["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| (pid > 0).then(|| pid.to_string()))
                .or_else(|| {
                    (!exe_name.is_empty()).then(|| format!("app:{}", exe_name.to_ascii_lowercase()))
                })
                .unwrap_or_else(|| format!("app_aud_{i}"));
            cat.app_audios.push(AudioCandidate {
                kind: AudioChannelKind::App,
                id,
                label,
                payload: a.clone(),
            });
        }
    }

    cat.app_audio_supported = raw
        .get("appAudioSupported")
        .and_then(Value::as_bool)
        .unwrap_or(!cat.app_audios.is_empty());

    if let Some(encs) = raw.get("videoEncoders").and_then(Value::as_array) {
        for e in encs {
            let name = e["name"].as_str().unwrap_or("").trim();
            let codec = e["codec"].as_str().unwrap_or("h264").trim();
            let hw = e["hardware"].as_bool().unwrap_or(false);
            if !name.is_empty() && cat.video_encoder(name).is_none() {
                cat.encoders.push(EncoderCandidate {
                    label: format!(
                        "{} ({}, {})",
                        name,
                        codec.to_uppercase(),
                        if hw { "Hardware" } else { "Software" }
                    ),
                    name: name.to_string(),
                });
            }
        }
    }

    cat
}

#[cfg(test)]
mod encoder_tests {
    use super::*;

    #[test]
    fn same_codec_encoders_have_distinct_saved_selections() {
        let catalog = parse_hardware_catalog(&json!({
            "videoEncoders": [
                {"name": "H264_NVENC_EX", "codec": "h264", "hardware": true},
                {"name": "ByteVC0", "codec": "h264", "hardware": false},
                {"name": " H264_NVENC_EX ", "codec": "h264", "hardware": true}
            ]
        }));
        let mut profile = ObsProfile::default();
        // The old codec-family preference is automatic, not either plugin.
        assert!(catalog.video_encoder("h264").is_none());
        assert_eq!(catalog.encoders.len(), 2);
        for name in ["H264_NVENC_EX", "ByteVC0"] {
            profile.video_codec_name = catalog.video_encoder(name).unwrap().name.clone();
            let saved = serde_json::to_value(&profile).unwrap();
            let loaded: ObsProfile = serde_json::from_value(saved).unwrap();
            let selected = catalog.video_encoder(&loaded.video_codec_name).unwrap();
            assert_eq!(selected.name, name);
            assert!(selected.label.contains(name));
        }
    }
}

#[test]
fn orientation_lock_blocks_only_landscape_portrait_flips() {
    let mut profile = ObsProfile::default();
    profile.resize_canvas(1920, 1080);
    assert!(profile.lock_orientation);
    assert!(profile.allows_canvas_size(1280, 720));
    assert!(!profile.allows_canvas_size(1080, 1920));
    profile.lock_orientation = false;
    assert!(profile.allows_canvas_size(1080, 1920));
}

#[cfg(test)]
mod tests {
    use super::*;


    #[test]
    fn mode_adem_slows_local_preview_only() {
        let base = RuntimePowerInput {
            portrait: true,
            minimized: false,
            focused: true,
            preview_enabled: true,
            has_visible_layers: true,
            has_audio_channels: true,
            is_live: false,
            is_recording: false,
            eco_mode: false,
            mode_adem: true,
            busy_or_polling: false,
            fullscreen_game_foreground: false,
            under_load: false,
            low_power_preview: false,
            live_feed_popped_out: false,
            interacting: false,
        };
        // Offline idle: preview 4 FPS, kecil, meter pelan.
        let idle = compute_runtime_cadence(base);
        assert_eq!(idle.preview_interval_ms, Some(250));
        assert_eq!(idle.max_preview_dim, 640);
        assert_eq!(idle.peaks_interval_ms, Some(500));
        assert!(!idle.drop_preview_buffers);
        // Live: preview lokal 10 FPS saja; cadence tidak membawa
        // field encoder/canvas, output tidak bisa ikut turun dari sini.
        let live = compute_runtime_cadence(RuntimePowerInput { is_live: true, ..base });
        assert_eq!(live.preview_interval_ms, Some(100));
        assert_eq!(live.max_preview_dim, 640);
        // Mati: kembali ke cadence lama.
        let off = compute_runtime_cadence(RuntimePowerInput { mode_adem: false, ..base });
        assert_eq!(off.preview_interval_ms, Some(67));
        // Default profile nyala.
        assert!(ObsProfile::default().mode_adem);
    }

    #[test]
    fn offline_unfocused_preview_never_drops_buffers_when_eco_mode_is_off() {
        let base = RuntimePowerInput {
            portrait: false,
            minimized: false,
            focused: false,
            preview_enabled: true,
            has_visible_layers: true,
            has_audio_channels: true,
            is_live: false,
            is_recording: false,
            eco_mode: false,
            mode_adem: false,
            busy_or_polling: false,
            fullscreen_game_foreground: false,
            under_load: false,
            low_power_preview: false,
            live_feed_popped_out: false,
            interacting: false,
        };

        // Tab-switch / Win+Shift+S / second monitor with Eco mode OFF: keeps preview buffers alive.
        let tab_switch = compute_runtime_cadence(base);
        assert!(!tab_switch.drop_preview_buffers);
        assert!(!tab_switch.preview_paused_by_eco);
        assert!(tab_switch.preview_interval_ms.is_some());
        assert!(tab_switch.allow_mediasdk_snapshot);

        // Fullscreen game in foreground offline with Eco mode OFF: throttles to 500ms without dropping buffers.
        let fullscreen_no_eco = compute_runtime_cadence(RuntimePowerInput {
            fullscreen_game_foreground: true,
            ..base
        });
        assert!(!fullscreen_no_eco.drop_preview_buffers);
        assert!(!fullscreen_no_eco.preview_paused_by_eco);
        assert_eq!(fullscreen_no_eco.preview_interval_ms, Some(500));
        assert_eq!(fullscreen_no_eco.repaint_interval_ms, Some(500));
        assert!(fullscreen_no_eco.allow_mediasdk_snapshot);

        // Even with zero visible layers and Eco mode OFF, buffers are not marked dropped/paused.
        let empty_scene_no_eco = compute_runtime_cadence(RuntimePowerInput {
            fullscreen_game_foreground: true,
            has_visible_layers: false,
            ..base
        });
        assert!(!empty_scene_no_eco.drop_preview_buffers);
        assert!(!empty_scene_no_eco.preview_paused_by_eco);
        assert_eq!(empty_scene_no_eco.preview_interval_ms, None);

        // Fullscreen game in foreground offline with Eco mode ON: pauses preview and drops buffers.
        let fullscreen_eco = compute_runtime_cadence(RuntimePowerInput {
            fullscreen_game_foreground: true,
            eco_mode: true,
            mode_adem: false,
            ..base
        });
        assert!(fullscreen_eco.drop_preview_buffers);
        assert!(fullscreen_eco.preview_paused_by_eco);
        assert_eq!(fullscreen_eco.preview_interval_ms, None);
        assert!(!fullscreen_eco.allow_mediasdk_snapshot);
    }

    #[test]
    fn visible_capture_limits_only_the_editor_preview_budget() {
        let input = RuntimePowerInput {
            portrait: false,
            minimized: false,
            focused: true,
            preview_enabled: true,
            has_visible_layers: true,
            has_audio_channels: false,
            is_live: false,
            is_recording: false,
            eco_mode: false,
            mode_adem: false,
            busy_or_polling: false,
            fullscreen_game_foreground: false,
            under_load: false,
            low_power_preview: false,
            live_feed_popped_out: false,
            interacting: true, // editing cadence; idle matches it (smooth idle)
        };
        let mut cadence = compute_runtime_cadence(input);
        limit_capture_preview_load(&mut cadence, true, false);
        assert_eq!(cadence.preview_interval_ms, Some(67));
        assert_eq!(cadence.max_preview_dim, 854);
        assert!(cadence.fast_preview_scale);

        let mut cadence = compute_runtime_cadence(input);
        limit_capture_preview_load(&mut cadence, true, true);
        assert_eq!(cadence.preview_interval_ms, Some(125));
        assert_eq!(cadence.max_preview_dim, 640);

        // Shared budget: more capture overlays step the preview down.
        for (count, interval, dim) in [(2, 100, 720), (4, 125, 640), (6, 167, 540), (9, 167, 540)] {
            let mut cadence = compute_runtime_cadence(input);
            limit_capture_preview_load_counted(&mut cadence, count, false);
            assert_eq!(cadence.preview_interval_ms, Some(interval), "count {count}");
            assert_eq!(cadence.max_preview_dim, dim, "count {count}");
        }

        let mut cadence = compute_runtime_cadence(input);
        limit_capture_preview_load(&mut cadence, false, false);
        assert_eq!(cadence.preview_interval_ms, Some(67));
        assert_eq!(cadence.max_preview_dim, 1280);

        // Idle offline (not interacting) stays smooth: same tiers as
        // editing, never a stutter tick. Lightness comes from the
        // capture path, not from dropping idle frames/resolution.
        let idle = RuntimePowerInput {
            interacting: false,
            ..input
        };
        for (count, interval, dim) in [(1, 67, 854), (6, 167, 540)] {
            let mut cadence = compute_runtime_cadence(idle);
            assert!(cadence.idle_offline);
            limit_capture_preview_load_counted(&mut cadence, count, false);
            assert_eq!(cadence.preview_interval_ms, Some(interval), "count {count}");
            assert_eq!(cadence.repaint_interval_ms, Some(interval), "count {count}");
            assert_eq!(cadence.max_preview_dim, dim, "count {count}");
        }
        // Idle without capture is the same smooth 15 FPS editing tick.
        let mut cadence = compute_runtime_cadence(idle);
        limit_capture_preview_load_counted(&mut cadence, 0, false);
        assert_eq!(cadence.preview_interval_ms, Some(67));
        assert_eq!(cadence.max_preview_dim, 1280);
    }

    #[test]
    fn capture_preview_limit_does_not_restart_a_paused_preview() {
        let mut cadence = RuntimeCadence {
            preview_interval_ms: None,
            peaks_interval_ms: None,
            repaint_interval_ms: None,
            drop_preview_buffers: true,
            preview_paused_by_eco: true,
            allow_mediasdk_snapshot: false,
            fast_preview_scale: true,
            max_preview_dim: 0,
            idle_offline: false,
        };
        limit_capture_preview_load(&mut cadence, true, true);
        assert_eq!(cadence.preview_interval_ms, None);
        assert_eq!(cadence.max_preview_dim, 0);
    }
}
