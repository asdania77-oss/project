use super::*;
use crate::app::ui_kit as kit;
use crate::obs_model::LiveFeedSettings;

#[derive(Default)]
pub(super) struct Changes {
    pub regen: bool,
    pub modified: bool,
    pub typed: bool,
    pub pick_sound: Option<LiveFeedKind>,
    pub test: Option<LiveFeedKind>,
    pub pick_bg: bool,
    pub clear_bg: bool,
    pub transform: bool,
    pub group: bool,
}

const PRESETS: [FeedCssPreset; 7] = {
    let [a, b, c] = FeedCssPreset::FEATURED;
    let [d, e, f, g] = FeedCssPreset::ALL;
    [a, b, c, d, e, f, g]
};
fn file_label<'a>(path: &'a str, fallback: &'static str) -> &'a str {
    if path.is_empty() {
        fallback
    } else {
        Path::new(path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(path)
    }
}

fn settings_column(
    ui: &mut egui::Ui,
    layer: &mut ObsLayer,
    feed: &mut LiveFeedSettings,
    c: &mut Changes,
) {
    kit::group_card(ui, |ui| {
        kit::section_header(ui, "Events & timing");
        ui.horizontal_wrapped(|ui| {
            c.regen |= ui
                .checkbox(&mut layer.alert_show_follow, "Follow")
                .changed();
            c.regen |= ui.checkbox(&mut layer.alert_show_gift, "Gift").changed();
            c.regen |= ui.checkbox(&mut layer.alert_show_share, "Share").changed();
        });
        c.regen |= kit::form_row(ui, "Duration", |ui| {
            kit::num_field(ui, &mut layer.alert_duration_sec, 2.0..=15.0, " s")
        })
        .changed();
    });
    ui.add_space(kit::SP_2);
    kit::group_card(ui, |ui| {
        kit::section_header(ui, "Alert audio");
        c.modified |= ui
            .checkbox(&mut feed.sound_enabled, "Enable sound")
            .changed();
        for (kind, title, default) in [
            (LiveFeedKind::Follow, "Follow", "TikTok OG (ding.wav)"),
            (LiveFeedKind::Gift, "Gift", "TikTok OG (coins.wav)"),
            (LiveFeedKind::Share, "Share", "Studio Share Chime"),
        ] {
            ui.horizontal(|ui| {
                let enabled = match kind {
                    LiveFeedKind::Follow => &mut feed.sound_follow,
                    LiveFeedKind::Gift => &mut feed.sound_gift,
                    _ => &mut feed.sound_share,
                };
                c.modified |= ui.checkbox(enabled, title).changed();
                let path = feed.custom_sound_for(kind);
                let label = file_label(path, default);
                let custom = !path.is_empty();
                let slot = (ui.available_width() - if custom { 164. } else { 110. }).max(28.);
                ui.allocate_ui(Vec2::new(slot, kit::SP_5), |ui| {
                    kit::hint(ui, label).on_hover_text(label);
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if custom
                        && kit::confirm_reset(
                            ui,
                            "Reset",
                            "Restore the built-in sound for this event?",
                        )
                    {
                        match kind {
                            LiveFeedKind::Follow => feed.custom_sound_follow.clear(),
                            LiveFeedKind::Gift => feed.custom_sound_gift.clear(),
                            _ => feed.custom_sound_share.clear(),
                        }
                        c.modified = true;
                    }
                    if kit::button_small(ui, "Import…").clicked() {
                        c.pick_sound = Some(kind);
                    }
                    if kit::button_small(ui, "Test").clicked() {
                        c.test = Some(kind);
                    }
                });
            });
        }
    });
    ui.add_space(kit::SP_2);
    kit::group_card(ui, |ui| {
        kit::section_header(ui, "Appearance");
        c.regen |= ui
            .checkbox(&mut layer.alert_light_card, "Light card")
            .changed();
        kit::form_row(ui, "Background", |ui| {
            let path = feed.alert_bg_image_path.trim();
            let label = file_label(path, "None");
            let custom = !path.is_empty();
            let width = (ui.available_width() - if custom { 124. } else { 70. }).max(30.);
            ui.allocate_ui(Vec2::new(width, kit::SP_5), |ui| {
                kit::hint(ui, label).on_hover_text(label);
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if custom
                    && kit::confirm_reset(
                        ui,
                        "Clear",
                        "Remove the background image from this alert?",
                    )
                {
                    feed.alert_bg_image_path.clear();
                    c.clear_bg = true;
                    c.modified = true;
                    c.regen = true;
                }
                if kit::button_small(ui, "Import…")
                    .on_hover_text("PNG, JPG, WEBP or GIF")
                    .clicked()
                {
                    c.pick_bg = true;
                }
            });
        });
        ui.horizontal(|ui| {
            let toggled = ui
                .checkbox(&mut feed.alert_use_custom_bg_color, "Custom tint color")
                .changed();
            let edited = feed.alert_use_custom_bg_color
                && ui
                    .color_edit_button_srgba_unmultiplied(&mut feed.alert_bg_rgba)
                    .changed();
            if toggled || edited {
                c.modified = true;
                c.regen = true;
            }
        });
    });
}

fn css_editor(ui: &mut egui::Ui, css: &mut String) -> (bool, Rect) {
    let font = FontId::monospace(kit::TS_CODE);
    let min = (ui.fonts(|f| f.row_height(&font)) * 8.).ceil() + kit::SP_2;
    let mut changed = false;
    let frame = egui::Frame::new()
        .fill(BG_STAGE)
        .stroke(Stroke::new(1., BORDER_CONTROL))
        .corner_radius(kit::R_CONTROL)
        .inner_margin(Margin::same(kit::SP_1 as i8))
        .show(ui, |ui| {
            let width = ui.available_width();
            egui::Resize::default()
                .id_salt("alert_css_height")
                .resizable([false, true])
                .with_stroke(false)
                .default_size(Vec2::new(width, min))
                .min_size(Vec2::new(width, min))
                .max_size(Vec2::new(width, 260.))
                .show(ui, |ui| {
                    let height = ui.available_height().clamp(min, 260.);
                    egui::ScrollArea::vertical()
                        .id_salt("alert_custom_css_scroll")
                        .min_scrolled_height(height)
                        .max_height(height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            changed = ui
                                .add(
                                    egui::TextEdit::multiline(css)
                                        .code_editor()
                                        .font(font)
                                        .desired_rows(8)
                                        .margin(Margin::same(kit::SP_1 as i8))
                                        .desired_width(ui.available_width())
                                        .frame(false)
                                        .hint_text(":root {\n  --card-radius: 8px;\n  --follow-color: #00f2ea;\n}"),
                                )
                                .changed();
                        });
                });
        });
    (changed, frame.response.rect)
}

