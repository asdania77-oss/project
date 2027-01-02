//! Overlay plug-ins + full-canvas frames (v1.6.12).
//!
//! An installed overlay plug-in (Extension Hub pack with
//! `kind:"overlay"` and an entry page) is added to the active scene as an
//! ordinary Browser layer pointing at the app's local overlay endpoint
//! (`http://127.0.0.1:8767/overlay/<id>/<entry>`, served by
//! `sisi_server`). It drags/resizes/saves exactly like any Browser layer
//! (`mark_scene_dirty` -> `save_profile`).
//!
//! A frame is the same kind of Browser layer
//! (`.../overlay/_frame/<style-id>`), marked with `dwdaFrame` in its
//! payload, locked full-canvas and always kept on top of its scene.
//! Picking another style rewrites that same layer; "Tanpa Frame"
//! removes it.

use super::settings::sources::{BrowserSourceInput, build_browser_source_layer};
use super::*;
use crate::obs_widgets::OverlayPluginChoice;

/// Frame styles: (style-id served by sisi_server, menu label).
pub(super) const FRAME_STYLES_PORTRAIT: [(&str, &str); 6] = [
    ("neon", "Neon"),
    ("gold", "Emas"),
    ("pink", "Pink"),
    ("minimal", "Minimal"),
    ("gaming", "Gaming"),
    ("floral", "Bunga"),
];
pub(super) const FRAME_STYLES_LANDSCAPE: [(&str, &str); 6] = [
    ("neon-wide", "Neon (Landscape)"),
    ("gold-wide", "Emas (Landscape)"),
    ("pink-wide", "Pink (Landscape)"),
    ("minimal-wide", "Minimal (Landscape)"),
    ("gaming-wide", "Gaming (Landscape)"),
    ("floral-wide", "Bunga (Landscape)"),
];

fn frame_label(style_id: &str) -> String {
    FRAME_STYLES_PORTRAIT
        .iter()
        .chain(FRAME_STYLES_LANDSCAPE.iter())
        .find(|(id, _)| *id == style_id)
        .map(|(_, label)| label.to_string())
        .unwrap_or_else(|| style_id.to_string())
}

pub(super) fn frame_style_of(layer: &ObsLayer) -> Option<&str> {
    layer.payload.get("dwdaFrame").and_then(|v| v.as_str())
}

pub(super) fn is_frame_layer(layer: &ObsLayer) -> bool {
    frame_style_of(layer).is_some()
}

fn overlay_url(plugin_id: &str, entry: &str) -> String {
    // Entry paths are validated at install time (relative .html, plain
    // components); percent-encode anything outside the URL-safe set so a
    // space in a folder name still loads.
    let encoded: String = entry
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '-' | '_' | '~') {
                c.to_string()
            } else {
                c.to_string()
                    .bytes()
                    .map(|b| format!("%{b:02X}"))
                    .collect::<String>()
            }
        })
        .collect();
    format!("http://127.0.0.1:8767/overlay/{plugin_id}/{encoded}")
}

fn frame_url(style_id: &str) -> String {
    format!("http://127.0.0.1:8767/overlay/_frame/{style_id}")
}

impl StudioLiteApp {
    /// Installed source plug-ins for the Sources menu: ANY kind whose
    /// manifest declares the overlay capability (or ships an entry
    /// page), so future plug-in kinds appear without an app update.
    pub(super) fn overlay_plugin_choices(&self) -> Vec<OverlayPluginChoice> {
        self.hub
            .user_exts
            .iter()
            .filter(|ext| ext.is_source_plugin())
            .map(|ext| OverlayPluginChoice {
                id: ext.id.clone(),
                name: ext.name.clone(),
                entry: ext.entry.clone(),
                width: if ext.width == 0 { 800 } else { ext.width },
                height: if ext.height == 0 { 600 } else { ext.height },
            })
            .collect()
    }

    /// One click in Sources > PLUGIN DWDA: the plug-in lands in the
    /// active scene right away as a normal Browser layer (manifest size,
    /// centered, drag/resize on canvas, saved with the profile).
    pub(super) fn add_overlay_plugin_layer(&mut self, plugin: &OverlayPluginChoice) {
        let id = next_unique_id("browser");
        let Some(mut layer) = build_browser_source_layer(BrowserSourceInput {
            id: id.clone(),
            name: &plugin.name,
            raw_url: &overlay_url(&plugin.id, &plugin.entry),
            width: plugin.width,
            height: plugin.height,
            fps: 30,
            muted: false,
            custom_css: "",
            canvas_w: self.profile.width as f32,
            canvas_h: self.profile.height as f32,
        }) else {
            return;
        };
        if let Some(obj) = layer.payload.as_object_mut() {
            obj.insert("dwdaPlugin".into(), json!(plugin.id));
        }
        self.active_scene_mut().layers.push(layer);
        self.browser_loading_layers
            .insert(id.clone(), Instant::now());
        self.selected_layer_id = Some(id);
        self.mark_scene_dirty();
        if !self.studio_mode {
            self.trigger_scene_sync();
        }
    }

    /// Sources > PLUGIN DWDA > Target Gift. The gift goal is this
    /// app's own feature (counted locally from gift events; target +
    /// collected persist in the profile) — not an official TikTok
    /// widget. With the DWDA overlay pack installed it lands as the
    /// pack's animated goal bar (`?show=goal&goal=<target>`); without
    /// the pack it lands as the built-in auto-updating text overlay
    /// fed by the same goal data. Either way it is a normal canvas
    /// layer: drag/resize, saved with the profile, target editable in
    /// its Properties popup.
    pub(super) fn add_gift_goal_overlay(&mut self) {
        use crate::app::gift_goal::{GIFT_GOAL_OVERLAY_NAME, goal_overlay_text};
        // Already in the scene: select it instead of duplicating.
        if let Some(id) = self
            .active_scene()
            .layers
            .iter()
            .find(|l| {
                l.name == "Target Gift"
                    || l.name == GIFT_GOAL_OVERLAY_NAME
                    || l.payload.get("dwdaGiftGoal").and_then(|v| v.as_bool()) == Some(true)
            })
            .map(|l| l.id.clone())
        {
            self.selected_layer_id = Some(id);
            self.sync_gift_overlays(true);
            return;
        }
        let target = self
            .profile
            .live_feed_settings
            .gift_goal_target_coins
            .max(1);
        let pack = self
            .hub
            .user_exts
            .iter()
            .find(|ext| ext.id == "dwda-overlay-pack" && ext.present && !ext.entry.is_empty())
            .cloned();
        match pack {
            Some(pack) => {
                let url = format!(
                    "{}?show=goal&goal={target}&goalLabel=Target+Gift",
                    overlay_url(&pack.id, &pack.entry)
                );
                let id = next_unique_id("browser");
                let Some(mut layer) = build_browser_source_layer(BrowserSourceInput {
                    id: id.clone(),
                    name: "Target Gift",
                    raw_url: &url,
                    // Compact layer sized to the bar itself (the pack
                    // fills it in solo mode), not the full-canvas
                    // manifest size.
                    width: 480,
                    height: 160,
                    fps: 30,
                    muted: true,
                    custom_css: "",
                    canvas_w: self.profile.width as f32,
                    canvas_h: self.profile.height as f32,
                }) else {
                    return;
                };
                layer.x = 16.0;
                layer.y = 16.0;
                if let Some(obj) = layer.payload.as_object_mut() {
                    obj.insert("dwdaPlugin".into(), json!(pack.id));
                    obj.insert("dwdaGiftGoal".into(), json!(true));
                }
                self.active_scene_mut().layers.push(layer);
                self.browser_loading_layers
                    .insert(id.clone(), Instant::now());
                self.selected_layer_id = Some(id);
                self.mark_scene_dirty();
                if !self.studio_mode {
                    self.trigger_scene_sync();
                }
            }
            None => {
                let collected = self.profile.live_feed_settings.gift_goal_collected_coins;
                self.add_gift_overlay_source(
                    GIFT_GOAL_OVERLAY_NAME,
                    goal_overlay_text(collected, target),
                    40.0,
                );
            }
        }
    }

    /// Sources > PLUGIN DWDA > Top 3 Pemberi Hadiah. With the DWDA
    /// overlay pack installed it lands as the pack's crowned podium
    /// (`?show=top3`: rank 1 center/top with an animated gold crown
    /// over the gifter's real avatar, ranks 2-3 smaller beside/below,
    /// name + total diamonds, gold/silver/bronze). Without the pack it
    /// lands as the built-in auto-updating text overlay. Either way a
    /// normal canvas layer: drag/resize, saved with the profile,
    /// animation settings in its Properties popup.
    pub(super) fn add_top_gifters_overlay(&mut self) {
        use crate::app::gift_goal::TOP_GIFTERS_OVERLAY_NAME;
        // Already in the scene: select it instead of duplicating.
        if let Some(id) = self
            .active_scene()
            .layers
            .iter()
            .find(|l| {
                l.name == "Top 3 Pemberi Hadiah"
                    || l.name == TOP_GIFTERS_OVERLAY_NAME
                    || l.payload.get("dwdaTop3").and_then(|v| v.as_bool()) == Some(true)
            })
            .map(|l| l.id.clone())
        {
            self.selected_layer_id = Some(id);
            self.sync_gift_overlays(true);
            return;
        }
        let pack = self
            .hub
            .user_exts
            .iter()
            .find(|ext| ext.id == "dwda-overlay-pack" && ext.present && !ext.entry.is_empty())
            .cloned();
        match pack {
            Some(pack) => {
                let url = format!("{}?show=top3", overlay_url(&pack.id, &pack.entry));
                let id = next_unique_id("browser");
                let Some(mut layer) = build_browser_source_layer(BrowserSourceInput {
                    id: id.clone(),
                    name: "Top 3 Pemberi Hadiah",
                    raw_url: &url,
                    // Compact podium layer (pack fills it in solo
                    // mode); the owner resizes it on canvas.
                    width: 540,
                    height: 330,
                    fps: 30,
                    muted: true,
                    custom_css: "",
                    canvas_w: self.profile.width as f32,
                    canvas_h: self.profile.height as f32,
                }) else {
                    return;
                };
                layer.y = 16.0;
                if let Some(obj) = layer.payload.as_object_mut() {
                    obj.insert("dwdaPlugin".into(), json!(pack.id));
                    obj.insert("dwdaTop3".into(), json!(true));
                }
                self.active_scene_mut().layers.push(layer);
                self.browser_loading_layers
                    .insert(id.clone(), Instant::now());
                self.selected_layer_id = Some(id);
                self.mark_scene_dirty();
                if !self.studio_mode {
                    self.trigger_scene_sync();
                }
            }
            None => {
                let text = self.gift_goal.top_gifters_overlay_text();
                self.add_gift_overlay_source(TOP_GIFTERS_OVERLAY_NAME, text, 130.0);
            }
        }
    }

