use super::*;
use crate::obs_model::canonical_avatar_key;

use crate::obs_model::{FeedEventColors, LiveFeedStyle};
use std::borrow::Cow;

fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn event_colors<'a>(style: &'a LiveFeedStyle, item: &LiveFeedItem) -> &'a FeedEventColors {
    let card = &style.card;
    match item.kind {
        LiveFeedKind::Follow => &card.follow,
        LiveFeedKind::Like => &card.like,
        LiveFeedKind::Join => &card.join,
        LiveFeedKind::Chat if item.is_follower => &card.chat_follower,
        LiveFeedKind::Gift => &card.gift,
        LiveFeedKind::Share => &card.share,
        LiveFeedKind::Subscribe => &card.subscribe,
        LiveFeedKind::HostChat => &card.host,
        _ => &card.chat,
    }
}

fn feed_message(item: &LiveFeedItem) -> Cow<'_, str> {
    match item.kind {
        LiveFeedKind::Gift if item.diamonds > 0 => format!(
            "Sent {} x{} ({} diamonds)",
            item.gift_name, item.count, item.diamonds
        )
        .into(),
        LiveFeedKind::Gift => format!("Sent {} x{}", item.gift_name, item.count).into(),
        LiveFeedKind::Like if item.count > 1 => {
            format!("Sent {} likes to the LIVE!", item.count).into()
        }
        LiveFeedKind::Like => "Liked the LIVE stream!".into(),
        LiveFeedKind::Join => "Joined the LIVE room!".into(),
        LiveFeedKind::Follow => "New follower! Followed your channel".into(),
        LiveFeedKind::Share => "Shared the LIVE stream!".into(),
        _ => item.text.as_str().into(),
    }
}

pub(in crate::app) fn paint_faceted_gold_diamond(painter: &egui::Painter, center: Pos2, r: f32) {
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center.x, center.y - r),
            Pos2::new(center.x + r * 0.88, center.y),
            Pos2::new(center.x, center.y + r),
            Pos2::new(center.x - r * 0.88, center.y),
        ],
        Color32::from_rgb(245, 158, 11),
        Stroke::new(0.8_f32, Color32::from_rgb(254, 240, 138)),
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center.x, center.y - r * 0.92),
            Pos2::new(center.x + r * 0.2, center.y - r * 0.05),
            Pos2::new(center.x - r * 0.78, center.y - r * 0.05),
        ],
        Color32::from_rgb(254, 243, 199),
        Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center.x, center.y + r * 0.92),
            Pos2::new(center.x + r * 0.78, center.y + r * 0.05),
            Pos2::new(center.x - r * 0.1, center.y + r * 0.05),
        ],
        Color32::from_rgb(180, 83, 9),
        Stroke::NONE,
    ));
}

pub(in crate::app) fn paint_faceted_gem_diamond(painter: &egui::Painter, center: Pos2, r: f32) {
    // Outer indigo-violet facet matching the RPG diamond icon
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center.x, center.y - r),
            Pos2::new(center.x + r * 0.88, center.y),
            Pos2::new(center.x, center.y + r),
            Pos2::new(center.x - r * 0.88, center.y),
        ],
        Color32::from_rgb(108, 116, 236),
        Stroke::new(0.7_f32, Color32::from_rgb(206, 212, 255)),
    ));
    // Upper-left bright specular facet
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center.x, center.y - r * 0.92),
            Pos2::new(center.x + r * 0.2, center.y - r * 0.05),
            Pos2::new(center.x - r * 0.78, center.y - r * 0.05),
        ],
        Color32::from_rgb(186, 196, 255),
        Stroke::NONE,
    ));
    // Lower-right deep sapphire facet
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center.x, center.y + r * 0.92),
            Pos2::new(center.x + r * 0.78, center.y + r * 0.05),
            Pos2::new(center.x - r * 0.1, center.y + r * 0.05),
        ],
        Color32::from_rgb(72, 78, 198),
        Stroke::NONE,
    ));
}

pub(in crate::app) fn paint_faceted_gem_heart(painter: &egui::Painter, center: Pos2, r: f32) {
    let base = Color32::from_rgb(236, 72, 88);
    let hl = Color32::from_rgb(255, 168, 162);
    painter.circle_filled(
        Pos2::new(center.x - r * 0.42, center.y - r * 0.24),
        r * 0.48,
        base,
    );
    painter.circle_filled(
        Pos2::new(center.x + r * 0.42, center.y - r * 0.24),
        r * 0.48,
        base,
    );
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center.x - r * 0.86, center.y - r * 0.06),
            Pos2::new(center.x + r * 0.86, center.y - r * 0.06),
            Pos2::new(center.x, center.y + r * 0.92),
        ],
        base,
        Stroke::NONE,
    ));
    painter.circle_filled(
        Pos2::new(center.x - r * 0.38, center.y - r * 0.34),
        r * 0.2,
        hl,
    );
}

fn paint_avatar(
    ui: &egui::Ui,
    av_rect: Rect,
    pal: &FeedEventColors,
    brackets: bool,
    username: &str,
    avatar_tex: Option<&TextureHandle>,
) {
    let painter = ui.painter();
    let av_rect = Rect::from_min_size(
        Pos2::new(av_rect.min.x.round(), av_rect.min.y.round()),
        av_rect.size(),
    );
    if brackets {
        // 4 clean L-shaped corner brackets framing the avatar square
        let b = av_rect.expand(3.0);
        let arm = 6.0_f32;
        let bs = Stroke::new(2.0_f32, rgb(pal.frame_outer));
        // Top-left
        painter.line_segment([b.min, Pos2::new(b.min.x + arm, b.min.y)], bs);
        painter.line_segment([b.min, Pos2::new(b.min.x, b.min.y + arm)], bs);
        // Top-right
        let tr = Pos2::new(b.max.x, b.min.y);
        painter.line_segment([tr, Pos2::new(tr.x - arm, tr.y)], bs);
        painter.line_segment([tr, Pos2::new(tr.x, tr.y + arm)], bs);
        // Bottom-left
        let bl = Pos2::new(b.min.x, b.max.y);
        painter.line_segment([bl, Pos2::new(bl.x + arm, bl.y)], bs);
        painter.line_segment([bl, Pos2::new(bl.x, bl.y - arm)], bs);
        // Bottom-right
        painter.line_segment([b.max, Pos2::new(b.max.x - arm, b.max.y)], bs);
        painter.line_segment([b.max, Pos2::new(b.max.x, b.max.y - arm)], bs);
    }
    let inner = if brackets {
        av_rect.shrink(2.0)
    } else {
        av_rect
    };
    let radius = if brackets {
        CornerRadius::ZERO
    } else {
        CornerRadius::same((inner.width() / 2.0) as u8)
    };
    if let Some(tex) = avatar_tex {
        egui::Image::new((tex.id(), inner.size()))
            .corner_radius(radius)
            .paint_at(ui, inner);
    } else {
        painter.rect_filled(
            inner,
            radius,
            if brackets {
                rgb(pal.avatar_bg)
            } else {
                Color32::from_rgb(52, 62, 79)
            },
        );
        let initial = username
            .chars()
            .find(|c| c.is_alphanumeric())
            .unwrap_or('U');
        painter.with_clip_rect(inner).text(
            inner.center(),
            egui::Align2::CENTER_CENTER,
            initial.to_uppercase().to_string(),
            FontId::proportional((inner.height() * 0.48).min(19.0)),
            if brackets {
                rgb(pal.avatar_fg)
            } else {
                Color32::WHITE
            },
        );
    }
    if brackets {
        painter.rect_stroke(
            av_rect,
            CornerRadius::ZERO,
            Stroke::new(2.0_f32, Color32::from_rgb(206, 166, 56)),
            StrokeKind::Inside,
        );
        painter.rect_stroke(
            inner,
            CornerRadius::ZERO,
            Stroke::new(1.0_f32, Color32::from_rgb(12, 15, 22)),
            StrokeKind::Inside,
        );
    }
}

fn scale_alpha(alpha: u8, bg_alpha: u8) -> u8 {
    ((alpha as u32 * bg_alpha as u32 + 127) / 255) as u8
}

fn text_contrast_shadow(fg: Color32, backing_alpha: u8) -> Option<Color32> {
    if backing_alpha >= 210 {
        return None;
    }
    let lum = (fg.r() as u32 * 299 + fg.g() as u32 * 587 + fg.b() as u32 * 114) / 1000;
    let shadow_alpha = 255_u32.saturating_sub(backing_alpha as u32).clamp(150, 235) as u8;
    if lum < 128 {
        Some(Color32::from_rgba_unmultiplied(255, 255, 255, shadow_alpha))
    } else {
        Some(Color32::from_rgba_unmultiplied(0, 0, 0, shadow_alpha))
    }
}