fn design_column(
    ui: &mut egui::Ui,
    layer: &mut ObsLayer,
    feed: &mut LiveFeedSettings,
    texture: Option<egui::TextureId>,
    pending: bool,
    c: &mut Changes,
) {
    kit::group_card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Live preview")
                    .strong()
                    .size(kit::TS_SECTION)
                    .color(TEXT_PRIMARY),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                c.regen |= ui
                    .checkbox(&mut layer.alert_preview_always, "Pin on canvas")
                    .on_hover_text("Keep preview visible for positioning")
                    .changed();
            });
        });
        ui.horizontal(|ui| {
            let width = ((ui.available_width() - kit::SP_2 * 2.) / 3.).floor();
            for (kind, label) in [
                (LiveFeedKind::Follow, "Follow"),
                (LiveFeedKind::Gift, "Gift"),
                (LiveFeedKind::Share, "Share"),
            ] {
                if kit::chip(ui, label, false, width).clicked() {
                    c.test = Some(kind);
                }
            }
        });
        let (stage, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 144.), Sense::hover());
        let paint = ui.painter();
        paint.rect(
            stage,
            kit::R_CONTROL,
            BG_STAGE,
            Stroke::new(1., BORDER_CONTROL),
            StrokeKind::Inside,
        );
        if let Some(tex) = texture {
            let w = (stage.width() - kit::SP_2).min(
                (stage.height() - kit::SP_5) * ALERT_BOX_DEFAULT_W as f32
                    / ALERT_BOX_DEFAULT_H as f32,
            );
            let area = Rect::from_center_size(
                stage.center(),
                Vec2::new(
                    w,
                    w * ALERT_BOX_DEFAULT_H as f32 / ALERT_BOX_DEFAULT_W as f32,
                ),
            );
            paint.image(
                tex,
                area,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                Color32::WHITE,
            );
        } else {
            paint.text(
                stage.center(),
                egui::Align2::CENTER_CENTER,
                "Choose an event to test",
                FontId::proportional(kit::TS_LABEL),
                TEXT_SECONDARY,
            );
        }
        let status = match (layer.visible, pending) {
            (true, false) => "",
            (true, true) => "Applying CSS…",
            (false, true) => "Source hidden · Applying CSS…",
            (false, false) => "Source hidden",
        };
        if !status.is_empty() {
            paint.text(
                stage.left_bottom() + Vec2::new(kit::SP_2, -kit::SP_1),
                egui::Align2::LEFT_BOTTOM,
                status,
                FontId::proportional(kit::TS_HINT),
                TEXT_SECONDARY,
            );
        }
    });
    ui.add_space(kit::SP_2);
    kit::group_card(ui, |ui| {
        kit::section_header(ui, "Custom CSS");
        if let Some(preset) = kit::chip_grid(ui, &PRESETS, 4, |p| {
            (
                match p {
                    FeedCssPreset::GlassOverlay => "Glass",
                    FeedCssPreset::MinimalClean => "Minimal",
                    FeedCssPreset::TacticalDefault => "Tactical",
                    _ => p.label(),
                },
                feed.alert_custom_css == p.css_source(),
            )
        }) {
            feed.alert_custom_css = preset.css_source().into();
            c.modified = true;
            c.regen = true;
        }
        if css_editor(ui, &mut feed.alert_custom_css).0 {
            c.modified = true;
            c.typed = true;
            c.regen = true;
        }
        if kit::confirm_reset(
            ui,
            "Reset default",
            "Replace the current CSS with Comic Pop?",
        ) {
            feed.alert_custom_css = FeedCssPreset::Comic.css_source().into();
            c.modified = true;
            c.regen = true;
        }
    });
}

