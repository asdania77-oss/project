use super::*;

pub(crate) fn configure_studio_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_CHROME;
    visuals.window_fill = BG_DOCK;
    visuals.window_stroke = Stroke::new(1.0_f32, Color32::from_rgb(50, 60, 78));
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.window_shadow = egui::epaint::Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: Color32::from_black_alpha(150),
    };
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(140),
    };
    visuals.faint_bg_color = BG_SURFACE;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.override_text_color = Some(TEXT_PRIMARY);

    visuals.widgets.noninteractive.bg_fill = BG_DOCK;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_SECONDARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(5);

    visuals.widgets.inactive.bg_fill = BG_SURFACE;
    visuals.widgets.inactive.weak_bg_fill = BG_SURFACE;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_CONTROL);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(5);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(35, 43, 60);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(35, 43, 60);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(76, 94, 128));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(5);

    visuals.widgets.active.bg_fill = Color32::from_rgb(44, 55, 76);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(44, 55, 76);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, OBS_BLUE_ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(5);

    visuals.widgets.open.bg_fill = Color32::from_rgb(32, 40, 56);
    visuals.widgets.open.weak_bg_fill = Color32::from_rgb(32, 40, 56);
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, OBS_BLUE_ACCENT);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.open.corner_radius = CornerRadius::same(5);

    visuals.selection.bg_fill = OBS_BLUE_SELECTED;
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);

    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(6.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.interact_size.y = DOCK_BUTTON_H;
    style.spacing.window_margin = Margin::same(14);

    // Lock the UI and native Windows title bar to dark theme regardless of Windows Light/Dark
    // system settings, and populate both theme slots so popups/menus can never fall back to white.
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Dark));
    install_system_unicode_fallback_fonts(ctx);
}

