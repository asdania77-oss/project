use crate::obs_icons::{ObsIcon, paint_icon};
use crate::obs_model::{
    AudioChannelKind, LayerKind, ObsAudioChannel, db_to_meter_fraction, fader_value_from_x,
    linear_peak_to_db,
};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
};

pub const OBS_BLUE_ACCENT: Color32 = Color32::from_rgb(58, 102, 214); // #3A66D6
pub const OBS_BLUE_SELECTED: Color32 = Color32::from_rgb(47, 84, 184); // #2F54B8

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioMenuAction {
    ToggleLockVolume,
    UnhideAll,
    Hide,
    Rename,
    CopyFilters,
    PasteFilters,
    ToggleVerticalLayout,
    OpenFilters,
    OpenProperties,
    OpenAdvancedAudioProperties,
    Remove,
}

/// One installed overlay plug-in offered in the Sources menu. Clicking it
/// adds it to the active scene immediately as a Browser layer pointing at
/// the app's local overlay endpoint (no modal).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayPluginChoice {
    pub id: String,
    pub name: String,
    pub entry: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddSourceChoice {
    Layer(LayerKind),
    Audio(AudioChannelKind),
    PluginOverlay(OverlayPluginChoice),
    /// Built-in gift goal overlay (animated bar via the DWDA overlay
    /// pack when installed, auto-updating text overlay otherwise).
    GiftGoal,
    /// Built-in Top 3 gifters overlay.
    TopGifters,
    /// Aktivitas Live: rolling side list of every live event
    /// (chat/gift/follow/share/repost/join/like) via the DWDA pack.
    Activity,
    /// One DWDA pack overlay per layer ("alert" | "topgifter" |
    /// "chat" | "ticker" | "branding"), sized to its own content.
    PackOverlay(&'static str),
    /// Tombol ⚙ di item plugin menu Sources: pasang layer-nya klo
    /// belum ada (tanpa dobel), lalu buka Pengaturan layer itu.
    /// Jalur utama tetap klik kanan layer di scene.
    PluginProperties(Box<AddSourceChoice>),
}

pub fn source_add_menu_label(choice: &AddSourceChoice) -> &'static str {
    match choice {
        AddSourceChoice::Layer(LayerKind::Camera) => "Camera / Capture Card",
        AddSourceChoice::Layer(LayerKind::MobileCast) => "Mobile Cast (USB / AirPlay)",
        AddSourceChoice::Layer(k) => k.obs_name(),
        AddSourceChoice::Audio(AudioChannelKind::Mic) => "Audio Input Capture (Microphone)",
        AddSourceChoice::Audio(AudioChannelKind::Speaker) => "Audio Output Capture (Desktop)",
        AddSourceChoice::Audio(AudioChannelKind::App) => "App Audio Capture",
        AddSourceChoice::PluginOverlay(_) => "Plugin Overlay",
        AddSourceChoice::GiftGoal => "Target Gift",
        AddSourceChoice::TopGifters => "Top 3 Pemberi Hadiah",
        AddSourceChoice::Activity => "Aktivitas Live",
        AddSourceChoice::PackOverlay("alert") => "Alert Gift/Follow/Share",
        AddSourceChoice::PackOverlay("topgifter") => "Top Gifter",
        AddSourceChoice::PackOverlay("chat") => "Chat Overlay",
        AddSourceChoice::PackOverlay("ticker") => "Tulisan Berjalan",
        AddSourceChoice::PackOverlay("branding") => "Branding Roda Teks",
        AddSourceChoice::PackOverlay(_) => "Plugin Overlay",
        AddSourceChoice::PluginProperties(inner) => source_add_menu_label(inner),
    }
}

fn source_add_menu_keywords(choice: &AddSourceChoice) -> &'static [&'static str] {
    match choice {
        AddSourceChoice::Layer(LayerKind::Camera) => &[
            "capture", "card", "hdmi", "elgato", "webcam", "camera", "video",
        ],
        AddSourceChoice::Layer(LayerKind::MobileCast) => &[
            "usb",
            "mirror",
            "mirroring",
            "iphone",
            "ios",
            "android",
            "airplay",
            "phone",
            "hp",
            "cast",
            "casting",
            "mobile",
        ],
        _ => &[],
    }
}

pub fn source_add_menu_visible(
    choice: &AddSourceChoice,
    available: impl Fn(LayerKind) -> bool,
) -> bool {
    match choice {
        AddSourceChoice::Layer(LayerKind::MobileCast | LayerKind::Camera) => true,
        AddSourceChoice::Layer(kind) => available(*kind),
        AddSourceChoice::Audio(_) => true,
        AddSourceChoice::PluginOverlay(_) => true,
        AddSourceChoice::GiftGoal | AddSourceChoice::TopGifters | AddSourceChoice::Activity => true,
        AddSourceChoice::PackOverlay(_) => true,
        AddSourceChoice::PluginProperties(_) => true,
    }
}