    /// Sources > PLUGIN DWDA > Aktivitas Live. 3D rolling wheel of
    /// every live event (chat, gift, follow, share, repost, join,
    /// like/tap-tap, subscribe) with the actor's real avatar, via the
    /// DWDA overlay pack (`?show=activity`). Lands small at the right
    /// side of the canvas; drag/resize freely, saved with the profile,
    /// animation settings in its Properties popup. Without the pack it
    /// lands as a text hint to install the pack first. (Repost rows
    /// appear only if the live event source ever provides repost data;
    /// the current feed has no repost kind.)
    pub(super) fn add_activity_overlay(&mut self) {
        // Already in the scene: select it instead of duplicating.
        if let Some(id) = self
            .active_scene()
            .layers
            .iter()
            .find(|l| {
                l.name == "Aktivitas Live"
                    || l.payload.get("dwdaActivity").and_then(|v| v.as_bool()) == Some(true)
            })
            .map(|l| l.id.clone())
        {
            self.selected_layer_id = Some(id);
            return;
        }
        let pack = self
            .hub
            .user_exts
            .iter()
            .find(|ext| ext.id == "dwda-overlay-pack" && ext.present && !ext.entry.is_empty())
            .cloned();
        match pack {
            Some(pack) => {
                let url = format!("{}?show=activity", overlay_url(&pack.id, &pack.entry));
                let id = next_unique_id("browser");
                // Small side layer (owner resizes it on canvas), not
                // full-canvas: ~half the portrait width, tall enough
                // for the rolling rows.
                let Some(mut layer) = build_browser_source_layer(BrowserSourceInput {
                    id: id.clone(),
                    name: "Aktivitas Live",
                    raw_url: &url,
                    width: 420,
                    height: 640,
                    fps: 30,
                    muted: true,
                    custom_css: "",
                    canvas_w: self.profile.width as f32,
                    canvas_h: self.profile.height as f32,
                }) else {
                    return;
                };
                // Park it at the right side instead of dead center.
                layer.x = (self.profile.width as f32 - layer.width - 16.0).max(0.0);
                layer.y = ((self.profile.height as f32 - layer.height) * 0.5).max(0.0);
                if let Some(obj) = layer.payload.as_object_mut() {
                    obj.insert("dwdaPlugin".into(), json!(pack.id));
                    obj.insert("dwdaActivity".into(), json!(true));
                }
                self.active_scene_mut().layers.push(layer);
                self.browser_loading_layers
                    .insert(id.clone(), Instant::now());
                self.selected_layer_id = Some(id);
                self.mark_scene_dirty();
                if !self.studio_mode {
                    self.trigger_scene_sync();
                }
            }
            None => {
                self.add_gift_overlay_source(
                    "Aktivitas Live",
                    "Aktivitas Live\nPasang DWDA Overlay Pack dulu di Extension Hub, lalu tambahkan lagi dari Sources > PLUGIN DWDA.".to_string(),
                    130.0,
                );
            }
        }
    }

    /// Sources > PLUGIN DWDA > Alert / Top Gifter / Chat Overlay /
    /// Tulisan Berjalan: one DWDA pack overlay per layer (`?show=...`),
    /// sized to its own content (the pack fills the layer in solo mode
    /// and scales with resize) instead of one full-canvas layer whose
    /// widgets sit small in the corners. Without the pack, a text hint
    /// to install it first.
    pub(super) fn add_pack_overlay_solo(&mut self, show: &'static str) {
        let (name, width, height): (&str, u32, u32) = match show {
            "alert" => ("Alert Gift/Follow/Share", 560, 420),
            "topgifter" => ("Top Gifter", 380, 300),
            "chat" => ("Chat Overlay", 460, 420),
            "ticker" => ("Tulisan Berjalan", 720, 72),
            "branding" => ("Branding Roda Teks", 520, 440),
            _ => return,
        };
        // Layer asli pack yang sama: cukup dipilih. Layer petunjuk teks
        // lama (dibuat sebelum pack terpasang, nama sama tapi bukan
        // browser overlay) JANGAN menghalangi: buang lalu buat layer
        // asli di bawah, klo tidak Properties-nya tidak pernah punya
        // editor teks/tema dan user terjebak di layer petunjuk.
        let existing = self
            .active_scene()
            .layers
            .iter()
            .find(|l| {
                l.name == name || l.payload.get("dwdaShow").and_then(|v| v.as_str()) == Some(show)
            })
            .map(|l| (l.id.clone(), is_overlay_plugin_layer(l)));
        if let Some((id, true)) = &existing {
            self.selected_layer_id = Some(id.clone());
            return;
        }
        let pack = self
            .hub
            .user_exts
            .iter()
            .find(|ext| ext.id == "dwda-overlay-pack" && ext.present && !ext.entry.is_empty())
            .cloned();
        let Some(pack) = pack else {
            if let Some((id, false)) = &existing {
                self.selected_layer_id = Some(id.clone());
                return;
            }
            self.add_gift_overlay_source(
                name,
                format!("{name}\nPasang DWDA Overlay Pack dulu di Extension Hub, lalu tambahkan lagi dari Sources > PLUGIN DWDA."),
                130.0,
            );
            return;
        };
        let url = format!("{}?show={show}", overlay_url(&pack.id, &pack.entry));
        let id = next_unique_id("browser");
        let Some(mut layer) = build_browser_source_layer(BrowserSourceInput {
            id: id.clone(),
            name,
            raw_url: &url,
            width,
            height,
            fps: 30,
            muted: true,
            custom_css: "",
            canvas_w: self.profile.width as f32,
            canvas_h: self.profile.height as f32,
        }) else {
            return;
        };
        // Park each overlay where it belongs by default.
        let cw = self.profile.width as f32;
        let ch = self.profile.height as f32;
        match show {
            "topgifter" => {
                layer.x = (cw - layer.width - 16.0).max(0.0);
                layer.y = 16.0;
            }
            "chat" => {
                layer.x = 16.0;
                layer.y = (ch - layer.height - 96.0).max(0.0);
            }
            "branding" => {
                layer.x = 16.0;
                layer.y = (ch * 0.32).max(0.0);
            }
            "ticker" => {
                layer.x = 0.0;
                layer.y = (ch - layer.height).max(0.0);
                layer.width = cw;
            }
            _ => {}
        }
        if let Some((hint_id, false)) = &existing {
            self.active_scene_mut()
                .layers
                .retain(|l| &l.id != hint_id);
        }
        if let Some(obj) = layer.payload.as_object_mut() {
            obj.insert("dwdaPlugin".into(), json!(pack.id));
            obj.insert("dwdaShow".into(), json!(show));
        }
        self.active_scene_mut().layers.push(layer);
        self.browser_loading_layers
            .insert(id.clone(), Instant::now());
        self.selected_layer_id = Some(id);
        self.mark_scene_dirty();
        if !self.studio_mode {
            self.trigger_scene_sync();
        }
    }

    /// True for the Target Gift layer (animated pack bar or built-in
    /// text overlay), used to show its settings in Properties.
    pub(super) fn is_gift_goal_layer(layer: &ObsLayer) -> bool {
        layer.payload.get("dwdaGiftGoal").and_then(|v| v.as_bool()) == Some(true)
            || layer.name == crate::app::gift_goal::GIFT_GOAL_OVERLAY_NAME
    }

    /// Apply a Target Gift settings change from the Properties popup:
    /// persist target/reset, point the animated pack bar at the new
    /// target, refresh the built-in text overlay.
    pub(super) fn apply_gift_goal_settings(
        &mut self,
        layer_id: &str,
        new_target: Option<u64>,
        reset_collected: bool,
    ) {
        if reset_collected {
            self.profile.live_feed_settings.gift_goal_collected_coins = 0;
        }
        if let Some(target) = new_target {
            self.profile.live_feed_settings.gift_goal_target_coins = target.max(1);
            if let Some(layer) = self
                .active_scene_mut()
                .layers
                .iter_mut()
                .find(|l| l.id == layer_id)
                && layer.payload.get("dwdaGiftGoal").and_then(|v| v.as_bool()) == Some(true)
            {
                let base = layer
                    .source_key
                    .split('?')
                    .next()
                    .unwrap_or_default()
                    .to_string();
                let anim = OverlayAnimSettings::from_layer(layer);
                let url = anim.apply_to_url(&format!(
                    "{base}?show=goal&goal={}&goalLabel=Target+Gift",
                    target.max(1)
                ));
                layer.source_key = url.clone();
                if let Some(obj) = layer.payload.as_object_mut() {
                    obj.insert("url".into(), json!(url));
                }
                self.browser_loading_layers
                    .insert(layer_id.to_string(), Instant::now());
                self.mark_scene_dirty();
                if !self.studio_mode {
                    self.trigger_scene_sync();
                }
            }
        }
        self.save_profile();
        self.sync_gift_overlays(true);
    }

    fn active_frame_style(&self) -> Option<String> {
        self.active_scene()
            .layers
            .iter()
            .find_map(|l| frame_style_of(l).map(str::to_string))
    }

    /// Applies a frame style to the active scene: reuses the existing
    /// frame layer when there is one (style swap in place), otherwise
    /// creates it full-canvas on top. `None` = Tanpa Frame (remove).
    pub(super) fn apply_frame_style(&mut self, style_id: Option<&str>) {
        let canvas_w = self.profile.width as f32;
        let canvas_h = self.profile.height as f32;
        let Some(style_id) = style_id else {
            let before = self.active_scene().layers.len();
            self.active_scene_mut()
                .layers
                .retain(|l| !is_frame_layer(l));
            if self.active_scene().layers.len() != before {
                self.mark_scene_dirty();
                if !self.studio_mode {
                    self.trigger_scene_sync();
                }
            }
            return;
        };
        let url = frame_url(style_id);
        let name = format!("Frame {}", frame_label(style_id));
        let existing = self
            .active_scene()
            .layers
            .iter()
            .position(|l| is_frame_layer(l));
        let layer_id = match existing {
            Some(pos) => {
                let mut layer = self.active_scene_mut().layers.remove(pos);
                layer.name = name;
                // Keep the owner's animation settings across style swaps.
                let url = OverlayAnimSettings::from_layer(&layer).apply_to_url(&url);
                layer.source_key = url.clone();
                if let Some(obj) = layer.payload.as_object_mut() {
                    obj.insert("url".into(), json!(url));
                    obj.insert("dwdaFrame".into(), json!(style_id));
                }
                layer.x = 0.0;
                layer.y = 0.0;
                layer.width = canvas_w;
                layer.height = canvas_h;
                layer.source_width = canvas_w;
                layer.source_height = canvas_h;
                layer.locked = true;
                layer.visible = true;
                let id = layer.id.clone();
                self.active_scene_mut().layers.push(layer);
                id
            }
            None => {
                let id = next_unique_id("browser");
                let Some(mut layer) = build_browser_source_layer(BrowserSourceInput {
                    id: id.clone(),
                    name: &name,
                    raw_url: &url,
                    width: self.profile.width.max(16) as u32,
                    height: self.profile.height.max(16) as u32,
                    fps: 30,
                    muted: true,
                    custom_css: "",
                    canvas_w,
                    canvas_h,
                }) else {
                    return;
                };
                if let Some(obj) = layer.payload.as_object_mut() {
                    obj.insert("dwdaFrame".into(), json!(style_id));
                }
                layer.x = 0.0;
                layer.y = 0.0;
                layer.width = canvas_w;
                layer.height = canvas_h;
                layer.source_width = canvas_w;
                layer.source_height = canvas_h;
                layer.locked = true;
                self.active_scene_mut().layers.push(layer);
                id
            }
        };
        self.browser_loading_layers
            .insert(layer_id.clone(), Instant::now());
        self.selected_layer_id = Some(layer_id);
        self.mark_scene_dirty();
        if !self.studio_mode {
            self.trigger_scene_sync();
        }
    }

    /// Keeps every scene's frame layer locked full-canvas (following the
    /// current canvas size/orientation) and on top. Cheap no-op when
    /// nothing changed; called from the canvas UI each frame.
    pub(super) fn enforce_frame_layers(&mut self) {
        let canvas_w = self.profile.width as f32;
        let canvas_h = self.profile.height as f32;
        let mut changed = false;
        for scene in &mut self.profile.scenes {
            // One frame per scene: drop duplicates, keep the last.
            let frame_positions: Vec<usize> = scene
                .layers
                .iter()
                .enumerate()
                .filter(|(_, l)| is_frame_layer(l))
                .map(|(i, _)| i)
                .collect();
            if frame_positions.len() > 1 {
                let keep = *frame_positions.last().unwrap();
                let mut idx = 0;
                scene.layers.retain(|l| {
                    let here = idx;
                    idx += 1;
                    !is_frame_layer(l) || here == keep
                });
                changed = true;
            }
            let Some(pos) = scene.layers.iter().position(|l| is_frame_layer(l)) else {
                continue;
            };
            let layer = &mut scene.layers[pos];
            if layer.x != 0.0
                || layer.y != 0.0
                || layer.width != canvas_w
                || layer.height != canvas_h
                || layer.source_width != canvas_w
                || layer.source_height != canvas_h
                || !layer.locked
            {
                layer.x = 0.0;
                layer.y = 0.0;
                layer.width = canvas_w;
                layer.height = canvas_h;
                layer.source_width = canvas_w;
                layer.source_height = canvas_h;
                layer.locked = true;
                changed = true;
            }
            if pos + 1 != scene.layers.len() {
                let layer = scene.layers.remove(pos);
                scene.layers.push(layer);
                changed = true;
            }
        }
        if changed {
            self.mark_scene_dirty();
        }
    }