fn paint_live_feed_row(
    ui: &mut egui::Ui,
    item: &LiveFeedItem,
    style: &LiveFeedStyle,
    avatar_tex: Option<&TextureHandle>,
    bg_alpha: u8,
) {
    let row_w = ui.available_width();
    let theme = &style.card;
    let body_fg = Color32::from_rgba_unmultiplied(
        theme.card_text[0],
        theme.card_text[1],
        theme.card_text[2],
        if bg_alpha < 255 {
            255
        } else {
            theme.card_text[3]
        },
    );
    if item.kind == LiveFeedKind::System {
        let mut sys_job = egui::text::LayoutJob::default();
        sys_job.wrap.max_width = row_w.max(1.0);
        sys_job.append(
            &item.text,
            0.0,
            egui::TextFormat::simple(FontId::proportional(theme.font_size), body_fg),
        );
        let sys_galley = ui.painter().layout_job(sys_job);
        let (sys_rect, _) = ui.allocate_exact_size(
            Vec2::new(row_w, sys_galley.size().y.max(14.0)),
            Sense::hover(),
        );
        if ui.is_rect_visible(sys_rect) {
            if let Some(shadow_col) = text_contrast_shadow(body_fg, bg_alpha) {
                ui.painter().galley_with_override_text_color(
                    sys_rect.min + Vec2::new(1.0, 1.0),
                    Arc::clone(&sys_galley),
                    shadow_col,
                );
            }
            ui.painter().galley(sys_rect.min, sys_galley, body_fg);
        }
        return;
    }
    let pal = event_colors(style, item);
    let username_fg = style
        .username
        .map(|[r, g, b, a]| {
            Color32::from_rgba_unmultiplied(r, g, b, if bg_alpha < 255 { 255 } else { a })
        })
        .unwrap_or(if style.ribbon {
            Color32::WHITE
        } else {
            body_fg
        });
    let av_size = style.avatar_size;
    let gap = if theme.avatar_brackets { 16.0 } else { 8.0 };
    let card_w = (row_w - av_size - gap).max(1.0);
    let border = theme.border_width;
    let inset = if theme.inner_border.is_some() {
        border + 2.0
    } else {
        0.0
    };
    let padding = if border > 0.0 || theme.card_bg[3] != 0 || inset > 0.0 {
        inset.max(border) + 6.0
    } else {
        0.0
    };
    let body_text = feed_message(item);
    let ribbon_h = 20.5;
    let ribbon_above_body = if style.ribbon { 9.0 } else { 0.0 };
    let pad_y = (padding * 0.6)
        .max(inset + 1.0)
        .max(if style.ribbon { 10.0 } else { 1.0 });
    let text_top = if style.ribbon {
        (ribbon_h - ribbon_above_body + 2.0_f32).max(pad_y)
    } else {
        pad_y
    };
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = (card_w - padding * 2.0).max(1.0);
    let font = FontId::proportional(theme.font_size);
    if !style.ribbon {
        let name_fmt = egui::TextFormat::simple(font.clone(), username_fg);
        job.append(item.username.trim(), 0.0, name_fmt.clone());
        let separator = match item.kind {
            LiveFeedKind::HostChat => " (Host): ",
            LiveFeedKind::Chat => ": ",
            _ => "  ",
        };
        job.append(separator, 0.0, name_fmt);
    }
    job.append(&body_text, 0.0, egui::TextFormat::simple(font, body_fg));
    let text = ui.painter().layout_job(job);
    let body_h = text.size().y + text_top + pad_y;
    let h =
        (ribbon_above_body + body_h).max(av_size + if theme.avatar_brackets { 8.0 } else { 0.0 });
    let (full_rect, _) = ui.allocate_exact_size(Vec2::new(row_w, h), Sense::hover());
    if !ui.is_rect_visible(full_rect) {
        return;
    }
    let av_left = if theme.avatar_brackets { 4.0 } else { 0.0 };
    let av_y = (h - av_size) * 0.5;
    let av_rect = Rect::from_min_size(
        full_rect.min + Vec2::new(av_left, av_y),
        Vec2::splat(av_size),
    );
    paint_avatar(
        ui,
        av_rect,
        pal,
        theme.avatar_brackets,
        &item.username,
        avatar_tex,
    );
    let painter = ui.painter();
    let body_rect = Rect::from_min_size(
        Pos2::new(
            full_rect.right() - card_w,
            full_rect.top() + (h - body_h + ribbon_above_body) * 0.5,
        ),
        Vec2::new(card_w, body_h),
    );
    let [nw, ne, se, sw] = theme.corner_radius;
    let radius = CornerRadius { nw, ne, se, sw };
    let card_bg_alpha = scale_alpha(theme.card_bg[3], bg_alpha);
    if card_bg_alpha != 0 {
        painter.rect_filled(
            body_rect,
            radius,
            Color32::from_rgba_unmultiplied(
                theme.card_bg[0],
                theme.card_bg[1],
                theme.card_bg[2],
                card_bg_alpha,
            ),
        );
    }
    if border > 0.0 && bg_alpha > 0 {
        let [fr, fg, fb] = pal.frame_outer;
        painter.rect_stroke(
            body_rect,
            radius,
            Stroke::new(
                border,
                Color32::from_rgba_unmultiplied(fr, fg, fb, bg_alpha),
            ),
            StrokeKind::Inside,
        );
    }
    if theme.corner_bars && bg_alpha > 0 {
        let [cr, cg, cb] = pal.frame_corner_dark;
        let corner_col = Color32::from_rgba_unmultiplied(cr, cg, cb, bg_alpha);
        let width = (card_w * 0.14).min(28.0);
        for x in [body_rect.left() + 2.5, body_rect.right() - width - 2.5] {
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(x, body_rect.bottom() - 4.8),
                    Vec2::new(width, 2.4),
                ),
                CornerRadius::ZERO,
                corner_col,
            );
        }
    }
    if let Some(color) = theme.inner_border {
        let inner_alpha = scale_alpha(color[3], bg_alpha);
        if inner_alpha > 0 {
            painter.rect_stroke(
                body_rect.shrink(inset),
                CornerRadius {
                    nw: nw.saturating_sub(inset as u8),
                    ne: ne.saturating_sub(inset as u8),
                    se: se.saturating_sub(inset as u8),
                    sw: sw.saturating_sub(inset as u8),
                },
                Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(color[0], color[1], color[2], inner_alpha),
                ),
                StrokeKind::Inside,
            );
        }
    }
    let text_pos = body_rect.min + Vec2::new(padding, text_top);
    if let Some(shadow_col) = text_contrast_shadow(body_fg, bg_alpha.max(card_bg_alpha)) {
        painter.galley_with_override_text_color(
            text_pos + Vec2::new(1.0, 1.0),
            Arc::clone(&text),
            shadow_col,
        );
    }
    painter.galley(text_pos, text, body_fg);
    if !style.ribbon {
        return;
    }
    // 4. Overlapping swallowtail header ribbon (username + faceted diamond + heart/tier badge)
    let display_name: String = item
        .username
        .trim()
        .to_uppercase()
        .chars()
        .take(18)
        .collect();
    let name_galley = painter.layout_no_wrap(display_name, FontId::proportional(10.5), username_fg);

    let gem_val = if item.diamonds > 0 {
        Some(item.diamonds)
    } else if item.badge_level > 0 {
        Some(item.badge_level as u64)
    } else {
        None
    };
    let gem_galley = gem_val.map(|v| {
        painter.layout_no_wrap(
            v.to_string(),
            FontId::proportional(10.0),
            Color32::from_rgb(232, 238, 248),
        )
    });

    let heart_label = if !item.fan_tier.is_empty() {
        Some(item.fan_tier.clone())
    } else if item.kind == LiveFeedKind::Follow {
        Some("NEW".to_string())
    } else if item.kind == LiveFeedKind::Like {
        Some(format!("x{}", item.count.max(1)))
    } else if item.kind == LiveFeedKind::Subscribe {
        Some(format!("{}M", item.count.max(1)))
    } else {
        None
    };
    let heart_galley = heart_label.map(|t| {
        painter.layout_no_wrap(
            t,
            FontId::proportional(10.0),
            Color32::from_rgb(245, 248, 235),
        )
    });

    let combo_galley = if item.kind == LiveFeedKind::Gift {
        Some(painter.layout_no_wrap(
            format!("x{}", item.count),
            FontId::proportional(10.5),
            Color32::from_rgb(255, 251, 235),
        ))
    } else {
        let role = match item.kind {
            LiveFeedKind::HostChat => Some("HOST"),
            LiveFeedKind::Join => Some("JOIN"),
            LiveFeedKind::Share => Some("SHARE"),
            _ => None,
        };
        role.map(|tag| {
            painter.layout_no_wrap(
                tag.to_string(),
                FontId::proportional(9.0),
                Color32::from_rgb(240, 245, 255),
            )
        })
    };

    let mut content_w = 10.0 + name_galley.size().x + 10.0;
    if let Some(ref g) = gem_galley {
        content_w += 15.0 + g.size().x + 6.0;
    }
    if let Some(ref h) = heart_galley {
        content_w += 15.0 + h.size().x + 5.0;
    }
    if let Some(ref c) = combo_galley {
        content_w += c.size().x + 8.0;
    }

    let ribbon_x0 = body_rect.min.x + 7.0;
    let max_ribbon_w = (card_w - 7.0).max(1.0);
    let ribbon_w = content_w.clamp((card_w * 0.52).min(max_ribbon_w), max_ribbon_w);
    let ribbon_rect = Rect::from_min_size(
        Pos2::new(ribbon_x0, body_rect.top() - ribbon_above_body),
        Vec2::new(ribbon_w, ribbon_h),
    );

    // Swallowtail ribbon tail on the left + dark fold crease triangle beneath
    let tail_x = ribbon_rect.min.x - 6.5;
    let tail_top = ribbon_rect.min.y + 1.5;
    let tail_bot = ribbon_rect.max.y + 2.5;
    let tail_mid = (tail_top + tail_bot) * 0.5;
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(tail_x, tail_top),
            Pos2::new(ribbon_rect.min.x + 1.0, tail_top),
            Pos2::new(ribbon_rect.min.x + 1.0, tail_mid),
            Pos2::new(tail_x + 3.0, tail_mid),
        ],
        rgb(pal.ribbon_tail),
        Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(tail_x + 3.0, tail_mid),
            Pos2::new(ribbon_rect.min.x + 1.0, tail_mid),
            Pos2::new(ribbon_rect.min.x + 1.0, tail_bot),
            Pos2::new(tail_x, tail_bot),
        ],
        rgb(pal.ribbon_tail),
        Stroke::NONE,
    ));
    // Dark fold crease triangle under ribbon left corner
    let crease_alpha = scale_alpha(210, bg_alpha);
    if crease_alpha > 0 {
        painter.add(egui::Shape::convex_polygon(
            vec![
                Pos2::new(ribbon_rect.min.x, ribbon_rect.max.y),
                Pos2::new(ribbon_rect.min.x + 5.5, ribbon_rect.max.y),
                Pos2::new(ribbon_rect.min.x + 5.5, ribbon_rect.max.y + 4.5),
            ],
            Color32::from_rgba_unmultiplied(8, 10, 14, crease_alpha),
            Stroke::NONE,
        ));
    }

    // Drop shadow beneath ribbon onto card body
    let ribbon_shadow_alpha = scale_alpha(85, bg_alpha);
    if ribbon_shadow_alpha > 0 {
        painter.rect_filled(
            Rect::from_min_size(
                Pos2::new(ribbon_rect.min.x + 1.0, ribbon_rect.max.y),
                Vec2::new(ribbon_rect.width(), 2.2),
            ),
            CornerRadius::ZERO,
            Color32::from_rgba_unmultiplied(0, 0, 0, ribbon_shadow_alpha),
        );
    }

    // 2-band shaded ribbon body (upper specular band + lower rich base)
    let split_y = ribbon_rect.min.y + ribbon_h * 0.48;
    painter.rect_filled(
        Rect::from_min_max(ribbon_rect.min, Pos2::new(ribbon_rect.max.x, split_y)),
        CornerRadius::ZERO,
        rgb(pal.ribbon_top),
    );
    painter.rect_filled(
        Rect::from_min_max(Pos2::new(ribbon_rect.min.x, split_y), ribbon_rect.max),
        CornerRadius::ZERO,
        rgb(pal.ribbon_bot),
    );

    // Paint ribbon contents (clipped safely to ribbon_rect)
    let r_painter = painter.with_clip_rect(ribbon_rect);
    let mut cx = ribbon_rect.min.x + 9.0;
    let cy = ribbon_rect.center().y;
    let name_y = cy - name_galley.size().y * 0.5;
    let name_w = name_galley.size().x;
    r_painter.galley(Pos2::new(cx, name_y), name_galley, username_fg);
    cx += name_w + 8.0;

    if let Some(g) = gem_galley {
        paint_faceted_gem_diamond(&r_painter, Pos2::new(cx + 5.0, cy), 5.4);
        cx += 13.5;
        let gy = cy - g.size().y * 0.5;
        let gw = g.size().x;
        r_painter.galley(Pos2::new(cx, gy), g, Color32::from_rgb(232, 238, 248));
        cx += gw + 7.0;
    }

    if let Some(h) = heart_galley {
        paint_faceted_gem_heart(&r_painter, Pos2::new(cx + 5.0, cy), 5.2);
        cx += 13.5;
        let hy = cy - h.size().y * 0.5;
        let hw = h.size().x;
        r_painter.galley(Pos2::new(cx, hy), h, Color32::from_rgb(245, 248, 235));
        cx += hw + 6.0;
    }

    if let Some(c) = combo_galley {
        let cy_txt = cy - c.size().y * 0.5;
        r_painter.galley(Pos2::new(cx, cy_txt), c, Color32::from_rgb(255, 251, 235));
    }
}