/// PLUGIN DWDA section (built-in DWDA overlays + installed plug-ins of any kind with an entry page)
/// only exists while an overlay plug-in is installed. Removing the pack
/// in Extension Hub must remove the whole list from Sources.
pub fn plugin_overlay_section_visible(installed_overlay_plugins: usize) -> bool {
    installed_overlay_plugins > 0
}

pub fn source_add_menu_matches(choice: &AddSourceChoice, section: &str, query: &str) -> bool {
    let filter = query.trim().to_ascii_lowercase();
    if filter.is_empty() {
        return true;
    }
    let label = match choice {
        AddSourceChoice::PluginOverlay(plugin) => plugin.name.to_ascii_lowercase(),
        AddSourceChoice::PluginProperties(inner) => match inner.as_ref() {
            AddSourceChoice::PluginOverlay(plugin) => plugin.name.to_ascii_lowercase(),
            _ => source_add_menu_label(choice).to_ascii_lowercase(),
        },
        _ => source_add_menu_label(choice).to_ascii_lowercase(),
    };
    let section_lower = section.to_ascii_lowercase();
    let keywords = source_add_menu_keywords(choice);
    filter.split_whitespace().all(|token| {
        label.contains(token)
            || section_lower.contains(token)
            || keywords.iter().any(|kw| kw.contains(token))
    })
}

/// Tombol ⚙ kecil di kanan baris item plugin menu Sources.
/// True klo diklik (klik baris utama harus diabaikan frame itu).
fn plugin_row_gear(ui: &mut egui::Ui, row: Rect, id: egui::Id) -> bool {
    let gear_rect = Rect::from_min_size(
        Pos2::new(row.max.x - 26.0, row.center().y - 11.0),
        Vec2::splat(22.0),
    );
    let resp = ui
        .interact(gear_rect, id.with("plugin_gear"), Sense::click())
        .on_hover_text("⚙ Pengaturan (Properties) plugin ini");
    if resp.hovered() {
        ui.painter()
            .rect_filled(gear_rect, CornerRadius::same(4), OBS_BLUE_SELECTED);
    }
    paint_icon(
        ui.painter(),
        gear_rect.shrink(3.0),
        ObsIcon::Gear,
        Color32::from_gray(236),
    );
    resp.clicked()
}