    /// "Frame" menu in the main menu bar, next to Sources.
    pub(super) fn ui_frame_menu(&mut self, ui: &mut egui::Ui) {
        let current = self.active_frame_style();
        let title = match &current {
            Some(style) => format!("Frame: {}", frame_label(style)),
            None => "Frame".to_string(),
        };
        ui.menu_button(RichText::new(title).size(12.5), |ui| {
            ui.set_min_width(220.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.spacing_mut().interact_size.y = 25.0;
            if ui
                .selectable_label(current.is_none(), "Tanpa Frame")
                .clicked()
            {
                self.apply_frame_style(None);
                ui.close_menu();
            }
            ui.separator();
            ui.label(
                RichText::new("PORTRAIT")
                    .size(10.5)
                    .strong()
                    .color(TEXT_SECONDARY),
            );
            for (style_id, label) in FRAME_STYLES_PORTRAIT {
                if ui
                    .selectable_label(current.as_deref() == Some(style_id), label)
                    .clicked()
                {
                    self.apply_frame_style(Some(style_id));
                    ui.close_menu();
                }
            }
            ui.separator();
            ui.label(
                RichText::new("LANDSCAPE")
                    .size(10.5)
                    .strong()
                    .color(TEXT_SECONDARY),
            );
            for (style_id, label) in FRAME_STYLES_LANDSCAPE {
                if ui
                    .selectable_label(current.as_deref() == Some(style_id), label)
                    .clicked()
                {
                    self.apply_frame_style(Some(style_id));
                    ui.close_menu();
                }
            }
        });
    }

    /// Fetches the plug-in catalog once (hub open / retry / refresh —
    /// never polled).
    pub(super) fn start_catalog_fetch(&mut self) {
        if self.hub.catalog_loading {
            return;
        }
        self.hub.catalog_loading = true;
        self.hub.catalog_error.clear();
        self.hub.cancel.store(false, Ordering::SeqCst);
        let cancel = self.hub.cancel.clone();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        thread::spawn(move || {
            let result = studio_core::extensions::fetch_plugin_catalog(&cancel);
            let _ = tx.send(WorkerMsg::PluginCatalogLoaded(result));
            ctx.request_repaint();
        });
    }

    /// One click on a catalog card: the app downloads the plug-in zip and
    /// installs it itself (checksum verified in studio-core). Plug-ins
    /// never ship their own installer.
    fn start_catalog_install(&mut self, plugin: studio_core::extensions::CatalogPlugin) {
        if self.hub.user_busy || self.hub.catalog_busy.is_some() {
            // Never fail silently (owner bug 2027-01-01: reinstall click
            // did nothing, no error shown).
            self.hub.user_message =
                "Masih ada proses pasang/download lain yang jalan. Tunggu sebentar, lalu klik lagi."
                    .to_string();
            return;
        }
        self.hub.catalog_busy = Some(plugin.id.clone());
        self.hub.user_busy = true;
        self.hub.user_message.clear();
        self.hub.cancel.store(false, Ordering::SeqCst);
        let cancel = self.hub.cancel.clone();
        let userdata = self.userdata_dir();
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        thread::spawn(move || {
            let result =
                studio_core::extensions::install_catalog_plugin(&userdata, &plugin, &cancel)
                    .map(|ext| ext.name);
            let _ = tx.send(WorkerMsg::UserExtensionInstalled(result));
            ctx.request_repaint();
        });
    }

    /// "Plugin Overlay" catalog cards inside the Extension Hub.
    pub(super) fn ui_plugin_catalog_section(&mut self, ui: &mut egui::Ui, idle: bool) {
        egui::Frame::new()
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_CONTROL))
            .corner_radius(7)
            .inner_margin(14)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Plugin DWDA")
                            .strong()
                            .size(15.0)
                            .color(TEXT_PRIMARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                !self.hub.catalog_loading,
                                egui::Button::new("🔄 Refresh / Scan Plugin Terbaru")
                                    .fill(OBS_BLUE_SELECTED),
                            )
                            .on_hover_text(
                                "Baca ulang katalog plugin DWDA. Plugin baru/update langsung tampil, tanpa update aplikasi.",
                            )
                            .clicked()
                        {
                            self.start_catalog_fetch();
                        }
                    });
                });
                ui.add_space(2.0);
                ui.label(
                    RichText::new(
                        "Plugin buatan DWDA, jenis apa pun (overlay, soundboard, \
                         panel, game, dan jenis baru nanti). Plugin baru cukup klik \
                         Refresh / Scan — langsung tampil dan langsung dikenali, \
                         tanpa update aplikasi. Klik Download / Pasang, aplikasi \
                         yang mengunduh dan memasangnya. Sesudah terpasang: overlay \
                         lewat menu Sources > PLUGIN DWDA, panel & jenis lain lewat \
                         tab Plugins, efek suara lewat tab Soundboard.",
                    )
                    .size(12.0)
                    .color(TEXT_SECONDARY),
                );
                ui.add_space(6.0);
                if self.hub.catalog_loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Memuat katalog plugin...");
                    });
                } else if !self.hub.catalog_error.is_empty() {
                    ui.label(
                        RichText::new(&self.hub.catalog_error)
                            .size(12.0)
                            .color(STATE_RED),
                    );
                    ui.add_space(4.0);
                    if ui.button("Coba Lagi").clicked() {
                        self.start_catalog_fetch();
                    }
                } else if self.hub.catalog_loaded && self.hub.catalog.is_empty() {
                    ui.small("Katalog plugin masih kosong.");
                }
                if !self.hub.catalog_scanned_at.is_empty() && !self.hub.catalog_loading {
                    ui.small(&self.hub.catalog_scanned_at);
                }
                if !self.hub.user_message.is_empty() {
                    ui.label(
                        RichText::new(&self.hub.user_message)
                            .size(12.0)
                            .color(STATE_AMBER),
                    );
                    ui.add_space(4.0);
                }
                let catalog = self.hub.catalog.clone();
                for plugin in &catalog {
                    let installed_version: Option<String> = self
                        .hub
                        .user_exts
                        .iter()
                        .find(|ext| ext.id == plugin.id && ext.present)
                        .map(|ext| ext.version.clone());
                    let installed = installed_version.as_deref();
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let mut title = plugin.name.clone();
                        if !plugin.version.is_empty() {
                            title.push_str(&format!(" {}", plugin.version));
                        }
                        ui.label(RichText::new(title).strong().size(13.0));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            match installed {
                                Some(ext_version)
                                    if !plugin.version.is_empty()
                                        && ext_version != plugin.version =>
                                {
                                    ui.label(
                                        RichText::new(format!(
                                            "UPDATE tersedia (terpasang {ext_version})"
                                        ))
                                        .color(STATE_AMBER)
                                        .size(12.0)
                                        .strong(),
                                    );
                                }
                                Some(_) => {
                                    ui.label(
                                        RichText::new("Terpasang")
                                            .color(STATE_EMERALD)
                                            .size(12.0),
                                    );
                                }
                                None => {
                                    ui.label(
                                        RichText::new("BARU / belum terpasang")
                                            .color(OBS_BLUE_SELECTED)
                                            .size(12.0)
                                            .strong(),
                                    );
                                }
                            }
                        });
                    });
                    if !plugin.description.is_empty() {
                        ui.small(&plugin.description);
                    }
                    {
                        let mut meta = format!("Jenis: {}", plugin.kind);
                        if !plugin.capabilities.is_empty() {
                            meta.push_str(&format!(
                                " · Kemampuan: {}",
                                plugin.capabilities.join(", ")
                            ));
                        }
                        ui.small(meta);
                    }
                    ui.add_space(3.0);
                    let busy_here = self.hub.catalog_busy.as_deref() == Some(plugin.id.as_str());
                    if busy_here {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Mengunduh & memasang...");
                            if ui.button("Batal").clicked() {
                                self.hub.cancel.store(true, Ordering::SeqCst);
                            }
                        });
                    } else if installed.is_some() {
                        ui.horizontal(|ui| {
                            if ui
                                .button("⚙ Properties")
                                .on_hover_text("Pengaturan plugin ini")
                                .clicked()
                            {
                                self.open_plugin_properties_catalog(plugin);
                            }
                            if ui.button("Hapus").clicked() {
                                if !idle {
                                    self.hub.user_message = "Lagi live/recording/engine sibuk — hapus plugin sesudah live selesai.".to_string();
                                } else if self.hub.user_busy {
                                    self.hub.user_message = "Masih ada proses lain yang jalan. Tunggu sebentar.".to_string();
                                } else {
                                match studio_core::extensions::remove_extension(
                                    &self.userdata_dir(),
                                    &plugin.id,
                                ) {
                                    Ok(()) => {
                                        self.hub.user_busy = false;
                                        self.hub.catalog_busy = None;
                                        let userdata = self.userdata_dir();
                                        self.hub.refresh_user_extensions(&userdata);
                                        self.hub.user_message =
                                            format!("Plugin '{}' dihapus.", plugin.name);
                                    }
                                    Err(e) => self.hub.user_message = e,
                                }
                                }
                            }
                            let update_label = match installed {
                                Some(ext_version)
                                    if !plugin.version.is_empty()
                                        && ext_version != plugin.version =>
                                {
                                    format!("Update ke {}", plugin.version)
                                }
                                _ => "Pasang Ulang".to_string(),
                            };
                            if ui.button(update_label).clicked() {
                                if !idle {
                                    self.hub.user_message = "Lagi live/recording/engine sibuk — pasang plugin sesudah live selesai.".to_string();
                                } else {
                                    self.start_catalog_install(plugin.clone());
                                }
                            }
                        });
                    } else {
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new("Download / Pasang")
                                        .fill(OBS_BLUE_SELECTED),
                                )
                                .clicked()
                            {
                                if !idle {
                                    self.hub.user_message = "Lagi live/recording/engine sibuk — pasang plugin sesudah live selesai.".to_string();
                                } else {
                                    self.start_catalog_install(plugin.clone());
                                }
                            }
                            if ui
                                .button("⚙ Properties")
                                .on_hover_text("Lihat pengaturan plugin ini")
                                .clicked()
                            {
                                self.open_plugin_properties_catalog(plugin);
                            }
                        });
                    }
                }

                // Theme cards per overlay (like the RVTik dashboard):
                // one card per DWDA overlay, Theme button cycles the
                // accent colour and applies it to that overlay's
                // layer(s) in the scene right away.
                let pack_installed = self
                    .hub
                    .user_exts
                    .iter()
                    .any(|ext| ext.id == "dwda-overlay-pack" && ext.present);
                if pack_installed {
                    ui.add_space(10.0);
                    ui.separator();
                    ui.label(
                        RichText::new("Overlay DWDA — Theme")
                            .strong()
                            .size(13.0)
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new(
                            "Klik Theme buat ganti warna aksen overlay itu.                              Overlay yang belum dipasang di scene: tambahkan dulu                              lewat Sources > PLUGIN DWDA.",
                        )
                        .size(11.0)
                        .color(TEXT_MUTED),
                    );
                    ui.add_space(4.0);
                    let mut theme_click: Option<(&'static str, &'static str, &'static str)> = None;
                    let mut props_click: Option<&'static str> = None;
                    ui.horizontal_wrapped(|ui| {
                        for (show, label) in [
                            ("branding", "Branding Roda Teks"),
                            ("alert", "Alert Gift/Follow/Share"),
                            ("topgifter", "Top Gifter"),
                            ("top3", "Top 3 Pemberi Hadiah"),
                            ("goal", "Target Gift"),
                            ("activity", "Aktivitas Live"),
                            ("chat", "Chat Overlay"),
                            ("ticker", "Tulisan Berjalan"),
                        ] {
                            let current = self.overlay_theme_of_show(show);
                            let current_label = current
                                .as_deref()
                                .and_then(|id| {
                                    OVERLAY_THEMES
                                        .iter()
                                        .find(|(tid, _)| *tid == id)
                                        .map(|(_, text)| *text)
                                })
                                .unwrap_or("-");
                            egui::Frame::new()
                                .fill(BG_SURFACE)
                                .stroke(Stroke::new(1.0_f32, BORDER_CONTROL))
                                .corner_radius(7)
                                .inner_margin(10)
                                .show(ui, |ui| {
                                    ui.set_width(190.0);
                                    ui.label(RichText::new(label).strong().size(12.5));
                                    ui.label(
                                        RichText::new(if current.is_some() {
                                            format!("Tema: {current_label}")
                                        } else {
                                            "Belum dipasang di scene".to_string()
                                        })
                                        .size(11.0)
                                        .color(TEXT_MUTED),
                                    );
                                    if ui
                                        .add_enabled(
                                            current.is_some(),
                                            egui::Button::new(format!(
                                                "Theme: {current_label} \u{25b8}"
                                            )),
                                        )
                                        .clicked()
                                    {
                                        let idx = OVERLAY_THEMES
                                            .iter()
                                            .position(|(id, _)| {
                                                Some(*id) == current.as_deref()
                                            })
                                            .unwrap_or(0);
                                        let (next_id, next_label) =
                                            OVERLAY_THEMES[(idx + 1) % OVERLAY_THEMES.len()];
                                        theme_click = Some((show, next_id, next_label));
                                    }
                                    if ui
                                        .button("⚙ Pengaturan")
                                        .on_hover_text(
                                            "Buka Pengaturan overlay ini (dipasang ke scene klo belum ada)",
                                        )
                                        .clicked()
                                    {
                                        props_click = Some(show);
                                    }
                                });
                        }
                    });
                    if let Some(show) = props_click {
                        match show {
                            "goal" => self.add_gift_goal_overlay(),
                            "top3" => self.add_top_gifters_overlay(),
                            "activity" => self.add_activity_overlay(),
                            other => self.add_pack_overlay_solo(other),
                        }
                        if let Some(id) = self.selected_layer_id.clone() {
                            self.apply_layer_action(&id, LayerAction::Properties);
                        }
                    }
                    if let Some((show, theme_id, theme_label)) = theme_click {
                        let changed = self.apply_overlay_theme_to_show(show, theme_id);
                        self.hub.user_message = if changed > 0 {
                            format!("Tema overlay diganti jadi {theme_label}.")
                        } else {
                            "Overlay itu belum dipasang di scene.".to_string()
                        };
                    }
                }
            });
        ui.add_space(7.0);
    }
}

