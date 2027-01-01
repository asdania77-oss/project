use super::*;

/// Soundboard effects come from installed DWDA plug-in packs of ANY
/// kind that declare the "sound" capability (sounds.json + audio
/// files), never embedded in the app, so effects update by updating
/// the plug-in alone. The app is only the host: dock UI, custom user
/// sounds, gift triggers, declarative plug-in triggers, playback to
/// the default output device (captured live through Desktop Audio).
pub(in crate::app) const CUSTOM_EFFECT_PREFIX: &str = "custom:";

#[derive(Debug, Clone)]
pub(in crate::app) struct PluginSound {
    pub id: String,
    pub label: String,
    pub path: String,
}

fn load_plugin_sounds(userdata: &std::path::Path) -> Vec<PluginSound> {
    let mut out = Vec::new();
    for ext in studio_core::extensions::list_installed_extensions(userdata) {
        if !ext.present
            || !(ext.has_capability("sound") || ext.kind.eq_ignore_ascii_case("soundboard"))
        {
            continue;
        }
        let dir = studio_core::extensions::extensions_dir(userdata).join(&ext.id);
        let Ok(raw) = std::fs::read(dir.join("sounds.json")) else { continue };
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&raw) else { continue };
        let Some(items) = value.get("sounds").and_then(|v| v.as_array()) else { continue };
        for item in items {
            let (Some(id), Some(file)) = (
                item.get("id").and_then(|v| v.as_str()),
                item.get("file").and_then(|v| v.as_str()),
            ) else { continue };
            // Plain relative file names only, inside the pack folder.
            if file.contains(['/', '\\', ':']) || file.starts_with('.') {
                continue;
            }
            let path = dir.join(file);
            if !path.is_file() || out.iter().any(|s: &PluginSound| s.id == id) {
                continue;
            }
            out.push(PluginSound {
                id: id.to_string(),
                label: item
                    .get("label")
                    .and_then(|v| v.as_str())
                    .unwrap_or(id)
                    .to_string(),
                path: path.to_string_lossy().into_owned(),
            });
        }
    }
    out
}

/// Cached plug-in effects, refreshed at most every 3 seconds so
/// installing/removing/updating the plug-in shows up without restart
/// and without touching the disk every frame.
pub(in crate::app) fn plugin_sounds(userdata: &std::path::Path) -> Vec<PluginSound> {
    use std::sync::Mutex;
    static CACHE: Mutex<Option<(std::time::Instant, Vec<PluginSound>)>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, sounds)) = &*cache {
        if at.elapsed() < std::time::Duration::from_secs(3) {
            return sounds.clone();
        }
    }
    let sounds = load_plugin_sounds(userdata);
    *cache = Some((std::time::Instant::now(), sounds.clone()));
    sounds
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