pub fn sources_add_popup_menu(
    ui: &mut egui::Ui,
    available: impl Fn(LayerKind) -> bool,
    overlay_plugins: &[OverlayPluginChoice],
) -> Option<AddSourceChoice> {
    use AddSourceChoice::{Audio, Layer};
    use LayerKind::*;
    const GROUPS: &[(&str, &[AddSourceChoice])] = &[
        (
            "CAPTURE",
            &[
                Layer(Monitor),
                Layer(Game),
                Layer(Window),
                Layer(Camera),
                Layer(MobileCast),
            ],
        ),
        (
            "MEDIA",
            &[
                Layer(Browser),
                Layer(Image),
                Layer(ImageSlideshow),
                Layer(Media),
                Layer(Text),
                Layer(Color),
            ],
        ),
        ("LIVE WIDGETS", &[Layer(AlertBox), Layer(ViewerWishes)]),
        (
            "AUDIO",
            &[
                Audio(AudioChannelKind::Mic),
                Audio(AudioChannelKind::Speaker),
                Audio(AudioChannelKind::App),
            ],
        ),
        ("ORGANIZE", &[Layer(Group), Layer(NestedScene)]),
    ];
    let id = ui.make_persistent_id("source_search");
    let frame = ui.ctx().cumulative_pass_nr();
    let (last, mut query) = ui
        .data_mut(|d| d.remove_temp::<(u64, String)>(id))
        .unwrap_or_default();
    if last + 1 < frame {
        query.clear();
    }
    ui.set_width(272.0);
    ui.spacing_mut().item_spacing.y = 1.0;
    ui.add(
        egui::TextEdit::singleline(&mut query)
            .hint_text("Search sources...")
            .desired_width(f32::INFINITY),
    );
    let mut picked = None;
    let filter = query.trim().to_ascii_lowercase();
    egui::ScrollArea::vertical()
        .max_height(370.0)
        .min_scrolled_height(370.0)
        .show(ui, |ui| {
            let mut any = false;
            for &(section, items) in GROUPS {
                let mut header = false;
                for choice in items {
                    if !source_add_menu_visible(choice, &available) {
                        continue;
                    }
                    let icon = match choice {
                        Layer(k) => ObsIcon::for_layer(*k),
                        Audio(AudioChannelKind::Mic) => ObsIcon::Mic,
                        Audio(AudioChannelKind::Speaker) => ObsIcon::SpeakerOn,
                        Audio(AudioChannelKind::App) => ObsIcon::AppAudio,
                        AddSourceChoice::PluginOverlay(_)
                        | AddSourceChoice::GiftGoal
                        | AddSourceChoice::TopGifters
                        | AddSourceChoice::Activity
                        | AddSourceChoice::PackOverlay(_)
                        | AddSourceChoice::PluginProperties(_) => ObsIcon::for_layer(Browser),
                    };
                    let label = source_add_menu_label(choice);
                    if !source_add_menu_matches(choice, section, &filter) {
                        continue;
                    }
                    if !header {
                        ui.add_space(5.0);
                        ui.label(
                            egui::RichText::new(section)
                                .size(10.5)
                                .strong()
                                .color(Color32::from_rgb(151, 175, 218)),
                        );
                        header = true;
                        any = true;
                    }
                    let needs_install = matches!(choice, Layer(MobileCast) | Layer(Camera))
                        && match choice {
                            Layer(k) => !available(*k),
                            _ => false,
                        };
                    let (r, resp) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::click());
                    let highlighted = resp.hovered() || resp.has_focus();
                    if highlighted {
                        ui.painter()
                            .rect_filled(r, CornerRadius::same(3), OBS_BLUE_SELECTED);
                    }
                    let fg = Color32::from_gray(236);
                    paint_icon(
                        ui.painter(),
                        Rect::from_center_size(
                            Pos2::new(r.left() + 14.0, r.center().y),
                            Vec2::splat(16.0),
                        ),
                        icon,
                        fg,
                    );
                    ui.painter().text(
                        Pos2::new(r.left() + 30.0, r.center().y),
                        Align2::LEFT_CENTER,
                        label,
                        FontId::proportional(12.5),
                        fg,
                    );
                    if needs_install {
                        let pill_fg = if highlighted {
                            Color32::WHITE
                        } else {
                            Color32::from_rgb(172, 204, 255)
                        };
                        let galley = ui.painter().layout_no_wrap(
                            "Install".to_string(),
                            FontId::proportional(10.0),
                            pill_fg,
                        );
                        let pill_w = galley.size().x + 12.0;
                        let pill_rect = Rect::from_center_size(
                            Pos2::new(r.right() - pill_w * 0.5 - 6.0, r.center().y),
                            Vec2::new(pill_w, 16.0),
                        );
                        let (pill_bg, pill_border) = if highlighted {
                            (
                                Color32::from_rgba_unmultiplied(15, 23, 42, 170),
                                Color32::from_rgba_unmultiplied(214, 230, 255, 185),
                            )
                        } else {
                            (
                                Color32::from_rgb(28, 39, 60),
                                Color32::from_rgb(66, 98, 156),
                            )
                        };
                        ui.painter().rect(
                            pill_rect,
                            CornerRadius::same(8),
                            pill_bg,
                            Stroke::new(1.0_f32, pill_border),
                            StrokeKind::Inside,
                        );
                        ui.painter().galley(
                            Pos2::new(
                                pill_rect.center().x - galley.size().x * 0.5,
                                pill_rect.center().y - galley.size().y * 0.5,
                            ),
                            galley,
                            pill_fg,
                        );
                    }
                    let resp = if needs_install {
                        resp.on_hover_text("Install in Extension Hub")
                    } else {
                        resp
                    };
                    if resp.clicked() {
                        picked = Some(choice.clone());
                        ui.close_menu();
                    }
                }
            }
            // Installed overlay plug-ins: one click drops the plug-in into
            // the active scene as a Browser layer (no modal).
            {
                let section = "PLUGIN DWDA";
                let visible_plugins: Vec<&OverlayPluginChoice> = overlay_plugins
                    .iter()
                    .filter(|plugin| {
                        source_add_menu_matches(
                            &AddSourceChoice::PluginOverlay((*plugin).clone()),
                            section,
                            &filter,
                        )
                    })
                    .collect();
                if !plugin_overlay_section_visible(overlay_plugins.len()) {
                    // No overlay plug-in installed (e.g. pack removed in
                    // Extension Hub): hide the whole overlay list, leave
                    // only a hint where to install one.
                    if filter.is_empty()
                        || "plugin overlay extension hub pasang"
                            .split_whitespace()
                            .any(|w| w.contains(filter.as_str()))
                    {
                        ui.add_space(5.0);
                        ui.label(
                            egui::RichText::new(section)
                                .size(10.5)
                                .strong()
                                .color(Color32::from_rgb(151, 175, 218)),
                        );
                        ui.weak("Pasang plugin DWDA di Extension Hub.");
                        any = true;
                    }
                } else if !visible_plugins.is_empty()
                    || filter.is_empty()
                    || source_add_menu_matches(&AddSourceChoice::GiftGoal, section, &filter)
                    || source_add_menu_matches(&AddSourceChoice::TopGifters, section, &filter)
                    || source_add_menu_matches(&AddSourceChoice::Activity, section, &filter)
                    || source_add_menu_matches(
                        &AddSourceChoice::PackOverlay("alert"),
                        section,
                        &filter,
                    )
                {
                    ui.add_space(5.0);
                    ui.label(
                        egui::RichText::new(section)
                            .size(10.5)
                            .strong()
                            .color(Color32::from_rgb(151, 175, 218)),
                    );
                    any = true;
                    // Built-in DWDA overlays: only while a plug-in is installed.
                    for (choice, label, hint) in [
                        (
                            AddSourceChoice::GiftGoal,
                            "Target Gift",
                            "Overlay target hadiah: klik langsung masuk scene, atur target di Properties-nya",
                        ),
                        (
                            AddSourceChoice::TopGifters,
                            "Top 3 Pemberi Hadiah",
                            "Podium 3 pemberi hadiah teratas bermahkota + avatar asli: klik langsung masuk scene",
                        ),
                        (
                            AddSourceChoice::Activity,
                            "Aktivitas Live",
                            "Balok-balok 3D ngeroll kayak roda di samping: komen, gift, follow, share, repost, bergabung, tap-tap + avatar: klik langsung masuk scene",
                        ),
                        (
                            AddSourceChoice::PackOverlay("alert"),
                            "Alert Gift/Follow/Share",
                            "Alert beranimasi tiap gift/follow/share masuk: klik langsung masuk scene, ukuran pas isinya",
                        ),
                        (
                            AddSourceChoice::PackOverlay("topgifter"),
                            "Top Gifter",
                            "Papan pemberi hadiah teratas: klik langsung masuk scene, ukuran pas isinya",
                        ),
                        (
                            AddSourceChoice::PackOverlay("chat"),
                            "Chat Overlay",
                            "Komentar penonton tampil di layar: klik langsung masuk scene, ukuran pas isinya",
                        ),
                        (
                            AddSourceChoice::PackOverlay("ticker"),
                            "Tulisan Berjalan",
                            "Tulisan pengumuman berjalan di bawah: klik langsung masuk scene, ukuran pas isinya",
                        ),
                        (
                            AddSourceChoice::PackOverlay("branding"),
                            "Branding Roda Teks",
                            "Teks branding berputar kayak roda, yang di tengah menyala besar: klik langsung masuk scene, teksnya bisa diedit di Properties",
                        ),
                    ] {
                        if !source_add_menu_matches(&choice, section, &filter) {
                            continue;
                        }
                        let (r, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 24.0),
                            Sense::click(),
                        );
                        if resp.hovered() || resp.has_focus() {
                            ui.painter()
                                .rect_filled(r, CornerRadius::same(3), OBS_BLUE_SELECTED);
                        }
                        let fg = Color32::from_gray(236);
                        paint_icon(
                            ui.painter(),
                            Rect::from_center_size(
                                Pos2::new(r.left() + 14.0, r.center().y),
                                Vec2::splat(16.0),
                            ),
                            ObsIcon::for_layer(Browser),
                            fg,
                        );
                        ui.painter().text(
                            Pos2::new(r.left() + 30.0, r.center().y),
                            Align2::LEFT_CENTER,
                            label,
                            FontId::proportional(12.5),
                            fg,
                        );
                        if plugin_row_gear(ui, r, resp.id) {
                            picked = Some(AddSourceChoice::PluginProperties(Box::new(
                                choice,
                            )));
                            ui.close_menu();
                        } else if resp.on_hover_text(hint).clicked() {
                            picked = Some(choice);
                            ui.close_menu();
                        }
                    }
                    if visible_plugins.is_empty() {
                        ui.weak("Plugin lain: pasang di Extension Hub.");
                    }
                    for plugin in visible_plugins {
                        let (r, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 24.0),
                            Sense::click(),
                        );
                        if resp.hovered() || resp.has_focus() {
                            ui.painter()
                                .rect_filled(r, CornerRadius::same(3), OBS_BLUE_SELECTED);
                        }
                        let fg = Color32::from_gray(236);
                        paint_icon(
                            ui.painter(),
                            Rect::from_center_size(
                                Pos2::new(r.left() + 14.0, r.center().y),
                                Vec2::splat(16.0),
                            ),
                            ObsIcon::for_layer(Browser),
                            fg,
                        );
                        ui.painter().text(
                            Pos2::new(r.left() + 30.0, r.center().y),
                            Align2::LEFT_CENTER,
                            &plugin.name,
                            FontId::proportional(12.5),
                            fg,
                        );
                        if plugin_row_gear(ui, r, resp.id) {
                            picked = Some(AddSourceChoice::PluginProperties(Box::new(
                                AddSourceChoice::PluginOverlay(plugin.clone()),
                            )));
                            ui.close_menu();
                        } else if resp
                            .on_hover_text(
                                "Klik: langsung masuk scene aktif · Klik kanan layer-nya di scene buat menu Pengaturan/Hapus",
                            )
                            .clicked()
                        {
                            picked = Some(AddSourceChoice::PluginOverlay(plugin.clone()));
                            ui.close_menu();
                        }
                    }
                }
            }
            if !any {
                ui.add_space(8.0);
                ui.weak("No matching sources");
            }
        });
    if picked.is_none() {
        ui.data_mut(|d| d.insert_temp(id, (frame, query)));
    }
    picked
}