pub(in crate::app) struct FeedCssEditor {
    css: String,
    preview: Result<LiveFeedStyle, &'static str>,
    example: LiveFeedItem,
}

impl FeedCssEditor {
    fn new(settings: &crate::obs_model::LiveFeedSettings) -> Self {
        let mut sample = LiveFeedState::default();
        sample.ingest_im_events_emit(
            &json!({"events":[{"kind":"join", "username":"Lucifer", "userId":"1"}]}),
            "",
            false,
        );
        Self {
            css: settings.feed_css.clone(),
            preview: LiveFeedStyle::compile(&settings.feed_css, settings.light_cards),
            example: sample.items.pop_front().expect("valid join sample"),
        }
    }

    fn body(&mut self, ui: &mut egui::Ui, width: f32, light: bool) {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Standard")
                .on_hover_text("Clear CSS and use plain messages")
                .clicked()
            {
                self.css.clear();
                changed = true;
            }
            if ui
                .button("Tactical HUD")
                .on_hover_text("Insert the ribbon and frame example")
                .clicked()
            {
                self.css = LiveFeedStyle::HUD_CSS.to_owned();
                changed = true;
            }
            ui.label(RichText::new("CSS help").size(11.5).color(OBS_BLUE_ACCENT))
                .on_hover_text(
                    ".card: background, color, border-width, border-radius, font-size
.message: color, font-size   .username: color   .avatar: width
.join, .gift, .chat, .like, .follow, .share, .host, .sub: border-color
:root: --ribbon, --avatar-brackets, --corner-bars, --inner-border
Use px, hex, rgb() or rgba(). Native styling only, not browser CSS.",
                );
        });
        ui.label(
            RichText::new("Native CSS for the dock and pop-out. Alert Box is separate.")
                .color(TEXT_MUTED)
                .size(11.0),
        );
        egui::ScrollArea::vertical()
            .id_salt("feed_code")
            .min_scrolled_height(138.0)
            .max_height(138.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                changed |= ui
                    .add(
                        egui::TextEdit::multiline(&mut self.css)
                            .code_editor()
                            .desired_rows(7)
                            .desired_width(ui.available_width() - 12.0)
                            .hint_text(
                                ".username { color: #57c7ff; }\n.message { font-size: 14px; }",
                            ),
                    )
                    .changed();
            });
        if changed {
            self.preview = LiveFeedStyle::compile(&self.css, light);
        }
        match &self.preview {
            Ok(style) => {
                ui.label(RichText::new("Preview").color(TEXT_MUTED).size(11.0));
                egui::Frame::new()
                    .fill(feed_background(light))
                    .inner_margin(Margin::same(8))
                    .corner_radius(4)
                    .show(ui, |ui| {
                        ui.set_width(width - 16.0);
                        paint_live_feed_row(ui, &self.example, style, None, 255);
                    });
            }
            Err(msg) => {
                ui.colored_label(Color32::from_rgb(255, 150, 150), *msg);
            }
        }
    }
}