fn transform(ui: &mut egui::Ui, layer: &mut ObsLayer) -> bool {
    let mut changed = false;
    egui::CollapsingHeader::new(
        RichText::new("Transform & Crop")
            .size(kit::TS_SECTION)
            .strong()
            .color(TEXT_PRIMARY),
    )
    .default_open(false)
    .show(ui, |ui| {
        let mut edges = layer.crop_edges();
        let croppable = layer.kind.supports_crop();
        let mut crop = false;
        ui.horizontal_wrapped(|ui| {
            changed |= ui.checkbox(&mut layer.locked, "Lock position").changed();
            changed |= ui
                .checkbox(&mut layer.ratio_locked, "Lock aspect ratio")
                .on_hover_text("Hold Shift while resizing on the canvas for a temporary lock.")
                .changed();
            if croppable
                && ui
                    .add_enabled_ui(!layer.locked && layer.has_crop(), |ui| {
                        kit::confirm_reset(ui, "Reset crop", "Remove all crop edges?")
                    })
                    .inner
            {
                edges = [0.; 4];
                crop = true;
            }
        });
        let label_w =
            ((ui.available_width() - kit::SP_2 * 7.) / 4. - kit::FIELD_W).clamp(42., kit::LABEL_W);
        egui::Grid::new("alert_transform")
            .num_columns(8)
            .min_col_width(0.)
            .spacing([kit::SP_2; 2])
            .show(ui, |ui| {
                let (mut w, mut h) = (layer.width, layer.height);
                let min_dim = layer.kind.min_display_size();
                let mut resized = false;
                for (i, (name, val)) in [
                    ("X", &mut layer.x),
                    ("Y", &mut layer.y),
                    ("W", &mut w),
                    ("H", &mut h),
                ]
                .into_iter()
                .enumerate()
                {
                    kit::field_label(ui, name, label_w);
                    let mut drag = egui::DragValue::new(val).speed(2.).fixed_decimals(0);
                    if i >= 2 {
                        drag = drag.range(min_dim..=7680.).clamp_existing_to_range(false);
                    }
                    resized |= ui
                        .add_enabled_ui(i >= 2 || !layer.locked, |ui| kit::numeric(ui, drag))
                        .inner
                        .changed();
                }
                if resized {
                    layer.resize_by(w - layer.width, h - layer.height, 7680.);
                    changed = true;
                }
                ui.end_row();
                for (i, name) in ["Left", "Top", "Right", "Bottom"].into_iter().enumerate() {
                    kit::field_label(ui, name, label_w);
                    let max = if !croppable {
                        3000.
                    } else if i % 2 == 0 {
                        layer.source_width.max(1.)
                    } else {
                        layer.source_height.max(1.)
                    };
                    crop |= ui
                        .add_enabled_ui(croppable && !layer.locked, |ui| {
                            kit::numeric(
                                ui,
                                egui::DragValue::new(&mut edges[i])
                                    .range(0.0..=max)
                                    .fixed_decimals(0),
                            )
                        })
                        .inner
                        .changed();
                }
                ui.end_row();
            });
        if croppable {
            kit::hint(
                ui,
                "Ctrl + drag to keep proportions. Alt + drag a handle to crop.",
            );
            if crop {
                crop = layer.set_media_crop(edges);
            }
        } else if crop {
            [
                layer.crop_left,
                layer.crop_top,
                layer.crop_right,
                layer.crop_bottom,
            ] = edges;
        }
        changed |= crop;
    });
    changed
}

