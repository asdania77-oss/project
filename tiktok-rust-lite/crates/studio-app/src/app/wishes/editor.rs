use super::*;
use catalog::Catalog;
use egui::Align2;

const PINK: Color32 = Color32::from_rgb(232, 49, 90);
const TILE: Color32 = Color32::from_rgb(35, 36, 43);
const GOLD: Color32 = Color32::from_rgb(255, 209, 76);

#[derive(Default, PartialEq, Eq)]
enum Page {
    #[default]
    Settings,
    History,
    Gifts,
    Templates,
    Replace(usize),
}

#[derive(Default)]
pub(in crate::app) struct WishEditor {
    id: Option<String>,
    name: String,
    rows: Vec<ViewerWish>,
    horizontal: bool,
    page: Page,
    search: String,
    selected: Vec<String>,
    only_current: bool,
    matches: Vec<String>,
    matched_revision: Option<u64>,
    game: bool,
    editing: Option<usize>,
}

struct Template {
    name: &'static str,
    items: &'static [(&'static str, &'static str)],
    game: bool,
}
const TEMPLATES: &[Template] = &[
    Template {
        name: "Freeze challenge",
        game: false,
        items: &[("Rose", "Freeze"), ("Finger Heart", "Unfreeze")],
    },
    Template {
        name: "Dance requests",
        game: false,
        items: &[
            ("Finger Heart", "Finger Dance"),
            ("Paper Crane", "Freestyle"),
            ("Corgi", "Dance with chat"),
        ],
    },
    Template {
        name: "Sing with me",
        game: false,
        items: &[
            ("Rose", "Pop song"),
            ("Heart Me", "Love song"),
            ("Doughnut", "Your request"),
        ],
    },
    Template {
        name: "Survival challenge",
        game: true,
        items: &[
            ("TikTok", "Drop item"),
            ("Rose", "Creeper"),
            ("Perfume", "MLG"),
            ("Doughnut", "Golden apple"),
            ("Finger Heart", "Warden"),
        ],
    },
    Template {
        name: "Game night",
        game: true,
        items: &[
            ("Finger Heart", "Drop item"),
            ("Paper Crane", "Drop everything"),
            ("Corgi", "Quit & chat"),
        ],
    },
    Template {
        name: "Parkour challenge",
        game: true,
        items: &[
            ("GG", "Jump"),
            ("Ice Cream Cone", "Restart"),
            ("Mishka Bear", "Skip a level"),
        ],
    },
];

struct Artwork<'a> {
    enabled: bool,
    pending: &'a HashSet<String>,
    catalog: &'a Catalog,
    textures: &'a HashMap<String, TextureHandle>,
    missing: Vec<String>,
}
impl Artwork<'_> {
    fn paint(&mut self, ui: &egui::Ui, g: &Gift, rect: Rect) {
        if !ui.is_rect_visible(rect) {
            return;
        }
        let canon = crate::obs_model::canonical_avatar_key(&g.icon);
        if self.enabled
            && let Some(tex) = self
                .textures
                .get(canon)
                .or_else(|| self.textures.get(&g.icon))
        {
            ui.painter().image(
                tex.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            if self.enabled
                && !g.icon.is_empty()
                && !self.pending.contains(canon)
                && !self.pending.contains(&g.icon)
                && !self.missing.contains(&g.icon)
            {
                self.missing.push(g.icon.clone());
            }
            let label: String = g.name.chars().take(2).collect();
            ui.painter()
                .circle_filled(rect.center(), rect.height() * 0.46, BG_ROW_SELECTED);
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional((rect.height() * 0.39).clamp(8.0, 14.0)),
                TEXT_PRIMARY,
            );
        }
    }
}

const INCOMPLETE_REWARD_HINT: &str = "Fill in each gift reward or click Select template";
const DISABLED_REWARD_HOVER: &str = "Fill in each gift reward or click Select template first";
const STARTER_FALLBACK_ACTIONS: [&str; 6] = [
    "Finger Dance",
    "Freestyle",
    "Dance with chat",
    "Sing a song",
    "Shoutout",
    "Viewer choice",
];

fn has_filled_wish_actions(rows: &[ViewerWish]) -> bool {
    rows.iter().any(|r| !r.action.trim().is_empty())
}

fn starter_template_index(game: bool) -> usize {
    if game { 4 } else { 1 }
}