fn feed_background(light: bool) -> Color32 {
    if light {
        Color32::from_rgb(244, 246, 249)
    } else {
        BG_STAGE
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FeedHeaderGlyph {
    PopOut,
    Pin,
}

fn paint_popout_glyph(painter: &egui::Painter, rect: Rect, color: Color32) {
    let b = rect.shrink(1.2);
    let s = Stroke::new(1.35_f32, color);
    let mid_x = b.min.x + b.width() * 0.52;
    let mid_y = b.min.y + b.height() * 0.48;
    // Box outline with open top-right corner
    painter.line_segment(
        [
            Pos2::new(b.min.x, b.min.y + 2.0),
            Pos2::new(b.min.x, b.max.y),
        ],
        s,
    );
    painter.line_segment(
        [
            Pos2::new(b.min.x, b.max.y),
            Pos2::new(b.max.x - 2.0, b.max.y),
        ],
        s,
    );
    painter.line_segment(
        [
            Pos2::new(b.min.x, b.min.y + 2.0),
            Pos2::new(mid_x, b.min.y + 2.0),
        ],
        s,
    );
    painter.line_segment(
        [
            Pos2::new(b.max.x - 2.0, mid_y),
            Pos2::new(b.max.x - 2.0, b.max.y),
        ],
        s,
    );
    // Diagonal arrow pointing out top-right
    let tip = Pos2::new(b.max.x, b.min.y);
    painter.line_segment([Pos2::new(b.min.x + 3.2, b.max.y - 3.2), tip], s);
    painter.line_segment([Pos2::new(tip.x - 4.2, tip.y), tip], s);
    painter.line_segment([Pos2::new(tip.x, tip.y + 4.2), tip], s);
}

fn paint_pin_glyph(painter: &egui::Painter, rect: Rect, color: Color32, pinned: bool) {
    let b = rect.shrink(1.0);
    let cx = b.center().x;
    let s = Stroke::new(1.35_f32, color);
    // Top cap
    painter.line_segment(
        [
            Pos2::new(cx - 3.2, b.min.y + 1.0),
            Pos2::new(cx + 3.2, b.min.y + 1.0),
        ],
        s,
    );
    // Tapered body + base flange
    let body_top = b.min.y + 1.2;
    let body_bot = b.min.y + b.height() * 0.58;
    let poly = vec![
        Pos2::new(cx - 2.1, body_top),
        Pos2::new(cx + 2.1, body_top),
        Pos2::new(cx + 3.6, body_bot),
        Pos2::new(cx - 3.6, body_bot),
    ];
    painter.add(egui::Shape::convex_polygon(
        poly,
        if pinned { color } else { Color32::TRANSPARENT },
        s,
    ));
    // Lower needle
    painter.line_segment([Pos2::new(cx, body_bot), Pos2::new(cx, b.max.y)], s);
}

fn feed_header_action_pill(
    ui: &mut egui::Ui,
    glyph: Option<FeedHeaderGlyph>,
    label: Option<&str>,
    active: bool,
    emphasize: bool,
    tooltip: &str,
) -> egui::Response {
    let font = FontId::proportional(10.5);
    let base_fg = if active {
        Color32::WHITE
    } else if emphasize {
        TEXT_PRIMARY
    } else {
        TEXT_SECONDARY
    };
    let text_galley = label.map(|txt| ui.painter().layout_no_wrap(txt.to_string(), font, base_fg));
    let icon_w = if glyph.is_some() { 11.5 } else { 0.0 };
    let gap = if glyph.is_some() && text_galley.is_some() {
        4.5
    } else {
        0.0
    };
    let text_w = text_galley.as_ref().map_or(0.0, |g| g.size().x);
    let pad_x = if text_galley.is_some() { 7.0 } else { 6.5 };
    let total_w = (pad_x * 2.0 + icon_w + gap + text_w).ceil().max(24.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(total_w, 24.0), Sense::click());
    let hovered = resp.hovered() || resp.has_focus();
    let fill = if active {
        OBS_BLUE_SELECTED
    } else if hovered {
        Color32::from_rgb(38, 47, 66)
    } else {
        BG_SURFACE
    };
    let stroke_col = if active {
        OBS_BLUE_ACCENT
    } else if hovered {
        Color32::from_rgb(86, 108, 146)
    } else {
        BORDER_CONTROL
    };
    let fg = if active || hovered {
        Color32::WHITE
    } else {
        base_fg
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(4),
        fill,
        Stroke::new(1.0_f32, stroke_col),
        StrokeKind::Inside,
    );
    let mut x = rect.min.x + pad_x;
    if let Some(g) = glyph {
        let ic_rect = Rect::from_center_size(
            Pos2::new(x + icon_w * 0.5, rect.center().y),
            Vec2::splat(11.5),
        );
        match g {
            FeedHeaderGlyph::PopOut => paint_popout_glyph(ui.painter(), ic_rect, fg),
            FeedHeaderGlyph::Pin => paint_pin_glyph(ui.painter(), ic_rect, fg, active),
        }
        x += icon_w + gap;
    }
    if let Some(txt) = label {
        let galley = ui
            .painter()
            .layout_no_wrap(txt.to_string(), FontId::proportional(10.5), fg);
        ui.painter().galley(
            Pos2::new(x, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
    }
    resp.on_hover_text(tooltip)
}

impl StudioLiteApp {
    fn edit_feed_css(&mut self, ctx: &egui::Context) -> bool {
        let Some(editor) = self.feed_css_editor.as_mut() else {
            return false;
        };
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        let screen = ctx.screen_rect();
        let light = self.profile.live_feed_settings.light_cards;
        show_studio_modal(
            ctx,
            "live_feed_css",
            "Live Feed · Custom CSS",
            None,
            (screen.width() - 24.0).min(470.0),
            &mut open,
            |ui, width| {
                let editor_height = (screen.height() - 158.0).clamp(110.0, 308.0);
                egui::ScrollArea::vertical()
                    .id_salt("feed_css_body")
                    .min_scrolled_height(editor_height)
                    .max_height(editor_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        editor.body(ui, width, light);
                    });
                modal_footer_sep(ui, width);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    apply = modal_primary_button(ui, "Apply", editor.preview.is_ok()).clicked();
                    cancel = modal_secondary_button(ui, "Cancel").clicked();
                });
            },
        );
        if apply && let Ok(style) = editor.preview {
            self.profile.live_feed_settings.feed_css = std::mem::take(&mut editor.css);
            self.feed_style = style;
        }
        if !open || cancel || apply {
            self.feed_css_editor = None;
        }
        apply
    }


    /// Re-render the Gift Goal / Top 3 scene text overlays (layers named
    /// `GIFT_GOAL_OVERLAY_NAME` / `TOP_GIFTERS_OVERLAY_NAME`) when their text
    /// changed. Throttled unless `force` (host action / percent change).
    pub(in crate::app) fn sync_gift_overlays(&mut self, force: bool) {
        use crate::app::gift_goal::{
            GIFT_GOAL_OVERLAY_NAME, TOP_GIFTERS_OVERLAY_NAME, goal_overlay_text, goal_percent,
        };
        let collected = self.profile.live_feed_settings.gift_goal_collected_coins;
        let target = self.profile.live_feed_settings.gift_goal_target_coins.max(1);
        if !self
            .gift_goal
            .overlay_sync_due(goal_percent(collected, target), force)
        {
            return;
        }
        let goal_text = goal_overlay_text(collected, target);
        let top_text = self.gift_goal.top_gifters_overlay_text();
        // Render only overlays that can reach Preview/Program (incl. nested
        // scenes). Off-screen copies keep their stale text as the dirty
        // marker, so the next sync after their scene becomes visible —
        // gift event, panel frame past the throttle, or a forced sync —
        // renders them then instead of paying a PNG render per gift here.
        let visible_scenes = self.visible_scene_idxs_now();
        let mut changed_ids: Vec<String> = Vec::new();
        for (scene_idx, scene) in self.profile.scenes.iter_mut().enumerate() {
            if !visible_scenes.contains(&scene_idx) {
                continue;
            }
            let shown: Vec<bool> = scene
                .layers
                .iter()
                .map(|layer| crate::app::state::layer_shown_in_scene(scene, layer))
                .collect();
            for (layer, shown) in scene.layers.iter_mut().zip(shown) {
                if layer.kind != LayerKind::Text || !shown {
                    continue;
                }
                let desired = if layer.name == GIFT_GOAL_OVERLAY_NAME {
                    Some(&goal_text)
                } else if layer.name == TOP_GIFTERS_OVERLAY_NAME {
                    Some(&top_text)
                } else {
                    None
                };
                if let Some(desired) = desired
                    && layer.text_content != *desired
                {
                    layer.text_content = desired.clone();
                    changed_ids.push(layer.id.clone());
                }
            }
        }
        if changed_ids.is_empty() {
            return;
        }
        for id in &changed_ids {
            self.render_generated_asset(id, true);
        }
        self.mark_scene_dirty();
    }

    /// Add (or refresh) one auto-updating gift overlay text source in the
    /// active scene. The layer is recognised by name from then on, so the
    /// host can move/resize/restyle it like any text source.
    fn add_gift_overlay_source(&mut self, name: &str, text: String, y: f32) {
        let existing_id = self
            .active_scene()
            .layers
            .iter()
            .find(|l| l.kind == LayerKind::Text && l.name == name)
            .map(|l| l.id.clone());
        if let Some(id) = existing_id {
            self.selected_layer_id = Some(id);
            self.sync_gift_overlays(true);
            return;
        }
        let layer = ObsLayer {
            id: next_unique_id("layer"),
            name: name.to_string(),
            kind: LayerKind::Text,
            text_content: text,
            x: 40.0,
            y,
            width: 560.0,
            height: 72.0,
            source_width: 560.0,
            source_height: 72.0,
            ratio_locked: true,
            text_bold: true,
            text_bg_color: [0, 0, 0, 160],
            show_cursor: false,
            force_winrt: false,
            ..ObsLayer::default()
        };
        let id = layer.id.clone();
        self.push_new_layer(layer);
        self.render_generated_asset(&id, true);
        self.mark_scene_dirty();
    }

    /// Gift Goal (Target Hadiah) + Top 3 gifters panel. Every gift adds its
    /// diamonds/coins automatically (combo streaks count their delta only);
    /// the percent is capped at 100% for display while the total keeps
    /// counting. Target + collected persist in the profile.
    fn ui_gift_goal_panel(&mut self, ui: &mut egui::Ui) {
        use crate::app::gift_goal::{
            GIFT_GOAL_OVERLAY_NAME, TOP_GIFTERS_OVERLAY_NAME, format_coins, goal_overlay_text,
            goal_percent,
        };
        let collected = self.profile.live_feed_settings.gift_goal_collected_coins;
        let target = self.profile.live_feed_settings.gift_goal_target_coins.max(1);
        let percent = goal_percent(collected, target);
        ui.add_space(4.0);
        egui::Frame::new()
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let arrow = if self.gift_goal.panel_open { "▾" } else { "▸" };
                    if ui
                        .button(
                            RichText::new(format!("{arrow} Gift Goal (Target Hadiah)"))
                                .color(TEXT_PRIMARY)
                                .strong()
                                .size(11.5),
                        )
                        .clicked()
                    {
                        self.gift_goal.panel_open = !self.gift_goal.panel_open;
                    }
                    ui.label(
                        RichText::new(format!(
                            "{}/{} koin · {percent}%",
                            format_coins(collected),
                            format_coins(target)
                        ))
                        .color(STATE_AMBER)
                        .strong()
                        .size(10.5),
                    );
                });
                if !self.gift_goal.panel_open {
                    return;
                }
                ui.add(
                    egui::ProgressBar::new(percent as f32 / 100.0)
                        .text(format!("{percent}%"))
                        .fill(STATE_AMBER),
                );
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        RichText::new("Target (koin):")
                            .color(TEXT_SECONDARY)
                            .size(10.5),
                    );
                    let mut new_target = target;
                    if ui
                        .add(
                            egui::DragValue::new(&mut new_target)
                                .range(1..=100_000_000)
                                .speed(10.0),
                        )
                        .changed()
                    {
                        self.profile.live_feed_settings.gift_goal_target_coins = new_target;
                        self.save_profile();
                        self.sync_gift_overlays(true);
                    }
                    for preset in [100u64, 500, 1000, 5000, 10000] {
                        if ui
                            .small_button(RichText::new(format_coins(preset)).size(10.0))
                            .clicked()
                        {
                            self.profile.live_feed_settings.gift_goal_target_coins = preset;
                            self.save_profile();
                            self.sync_gift_overlays(true);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ui
                        .button(RichText::new("Reset total").size(10.5))
                        .on_hover_text("Collected back to 0; target stays")
                        .clicked()
                    {
                        self.profile.live_feed_settings.gift_goal_collected_coins = 0;
                        self.save_profile();
                        self.sync_gift_overlays(true);
                    }
                    if ui
                        .button(RichText::new("Copy text").size(10.5))
                        .clicked()
                    {
                        ui.ctx().copy_text(goal_overlay_text(collected, target));
                    }
                    if ui
                        .button(RichText::new("Add goal overlay").size(10.5))
                        .on_hover_text(
                            "Text source in this scene, auto-updates as gifts arrive",
                        )
                        .clicked()
                    {
                        self.add_gift_overlay_source(
                            GIFT_GOAL_OVERLAY_NAME,
                            goal_overlay_text(collected, target),
                            40.0,
                        );
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        RichText::new("Top 3 Pemberi Hadiah")
                            .color(TEXT_PRIMARY)
                            .strong()
                            .size(11.0),
                    );
                    if ui
                        .small_button(RichText::new("Add Top 3 overlay").size(10.0))
                        .on_hover_text(
                            "Text source in this scene, auto-updates as gifts arrive",
                        )
                        .clicked()
                    {
                        let text = self.gift_goal.top_gifters_overlay_text();
                        self.add_gift_overlay_source(TOP_GIFTERS_OVERLAY_NAME, text, 130.0);
                    }
                });
                let top = self.gift_goal.top_gifters(3);
                if top.is_empty() {
                    ui.label(
                        RichText::new("Belum ada hadiah sesi ini.")
                            .color(TEXT_SECONDARY)
                            .size(10.5),
                    );
                } else {
                    for (i, g) in top.iter().enumerate() {
                        let who = if g.display_id.is_empty() {
                            g.username.clone()
                        } else {
                            format!("{} (@{})", g.username, g.display_id)
                        };
                        ui.label(
                            RichText::new(format!(
                                "{}. {} — {} koin",
                                i + 1,
                                who,
                                format_coins(g.diamonds)
                            ))
                            .color(TEXT_SECONDARY)
                            .size(10.5),
                        );
                    }
                }
            });
        // Catch up a throttled overlay update once the interval passes,
        // even if no new gift arrives.
        self.sync_gift_overlays(false);
    }
    /// Content safeguard tick (1 Hz): static/loop frame detection plus
    /// the honest interaction overlay. Warnings go to the panel, an
    /// in-app banner, and the sisi server so the host reacts at once.
    pub(in crate::app) fn tick_content_guard(&mut self) {
        if self.last_content_guard_tick.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last_content_guard_tick = Instant::now();
        if let Some((hash, at)) = content_guard::latest_frame_hash()
            && at.elapsed() < Duration::from_secs(3)
            && let Some(warning) = self.content_guard.observe(
                hash,
                Instant::now(),
                self.content_guard_warn_secs,
                self.content_guard_critical_secs,
            )
        {
            let label = warning.label();
            self.error_banner = Some(format!(
                "Pengaman konten: scene {label}. Bergerak, respons komen, atau ganti scene — \
                 live yang statis/loop rawan kena suspend reproduced content."
            ));
            crate::sisi_server::publish_event(json!({
                "kind": "content_guard",
                "status": label,
                "is_live": self.is_live,
                "text": "Scene statis/loop terdeteksi; host perlu bergerak/respons komen/ganti scene.",
            }));
        }
        self.sync_interaction_overlay();
    }

    fn latest_interaction(&self) -> Option<(String, String)> {
        self.live_feed
            .items
            .iter()
            .rev()
            .find(|item| matches!(item.kind, LiveFeedKind::Chat | LiveFeedKind::Gift))
            .map(|item| {
                let what = if item.kind == LiveFeedKind::Gift {
                    format!("kirim {} x{}", item.gift_name, item.count.max(1))
                } else {
                    item.text.clone()
                };
                (item.username.clone(), what)
            })
    }

    fn interaction_overlay_text_now(&self) -> String {
        let elapsed = if self.is_live {
            self.live_started_at.map(|at| at.elapsed().as_secs())
        } else {
            None
        };
        let latest = self.latest_interaction();
        content_guard::interaction_overlay_text(
            elapsed,
            latest.as_ref().map(|(who, what)| (who.as_str(), what.as_str())),
        )
    }

    /// Keep the genuine interaction overlay current. Text changes only
    /// when real data changes (new comment/gift, elapsed minute).
    fn sync_interaction_overlay(&mut self) {
        let desired = self.interaction_overlay_text_now();
        // Same narrowing as the gift overlays: only Preview/Program (incl.
        // nested) copies render. This runs on the 1 Hz content-guard tick,
        // so an off-screen copy whose scene becomes visible re-renders
        // within a second via its stale text.
        let visible_scenes = self.visible_scene_idxs_now();
        let mut changed_ids: Vec<String> = Vec::new();
        for (scene_idx, scene) in self.profile.scenes.iter_mut().enumerate() {
            if !visible_scenes.contains(&scene_idx) {
                continue;
            }
            let shown: Vec<bool> = scene
                .layers
                .iter()
                .map(|layer| crate::app::state::layer_shown_in_scene(scene, layer))
                .collect();
            for (layer, shown) in scene.layers.iter_mut().zip(shown) {
                if shown
                    && layer.kind == LayerKind::Text
                    && layer.name == content_guard::INTERACTION_OVERLAY_NAME
                    && layer.text_content != desired
                {
                    layer.text_content = desired.clone();
                    changed_ids.push(layer.id.clone());
                }
            }
        }
        if changed_ids.is_empty() {
            return;
        }
        for id in &changed_ids {
            self.render_generated_asset(id, true);
        }
        self.mark_scene_dirty();
    }

    fn add_interaction_overlay_source(&mut self) {
        if self
            .active_scene()
            .layers
            .iter()
            .any(|l| l.kind == LayerKind::Text && l.name == content_guard::INTERACTION_OVERLAY_NAME)
        {
            self.sync_interaction_overlay();
            return;
        }
        let y = (self.profile.height as f32 - 110.0).max(40.0);
        let layer = ObsLayer {
            id: next_unique_id("layer"),
            name: content_guard::INTERACTION_OVERLAY_NAME.to_string(),
            kind: LayerKind::Text,
            text_content: self.interaction_overlay_text_now(),
            x: 40.0,
            y,
            width: 640.0,
            height: 64.0,
            source_width: 640.0,
            source_height: 64.0,
            ratio_locked: true,
            text_bold: true,
            text_bg_color: [0, 0, 0, 160],
            show_cursor: false,
            force_winrt: false,
            ..ObsLayer::default()
        };
        let id = layer.id.clone();
        self.push_new_layer(layer);
        self.render_generated_asset(&id, true);
        self.mark_scene_dirty();
    }

    fn content_checklist_inputs(&self) -> content_guard::ChecklistInputs {
        let idx = self.program_scene_idx_safe();
        let layers: &[ObsLayer] = self
            .profile
            .scenes
            .get(idx)
            .map(|scene| scene.layers.as_slice())
            .unwrap_or(&[]);
        let status = self.content_guard.status();
        content_guard::ChecklistInputs {
            frame_moving: status == content_guard::GuardStatus::Moving,
            frame_known: status != content_guard::GuardStatus::Unknown,
            mic_active: self.profile.audio_channels.iter().any(|ch| {
                ch.kind == AudioChannelKind::Mic && !ch.muted && ch.volume > 0.01
            }),
            visible_media_loop: layers
                .iter()
                .any(|l| l.visible && l.kind == LayerKind::Media && l.media_loop),
            visible_avatar_or_camera: layers.iter().any(|l| {
                l.visible && matches!(l.kind, LayerKind::Camera | LayerKind::Browser)
            }),
            gift_goal_target_coins: self
                .profile
                .live_feed_settings
                .gift_goal_target_coins
                .max(0) as u64,
            interaction_overlay_present: layers.iter().any(|l| {
                l.visible
                    && l.kind == LayerKind::Text
                    && l.name == content_guard::INTERACTION_OVERLAY_NAME
            }),
        }
    }

    /// Sisi server + anti-suspend + content safeguard panel. Guest
    /// request was removed on host order (2026-12-22): every incoming
    /// chat/event pushes straight to the bundled local server
    /// (127.0.0.1:8767) for sisi/Muse to read instantly, no delay.
    fn ui_sisi_server_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        egui::Frame::new()
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("Server Sisi + Pengaman Anti-Suspend")
                        .color(TEXT_PRIMARY)
                        .strong()
                        .size(11.5),
                );
                ui.label(
                    RichText::new(
                        "Semua chat/event masuk langsung ter-push ke server lokal \
                         sepaket installer di 127.0.0.1:8767 untuk dibaca sisi/Muse \
                         seketika, tanpa delay tanpa jeda. Pengaman aktif: ritme aksi \
                         keluar dijaga manusiawi (cap per menit, cooldown terima \
                         kasih gift, backoff + jeda saat server membatasi) supaya \
                         akun/gift tidak cepat kena suspend.",
                    )
                    .color(TEXT_MUTED)
                    .size(9.5),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Pengaman Konten (reproduced content)")
                        .color(TEXT_PRIMARY)
                        .strong()
                        .size(11.5),
                );
                let status = self.content_guard.status();
                ui.label(
                    RichText::new(format!("Gerakan scene: {}", status.label()))
                        .color(if status.is_warning() {
                            Color32::from_rgb(255, 170, 60)
                        } else {
                            TEXT_SECONDARY
                        })
                        .size(10.0),
                );
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Peringatan statis (detik)").color(TEXT_MUTED).size(9.5));
                    ui.add(
                        egui::DragValue::new(&mut self.content_guard_warn_secs)
                            .range(10..=300)
                            .speed(1.0),
                    );
                    ui.label(RichText::new("kritis").color(TEXT_MUTED).size(9.5));
                    ui.add(
                        egui::DragValue::new(&mut self.content_guard_critical_secs)
                            .range(20..=600)
                            .speed(1.0),
                    );
                });
                for item in content_guard::evaluate_checklist(self.content_checklist_inputs()) {
                    ui.label(
                        RichText::new(format!(
                            "{} {}",
                            if item.ok { "✓" } else { "⚠" },
                            item.text
                        ))
                        .color(if item.ok {
                            TEXT_SECONDARY
                        } else {
                            Color32::from_rgb(255, 170, 60)
                        })
                        .size(9.5),
                    );
                }
                if ui
                    .small_button(RichText::new("Tambah overlay interaksi asli").size(10.0))
                    .on_hover_text(
                        "Text source berisi durasi live + komen/gift terbaru sungguhan, \
                         bukan animasi pura-pura",
                    )
                    .clicked()
                {
                    self.add_interaction_overlay_source();
                }
                if let Some(record) = self.host_notices.last_restriction() {
                    ui.label(
                        RichText::new(record.summary())
                            .color(Color32::from_rgb(255, 120, 120))
                            .size(9.5),
                    );
                }
                ui.label(
                    RichText::new(
                        "Suspend reproduced content terjadi bila live terlihat seperti \
                         rekaman/salinan: scene statis, video loop, avatar monoton, \
                         tanpa interaksi. Bergerak natural, respons komen real-time, \
                         dan jangan tinggalkan scene loop. Pengaman ini hanya \
                         memperingatkan — keputusan suspend tetap di TikTok, tidak \
                         ada jaminan bebas suspend. Detail: docs/PENGAMAN-KONTEN.md",
                    )
                    .color(TEXT_MUTED)
                    .size(9.5),
                );
            });
    }

    pub(in crate::app) fn ui_live_feed_dock(&mut self, ctx: &egui::Context) {
        if !self.profile.show_live_feed || !self.live_feed_popped_out {
            return;
        }

        const POPOUT_TITLE: &str = "Live Feed - TikTok Rust Lite";
        let mut builder = egui::ViewportBuilder::default()
            .with_title(POPOUT_TITLE)
            .with_inner_size([360.0, 620.0])
            .with_min_inner_size([280.0, 320.0]);
        if self.live_feed_always_on_top {
            builder = builder.with_always_on_top();
        }
        let vp_id = egui::ViewportId::from_hash_of("tiktok_live_feed_popout_v1");
        ctx.show_viewport_immediate(vp_id, builder, |vp_ctx, _class| {
            if self.live_feed_applied_transparency.is_none() {
                vp_ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Dark));
            }
            if vp_ctx.input(|i| i.viewport().close_requested()) {
                self.live_feed_popped_out = false;
                self.feed_css_editor = None;
                self.live_feed_settings_open = false;
                self.live_feed_applied_topmost = None;
                self.live_feed_last_topmost_check = None;
                self.live_feed_applied_transparency = None;
                self.live_feed_popout_icon_applied = false;
                self.live_feed_popout_detached = false;
                return;
            }
            if !self.live_feed_popout_detached {
                self.live_feed_popout_detached =
                    crate::win_preview::detach_window_owner_titled(POPOUT_TITLE);
                self.live_feed_applied_topmost = None;
                self.live_feed_applied_transparency = None;
            }
            let need_topmost_sync = self.live_feed_applied_topmost
                != Some(self.live_feed_always_on_top)
                || (self.live_feed_always_on_top
                    && self
                        .live_feed_last_topmost_check
                        .is_none_or(|at| at.elapsed() >= Duration::from_millis(600)));
            if need_topmost_sync
                && crate::win_preview::apply_window_topmost_titled(
                    POPOUT_TITLE,
                    self.live_feed_always_on_top,
                )
            {
                self.live_feed_applied_topmost = Some(self.live_feed_always_on_top);
                self.live_feed_last_topmost_check = Some(Instant::now());
            }
            if !self.live_feed_popout_icon_applied
                && let Some(icons) = &self.win32_window_icons
            {
                self.live_feed_popout_icon_applied = icons.apply_to_window_titled(POPOUT_TITLE);
            }
            let desired_trans = (
                self.profile.live_feed_settings.popout_transparent,
                self.profile.live_feed_settings.popout_opacity_pct.min(100),
                self.profile.live_feed_settings.popout_clear_bg,
            );
            if self.live_feed_applied_transparency != Some(desired_trans)
                && apply_window_transparency_titled(
                    POPOUT_TITLE,
                    desired_trans.0,
                    desired_trans.1,
                    desired_trans.2,
                )
            {
                self.live_feed_applied_transparency = Some(desired_trans);
            }
            let bg_alpha = self
                .profile
                .live_feed_settings
                .effective_popout_bg_alpha(true);
            let panel_bg = if !desired_trans.0 {
                BG_DOCK
            } else if bg_alpha == 0 {
                Color32::TRANSPARENT
            } else {
                let base = if self.profile.live_feed_settings.light_cards {
                    Color32::from_rgb(244, 246, 249)
                } else {
                    BG_DOCK
                };
                Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), bg_alpha)
            };
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(panel_bg)
                        .inner_margin(Margin::symmetric(10, 8)),
                )
                .show(vp_ctx, |ui| {
                    self.ui_live_feed_body(vp_ctx, ui, true);
                });
        });
    }

    pub(in crate::app) fn ui_live_feed_body(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        is_popout: bool,
    ) {
        let mut send_now = false;
        let mut clear_now = false;
        let mut settings_changed = false;
        let mut toggle_popout = false;
        let mut toggle_pin = false;
        let mut gear_btn_rect = Rect::NOTHING;
        let mut avatars_to_fetch: Vec<(String, Vec<String>)> = Vec::new();
        {
            let inner_w = ui.available_width();

            let mut pin_from_dock = false;

            // Row 1: status dot + title on left, clearly labeled Pop Out / Pin / Gear controls on right
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let dot_col = if self.live_feed.connected {
                    STATE_EMERALD
                } else if self.is_live {
                    STATE_AMBER
                } else {
                    TEXT_MUTED
                };
                let (dot_rect, dot_resp) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 3.5, dot_col);
                let status_tip = if self.live_feed.connected {
                    if self.live_feed.transport == "ws" {
                        "Connected (WebSocket)"
                    } else {
                        "Connected (Polling)"
                    }
                } else if self.is_live {
                    "Connecting to LIVE feed"
                } else {
                    "Offline"
                };
                dot_resp.on_hover_text(status_tip);

                ui.label(
                    RichText::new("Live Feed")
                        .color(TEXT_PRIMARY)
                        .strong()
                        .size(12.5),
                );

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;

                    // Collapsible Gear Settings icon button
                    let gear_fg = if self.live_feed_settings_open {
                        Color32::WHITE
                    } else {
                        ICON_IDLE
                    };
                    let gear_resp = icon_button(
                        ui,
                        ObsIcon::Gear,
                        24.0,
                        gear_fg,
                        BG_SURFACE,
                        "Live Feed Settings",
                    );
                    gear_btn_rect = gear_resp.rect;
                    if self.live_feed_settings_open {
                        ui.painter().rect_stroke(
                            gear_resp.rect,
                            CornerRadius::same(4),
                            Stroke::new(1.0_f32, OBS_BLUE_ACCENT),
                            StrokeKind::Inside,
                        );
                    }
                    if self.profile.live_feed_settings.is_filtered() {
                        ui.painter().circle_filled(
                            Pos2::new(gear_resp.rect.max.x - 3.5, gear_resp.rect.min.y + 3.5),
                            2.4,
                            Color32::from_rgb(56, 189, 248),
                        );
                    }
                    if gear_resp.clicked() {
                        self.live_feed_settings_open = !self.live_feed_settings_open;
                    }

                    // Pop Out / Dock + Pin (Always on Top) + Glass (in pop-out)
                    if is_popout {
                        if feed_header_action_pill(
                            ui,
                            None,
                            Some("Dock"),
                            false,
                            true,
                            "Dock Live Chat back into main window",
                        )
                        .clicked()
                        {
                            toggle_popout = true;
                        }
                        let pin_lbl = (inner_w >= 235.0).then_some("Pin");
                        if feed_header_action_pill(
                            ui,
                            Some(FeedHeaderGlyph::Pin),
                            pin_lbl,
                            self.live_feed_always_on_top,
                            false,
                            "Pin on top of all windows",
                        )
                        .clicked()
                        {
                            toggle_pin = true;
                        }
                        let glass_on = self.profile.live_feed_settings.popout_transparent;
                        if feed_header_action_pill(
                            ui,
                            None,
                            Some("Glass"),
                            glass_on,
                            false,
                            "Transparent background",
                        )
                        .clicked()
                        {
                            self.profile.live_feed_settings.popout_transparent = !glass_on;
                            if self.profile.live_feed_settings.popout_transparent
                                && self.profile.live_feed_settings.popout_opacity_pct >= 100
                                && !self.profile.live_feed_settings.popout_clear_bg
                            {
                                self.profile.live_feed_settings.popout_opacity_pct = 45;
                            }
                            settings_changed = true;
                        }
                    } else {
                        let show_pin_label = inner_w >= 236.0;
                        if feed_header_action_pill(
                            ui,
                            Some(FeedHeaderGlyph::Pin),
                            show_pin_label.then_some("Pin"),
                            false,
                            false,
                            "Pin on top of all windows",
                        )
                        .clicked()
                        {
                            pin_from_dock = true;
                        }
                        let show_pop_label = inner_w >= 210.0;
                        if feed_header_action_pill(
                            ui,
                            Some(FeedHeaderGlyph::PopOut),
                            show_pop_label.then_some("Pop Out"),
                            false,
                            true,
                            "Pop out Live Chat (stays above games)",
                        )
                        .clicked()
                        {
                            toggle_popout = true;
                        }
                    }
                });
            });

            if pin_from_dock {
                self.profile.live_feed_settings.popout_always_on_top = true;
                self.live_feed_always_on_top = true;
                settings_changed = true;
                toggle_popout = true;
            }

            ui.add_space(3.0);

            // Row 2: compact Viewers / Likes / Diamonds counters + active filter pill
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;

                // Viewers counter
                let view_txt = format_compact_count(self.live_feed.viewer_count);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let (er, eresp) = ui.allocate_exact_size(Vec2::splat(14.5), Sense::hover());
                    paint_icon(ui.painter(), er, ObsIcon::EyeOpen, ICON_IDLE);
                    ui.label(RichText::new(view_txt).color(TEXT_PRIMARY).size(11.0))
                        .on_hover_text("Viewers");
                    eresp.on_hover_text("Viewers");
                });

                // Likes counter
                let like_txt = format_compact_count(self.live_feed.total_likes);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let (hr, hresp) = ui.allocate_exact_size(Vec2::splat(14.5), Sense::hover());
                    paint_faceted_gem_heart(ui.painter(), hr.center(), 5.4);
                    ui.label(
                        RichText::new(like_txt)
                            .color(Color32::from_rgb(253, 164, 175))
                            .size(11.0),
                    )
                    .on_hover_text("Likes");
                    hresp.on_hover_text("Likes");
                });

                // Diamonds counter
                let dia_txt = format_compact_count(self.live_feed.total_diamonds);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let (dr, dresp) = ui.allocate_exact_size(Vec2::splat(14.5), Sense::hover());
                    paint_faceted_gold_diamond(ui.painter(), dr.center(), 5.6);
                    ui.label(
                        RichText::new(dia_txt)
                            .color(Color32::from_rgb(252, 211, 77))
                            .size(11.0),
                    )
                    .on_hover_text("Diamonds");
                    dresp.on_hover_text("Diamonds");
                });

                if self.profile.live_feed_settings.filter != LiveFeedFilter::All {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        egui::Frame::new()
                            .fill(Color32::from_rgb(28, 38, 62))
                            .stroke(Stroke::new(1.0_f32, OBS_BLUE_ACCENT))
                            .corner_radius(CornerRadius::same(3))
                            .inner_margin(Margin::symmetric(5, 1))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(self.profile.live_feed_settings.filter.label())
                                        .color(Color32::from_rgb(191, 219, 254))
                                        .size(9.5),
                                );
                            });
                    });
                }
            });

            if is_popout && self.profile.live_feed_settings.popout_transparent {
                let ctrl_alpha = self
                    .profile
                    .live_feed_settings
                    .effective_popout_bg_alpha(true)
                    .max(175);
                ui.add_space(4.0);
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(
                        BG_SURFACE.r(),
                        BG_SURFACE.g(),
                        BG_SURFACE.b(),
                        ctrl_alpha,
                    ))
                    .stroke(Stroke::new(1.0_f32, BORDER_CONTROL))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(RichText::new("Background").color(TEXT_SECONDARY).size(10.5));
                            let mut pct = if self.profile.live_feed_settings.popout_clear_bg {
                                0
                            } else {
                                self.profile.live_feed_settings.popout_opacity_pct.min(100)
                            };
                            if ui
                                .add(
                                    egui::Slider::new(&mut pct, 0..=100)
                                        .suffix("%")
                                        .show_value(true),
                                )
                                .changed()
                            {
                                self.profile.live_feed_settings.popout_opacity_pct = pct;
                                self.profile.live_feed_settings.popout_clear_bg = pct == 0;
                                settings_changed = true;
                            }
                            if ui
                                .checkbox(
                                    &mut self.profile.live_feed_settings.popout_clear_bg,
                                    RichText::new("Clear").size(10.5),
                                )
                                .changed()
                            {
                                if !self.profile.live_feed_settings.popout_clear_bg
                                    && self.profile.live_feed_settings.popout_opacity_pct == 0
                                {
                                    self.profile.live_feed_settings.popout_opacity_pct = 45;
                                }
                                settings_changed = true;
                            }
                        });
                    });
            }

            self.ui_gift_goal_panel(ui);

            // Server Sisi + Pengaman panel: hidden by default so this
            // area shows the full live chat (host order 2026-12-22).
            // Only its own toggle button shows/hides it; the local
            // server (127.0.0.1:8767) and the anti-suspend/content
            // guards keep running in the background either way.
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if feed_header_action_pill(
                    ui,
                    None,
                    Some("Server Sisi + Pengaman"),
                    self.sisi_server_panel_open,
                    false,
                    "Tampilkan/sembunyikan panel Server Sisi + Pengaman \
                     Anti-Suspend (server lokal & pengaman tetap jalan \
                     di latar belakang walau panel sembunyi)",
                )
                .clicked()
                {
                    self.sisi_server_panel_open = !self.sisi_server_panel_open;
                }
            });
            if self.sisi_server_panel_open {
                self.ui_sisi_server_panel(ui);
            }

            ui.add_space(6.0);

            // Scrollable live feed body (reserves bottom 40px for Host chat input bar)
            let feed_h = (ui.available_height() - 40.0).max(90.0);
            let feed_settings = &self.profile.live_feed_settings;
            let bg_alpha = feed_settings.effective_popout_bg_alpha(is_popout);
            let glass_feed = is_popout && feed_settings.popout_transparent;
            let feed_fill = if glass_feed {
                Color32::TRANSPARENT
            } else {
                feed_background(feed_settings.light_cards)
            };
            let feed_stroke = if glass_feed {
                if bg_alpha == 0 {
                    Stroke::NONE
                } else {
                    Stroke::new(
                        1.0_f32,
                        Color32::from_rgba_unmultiplied(
                            BORDER_SUBTLE.r(),
                            BORDER_SUBTLE.g(),
                            BORDER_SUBTLE.b(),
                            bg_alpha,
                        ),
                    )
                }
            } else {
                Stroke::new(1.0_f32, BORDER_SUBTLE)
            };
            egui::Frame::new()
                .fill(feed_fill)
                .stroke(feed_stroke)
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(8, 8))
                .show(ui, |ui| {
                    ui.set_min_size(Vec2::new((inner_w - 18.0).max(160.0), feed_h - 18.0));
                    ui.set_max_height(feed_h - 18.0);

                    if !self
                        .live_feed
                        .items
                        .iter()
                        .any(|it| feed_settings.matches(it.kind))
                    {
                        ui.centered_and_justified(|ui| {
                            let empty_txt = if self.is_live {
                                "Waiting for activity..."
                            } else {
                                "Go live to see comments, follows, gifts, and shares."
                            };
                            let empty_col = if bg_alpha < 200 {
                                TEXT_PRIMARY
                            } else {
                                TEXT_MUTED
                            };
                            ui.label(RichText::new(empty_txt).color(empty_col).size(11.5));
                        });
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("live_feed_scroll")
                            .auto_shrink([false, false])
                            .stick_to_bottom(feed_settings.auto_scroll)
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 8.0;
                                for item in &self.live_feed.items {
                                    if !feed_settings.matches(item.kind) {
                                        continue;
                                    }
                                    let canon_key = canonical_avatar_key(&item.avatar_url);
                                    let avatar_tex = if item.avatar_url.is_empty() {
                                        None
                                    } else if let Some(tex) = self
                                        .avatar_textures
                                        .get(&item.avatar_url)
                                        .or_else(|| self.avatar_textures.get(canon_key))
                                    {
                                        Some(tex)
                                    } else {
                                        let retry_blocked = self
                                            .avatar_failed
                                            .get(&item.avatar_url)
                                            .or_else(|| self.avatar_failed.get(canon_key))
                                            .is_some_and(|(at, tries)| {
                                                *tries >= 3
                                                    || at.elapsed() < Duration::from_secs(12)
                                            });
                                        if !self.avatar_pending.contains(&item.avatar_url)
                                            && !self.avatar_pending.contains(canon_key)
                                            && !retry_blocked
                                            && !avatars_to_fetch.iter().any(|(u, _)| {
                                                u == &item.avatar_url
                                                    || canonical_avatar_key(u) == canon_key
                                            })
                                        {
                                            avatars_to_fetch.push((
                                                item.avatar_url.clone(),
                                                item.avatar_fallback_urls.clone(),
                                            ));
                                        }
                                        None
                                    };
                                    paint_live_feed_row(
                                        ui,
                                        item,
                                        &self.feed_style,
                                        avatar_tex,
                                        bg_alpha,
                                    );
                                }
                            });
                    }
                });

            ui.add_space(6.0);

            // Bottom Host Chat Input Bar (POST /webcast/room/chat/)
            ui.scope(|ui| {
                if glass_feed {
                    ui.visuals_mut().extreme_bg_color =
                        Color32::from_rgba_unmultiplied(15, 19, 28, bg_alpha.max(125));
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let input_w = (inner_w - 60.0).max(48.0);
                    let resp = ui.add_enabled(
                        self.is_live && !self.live_chat_sending,
                        egui::TextEdit::singleline(&mut self.live_chat_draft)
                            .desired_width(input_w)
                            .margin(Margin::symmetric(8, 5))
                            .hint_text(if self.is_live {
                                "Say something..."
                            } else {
                                "Go live to chat"
                            }),
                    );
                    let can_send = self.is_live
                        && !self.live_chat_sending
                        && !self.live_chat_draft.trim().is_empty();
                    if resp.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                        && can_send
                    {
                        send_now = true;
                    }
                    let send_btn = egui::Button::new(
                        RichText::new("Send")
                            .size(11.5)
                            .strong()
                            .color(if can_send { Color32::WHITE } else { TEXT_MUTED }),
                    )
                    .fill(if can_send {
                        OBS_BLUE_SELECTED
                    } else {
                        Color32::from_rgba_unmultiplied(
                            BG_SURFACE.r(),
                            BG_SURFACE.g(),
                            BG_SURFACE.b(),
                            if glass_feed { bg_alpha.max(150) } else { 255 },
                        )
                    })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if can_send {
                            OBS_BLUE_ACCENT
                        } else {
                            BORDER_SUBTLE
                        },
                    ))
                    .corner_radius(CornerRadius::same(5));
                    if ui.add_enabled(can_send, send_btn).clicked() {
                        send_now = true;
                    }
                });
            });
        }

        // Floating Gear Settings Popover anchored directly beneath the Gear button
        if self.live_feed_settings_open && gear_btn_rect != Rect::NOTHING {
            let pop_w = 244.0_f32;
            let pop_pos = Pos2::new(
                (gear_btn_rect.max.x - pop_w).max(8.0),
                gear_btn_rect.max.y + 6.0,
            );
            let mut close_pop = false;
            let has_items = !self.live_feed.items.is_empty();
            let area_resp = egui::Area::new(Id::new("live_feed_settings_popover"))
                .order(egui::Order::Foreground)
                .fixed_pos(pop_pos)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(Color32::from_rgb(22, 26, 36))
                        .stroke(Stroke::new(1.0_f32, BORDER_CONTROL))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(10))
                        .shadow(egui::Shadow {
                            offset: [0, 6],
                            blur: 18,
                            spread: 2,
                            color: Color32::from_black_alpha(150),
                        })
                        .show(ui, |ui| {
                            ui.set_width(pop_w - 22.0);
                            ui.spacing_mut().item_spacing.y = 6.0;

                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Live Feed Settings")
                                        .color(TEXT_PRIMARY)
                                        .strong()
                                        .size(11.5),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if icon_button(
                                        ui,
                                        ObsIcon::Close,
                                        22.0,
                                        ICON_IDLE,
                                        BG_SURFACE,
                                        "Close",
                                    )
                                    .clicked()
                                    {
                                        close_pop = true;
                                    }
                                });
                            });
                            egui::ScrollArea::vertical()
                                .id_salt("live_feed_preferences")
                                .min_scrolled_height(
                                    (ctx.screen_rect().height() - 138.0).clamp(105.0, 390.0),
                                )
                                .max_height((ctx.screen_rect().height() - 138.0).max(105.0))
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.separator();
                                    ui.label(RichText::new("Filter").color(TEXT_MUTED).size(10.5));
                                    egui::Frame::new()
                                        .fill(BG_STAGE)
                                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                        .corner_radius(CornerRadius::same(5))
                                        .inner_margin(Margin::same(2))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 2.0;
                                                let seg_w =
                                                    ((pop_w - 38.0) / 4.0).floor().max(42.0);
                                                for filter in LiveFeedFilter::ALL {
                                                    let active =
                                                        self.profile.live_feed_settings.filter
                                                            == filter;
                                                    let btn = egui::Button::new(
                                                        RichText::new(filter.label())
                                                            .size(10.5)
                                                            .color(if active {
                                                                Color32::WHITE
                                                            } else {
                                                                TEXT_MUTED
                                                            }),
                                                    )
                                                    .fill(if active {
                                                        OBS_BLUE_SELECTED
                                                    } else {
                                                        Color32::TRANSPARENT
                                                    })
                                                    .stroke(Stroke::NONE)
                                                    .corner_radius(CornerRadius::same(4));
                                                    if ui.add_sized([seg_w, 22.0], btn).clicked() {
                                                        self.profile.live_feed_settings.filter =
                                                            filter;
                                                        settings_changed = true;
                                                    }
                                                }
                                            });
                                        });

                                    ui.label(
                                        RichText::new("Show Events").color(TEXT_MUTED).size(10.5),
                                    );
                                    let s = &mut self.profile.live_feed_settings;
                                    settings_changed |=
                                        ui.checkbox(&mut s.show_chat, "Comments").changed();
                                    settings_changed |=
                                        ui.checkbox(&mut s.show_gifts, "Gifts").changed();
                                    settings_changed |= ui
                                        .checkbox(
                                            &mut s.show_follows_shares,
                                            "Follows, Shares & Subs",
                                        )
                                        .changed();
                                    settings_changed |=
                                        ui.checkbox(&mut s.show_likes, "Likes").changed();
                                    settings_changed |=
                                        ui.checkbox(&mut s.show_joins, "Joins").changed();

                                    ui.separator();
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Appearance")
                                                .color(TEXT_MUTED)
                                                .size(10.5),
                                        );
                                        for (label, light) in [("Dark", false), ("Light", true)] {
                                            if ui
                                                .selectable_value(&mut s.light_cards, light, label)
                                                .changed()
                                            {
                                                self.feed_style =
                                                    LiveFeedStyle::compile(&s.feed_css, light)
                                                        .unwrap_or_else(|_| {
                                                            LiveFeedStyle::standard(light)
                                                        });
                                                settings_changed = true;
                                            }
                                        }
                                    });
                                    if ui
                                        .add_sized(
                                            [ui.available_width(), 25.0],
                                            egui::Button::new("Custom CSS..."),
                                        )
                                        .clicked()
                                    {
                                        self.feed_css_editor = Some(FeedCssEditor::new(s));
                                        close_pop = true;
                                    }
                                    settings_changed |= ui
                                        .checkbox(
                                            &mut self.profile.live_feed_settings.auto_scroll,
                                            "Auto-scroll to latest",
                                        )
                                        .changed();

                                    ui.separator();
                                    let clear_btn = egui::Button::new(
                                        RichText::new("Clear Feed").size(11.0).color(
                                            if has_items {
                                                Color32::from_rgb(254, 202, 202)
                                            } else {
                                                TEXT_MUTED
                                            },
                                        ),
                                    )
                                    .fill(if has_items {
                                        Color32::from_rgb(56, 22, 30)
                                    } else {
                                        BG_STAGE
                                    })
                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                    .corner_radius(CornerRadius::same(5));
                                    if ui
                                        .add_enabled(has_items, clear_btn)
                                        .on_hover_text("Clear messages in this panel")
                                        .clicked()
                                    {
                                        clear_now = true;
                                        close_pop = true;
                                    }
                                });
                        });
                });

            // Close popover cleanly on click outside (ignore clicks on the Gear button itself)
            if ctx.input(|i| i.pointer.any_pressed())
                && let Some(pos) = ctx.input(|i| i.pointer.interact_pos())
                && !area_resp.response.rect.contains(pos)
                && !gear_btn_rect.contains(pos)
            {
                close_pop = true;
            }
            if close_pop {
                self.live_feed_settings_open = false;
            }
        }

        settings_changed |= self.edit_feed_css(ctx);

        if !avatars_to_fetch.is_empty()
            && let Some(client) = self.bridge.clone()
        {
            for (url, fallbacks) in avatars_to_fetch {
                let canon = canonical_avatar_key(&url);
                let pending_key = if canon.is_empty() {
                    url.clone()
                } else {
                    canon.to_string()
                };
                if self.avatar_pending.insert(pending_key.clone())
                    && self
                        .avatar_worker_tx
                        .try_send(ImageRequest {
                            client: Some(Arc::clone(&client)),
                            url,
                            fallbacks,
                            gift_cache: None,
                        })
                        .is_err()
                {
                    self.avatar_pending.remove(&pending_key);
                }
            }
        }
        if settings_changed {
            self.save_profile();
        }
        if clear_now {
            self.live_feed.clear_messages();
        }
        if send_now {
            self.send_live_chat_message();
        }
        if toggle_pin {
            self.live_feed_always_on_top = !self.live_feed_always_on_top;
            self.profile.live_feed_settings.popout_always_on_top = self.live_feed_always_on_top;
            self.live_feed_applied_topmost = None;
            self.live_feed_last_topmost_check = None;
            self.save_profile();
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                if self.live_feed_always_on_top {
                    egui::WindowLevel::AlwaysOnTop
                } else {
                    egui::WindowLevel::Normal
                },
            ));
            let _ = crate::win_preview::apply_window_topmost_titled(
                "Live Feed - TikTok Rust Lite",
                self.live_feed_always_on_top,
            );
        }
        if toggle_popout {
            self.toggle_feed_popout();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparent_popout_row_keeps_chat_text_and_avatar_fully_opaque() {
        let ctx = egui::Context::default();
        let avatar_img = ColorImage::from_rgba_unmultiplied([8, 8], &[220u8; 8 * 8 * 4]);
        let tex = ctx.load_texture("test_viewer_avatar", avatar_img, TextureOptions::LINEAR);
        let hud_style = LiveFeedStyle::compile(LiveFeedStyle::HUD_CSS, false).unwrap();
        let item = LiveFeedItem {
            id: "m1".into(),
            kind: LiveFeedKind::Chat,
            user_id: "u1".into(),
            username: "Raka".into(),
            display_id: "raka_id".into(),
            text: "Suara dan gambar jernih banget!".into(),
            gift_id: String::new(),
            gift_name: String::new(),
            group_id: String::new(),
            count: 1,
            diamonds: 0,
            repeat_end: true,
            avatar_url: "https://p16-sign-va.tiktokcdn.com/avatar.jpeg".into(),
            avatar_fallback_urls: Vec::new(),
            is_follower: true,
            badge_level: 12,
            fan_tier: "II".into(),
        };

        let out_clear = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
                .show(ctx, |ui| {
                    paint_live_feed_row(ui, &item, &hud_style, Some(&tex), 0);
                });
        });

        let mut saw_opaque_avatar = false;
        let mut saw_opaque_foreground_text = false;
        let mut saw_shadow_text = false;
        let mut saw_card_body_bg = false;

        fn inspect_shape(
            shape: &egui::Shape,
            tex_id: egui::TextureId,
            saw_opaque_avatar: &mut bool,
            saw_opaque_foreground_text: &mut bool,
            saw_shadow_text: &mut bool,
            saw_card_body_bg: &mut bool,
        ) {
            match shape {
                egui::Shape::Vec(list) => {
                    for s in list {
                        inspect_shape(
                            s,
                            tex_id,
                            saw_opaque_avatar,
                            saw_opaque_foreground_text,
                            saw_shadow_text,
                            saw_card_body_bg,
                        );
                    }
                }
                egui::Shape::Mesh(mesh) if mesh.texture_id == tex_id => {
                    assert!(
                        mesh.vertices.iter().all(|v| v.color == Color32::WHITE),
                        "avatar texture vertices must stay 100% opaque Color32::WHITE"
                    );
                    *saw_opaque_avatar = true;
                }
                egui::Shape::Rect(r) if r.fill_texture_id() == tex_id => {
                    assert_eq!(
                        r.fill,
                        Color32::WHITE,
                        "avatar textured rect must stay 100% opaque Color32::WHITE"
                    );
                    *saw_opaque_avatar = true;
                }
                egui::Shape::Text(t) => {
                    if let Some(ov) = t.override_text_color {
                        assert!(ov.a() >= 150, "contrast shadow must be clearly visible");
                        *saw_shadow_text = true;
                    } else {
                        assert!(
                            t.galley
                                .job
                                .sections
                                .iter()
                                .all(|s| s.format.color.a() == 255),
                            "chat and username text sections must stay at alpha=255"
                        );
                        *saw_opaque_foreground_text = true;
                    }
                }
                egui::Shape::Rect(r) => {
                    if r.rect.width() > 150.0 && r.rect.height() > 24.0 && r.fill.a() > 0 {
                        *saw_card_body_bg = true;
                    }
                }
                _ => {}
            }
        }

        for clipped in &out_clear.shapes {
            inspect_shape(
                &clipped.shape,
                tex.id(),
                &mut saw_opaque_avatar,
                &mut saw_opaque_foreground_text,
                &mut saw_shadow_text,
                &mut saw_card_body_bg,
            );
        }
        assert!(saw_opaque_avatar);
        assert!(saw_opaque_foreground_text);
        assert!(saw_shadow_text);
        assert!(
            !saw_card_body_bg,
            "card body background must be completely transparent at bg_alpha=0"
        );

        assert_eq!(scale_alpha(255, 0), 0);
        assert_eq!(scale_alpha(255, 128), 128);
        assert_eq!(scale_alpha(255, 255), 255);
        assert!(text_contrast_shadow(Color32::WHITE, 255).is_none());
        assert!(text_contrast_shadow(Color32::WHITE, 80).is_some());
    }

    #[test]
    fn live_feed_header_action_pills_fit_narrow_dock_without_overlapping() {
        let ctx = egui::Context::default();
        let mut pop_rect = Rect::NOTHING;
        let mut pin_rect = Rect::NOTHING;
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_width(248.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Live Feed").strong().size(12.5));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let _ = icon_button(
                            ui,
                            ObsIcon::Gear,
                            24.0,
                            ICON_IDLE,
                            BG_SURFACE,
                            "Live Feed Settings",
                        );
                        pin_rect = feed_header_action_pill(
                            ui,
                            Some(FeedHeaderGlyph::Pin),
                            Some("Pin"),
                            true,
                            false,
                            "Pin on top of all windows",
                        )
                        .rect;
                        pop_rect = feed_header_action_pill(
                            ui,
                            Some(FeedHeaderGlyph::PopOut),
                            Some("Pop Out"),
                            false,
                            true,
                            "Pop out Live Chat (stays above games)",
                        )
                        .rect;
                    });
                });
            });
        });
        assert!(pop_rect.width() >= 50.0 && pin_rect.width() >= 36.0);
        assert!(
            pop_rect.max.x <= pin_rect.min.x,
            "Pop Out and Pin buttons must not overlap at min dock width"
        );
        assert!(!out.shapes.is_empty());
    }
}