fn install_system_unicode_fallback_fonts(ctx: &egui::Context) {
    #[cfg(target_os = "windows")]
    {
        use std::sync::Arc;
        let windir = std::env::var_os("WINDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
        let fonts_dir = windir.join("Fonts");
        let candidates: &[(&str, &[&str])] = &[
            ("sys_segoe_ui", &["segoeui.ttf"]),
            ("sys_segoe_sym", &["seguisym.ttf"]),
            ("sys_jp", &["YuGothR.ttc", "meiryo.ttc", "msgothic.ttc"]),
            ("sys_kr", &["malgun.ttf"]),
            ("sys_java", &["javatext.ttf"]),
        ];
        let mut defs = egui::FontDefinitions::default();
        let mut added = false;
        for (name, files) in candidates {
            for file in *files {
                let path = fonts_dir.join(file);
                if let Ok(bytes) = std::fs::read(&path)
                    && !bytes.is_empty()
                {
                    defs.font_data.insert(
                        (*name).to_string(),
                        Arc::new(egui::FontData::from_owned(bytes)),
                    );
                    defs.families
                        .entry(egui::FontFamily::Proportional)
                        .or_default()
                        .push((*name).to_string());
                    defs.families
                        .entry(egui::FontFamily::Monospace)
                        .or_default()
                        .push((*name).to_string());
                    added = true;
                    break;
                }
            }
        }
        if added {
            ctx.set_fonts(defs);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = ctx;
    }
}

/// User-resized studio popup sizes, seeded from the profile at startup
/// and written back when they change (see `take_modal_sizes_if_dirty`).
/// A process-wide store because `show_studio_modal` is a free function
/// called from inside `&mut self` closures everywhere.
fn modal_size_store()
-> &'static std::sync::Mutex<(std::collections::HashMap<String, [f32; 2]>, bool)> {
    static STORE: std::sync::OnceLock<
        std::sync::Mutex<(std::collections::HashMap<String, [f32; 2]>, bool)>,
    > = std::sync::OnceLock::new();
    STORE.get_or_init(|| std::sync::Mutex::new((std::collections::HashMap::new(), false)))
}

pub(in crate::app) fn seed_modal_sizes(sizes: std::collections::HashMap<String, [f32; 2]>) {
    if let Ok(mut store) = modal_size_store().lock() {
        store.0 = sizes;
        store.1 = false;
    }
}

/// Returns the full size map once after a popup was resized, so the app
/// can persist it into the profile.
pub(in crate::app) fn take_modal_sizes_if_dirty()
-> Option<std::collections::HashMap<String, [f32; 2]>> {
    let mut store = modal_size_store().lock().ok()?;
    if store.1 {
        store.1 = false;
        Some(store.0.clone())
    } else {
        None
    }
}

fn stored_modal_size(id: &str) -> Option<Vec2> {
    modal_size_store()
        .lock()
        .ok()?
        .0
        .get(id)
        .map(|[w, h]| Vec2::new(*w, *h))
}

fn record_modal_size(id: &str, size: Vec2) {
    if let Ok(mut store) = modal_size_store().lock() {
        let entry = store.0.entry(id.to_string()).or_insert([0.0, 0.0]);
        if (entry[0] - size.x).abs() > 1.0 || (entry[1] - size.y).abs() > 1.0 {
            *entry = [size.x, size.y];
            store.1 = true;
        }
    }
}

/// Renders a cohesive dark studio floating dialog with custom integrated header strip
/// (eliminating default egui gray title bars) and consistent padded body width.
/// Resizable by dragging any edge/corner; the size is remembered per
/// modal id (persisted in the profile). `width` is the default width.
pub(in crate::app) fn show_studio_modal(
    ctx: &egui::Context,
    id: &str,
    title: impl Into<String>,
    icon: Option<ObsIcon>,
    width: f32,
    open: &mut bool,
    add_contents: impl FnOnce(&mut egui::Ui, f32),
) {
    if !*open {
        return;
    }
    let title_str = title.into();
    let screen = ctx.screen_rect();
    let stored = stored_modal_size(id);
    let default_w = stored.map(|s| s.x).unwrap_or(width);
    let default_pos = Pos2::new(
        (screen.center().x - default_w * 0.5).max(16.0),
        (screen.center().y - 170.0).max(24.0),
    );
    let mut keep_open = *open;
    let min_w = (width * 0.72).clamp(300.0, 560.0);
    let mut window = egui::Window::new(&title_str)
        .id(Id::new(id))
        .title_bar(false)
        .collapsible(false)
        .resizable(true)
        .movable(true)
        .default_pos(default_pos)
        .min_size(Vec2::new(min_w, 190.0))
        .max_size(Vec2::new(
            (screen.width() - 24.0).max(min_w),
            (screen.height() - 24.0).max(220.0),
        ));
    window = match stored {
        Some(size) => window.default_size(size),
        None => window.default_width(width),
    };
    let prev_rect = ctx.memory(|m| m.area_rect(Id::new(id)));
    // Pointer pressed on the top/bottom edge = user is drag-resizing
    // vertically; engage scroll mode immediately so the popup can
    // shrink below its content height.
    let edge_drag = prev_rect.is_some_and(|rect| {
        ctx.input(|i| {
            i.pointer.primary_down()
                && i.pointer.latest_pos().is_some_and(|pos| {
                    pos.x >= rect.left() - 8.0
                        && pos.x <= rect.right() + 8.0
                        && ((pos.y - rect.top()).abs() <= 8.0
                            || (pos.y - rect.bottom()).abs() <= 8.0)
                })
        })
    });
    let response = window
        .frame(
            egui::Frame::NONE
                .fill(BG_DOCK)
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(50, 60, 78)))
                .corner_radius(CornerRadius::same(8))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 12],
                    blur: 28,
                    spread: 0,
                    color: Color32::from_black_alpha(155),
                }),
        )
        .show(ctx, |ui| {
            // Content width follows the stored/default width, not the
            // live available width: the scrollbar would otherwise feed
            // back into the window width every frame. While the user
            // drags, the stored size updates each frame, so the
            // content follows the drag with one frame of lag.
            let width = default_w.max(min_w);
            ui.set_width(width);
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);

            // Integrated studio header bar
            egui::Frame::NONE
                .fill(Color32::from_rgb(24, 30, 42))
                .corner_radius(CornerRadius {
                    nw: 8,
                    ne: 8,
                    sw: 0,
                    se: 0,
                })
                .inner_margin(Margin::symmetric(14, 9))
                .show(ui, |ui| {
                    ui.set_width((width - 28.0).max(160.0));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 7.0;
                        if let Some(ic) = icon {
                            let (ic_r, _) =
                                ui.allocate_exact_size(Vec2::splat(19.0), Sense::hover());
                            paint_icon(ui.painter(), ic_r, ic, TEXT_PRIMARY);
                        }
                        ui.label(
                            RichText::new(&title_str)
                                .color(TEXT_PRIMARY)
                                .strong()
                                .size(13.5),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_button(
                                ui,
                                ObsIcon::Close,
                                26.0,
                                ICON_IDLE,
                                Color32::from_rgb(44, 52, 68),
                                "Close",
                            )
                            .clicked()
                            {
                                keep_open = false;
                            }
                        });
                    });
                });

            // Crisp 1px header hairline
            let line_y = ui.cursor().min.y;
            ui.painter().line_segment(
                [
                    Pos2::new(ui.max_rect().min.x, line_y),
                    Pos2::new(ui.max_rect().max.x, line_y),
                ],
                Stroke::new(1.0_f32, BORDER_SUBTLE),
            );

            // Padded modal body. A ScrollArea breaks egui's window
            // auto-fit (height freezes at the initial size), so the
            // body only scrolls once the user has resized the popup
            // or the content is taller than the screen; otherwise it
            // auto-fits exactly like before.
            let body_max_h = (screen.height() - 140.0).max(160.0);
            let content_h_id = Id::new(("studio_modal_content_h", id));
            let prev_content_h: f32 = ui.ctx().data(|d| d.get_temp(content_h_id)).unwrap_or(0.0);
            let scroll_mode = stored.is_some() || edge_drag || prev_content_h > body_max_h;
            let inner_w = (width - 32.0).max(180.0);
            let mut add_contents = Some(add_contents);
            let mut body = |ui: &mut egui::Ui| {
                let resp = egui::Frame::NONE
                    .inner_margin(Margin::symmetric(16, 14))
                    .show(ui, |ui| {
                        ui.set_width(inner_w);
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        if let Some(add_contents) = add_contents.take() {
                            add_contents(ui, inner_w);
                        }
                    });
                resp.response.rect.height()
            };
            let content_h = if scroll_mode {
                let out = egui::ScrollArea::vertical()
                    .id_salt(("studio_modal_scroll", id))
                    .max_height(body_max_h)
                    .auto_shrink([false, true])
                    .show(ui, &mut body);
                out.content_size.y
            } else {
                body(ui)
            };
            ui.ctx()
                .data_mut(|d| d.insert_temp(content_h_id, content_h));
        });
    // Persist only genuine user drag-resizes: recording the auto-sized
    // content height would freeze every popup at whatever height its
    // content happened to have first.
    if let Some(response) = response
        && let Some(prev) = prev_rect
        && ctx.input(|i| i.pointer.primary_down())
        && (response.response.rect.size() - prev.size()).length() > 1.0
    {
        // The rect includes the scrollbar in scroll mode; store the
        // content width so reopening does not grow the popup.
        let mut size = response.response.rect.size();
        if stored.is_some() {
            size.x = (size.x - 18.0).max(min_w);
        }
        record_modal_size(id, size);
    }

    *open = keep_open;
}