fn wish_incomplete_hint(rows: &[ViewerWish]) -> Option<&'static str> {
    if valid_wishes(rows) {
        return None;
    }
    if !(2..=6).contains(&rows.len()) {
        return Some("Add 2–6 gifts or click Select template");
    }
    if rows.iter().any(|r| r.gift.trim().is_empty()) {
        return Some("Enter a gift name or ID for each row");
    }
    if rows.iter().any(|r| r.action.trim().is_empty()) {
        return Some(INCOMPLETE_REWARD_HINT);
    }
    Some("Choose different gifts for each row")
}

fn wish_disabled_hover_text(
    rows: &[ViewerWish],
    is_live: bool,
    for_start_now: bool,
) -> &'static str {
    if !valid_wishes(rows) {
        if !(2..=6).contains(&rows.len()) {
            return "Add 2–6 gifts or click Select template first";
        }
        if rows.iter().any(|r| r.gift.trim().is_empty()) {
            return "Enter a gift name or ID for each row first";
        }
        if rows.iter().any(|r| r.action.trim().is_empty()) {
            return DISABLED_REWARD_HOVER;
        }
        return "Choose different gifts for each row first";
    }
    if for_start_now && !is_live {
        return "Go LIVE first, or click Add source";
    }
    DISABLED_REWARD_HOVER
}

fn primary_btn(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label).color(Color32::WHITE).strong())
            .fill(PINK)
            .min_size(Vec2::new(92.0, 30.0)),
    )
}

fn primary(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    primary_btn(ui, label, enabled).clicked()
}

fn preview(
    ui: &mut egui::Ui,
    rows: &[ViewerWish],
    horizontal: bool,
    round: Option<&WishRound>,
    art: &mut Artwork<'_>,
) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 126.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 6, Color32::from_rgb(7, 8, 12));
    let screen = Rect::from_center_size(r.center(), Vec2::new(276.0, 116.0));
    p.rect_filled(screen, 8, Color32::from_rgb(34, 34, 49));
    p.circle_filled(
        screen.left_top() + Vec2::splat(15.0),
        8.0,
        Color32::from_gray(70),
    );
    p.rect_filled(
        Rect::from_min_size(
            screen.left_top() + Vec2::new(28.0, 11.0),
            Vec2::new(60.0, 8.0),
        ),
        4,
        Color32::from_gray(60),
    );
    if rows.is_empty() {
        p.text(
            screen.center(),
            Align2::CENTER_CENTER,
            "Add 2–6 Gifts to preview",
            FontId::proportional(12.0),
            TEXT_SECONDARY,
        );
        return;
    }
    let n = rows.len() as f32;
    for (i, row) in rows.iter().enumerate() {
        let size = if horizontal {
            Vec2::new(262.0 / n, 64.0)
        } else {
            Vec2::new(138.0, (108.0 / n).min(28.0))
        };
        let pos = if horizontal {
            screen.left_center() + Vec2::new(7.0 + i as f32 * size.x, -24.0)
        } else {
            screen.right_center() + Vec2::new(-146.0, (i as f32 - n * 0.5) * size.y)
        };
        let tile = Rect::from_min_size(pos, size).shrink(0.5);
        let points = round.map_or(0, |r| r.points[i]);
        let leading = points > 0 && round.is_some_and(|r| r.points.iter().all(|p| *p <= points));
        p.rect_filled(
            tile,
            2,
            if leading {
                Color32::from_rgb(5, 132, 80)
            } else {
                Color32::from_black_alpha(85)
            },
        );
        let gift = art.catalog.find(&row.gift);
        if let Some(g) = gift {
            let center = if horizontal {
                tile.center_top() + Vec2::new(0.0, 16.0)
            } else {
                tile.left_center() + Vec2::new(11.0, 0.0)
            };
            art.paint(
                ui,
                g,
                Rect::from_center_size(
                    center,
                    Vec2::splat(if horizontal {
                        28.0
                    } else {
                        tile.height().min(22.0)
                    }),
                ),
            );
        }
        let action = if row.action.is_empty() {
            gift.map_or(&row.gift, |g| &g.name)
        } else {
            &row.action
        };
        let (text, score) = if horizontal {
            (
                tile.center() + Vec2::new(0.0, 6.0),
                tile.center_bottom() - Vec2::new(0.0, 9.0),
            )
        } else {
            (tile.center(), tile.right_center() - Vec2::new(12.0, 0.0))
        };
        let width = if horizontal { tile.width() - 3.0 } else { 94.0 };
        p.with_clip_rect(Rect::from_center_size(text, Vec2::new(width, 16.0)))
            .text(
                text,
                Align2::CENTER_CENTER,
                action,
                FontId::proportional(10.5),
                Color32::WHITE,
            );
        if points > 0 {
            p.text(
                score,
                Align2::CENTER_CENTER,
                points.to_string(),
                FontId::proportional(10.0),
                TEXT_SECONDARY,
            );
        }
    }
}