/// Resolves an effect id and plays it: user replacement file first,
/// then the installed soundboard plug-in's file, then `custom:<path>`.
pub(in crate::app) fn play_soundboard_effect(
    effect: &str,
    volume: f32,
    userdata: &std::path::Path,
    overrides: &[crate::obs_model::SoundboardEffectOverride],
) {
    if let Some(path) = effect.strip_prefix(CUSTOM_EFFECT_PREFIX) {
        play_soundboard_file(path, volume);
        return;
    }
    if let Some(o) = overrides.iter().find(|o| o.effect_id == effect) {
        play_soundboard_file(&o.path, volume);
        return;
    }
    if let Some(sound) = plugin_sounds(userdata).iter().find(|s| s.id == effect) {
        play_soundboard_file(&sound.path, volume);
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


/// Common TikTok gifts (name, coins) offered in the trigger dropdown so
/// the user picks instead of typing. Values are the usual catalogue
/// prices; gifts actually seen live are listed above these with the
/// exact coin value observed.
pub(in crate::app) const KNOWN_TIKTOK_GIFTS: &[(&str, u64)] = &[
    ("Rose", 1), ("TikTok", 1), ("GG", 1), ("Ice Cream Cone", 1),
    ("Finger Heart", 5), ("Perfume", 20), ("Doughnut", 30),
    ("Paper Crane", 99), ("Sunglasses", 199), ("Heart Me", 5),
    ("Love You", 5), ("Hand Heart", 100), ("Money Gun", 500),
    ("Galaxy", 1000), ("Confetti", 100), ("Cap", 99),
    ("Boxing Gloves", 299), ("Motorcycle", 2988), ("Sports Car", 7000),
    ("Lion", 29999), ("TikTok Universe", 34999), ("Universe", 34999),
    ("Castle", 20000), ("Planet", 15000), ("Rocket", 20000),
    ("Whale", 2150), ("Corgi", 299), ("Panda Hug", 299),
    ("Music Play", 399), ("Star", 99), ("Fireworks", 1088),
    ("Private Jet", 4888), ("Yacht", 7499), ("Diamond", 2999),
    ("Crown", 1999), ("Treasure Box", 500), ("Balloon", 10),
    ("Birthday Cake", 299), ("Champagne", 299), ("Disco Ball", 1000),
];

/// Merges seen-live gifts (first, marked) with the known catalogue,
/// de-duplicated case-insensitively. Returns (name, coins, seen_live).
pub(in crate::app) fn gift_dropdown_options(
    seen: &[crate::obs_model::SoundboardSeenGift],
) -> Vec<(String, u64, bool)> {
    let mut out: Vec<(String, u64, bool)> = Vec::new();
    for g in seen {
        if !g.name.trim().is_empty()
            && !out.iter().any(|(n, _, _)| n.eq_ignore_ascii_case(&g.name))
        {
            out.push((g.name.clone(), g.coins, true));
        }
    }
    for (name, coins) in KNOWN_TIKTOK_GIFTS {
        if !out.iter().any(|(n, _, _)| n.eq_ignore_ascii_case(name)) {
            out.push((name.to_string(), *coins, false));
        }
    }
    out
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
                let userdata = userdata_dir(&self.project_root);
                let sounds = plugin_sounds(&userdata);
                if sounds.is_empty() {
                    ui.label(
                        RichText::new(
                            "🔌 Plugin Soundboard belum terpasang. Pasang di Extension Hub > Plugin DWDA > DWDA Soundboard, nanti efeknya muncul di sini. Update efek cukup update plugin-nya, tanpa update aplikasi.",
                        )
                        .color(Color32::from_rgb(0xf5, 0xc2, 0x42)),
                    );
                }
                let hidden = self.profile.soundboard_hidden_effects.clone();
                let overrides = self.profile.soundboard_effect_overrides.clone();
                let mut hide_id: Option<String> = None;
                let mut restore_id: Option<String> = None;
                let mut reset_id: Option<String> = None;
                let visible: Vec<_> = sounds
                    .iter()
                    .filter(|s| !hidden.contains(&s.id))
                    .collect();
                let cols = ((ui.available_width() / 210.0).floor() as usize).clamp(1, 3);
                egui::Grid::new("soundboard_grid")
                    .num_columns(cols)
                    .spacing([6.0, 6.0])
                    .show(ui, |ui| {
                        for (i, sound) in visible.iter().enumerate() {
                            ui.horizontal(|ui| {
                                let replaced =
                                    overrides.iter().any(|o| o.effect_id == sound.id);
                                if ui
                                    .add_sized(
                                        [146.0, 34.0],
                                        egui::Button::new(if replaced {
                                            format!("{} ✎", sound.label)
                                        } else {
                                            sound.label.clone()
                                        }),
                                    )
                                    .clicked()
                                {
                                    play_soundboard_effect(
                                        &sound.id,
                                        volume,
                                        &userdata,
                                        &overrides,
                                    );
                                }
                                if ui
                                    .button("🔁")
                                    .on_hover_text("Ganti file efek ini")
                                    .clicked()
                                {
                                    self.spawn_native_soundboard_picker_for(Some(
                                        sound.id.clone(),
                                    ));
                                }
                                if replaced
                                    && ui
                                        .button("↩")
                                        .on_hover_text("Balik ke file plugin")
                                        .clicked()
                                {
                                    reset_id = Some(sound.id.clone());
                                }
                                if ui
                                    .button("🗑")
                                    .on_hover_text("Hapus efek ini")
                                    .clicked()
                                {
                                    hide_id = Some(sound.id.clone());
                                }
                            });
                            if (i + 1) % cols == 0 {
                                ui.end_row();
                            }
                        }
                    });
                let hidden_sounds: Vec<_> =
                    sounds.iter().filter(|s| hidden.contains(&s.id)).collect();
                if !hidden_sounds.is_empty() {
                    ui.label(RichText::new("Efek dihapus:").small().weak());
                    for sound in hidden_sounds {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&sound.label).small().weak());
                            if ui.button("↩ Munculkan lagi").clicked() {
                                restore_id = Some(sound.id.clone());
                            }
                        });
                    }
                }
                if let Some(id) = hide_id {
                    self.profile.soundboard_hidden_effects.push(id);
                    self.save_profile();
                }
                if let Some(id) = restore_id {
                    self.profile.soundboard_hidden_effects.retain(|h| h != &id);
                    self.save_profile();
                }
                if let Some(id) = reset_id {
                    self.profile
                        .soundboard_effect_overrides
                        .retain(|o| o.effect_id != id);
                    self.save_profile();
                }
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
                "Gift masuk yang cocok langsung bunyi sendiri. Pilih gift dari dropdown — ★ = pernah masuk live kamu, otomatis ketambah.",
            )
            .small()
            .weak(),
        );
        // Effect choices: builtins + custom files.
        let userdata = userdata_dir(&self.project_root);
        let mut choices: Vec<(String, String)> = plugin_sounds(&userdata)
            .iter()
            .filter(|s| !self.profile.soundboard_hidden_effects.contains(&s.id))
            .map(|s| (s.id.clone(), s.label.clone()))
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
                let gift_options = gift_dropdown_options(&self.profile.soundboard_seen_gifts);
                let selected = if rule.gift_name.trim().is_empty() {
                    "🎁 Semua gift".to_string()
                } else {
                    match gift_options
                        .iter()
                        .find(|(n, _, _)| n.eq_ignore_ascii_case(rule.gift_name.trim()))
                    {
                        Some((n, coins, seen)) => format!(
                            "{} {} — {} koin",
                            if *seen { "★" } else { "🎁" },
                            n,
                            coins
                        ),
                        None => rule.gift_name.clone(),
                    }
                };
                egui::ComboBox::from_id_salt(("sb_trigger_gift", i))
                    .selected_text(selected)
                    .width(170.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(rule.gift_name.trim().is_empty(), "🎁 Semua gift")
                            .clicked()
                        {
                            self.profile.soundboard_gift_triggers[i].gift_name = String::new();
                            self.profile.soundboard_gift_triggers[i].min_coins = 0;
                            changed = true;
                        }
                        for (name, coins, seen) in &gift_options {
                            let label = format!(
                                "{} {} — {} koin{}",
                                if *seen { "★" } else { "🎁" },
                                name,
                                coins,
                                if *seen { " (pernah masuk)" } else { "" }
                            );
                            if ui
                                .selectable_label(
                                    rule.gift_name.eq_ignore_ascii_case(name),
                                    label,
                                )
                                .clicked()
                            {
                                self.profile.soundboard_gift_triggers[i].gift_name =
                                    name.clone();
                                // Coins come from TikTok automatically.
                                self.profile.soundboard_gift_triggers[i].min_coins = *coins;
                                changed = true;
                            }
                        }
                    });
                ui.label(format!("{} koin →", rule.min_coins));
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
        // Remember every gift seen live so it appears in the dropdown.
        let mut seen_changed = false;
        for item in items {
            if item.kind != LiveFeedKind::Gift || item.gift_name.trim().is_empty() {
                continue;
            }
            match self
                .profile
                .soundboard_seen_gifts
                .iter_mut()
                .find(|g| g.name.eq_ignore_ascii_case(item.gift_name.trim()))
            {
                Some(g) => {
                    if item.diamonds > 0 && g.coins != item.diamonds {
                        g.coins = item.diamonds;
                        seen_changed = true;
                    }
                }
                None => {
                    self.profile.soundboard_seen_gifts.insert(
                        0,
                        crate::obs_model::SoundboardSeenGift {
                            name: item.gift_name.trim().to_string(),
                            coins: item.diamonds,
                        },
                    );
                    seen_changed = true;
                }
            }
        }
        self.profile.soundboard_seen_gifts.truncate(60);
        if seen_changed {
            self.save_profile();
        }
        let volume = self.profile.soundboard_volume.clamp(0.0, 1.0);
        // Declarative triggers declared by any installed plug-in
        // (manifest "triggers"): fire on gift/chat/follow/share/join/
        // like/subscribe events, no app update needed for new plug-ins.
        fire_plugin_triggers(items, volume, &userdata_dir(&self.project_root));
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
                play_soundboard_effect(
                    &rule.effect,
                    volume,
                    &userdata_dir(&self.project_root),
                    &self.profile.soundboard_effect_overrides,
                );
            }
        }
    }
}