/// Per-layer overlay animation settings (owner request 2027-01-01):
/// how long it shows, how it arrives, how it leaves, and the idle
/// effect while it stays on screen. Stored in the layer payload
/// (`dwdaAnim`, saved with the profile) and passed to the plug-in /
/// frame page as query params (`dur`, `enter`, `exit`, `idle`).
#[derive(Clone, PartialEq)]
pub(super) struct OverlayAnimSettings {
    /// Seconds on screen. 0 = plug-in default (alert) / always shown
    /// (persistent overlays).
    pub duration_sec: f32,
    pub enter: String,
    pub exit: String,
    pub idle: String,
    /// Accent colour theme for this overlay layer ("blue" | "purple" |
    /// "pink" | "green" | "orange" | "red"), picked in Properties or
    /// from the Theme cards in Extension Hub.
    pub theme: String,
    pub bg: String,
    pub font: String,
}

/// Accent colour themes every DWDA pack overlay understands
/// (`?theme=...`): (id, label).
pub(super) const OVERLAY_THEMES: [(&str, &str); 8] = [
    ("blue", "Biru"),
    ("purple", "Ungu"),
    ("pink", "Pink"),
    ("green", "Hijau"),
    ("orange", "Oranye"),
    ("red", "Merah"),
    ("gold", "Emas"),
    ("cyan", "Cyan"),
];

pub(super) const ANIM_ENTER: [(&str, &str); 7] = [
    ("pop", "Membesar + mantul"),
    ("bottom", "Geser dari bawah"),
    ("left", "Geser dari kiri"),
    ("right", "Geser dari kanan"),
    ("top", "Geser dari atas"),
    ("fade", "Memudar masuk"),
    ("zoom", "Zoom dari kecil"),
];
pub(super) const ANIM_EXIT: [(&str, &str); 7] = [
    ("shrink", "Mengecil + naik"),
    ("bottom", "Geser ke bawah"),
    ("left", "Geser ke kiri"),
    ("right", "Geser ke kanan"),
    ("top", "Geser ke atas"),
    ("fade", "Memudar keluar"),
    ("zoom", "Zoom membesar lalu hilang"),
];
pub(super) const OVERLAY_BG: [(&str, &str); 6] = [
    ("transparent", "Transparan"),
    ("dark", "Gelap"),
    ("blue", "Biru gelap (kayak video)"),
    ("purple", "Ungu gelap"),
    ("glass", "Kaca buram"),
    ("accent", "Ikut warna tema"),
];
pub(super) const OVERLAY_FONT: [(&str, &str); 6] = [
    ("modern", "Modern (Segoe UI)"),
    ("impact", "Tebal miring (Impact)"),
    ("rounded", "Bulat (Verdana)"),
    ("mono", "Mono (Consolas)"),
    ("serif", "Serif (Georgia)"),
    ("condensed", "Ramping (Arial Narrow)"),
];
pub(super) const ANIM_IDLE: [(&str, &str); 4] = [
    ("glow", "Glow berdenyut"),
    ("float", "Melayang pelan"),
    ("shine", "Kilau berjalan"),
    ("none", "Tanpa efek"),
];

fn valid_anim(value: Option<&str>, options: &[(&str, &str)], fallback: &str) -> String {
    match value {
        Some(v) if options.iter().any(|(id, _)| *id == v) => v.to_string(),
        _ => fallback.to_string(),
    }
}

impl Default for OverlayAnimSettings {
    fn default() -> Self {
        Self {
            duration_sec: 0.0,
            enter: "pop".into(),
            exit: "shrink".into(),
            idle: "glow".into(),
            theme: "pink".into(),
            bg: "transparent".into(),
            font: "modern".into(),
        }
    }
}

fn url_param<'a>(url: &'a str, key: &str) -> Option<&'a str> {
    url.split_once('?')?.1.split('&').find_map(|pair| {
        pair.split_once('=')
            .filter(|(k, _)| *k == key)
            .map(|(_, v)| v)
    })
}

impl OverlayAnimSettings {
    pub(super) fn from_layer(layer: &ObsLayer) -> Self {
        let anim = layer.payload.get("dwdaAnim");
        let get = |key: &str| anim.and_then(|a| a.get(key));
        Self {
            duration_sec: get("durationSec")
                .and_then(|v| v.as_f64())
                .map(|v| (v as f32).clamp(0.0, 120.0))
                .unwrap_or(0.0),
            enter: valid_anim(get("enter").and_then(|v| v.as_str()), &ANIM_ENTER, "pop"),
            exit: valid_anim(get("exit").and_then(|v| v.as_str()), &ANIM_EXIT, "shrink"),
            idle: valid_anim(get("idle").and_then(|v| v.as_str()), &ANIM_IDLE, "glow"),
            theme: valid_anim(
                get("theme").and_then(|v| v.as_str()).or_else(|| url_param(&layer.source_key, "theme")),
                &OVERLAY_THEMES,
                "pink",
            ),
            bg: valid_anim(
                get("bg").and_then(|v| v.as_str()).or_else(|| url_param(&layer.source_key, "bg")),
                &OVERLAY_BG,
                "transparent",
            ),
            font: valid_anim(
                get("font").and_then(|v| v.as_str()).or_else(|| url_param(&layer.source_key, "font")),
                &OVERLAY_FONT,
                "modern",
            ),
        }
    }

    fn to_payload(&self) -> serde_json::Value {
        json!({
            "durationSec": self.duration_sec,
            "enter": self.enter,
            "exit": self.exit,
            "idle": self.idle,
            "theme": self.theme,
            "bg": self.bg,
            "font": self.font,
        })
    }

    /// Rewrites an overlay/frame URL with these settings, preserving
    /// other params (`show`, `goal`, ...) and dropping stale anim ones.
    pub(super) fn apply_to_url(&self, url: &str) -> String {
        let (base, query) = url.split_once('?').unwrap_or((url, ""));
        let mut params: Vec<String> = query
            .split('&')
            .filter(|pair| {
                !pair.is_empty()
                    && !matches!(
                        pair.split('=').next().unwrap_or_default(),
                        "dur" | "enter" | "exit" | "idle" | "theme" | "bg" | "font"
                    )
            })
            .map(str::to_string)
            .collect();
        if self.duration_sec > 0.0 {
            params.push(format!("dur={}", self.duration_sec));
        }
        params.push(format!("enter={}", self.enter));
        params.push(format!("exit={}", self.exit));
        params.push(format!("idle={}", self.idle));
        params.push(format!("theme={}", self.theme));
        params.push(format!("bg={}", self.bg));
        params.push(format!("font={}", self.font));
        format!("{base}?{}", params.join("&"))
    }
}

/// True for layers that carry overlay animation settings: installed
/// plug-ins (incl. Target Gift) and frames.
pub(super) fn is_overlay_anim_layer(layer: &ObsLayer) -> bool {
    layer.payload.get("dwdaPlugin").is_some()
        || layer.payload.get("dwdaShow").is_some()
        || is_frame_layer(layer)
        // Layer lama / hasil tambah manual: URL overlay lokal tetap
        // dikenali biar Properties-nya ada Warna tema/Background/Font.
        || layer.source_key.contains("127.0.0.1:8767/overlay/")
        || layer.source_key.contains("127.0.0.1:8767/plugin/")
}

/// True only for installed overlay plug-in layers (not frames): these
/// get the "Tes Overlay" button in Properties.
pub(super) fn is_overlay_plugin_layer(layer: &ObsLayer) -> bool {
    layer.payload.get("dwdaPlugin").is_some()
        || layer.payload.get("dwdaShow").is_some()
        || layer.source_key.contains("127.0.0.1:8767/overlay/")
        || layer.source_key.contains("127.0.0.1:8767/plugin/")
}

/// Which solo overlay a plug-in layer shows (`?show=...`), from the
/// payload markers first, then the layer URL. `None` = whole pack /
/// unknown plug-in.
pub(super) fn overlay_show_of(layer: &ObsLayer) -> Option<String> {
    if let Some(show) = layer.payload.get("dwdaShow").and_then(|v| v.as_str()) {
        return Some(show.to_string());
    }
    if layer.payload.get("dwdaGiftGoal").and_then(|v| v.as_bool()) == Some(true) {
        return Some("goal".into());
    }
    if layer.payload.get("dwdaTop3").and_then(|v| v.as_bool()) == Some(true) {
        return Some("top3".into());
    }
    if layer.payload.get("dwdaActivity").and_then(|v| v.as_bool()) == Some(true) {
        return Some("activity".into());
    }
    let query = layer.source_key.split_once('?')?.1;
    query.split('&').find_map(|pair| {
        pair.strip_prefix("show=")
            .map(|v| {
                v.split(',')
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .to_lowercase()
            })
            .filter(|v| !v.is_empty())
    })
}

/// Simulated event bodies for the Properties "Tes Overlay" button,
/// matched to what the layer actually displays. Every event goes
/// through POST /overlay/test, so the server stamps `simulated:true`
/// and the overlay labels it SIMULASI; it never enters /events, the
/// live feed, or any file.
fn overlay_test_events(show: Option<&str>) -> Vec<serde_json::Value> {
    let gift = json!({
        "kind": "gift",
        "name": "Penonton Simulasi",
        "gift_name": "Rose",
        "count": 1,
        "diamonds": 100,
    });
    match show {
        Some("chat") => vec![json!({
            "kind": "chat",
            "name": "Penonton Simulasi",
            "text": "Halo, ini chat simulasi!",
        })],
        // The activity wheel shows every kind: feed it a few rows.
        Some("activity") => vec![
            json!({
                "kind": "chat",
                "name": "Penonton Simulasi",
                "text": "Halo, ini chat simulasi!",
            }),
            gift,
            json!({"kind": "follow", "name": "Pengikut Simulasi"}),
            json!({"kind": "share", "name": "Teman Simulasi"}),
        ],
        // alert / goal / top3 / topgifter / ticker / whole pack:
        // one gift lights all of them up.
        _ => vec![gift],
    }
}