impl WishEditor {
    pub(in crate::app) fn gift_picker() -> Self {
        Self {
            page: Page::Gifts,
            name: LayerKind::ViewerWishes.obs_name().to_owned(),
            ..Default::default()
        }
    }

    fn gifts(
        &mut self,
        ui: &mut egui::Ui,
        height: f32,
        art: &mut Artwork<'_>,
        online: bool,
    ) -> bool {
        let limit = 6usize.saturating_sub(self.rows.len());
        let cat = art.catalog;
        if cat.current.is_empty() {
            self.only_current = false;
        }
        let mut refresh = false;
        let mut changed = false;
        ui.horizontal(|ui| {
            changed = ui
                .add(
                    egui::TextEdit::singleline(&mut self.search)
                        .desired_width(193.0)
                        .hint_text("Search name or ID"),
                )
                .changed();
            changed |= ui
                .selectable_value(&mut self.only_current, false, "All")
                .changed();
            if ui
                .add_enabled(
                    !cat.current.is_empty(),
                    egui::Button::new("TikTok").selected(self.only_current),
                )
                .clicked()
            {
                self.only_current = true;
                changed = true;
            }
            refresh = ui
                .add_enabled(online && !cat.loading, egui::Button::new("Refresh"))
                .clicked();
        });
        if changed || self.matched_revision != Some(cat.revision) {
            let query = self.search.trim().to_lowercase();
            self.matches.clear();
            self.matches.extend(
                cat.items(self.only_current)
                    .filter(|g| {
                        query.is_empty()
                            || g.name.to_lowercase().contains(&query)
                            || g.id.contains(&query)
                            || catalog::lookup(&g.id).is_some_and(|i| {
                                catalog::offline(i).name.to_lowercase().contains(&query)
                            })
                    })
                    .map(|g| g.id.clone()),
            );
            self.matched_revision = Some(cat.revision);
        }
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("gifts")
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false]);
        if changed {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        if self.matches.is_empty() {
            ui.label("No matching Gifts. Try a Gift ID or use Custom Gift.");
        } else {
            let tile_h = if art.enabled { 106.0 } else { 62.0 };
            scroll.show_rows(ui, tile_h, self.matches.len().div_ceil(3), |ui, range| {
                for group in self.matches.chunks(3).skip(range.start).take(range.len()) {
                    let width = (ui.available_width() - 14.0) / 3.0;
                    ui.horizontal(|ui| {
                        for key in group {
                            let g = cat.find(key).expect("current gift revision");
                            let used = self.rows.iter().any(|r| gift_key(&r.gift) == g.id);
                            let selected = self.selected.contains(&g.id);
                            let enabled = !used && (selected || self.selected.len() < limit);
                            let (rect, resp) = ui.allocate_exact_size(
                                Vec2::new(width, tile_h),
                                if enabled {
                                    Sense::click()
                                } else {
                                    Sense::hover()
                                },
                            );
                            if resp.clicked() && enabled {
                                if selected {
                                    self.selected.retain(|i| i != &g.id);
                                } else {
                                    self.selected.push(g.id.clone());
                                }
                            }
                            let p = ui.painter();
                            p.rect_filled(
                                rect,
                                6,
                                if selected {
                                    Color32::from_rgb(66, 40, 53)
                                } else if enabled && resp.hovered() {
                                    BG_ROW_HOVER
                                } else {
                                    TILE
                                },
                            );
                            let check = Rect::from_min_size(
                                rect.right_top() + Vec2::new(-21.0, 6.0),
                                Vec2::splat(15.0),
                            );
                            p.rect_stroke(
                                check,
                                3,
                                Stroke::new(1.0_f32, TEXT_MUTED),
                                StrokeKind::Inside,
                            );
                            if selected || used {
                                p.rect_filled(check, 3, if used { TEXT_MUTED } else { PINK });
                                p.line_segment(
                                    [
                                        check.center() + Vec2::new(-4.0, 0.0),
                                        check.center() + Vec2::new(-1.0, 3.0),
                                    ],
                                    Stroke::new(1.7_f32, Color32::WHITE),
                                );
                                p.line_segment(
                                    [
                                        check.center() + Vec2::new(-1.0, 3.0),
                                        check.center() + Vec2::new(4.0, -3.0),
                                    ],
                                    Stroke::new(1.7_f32, Color32::WHITE),
                                );
                            }
                            let c = rect.center_top();
                            if art.enabled {
                                art.paint(
                                    ui,
                                    g,
                                    Rect::from_center_size(
                                        c + Vec2::new(0.0, 34.0),
                                        Vec2::splat(52.0),
                                    ),
                                );
                            }
                            p.text(
                                c + Vec2::new(0.0, tile_h - 34.0),
                                Align2::CENTER_CENTER,
                                &g.name,
                                FontId::proportional(if g.name.len() > 16 { 10.0 } else { 12.0 }),
                                if enabled { TEXT_PRIMARY } else { TEXT_MUTED },
                            );
                            p.circle_filled(c + Vec2::new(-16.0, tile_h - 15.0), 4.0, GOLD);
                            p.text(
                                c + Vec2::new(-7.0, tile_h - 15.0),
                                Align2::LEFT_CENTER,
                                g.coins.to_string(),
                                FontId::proportional(11.5),
                                TEXT_PRIMARY,
                            );
                            resp.on_hover_text(format!("{} · ID {}", g.name, g.id));
                        }
                    });
                }
            });
        }
        let status = if cat.loading {
            "Syncing with TikTok...".to_owned()
        } else if cat.failed {
            "Sync failed · using cached list".to_owned()
        } else if cat.current.is_empty() {
            "Offline catalog · availability varies".to_owned()
        } else {
            format!("{} from TikTok", cat.current.len())
        };
        ui.label(
            RichText::new(format!("{} Gifts · {status}", self.matches.len()))
                .size(11.5)
                .color(TEXT_SECONDARY),
        );
        ui.horizontal(|ui| {
            ui.label(format!("{} / {limit}", self.selected.len()));
            if ui.button("Custom Gift").clicked() {
                self.editing = Some(self.rows.len());
                self.rows.push(ViewerWish::default());
                self.page = Page::Settings;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Cancel").clicked() {
                    self.page = Page::Settings;
                }
                if primary(ui, "Confirm", !self.selected.is_empty()) {
                    self.rows
                        .extend(self.selected.drain(..).map(|gift| ViewerWish {
                            gift,
                            ..Default::default()
                        }));
                    self.page = Page::Settings;
                }
            });
        });
        refresh
    }

    fn templates(&mut self, ui: &mut egui::Ui, height: f32, art: &mut Artwork<'_>) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.game, false, "General");
            ui.selectable_value(&mut self.game, true, "Game Control");
        });
        egui::ScrollArea::vertical()
            .id_salt("templates")
            .max_height(height)
            .min_scrolled_height(height)
            .show(ui, |ui| {
                for (i, t) in TEMPLATES.iter().enumerate() {
                    if t.game != self.game {
                        continue;
                    }
                    egui::Frame::new()
                        .fill(TILE)
                        .corner_radius(6)
                        .inner_margin(10)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.strong(t.name);
                            for &(gift, action) in t.items {
                                ui.horizontal(|ui| {
                                    let (r, _) =
                                        ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                                    if let Some(g) = art.catalog.find(gift) {
                                        art.paint(ui, g, r);
                                    }
                                    ui.label(action);
                                    ui.weak(gift);
                                });
                            }
                            if primary(ui, "Apply", true) {
                                if !has_filled_wish_actions(&self.rows) {
                                    self.apply(i);
                                } else {
                                    self.page = Page::Replace(i);
                                }
                            }
                        });
                }
            });
        if ui.button("Back").clicked() {
            self.page = Page::Settings;
        }
    }

    fn apply(&mut self, i: usize) {
        self.rows = TEMPLATES[i]
            .items
            .iter()
            .map(|&(gift, action)| ViewerWish {
                gift: gift.into(),
                action: action.into(),
                ..Default::default()
            })
            .collect();
        self.page = Page::Settings;
    }

    fn apply_starter(&mut self) {
        let preset_idx = starter_template_index(self.game);
        if (2..=6).contains(&self.rows.len())
            && has_filled_wish_actions(&self.rows)
            && self.rows.iter().any(|r| r.action.trim().is_empty())
        {
            for (i, row) in self.rows.iter_mut().enumerate() {
                if row.action.trim().is_empty() {
                    row.action =
                        STARTER_FALLBACK_ACTIONS[i % STARTER_FALLBACK_ACTIONS.len()].into();
                }
            }
            if valid_wishes(&self.rows) {
                self.page = Page::Settings;
                return;
            }
        }
        self.apply(preset_idx);
    }

    fn settings(&mut self, ui: &mut egui::Ui, portrait: bool, art: &mut Artwork<'_>) {
        ui.horizontal(|ui| {
            let total_w = ui.available_width();
            let quick_w = 112.0_f32;
            let select_w = (total_w - quick_w - ui.spacing().item_spacing.x).max(140.0);
            if ui
                .add_sized(
                    [select_w, 32.0],
                    egui::Button::new("Select template").fill(TILE),
                )
                .clicked()
            {
                self.page = Page::Templates;
            }
            if ui
                .add_sized(
                    [quick_w, 32.0],
                    egui::Button::new("Quick starter").fill(TILE),
                )
                .on_hover_text("Fill starter gifts and rewards")
                .clicked()
            {
                self.apply_starter();
            }
        });
        ui.horizontal(|ui| {
            ui.strong(format!("Viewer Wishes ({})", self.rows.len()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(self.rows.len() < 6, egui::Button::new("+ Add"))
                    .clicked()
                {
                    self.search.clear();
                    self.matched_revision = None;
                    self.selected.clear();
                    self.page = Page::Gifts;
                }
            });
        });
        let mut remove = None;
        let mut swap = None;
        let count = self.rows.len();
        for (i, row) in self.rows.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                egui::Frame::new()
                    .fill(TILE)
                    .corner_radius(5)
                    .inner_margin(5)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (r, resp) =
                                ui.allocate_exact_size(Vec2::new(48.0, 41.0), Sense::click());
                            let gift = art.catalog.find(&row.gift);
                            if let Some(g) = gift {
                                art.paint(
                                    ui,
                                    g,
                                    Rect::from_center_size(
                                        r.center_top() + Vec2::new(0.0, 14.0),
                                        Vec2::splat(30.0),
                                    ),
                                );
                                ui.painter().circle_filled(
                                    r.center_bottom() + Vec2::new(-12.0, -5.0),
                                    3.5,
                                    GOLD,
                                );
                                ui.painter().text(
                                    r.center_bottom() + Vec2::new(5.0, -5.0),
                                    Align2::CENTER_CENTER,
                                    g.coins.to_string(),
                                    FontId::proportional(10.5),
                                    TEXT_PRIMARY,
                                );
                            } else {
                                ui.painter().text(
                                    r.center(),
                                    Align2::CENTER_CENTER,
                                    "Edit",
                                    FontId::proportional(11.0),
                                    TEXT_SECONDARY,
                                );
                            }
                            if resp
                                .on_hover_text(format!(
                                    "{} · Edit gift or local icon",
                                    gift.map_or(&row.gift, |g| &g.name)
                                ))
                                .clicked()
                            {
                                self.editing = if self.editing == Some(i) {
                                    None
                                } else {
                                    Some(i)
                                };
                            }
                            let amber_idle = Stroke::new(
                                1.0_f32,
                                Color32::from_rgba_unmultiplied(
                                    STATE_AMBER.r(),
                                    STATE_AMBER.g(),
                                    STATE_AMBER.b(),
                                    165,
                                ),
                            );
                            let action_blank = row.action.trim().is_empty();
                            let edit_resp = ui
                                .scope(|ui| {
                                    if action_blank {
                                        ui.visuals_mut().widgets.inactive.bg_stroke = amber_idle;
                                        ui.visuals_mut().widgets.hovered.bg_stroke =
                                            Stroke::new(1.2_f32, STATE_AMBER);
                                    }
                                    ui.add(
                                        egui::TextEdit::singleline(&mut row.action)
                                            .desired_width((ui.available_width() - 88.0).max(90.0))
                                            .hint_text("Enter gift reward")
                                            .char_limit(32)
                                            .margin(Margin::symmetric(8, 6)),
                                    )
                                })
                                .inner;
                            if action_blank && !edit_resp.has_focus() {
                                ui.painter().rect_stroke(
                                    edit_resp.rect,
                                    CornerRadius::same(5),
                                    amber_idle,
                                    StrokeKind::Inside,
                                );
                            }
                            if ui.small_button("−").on_hover_text("Remove").clicked() {
                                remove = Some(i);
                            }
                            let (handle, drag) =
                                ui.allocate_exact_size(Vec2::new(20.0, 27.0), Sense::drag());
                            for y in [-4.0, 0.0, 4.0] {
                                ui.painter().hline(
                                    handle.x_range().shrink(3.0),
                                    handle.center().y + y,
                                    Stroke::new(1.5_f32, TEXT_MUTED),
                                );
                            }
                            let drag = drag.on_hover_cursor(egui::CursorIcon::Grab);
                            if drag.drag_stopped()
                                && let Some(pos) = ui.input(|i| i.pointer.latest_pos())
                            {
                                let target = (i as isize
                                    + ((pos.y - drag.rect.center().y) / 57.0).round() as isize)
                                    .clamp(0, count as isize - 1);
                                swap = Some((i, target as usize));
                            }
                        });
                        if row.gift.is_empty() || self.editing == Some(i) {
                            let amber_gift = Stroke::new(
                                1.0_f32,
                                Color32::from_rgba_unmultiplied(
                                    STATE_AMBER.r(),
                                    STATE_AMBER.g(),
                                    STATE_AMBER.b(),
                                    165,
                                ),
                            );
                            let gift_blank = row.gift.trim().is_empty();
                            ui.horizontal(|ui| {
                                let gift_resp = ui
                                    .scope(|ui| {
                                        if gift_blank {
                                            ui.visuals_mut().widgets.inactive.bg_stroke =
                                                amber_gift;
                                            ui.visuals_mut().widgets.hovered.bg_stroke =
                                                Stroke::new(1.2_f32, STATE_AMBER);
                                        }
                                        ui.add(
                                            egui::TextEdit::singleline(&mut row.gift)
                                                .desired_width(116.0)
                                                .hint_text("Gift or ID")
                                                .char_limit(48),
                                        )
                                    })
                                    .inner;
                                if gift_blank && !gift_resp.has_focus() {
                                    ui.painter().rect_stroke(
                                        gift_resp.rect,
                                        CornerRadius::same(5),
                                        amber_gift,
                                        StrokeKind::Inside,
                                    );
                                }
                                ui.add(
                                    egui::TextEdit::singleline(&mut row.icon)
                                        .desired_width(178.0)
                                        .hint_text("Local icon (optional)"),
                                );
                                if ui.button("OK").clicked() {
                                    self.editing = None;
                                }
                            });
                        }
                    });
            });
        }
        if let Some(i) = remove {
            self.rows.remove(i);
            self.editing = None;
        }
        if let Some((from, to)) = swap {
            let r = self.rows.remove(from);
            self.rows.insert(to, r);
        }
        ui.collapsing("More settings", |ui| {
            ui.horizontal(|ui| {
                ui.label("Gift bar");
                ui.add_enabled_ui(portrait, |ui| {
                    ui.selectable_value(&mut self.horizontal, true, "Horizontal");
                })
                .response
                .on_disabled_hover_text("Use a portrait scene for the horizontal layout.");
                ui.selectable_value(&mut self.horizontal, false, "Vertical");
            });
            ui.horizontal(|ui| {
                ui.label("Source name");
                ui.text_edit_singleline(&mut self.name);
            });
        });
    }
}