/// Renders the OBS Audio Mixer `⋮` context menu matching the reference screenshot.
pub fn audio_dots_menu_items(
    ui: &mut egui::Ui,
    ch: &ObsAudioChannel,
    has_filter_clipboard: bool,
    hidden_count: usize,
    vertical_layout: bool,
) -> Option<AudioMenuAction> {
    ui.set_min_width(218.0);
    let mut picked = None;

    let item = |ui: &mut egui::Ui, label: &str, enabled: bool, checked: Option<bool>| -> bool {
        let clicked = if let Some(mut on) = checked {
            ui.add_enabled(enabled, egui::Checkbox::new(&mut on, label))
                .changed()
        } else {
            let btn = egui::Button::new(egui::RichText::new(label).size(12.0))
                .min_size(Vec2::new(ui.available_width(), 24.0));
            ui.add_enabled(enabled, btn).clicked()
        };
        if clicked {
            ui.close_menu();
        }
        clicked
    };

    if item(ui, "Lock Volume", true, Some(ch.locked)) {
        picked = Some(AudioMenuAction::ToggleLockVolume);
    }
    ui.separator();
    if item(ui, "Unhide All", hidden_count > 0, None) {
        picked = Some(AudioMenuAction::UnhideAll);
    }
    if item(ui, "Hide", true, None) {
        picked = Some(AudioMenuAction::Hide);
    }
    if item(ui, "Rename...", true, None) {
        picked = Some(AudioMenuAction::Rename);
    }
    ui.separator();
    if item(ui, "Copy Filters", true, None) {
        picked = Some(AudioMenuAction::CopyFilters);
    }
    if item(ui, "Paste Filters", has_filter_clipboard, None) {
        picked = Some(AudioMenuAction::PasteFilters);
    }
    ui.separator();
    if item(ui, "Vertical Layout", true, Some(vertical_layout)) {
        picked = Some(AudioMenuAction::ToggleVerticalLayout);
    }
    ui.separator();
    if item(ui, "Filters (Noise Suppression)", true, None) {
        picked = Some(AudioMenuAction::OpenFilters);
    }
    if item(ui, "Properties (Select Device)", true, None) {
        picked = Some(AudioMenuAction::OpenProperties);
    }
    if item(ui, "Advanced Audio Properties", true, None) {
        picked = Some(AudioMenuAction::OpenAdvancedAudioProperties);
    }
    ui.separator();
    if item(ui, "Remove", true, None) {
        picked = Some(AudioMenuAction::Remove);
    }

    picked
}

