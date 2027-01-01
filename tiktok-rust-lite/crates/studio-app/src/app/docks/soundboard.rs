use super::*;

/// Built-in soundboard effects. Audio is CC0 (Wyzowl SFX kit + Soundza
/// soundkit, see ~/workspace/sfx-assets) trimmed/normalized to 22.05 kHz
/// mono WAV and embedded in the exe; "ketawa" is synthesized at runtime.
/// Playback goes to the default Windows output device, which the live
/// captures through the Desktop Audio (speaker) channel — so the effect
/// reaches viewers when Desktop Audio is present and not muted.
pub(in crate::app) struct BuiltinSound {
    pub id: &'static str,
    pub label: &'static str,
    pub wav: Option<&'static [u8]>,
}

macro_rules! sb {
    ($id:literal, $label:literal, $file:literal) => {
        BuiltinSound {
            id: $id,
            label: $label,
            wav: Some(include_bytes!(concat!(
                "../../../assets/soundboard/",
                $file
            ))),
        }
    };
}

pub(in crate::app) const BUILTIN_SOUNDS: &[BuiltinSound] = &[
    BuiltinSound {
        id: "ketawa",
        label: "😂 Ketawa",
        wav: None,
    },
    sb!("tepuk-tangan", "👏 Tepuk Tangan", "tepuk-tangan.wav"),
    sb!("sorak-stadion", "📣 Sorak Stadion", "sorak-stadion.wav"),
    sb!("drumroll", "🥁 Drumroll", "drumroll.wav"),
    sb!("trompet", "🎺 Trompet Fanfare", "trompet.wav"),
    sb!("menang", "🏆 Menang", "menang.wav"),
    sb!("gagal", "🎭 Gagal Wah-Wah", "gagal.wav"),
    sb!("koin", "🪙 Koin Berjatuhan", "koin.wav"),
    sb!("lonceng", "🔔 Lonceng", "lonceng.wav"),
    sb!("kembang-api", "🎆 Kembang Api", "kembang-api.wav"),
    sb!("confetti", "🎉 Confetti", "confetti.wav"),
    sb!("pesta", "🥳 Pesta", "pesta.wav"),
    sb!("boom", "💥 Boom", "boom.wav"),
    sb!("whoosh", "💨 Whoosh", "whoosh.wav"),
    sb!("riser", "📈 Riser Tegang", "riser.wav"),
];

pub(in crate::app) const CUSTOM_EFFECT_PREFIX: &str = "custom:";