pub(in crate::app) fn modal_footer_sep(ui: &mut egui::Ui, width: f32) {
    ui.add_space(6.0);
    let y = ui.cursor().min.y;
    let x0 = ui.cursor().min.x;
    ui.painter().line_segment(
        [Pos2::new(x0, y), Pos2::new(x0 + width, y)],
        Stroke::new(1.0_f32, BORDER_SUBTLE),
    );
    ui.add_space(10.0);
}

pub(in crate::app) fn modal_primary_button(
    ui: &mut egui::Ui,
    label: &str,
    enabled: bool,
) -> egui::Response {
    let fill = if enabled {
        OBS_BLUE_SELECTED
    } else {
        Color32::from_rgb(36, 44, 62)
    };
    let fg = if enabled { Color32::WHITE } else { TEXT_MUTED };
    ui.add_enabled_ui(enabled, |ui| {
        ui.add_sized(
            [82.0, 28.0],
            egui::Button::new(RichText::new(label).color(fg).strong().size(12.0))
                .fill(fill)
                .stroke(Stroke::new(
                    1.0_f32,
                    if enabled {
                        OBS_BLUE_ACCENT
                    } else {
                        BORDER_SUBTLE
                    },
                ))
                .corner_radius(CornerRadius::same(5)),
        )
    })
    .inner
}

pub(in crate::app) fn modal_secondary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add_sized(
        [76.0, 28.0],
        egui::Button::new(RichText::new(label).color(TEXT_PRIMARY).size(12.0))
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_CONTROL))
            .corner_radius(CornerRadius::same(5)),
    )
}