/// Calibrated OBS stereo peak meter (-60 dB .. 0 dB) with green / amber / red zones and dB ruler.
pub fn paint_obs_db_meter_horizontal(
    ui: &mut egui::Ui,
    left_peak: f32,
    right_peak: f32,
    muted: bool,
) {
    let w = ui.available_width().max(80.0);
    let total_h = 22.0_f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, total_h), Sense::hover());
    let painter = ui.painter();

    let bar_h = 4.0_f32;
    let l_rect = Rect::from_min_max(
        Pos2::new(rect.min.x, rect.min.y + 1.0),
        Pos2::new(rect.max.x, rect.min.y + 1.0 + bar_h),
    );
    let r_rect = Rect::from_min_max(
        Pos2::new(rect.min.x, rect.min.y + 6.0),
        Pos2::new(rect.max.x, rect.min.y + 6.0 + bar_h),
    );

    let l_frac = if muted {
        0.0
    } else {
        db_to_meter_fraction(linear_peak_to_db(left_peak))
    };
    let r_frac = if muted {
        0.0
    } else {
        db_to_meter_fraction(linear_peak_to_db(right_peak))
    };

    // OBS dB band boundaries: -60..-20 (0..0.667) green, -20..-9 (0.667..0.85) amber, -9..0 (0.85..1.0) red
    let bands: [(f32, f32, Color32, Color32); 3] = [
        (
            0.0,
            40.0 / 60.0,
            Color32::from_rgb(38, 127, 60),
            Color32::from_rgb(20, 56, 30),
        ),
        (
            40.0 / 60.0,
            51.0 / 60.0,
            Color32::from_rgb(176, 134, 24),
            Color32::from_rgb(66, 54, 18),
        ),
        (
            51.0 / 60.0,
            1.0,
            Color32::from_rgb(186, 40, 44),
            Color32::from_rgb(70, 22, 26),
        ),
    ];

    for (bar_rect, frac) in [(l_rect, l_frac), (r_rect, r_frac)] {
        let bw = bar_rect.width();
        for (b0, b1, lit, dim) in bands {
            let x0 = bar_rect.min.x + bw * b0;
            let x1 = bar_rect.min.x + bw * b1;
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x0, bar_rect.min.y), Pos2::new(x1, bar_rect.max.y)),
                CornerRadius::ZERO,
                dim,
            );
            if frac > b0 {
                let fill_end = bar_rect.min.x + bw * frac.min(b1);
                painter.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(x0, bar_rect.min.y),
                        Pos2::new(fill_end, bar_rect.max.y),
                    ),
                    CornerRadius::ZERO,
                    lit,
                );
            }
        }
    }

    // Calibrated numeric dB ruler underneath (-60 to 0)
    let tick_y = rect.min.y + 11.0;
    let label_y = rect.min.y + 17.5;
    let ticks: &[i32] = if w >= 210.0 {
        &[-60, -55, -50, -45, -40, -35, -30, -25, -20, -15, -10, -5, 0]
    } else if w >= 130.0 {
        &[-60, -50, -40, -30, -20, -10, 0]
    } else {
        &[-60, -40, -20, 0]
    };
    let tick_col = Color32::from_rgb(110, 122, 142);
    for &db in ticks {
        let t = ((db + 60) as f32) / 60.0;
        let x = rect.min.x + w * t;
        painter.line_segment(
            [Pos2::new(x, tick_y), Pos2::new(x, tick_y + 2.5)],
            Stroke::new(1.0_f32, tick_col),
        );
        let align = if db == -60 {
            Align2::LEFT_CENTER
        } else if db == 0 {
            Align2::RIGHT_CENTER
        } else {
            Align2::CENTER_CENTER
        };
        painter.text(
            Pos2::new(x, label_y),
            align,
            db.to_string(),
            FontId::proportional(8.5),
            tick_col,
        );
    }
}