/// Adult male-ish chuckle: five "ha" bursts, ~115 Hz falling pitch,
/// harmonic stack with a formant-ish emphasis. Synthesized, no asset.
fn synthesize_laugh_wav() -> Vec<u8> {
    let sample_rate: u32 = 22_050;
    let mut samples: Vec<i16> = Vec::new();
    for burst in 0..5 {
        let dur = 0.16 - burst as f32 * 0.012;
        let count = (sample_rate as f32 * dur) as usize;
        let f0 = 128.0 - burst as f32 * 7.0;
        for i in 0..count {
            let t = i as f32 / sample_rate as f32;
            let frac = i as f32 / count.max(1) as f32;
            let pitch = f0 * (1.0 - 0.18 * frac);
            let phase = 2.0 * std::f32::consts::PI * pitch * t;
            let wave = phase.sin()
                + 0.55 * (2.0 * phase).sin()
                + 0.38 * (3.0 * phase).sin()
                + 0.22 * (5.0 * phase).sin()
                + 0.12 * (7.0 * phase).sin();
            let env = (frac * 9.0).min(1.0) * (1.0 - frac).powf(1.3);
            samples.push((wave * env * 0.30 * i16::MAX as f32) as i16);
        }
        // Short breath gap between bursts.
        samples.extend(std::iter::repeat_n(
            0i16,
            (sample_rate as f32 * 0.045) as usize,
        ));
    }
    let data_bytes = (samples.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for s in samples {
        wav.extend_from_slice(&s.to_le_bytes());
    }
    wav
}

/// Scales 16-bit PCM samples inside a WAV byte buffer (data chunk only).
fn scale_wav_volume(wav: &[u8], volume: f32) -> Vec<u8> {
    let mut out = wav.to_vec();
    if (volume - 1.0).abs() < 0.01 || out.len() < 44 {
        return out;
    }
    // Find the "data" chunk.
    let mut pos = 12usize;
    while pos + 8 <= out.len() {
        let size =
            u32::from_le_bytes([out[pos + 4], out[pos + 5], out[pos + 6], out[pos + 7]]) as usize;
        if &out[pos..pos + 4] == b"data" {
            let start = pos + 8;
            let end = (start + size).min(out.len());
            let mut i = start;
            while i + 1 < end {
                let s = i16::from_le_bytes([out[i], out[i + 1]]) as f32;
                let v = (s * volume).clamp(i16::MIN as f32, i16::MAX as f32) as i16;
                out[i..i + 2].copy_from_slice(&v.to_le_bytes());
                i += 2;
            }
            break;
        }
        pos += 8 + size + (size % 2);
    }
    out
}

#[cfg(target_os = "windows")]
mod win_play {
    #[link(name = "winmm")]
    unsafe extern "system" {
        pub fn PlaySoundW(
            psz_sound: *const u16,
            hmod: *mut std::ffi::c_void,
            fdw_sound: u32,
        ) -> i32;
        pub fn mciSendStringW(
            lpsz_command: *const u16,
            lpsz_return_string: *mut u16,
            cch_return: u32,
            hwnd_callback: *mut std::ffi::c_void,
        ) -> u32;
    }
    pub const SND_SYNC: u32 = 0x0000;
    pub const SND_NODEFAULT: u32 = 0x0002;
    pub const SND_MEMORY: u32 = 0x0004;
    pub const SND_PURGE: u32 = 0x0040;
    pub const SND_FILENAME: u32 = 0x0002_0000;
}

/// Plays WAV bytes on a background thread (default output device).
pub(in crate::app) fn play_soundboard_wav(wav: Vec<u8>, volume: f32) {
    #[cfg(target_os = "windows")]
    {
        let scaled = scale_wav_volume(&wav, volume.clamp(0.0, 1.0));
        std::thread::spawn(move || {
            // SAFETY: buffer outlives the synchronous PlaySoundW call.
            unsafe {
                let _ = win_play::PlaySoundW(
                    scaled.as_ptr().cast::<u16>(),
                    std::ptr::null_mut(),
                    win_play::SND_MEMORY | win_play::SND_SYNC | win_play::SND_NODEFAULT,
                );
            }
        });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (wav, volume);
    }
}

/// Plays a user audio file. WAV via PlaySoundW; mp3/ogg/m4a/flac/wma/aac
/// via Win32 MCI (Windows codecs). Volume applies to WAV only; MCI files
/// play at system volume (Desktop Audio channel level still applies live).
pub(in crate::app) fn play_soundboard_file(path: &str, volume: f32) {
    #[cfg(target_os = "windows")]
    {
        let path = path.to_string();
        std::thread::spawn(move || {
            let ext = std::path::Path::new(&path)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext == "wav" {
                if let Ok(bytes) = std::fs::read(&path) {
                    let scaled = scale_wav_volume(&bytes, volume.clamp(0.0, 1.0));
                    // SAFETY: buffer outlives the synchronous call.
                    unsafe {
                        let _ = win_play::PlaySoundW(
                            scaled.as_ptr().cast::<u16>(),
                            std::ptr::null_mut(),
                            win_play::SND_MEMORY | win_play::SND_SYNC | win_play::SND_NODEFAULT,
                        );
                    }
                    return;
                }
            }
            let alias = format!(
                "ttl_sb_{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() % 1_000_000)
            );
            let p_str = path.replace('"', "");
            let open_cmd =
                studio_core::win32_util::wide_null_str(&format!("open \"{p_str}\" alias {alias}"));
            let play_cmd = studio_core::win32_util::wide_null_str(&format!("play {alias} wait"));
            let close_cmd = studio_core::win32_util::wide_null_str(&format!("close {alias}"));
            // SAFETY: NUL-terminated UTF-16 command strings; null buffers valid.
            unsafe {
                if win_play::mciSendStringW(
                    open_cmd.as_ptr(),
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                ) == 0
                {
                    let _ = win_play::mciSendStringW(
                        play_cmd.as_ptr(),
                        std::ptr::null_mut(),
                        0,
                        std::ptr::null_mut(),
                    );
                    let _ = win_play::mciSendStringW(
                        close_cmd.as_ptr(),
                        std::ptr::null_mut(),
                        0,
                        std::ptr::null_mut(),
                    );
                }
            }
        });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (path, volume);
    }
}

pub(in crate::app) fn stop_soundboard() {
    #[cfg(target_os = "windows")]
    {
        // SAFETY: PlaySoundW(NULL, NULL, SND_PURGE) stops current playback.
        unsafe {
            let _ =
                win_play::PlaySoundW(std::ptr::null(), std::ptr::null_mut(), win_play::SND_PURGE);
            let close_all = studio_core::win32_util::wide_null_str("close all");
            let _ = win_play::mciSendStringW(
                close_all.as_ptr(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
            );
        }
    }
}

/// Resolves an effect id (builtin id or `custom:<path>`) and plays it.
pub(in crate::app) fn play_soundboard_effect(effect: &str, volume: f32) {
    if let Some(path) = effect.strip_prefix(CUSTOM_EFFECT_PREFIX) {
        play_soundboard_file(path, volume);
        return;
    }
    if let Some(sound) = BUILTIN_SOUNDS.iter().find(|s| s.id == effect) {
        match sound.wav {
            Some(bytes) => play_soundboard_wav(bytes.to_vec(), volume),
            None => play_soundboard_wav(synthesize_laugh_wav(), volume),
        }
    }
}

/// True when a gift event matches a trigger rule: gift name contains the
/// rule text (empty = any gift) and total coins reach the minimum.
pub(in crate::app) fn gift_trigger_matches(
    rule: &crate::obs_model::SoundboardGiftTrigger,
    gift_name: &str,
    coins: u64,
) -> bool {
    if !rule.enabled {
        return false;
    }
    if coins < rule.min_coins {
        return false;
    }
    let needle = rule.gift_name.trim().to_ascii_lowercase();
    needle.is_empty() || gift_name.to_ascii_lowercase().contains(&needle)
}

impl StudioLiteApp {
    pub(in crate::app) fn ui_dock_soundboard(&mut self, ui: &mut egui::Ui, _inner_rect: Rect) {
        let volume = self.profile.soundboard_volume.clamp(0.0, 1.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("🔊 Soundboard").strong());
            if ui.button("⏹ Stop").clicked() {
                stop_soundboard();
            }
        });
        // Honest routing status: effect -> default speaker -> Desktop Audio -> live.
        let desktop = self
            .profile
            .audio_channels
            .iter()
            .find(|c| c.kind == AudioChannelKind::Speaker);
        match desktop {
            Some(ch) if !ch.muted && ch.volume > 0.01 => {
                ui.label(
                    RichText::new("Masuk live lewat Desktop Audio ✔")
                        .small()
                        .color(Color32::from_rgb(0x7e, 0xe0, 0x8a)),
                );
            }
            Some(_) => {
                ui.label(
                    RichText::new("⚠ Desktop Audio lagi mute/kecil — penonton nggak dengar. Naikkan di Audio Mixer.")
                        .small()
                        .color(Color32::from_rgb(0xf5, 0xc2, 0x42)),
                );
            }
            None => {
                ui.label(
                    RichText::new("⚠ Belum ada channel Desktop Audio — suara cuma di speaker laptop. Tambah di Audio Mixer.")
                        .small()
                        .color(Color32::from_rgb(0xf5, 0xc2, 0x42)),
                );
            }
        }
        ui.horizontal(|ui| {
            ui.label("Volume");
            let mut v = volume;
            if ui
                .add(egui::Slider::new(&mut v, 0.0..=1.0).show_value(false))
                .changed()
            {
                self.profile.soundboard_volume = v;
                self.save_profile();
            }
            ui.label(format!("{}%", (volume * 100.0).round() as i32));
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("soundboard_scroll")
            .show(ui, |ui| {
                let cols = ((ui.available_width() / 150.0).floor() as usize).clamp(1, 4);
                egui::Grid::new("soundboard_grid")
                    .num_columns(cols)
                    .spacing([6.0, 6.0])
                    .show(ui, |ui| {
                        for (i, sound) in BUILTIN_SOUNDS.iter().enumerate() {
                            if ui
                                .add_sized([146.0, 34.0], egui::Button::new(sound.label))
                                .clicked()
                            {
                                play_soundboard_effect(sound.id, volume);
                            }
                            if (i + 1) % cols == 0 {
                                ui.end_row();
                            }
                        }
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Suara Saya").strong());
                    if ui.button("➕ Tambah File Audio").clicked() {
                        self.spawn_native_soundboard_picker();
                    }
                });
                ui.label(
                    RichText::new("WAV, MP3, OGG, M4A, FLAC, WMA, AAC dari laptop kamu.")
                        .small()
                        .weak(),
                );
                let mut remove_idx: Option<usize> = None;
                let mut renamed = false;
                let custom = self.profile.soundboard_custom.clone();
                for (i, entry) in custom.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui
                            .add_sized(
                                [146.0, 34.0],
                                egui::Button::new(format!("▶ {}", entry.name)),
                            )
                            .clicked()
                        {
                            play_soundboard_file(&entry.path, volume);
                        }
                        let mut name = entry.name.clone();
                        if ui
                            .add(egui::TextEdit::singleline(&mut name).desired_width(110.0))
                            .changed()
                        {
                            self.profile.soundboard_custom[i].name = name;
                            renamed = true;
                        }
                        if ui.button("🗑").on_hover_text("Hapus tombol ini").clicked() {
                            remove_idx = Some(i);
                        }
                    });
                    if !std::path::Path::new(&entry.path).is_file() {
                        ui.label(
                            RichText::new(format!("⚠ File nggak ketemu: {}", entry.path))
                                .small()
                                .color(Color32::from_rgb(0xf5, 0xc2, 0x42)),
                        );
                    }
                }
                if renamed {
                    self.save_profile();
                }
                if let Some(i) = remove_idx {
                    self.profile.soundboard_custom.remove(i);
                    self.save_profile();
                }
                ui.separator();
                self.ui_soundboard_gift_triggers(ui);
            });
    }

    fn ui_soundboard_gift_triggers(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("🎁 Trigger Gift Otomatis").strong());
            if ui.button("➕ Aturan").clicked() {
                self.profile.soundboard_gift_triggers.push(
                    crate::obs_model::SoundboardGiftTrigger {
                        enabled: true,
                        gift_name: String::new(),
                        min_coins: 0,
                        effect: "tepuk-tangan".to_string(),
                    },
                );
                self.save_profile();
            }
        });
        ui.label(
            RichText::new(
                "Gift masuk yang cocok langsung bunyi sendiri. Nama gift kosong = semua gift.",
            )
            .small()
            .weak(),
        );
        // Effect choices: builtins + custom files.
        let mut choices: Vec<(String, String)> = BUILTIN_SOUNDS
            .iter()
            .map(|s| (s.id.to_string(), s.label.to_string()))
            .collect();
        for entry in &self.profile.soundboard_custom {
            choices.push((
                format!("{CUSTOM_EFFECT_PREFIX}{}", entry.path),
                format!("▶ {}", entry.name),
            ));
        }
        let mut remove_idx: Option<usize> = None;
        let mut changed = false;
        let rules = self.profile.soundboard_gift_triggers.clone();
        for (i, rule) in rules.iter().enumerate() {
            ui.horizontal(|ui| {
                let mut enabled = rule.enabled;
                if ui.checkbox(&mut enabled, "").changed() {
                    self.profile.soundboard_gift_triggers[i].enabled = enabled;
                    changed = true;
                }
                let mut gift = rule.gift_name.clone();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut gift)
                            .hint_text("Nama gift (mis. Rose)")
                            .desired_width(110.0),
                    )
                    .changed()
                {
                    self.profile.soundboard_gift_triggers[i].gift_name = gift;
                    changed = true;
                }
                ui.label("min");
                let mut coins = rule.min_coins;
                if ui
                    .add(egui::DragValue::new(&mut coins).range(0..=1_000_000))
                    .changed()
                {
                    self.profile.soundboard_gift_triggers[i].min_coins = coins;
                    changed = true;
                }
                ui.label("koin →");
                let current_label = choices
                    .iter()
                    .find(|(id, _)| *id == rule.effect)
                    .map(|(_, label)| label.clone())
                    .unwrap_or_else(|| rule.effect.clone());
                egui::ComboBox::from_id_salt(("sb_trigger_effect", i))
                    .selected_text(current_label)
                    .show_ui(ui, |ui| {
                        for (id, label) in &choices {
                            if ui.selectable_label(*id == rule.effect, label).clicked() {
                                self.profile.soundboard_gift_triggers[i].effect = id.clone();
                                changed = true;
                            }
                        }
                    });
                if ui.button("🗑").on_hover_text("Hapus aturan ini").clicked() {
                    remove_idx = Some(i);
                }
            });
        }
        if changed {
            self.save_profile();
        }
        if let Some(i) = remove_idx {
            self.profile.soundboard_gift_triggers.remove(i);
            self.save_profile();
        }
    }

    /// Fires soundboard gift triggers for newly appended live-feed gift
    /// items. Cooldown per rule keeps gift combos from spamming audio.
    pub(in crate::app) fn fire_soundboard_gift_triggers(
        &mut self,
        items: &[crate::obs_model::LiveFeedItem],
    ) {
        if self.profile.soundboard_gift_triggers.is_empty() {
            return;
        }
        let volume = self.profile.soundboard_volume.clamp(0.0, 1.0);
        for item in items {
            if item.kind != LiveFeedKind::Gift {
                continue;
            }
            for (i, rule) in self.profile.soundboard_gift_triggers.iter().enumerate() {
                if !gift_trigger_matches(rule, &item.gift_name, item.diamonds) {
                    continue;
                }
                let last = self.soundboard_trigger_last.get(i).copied().flatten();
                if last.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(1500)) {
                    continue;
                }
                if self.soundboard_trigger_last.len() <= i {
                    self.soundboard_trigger_last.resize(i + 1, None);
                }
                self.soundboard_trigger_last[i] = Some(std::time::Instant::now());
                play_soundboard_effect(&rule.effect, volume);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_sounds_are_valid_wav() {
        assert!(BUILTIN_SOUNDS.len() >= 12);
        for sound in BUILTIN_SOUNDS {
            if let Some(wav) = sound.wav {
                assert_eq!(&wav[0..4], b"RIFF", "{}", sound.id);
                assert_eq!(&wav[8..12], b"WAVE", "{}", sound.id);
                assert!(wav.len() > 10_000, "{}", sound.id);
            }
        }
        let laugh = synthesize_laugh_wav();
        assert_eq!(&laugh[0..4], b"RIFF");
        assert!(laugh.len() > 20_000);
    }

    #[test]
    fn gift_trigger_matching() {
        let rule = crate::obs_model::SoundboardGiftTrigger {
            enabled: true,
            gift_name: "rose".into(),
            min_coins: 10,
            effect: "tepuk-tangan".into(),
        };
        assert!(gift_trigger_matches(&rule, "Rose", 10));
        assert!(!gift_trigger_matches(&rule, "Rose", 1));
        assert!(!gift_trigger_matches(&rule, "Lion", 1000));
        let any = crate::obs_model::SoundboardGiftTrigger {
            gift_name: String::new(),
            min_coins: 100,
            ..rule.clone()
        };
        assert!(gift_trigger_matches(&any, "Lion", 100));
        let off = crate::obs_model::SoundboardGiftTrigger {
            enabled: false,
            ..rule
        };
        assert!(!gift_trigger_matches(&off, "Rose", 100));
    }
}