pub(in crate::app) fn paint_status_pill(
    ui: &mut egui::Ui,
    dot_color: Color32,
    bg_color: Color32,
    border_color: Color32,
    text_color: Color32,
    label: &str,
) -> egui::Response {
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_string(), FontId::proportional(11.5), text_color);
    let width = galley.size().x + 24.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::hover());
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(11),
        bg_color,
        Stroke::new(1.0_f32, border_color),
        StrokeKind::Inside,
    );
    painter.circle_filled(
        Pos2::new(rect.min.x + 10.0, rect.center().y),
        3.0,
        dot_color,
    );
    painter.galley(
        Pos2::new(rect.min.x + 17.0, rect.center().y - galley.size().y * 0.5),
        galley,
        text_color,
    );
    resp
}

pub(in crate::app) fn paint_count_pill(ui: &mut egui::Ui, count: usize) {
    let text = count.to_string();
    let galley = ui
        .painter()
        .layout_no_wrap(text, FontId::proportional(11.0), TEXT_SECONDARY);
    let width = (galley.size().x + 12.0).max(22.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 18.0), Sense::hover());
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(9),
        Color32::from_rgb(27, 33, 44),
        Stroke::new(1.0_f32, BORDER_DOCK),
        StrokeKind::Inside,
    );
    painter.galley(
        Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        TEXT_SECONDARY,
    );
}

pub(in crate::app) fn paint_telemetry_pill(ui: &mut egui::Ui, text: &str, text_col: Color32) {
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_string(), FontId::proportional(11.5), text_col);
    let width = galley.size().x + 14.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 20.0), Sense::hover());
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(4),
        BG_DOCK,
        Stroke::new(1.0_f32, BORDER_DOCK),
        StrokeKind::Inside,
    );
    painter.galley(
        Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        text_col,
    );
}

pub(in crate::app) fn text_input_focused(ctx: &egui::Context) -> bool {
    ctx.memory(|m| m.focused())
        .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some())
}

pub(in crate::app) fn dock_button(ui: &mut egui::Ui, enabled: bool, label: &str) -> egui::Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label).size(12.0)).min_size(Vec2::new(0.0, DOCK_BUTTON_H)),
    )
}

/// Draws a ring around the widget that holds keyboard focus (Tab navigation).
pub(in crate::app) fn paint_keyboard_focus_ring(ctx: &egui::Context) {
    let Some(id) = ctx.memory(|m| m.focused()) else {
        return;
    };
    if egui::TextEdit::load_state(ctx, id).is_some() {
        return;
    }
    let Some(resp) = ctx.read_response(id) else {
        return;
    };
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        Id::new("keyboard_focus_ring"),
    ));
    painter.rect_stroke(
        resp.rect.expand(1.5),
        CornerRadius::same(5),
        Stroke::new(1.5_f32, TEXT_PRIMARY),
        StrokeKind::Outside,
    );
}