/// Calibrated OBS vertical stereo meter (-60..0 dB) for Vertical Mixer Layout.
pub fn paint_obs_db_meter_vertical(
    ui: &mut egui::Ui,
    height: f32,
    left_peak: f32,
    right_peak: f32,
    muted: bool,
) {
    let w = 16.0_f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, height.max(48.0)), Sense::hover());
    let painter = ui.painter();

    let l_rect = Rect::from_min_max(
        Pos2::new(rect.min.x + 1.0, rect.min.y),
        Pos2::new(rect.min.x + 7.0, rect.max.y),
    );
    let r_rect = Rect::from_min_max(
        Pos2::new(rect.min.x + 9.0, rect.min.y),
        Pos2::new(rect.min.x + 15.0, rect.max.y),
    );
    let l_frac = if muted {
        0.0
    } else {
        db_to_meter_fraction(linear_peak_to_db(left_peak))
    };
    let r_frac = if muted {
        0.0
    } else {
        db_to_meter_fraction(linear_peak_to_db(right_peak))
    };

    let bands: [(f32, f32, Color32, Color32); 3] = [
        (
            0.0,
            40.0 / 60.0,
            Color32::from_rgb(38, 127, 60),
            Color32::from_rgb(20, 56, 30),
        ),
        (
            40.0 / 60.0,
            51.0 / 60.0,
            Color32::from_rgb(176, 134, 24),
            Color32::from_rgb(66, 54, 18),
        ),
        (
            51.0 / 60.0,
            1.0,
            Color32::from_rgb(186, 40, 44),
            Color32::from_rgb(70, 22, 26),
        ),
    ];

    for (bar_rect, frac) in [(l_rect, l_frac), (r_rect, r_frac)] {
        let bh = bar_rect.height();
        for (b0, b1, lit, dim) in bands {
            let y_bot = bar_rect.max.y - bh * b0;
            let y_top = bar_rect.max.y - bh * b1;
            painter.rect_filled(
                Rect::from_min_max(
                    Pos2::new(bar_rect.min.x, y_top),
                    Pos2::new(bar_rect.max.x, y_bot),
                ),
                CornerRadius::ZERO,
                dim,
            );
            if frac > b0 {
                let y_lit_top = bar_rect.max.y - bh * frac.min(b1);
                painter.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(bar_rect.min.x, y_lit_top),
                        Pos2::new(bar_rect.max.x, y_bot),
                    ),
                    CornerRadius::ZERO,
                    lit,
                );
            }
        }
    }
}

