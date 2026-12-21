//! Shared screen controls. Screen code owns all application actions.
use super::*;

pub(super) const SP_1: f32 = 4.;
pub(super) const SP_2: f32 = 8.;
pub(super) const SP_3: f32 = 12.;
pub(super) const SP_4: f32 = 16.;
pub(super) const SP_5: f32 = 24.;
pub(super) const TS_TITLE: f32 = 15.;
pub(super) const TS_SECTION: f32 = 12.5;
pub(super) const TS_LABEL: f32 = 12.;
pub(super) const TS_HINT: f32 = 11.;
pub(super) const TS_CODE: f32 = 12.;
pub(super) const FOOTER_H: f32 = 48.;
pub(super) const HEADER_H: f32 = 40.;
pub(super) const FIELD_W: f32 = 64.;
pub(super) const LABEL_W: f32 = 72.;
pub(super) const R_CONTROL: u8 = 5;
const R_CARD: u8 = 6;
const R_CHIP: u8 = 12;
const FOOTER_BUTTON_H: f32 = 28.;
const INLINE_H: f32 = 22.;
const CHIP_H: f32 = 24.;

pub(super) fn body_style(ui: &mut egui::Ui) {
    let s = ui.spacing_mut();
    s.item_spacing = Vec2::splat(SP_2);
    s.interact_size.y = SP_5;
    let v = ui.visuals_mut();
    v.extreme_bg_color = BG_INPUT;
    for state in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
    ] {
        state.corner_radius = CornerRadius::same(R_CONTROL);
    }
}
pub(super) fn section_header(ui: &mut egui::Ui, title: &'static str) {
    ui.label(
        RichText::new(title)
            .strong()
            .size(TS_SECTION)
            .color(TEXT_PRIMARY),
    );
    let y = ui.cursor().top() - SP_1;
    ui.painter()
        .hline(ui.max_rect().x_range(), y, Stroke::new(1., BORDER_SUBTLE));
}
pub(super) fn group_card<R>(
    ui: &mut egui::Ui,
    body: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    egui::Frame::new()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1., BORDER_SUBTLE))
        .corner_radius(R_CARD)
        .inner_margin(Margin::same(SP_3 as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui)
        })
}
pub(super) fn hint(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Label::new(RichText::new(text).size(TS_HINT).color(TEXT_MUTED)).truncate())
}
pub(super) fn field_label(ui: &mut egui::Ui, label: &'static str, w: f32) {
    ui.allocate_ui_with_layout(
        Vec2::new(w, DOCK_BUTTON_H),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.label(RichText::new(label).size(TS_LABEL).color(TEXT_SECONDARY));
        },
    );
}
pub(super) fn form_row<R>(
    ui: &mut egui::Ui,
    label: &'static str,
    control: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    ui.horizontal(|ui| {
        field_label(ui, label, LABEL_W);
        control(ui)
    })
    .inner
}
pub(super) fn numeric(ui: &mut egui::Ui, drag: egui::DragValue<'_>) -> egui::Response {
    ui.add_sized([FIELD_W, DOCK_BUTTON_H], drag)
}
pub(super) fn num_field(
    ui: &mut egui::Ui,
    v: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &'static str,
) -> egui::Response {
    numeric(
        ui,
        egui::DragValue::new(v)
            .range(range)
            .speed(0.5)
            .suffix(suffix),
    )
}
pub(super) fn column_width(width: f32) -> Option<f32> {
    (width >= 760.).then_some((width - 2. * SP_4 - SP_4) * 0.5)
}
fn row_count(left: usize, limit: usize) -> usize {
    let max = limit.max(1);
    if left == max + 1 && max >= 3 {
        max - 1
    } else {
        left.min(max)
    }
}
pub(super) fn chip(
    ui: &mut egui::Ui,
    label: &'static str,
    selected: bool,
    width: f32,
) -> egui::Response {
    ui.add_sized(
        [width.max(SP_5), CHIP_H],
        egui::Button::new(RichText::new(label).size(TS_HINT).color(TEXT_PRIMARY))
            .truncate()
            .corner_radius(R_CHIP)
            .fill(if selected {
                OBS_BLUE_SELECTED
            } else {
                BG_INPUT
            })
            .stroke(Stroke::new(
                1.,
                if selected {
                    OBS_BLUE_ACCENT
                } else {
                    BORDER_CONTROL
                },
            )),
    )
    .on_hover_text(label)
}
pub(super) fn chip_grid<T: Copy>(
    ui: &mut egui::Ui,
    items: &[T],
    per_row: usize,
    describe: impl Fn(T) -> (&'static str, bool),
) -> Option<T> {
    let limit = per_row.max(1).min(items.len().max(1));
    let width = ((ui.available_width() + SP_2) / limit as f32 - SP_2).floor();
    let mut remaining = items;
    let mut clicked = None;
    while !remaining.is_empty() {
        let (row, rest) = remaining.split_at(row_count(remaining.len(), limit));
        ui.horizontal(|ui| {
            for &item in row {
                let (label, selected) = describe(item);
                if chip(ui, label, selected, width).clicked() {
                    clicked = Some(item);
                }
            }
        });
        remaining = rest;
    }
    clicked
}
pub(super) fn button_primary(ui: &mut egui::Ui, label: &'static str) -> egui::Response {
    ui.add(
        egui::Button::new(
            RichText::new(label)
                .size(TS_LABEL)
                .strong()
                .color(TEXT_PRIMARY),
        )
        .min_size(Vec2::new(84., FOOTER_BUTTON_H))
        .corner_radius(R_CONTROL)
        .fill(OBS_BLUE_SELECTED)
        .stroke(Stroke::new(1., OBS_BLUE_ACCENT)),
    )
}
pub(super) fn button_secondary(ui: &mut egui::Ui, label: &'static str) -> egui::Response {
    ui.add_sized(
        [76., FOOTER_BUTTON_H],
        egui::Button::new(RichText::new(label).size(TS_LABEL).color(TEXT_PRIMARY))
            .corner_radius(R_CONTROL)
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1., BORDER_CONTROL)),
    )
}
pub(super) fn button_ghost(ui: &mut egui::Ui, label: &'static str) -> egui::Response {
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.weak_bg_fill = Color32::TRANSPARENT;
        w.inactive.bg_stroke = Stroke::NONE;
        w.hovered.weak_bg_fill = BG_ROW_HOVER;
        ui.add(
            egui::Button::new(RichText::new(label).size(TS_LABEL).color(TEXT_SECONDARY))
                .min_size(Vec2::new(SP_5, SP_5))
                .corner_radius(R_CONTROL),
        )
    })
    .inner
}
pub(super) fn button_small(ui: &mut egui::Ui, label: &'static str) -> egui::Response {
    // The row reserves a 24-point target for the compact visual.
    ui.add(
        egui::Button::new(RichText::new(label).size(TS_HINT).color(TEXT_PRIMARY))
            .min_size(Vec2::new(SP_5, INLINE_H))
            .corner_radius(R_CONTROL)
            .fill(BG_INPUT)
            .stroke(Stroke::new(1., BORDER_CONTROL)),
    )
}
pub(super) fn confirm_reset(ui: &mut egui::Ui, label: &'static str, tip: &'static str) -> bool {
    let r = button_ghost(ui, label).on_hover_text(tip);
    let id = r.id.with("confirm");
    if r.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
    }
    let mut yes = false;
    egui::popup_above_or_below_widget(
        ui,
        id,
        &r,
        egui::AboveOrBelow::Above,
        egui::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_width(220.);
            ui.label(RichText::new(tip).size(TS_LABEL).color(TEXT_PRIMARY));
            ui.horizontal(|ui| {
                yes = button_small(ui, "Confirm").clicked();
                if button_small(ui, "Cancel").clicked() || yes {
                    ui.memory_mut(|m| m.close_popup());
                }
            });
        },
    );
    yes
}
#[derive(Default)]
pub(super) struct Footer {
    pub reset: bool,
    pub cancel: bool,
    pub done: bool,
}
pub(super) fn dialog_footer(
    ui: &mut egui::Ui,
    left: Option<(&'static str, &'static str)>,
    secondary: &'static str,
    primary: &'static str,
) -> Footer {
    let y = ui.cursor().top();
    ui.painter()
        .hline(ui.max_rect().x_range(), y, Stroke::new(1., BORDER_SUBTLE));
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), FOOTER_H),
        Layout::left_to_right(Align::Center),
        |ui| {
            let reset = left.is_some_and(|(label, tip)| confirm_reset(ui, label, tip));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let done = button_primary(ui, primary).clicked();
                let cancel = button_secondary(ui, secondary).clicked();
                Footer {
                    reset,
                    cancel,
                    done,
                }
            })
            .inner
        },
    )
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn balanced_rows() {
        for n in 2..32 {
            let mut left = n;
            while left > 0 {
                let next = row_count(left, 4);
                assert!((2..=4).contains(&next));
                left -= next;
            }
        }
        assert_eq!((row_count(7, 4), row_count(3, 4)), (4, 3));
        assert_eq!(row_count(5, 4), 3);
    }
    #[test]
    fn breakpoint_reserves_outer_padding_and_column_gap() {
        assert_eq!(column_width(640.), None);
        assert_eq!(column_width(760.), Some(356.));
        assert_eq!(column_width(900.), Some(426.));
    }
}