fn group_picker(
    ui: &mut egui::Ui,
    layer: &mut ObsLayer,
    groups: &[ObsLayer],
    c: &mut Changes,
) {
    if layer.kind != LayerKind::Group && !groups.is_empty() {
        ui.add_space(kit::SP_1);
        let cur_grp = layer
            .group_id
            .as_deref()
            .and_then(|gid| {
                groups
                    .iter()
                    .find(|g| g.id == gid)
                    .map(|g| g.name.as_str())
            })
            .unwrap_or("None");
        egui::ComboBox::from_label("Group")
            .selected_text(cur_grp)
            .width(240.0)
            .show_ui(ui, |ui| {
                // Bake old/new parent transforms so the layer stays where
                // it is drawn when its group changes.
                let old_header = layer
                    .group_id
                    .as_deref()
                    .and_then(|gid| groups.iter().find(|g| g.id == gid));
                if ui
                    .selectable_label(layer.group_id.is_none(), "None")
                    .clicked()
                    && layer.group_id.is_some()
                {
                    reparent_layer_geometry(layer, old_header, None);
                    layer.group_id = None;
                    c.group = true;
                }
                for header in groups {
                    if ui
                        .selectable_label(
                            layer.group_id.as_deref() == Some(header.id.as_str()),
                            &header.name,
                        )
                        .clicked()
                        && layer.group_id.as_deref() != Some(header.id.as_str())
                    {
                        reparent_layer_geometry(layer, old_header, Some(header));
                        layer.group_id = Some(header.id.clone());
                        c.group = true;
                    }
                }
            });
    }
}