/// OBS-style horizontal volume fader with royal-blue active track, tick marks, and rounded pill thumb.
pub fn obs_horizontal_fader(
    ui: &mut egui::Ui,
    volume: &mut f32,
    muted: bool,
    locked: bool,
) -> bool {
    let sense = if locked {
        Sense::hover()
    } else {
        Sense::click_and_drag()
    };
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width().max(48.0), 18.0), sense);
    let thumb_w = 14.0_f32;
    let thumb_h = 9.0_f32;
    let x0 = rect.min.x + thumb_w * 0.5;
    let x1 = (rect.max.x - thumb_w * 0.5).max(x0 + 12.0);
    let mut changed = false;

    if !locked {
        if resp.double_clicked() {
            changed = (*volume - 1.0).abs() > f32::EPSILON;
            *volume = 1.0;
        } else if (resp.dragged() || resp.clicked() || resp.drag_started())
            && let Some(p) = resp.interact_pointer_pos()
        {
            let v = fader_value_from_x(p.x, x0, x1);
            if (v - *volume).abs() > f32::EPSILON {
                *volume = v;
                changed = true;
            }
        }
    }

    let painter = ui.painter();
    let cy = rect.center().y;
    // Subtle tick marks matching OBS fader rail
    let tick_col = Color32::from_rgb(76, 88, 110);
    for i in 0..=8 {
        let tx = x0 + (x1 - x0) * (i as f32 / 8.0);
        let th = if i == 4 { 5.5 } else { 3.5 };
        painter.line_segment(
            [Pos2::new(tx, cy - th), Pos2::new(tx, cy + th)],
            Stroke::new(1.0_f32, tick_col),
        );
    }

    let rail = Rect::from_min_max(Pos2::new(x0, cy - 1.75), Pos2::new(x1, cy + 1.75));
    painter.rect_filled(rail, CornerRadius::same(2), Color32::from_rgb(48, 57, 74));

    let t = (*volume / 2.0).clamp(0.0, 1.0);
    let kx = x0 + (x1 - x0) * t;
    let fill_col = if muted || locked {
        Color32::from_rgb(90, 102, 122)
    } else {
        OBS_BLUE_ACCENT
    };
    painter.rect_filled(
        Rect::from_min_max(rail.min, Pos2::new(kx, rail.max.y)),
        CornerRadius::same(2),
        fill_col,
    );

    let thumb_rect = Rect::from_center_size(Pos2::new(kx, cy), Vec2::new(thumb_w, thumb_h));
    let thumb_fill = if locked {
        Color32::from_rgb(120, 130, 146)
    } else if resp.hovered() || resp.dragged() {
        Color32::WHITE
    } else {
        Color32::from_rgb(232, 237, 245)
    };
    painter.rect(
        thumb_rect,
        CornerRadius::same(4),
        thumb_fill,
        Stroke::new(1.0_f32, Color32::from_rgb(20, 24, 34)),
        StrokeKind::Outside,
    );

    if locked {
        resp.on_hover_text("Volume locked");
    } else {
        resp.on_hover_text(format!(
            "{}% (double-click: 100%)",
            (*volume * 100.0).round() as i32
        ));
    }
    changed
}