/// Fire the simulated event(s) at the app's own overlay endpoint
/// (POST http://127.0.0.1:8767/overlay/test) on a background thread
/// so the UI never blocks. The button lives only in Properties;
/// nothing is drawn on the Preview/Program canvas by the app itself.
pub(super) fn send_overlay_test(show: Option<String>) {
    let events = overlay_test_events(show.as_deref());
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        for (i, event) in events.iter().enumerate() {
            if i > 0 {
                std::thread::sleep(std::time::Duration::from_millis(400));
            }
            let body = event.to_string();
            let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", 8767)) else {
                return;
            };
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
            let request = format!(
                "POST /overlay/test HTTP/1.1\r\nHost: 127.0.0.1:8767\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            if stream.write_all(request.as_bytes()).is_err() {
                return;
            }
            let mut sink = [0u8; 512];
            let _ = stream.read(&mut sink);
        }
    });
}

/// "Tes Overlay" block at the top of a plug-in layer's Properties
/// popup. Returns true on the frame the button is clicked; the
/// caller fires `send_overlay_test` (the modal closure cannot).
pub(super) fn ui_overlay_test_button(ui: &mut egui::Ui, layer: &ObsLayer) -> bool {
    ui.separator();
    ui.label(
        RichText::new("Tes Overlay")
            .strong()
            .size(13.0)
            .color(TEXT_PRIMARY),
    );
    let clicked = ui
        .add(
            egui::Button::new(
                RichText::new("▶  Tes Overlay (Simulasi)")
                    .strong()
                    .size(14.0)
                    .color(egui::Color32::WHITE),
            )
            .fill(OBS_BLUE_SELECTED)
            .min_size(Vec2::new(ui.available_width(), 38.0)),
        )
        .clicked();
    let sent_id = egui::Id::new(("overlay_test_sent", layer.id.as_str()));
    if clicked {
        ui.ctx()
            .data_mut(|d| d.insert_temp(sent_id, Instant::now()));
    }
    let sent_at = ui.ctx().data(|d| d.get_temp::<Instant>(sent_id));
    if let Some(sent_at) = sent_at.filter(|t| t.elapsed() < std::time::Duration::from_secs(5)) {
        let _ = sent_at;
        ui.label(
            RichText::new("Simulasi terkirim — lihat overlay-nya di canvas.")
                .color(TEXT_MUTED)
                .size(11.0),
        );
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(500));
    } else {
        ui.label(
            RichText::new(
                "Kirim event simulasi berlabel SIMULASI ke overlay ini. \
                 Tombolnya hanya di Properties, tidak tampil di Preview/Program.",
            )
            .color(TEXT_MUTED)
            .size(11.0),
        );
    }
    clicked
}

impl StudioLiteApp {
    /// Applies animation settings from the Properties popup: persist in
    /// the layer payload (profile) and point the browser layer at the
    /// updated URL so the plug-in/frame picks them up right away.
    pub(super) fn apply_overlay_anim_settings(
        &mut self,
        layer_id: &str,
        settings: &OverlayAnimSettings,
    ) {
        let Some(layer) = self
            .active_scene_mut()
            .layers
            .iter_mut()
            .find(|l| l.id == layer_id)
        else {
            return;
        };
        let url = settings.apply_to_url(&layer.source_key.clone());
        layer.source_key = url.clone();
        if let Some(obj) = layer.payload.as_object_mut() {
            obj.insert("url".into(), json!(url));
            obj.insert("dwdaAnim".into(), settings.to_payload());
        }
        self.browser_loading_layers
            .insert(layer_id.to_string(), Instant::now());
        self.mark_scene_dirty();
        if !self.studio_mode {
            self.trigger_scene_sync();
        }
        self.save_profile();
    }
}

/// Animation settings block inside the layer Properties popup.
/// Edits locals; the caller applies them on Done (Cancel discards).
pub(super) fn ui_overlay_anim_settings(
    ui: &mut egui::Ui,
    settings: &mut OverlayAnimSettings,
) -> bool {
    let mut changed = false;
    ui.separator();
    ui.label(
        RichText::new("Animasi Overlay")
            .strong()
            .size(13.0)
            .color(TEXT_PRIMARY),
    );
    ui.horizontal(|ui| {
        ui.label(RichText::new("Waktu tampil:").size(12.0));
        changed |= ui
            .add(
                egui::DragValue::new(&mut settings.duration_sec)
                    .range(0.0..=120.0)
                    .speed(0.5)
                    .suffix(" detik"),
            )
            .changed();
        ui.label(
            RichText::new(if settings.duration_sec <= 0.0 {
                "0 = selalu tampil / bawaan alert"
            } else {
                "lalu keluar sendiri, muncul lagi saat ada event"
            })
            .color(TEXT_MUTED)
            .size(11.0),
        );
    });
    let mut combo = |ui: &mut egui::Ui,
                     label: &str,
                     salt: &str,
                     value: &mut String,
                     options: &[(&str, &str)]| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).size(12.0));
            let current = options
                .iter()
                .find(|(id, _)| *id == value.as_str())
                .map(|(_, text)| *text)
                .unwrap_or(value.as_str());
            egui::ComboBox::from_id_salt(salt)
                .selected_text(current)
                .width(240.0)
                .show_ui(ui, |ui| {
                    for (id, text) in options {
                        if ui.selectable_label(value == id, *text).clicked() && value != id {
                            *value = (*id).to_string();
                            changed = true;
                        }
                    }
                });
        });
    };
    combo(
        ui,
        "Cara datang:",
        "anim_enter",
        &mut settings.enter,
        &ANIM_ENTER,
    );
    combo(
        ui,
        "Cara pergi:",
        "anim_exit",
        &mut settings.exit,
        &ANIM_EXIT,
    );
    combo(
        ui,
        "Efek saat tetap tampil:",
        "anim_idle",
        &mut settings.idle,
        &ANIM_IDLE,
    );
    changed
}

/// Tampilan block at the TOP of every overlay plug-in layer's
/// Properties (Branding Roda Teks, Aktivitas Live, Alert, Top 3,
/// Target Gift, Chat, Tulisan Berjalan, plug-in lain): Warna tema /
/// Background / Font dropdowns, applied on Done via ?theme=&bg=&font=.
pub(super) fn ui_overlay_appearance_settings(
    ui: &mut egui::Ui,
    settings: &mut OverlayAnimSettings,
) -> bool {
    let mut changed = false;
    ui.separator();
    ui.label(
        RichText::new("Tampilan Overlay")
            .strong()
            .size(13.0)
            .color(TEXT_PRIMARY),
    );
    let mut combo = |ui: &mut egui::Ui,
                     label: &str,
                     salt: &str,
                     value: &mut String,
                     options: &[(&str, &str)]| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).size(12.0));
            let current = options
                .iter()
                .find(|(id, _)| *id == value.as_str())
                .map(|(_, text)| *text)
                .unwrap_or(value.as_str());
            egui::ComboBox::from_id_salt(salt)
                .selected_text(current)
                .width(240.0)
                .show_ui(ui, |ui| {
                    for (id, text) in options {
                        if ui.selectable_label(value == id, *text).clicked() && value != id {
                            *value = (*id).to_string();
                            changed = true;
                        }
                    }
                });
        });
    };
    combo(ui, "Warna tema:", "overlay_theme", &mut settings.theme, &OVERLAY_THEMES);
    combo(ui, "Background:", "overlay_bg", &mut settings.bg, &OVERLAY_BG);
    combo(ui, "Font:", "overlay_font", &mut settings.font, &OVERLAY_FONT);
    ui.label(
        RichText::new("Klik Done buat menerapkan ke overlay ini.")
            .color(TEXT_MUTED)
            .size(11.0),
    );
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_and_frame_urls_match_the_local_endpoint_contract() {
        assert_eq!(
            overlay_url("dwda-overlay-pack", "index.html"),
            "http://127.0.0.1:8767/overlay/dwda-overlay-pack/index.html"
        );
        assert_eq!(
            overlay_url("gift-alert", "dist/alert page.html"),
            "http://127.0.0.1:8767/overlay/gift-alert/dist/alert%20page.html"
        );
        assert_eq!(
            frame_url("neon-wide"),
            "http://127.0.0.1:8767/overlay/_frame/neon-wide"
        );
        assert_eq!(FRAME_STYLES_PORTRAIT.len(), 6);
        assert_eq!(FRAME_STYLES_LANDSCAPE.len(), 6);
    }

    #[test]
    fn overlay_test_events_match_the_layer_kind() {
        let kinds = |show: Option<&str>| -> Vec<String> {
            overlay_test_events(show)
                .iter()
                .map(|e| e["kind"].as_str().unwrap_or_default().to_string())
                .collect()
        };
        assert_eq!(kinds(Some("alert")), ["gift"]);
        assert_eq!(kinds(Some("goal")), ["gift"]);
        assert_eq!(kinds(Some("top3")), ["gift"]);
        assert_eq!(kinds(Some("chat")), ["chat"]);
        assert_eq!(kinds(Some("activity")), ["chat", "gift", "follow", "share"]);
        assert_eq!(kinds(None), ["gift"]);
        // Only kinds the /overlay/test endpoint whitelists.
        for show in [None, Some("alert"), Some("chat"), Some("activity")] {
            for event in overlay_test_events(show) {
                assert!(matches!(
                    event["kind"].as_str(),
                    Some("gift" | "follow" | "share" | "chat" | "like" | "join")
                ));
            }
        }
    }

    #[test]
    fn branding_texts_clamp_to_min4_max10_and_encode() {
        // 2 lines pad up to 4 with defaults; empties dropped.
        let padded = clamp_branding_texts(&["SATU".into(), " ".into(), "DUA".into()]);
        assert_eq!(padded.len(), 4);
        assert_eq!(padded[0], "SATU");
        // 12 lines cap at 10.
        let many: Vec<String> = (0..12).map(|i| format!("T{i}")).collect();
        assert_eq!(clamp_branding_texts(&many).len(), 10);
        // URL: brand param replaced, other params preserved, encoded.
        let url = branding_url(
            "http://127.0.0.1:8767/overlay/dwda-overlay-pack/index.html?show=branding&brand=OLD&theme=purple",
            &["DWDA DEV".into(), "LIVE GAME".into()],
        );
        assert_eq!(
            url,
            "http://127.0.0.1:8767/overlay/dwda-overlay-pack/index.html?show=branding&theme=purple&brand=DWDA%20DEV%7CLIVE%20GAME"
        );
    }


    #[test]
    fn props_draft_keeps_typed_and_deleted_ticker_text() {
        // Regresi bug "kotak edit teks berjalan mati total": draft
        // harus mempertahankan ketikan/hapusan antar-frame, bukan
        // dibuat ulang dari layer tiap frame.
        let mut layer = ObsLayer::default();
        layer.id = "ticker-1".into();
        layer.payload = json!({
            "dwdaPlugin": "dwda-overlay-pack",
            "dwdaShow": "ticker",
            "dwdaTickerText": "Teks lama",
            "dwdaTickerSpeed": 1.0,
        });
        let mut draft = OverlayPropsDraft::from_layer(&layer);
        assert_eq!(draft.ticker.text, "Teks lama");
        // Simulasi backspace + ketik ulang di kotak edit.
        draft.ticker.text = "Teks baru".into();
        let current = OverlayPropsDraft::from_layer(&layer);
        assert_ne!(draft.ticker, current.ticker);
        // Hapus semua teks juga terdeteksi berubah (Done -> bawaan).
        draft.ticker.text = String::new();
        assert_ne!(draft.ticker, current.ticker);
        assert!(ticker_url("http://x/?show=ticker", &draft.ticker)
            .contains("ticker=Selamat%20datang"));
    }

    #[test]
    fn plugin_id_of_layer_from_payload_and_url() {
        let mut layer = ObsLayer::default();
        layer.payload = json!({"dwdaPlugin": "dwda-overlay-pack"});
        assert_eq!(plugin_id_of_layer(&layer).as_deref(), Some("dwda-overlay-pack"));
        // Layer lama tanpa marker: id dari URL overlay lokal.
        layer.payload = json!({});
        layer.source_key =
            "http://127.0.0.1:8767/overlay/dwda-overlay-pack/index.html?show=ticker".into();
        assert_eq!(plugin_id_of_layer(&layer).as_deref(), Some("dwda-overlay-pack"));
        // Frame bukan plugin.
        layer.source_key = "http://127.0.0.1:8767/overlay/_frame/neon".into();
        assert_eq!(plugin_id_of_layer(&layer), None);
    }

    #[test]
    fn ticker_url_replaces_text_and_speed_preserving_params() {
        let settings = TickerSettings { text: "Halo dunia & teman!".into(), speed: 1.5 };
        let url = ticker_url(
            "http://127.0.0.1:8767/overlay/dwda-overlay-pack/index.html?show=ticker&ticker=OLD&tickerSpeed=9&theme=blue",
            &settings,
        );
        assert_eq!(url, "http://127.0.0.1:8767/overlay/dwda-overlay-pack/index.html?show=ticker&theme=blue&ticker=Halo%20dunia%20%26%20teman%21&tickerSpeed=1.5");
        // Empty text falls back to the default; speed clamps.
        let empty = TickerSettings { text: "  ".into(), speed: 99.0 };
        let url = ticker_url("http://x/index.html?show=ticker", &empty);
        assert!(url.contains("ticker=Selamat%20datang"));
        assert!(url.ends_with("tickerSpeed=3"));
    }

    #[test]
    fn anim_settings_round_trip_through_url_and_payload() {
        let settings = OverlayAnimSettings {
            duration_sec: 5.0,
            enter: "left".into(),
            exit: "fade".into(),
            idle: "float".into(),
            theme: "purple".into(),
            bg: "dark".into(),
            font: "impact".into(),
        };
        // Other params survive; stale anim params are replaced.
        let url = settings.apply_to_url(
            "http://127.0.0.1:8767/overlay/dwda-overlay-pack/index.html?show=goal&goal=1000&dur=9&enter=pop",
        );
        assert_eq!(
            url,
            "http://127.0.0.1:8767/overlay/dwda-overlay-pack/index.html?show=goal&goal=1000&dur=5&enter=left&exit=fade&idle=float&theme=purple&bg=dark&font=impact"
        );
        // Duration 0 = always shown: no dur param.
        let always = OverlayAnimSettings::default();
        assert!(
            !always
                .apply_to_url("http://x/overlay/_frame/neon")
                .contains("dur=")
        );
        // Invalid stored values fall back to defaults.
        let mut layer_payload = json!({"dwdaAnim": {"durationSec": 999, "enter": "bogus", "exit": "left", "idle": "shine"}});
        let parsed = OverlayAnimSettings {
            duration_sec: layer_payload["dwdaAnim"]["durationSec"]
                .as_f64()
                .map(|v| (v as f32).clamp(0.0, 120.0))
                .unwrap_or(0.0),
            enter: valid_anim(Some("bogus"), &ANIM_ENTER, "pop"),
            exit: valid_anim(Some("left"), &ANIM_EXIT, "shrink"),
            idle: valid_anim(Some("shine"), &ANIM_IDLE, "glow"),
            theme: valid_anim(Some("bogus"), &OVERLAY_THEMES, "pink"),
            bg: valid_anim(Some("bogus"), &OVERLAY_BG, "transparent"),
            font: valid_anim(Some("bogus"), &OVERLAY_FONT, "modern"),
        };
        assert_eq!(parsed.duration_sec, 120.0);
        assert_eq!(parsed.enter, "pop");
        assert_eq!(parsed.exit, "left");
        assert_eq!(parsed.idle, "shine");
        assert_eq!(parsed.theme, "pink");
        layer_payload["dwdaAnim"] = settings.to_payload();
        assert_eq!(layer_payload["dwdaAnim"]["enter"], "left");
    }
}