/// Live-feed kind -> declarative trigger event name.
fn trigger_event_name(kind: LiveFeedKind) -> Option<&'static str> {
    match kind {
        LiveFeedKind::Gift => Some("gift"),
        LiveFeedKind::Chat | LiveFeedKind::HostChat => Some("chat"),
        LiveFeedKind::Follow => Some("follow"),
        LiveFeedKind::Share => Some("share"),
        LiveFeedKind::Join => Some("join"),
        LiveFeedKind::Like => Some("like"),
        LiveFeedKind::Subscribe => Some("subscribe"),
        LiveFeedKind::System => None,
    }
}

fn plugin_trigger_matches(
    trigger: &studio_core::extensions::PluginTrigger,
    item: &crate::obs_model::LiveFeedItem,
) -> bool {
    let Some(event) = trigger_event_name(item.kind) else {
        return false;
    };
    if trigger.event != "*" && trigger.event != event {
        return false;
    }
    if event == "gift" {
        if item.diamonds < trigger.min_coins {
            return false;
        }
        let needle = trigger.gift.trim().to_ascii_lowercase();
        if !needle.is_empty() && !item.gift_name.to_ascii_lowercase().contains(&needle) {
            return false;
        }
    }
    true
}

fn fire_plugin_triggers(
    items: &[crate::obs_model::LiveFeedItem],
    volume: f32,
    userdata: &std::path::Path,
) {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static LAST: Mutex<Option<HashMap<String, std::time::Instant>>> = Mutex::new(None);
    let exts: Vec<_> = studio_core::extensions::list_installed_extensions(userdata)
        .into_iter()
        .filter(|e| e.present && !e.triggers.is_empty())
        .collect();
    if exts.is_empty() {
        return;
    }
    for item in items {
        for ext in &exts {
            for (i, trigger) in ext.triggers.iter().enumerate() {
                if trigger.sound.is_empty() || !plugin_trigger_matches(trigger, item) {
                    continue;
                }
                let key = format!("{}#{i}", ext.id);
                {
                    let mut guard = LAST.lock().unwrap_or_else(|e| e.into_inner());
                    let map = guard.get_or_insert_with(HashMap::new);
                    if map
                        .get(&key)
                        .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(1500))
                    {
                        continue;
                    }
                    map.insert(key, std::time::Instant::now());
                }
                // Sound = effect id from sounds.json, or a relative
                // audio file inside the plug-in pack.
                if trigger.sound.contains('/') || trigger.sound.contains('.') {
                    let path = studio_core::extensions::extensions_dir(userdata)
                        .join(&ext.id)
                        .join(&trigger.sound);
                    if path.is_file() {
                        play_soundboard_file(&path.to_string_lossy(), volume);
                        continue;
                    }
                }
                play_soundboard_effect(&trigger.sound, volume, userdata, &[]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_sounds_load_from_pack() {
        let dir = std::env::temp_dir().join(format!("sb-plugin-test-{}", std::process::id()));
        let pack = dir.join("extensions").join("dwda-soundboard");
        std::fs::create_dir_all(&pack).unwrap();
        std::fs::write(pack.join("tepuk.wav"), b"RIFFxxxxWAVE").unwrap();
        std::fs::write(
            pack.join("sounds.json"),
            br#"{"sounds":[{"id":"tepuk","label":"Tepuk","file":"tepuk.wav"},{"id":"jahat","label":"X","file":"../evil.wav"}]}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("extensions").join("installed.json"),
            br#"{"extensions":[{"id":"dwda-soundboard","name":"DWDA Soundboard","kind":"soundboard","source":"test","installed_unix":0,"file_count":2,"total_bytes":1,"zip_md5":""}]}"#,
        )
        .unwrap();
        let sounds = load_plugin_sounds(&dir);
        assert_eq!(sounds.len(), 1);
        assert_eq!(sounds[0].id, "tepuk");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn plugin_trigger_matching_any_event() {
        let item = |kind: LiveFeedKind, gift: &str, diamonds: u64| {
            crate::obs_model::LiveFeedItem {
                id: String::new(),
                kind,
                user_id: String::new(),
                username: String::new(),
                display_id: String::new(),
                text: String::new(),
                gift_id: String::new(),
                gift_name: gift.into(),
                group_id: String::new(),
                count: 1,
                diamonds,
                repeat_end: false,
                avatar_url: String::new(),
                avatar_fallback_urls: Vec::new(),
                is_follower: false,
                badge_level: 0,
                fan_tier: String::new(),
            }
        };
        let gift = studio_core::extensions::PluginTrigger {
            event: "gift".into(),
            gift: "rose".into(),
            min_coins: 1,
            sound: "ding".into(),
        };
        assert!(plugin_trigger_matches(&gift, &item(LiveFeedKind::Gift, "Rose", 1)));
        assert!(!plugin_trigger_matches(&gift, &item(LiveFeedKind::Chat, "", 0)));
        let follow = studio_core::extensions::PluginTrigger {
            event: "follow".into(),
            gift: String::new(),
            min_coins: 0,
            sound: "pop.wav".into(),
        };
        assert!(plugin_trigger_matches(&follow, &item(LiveFeedKind::Follow, "", 0)));
        assert!(!plugin_trigger_matches(&follow, &item(LiveFeedKind::Share, "", 0)));
    }

    #[test]
    fn gift_dropdown_seen_first_no_dupes() {
        let seen = vec![
            crate::obs_model::SoundboardSeenGift { name: "rose".into(), coins: 1 },
            crate::obs_model::SoundboardSeenGift { name: "Gift Aneh".into(), coins: 42 },
        ];
        let opts = gift_dropdown_options(&seen);
        assert_eq!(opts[0].0, "rose");
        assert!(opts[0].2);
        assert_eq!(opts[1].0, "Gift Aneh");
        assert_eq!(opts.iter().filter(|(n, _, _)| n.eq_ignore_ascii_case("rose")).count(), 1);
        assert!(opts.iter().any(|(n, c, _)| n == "Lion" && *c == 29999));
        assert!(opts.len() >= 30);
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