pub(super) struct Dialog<'a> {
    pub layer: &'a mut ObsLayer,
    pub feed: &'a mut LiveFeedSettings,
    pub groups: &'a [ObsLayer],
    pub texture: Option<egui::TextureId>,
    pub pending: bool,
}
impl Dialog<'_> {
    pub(super) fn show(self, ctx: &egui::Context, open: &mut bool) -> (Changes, kit::Footer) {
        let mut c = Changes::default();
        let mut footer = kit::Footer::default();
        let screen = ctx.screen_rect();
        let size = (screen.size() - Vec2::splat(kit::SP_2)).min(Vec2::new(900., 700.));
        let width = size.x;
        let Self {
            layer,
            feed,
            groups,
            texture,
            pending,
        } = self;
        egui::Window::new("Alert Box Properties")
            .id(Id::new("alert_properties"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(true)
            .default_pos(screen.center() - size * 0.5)
            .fixed_size(size)
            .frame(egui::Frame::NONE.fill(BG_CHROME).stroke(Stroke::new(1., BORDER_DOCK)).corner_radius(kit::SP_2 as u8))
            .show(ctx, |ui| {
                kit::body_style(ui);
                ui.set_width(width);
                egui::Frame::NONE.inner_margin(Margin::symmetric(kit::SP_4 as i8, 0)).show(ui, |ui| {
                    let top = ui.cursor().top();
                    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), kit::HEADER_H), Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new("Alert Box Properties").size(kit::TS_TITLE).strong().color(TEXT_PRIMARY));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if kit::button_ghost(ui, "×").on_hover_text("Close").clicked() {
                                *open = false;
                            }
                        });
                    });
                    c.transform = kit::form_row(ui, "Name", |ui| {
                        ui.add_sized([ui.available_width(), DOCK_BUTTON_H], egui::TextEdit::singleline(&mut layer.name))
                    })
                    .changed();
                    let height = (top + size.y - ui.cursor().top() - kit::FOOTER_H - kit::SP_2).max(kit::SP_5);
                    egui::ScrollArea::vertical()
                        .id_salt("alert_body")
                        .max_height(height)
                        .min_scrolled_height(height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if let Some(col) = kit::column_width(width) {
                                let w = col.min((ui.available_width() - kit::SP_4) * 0.5);
                                ui.horizontal_top(|ui| {
                                    ui.vertical(|ui| {
                                        ui.set_width(w);
                                        settings_column(ui, layer, feed, &mut c);
                                    });
                                    ui.add_space(kit::SP_2);
                                    ui.vertical(|ui| {
                                        ui.set_width(w);
                                        design_column(ui, layer, feed, texture, pending, &mut c);
                                    });
                                });
                            } else {
                                settings_column(ui, layer, feed, &mut c);
                                ui.add_space(kit::SP_2);
                                design_column(ui, layer, feed, texture, pending, &mut c);
                            }
                            group_picker(ui, layer, groups, &mut c);
                            c.transform |= transform(ui, layer);
                        });
                    footer = kit::dialog_footer(
                        ui,
                        Some(("Defaults", "Reset transform and source options. Keep the selected file or device.")),
                        "Cancel",
                        "Done",
                    );
                });
            });
        (c, footer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn responsive_alert_properties() {
        for width in [640., 760., 900.] {
            let ctx = egui::Context::default();
            let mut layer = ObsLayer {
                kind: LayerKind::AlertBox,
                name: "Alert".into(),
                ..Default::default()
            };
            let mut feed = LiveFeedSettings {
                alert_custom_css: "/* sample */\n".repeat(65),
                ..Default::default()
            };
            let mut shapes = Vec::new();
            for _ in 0..5 {
                shapes = ctx
                    .run(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(
                                Pos2::ZERO,
                                Vec2::new(width + 8., 708.),
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            let (changes, footer) = Dialog {
                                layer: &mut layer,
                                feed: &mut feed,
                                groups: &[],
                                texture: None,
                                pending: false,
                            }
                            .show(ctx, &mut true);
                            assert!(
                                !changes.modified
                                    && !changes.regen
                                    && !footer.done
                                    && !footer.cancel
                            );
                        },
                    )
                    .shapes;
            }
            let find = |name: &str| {
                shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text().starts_with(name) => {
                            Some((t.pos, s.clip_rect))
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("{width}: missing {name}"))
            };
            let (done, _) = find("Done");
            let (events, _) = find("Events");
            assert!(done.y < 700. && done.x < width, "{width} {done:?}");
            if width >= 760. {
                let (preview, _) = find("Live preview");
                let (css, clip) = find("/* sample");
                let row = ctx.fonts(|f| f.row_height(&FontId::monospace(kit::TS_CODE)));
                assert!(preview.x > events.x + 300. && preview.y < css.y && css.x < width);
                assert!(
                    css.y >= clip.top()
                        && css.y + 8. * row <= clip.bottom() + 1.
                        && clip.bottom() < done.y,
                    "{width} {css:?} {clip:?} {row} {done:?}"
                );
            }
        }
    }
}