/// Tulisan Berjalan (ticker) settings (owner request 2027-01-01):
/// free text + scroll speed, editable in the layer Properties,
/// stored in the payload (`dwdaTickerText` / `dwdaTickerSpeed`,
/// saved with the profile) and passed as `?ticker=...&tickerSpeed=...`.
pub(super) const TICKER_DEFAULT_TEXT: &str =
    "Selamat datang di live! Tap-tap layar, follow, dan kirim gift untuk mendukung host 💖";
pub(super) const TICKER_MAX_CHARS: usize = 300;

#[derive(Clone, PartialEq)]
pub(super) struct TickerSettings {
    pub text: String,
    /// Scroll speed multiplier: 1.0 = normal, 0.25 slow .. 3.0 fast.
    pub speed: f32,
}

impl Default for TickerSettings {
    fn default() -> Self {
        Self { text: TICKER_DEFAULT_TEXT.into(), speed: 1.0 }
    }
}

/// Draft pengaturan overlay di popup Properties, disimpan di state
/// aplikasi antar-frame. WAJIB persisten: egui immediate-mode, klo
/// nilai ini dibuat ulang dari layer tiap frame, ketikan/backspace di
/// kotak teks Tulisan Berjalan (dan pilihan dropdown tema/animasi)
/// langsung balik ke nilai lama di frame berikutnya — persis bug
/// "teksnya tidak bisa dihapus" yang dilaporkan pemilik 2027-01-02.
/// Draft dibuang saat Done/Cancel/popup ditutup; berubah atau tidak
/// dihitung dengan membandingkan draft vs nilai layer saat Done.
#[derive(Clone, PartialEq)]
pub(super) struct OverlayPropsDraft {
    pub layer_id: String,
    pub anim: OverlayAnimSettings,
    pub ticker: TickerSettings,
    pub branding_texts: Vec<String>,
    /// Nilai field schema Properties deklarasi plugin; None = belum
    /// diisi dari profile (diisi popup saat pertama dibuka).
    pub plugin_values: Option<std::collections::HashMap<String, Value>>,
}

impl OverlayPropsDraft {
    pub(super) fn from_layer(layer: &ObsLayer) -> Self {
        Self {
            layer_id: layer.id.clone(),
            anim: OverlayAnimSettings::from_layer(layer),
            ticker: ticker_settings_from_layer(layer),
            branding_texts: branding_texts_from_layer(layer),
            plugin_values: None,
        }
    }
}

pub(super) fn ticker_settings_from_layer(layer: &ObsLayer) -> TickerSettings {
    let text = layer
        .payload
        .get("dwdaTickerText")
        .and_then(|v| v.as_str())
        .map(|t| t.chars().take(TICKER_MAX_CHARS).collect::<String>())
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| TICKER_DEFAULT_TEXT.into());
    let speed = layer
        .payload
        .get("dwdaTickerSpeed")
        .and_then(|v| v.as_f64())
        .map(|v| (v as f32).clamp(0.25, 3.0))
        .unwrap_or(1.0);
    TickerSettings { text, speed }
}

/// Rewrite an overlay URL's `ticker` + `tickerSpeed` params,
/// preserving the rest (show/theme/bg/font/anim...).
pub(super) fn ticker_url(url: &str, settings: &TickerSettings) -> String {
    let (base, query) = url.split_once('?').unwrap_or((url, ""));
    let mut params: Vec<String> = query
        .split('&')
        .filter(|pair| {
            !pair.is_empty()
                && !matches!(pair.split('=').next(), Some("ticker") | Some("tickerSpeed"))
        })
        .map(str::to_string)
        .collect();
    let text: String = settings.text.trim().chars().take(TICKER_MAX_CHARS).collect();
    let text = if text.is_empty() { TICKER_DEFAULT_TEXT.to_string() } else { text };
    params.push(format!("ticker={}", percent_encode(&text)));
    params.push(format!("tickerSpeed={}", settings.speed.clamp(0.25, 3.0)));
    format!("{base}?{}", params.join("&"))
}

impl StudioLiteApp {
    /// Applies edited Tulisan Berjalan text/speed from Properties:
    /// persist in the layer payload (profile) and reload the layer
    /// URL so the overlay changes right away.
    pub(super) fn apply_ticker_settings(&mut self, layer_id: &str, settings: &TickerSettings) {
        let Some(layer) = self
            .active_scene_mut()
            .layers
            .iter_mut()
            .find(|l| l.id == layer_id)
        else {
            return;
        };
        let url = ticker_url(&layer.source_key.clone(), settings);
        layer.source_key = url.clone();
        if let Some(obj) = layer.payload.as_object_mut() {
            obj.insert("url".into(), json!(url));
            obj.insert("dwdaTickerText".into(), json!(settings.text.trim()));
            obj.insert(
                "dwdaTickerSpeed".into(),
                json!(settings.speed.clamp(0.25, 3.0)),
            );
        }
        self.browser_loading_layers
            .insert(layer_id.to_string(), Instant::now());
        self.mark_scene_dirty();
        if !self.studio_mode {
            self.trigger_scene_sync();
        }
        self.save_profile();
    }
}

/// "Tulisan Berjalan" editor in Properties: free-text box + speed
/// slider. Edits locals; caller applies on Done (Cancel discards).
pub(super) fn ui_ticker_settings(ui: &mut egui::Ui, settings: &mut TickerSettings) -> bool {
    let mut changed = false;
    ui.separator();
    ui.label(
        RichText::new("Tulisan Berjalan — Edit Teks")
            .strong()
            .size(13.0)
            .color(TEXT_PRIMARY),
    );
    ui.label(
        RichText::new("Ketik teksnya di sini, klik Done, langsung berubah di overlay.")
            .color(TEXT_MUTED)
            .size(11.0),
    );
    changed |= ui
        .add(
            egui::TextEdit::multiline(&mut settings.text)
                .desired_width(ui.available_width())
                .desired_rows(3)
                .char_limit(TICKER_MAX_CHARS)
                .hint_text("Teks tulisan berjalan..."),
        )
        .changed();
    ui.horizontal(|ui| {
        ui.label(RichText::new("Kecepatan jalan:").size(12.0));
        changed |= ui
            .add(
                egui::Slider::new(&mut settings.speed, 0.25..=3.0)
                    .suffix("x")
                    .fixed_decimals(2),
            )
            .changed();
        ui.label(
            RichText::new("1x = normal, makin besar makin cepat")
                .color(TEXT_MUTED)
                .size(11.0),
        );
    });
    changed
}

/// Branding Roda Teks defaults (owner request 2027-01-01, after the
/// RVTik Stream example): rotating wheel texts, editable 4-10 lines
/// in the layer Properties, stored in the payload
/// (`dwdaBrandingTexts`) and passed as `?brand=A|B|C`.
pub(super) const BRANDING_DEFAULT_TEXTS: [&str; 6] = [
    "DWDA DEV",
    "LIVE GAME",
    "JASA APLIKASI",
    "ANDROID NATIVE",
    "WEBSITE",
    "DESKTOP",
];
pub(super) const BRANDING_MIN_TEXTS: usize = 4;
pub(super) const BRANDING_MAX_TEXTS: usize = 10;

/// Clamp edited branding texts to the 4-10 rule: trim, drop empties,
/// cap each line, keep at most 10, pad with defaults up to 4.
pub(super) fn clamp_branding_texts(texts: &[String]) -> Vec<String> {
    let mut out: Vec<String> = texts
        .iter()
        .map(|t| t.trim().chars().take(40).collect::<String>())
        .filter(|t| !t.is_empty())
        .take(BRANDING_MAX_TEXTS)
        .collect();
    for def in BRANDING_DEFAULT_TEXTS {
        if out.len() >= BRANDING_MIN_TEXTS {
            break;
        }
        if !out.iter().any(|t| t == def) {
            out.push(def.to_string());
        }
    }
    out
}