/// Vertical volume fader for OBS Vertical Mixer Layout.
pub fn obs_vertical_fader(
    ui: &mut egui::Ui,
    height: f32,
    volume: &mut f32,
    muted: bool,
    locked: bool,
) -> bool {
    let sense = if locked {
        Sense::hover()
    } else {
        Sense::click_and_drag()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(20.0, height.max(48.0)), sense);
    let y_top = rect.min.y + 6.0;
    let y_bot = (rect.max.y - 6.0).max(y_top + 12.0);
    let mut changed = false;

    if !locked {
        if resp.double_clicked() {
            changed = (*volume - 1.0).abs() > f32::EPSILON;
            *volume = 1.0;
        } else if (resp.dragged() || resp.clicked() || resp.drag_started())
            && let Some(p) = resp.interact_pointer_pos()
        {
            let t = ((y_bot - p.y) / (y_bot - y_top)).clamp(0.0, 1.0);
            let v = (t * 2.0).clamp(0.0, 2.0);
            if (v - *volume).abs() > f32::EPSILON {
                *volume = v;
                changed = true;
            }
        }
    }

    let painter = ui.painter();
    let cx = rect.center().x;
    let rail = Rect::from_min_max(Pos2::new(cx - 1.75, y_top), Pos2::new(cx + 1.75, y_bot));
    painter.rect_filled(rail, CornerRadius::same(2), Color32::from_rgb(48, 57, 74));
    let t = (*volume / 2.0).clamp(0.0, 1.0);
    let ky = y_bot - (y_bot - y_top) * t;
    let fill_col = if muted || locked {
        Color32::from_rgb(90, 102, 122)
    } else {
        OBS_BLUE_ACCENT
    };
    painter.rect_filled(
        Rect::from_min_max(Pos2::new(rail.min.x, ky), rail.max),
        CornerRadius::same(2),
        fill_col,
    );
    let thumb = Rect::from_center_size(Pos2::new(cx, ky), Vec2::new(14.0, 8.0));
    painter.rect(
        thumb,
        CornerRadius::same(3),
        if locked {
            Color32::from_rgb(120, 130, 146)
        } else {
            Color32::from_rgb(236, 240, 248)
        },
        Stroke::new(1.0_f32, Color32::from_rgb(20, 24, 34)),
        StrokeKind::Outside,
    );
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_and_mobile_cast_labels_visibility_and_search_aliases() {
        let cam = AddSourceChoice::Layer(LayerKind::Camera);
        let cast = AddSourceChoice::Layer(LayerKind::MobileCast);
        let wishes = AddSourceChoice::Layer(LayerKind::ViewerWishes);

        assert_eq!(source_add_menu_label(&cam), "Camera / Capture Card");
        assert_eq!(source_add_menu_label(&cast), "Mobile Cast (USB / AirPlay)");

        assert!(source_add_menu_visible(&cam, |_| false));
        assert!(source_add_menu_visible(&cast, |_| false));
        assert!(!source_add_menu_visible(&wishes, |_| false));
        assert!(source_add_menu_visible(&wishes, |_| true));

        for q in [
            "capture",
            "card",
            "hdmi",
            "elgato",
            "webcam",
            "camera",
            "ELGATO HDMI",
        ] {
            assert!(
                source_add_menu_matches(&cam, "CAPTURE", q),
                "Camera / Capture Card should match query `{q}`"
            );
        }

        for q in [
            "usb",
            "mirror",
            "iphone",
            "android",
            "airplay",
            "phone",
            "hp",
            "cast",
            "usb hp",
            "iphone mirror",
        ] {
            assert!(
                source_add_menu_matches(&cast, "CAPTURE", q),
                "Mobile Cast should match query `{q}`"
            );
        }

        assert!(!source_add_menu_matches(&cam, "CAPTURE", "nonexistent_xyz"));

        let plugin = AddSourceChoice::PluginOverlay(OverlayPluginChoice {
            id: "gift-alert".into(),
            name: "Gift Alert".into(),
            entry: "alert.html".into(),
            width: 720,
            height: 360,
        });
        assert!(source_add_menu_visible(&plugin, |_| false));
        assert!(!plugin_overlay_section_visible(0));
        assert!(plugin_overlay_section_visible(1));
        assert!(source_add_menu_matches(&plugin, "PLUGIN DWDA", ""));
        assert!(source_add_menu_matches(&plugin, "PLUGIN DWDA", "gift"));
        assert!(source_add_menu_matches(&plugin, "PLUGIN DWDA", "plugin"));
        assert!(!source_add_menu_matches(
            &plugin,
            "PLUGIN DWDA",
            "camera"
        ));
    }

    #[test]
    fn popup_renders_install_pill_when_camera_or_mobile_cast_unavailable_and_audio_menu_labels_fit()
    {
        let ctx = egui::Context::default();
        let mut saw_mobile_cast = false;
        let mut install_pill_count = 0usize;
        let mut saw_camera_card = false;
        let mut saw_filters_noise = false;
        let mut saw_props_device = false;

        let plugins = [OverlayPluginChoice {
            id: "gift-alert".into(),
            name: "Gift Alert".into(),
            entry: "alert.html".into(),
            width: 720,
            height: 360,
        }];
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = sources_add_popup_menu(
                    ui,
                    |k| {
                        !matches!(
                            k,
                            LayerKind::Camera | LayerKind::MobileCast | LayerKind::ViewerWishes
                        )
                    },
                    &plugins,
                );
                let ch = ObsAudioChannel::default();
                let _ = audio_dots_menu_items(ui, &ch, false, 0, false);
            });
        });

        fn walk_shapes(
            shape: &egui::Shape,
            saw_mobile_cast: &mut bool,
            install_pill_count: &mut usize,
            saw_camera_card: &mut bool,
            saw_filters_noise: &mut bool,
            saw_props_device: &mut bool,
        ) {
            match shape {
                egui::Shape::Vec(v) => {
                    for s in v {
                        walk_shapes(
                            s,
                            saw_mobile_cast,
                            install_pill_count,
                            saw_camera_card,
                            saw_filters_noise,
                            saw_props_device,
                        );
                    }
                }
                egui::Shape::Text(t) => {
                    let txt = t.galley.text();
                    if txt == "Mobile Cast (USB / AirPlay)" {
                        *saw_mobile_cast = true;
                    } else if txt == "Install" {
                        *install_pill_count += 1;
                    } else if txt == "Camera / Capture Card" {
                        *saw_camera_card = true;
                    } else if txt == "Filters (Noise Suppression)" {
                        assert_eq!(t.galley.rows.len(), 1, "Filters label must not wrap");
                        *saw_filters_noise = true;
                    } else if txt == "Properties (Select Device)" {
                        assert_eq!(t.galley.rows.len(), 1, "Properties label must not wrap");
                        *saw_props_device = true;
                    }
                }
                _ => {}
            }
        }

        for clipped in &out.shapes {
            walk_shapes(
                &clipped.shape,
                &mut saw_mobile_cast,
                &mut install_pill_count,
                &mut saw_camera_card,
                &mut saw_filters_noise,
                &mut saw_props_device,
            );
        }

        assert!(saw_camera_card);
        assert!(saw_mobile_cast);
        assert_eq!(
            install_pill_count, 2,
            "both Camera / Capture Card and Mobile Cast must show Install badge when unavailable"
        );
        assert!(saw_filters_noise);
        assert!(saw_props_device);
    }
}
