use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioChannelKind {
    Mic,
    Speaker,
    App,
}

impl AudioChannelKind {
    pub fn bridge_key(self) -> &'static str {
        match self {
            Self::Mic => "mic",
            Self::Speaker => "speaker",
            Self::App => "app",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Mic => "Microphone",
            Self::Speaker => "Desktop Audio",
            Self::App => "App Audio",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AppAudioTarget {
    #[serde(default)]
    pub pid: u64,
    #[serde(default, rename = "exeName")]
    pub exe_name: String,
    #[serde(default, rename = "windowTitle")]
    pub window_title: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AudioMixerLayout {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioFilterKind {
    NoiseSuppression,
    Gain,
    NoiseGate,
    Compressor,
    Limiter,
    Equalizer,
    AutoGain,
    EchoCancellation,
}

impl AudioFilterKind {
    pub const ALL: [Self; 8] = [
        Self::NoiseSuppression,
        Self::Gain,
        Self::NoiseGate,
        Self::Compressor,
        Self::Limiter,
        Self::Equalizer,
        Self::AutoGain,
        Self::EchoCancellation,
    ];

    pub fn bridge_key(self) -> &'static str {
        match self {
            Self::NoiseSuppression => "noise_suppression",
            Self::Gain => "gain",
            Self::NoiseGate => "noise_gate",
            Self::Compressor => "compressor",
            Self::Limiter => "limiter",
            Self::Equalizer => "equalizer",
            Self::AutoGain => "auto_gain",
            Self::EchoCancellation => "echo_cancellation",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::NoiseSuppression => "Noise Suppression",
            Self::Gain => "Gain",
            Self::NoiseGate => "Noise Gate",
            Self::Compressor => "Compressor",
            Self::Limiter => "Limiter",
            Self::Equalizer => "3-Band Equalizer",
            Self::AutoGain => "Auto Gain (AGC)",
            Self::EchoCancellation => "Echo Cancellation (AEC)",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::NoiseSuppression => "Suppresses background fan, room hum, and keyboard noise.",
            Self::Gain => "Increases or decreases channel volume (-30 dB to +30 dB).",
            Self::NoiseGate => "Mutes background noise when level drops below Close Threshold.",
            Self::Compressor => "Reduces loud dynamic peaks for consistent broadcast speech.",
            Self::Limiter => "Caps sudden peaks at Threshold ceiling to prevent digital clipping.",
            Self::Equalizer => {
                "Shapes tone across Low (100 Hz), Mid (1000 Hz), and High (8000 Hz) bands."
            }
            Self::AutoGain => "Automatically normalizes microphone level via Lyrax DSP.",
            Self::EchoCancellation => {
                "Removes speaker acoustic echo picked up by open microphones."
            }
        }
    }

    pub fn supports_channel_kind(self, channel_kind: AudioChannelKind) -> bool {
        match self {
            Self::AutoGain | Self::EchoCancellation => channel_kind == AudioChannelKind::Mic,
            _ => true,
        }
    }

    pub fn default_params(self) -> AudioFilterConfig {
        AudioFilterConfig::new(String::new(), self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum NoiseSuppressionMethod {
    #[default]
    Auto,
    Ai,
    Speex,
}

impl NoiseSuppressionMethod {
    pub fn bridge_key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Ai => "ai",
            Self::Speex => "speex",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (AI on Mic, Speex on Desktop/App)",
            Self::Ai => "AI Neural (Lyrax Deep Denoise)",
            Self::Speex => "Speex (Low CPU Stationary)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AudioDspMode {
    #[default]
    On,
    Auto,
}

impl AudioDspMode {
    pub fn bridge_key(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Auto => "auto",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::On => "On",
            Self::Auto => "Auto",
        }
    }
}

fn default_ns_suppress_db() -> i32 {
    -30
}
fn default_gate_close_db() -> f32 {
    -32.0
}
fn default_gate_open_db() -> f32 {
    -26.0
}
fn default_gate_attenuation_db() -> f32 {
    -75.0
}
fn default_gate_hold_ms() -> f32 {
    200.0
}
fn default_comp_threshold_db() -> f32 {
    -18.0
}
fn default_comp_ratio() -> f32 {
    4.0
}
fn default_comp_knee_db() -> f32 {
    6.0
}
fn default_audio_attack_ms() -> f32 {
    6.0
}
fn default_audio_release_ms() -> f32 {
    60.0
}

pub fn next_audio_filter_id() -> String {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("aflt_{ts}_{n}")
}

pub fn next_unique_audio_filter_name(
    existing: &[AudioFilterConfig],
    kind: AudioFilterKind,
) -> String {
    let base = kind.label();
    if !existing.iter().any(|f| f.name.eq_ignore_ascii_case(base)) {
        return base.to_string();
    }
    let mut suffix = 2_u32;
    loop {
        let candidate = format!("{base} {suffix}");
        if !existing
            .iter()
            .any(|f| f.name.eq_ignore_ascii_case(&candidate))
        {
            return candidate;
        }
        suffix = suffix.saturating_add(1);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioFilterConfig {
    pub id: String,
    pub name: String,
    pub kind: AudioFilterKind,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub ns_method: NoiseSuppressionMethod,
    #[serde(default = "default_ns_suppress_db")]
    pub suppress_db: i32,
    #[serde(default)]
    pub ns_auto_level: bool,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default = "default_gate_close_db")]
    pub close_threshold_db: f32,
    #[serde(default = "default_gate_open_db")]
    pub open_threshold_db: f32,
    #[serde(default = "default_gate_attenuation_db")]
    pub attenuation_db: f32,
    #[serde(default = "default_gate_hold_ms")]
    pub hold_ms: f32,
    #[serde(default = "default_comp_threshold_db")]
    pub threshold_db: f32,
    #[serde(default = "default_comp_ratio")]
    pub ratio: f32,
    #[serde(default = "default_comp_knee_db")]
    pub knee_db: f32,
    #[serde(default = "default_audio_attack_ms")]
    pub attack_ms: f32,
    #[serde(default = "default_audio_release_ms")]
    pub release_ms: f32,
    #[serde(default)]
    pub output_gain_db: f32,
    #[serde(default)]
    pub auto_makeup_gain: bool,
    #[serde(default)]
    pub input_gain_db: f32,
    #[serde(default)]
    pub low_gain_db: f32,
    #[serde(default)]
    pub mid_gain_db: f32,
    #[serde(default)]
    pub high_gain_db: f32,
    #[serde(default)]
    pub dsp_mode: AudioDspMode,
}

impl AudioFilterConfig {
    pub fn new(id: String, kind: AudioFilterKind) -> Self {
        Self::with_name(id, kind.label().into(), kind)
    }

    pub fn with_name(id: String, name: String, kind: AudioFilterKind) -> Self {
        let (threshold_db, attack_ms, release_ms) = match kind {
            AudioFilterKind::NoiseGate => (-26.0, 25.0, 150.0),
            AudioFilterKind::Limiter => (-6.0, 6.0, 60.0),
            _ => (-18.0, 6.0, 60.0),
        };
        Self {
            id,
            name,
            kind,
            enabled: true,
            ns_method: NoiseSuppressionMethod::Auto,
            suppress_db: -30,
            ns_auto_level: false,
            gain_db: 0.0,
            close_threshold_db: -32.0,
            open_threshold_db: -26.0,
            attenuation_db: -75.0,
            hold_ms: 200.0,
            threshold_db,
            ratio: 4.0,
            knee_db: 6.0,
            attack_ms,
            release_ms,
            output_gain_db: 0.0,
            auto_makeup_gain: false,
            input_gain_db: 0.0,
            low_gain_db: 0.0,
            mid_gain_db: 0.0,
            high_gain_db: 0.0,
            dsp_mode: AudioDspMode::On,
        }
    }

    pub fn from_legacy_ans(id: String, ans_option: i32) -> Self {
        let mut flt = Self::new(id, AudioFilterKind::NoiseSuppression);
        match ans_option {
            1 => {
                flt.suppress_db = -15;
                flt.ns_auto_level = false;
            }
            3 => {
                flt.suppress_db = -45;
                flt.ns_auto_level = false;
            }
            5 => {
                flt.suppress_db = -30;
                flt.ns_auto_level = true;
            }
            _ => {
                flt.suppress_db = -30;
                flt.ns_auto_level = false;
            }
        }
        flt
    }

    pub fn reset_params(&mut self) {
        let mut defaults = self.kind.default_params();
        defaults.id = self.id.clone();
        defaults.name = self.name.clone();
        defaults.enabled = self.enabled;
        *self = defaults;
    }

    pub fn to_lyrax_ans_option(&self) -> i32 {
        if self.kind != AudioFilterKind::NoiseSuppression
            || !self.enabled
            || self.ns_method == NoiseSuppressionMethod::Speex
        {
            return 0;
        }
        if self.ns_auto_level {
            return 5;
        }
        let db = self.suppress_db.clamp(-60, -1);
        if db >= -20 {
            1
        } else if db >= -37 {
            2
        } else {
            3
        }
    }

    pub fn to_bridge_json(&self) -> Value {
        let kind_key = self.kind.bridge_key();
        match self.kind {
            AudioFilterKind::NoiseSuppression => {
                let mut out = json!({
                    "id": self.id,
                    "name": self.name,
                    "kind": kind_key,
                    "enabled": self.enabled,
                    "method": self.ns_method.bridge_key(),
                    "suppressDb": self.suppress_db.clamp(-60, -1),
                });
                if self.ns_auto_level
                    && let Some(obj) = out.as_object_mut()
                {
                    obj.insert("preset".into(), Value::String("auto".into()));
                }
                out
            }
            AudioFilterKind::Gain => json!({
                "id": self.id,
                "name": self.name,
                "kind": kind_key,
                "enabled": self.enabled,
                "gainDb": self.gain_db.clamp(-30.0, 30.0),
            }),
            AudioFilterKind::NoiseGate => {
                let open_db = self.open_threshold_db.clamp(-70.0, 0.0);
                let close_db = self.close_threshold_db.clamp(-70.0, open_db);
                json!({
                    "id": self.id,
                    "name": self.name,
                    "kind": kind_key,
                    "enabled": self.enabled,
                    "closeThresholdDb": close_db,
                    "openThresholdDb": open_db,
                    "attackMs": self.attack_ms.clamp(1.0, 150.0),
                    "holdMs": self.hold_ms.clamp(1.0, 1500.0),
                    "releaseMs": self.release_ms.clamp(1.0, 3000.0),
                    "attenuationDb": self.attenuation_db.clamp(-75.0, 0.0),
                })
            }
            AudioFilterKind::Compressor => json!({
                "id": self.id,
                "name": self.name,
                "kind": kind_key,
                "enabled": self.enabled,
                "ratio": self.ratio.clamp(1.0, 32.0),
                "thresholdDb": self.threshold_db.clamp(-60.0, 0.0),
                "kneeDb": self.knee_db.clamp(0.0, 24.0),
                "attackMs": self.attack_ms.clamp(0.1, 250.0),
                "releaseMs": self.release_ms.clamp(1.0, 1000.0),
                "outputGainDb": self.output_gain_db.clamp(-32.0, 32.0),
                "autoMakeupGain": self.auto_makeup_gain,
            }),
            AudioFilterKind::Limiter => json!({
                "id": self.id,
                "name": self.name,
                "kind": kind_key,
                "enabled": self.enabled,
                "thresholdDb": self.threshold_db.clamp(-24.0, 0.0),
                "inputGainDb": self.input_gain_db.clamp(0.0, 24.0),
                "releaseMs": self.release_ms.clamp(1.0, 1000.0),
            }),
            AudioFilterKind::Equalizer => json!({
                "id": self.id,
                "name": self.name,
                "kind": kind_key,
                "enabled": self.enabled,
                "lowGainDb": self.low_gain_db.clamp(-20.0, 20.0),
                "midGainDb": self.mid_gain_db.clamp(-20.0, 20.0),
                "highGainDb": self.high_gain_db.clamp(-20.0, 20.0),
            }),
            AudioFilterKind::AutoGain | AudioFilterKind::EchoCancellation => json!({
                "id": self.id,
                "name": self.name,
                "kind": kind_key,
                "enabled": self.enabled,
                "mode": self.dsp_mode.bridge_key(),
            }),
        }
    }
}

fn synthesize_legacy_audio_filters(
    ans_option: i32,
    agc_option: i32,
    aec_option: i32,
) -> Vec<AudioFilterConfig> {
    let mut out = Vec::new();
    if ans_option != 0 {
        out.push(AudioFilterConfig::from_legacy_ans(
            next_audio_filter_id(),
            ans_option,
        ));
    }
    if agc_option != 1 {
        let mut agc = AudioFilterConfig::new(next_audio_filter_id(), AudioFilterKind::AutoGain);
        agc.dsp_mode = if agc_option == 0 {
            AudioDspMode::Auto
        } else {
            AudioDspMode::On
        };
        out.push(agc);
    }
    if aec_option != 0 {
        let mut aec =
            AudioFilterConfig::new(next_audio_filter_id(), AudioFilterKind::EchoCancellation);
        aec.dsp_mode = if aec_option == 2 {
            AudioDspMode::Auto
        } else {
            AudioDspMode::On
        };
        out.push(aec);
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct AudioFilterClipboard {
    pub filters: Vec<AudioFilterConfig>,
    pub ans_option: i32,
    pub agc_option: i32,
    pub aec_option: i32,
    pub mono: bool,
    pub sync_offset_ms: u32,
    pub balance: f32,
    pub monitor_type: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObsAudioChannel {
    pub id: String,
    pub name: String,
    pub kind: AudioChannelKind,
    pub device_id: String,
    pub device_payload: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<AppAudioTarget>,
    pub volume: f32, // 0.0 .. 2.0 (1.0 = 0.0 dB / 100%)
    pub muted: bool,
    pub sync_offset_ms: u32,
    pub mono: bool,
    pub ans_option: i32, // 0=Off, 1=Low, 2=Med, 3=High, 5=Auto
    pub agc_option: i32, // 0=Auto, 1=Off, 2=On
    #[serde(default)]
    pub aec_option: i32, // 0=Off, 1=On, 2=Auto
    #[serde(default)]
    pub filters: Vec<AudioFilterConfig>,
    #[serde(default)]
    pub filters_migrated: bool,
    #[serde(default)]
    pub balance: f32, // -1.0 (Left) .. 0.0 (Center) .. +1.0 (Right)
    #[serde(default = "default_audio_monitor_type")]
    pub monitor_type: i32, // 1=Monitor Off (Stream Only), 2=Monitor Only, 3=Monitor and Output
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub hidden: bool,
}

impl Default for ObsAudioChannel {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            kind: AudioChannelKind::Mic,
            device_id: DEFAULT_AUDIO_DEVICE_ID.into(),
            device_payload: default_audio_device_payload("Default"),
            target: None,
            volume: 1.0,
            muted: false,
            sync_offset_ms: 0,
            mono: false,
            ans_option: 0,
            agc_option: 1,
            aec_option: 0,
            filters: Vec::new(),
            filters_migrated: false,
            balance: 0.0,
            monitor_type: 1,
            locked: false,
            hidden: false,
        }
    }
}

impl ObsAudioChannel {
    pub fn ensure_audio_filters_migrated(&mut self) -> bool {
        if self.filters_migrated {
            return false;
        }
        if self.filters.is_empty() {
            self.filters =
                synthesize_legacy_audio_filters(self.ans_option, self.agc_option, self.aec_option);
        }
        self.filters_migrated = true;
        self.sync_legacy_dsp_fields_from_filters();
        true
    }

    pub fn sync_legacy_dsp_fields_from_filters(&mut self) {
        self.ans_option = self
            .filters
            .iter()
            .find(|f| {
                f.kind == AudioFilterKind::NoiseSuppression
                    && f.enabled
                    && f.ns_method != NoiseSuppressionMethod::Speex
            })
            .map_or(0, AudioFilterConfig::to_lyrax_ans_option);

        let mut agc = 1;
        let mut aec = 0;
        for f in &self.filters {
            if !f.enabled {
                continue;
            }
            match f.kind {
                AudioFilterKind::AutoGain => {
                    agc = match f.dsp_mode {
                        AudioDspMode::Auto => 0,
                        AudioDspMode::On => 2,
                    };
                }
                AudioFilterKind::EchoCancellation => {
                    aec = match f.dsp_mode {
                        AudioDspMode::Auto => 2,
                        AudioDspMode::On => 1,
                    };
                }
                _ => {}
            }
        }
        self.agc_option = agc;
        self.aec_option = aec;
    }

    pub fn set_quick_ans_option(&mut self, ans_option: i32) {
        self.ensure_audio_filters_migrated();
        if ans_option == 0 {
            for flt in &mut self.filters {
                if flt.kind == AudioFilterKind::NoiseSuppression {
                    flt.enabled = false;
                }
            }
        } else {
            let target_idx = self
                .filters
                .iter()
                .position(|f| {
                    f.kind == AudioFilterKind::NoiseSuppression
                        && f.ns_method != NoiseSuppressionMethod::Speex
                })
                .or_else(|| {
                    self.filters
                        .iter()
                        .position(|f| f.kind == AudioFilterKind::NoiseSuppression)
                });
            if let Some(idx) = target_idx {
                let existing = &mut self.filters[idx];
                existing.enabled = true;
                if existing.ns_method == NoiseSuppressionMethod::Speex {
                    existing.ns_method = NoiseSuppressionMethod::Auto;
                }
                let mapped = AudioFilterConfig::from_legacy_ans(String::new(), ans_option);
                existing.suppress_db = mapped.suppress_db;
                existing.ns_auto_level = mapped.ns_auto_level;
            } else {
                self.filters.insert(
                    0,
                    AudioFilterConfig::from_legacy_ans(next_audio_filter_id(), ans_option),
                );
            }
        }
        self.sync_legacy_dsp_fields_from_filters();
    }

    pub fn effective_filters(&self) -> std::borrow::Cow<'_, [AudioFilterConfig]> {
        if self.filters_migrated || !self.filters.is_empty() {
            std::borrow::Cow::Borrowed(&self.filters)
        } else if self.ans_option != 0 || self.agc_option != 1 || self.aec_option != 0 {
            std::borrow::Cow::Owned(synthesize_legacy_audio_filters(
                self.ans_option,
                self.agc_option,
                self.aec_option,
            ))
        } else {
            std::borrow::Cow::Borrowed(&self.filters)
        }
    }

    pub fn enabled_audio_filter_count(&self) -> usize {
        self.effective_filters()
            .iter()
            .filter(|f| f.enabled && f.kind.supports_channel_kind(self.kind))
            .count()
    }

    pub fn total_audio_filter_count(&self) -> usize {
        self.effective_filters().len()
    }

    pub fn needs_lyrax_dsp(&self) -> bool {
        if self.kind != AudioChannelKind::Mic {
            return false;
        }
        self.effective_filters().iter().any(|f| {
            f.enabled
                && (matches!(
                    f.kind,
                    AudioFilterKind::AutoGain | AudioFilterKind::EchoCancellation
                ) || (f.kind == AudioFilterKind::NoiseSuppression
                    && f.ns_method != NoiseSuppressionMethod::Speex))
        })
    }

    pub fn has_configured_lyrax_dsp(&self) -> bool {
        if self.kind != AudioChannelKind::Mic {
            return false;
        }
        self.effective_filters().iter().any(|f| {
            matches!(
                f.kind,
                AudioFilterKind::AutoGain | AudioFilterKind::EchoCancellation
            ) || (f.kind == AudioFilterKind::NoiseSuppression
                && f.ns_method != NoiseSuppressionMethod::Speex)
        })
    }

    pub fn filters_bridge_json(&self) -> Vec<Value> {
        self.effective_filters()
            .iter()
            .map(AudioFilterConfig::to_bridge_json)
            .collect()
    }

    pub fn copy_filters(&self) -> AudioFilterClipboard {
        let filters = self.effective_filters().into_owned();
        AudioFilterClipboard {
            filters,
            ans_option: self.ans_option,
            agc_option: self.agc_option,
            aec_option: self.aec_option,
            mono: self.mono,
            sync_offset_ms: self.sync_offset_ms,
            balance: self.balance,
            monitor_type: self.monitor_type,
        }
    }

    pub fn paste_filters(&mut self, clip: &AudioFilterClipboard) {
        self.filters = clip
            .filters
            .iter()
            .map(|flt| {
                let mut cloned = flt.clone();
                cloned.id = next_audio_filter_id();
                cloned
            })
            .collect();
        self.filters_migrated = true;
        self.sync_legacy_dsp_fields_from_filters();
        self.mono = clip.mono;
        self.sync_offset_ms = clip.sync_offset_ms;
        self.balance = clip.balance.clamp(-1.0, 1.0);
        self.monitor_type = clip.monitor_type.clamp(1, 3);
    }
    pub fn effective_app_target(&self) -> Option<AppAudioTarget> {
        if self.kind != AudioChannelKind::App {
            return None;
        }
        if let Some(target) = &self.target {
            return Some(target.clone());
        }
        let target =
            app_target_from_audio_payload(&self.device_payload, &self.device_id, &self.name);
        if target.exe_name.is_empty() && target.pid == 0 && target.window_title.is_empty() {
            None
        } else {
            Some(target)
        }
    }

    pub fn to_bridge_json(&self) -> Value {
        let mut dev = self.device_payload.clone();
        if !dev.is_object() {
            dev = json!({});
        }
        if let Some(obj) = dev.as_object_mut() {
            if self.device_id == DEFAULT_AUDIO_DEVICE_ID {
                obj.insert("id".into(), Value::String(DEFAULT_AUDIO_DEVICE_ID.into()));
                if obj
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .is_empty()
                {
                    obj.insert("name".into(), Value::String("Default".into()));
                }
            } else if !self.device_id.is_empty()
                && obj
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .is_empty()
            {
                obj.insert("id".into(), Value::String(self.device_id.clone()));
            }
        }
        let mut out = json!({
            "id": self.id,
            "name": self.name,
            "kind": self.kind.bridge_key(),
            "device": dev,
            "volume": self.volume,
            "muted": self.muted,
            "syncOffsetMs": self.sync_offset_ms,
            "mono": self.mono,
            "ansOption": self.ans_option,
            "agcOption": self.agc_option,
            "aecOption": self.aec_option,
            "filters": self.filters_bridge_json(),
            "balance": self.balance,
            "monitorType": self.monitor_type,
        });
        if self.kind == AudioChannelKind::App
            && let Some(target) = self.effective_app_target()
            && let Some(obj) = out.as_object_mut()
        {
            obj.insert(
                "target".into(),
                json!({
                    "pid": target.pid,
                    "exeName": target.exe_name,
                    "windowTitle": target.window_title,
                }),
            );
        }
        out
    }
}

/// Default microphone noise suppression level (`2` = Medium: suppresses stationary PC/laptop fan
/// and room hum out of the box on both Lyrax neural AINR and non-Lyrax Speex DSP).
pub const DEFAULT_MIC_ANS_OPTION: i32 = 2;

/// Default audio channels created on fresh install so both system output and mic input
/// automatically follow the active Windows default devices without manual setup.
pub fn default_initial_audio_channels() -> Vec<ObsAudioChannel> {
    let mut spk = ObsAudioChannel {
        id: "aud_spk_default".into(),
        name: "Desktop Audio".into(),
        kind: AudioChannelKind::Speaker,
        device_id: DEFAULT_AUDIO_DEVICE_ID.into(),
        device_payload: default_audio_device_payload("Default"),
        ans_option: 0,
        agc_option: 1,
        ..ObsAudioChannel::default()
    };
    spk.ensure_audio_filters_migrated();

    let mut mic = ObsAudioChannel {
        id: "aud_mic_default".into(),
        name: "Mic/Aux".into(),
        kind: AudioChannelKind::Mic,
        mono: true,
        device_id: DEFAULT_AUDIO_DEVICE_ID.into(),
        device_payload: default_audio_device_payload("Default"),
        ans_option: DEFAULT_MIC_ANS_OPTION,
        agc_option: 1,
        ..ObsAudioChannel::default()
    };
    mic.ensure_audio_filters_migrated();

    vec![spk, mic]
}

/// Maps a normalized linear peak (0.0 .. 1.0) into OBS dB meter space (-60.0 .. 0.0 dB).
pub fn linear_peak_to_db(peak: f32) -> f32 {
    if !peak.is_finite() || peak <= 0.001 {
        return -60.0;
    }
    (20.0 * peak.clamp(0.001, 1.0).log10()).clamp(-60.0, 0.0)
}

/// Maps a dB value (-60.0 .. 0.0) to a linear OBS meter fill fraction (0.0 .. 1.0).
pub fn db_to_meter_fraction(db: f32) -> f32 {
    if !db.is_finite() {
        return 0.0;
    }
    ((db.clamp(-60.0, 0.0) + 60.0) / 60.0).clamp(0.0, 1.0)
}

/// Fader value from a pointer x position: 0.0 ..= 2.0 gain, snapped to whole percent.
pub fn fader_value_from_x(x: f32, track_min: f32, track_max: f32) -> f32 {
    let span = (track_max - track_min).max(1.0);
    let t = ((x - track_min) / span).clamp(0.0, 1.0);
    (t * 200.0).round() / 100.0
}

#[cfg(test)]
pub fn fader_step(volume: f32, notches: i32) -> f32 {
    let pct = (volume * 100.0).round() as i32 + notches * 5;
    (pct.clamp(0, 200) as f32) / 100.0
}

pub fn linear_gain_to_db_label(volume: f32, muted: bool) -> String {
    if muted || volume <= 0.0001 {
        "-inf dB".to_string()
    } else {
        let db = 20.0 * volume.log10();
        format!("{db:+.1} dB")
    }
}

pub fn default_audio_device_payload(name: &str) -> Value {
    json!({
        "id": DEFAULT_AUDIO_DEVICE_ID,
        "name": name,
    })
}

pub fn normalize_exe_name(raw: &str) -> String {
    raw.trim()
        .rsplit(['\\', '/'])
        .find(|seg| !seg.trim().is_empty())
        .unwrap_or("")
        .trim()
        .to_string()
}

pub fn app_target_from_source_payload(
    payload: &Value,
    fallback_title: &str,
) -> Option<AppAudioTarget> {
    let pid = parse_json_u64(&payload["pid"]).max(parse_json_u64(&payload["processId"]));
    let raw_exe = payload["executeName"]
        .as_str()
        .or_else(|| payload["exeName"].as_str())
        .or_else(|| payload["exe"].as_str())
        .unwrap_or("");
    let exe_name = normalize_exe_name(raw_exe);
    let window_title = payload["titleName"]
        .as_str()
        .or_else(|| payload["windowTitle"].as_str())
        .or_else(|| payload["title"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback_title.trim())
        .to_string();
    if exe_name.is_empty() && pid == 0 {
        return None;
    }
    Some(AppAudioTarget {
        pid,
        exe_name,
        window_title,
    })
}

pub fn app_target_from_audio_payload(payload: &Value, id: &str, label: &str) -> AppAudioTarget {
    let mut pid = parse_json_u64(&payload["pid"]).max(parse_json_u64(&payload["processId"]));
    if pid == 0 {
        pid = id.trim().parse::<u64>().unwrap_or(0);
    }
    let raw_exe = payload["exeName"]
        .as_str()
        .or_else(|| payload["exe"].as_str())
        .or_else(|| payload["executeName"].as_str())
        .unwrap_or("");
    let exe_name = normalize_exe_name(raw_exe);
    let window_title = payload["windowTitle"]
        .as_str()
        .or_else(|| payload["titleName"].as_str())
        .or_else(|| payload["name"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| label.trim())
        .to_string();
    AppAudioTarget {
        pid,
        exe_name,
        window_title,
    }
}

/// Only migrate auto-created channels and legacy Mobile Cast monitor defaults.
/// Keep custom stereo inputs and subsequent user edits intact.
pub fn migrate_audio_defaults(profile: &mut ObsProfile) -> bool {
    let all_filters_migrated = profile.audio_channels.iter().all(|c| c.filters_migrated);
    if profile.audio_default_migrated
        && profile.mic_mono_migrated
        && profile.mic_ans_default_migrated
        && profile.mobile_cast_monitor_migrated
        && all_filters_migrated
    {
        return false;
    }
    for ch in &mut profile.audio_channels {
        if !profile.audio_default_migrated
            && ch.kind == AudioChannelKind::Speaker
            && ch.id.starts_with("aud_spk_")
        {
            ch.device_id = DEFAULT_AUDIO_DEVICE_ID.to_string();
            ch.device_payload = default_audio_device_payload("Default");
        }
        if !profile.mic_mono_migrated
            && ch.kind == AudioChannelKind::Mic
            && ch.id.starts_with("aud_mic_")
            && ch.balance == 0.0
        {
            ch.mono = true;
        }
        if !profile.mic_ans_default_migrated
            && ch.kind == AudioChannelKind::Mic
            && ch.id.starts_with("aud_mic_")
            && ch.ans_option == 0
        {
            ch.ans_option = DEFAULT_MIC_ANS_OPTION;
        }
        ch.ensure_audio_filters_migrated();
    }
    if !profile.mobile_cast_monitor_migrated {
        let upgrade_scenes = |scenes: &mut [ObsScene]| {
            for layer in scenes.iter_mut().flat_map(|s| &mut s.layers) {
                if layer.kind == LayerKind::MobileCast
                    && layer.payload.get("monitorType").and_then(Value::as_u64) == Some(1)
                {
                    layer.payload["monitorType"] = json!(3);
                }
            }
        };
        upgrade_scenes(&mut profile.scenes);
        if let Some(other) = &mut profile.other_layout {
            upgrade_scenes(&mut other.scenes);
        }
    }
    profile.audio_default_migrated = true;
    profile.mic_mono_migrated = true;
    profile.mic_ans_default_migrated = true;
    profile.mobile_cast_monitor_migrated = true;
    true
}

pub fn resolve_monitor_device_label(device_id: &str, catalog: &HardwareCatalog) -> String {
    let trimmed = device_id.trim();
    if trimmed.is_empty() || trimmed == DEFAULT_AUDIO_DEVICE_ID {
        if !catalog.default_speaker_id.is_empty()
            && let Some(d) = catalog
                .speakers
                .iter()
                .find(|d| d.id == catalog.default_speaker_id)
        {
            return format!("Default ({})", d.label);
        }
        return "Default (System Playback)".into();
    }
    catalog
        .speakers
        .iter()
        .find(|d| d.id == trimmed)
        .map(|d| d.label.clone())
        .unwrap_or_else(|| "Selected Output (disconnected)".into())
}

pub fn monitor_device_looks_virtual(device_id: &str, catalog: &HardwareCatalog) -> bool {
    let resolved_id = {
        let t = device_id.trim();
        if t.is_empty() || t == DEFAULT_AUDIO_DEVICE_ID {
            catalog.default_speaker_id.as_str()
        } else {
            t
        }
    };
    let Some(dev) = catalog.speakers.iter().find(|d| d.id == resolved_id) else {
        return false;
    };
    let low = dev.label.to_ascii_lowercase();
    low.contains("voicemeeter") || low.contains("vb-audio") || low.contains("virtual")
}

pub fn resolve_audio_channel_device_label(
    ch: &ObsAudioChannel,
    catalog: &HardwareCatalog,
) -> String {
    match ch.kind {
        AudioChannelKind::Mic => {
            if ch.device_id == DEFAULT_AUDIO_DEVICE_ID {
                if !catalog.default_mic_id.is_empty()
                    && let Some(dev) = catalog
                        .mics
                        .iter()
                        .find(|m| m.id != DEFAULT_AUDIO_DEVICE_ID && m.id == catalog.default_mic_id)
                {
                    return dev.label.clone();
                }
                return "Default".to_string();
            }
            if let Some(dev) = catalog.mics.iter().find(|m| m.id == ch.device_id) {
                return dev.label.clone();
            }
        }
        AudioChannelKind::Speaker => {
            if ch.device_id == DEFAULT_AUDIO_DEVICE_ID {
                if !catalog.default_speaker_id.is_empty()
                    && let Some(dev) = catalog.speakers.iter().find(|s| {
                        s.id != DEFAULT_AUDIO_DEVICE_ID && s.id == catalog.default_speaker_id
                    })
                {
                    return dev.label.clone();
                }
                return "Default".to_string();
            }
            if let Some(dev) = catalog.speakers.iter().find(|s| s.id == ch.device_id) {
                return dev.label.clone();
            }
        }
        AudioChannelKind::App => {
            if let Some(dev) = catalog.app_audios.iter().find(|a| a.id == ch.device_id) {
                return dev.label.clone();
            }
            if let Some(target) = ch.effective_app_target() {
                if !target.exe_name.is_empty()
                    && let Some(dev) = catalog.app_audios.iter().find(|a| {
                        let cand_target =
                            app_target_from_audio_payload(&a.payload, &a.id, &a.label);
                        !cand_target.exe_name.is_empty()
                            && cand_target.exe_name.eq_ignore_ascii_case(&target.exe_name)
                    })
                {
                    return dev.label.clone();
                }
                if !target.exe_name.is_empty() {
                    return target.exe_name;
                }
                if !target.window_title.is_empty() {
                    return target.window_title;
                }
            }
        }
    }

    ch.device_payload["name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| ch.device_id.clone(), str::to_string)
}

impl HardwareCatalog {
    pub fn source_audio_channel(
        &self,
        layer: &ObsLayer,
        existing_channels: &[ObsAudioChannel],
        capture_audio: bool,
        new_channel_id: impl FnOnce() -> String,
    ) -> Option<ObsAudioChannel> {
        if !capture_audio
            || !self.app_audio_supported
            || !matches!(layer.kind, LayerKind::Game | LayerKind::Window)
        {
            return None;
        }
        let target = app_target_from_source_payload(&layer.payload, &layer.name)?;
        let already_exists = existing_channels.iter().any(|ch| {
            if ch.kind != AudioChannelKind::App {
                return false;
            }
            let Some(existing) = ch.effective_app_target() else {
                return false;
            };
            if !target.exe_name.is_empty() && !existing.exe_name.is_empty() {
                existing.exe_name.eq_ignore_ascii_case(&target.exe_name)
            } else {
                target.pid != 0 && existing.pid == target.pid
            }
        });
        if already_exists {
            return None;
        }

        let base_name = layer_display_name(&layer.name);
        let channel_name = if base_name.is_empty() {
            if !target.exe_name.is_empty() {
                format!("{} Audio", target.exe_name)
            } else {
                "App Audio".to_string()
            }
        } else {
            format!("{base_name} Audio")
        };
        let device_id = if !target.exe_name.is_empty() {
            format!("app:{}", target.exe_name.to_ascii_lowercase())
        } else {
            target.pid.to_string()
        };
        let dev_name = if !target.window_title.is_empty() {
            target.window_title.clone()
        } else {
            target.exe_name.clone()
        };
        let device_payload = json!({
            "id": if target.pid > 0 { target.pid.to_string() } else { device_id.clone() },
            "name": dev_name,
            "exe": target.exe_name,
            "pid": target.pid,
            "exeName": target.exe_name,
            "windowTitle": target.window_title,
        });

        Some(ObsAudioChannel {
            id: new_channel_id(),
            name: channel_name,
            kind: AudioChannelKind::App,
            device_id,
            device_payload,
            target: Some(target),
            filters_migrated: true,
            ..ObsAudioChannel::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_dsp_fields_migrate_once_into_editable_obs_filter_stack() {
        let mut legacy_mic = ObsAudioChannel {
            id: "aud_mic_legacy".into(),
            name: "Mic/Aux".into(),
            kind: AudioChannelKind::Mic,
            ans_option: 5, // Auto
            agc_option: 0, // Auto
            aec_option: 1, // On
            ..ObsAudioChannel::default()
        };
        assert!(!legacy_mic.filters_migrated);
        assert!(legacy_mic.ensure_audio_filters_migrated());
        assert!(legacy_mic.filters_migrated);
        assert_eq!(legacy_mic.filters.len(), 3);
        assert_eq!(
            legacy_mic.filters[0].kind,
            AudioFilterKind::NoiseSuppression
        );
        assert!(legacy_mic.filters[0].ns_auto_level);
        assert_eq!(legacy_mic.filters[0].suppress_db, -30);
        assert_eq!(legacy_mic.filters[1].kind, AudioFilterKind::AutoGain);
        assert_eq!(legacy_mic.filters[1].dsp_mode, AudioDspMode::Auto);
        assert_eq!(
            legacy_mic.filters[2].kind,
            AudioFilterKind::EchoCancellation
        );
        assert_eq!(legacy_mic.filters[2].dsp_mode, AudioDspMode::On);
        assert_eq!(legacy_mic.ans_option, 5);
        assert_eq!(legacy_mic.agc_option, 0);
        assert_eq!(legacy_mic.aec_option, 1);

        // User deletes all filters; subsequent migrations must not recreate them.
        legacy_mic.filters.clear();
        legacy_mic.sync_legacy_dsp_fields_from_filters();
        assert_eq!(legacy_mic.ans_option, 0);
        assert_eq!(legacy_mic.agc_option, 1);
        assert_eq!(legacy_mic.aec_option, 0);
        assert!(!legacy_mic.ensure_audio_filters_migrated());
        assert!(legacy_mic.filters.is_empty());

        let mut profile = ObsProfile {
            audio_default_migrated: true,
            mic_mono_migrated: true,
            mic_ans_default_migrated: true,
            mobile_cast_monitor_migrated: true,
            audio_channels: vec![ObsAudioChannel {
                id: "aud_mic_saved".into(),
                name: "Saved Mic".into(),
                kind: AudioChannelKind::Mic,
                ans_option: 2,
                agc_option: 1,
                aec_option: 0,
                ..ObsAudioChannel::default()
            }],
            ..ObsProfile::default()
        };
        assert!(migrate_audio_defaults(&mut profile));
        assert!(profile.audio_channels[0].filters_migrated);
        assert_eq!(profile.audio_channels[0].filters.len(), 1);
        assert_eq!(
            profile.audio_channels[0].filters[0].kind,
            AudioFilterKind::NoiseSuppression
        );
        assert_eq!(profile.audio_channels[0].filters[0].suppress_db, -30);
        assert!(!migrate_audio_defaults(&mut profile));
    }

    #[test]
    fn every_audio_filter_kind_serializes_exact_verified_mediasdk_wire_contract() {
        let mut ch = ObsAudioChannel {
            id: "aud_1".into(),
            name: "Mic/Aux".into(),
            kind: AudioChannelKind::Mic,
            filters_migrated: true,
            ..ObsAudioChannel::default()
        };
        for kind in AudioFilterKind::ALL {
            let name = next_unique_audio_filter_name(&ch.filters, kind);
            ch.filters.push(AudioFilterConfig::with_name(
                format!("f_{kind:?}"),
                name,
                kind,
            ));
        }
        // Verify closeThresholdDb > openThresholdDb clamping on wire output.
        if let Some(gate) = ch
            .filters
            .iter_mut()
            .find(|f| f.kind == AudioFilterKind::NoiseGate)
        {
            gate.close_threshold_db = -12.0;
            gate.open_threshold_db = -24.0;
        }
        ch.sync_legacy_dsp_fields_from_filters();

        let wire = ch.to_bridge_json();
        let arr = wire["filters"].as_array().expect("filters array");
        assert_eq!(arr.len(), 8);

        assert_eq!(arr[0]["kind"], "noise_suppression");
        assert_eq!(arr[0]["method"], "auto");
        assert_eq!(arr[0]["suppressDb"], -30);
        assert_eq!(arr[0]["enabled"], true);

        assert_eq!(arr[1]["kind"], "gain");
        assert_eq!(arr[1]["gainDb"], 0.0);

        assert_eq!(arr[2]["kind"], "noise_gate");
        assert_eq!(arr[2]["openThresholdDb"], -24.0);
        assert_eq!(arr[2]["closeThresholdDb"], -24.0);
        assert_eq!(arr[2]["attackMs"], 25.0);
        assert_eq!(arr[2]["holdMs"], 200.0);
        assert_eq!(arr[2]["releaseMs"], 150.0);
        assert_eq!(arr[2]["attenuationDb"], -75.0);

        assert_eq!(arr[3]["kind"], "compressor");
        assert_eq!(arr[3]["ratio"], 4.0);
        assert_eq!(arr[3]["thresholdDb"], -18.0);
        assert_eq!(arr[3]["kneeDb"], 6.0);
        assert_eq!(arr[3]["attackMs"], 6.0);
        assert_eq!(arr[3]["releaseMs"], 60.0);
        assert_eq!(arr[3]["outputGainDb"], 0.0);
        assert_eq!(arr[3]["autoMakeupGain"], false);

        assert_eq!(arr[4]["kind"], "limiter");
        assert_eq!(arr[4]["thresholdDb"], -6.0);
        assert_eq!(arr[4]["inputGainDb"], 0.0);
        assert_eq!(arr[4]["releaseMs"], 60.0);

        assert_eq!(arr[5]["kind"], "equalizer");
        assert_eq!(arr[5]["lowGainDb"], 0.0);
        assert_eq!(arr[5]["midGainDb"], 0.0);
        assert_eq!(arr[5]["highGainDb"], 0.0);

        assert_eq!(arr[6]["kind"], "auto_gain");
        assert_eq!(arr[6]["mode"], "on");

        assert_eq!(arr[7]["kind"], "echo_cancellation");
        assert_eq!(arr[7]["mode"], "on");
    }

    #[test]
    fn copy_paste_regenerates_filter_ids_and_preserves_order_and_sync() {
        let mut src = ObsAudioChannel {
            id: "src_mic".into(),
            name: "Main Mic".into(),
            kind: AudioChannelKind::Mic,
            mono: true,
            sync_offset_ms: 40,
            balance: 0.15,
            monitor_type: 2,
            filters_migrated: true,
            ..ObsAudioChannel::default()
        };
        let mut g1 = AudioFilterConfig::with_name(
            "orig_1".into(),
            next_unique_audio_filter_name(&src.filters, AudioFilterKind::Gain),
            AudioFilterKind::Gain,
        );
        g1.gain_db = 4.5;
        src.filters.push(g1);

        let mut g2 = AudioFilterConfig::with_name(
            "orig_2".into(),
            next_unique_audio_filter_name(&src.filters, AudioFilterKind::Gain),
            AudioFilterKind::Gain,
        );
        g2.gain_db = -3.0;
        src.filters.push(g2);
        assert_eq!(src.filters[0].name, "Gain");
        assert_eq!(src.filters[1].name, "Gain 2");

        let mut lim = AudioFilterConfig::with_name(
            "orig_3".into(),
            next_unique_audio_filter_name(&src.filters, AudioFilterKind::Limiter),
            AudioFilterKind::Limiter,
        );
        lim.threshold_db = -3.5;
        src.filters.push(lim);

        // Reorder Limiter ahead of Gain 2 and reset Gain 2 to defaults.
        src.filters.swap(1, 2);
        src.filters[2].reset_params();
        assert_eq!(src.filters[1].kind, AudioFilterKind::Limiter);
        assert_eq!(src.filters[2].gain_db, 0.0);

        let clip = src.copy_filters();
        let mut dst = ObsAudioChannel {
            id: "dst_spk".into(),
            name: "Desktop Audio".into(),
            kind: AudioChannelKind::Speaker,
            ..ObsAudioChannel::default()
        };
        dst.paste_filters(&clip);

        assert!(dst.filters_migrated);
        assert_eq!(dst.filters.len(), 3);
        assert_eq!(dst.filters[0].name, "Gain");
        assert_eq!(dst.filters[0].gain_db, 4.5);
        assert_eq!(dst.filters[1].kind, AudioFilterKind::Limiter);
        assert_eq!(dst.filters[1].threshold_db, -3.5);
        assert_eq!(dst.filters[2].name, "Gain 2");
        for (s, d) in src.filters.iter().zip(dst.filters.iter()) {
            assert_ne!(s.id, d.id, "pasted filter must get a fresh unique ID");
        }
    }

    #[test]
    fn quick_ans_sync_and_lyrax_ownership_track_speex_vs_ai_methods() {
        let mut mic = default_initial_audio_channels()
            .into_iter()
            .find(|c| c.kind == AudioChannelKind::Mic)
            .expect("default mic");
        assert!(mic.filters_migrated);
        assert_eq!(mic.enabled_audio_filter_count(), 1);
        assert_eq!(mic.ans_option, DEFAULT_MIC_ANS_OPTION);
        assert!(mic.needs_lyrax_dsp());

        // Switching Noise Suppression to Speex releases Lyrax hardware DSP ownership.
        mic.filters[0].ns_method = NoiseSuppressionMethod::Speex;
        mic.sync_legacy_dsp_fields_from_filters();
        assert_eq!(mic.ans_option, 0);
        assert!(!mic.needs_lyrax_dsp());
        assert!(!mic.has_configured_lyrax_dsp());
        assert_eq!(mic.to_bridge_json()["filters"][0]["method"], "speex");

        // Quick Anti-Noise dropdown in Properties re-enables Auto/AI Noise Suppression.
        mic.set_quick_ans_option(3);
        assert_eq!(mic.ans_option, 3);
        assert_eq!(mic.filters[0].ns_method, NoiseSuppressionMethod::Auto);
        assert_eq!(mic.filters[0].suppress_db, -45);
        assert!(mic.needs_lyrax_dsp());

        mic.set_quick_ans_option(0);
        assert_eq!(mic.ans_option, 0);
        assert!(!mic.filters[0].enabled);
        assert!(!mic.needs_lyrax_dsp());
        assert!(mic.has_configured_lyrax_dsp());
    }
}