pub(super) fn branding_texts_from_layer(layer: &ObsLayer) -> Vec<String> {
    let stored: Vec<String> = layer
        .payload
        .get("dwdaBrandingTexts")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if stored.is_empty() {
        BRANDING_DEFAULT_TEXTS
            .iter()
            .map(|t| t.to_string())
            .collect()
    } else {
        clamp_branding_texts(&stored)
    }
}

fn percent_encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Rewrite an overlay URL's `brand` param, preserving the rest.
pub(super) fn branding_url(url: &str, texts: &[String]) -> String {
    let (base, query) = url.split_once('?').unwrap_or((url, ""));
    let mut params: Vec<String> = query
        .split('&')
        .filter(|pair| !pair.is_empty() && pair.split('=').next() != Some("brand"))
        .map(str::to_string)
        .collect();
    let joined = texts
        .iter()
        .map(|t| percent_encode(t))
        .collect::<Vec<_>>()
        .join("%7C");
    params.push(format!("brand={joined}"));
    format!("{base}?{}", params.join("&"))
}

impl StudioLiteApp {
    /// Applies edited Branding Roda Teks lines from Properties:
    /// persist in the layer payload and reload the layer URL.
    pub(super) fn apply_branding_texts(&mut self, layer_id: &str, texts: &[String]) {
        let texts = clamp_branding_texts(texts);
        let Some(layer) = self
            .active_scene_mut()
            .layers
            .iter_mut()
            .find(|l| l.id == layer_id)
        else {
            return;
        };
        let url = branding_url(&layer.source_key.clone(), &texts);
        layer.source_key = url.clone();
        if let Some(obj) = layer.payload.as_object_mut() {
            obj.insert("url".into(), json!(url));
            obj.insert("dwdaBrandingTexts".into(), json!(texts));
        }
        self.browser_loading_layers
            .insert(layer_id.to_string(), Instant::now());
        self.mark_scene_dirty();
        if !self.studio_mode {
            self.trigger_scene_sync();
        }
        self.save_profile();
    }

    /// Theme cards (Extension Hub): apply an accent theme to every
    /// layer of one overlay kind in the active scene. Returns how
    /// many layers changed (0 = overlay not in the scene yet).
    pub(super) fn apply_overlay_theme_to_show(&mut self, show: &str, theme: &str) -> usize {
        let ids: Vec<String> = self
            .active_scene()
            .layers
            .iter()
            .filter(|l| is_overlay_plugin_layer(l) && overlay_show_of(l).as_deref() == Some(show))
            .map(|l| l.id.clone())
            .collect();
        for id in &ids {
            let mut settings = self
                .active_scene()
                .layers
                .iter()
                .find(|l| &l.id == id)
                .map(OverlayAnimSettings::from_layer)
                .unwrap_or_default();
            settings.theme = theme.to_string();
            self.apply_overlay_anim_settings(id, &settings);
        }
        ids.len()
    }

    /// Current accent theme of the first layer of one overlay kind.
    pub(super) fn overlay_theme_of_show(&self, show: &str) -> Option<String> {
        self.active_scene()
            .layers
            .iter()
            .find(|l| is_overlay_plugin_layer(l) && overlay_show_of(l).as_deref() == Some(show))
            .map(|l| OverlayAnimSettings::from_layer(l).theme)
    }
}

/// "Input Teks" editor for Branding Roda Teks in Properties: one
/// field per line, add/remove rows, min 4 / max 10 enforced by the
/// buttons. Edits locals; caller applies on Done.
pub(super) fn ui_branding_texts_settings(ui: &mut egui::Ui, texts: &mut Vec<String>) -> bool {
    let mut changed = false;
    ui.separator();
    ui.label(
        RichText::new("Branding Roda Teks — Input Teks")
            .strong()
            .size(13.0)
            .color(TEXT_PRIMARY),
    );
    ui.label(
        RichText::new(
            "Teksnya berputar kayak roda, yang di tengah menyala besar.              Minimal 4 baris, maksimal 10 baris.",
        )
        .color(TEXT_MUTED)
        .size(11.0),
    );
    let mut remove_at: Option<usize> = None;
    for i in 0..texts.len() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{}.", i + 1)).size(12.0));
            changed |= ui
                .add(
                    egui::TextEdit::singleline(&mut texts[i])
                        .desired_width(280.0)
                        .char_limit(40),
                )
                .changed();
            if ui
                .add_enabled(texts.len() > BRANDING_MIN_TEXTS, egui::Button::new("Hapus"))
                .clicked()
            {
                remove_at = Some(i);
            }
        });
    }
    if let Some(i) = remove_at {
        texts.remove(i);
        changed = true;
    }
    if ui
        .add_enabled(
            texts.len() < BRANDING_MAX_TEXTS,
            egui::Button::new("+ Tambah Teks"),
        )
        .clicked()
    {
        texts.push(String::new());
        changed = true;
    }
    changed
}

/// Target Gift settings block inside the layer Properties popup
/// (resizable studio modal): progress, target editor + presets, reset.
/// Edits locals; the caller applies them after the modal so Cancel
/// discards the change like every other property.
pub(super) fn ui_gift_goal_settings(
    ui: &mut egui::Ui,
    collected: u64,
    target: &mut u64,
    reset_clicked: &mut bool,
) -> bool {
    use crate::app::gift_goal::{format_coins, goal_percent};
    let percent = goal_percent(collected, (*target).max(1));
    ui.separator();
    ui.label(
        RichText::new("Pengaturan Target Gift")
            .strong()
            .size(13.0)
            .color(TEXT_PRIMARY),
    );
    ui.add(
        egui::ProgressBar::new(percent as f32 / 100.0)
            .text(format!(
                "{}/{} koin · {percent}%",
                format_coins(collected),
                format_coins((*target).max(1))
            ))
            .fill(STATE_AMBER),
    );
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Target (koin):").size(12.0));
        changed |= ui
            .add(
                egui::DragValue::new(target)
                    .range(1..=100_000_000)
                    .speed(10.0),
            )
            .changed();
        for preset in [100u64, 500, 1000, 5000, 10000] {
            if ui.small_button(format_coins(preset)).clicked() {
                *target = preset;
                changed = true;
            }
        }
    });
    ui.horizontal(|ui| {
        if ui.button("Reset total terkumpul").clicked() {
            *reset_clicked = true;
        }
        ui.label(
            RichText::new("Bar bergerak otomatis tiap gift masuk.")
                .color(TEXT_MUTED)
                .size(11.0),
        );
    });
    changed
}


impl StudioLiteApp {
    /// Generic Plugins dock: every installed DWDA plug-in of ANY kind
    /// shows up here automatically (capabilities from its manifest).
    /// Overlay-capable plug-ins can be added to the scene, panel-capable
    /// ones open their own HTML panel (served locally with the live
    /// event stream + DWDA bridge), sound ones feed the Soundboard.
    pub(in crate::app) fn ui_dock_plugins(&mut self, ui: &mut egui::Ui, _inner_rect: Rect) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("🧩 Plugins DWDA").strong());
            if ui
                .button("🔄 Scan Plugin Terbaru")
                .on_hover_text("Baca ulang katalog plugin DWDA di Extension Hub")
                .clicked()
            {
                self.hub.open = true;
                self.start_catalog_fetch();
            }
        });
        ui.small(
            "Semua jenis plugin langsung dikenali dari manifest-nya — \
             plugin baru tidak perlu update aplikasi.",
        );
        ui.add_space(6.0);
        let exts = self.hub.user_exts.clone();
        if exts.is_empty() {
            ui.small("Belum ada plugin terpasang. Pasang di Extension Hub > Plugin DWDA.");
            return;
        }
        let mut add_choice: Option<OverlayPluginChoice> = None;
        let mut props_ext: Option<studio_core::extensions::InstalledExtension> = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for ext in &exts {
                ui.horizontal(|ui| {
                    let mut title = ext.name.clone();
                    if !ext.version.is_empty() {
                        title.push_str(&format!(" {}", ext.version));
                    }
                    ui.label(RichText::new(title).strong().size(13.0));
                    if !ext.present {
                        ui.label(RichText::new("folder hilang").color(STATE_RED).size(11.0));
                    }
                });
                let kind = if ext.kind.is_empty() { "plugin" } else { &ext.kind };
                let mut meta = format!("Jenis: {kind}");
                if !ext.capabilities.is_empty() {
                    meta.push_str(&format!(" · {}", ext.capabilities.join(", ")));
                }
                ui.small(meta);
                if !ext.description.is_empty() {
                    ui.small(&ext.description);
                }
                ui.horizontal(|ui| {
                    if ext.is_source_plugin() && ui.button("➕ Tambah ke Scene").clicked() {
                        add_choice = Some(OverlayPluginChoice {
                            id: ext.id.clone(),
                            name: ext.name.clone(),
                            entry: ext.entry.clone(),
                            width: if ext.width == 0 { 800 } else { ext.width },
                            height: if ext.height == 0 { 600 } else { ext.height },
                        });
                    }
                    if ext.present
                        && ext.has_capability("panel")
                        && !ext.panel_page().is_empty()
                        && ui.button("🪟 Buka Panel").clicked()
                    {
                        let url = format!(
                            "http://127.0.0.1:8767/plugin/{}/{}",
                            ext.id,
                            ext.panel_page()
                        );
                        open_plugin_panel_url(&url);
                    }
                    if ui
                        .button("⚙ Properties")
                        .on_hover_text("Pengaturan plugin ini")
                        .clicked()
                    {
                        props_ext = Some(ext.clone());
                    }
                    if ext.has_capability("sound") {
                        ui.small("Efek suara: tab Soundboard");
                    }
                    if !ext.triggers.is_empty() {
                        ui.small(format!("{} trigger otomatis", ext.triggers.len()));
                    }
                });
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);
            }
        });
        if let Some(choice) = add_choice {
            self.add_overlay_plugin_layer(&choice);
        }
        if let Some(ext) = props_ext {
            self.open_plugin_properties_installed(&ext);
        }
    }
}

/// Popup Properties milik satu plugin DWDA (dari klik kanan layer,
/// Extension Hub, atau tab Plugins). Draft nilai disimpan di state
/// antar-frame — sama alasannya dengan OverlayPropsDraft: klo dibuat
/// ulang tiap frame, ketikan langsung balik dan kotak terasa mati.
#[derive(Clone)]
pub(super) struct PluginPropertiesPopup {
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: String,
    pub description: String,
    pub capabilities: Vec<String>,
    pub properties: Vec<studio_core::extensions::PluginProperty>,
    pub installed: bool,
    pub values: std::collections::HashMap<String, Value>,
}

/// Plugin id pemilik sebuah layer: marker payload dulu, lalu URL
/// overlay/plugin lokal (layer lama hasil tambah manual).
pub(super) fn plugin_id_of_layer(layer: &ObsLayer) -> Option<String> {
    if let Some(id) = layer.payload.get("dwdaPlugin").and_then(|v| v.as_str()) {
        if !id.is_empty() {
            return Some(id.to_string());
        }
    }
    for marker in ["127.0.0.1:8767/overlay/", "127.0.0.1:8767/plugin/"] {
        if let Some(rest) = layer.source_key.split(marker).nth(1) {
            let id = rest.split(['/', '?', '#']).next().unwrap_or_default();
            if !id.is_empty() && id != "_frame" {
                return Some(id.to_string());
            }
        }
    }
    None
}