impl StudioLiteApp {
    pub(in crate::app) fn ui_wish_dialog(&mut self, ctx: &egui::Context) -> bool {
        let adding = self.show_add_source_modal && self.add_source_kind == LayerKind::ViewerWishes;
        let existing = self.edit_source_layer_id.as_ref().and_then(|id| {
            self.active_scene()
                .layers
                .iter()
                .find(|l| &l.id == id && l.kind == LayerKind::ViewerWishes)
        });
        if !adding && existing.is_none() {
            self.wish_editor = None;
            return false;
        }
        let mut editor = if self.wish_editor.is_none() {
            if let Some(layer) = existing {
                WishEditor {
                    id: Some(layer.id.clone()),
                    name: layer.name.clone(),
                    rows: layer.wishes.clone(),
                    horizontal: layer.wishes_horizontal,
                    ..Default::default()
                }
            } else {
                WishEditor {
                    name: self.add_source_name.clone(),
                    rows: ["Finger Heart", "Paper Crane", "Corgi"]
                        .map(|gift| ViewerWish {
                            gift: gift.into(),
                            ..Default::default()
                        })
                        .into(),
                    ..Default::default()
                }
            }
        } else {
            self.wish_editor.take().unwrap()
        };
        if editor.page == Page::Gifts {
            self.request_gifts(false);
        }
        let mut art = Artwork {
            enabled: self.profile.download_gift_images,
            pending: &self.avatar_pending,
            catalog: &self.wish_session.catalog,
            textures: &self.avatar_textures,
            missing: Vec::new(),
        };
        let mut refresh = false;
        let round = editor
            .id
            .as_ref()
            .and_then(|id| self.wish_session.rounds.get(id));
        let mut open = true;
        let mut save = false;
        let mut start = false;
        let mut stop = false;
        let mut cancel = false;
        let title = match editor.page {
            Page::Gifts => "Add Gifts",
            Page::Templates => "Templates",
            _ => "Viewer Wishes",
        };
        let height = (ctx.screen_rect().height() - 256.0).clamp(220.0, 434.0);
        show_studio_modal(
            ctx,
            "viewer_wishes",
            title,
            Some(ObsIcon::AlertBox),
            474.0,
            &mut open,
            |ui, _| {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut art.enabled, "Download Gift images");
                    ui.label(
                        RichText::new(if art.enabled {
                            "Only visible Gifts · cached locally"
                        } else {
                            "Text only · no image downloads"
                        })
                        .size(11.0)
                        .color(TEXT_SECONDARY),
                    );
                });
                match editor.page {
                    Page::Gifts => {
                        refresh = editor.gifts(
                            ui,
                            height,
                            &mut art,
                            self.logged_in && self.bridge.is_some(),
                        );
                        return;
                    }
                    Page::Templates => {
                        editor.templates(ui, height, &mut art);
                        return;
                    }
                    Page::Replace(i) => {
                        ui.strong("Use combination?");
                        ui.label("This will replace your previous Viewer Wishes.");
                        ui.horizontal(|ui| {
                            if primary(ui, "Use", true) {
                                editor.apply(i);
                            }
                            if ui.button("Cancel").clicked() {
                                editor.page = Page::Templates;
                            }
                        });
                        return;
                    }
                    _ => {}
                }
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut editor.page, Page::Settings, "Settings");
                    ui.selectable_value(&mut editor.page, Page::History, "History");
                });
                if editor.page == Page::History {
                    ui.small("Completed rounds in this session");
                    egui::ScrollArea::vertical()
                        .id_salt("history")
                        .max_height(height)
                        .min_scrolled_height(height)
                        .show(ui, |ui| {
                            let history = &self.wish_session.history;
                            if history.is_empty() {
                                ui.label("No completed rounds yet.");
                            }
                            for (i, entries) in history.iter().enumerate() {
                                ui.separator();
                                ui.strong(format!("Round {}", history.len() - i));
                                for (key, action, n) in entries {
                                    ui.horizontal(|ui| {
                                        let gift = art.catalog.find(key);
                                        if let Some(g) = gift {
                                            let (r, _) = ui.allocate_exact_size(
                                                Vec2::splat(28.0),
                                                Sense::hover(),
                                            );
                                            art.paint(ui, g, r);
                                        }
                                        ui.label(action);
                                        ui.weak(gift.map_or(key, |g| &g.name));
                                        ui.strong(format!("{n} pts"));
                                    });
                                }
                            }
                        });
                    return;
                }
                preview(ui, &editor.rows, editor.horizontal, round, &mut art);
                egui::ScrollArea::vertical()
                    .id_salt("wish_rows")
                    .max_height(height - 124.0)
                    .min_scrolled_height(height - 124.0)
                    .show(ui, |ui| {
                        ui.add_enabled_ui(round.is_none(), |ui| {
                            editor.settings(ui, self.profile.is_portrait, &mut art)
                        });
                    });
                ui.separator();
                let valid = valid_wishes(&editor.rows);
                if let Some(hint) = wish_incomplete_hint(&editor.rows) {
                    ui.label(RichText::new(hint).size(11.5).color(TEXT_MUTED));
                } else if !self.is_live {
                    ui.label(
                        RichText::new("Save the overlay now. Go LIVE to start counting Gifts.")
                            .size(11.5)
                            .color(TEXT_SECONDARY),
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if round.is_some() {
                        stop = primary(ui, "Stop & reset", true);
                    } else {
                        let start_tip = wish_disabled_hover_text(&editor.rows, self.is_live, true);
                        let save_tip = wish_disabled_hover_text(&editor.rows, self.is_live, false);
                        start = primary_btn(ui, "Start now", valid && self.is_live)
                            .on_disabled_hover_text(start_tip)
                            .clicked();
                        save = ui
                            .add_enabled(
                                valid,
                                egui::Button::new(if adding { "Add source" } else { "Save" })
                                    .min_size(Vec2::new(88.0, 30.0)),
                            )
                            .on_disabled_hover_text(save_tip)
                            .clicked()
                            || start;
                    }
                    cancel = ui.button("Cancel").clicked();
                });
            },
        );
        let Artwork {
            enabled, missing, ..
        } = art;
        if enabled != self.profile.download_gift_images {
            self.profile.download_gift_images = enabled;
            self.save_profile();
            self.invalidate_visible_wishes();
        }
        for url in missing {
            self.request_gift_icon(url);
        }
        if refresh {
            self.request_gifts(true);
        }
        if cancel {
            open = false;
        }
        if let Some(id) = &editor.id
            && stop
            && let Some(r) = self.wish_session.rounds.remove(id)
        {
            self.archive_wish_round(id, r);
            self.refresh_wishes(id);
        }
        if save {
            let (w, h) =
                crate::source_render::wish_dimensions(editor.rows.len(), editor.horizontal);
            let (w, h) = (w as f32, h as f32);
            let id = editor.id.unwrap_or_else(|| next_unique_id("wishes"));
            let name = if editor.name.trim().is_empty() {
                "Viewer Wishes".into()
            } else {
                editor.name
            };
            if adding {
                let width = (w * 0.5).min((self.profile.width as f32 - 48.0).max(1.0));
                self.push_new_layer(ObsLayer {
                    id: id.clone(),
                    name,
                    kind: LayerKind::ViewerWishes,
                    wishes: editor.rows,
                    wishes_horizontal: editor.horizontal,
                    x: 24.0,
                    y: 48.0,
                    width,
                    height: width * h / w,
                    source_width: w,
                    source_height: h,
                    ratio_locked: true,
                    ..Default::default()
                });
            } else if let Some(layer) = self
                .active_scene_mut()
                .layers
                .iter_mut()
                .find(|l| l.id == id)
            {
                layer.name = name;
                layer.wishes = editor.rows;
                layer.wishes_horizontal = editor.horizontal;
                if !layer.locked && (layer.source_height != h || layer.source_width != w) {
                    layer.height = layer.width * h / w;
                }
                layer.source_width = w;
                layer.source_height = h;
            }
            if start {
                self.wish_session
                    .rounds
                    .insert(id.clone(), WishRound::default());
            }
            self.refresh_wishes(&id);
            self.mark_scene_dirty();
            open = false;
        } else if open {
            self.wish_editor = Some(editor);
        }
        if !open {
            self.show_add_source_modal = false;
            self.edit_source_layer_id = None;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_default_rows_report_clear_hint_and_disabled_hover_reason() {
        let rows: Vec<ViewerWish> = ["Finger Heart", "Paper Crane", "Corgi"]
            .map(|gift| ViewerWish {
                gift: gift.into(),
                ..Default::default()
            })
            .into();
        assert!(!valid_wishes(&rows));
        assert!(!has_filled_wish_actions(&rows));
        assert_eq!(
            wish_incomplete_hint(&rows),
            Some("Fill in each gift reward or click Select template")
        );
        assert_eq!(
            wish_disabled_hover_text(&rows, false, false),
            "Fill in each gift reward or click Select template first"
        );
        assert_eq!(
            wish_disabled_hover_text(&rows, true, true),
            "Fill in each gift reward or click Select template first"
        );

        let too_few = vec![ViewerWish {
            gift: "Rose".into(),
            action: "Dance".into(),
            ..Default::default()
        }];
        assert_eq!(
            wish_incomplete_hint(&too_few),
            Some("Add 2–6 gifts or click Select template")
        );

        let dup = vec![
            ViewerWish {
                gift: "Rose".into(),
                action: "Dance".into(),
                ..Default::default()
            },
            ViewerWish {
                gift: "5655".into(),
                action: "Sing".into(),
                ..Default::default()
            },
        ];
        assert_eq!(
            wish_incomplete_hint(&dup),
            Some("Choose different gifts for each row")
        );
    }

    #[test]
    fn quick_starter_and_all_templates_produce_valid_wishes_in_one_click() {
        for (i, _) in TEMPLATES.iter().enumerate() {
            let mut ed = WishEditor::default();
            ed.apply(i);
            assert!(
                valid_wishes(&ed.rows),
                "template #{i} should produce valid wishes"
            );
            assert!(has_filled_wish_actions(&ed.rows));
            assert_eq!(wish_incomplete_hint(&ed.rows), None);
        }

        // Fresh default rows -> one-click starter fills complete valid preset
        let mut ed = WishEditor {
            rows: ["Finger Heart", "Paper Crane", "Corgi"]
                .map(|gift| ViewerWish {
                    gift: gift.into(),
                    ..Default::default()
                })
                .into(),
            ..Default::default()
        };
        ed.apply_starter();
        assert!(valid_wishes(&ed.rows));
        assert_eq!(
            wish_disabled_hover_text(&ed.rows, false, true),
            "Go LIVE first, or click Add source"
        );

        // Partially filled custom gifts -> preserves user's custom action while filling blanks
        let mut partial = WishEditor {
            rows: vec![
                ViewerWish {
                    gift: "Rose".into(),
                    action: "Custom dance".into(),
                    ..Default::default()
                },
                ViewerWish {
                    gift: "Corgi".into(),
                    action: String::new(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        partial.apply_starter();
        assert!(valid_wishes(&partial.rows));
        assert_eq!(partial.rows[0].action, "Custom dance");
        assert!(!partial.rows[1].action.trim().is_empty());
    }
}