pub(in crate::app) fn layer_menu_items(
    ui: &mut egui::Ui,
    scene_layers: &[ObsLayer],
    pos: usize,
    has_filter_clipboard: bool,
    hotkeys: &HotkeyMap,
    plugin_items: &[studio_core::extensions::PluginMenuItem],
) -> Option<LayerAction> {
    use LayerAction::*;
    let layer = &scene_layers[pos];
    let can_move_up = can_move_layer_up(scene_layers, pos);
    let can_move_down = can_move_layer_down(scene_layers, pos);
    ui.set_min_width(213.0);
    ui.spacing_mut().item_spacing.y = 1.0;
    ui.spacing_mut().interact_size.y = 25.0;
    let visual = layer.kind.is_visual_renderable();
    let mut picked = None;
    let mut item = |ui: &mut egui::Ui, label: &str, action: LayerAction, enabled: bool| {
        let binding = match &action {
            Duplicate => hotkeys.get(HotkeyAction::DuplicateSource),
            ToggleVisible => hotkeys.get(HotkeyAction::ToggleSourceVisible),
            ToggleLock => hotkeys.get(HotkeyAction::ToggleSourceLock),
            Remove => hotkeys.get(HotkeyAction::RemoveSource),
            Fill => hotkeys.get(HotkeyAction::FillSource),
            _ => None,
        };
        if menu_command(ui, label, enabled && action.enabled_for(layer), binding) {
            picked = Some(action);
        }
    };
    // Menu klik kanan deklarasi plugin (manifest context_menu) di
    // paling atas: Pengaturan, Tes, Hapus, dll sesuai plugin-nya.
    // Item plugin bisa berubah lewat update plugin saja.
    if !plugin_items.is_empty() {
        ui.label(
            RichText::new("Plugin DWDA")
                .size(10.5)
                .strong()
                .color(TEXT_MUTED),
        );
        for menu_item in plugin_items {
            item(
                ui,
                &menu_item.label,
                PluginMenu(menu_item.action.clone()),
                true,
            );
        }
        ui.separator();
    }
    if !plugin_items.iter().any(|i| i.action == "properties") {
        item(ui, "⚙ Pengaturan (Properties)...", Properties, true);
    }
    item(ui, "Filters...", Filters, visual);
    item(
        ui,
        "Copy Filters",
        CopyFilters,
        visual && !layer.filters.is_empty(),
    );
    item(
        ui,
        "Paste Filters",
        PasteFilters,
        visual && has_filter_clipboard,
    );
    ui.separator();
    ui.add_enabled_ui(visual, |ui| {
        ui.menu_button("Transform", |ui| {
            ui.set_min_width(190.0);
            for ((_, label), action) in TRANSFORM_BAR_BUTTONS.into_iter().zip(TRANSFORM_BAR_ACTIONS)
            {
                item(ui, label, action, true);
            }
            ui.separator();
            item(ui, "Reset Crop", ResetCrop, true);
        });
    });
    ui.menu_button("Order", |ui| {
        ui.set_min_width(140.0);
        item(ui, "Naik (ke Atas)", MoveUp, can_move_up);
        item(ui, "Turun (ke Bawah)", MoveDown, can_move_down);
    });
    ui.menu_button("Group", |ui| {
        ui.set_min_width(205.0);
        if layer.kind == LayerKind::Group {
            let candidates: Vec<(usize, String)> = scene_layers
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, s)| {
                    s.kind != LayerKind::Group && s.group_id.as_deref() != Some(layer.id.as_str())
                })
                .map(|(si, s)| (si, format!("Add {}", layer_display_name(&s.name))))
                .collect();
            if candidates.is_empty() {
                ui.label(
                    RichText::new("All sources are in this group")
                        .color(TEXT_MUTED)
                        .size(11.5),
                );
            } else {
                for (si, lbl) in candidates {
                    item(ui, &lbl, PullIntoThisGroup(si), true);
                }
            }
            ui.separator();
            item(ui, "Ungroup", Ungroup, true);
        } else {
            item(ui, "Group Into New Group", GroupIntoNewGroup, true);
            let groups: Vec<(usize, &ObsLayer)> = scene_layers
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, g)| g.kind == LayerKind::Group)
                .collect();
            if !groups.is_empty() {
                ui.separator();
                for (gi, g) in groups {
                    let is_current = layer.group_id.as_deref() == Some(g.id.as_str());
                    let lbl = if is_current {
                        format!("✓ {}", layer_display_name(&g.name))
                    } else {
                        format!("Move to {}", layer_display_name(&g.name))
                    };
                    item(ui, &lbl, AssignToGroup(Some(gi)), !is_current);
                }
            }
            if layer.group_id.is_some() {
                ui.separator();
                item(ui, "Remove from Group", AssignToGroup(None), true);
            }
        }
    });
    ui.separator();
    item(ui, "Duplikat", Duplicate, true);
    item(
        ui,
        if layer.visible {
            "Sembunyikan"
        } else {
            "Tampilkan"
        },
        ToggleVisible,
        true,
    );
    item(
        ui,
        if layer.locked {
            "Buka Kunci Posisi"
        } else {
            "Kunci Posisi"
        },
        ToggleLock,
        true,
    );
    item(
        ui,
        if layer.ratio_locked {
            "Unlock Aspect Ratio"
        } else {
            "Lock Aspect Ratio"
        },
        ToggleRatioLock,
        visual,
    );
    ui.separator();
    item(ui, "🗑 Hapus", Remove, true);
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configure_studio_theme_stays_dark_under_windows_light_mode() {
        let ctx = egui::Context::default();
        configure_studio_theme(&ctx);

        let input = egui::RawInput {
            system_theme: Some(egui::Theme::Light),
            ..Default::default()
        };
        ctx.begin_pass(input);
        let active_theme = ctx.theme();
        let active_style = ctx.style();
        let light_slot_style = ctx.style_of(egui::Theme::Light);
        let _ = ctx.end_pass();

        assert_eq!(active_theme, egui::Theme::Dark);
        assert!(active_style.visuals.dark_mode);
        assert_eq!(active_style.visuals.window_fill, BG_DOCK);
        assert!(light_slot_style.visuals.dark_mode);
        assert_eq!(light_slot_style.visuals.window_fill, BG_DOCK);
    }
}