/// Render field-field schema Properties plugin secara generik.
/// Mengedit `values` (draft persisten pemanggil); true klo berubah.
pub(super) fn ui_plugin_property_fields(
    ui: &mut egui::Ui,
    properties: &[studio_core::extensions::PluginProperty],
    values: &mut std::collections::HashMap<String, Value>,
) -> bool {
    let mut changed = false;
    for field in properties {
        let entry = values
            .entry(field.key.clone())
            .or_insert_with(|| field.default.clone());
        ui.label(RichText::new(&field.label).strong().size(12.0));
        match field.kind.as_str() {
            "boolean" => {
                let mut on = entry.as_bool().unwrap_or(false);
                if ui.checkbox(&mut on, "Aktif").changed() {
                    *entry = json!(on);
                    changed = true;
                }
            }
            "number" => {
                let mut num = entry.as_f64().unwrap_or(0.0);
                let mut drag = egui::DragValue::new(&mut num).speed(1.0);
                if let (Some(min), Some(max)) = (field.min, field.max) {
                    drag = drag.range(min..=max);
                }
                if ui.add(drag).changed() {
                    *entry = json!(num);
                    changed = true;
                }
            }
            "select" => {
                let mut current = entry
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                if current.is_empty() {
                    current = field.options.first().cloned().unwrap_or_default();
                }
                egui::ComboBox::from_id_salt(("plugin_prop", field.key.as_str()))
                    .selected_text(current.clone())
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        for option in &field.options {
                            if ui
                                .selectable_value(&mut current, option.clone(), option)
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
                if changed {
                    *entry = json!(current);
                }
            }
            _ => {
                let mut text = entry.as_str().unwrap_or_default().to_string();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut text)
                            .desired_width(ui.available_width()),
                    )
                    .changed()
                {
                    *entry = json!(text);
                    changed = true;
                }
            }
        }
        if !field.help.is_empty() {
            ui.label(RichText::new(&field.help).color(TEXT_MUTED).size(11.0));
        }
        ui.add_space(4.0);
    }
    changed
}

impl StudioLiteApp {
    /// Item menu klik kanan untuk layer plugin: deklarasi manifest
    /// plugin itu klo ada; plugin lama tanpa deklarasi tetap dapat
    /// item bawaan host (Pengaturan/Tes/Hapus) di bagian plugin.
    pub(super) fn plugin_menu_items_for_layer(
        &self,
        layer: &ObsLayer,
    ) -> Vec<studio_core::extensions::PluginMenuItem> {
        if !is_overlay_plugin_layer(layer) {
            return Vec::new();
        }
        if let Some(plugin_id) = plugin_id_of_layer(layer)
            && let Some(ext) = self
                .hub
                .user_exts
                .iter()
                .find(|ext| ext.id == plugin_id && ext.present)
            && !ext.context_menu.is_empty()
        {
            return ext.context_menu.clone();
        }
        vec![
            studio_core::extensions::PluginMenuItem {
                id: "pengaturan".into(),
                label: "⚙ Pengaturan (Properties)".into(),
                action: "properties".into(),
            },
            studio_core::extensions::PluginMenuItem {
                id: "tes-overlay".into(),
                label: "▶ Tes Overlay (Simulasi)".into(),
                action: "test_overlay".into(),
            },
            studio_core::extensions::PluginMenuItem {
                id: "hapus-layer".into(),
                label: "🗑 Hapus Layer Plugin".into(),
                action: "remove".into(),
            },
        ]
    }

    pub(super) fn open_plugin_properties_installed(
        &mut self,
        ext: &studio_core::extensions::InstalledExtension,
    ) {
        let values = self
            .profile
            .plugin_properties
            .get(&ext.id)
            .cloned()
            .unwrap_or_default();
        self.plugin_properties_popup = Some(PluginPropertiesPopup {
            id: ext.id.clone(),
            name: ext.name.clone(),
            version: ext.version.clone(),
            kind: ext.kind.clone(),
            description: ext.description.clone(),
            capabilities: ext.capabilities.clone(),
            properties: ext.properties.clone(),
            installed: ext.present,
            values,
        });
    }

    pub(super) fn open_plugin_properties_catalog(
        &mut self,
        plugin: &studio_core::extensions::CatalogPlugin,
    ) {
        if let Some(ext) = self
            .hub
            .user_exts
            .iter()
            .find(|ext| ext.id == plugin.id && ext.present)
            .cloned()
        {
            self.open_plugin_properties_installed(&ext);
            return;
        }
        let values = self
            .profile
            .plugin_properties
            .get(&plugin.id)
            .cloned()
            .unwrap_or_default();
        self.plugin_properties_popup = Some(PluginPropertiesPopup {
            id: plugin.id.clone(),
            name: plugin.name.clone(),
            version: plugin.version.clone(),
            kind: plugin.kind.clone(),
            description: plugin.description.clone(),
            capabilities: plugin.capabilities.clone(),
            properties: plugin.properties.clone(),
            installed: false,
            values,
        });
    }

    /// Jalankan aksi item menu klik kanan deklarasi plugin. Aksi host
    /// dikenal diteruskan ke jalur layer yang sudah ada; `set:k=v`
    /// menyimpan nilai Properties plugin; sisanya diabaikan (sudah
    /// disaring saat plugin dipasang).
    pub(super) fn apply_plugin_menu_action(&mut self, layer_id: &str, action: &str) {
        match action {
            "properties" => self.apply_layer_action(layer_id, LayerAction::Properties),
            "filters" => self.apply_layer_action(layer_id, LayerAction::Filters),
            "duplicate" => self.apply_layer_action(layer_id, LayerAction::Duplicate),
            "toggle_visible" => {
                self.apply_layer_action(layer_id, LayerAction::ToggleVisible)
            }
            "toggle_lock" => self.apply_layer_action(layer_id, LayerAction::ToggleLock),
            "move_up" => self.apply_layer_action(layer_id, LayerAction::MoveUp),
            "move_down" => self.apply_layer_action(layer_id, LayerAction::MoveDown),
            "remove" => self.apply_layer_action(layer_id, LayerAction::Remove),
            "test_overlay" => {
                let show = self
                    .active_scene()
                    .layers
                    .iter()
                    .find(|l| l.id == layer_id)
                    .and_then(overlay_show_of);
                send_overlay_test(show);
            }
            "plugin_properties" => {
                let ext = self
                    .active_scene()
                    .layers
                    .iter()
                    .find(|l| l.id == layer_id)
                    .and_then(plugin_id_of_layer)
                    .and_then(|plugin_id| {
                        self.hub
                            .user_exts
                            .iter()
                            .find(|ext| ext.id == plugin_id)
                            .cloned()
                    });
                if let Some(ext) = ext {
                    self.open_plugin_properties_installed(&ext);
                }
            }
            _ => {
                if let Some((key, raw)) = action
                    .strip_prefix("set:")
                    .and_then(|rest| rest.split_once('='))
                    && let Some(plugin_id) = self
                        .active_scene()
                        .layers
                        .iter()
                        .find(|l| l.id == layer_id)
                        .and_then(plugin_id_of_layer)
                {
                    let value = if raw == "true" {
                        json!(true)
                    } else if raw == "false" {
                        json!(false)
                    } else if let Ok(num) = raw.parse::<f64>() {
                        json!(num)
                    } else {
                        json!(raw)
                    };
                    self.profile
                        .plugin_properties
                        .entry(plugin_id)
                        .or_default()
                        .insert(key.to_string(), value);
                    self.save_profile();
                    let plugin_id = plugin_id.clone();
                    self.apply_plugin_property_values_to_layers(&plugin_id);
                }
            }
        }
    }

    /// Teruskan nilai Properties plugin ke layer-layernya di scene
    /// aktif sebagai query param URL (plugin membacanya dari
    /// location.search), simpan juga di payload layer.
    pub(super) fn apply_plugin_property_values_to_layers(&mut self, plugin_id: &str) {
        let values = self
            .profile
            .plugin_properties
            .get(plugin_id)
            .cloned()
            .unwrap_or_default();
        if values.is_empty() {
            return;
        }
        let mut changed_ids: Vec<String> = Vec::new();
        for layer in &mut self.active_scene_mut().layers {
            if plugin_id_of_layer(layer).as_deref() != Some(plugin_id) {
                continue;
            }
            let (base, query) = layer
                .source_key
                .split_once('?')
                .unwrap_or((layer.source_key.as_str(), ""));
            let base = base.to_string();
            let mut params: Vec<String> = query
                .split('&')
                .filter(|pair| {
                    !pair.is_empty()
                        && !values.contains_key(pair.split('=').next().unwrap_or_default())
                })
                .map(str::to_string)
                .collect();
            let mut keys: Vec<&String> = values.keys().collect();
            keys.sort();
            for key in keys {
                let raw = match &values[key] {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                params.push(format!("{key}={}", percent_encode(&raw)));
            }
            let url = format!("{base}?{}", params.join("&"));
            if url != layer.source_key {
                layer.source_key = url.clone();
                if let Some(obj) = layer.payload.as_object_mut() {
                    obj.insert("url".into(), json!(url));
                    obj.insert(
                        "dwdaPluginProperties".into(),
                        serde_json::to_value(&values).unwrap_or_default(),
                    );
                }
                changed_ids.push(layer.id.clone());
            }
        }
        if !changed_ids.is_empty() {
            for id in changed_ids {
                self.browser_loading_layers.insert(id, Instant::now());
            }
            self.mark_scene_dirty();
            if !self.studio_mode {
                self.trigger_scene_sync();
            }
        }
    }

    /// Popup Properties plugin: field schema generik klo plugin
    /// mendeklarasikan, klo tidak popup info yang menjelaskan plugin
    /// ini tidak punya pengaturan tambahan (bukan tombol mati).
    pub(in crate::app) fn ui_modal_plugin_properties(&mut self, ctx: &egui::Context) {
        let Some(mut popup) = self.plugin_properties_popup.take() else {
            return;
        };
        let mut open = true;
        let mut save = false;
        let mut close = false;
        let title = format!("⚙ Properties — {}", popup.name);
        show_studio_modal(
            ctx,
            "dwda_plugin_properties_modal",
            title,
            Some(ObsIcon::Gear),
            440.0,
            &mut open,
            |ui, _inner_w| {
                let mut meta = format!(
                    "Jenis: {}",
                    if popup.kind.is_empty() { "plugin" } else { &popup.kind }
                );
                if !popup.version.is_empty() {
                    meta.push_str(&format!(" · Versi {}", popup.version));
                }
                if !popup.capabilities.is_empty() {
                    meta.push_str(&format!(
                        " · Kemampuan: {}",
                        popup.capabilities.join(", ")
                    ));
                }
                ui.label(RichText::new(meta).color(TEXT_SECONDARY).size(11.5));
                if !popup.description.is_empty() {
                    ui.label(
                        RichText::new(&popup.description)
                            .color(TEXT_MUTED)
                            .size(11.5),
                    );
                }
                if !popup.installed {
                    ui.label(
                        RichText::new(
                            "Plugin ini belum terpasang. Pasang dulu lewat \
                             Download / Pasang; pengaturan di bawah tetap \
                             bisa disiapkan dan tersimpan.",
                        )
                        .color(STATE_AMBER)
                        .size(11.5),
                    );
                }
                ui.separator();
                if popup.properties.is_empty() {
                    ui.label(
                        RichText::new(
                            "Plugin ini tidak punya pengaturan tambahan. \
                             Pengaturan overlay-nya (tema, background, font, \
                             animasi, teks) ada di klik kanan layer plugin \
                             di scene > Pengaturan (Properties).",
                        )
                        .size(12.0),
                    );
                } else {
                    ui_plugin_property_fields(ui, &popup.properties, &mut popup.values);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if !popup.properties.is_empty()
                        && ui
                            .add(
                                egui::Button::new("💾 Simpan Pengaturan")
                                    .fill(OBS_BLUE_SELECTED),
                            )
                            .clicked()
                    {
                        save = true;
                    }
                    if ui.button("Tutup").clicked() {
                        close = true;
                    }
                });
            },
        );
        if save {
            self.profile
                .plugin_properties
                .insert(popup.id.clone(), popup.values.clone());
            self.save_profile();
            self.apply_plugin_property_values_to_layers(&popup.id.clone());
            self.hub.user_message = format!("Pengaturan plugin '{}' tersimpan.", popup.name);
            return;
        }
        if open && !close {
            self.plugin_properties_popup = Some(popup);
        }
    }
}

/// Opens a plug-in HTML panel in the default browser (the panel page is
/// served by the app itself on 127.0.0.1 with live events + bridge).
fn open_plugin_panel_url(url: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("cmd").args(["/C", "start", "", url]).spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
}
