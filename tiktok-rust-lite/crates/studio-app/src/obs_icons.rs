use crate::obs_model::LayerKind;
use eframe::egui::{
    self, Align2, Color32, ColorImage, CornerRadius, FontId, Id, Pos2, Rect, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Vec2,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ObsIcon {
    Plus,
    Trash,
    Gear,
    CloudDownload,
    Up,
    Down,
    ChevronRight,
    DotsVertical,
    EyeOpen,
    EyeClosed,
    LockClosed,
    LockOpen,
    SpeakerOn,
    SpeakerMuted,
    Filters,
    Monitor,
    Window,
    Game,
    Camera,
    Phone,
    Browser,
    AlertBox,
    Image,
    Slideshow,
    Media,
    Color,
    Text,
    Scene,
    Group,
    Mic,
    AppAudio,
    Close,
    Refresh,
}

impl ObsIcon {
    #[cfg(test)]
    pub const ALL: [ObsIcon; 33] = [
        Self::Plus,
        Self::Trash,
        Self::Gear,
        Self::CloudDownload,
        Self::Up,
        Self::Down,
        Self::ChevronRight,
        Self::DotsVertical,
        Self::EyeOpen,
        Self::EyeClosed,
        Self::LockClosed,
        Self::LockOpen,
        Self::SpeakerOn,
        Self::SpeakerMuted,
        Self::Filters,
        Self::Monitor,
        Self::Window,
        Self::Game,
        Self::Camera,
        Self::Phone,
        Self::Browser,
        Self::AlertBox,
        Self::Image,
        Self::Slideshow,
        Self::Media,
        Self::Color,
        Self::Text,
        Self::Scene,
        Self::Group,
        Self::Mic,
        Self::AppAudio,
        Self::Close,
        Self::Refresh,
    ];

    pub fn for_layer(kind: LayerKind) -> Self {
        match kind {
            LayerKind::Monitor => Self::Monitor,
            LayerKind::Window => Self::Window,
            LayerKind::Game => Self::Game,
            LayerKind::Camera => Self::Camera,
            LayerKind::MobileCast => Self::Phone,
            LayerKind::Browser => Self::Browser,
            LayerKind::AlertBox | LayerKind::ViewerWishes => Self::AlertBox,
            LayerKind::Image => Self::Image,
            LayerKind::ImageSlideshow => Self::Slideshow,
            LayerKind::Media => Self::Media,
            LayerKind::Color => Self::Color,
            LayerKind::Text => Self::Text,
            LayerKind::NestedScene => Self::Scene,
            LayerKind::Group => Self::Group,
        }
    }
}

/// High-contrast idle icon color on dark OBS dock chrome.
pub const ICON_IDLE: Color32 = Color32::from_rgb(206, 215, 228);

#[derive(Clone, Default)]
struct HdIconCache {
    textures: Arc<Mutex<HashMap<(ObsIcon, u32), TextureHandle>>>,
}

#[derive(Clone, Copy)]
struct Pt(f32, f32);

impl Pt {
    #[inline]
    fn sub(self, o: Self) -> Self {
        Self(self.0 - o.0, self.1 - o.1)
    }
    #[inline]
    fn dot(self, o: Self) -> f32 {
        self.0 * o.0 + self.1 * o.1
    }
    #[inline]
    fn len(self) -> f32 {
        (self.0 * self.0 + self.1 * self.1).sqrt()
    }
}

/// Result of evaluating an icon SDF at one subpixel sample:
/// `fg` is primary solid/stroke signed distance (<= 0 inside),
/// `fill` is optional translucent inner glass tint signed distance (<= 0 inside).
#[derive(Clone, Copy)]
struct IconSample {
    fg: f32,
    fill: f32,
}

impl IconSample {
    #[inline]
    fn fg_only(fg: f32) -> Self {
        Self { fg, fill: 1e6 }
    }
    #[inline]
    fn with_fill(fg: f32, fill: f32) -> Self {
        Self { fg, fill }
    }
}

#[inline]
fn sd_circle(p: Pt, c: Pt, r: f32) -> f32 {
    p.sub(c).len() - r
}

#[inline]
fn sd_round_box(p: Pt, c: Pt, b: Pt, r: f32) -> f32 {
    let qx = (p.0 - c.0).abs() - (b.0 - r);
    let qy = (p.1 - c.1).abs() - (b.1 - r);
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

#[inline]
fn sd_box_stroke(p: Pt, c: Pt, b: Pt, r: f32, half_thick: f32) -> f32 {
    sd_round_box(p, c, b, r).abs() - half_thick
}

#[inline]
fn sd_segment(p: Pt, a: Pt, b: Pt, r: f32) -> f32 {
    let pa = p.sub(a);
    let ba = b.sub(a);
    let denom = ba.dot(ba);
    let h = if denom > 1e-8 {
        (pa.dot(ba) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    Pt(pa.0 - ba.0 * h, pa.1 - ba.1 * h).len() - r
}

/// Exact distance to a circular arc centered at `c` with radius `radius`,
/// spanning angles `[start_ang, end_ang]` (radians, 0 = +x, +PI/2 = +y, end > start),
/// stroked with round caps of half-thickness `half_thick`.
#[inline]
fn sd_arc(p: Pt, c: Pt, radius: f32, start_ang: f32, end_ang: f32, half_thick: f32) -> f32 {
    let mid = 0.5 * (start_ang + end_ang);
    let half_span = 0.5 * (end_ang - start_ang).abs();
    let dx = p.0 - c.0;
    let dy = p.1 - c.1;
    // Rotate into arc's local symmetry frame where +x is the arc bisector
    let cm = mid.cos();
    let sm = mid.sin();
    let lx = dx * cm + dy * sm;
    let ly = (-dx * sm + dy * cm).abs();
    let sc_x = half_span.cos();
    let sc_y = half_span.sin();
    let d = if ly * sc_x > lx * sc_y {
        let ex = lx - radius * sc_x;
        let ey = ly - radius * sc_y;
        (ex * ex + ey * ey).sqrt()
    } else {
        ((lx * lx + ly * ly).sqrt() - radius).abs()
    };
    d - half_thick
}

/// Exact signed distance to a triangle (order-independent winding).
#[inline]
fn sd_triangle(p: Pt, p0: Pt, p1: Pt, p2: Pt) -> f32 {
    let e0 = p1.sub(p0);
    let e1 = p2.sub(p1);
    let e2 = p0.sub(p2);
    let v0 = p.sub(p0);
    let v1 = p.sub(p1);
    let v2 = p.sub(p2);

    let pq0 = Pt(
        v0.0 - e0.0 * (v0.dot(e0) / e0.dot(e0).max(1e-8)).clamp(0.0, 1.0),
        v0.1 - e0.1 * (v0.dot(e0) / e0.dot(e0).max(1e-8)).clamp(0.0, 1.0),
    );
    let pq1 = Pt(
        v1.0 - e1.0 * (v1.dot(e1) / e1.dot(e1).max(1e-8)).clamp(0.0, 1.0),
        v1.1 - e1.1 * (v1.dot(e1) / e1.dot(e1).max(1e-8)).clamp(0.0, 1.0),
    );
    let pq2 = Pt(
        v2.0 - e2.0 * (v2.dot(e2) / e2.dot(e2).max(1e-8)).clamp(0.0, 1.0),
        v2.1 - e2.1 * (v2.dot(e2) / e2.dot(e2).max(1e-8)).clamp(0.0, 1.0),
    );

    let s = (e0.0 * e2.1 - e0.1 * e2.0).signum();
    let d0 = (pq0.dot(pq0), s * (v0.0 * e0.1 - v0.1 * e0.0));
    let d1 = (pq1.dot(pq1), s * (v1.0 * e1.1 - v1.1 * e1.0));
    let d2 = (pq2.dot(pq2), s * (v2.0 * e2.1 - v2.1 * e2.0));

    let min_dist2 = d0.0.min(d1.0).min(d2.0);
    let min_side = d0.1.min(d1.1).min(d2.1);
    -min_dist2.sqrt() * min_side.signum()
}

/// Exact signed distance to a symmetric horizontal trapezoid centered at `cx`,
/// top half-width `r_top` at `y_top`, bottom half-width `r_bot` at `y_bot`.
#[inline]
fn sd_trapezoid(p: Pt, cx: f32, y_top: f32, y_bot: f32, r_top: f32, r_bot: f32) -> f32 {
    let cy = 0.5 * (y_top + y_bot);
    let he = 0.5 * (y_bot - y_top);
    let px = (p.0 - cx).abs();
    let py = p.1 - cy;

    let k1 = Pt(r_bot, he);
    let k2 = Pt(r_bot - r_top, 2.0 * he);
    let ca_x = px - px.min(if py < 0.0 { r_top } else { r_bot });
    let ca_y = py.abs() - he;

    let t = (((k1.0 - px) * k2.0 + (k1.1 - py) * k2.1) / k2.dot(k2).max(1e-8)).clamp(0.0, 1.0);
    let cb_x = px - k1.0 + k2.0 * t;
    let cb_y = py - k1.1 + k2.1 * t;

    let s = if cb_x < 0.0 && ca_y < 0.0 { -1.0 } else { 1.0 };
    s * (ca_x * ca_x + ca_y * ca_y)
        .min(cb_x * cb_x + cb_y * cb_y)
        .sqrt()
}

#[inline]
fn op_smooth_union(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

#[inline]
fn op_sub(shape: f32, cutout: f32) -> f32 {
    shape.max(-cutout)
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn eval_icon_sdf(icon: ObsIcon, x: f32, y: f32) -> IconSample {
    let p = Pt(x, y);
    match icon {
        ObsIcon::Plus => {
            let h = sd_segment(p, Pt(-0.66, 0.0), Pt(0.66, 0.0), 0.125);
            let v = sd_segment(p, Pt(0.0, -0.66), Pt(0.0, 0.66), 0.125);
            IconSample::fg_only(h.min(v))
        }
        ObsIcon::Close => {
            let a = sd_segment(p, Pt(-0.56, -0.56), Pt(0.56, 0.56), 0.125);
            let b = sd_segment(p, Pt(0.56, -0.56), Pt(-0.56, 0.56), 0.125);
            IconSample::fg_only(a.min(b))
        }
        ObsIcon::Up => {
            let l = sd_segment(p, Pt(-0.60, 0.28), Pt(0.0, -0.34), 0.125);
            let r = sd_segment(p, Pt(0.0, -0.34), Pt(0.60, 0.28), 0.125);
            IconSample::fg_only(l.min(r))
        }
        ObsIcon::Down => {
            let l = sd_segment(p, Pt(-0.60, -0.28), Pt(0.0, 0.34), 0.125);
            let r = sd_segment(p, Pt(0.0, 0.34), Pt(0.60, -0.28), 0.125);
            IconSample::fg_only(l.min(r))
        }
        ObsIcon::ChevronRight => {
            let t = sd_segment(p, Pt(-0.26, -0.56), Pt(0.34, 0.0), 0.125);
            let b = sd_segment(p, Pt(0.34, 0.0), Pt(-0.26, 0.56), 0.125);
            IconSample::fg_only(t.min(b))
        }
        ObsIcon::DotsVertical => {
            let d1 = sd_circle(p, Pt(0.0, -0.60), 0.205);
            let d2 = sd_circle(p, Pt(0.0, 0.0), 0.205);
            let d3 = sd_circle(p, Pt(0.0, 0.60), 0.205);
            IconSample::fg_only(d1.min(d2).min(d3))
        }
        ObsIcon::Gear => {
            // Sculpted 8-tooth studio cogwheel with smooth root fillets & crisp center bore
            let mut body = sd_circle(p, Pt(0.0, 0.0), 0.56);
            for i in 0..8 {
                let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
                let ca = ang.cos();
                let sa = ang.sin();
                // Rotate p into tooth frame where tooth points along +x
                let tx = x * ca + y * sa;
                let ty = -x * sa + y * ca;
                let tooth = sd_round_box(Pt(tx, ty), Pt(0.68, 0.0), Pt(0.18, 0.135), 0.065);
                body = op_smooth_union(body, tooth, 0.05);
            }
            let bore = sd_circle(p, Pt(0.0, 0.0), 0.27);
            IconSample::fg_only(op_sub(body, bore))
        }
        ObsIcon::Trash => {
            // Handle + wide lid bar + solid rounded tapered bin with 2 punched vertical flutes
            let handle = sd_box_stroke(p, Pt(0.0, -0.66), Pt(0.24, 0.14), 0.07, 0.075);
            let handle_clip = handle.max(y + 0.54);
            let lid = sd_segment(p, Pt(-0.72, -0.52), Pt(0.72, -0.52), 0.09);
            let bin = sd_trapezoid(p, 0.0, -0.26, 0.72, 0.52, 0.41) - 0.09;
            let flute_l = sd_segment(p, Pt(-0.18, -0.06), Pt(-0.15, 0.52), 0.068);
            let flute_r = sd_segment(p, Pt(0.18, -0.06), Pt(0.15, 0.52), 0.068);
            let bin_cut = op_sub(bin, flute_l.min(flute_r));
            IconSample::fg_only(handle_clip.min(lid).min(bin_cut))
        }
        ObsIcon::EyeOpen | ObsIcon::EyeClosed => {
            // Smooth geometric almond eye formed by intersecting two symmetric large circles
            let c_top = sd_circle(p, Pt(0.0, 0.58), 0.99);
            let c_bot = sd_circle(p, Pt(0.0, -0.58), 0.99);
            let almond = c_top.max(c_bot);
            let rim = almond.abs() - 0.102;
            let iris_outer = sd_circle(p, Pt(0.0, 0.0), 0.28);
            let iris_dot = sd_circle(p, Pt(0.08, -0.07), 0.082);
            let pupil = op_sub(iris_outer, iris_dot);
            let base = rim.min(pupil);
            if icon == ObsIcon::EyeClosed {
                let slash_gap = sd_segment(p, Pt(-0.76, 0.72), Pt(0.76, -0.72), 0.18);
                let slash_line = sd_segment(p, Pt(-0.72, 0.68), Pt(0.72, -0.68), 0.102);
                IconSample::fg_only(op_sub(base, slash_gap).min(slash_line))
            } else {
                IconSample::with_fill(base, almond)
            }
        }
        ObsIcon::LockClosed | ObsIcon::LockOpen => {
            let body = sd_round_box(p, Pt(0.0, 0.34), Pt(0.58, 0.44), 0.15);
            let key_head = sd_circle(p, Pt(0.0, 0.24), 0.115);
            let key_slot = sd_segment(p, Pt(0.0, 0.28), Pt(0.0, 0.50), 0.062);
            let body_cut = op_sub(body, key_head.min(key_slot));

            let shackle_y = if icon == ObsIcon::LockClosed {
                -0.34
            } else {
                -0.44
            };
            let shackle_arch = sd_arc(
                p,
                Pt(0.0, shackle_y),
                0.34,
                std::f32::consts::PI,
                std::f32::consts::TAU,
                0.10,
            );
            let left_leg = sd_segment(p, Pt(-0.34, shackle_y), Pt(-0.34, -0.04), 0.10);
            let right_leg = if icon == ObsIcon::LockClosed {
                sd_segment(p, Pt(0.34, shackle_y), Pt(0.34, -0.04), 0.10)
            } else {
                sd_segment(p, Pt(0.34, shackle_y), Pt(0.34, -0.41), 0.10)
            };
            let shackle = shackle_arch.min(left_leg).min(right_leg);
            IconSample::fg_only(body_cut.min(shackle))
        }
        ObsIcon::SpeakerOn | ObsIcon::SpeakerMuted => {
            let cab = sd_round_box(p, Pt(-0.62, 0.0), Pt(0.22, 0.28), 0.08);
            // Flared cone rotated horizontally: use trapezoid in swapped coords
            let cone = sd_trapezoid(Pt(y, x), 0.0, -0.44, 0.04, 0.28, 0.62) - 0.06;
            let speaker = op_smooth_union(cab, cone, 0.03);
            if icon == ObsIcon::SpeakerOn {
                let w1 = sd_arc(p, Pt(0.02, 0.0), 0.36, -0.82, 0.82, 0.082);
                let w2 = sd_arc(p, Pt(0.02, 0.0), 0.66, -0.96, 0.96, 0.082);
                IconSample::fg_only(speaker.min(w1).min(w2))
            } else {
                let x1 = sd_segment(p, Pt(0.32, -0.27), Pt(0.82, 0.27), 0.092);
                let x2 = sd_segment(p, Pt(0.32, 0.27), Pt(0.82, -0.27), 0.092);
                IconSample::fg_only(speaker.min(x1).min(x2))
            }
        }
        ObsIcon::Filters => {
            let rows = [(-0.56_f32, -0.24_f32), (0.0, 0.30), (0.56, -0.30)];
            let mut fg = 1e6_f32;
            for (ry, kx) in rows {
                let rail = sd_segment(p, Pt(-0.78, ry), Pt(0.78, ry), 0.088);
                let knob_halo = sd_circle(p, Pt(kx, ry), 0.27);
                let knob = sd_circle(p, Pt(kx, ry), 0.215);
                let row = op_sub(rail, knob_halo).min(knob);
                fg = fg.min(row);
            }
            IconSample::fg_only(fg)
        }
        ObsIcon::Monitor => {
            let outer = sd_round_box(p, Pt(0.0, -0.16), Pt(0.82, 0.52), 0.14);
            let bezel = outer.abs() - 0.094;
            let neck = sd_round_box(p, Pt(0.0, 0.53), Pt(0.115, 0.17), 0.03);
            let foot = sd_segment(p, Pt(-0.46, 0.72), Pt(0.46, 0.72), 0.094);
            IconSample::with_fill(bezel.min(neck).min(foot), outer)
        }
        ObsIcon::Window => {
            let outer = sd_round_box(p, Pt(0.0, 0.0), Pt(0.80, 0.66), 0.15);
            let border = outer.abs() - 0.092;
            // Solid top titlebar clipped inside outer frame, with 3 punched control dots
            let title_bar = outer.max(y + 0.20);
            let d1 = sd_circle(p, Pt(-0.52, -0.43), 0.072);
            let d2 = sd_circle(p, Pt(-0.29, -0.43), 0.072);
            let d3 = sd_circle(p, Pt(-0.06, -0.43), 0.072);
            let header = op_sub(title_bar, d1.min(d2).min(d3));
            IconSample::with_fill(border.min(header), outer)
        }
        ObsIcon::Game => {
            // Sculpted dual-grip gamepad silhouette with punched D-pad & ABXY buttons
            let bridge = sd_round_box(p, Pt(0.0, -0.06), Pt(0.62, 0.34), 0.26);
            let grip_l = sd_segment(p, Pt(-0.46, -0.04), Pt(-0.64, 0.42), 0.24);
            let grip_r = sd_segment(p, Pt(0.46, -0.04), Pt(0.64, 0.42), 0.24);
            let pad = op_smooth_union(op_smooth_union(bridge, grip_l, 0.12), grip_r, 0.12);
            let dpad_h = sd_segment(p, Pt(-0.54, -0.05), Pt(-0.20, -0.05), 0.058);
            let dpad_v = sd_segment(p, Pt(-0.37, -0.22), Pt(-0.37, 0.12), 0.058);
            let btn_a = sd_circle(p, Pt(0.28, -0.15), 0.086);
            let btn_b = sd_circle(p, Pt(0.49, 0.04), 0.086);
            let cutouts = dpad_h.min(dpad_v).min(btn_a).min(btn_b);
            IconSample::fg_only(op_sub(pad, cutouts))
        }
        ObsIcon::Camera => {
            let body = sd_round_box(p, Pt(0.0, 0.12), Pt(0.80, 0.50), 0.16);
            let prism = sd_trapezoid(p, 0.0, -0.62, -0.34, 0.22, 0.36) - 0.05;
            let shell = op_smooth_union(body, prism, 0.04);
            let lens_well = sd_circle(p, Pt(0.0, 0.13), 0.33);
            let lens_core = sd_circle(p, Pt(0.0, 0.13), 0.165);
            let flash = sd_circle(p, Pt(0.55, -0.16), 0.072);
            let res = op_sub(shell, lens_well.min(flash)).min(lens_core);
            IconSample::fg_only(res)
        }
        ObsIcon::Image => {
            let outer = sd_round_box(p, Pt(0.0, 0.0), Pt(0.78, 0.64), 0.15);
            let border = outer.abs() - 0.092;
            let sun = sd_circle(p, Pt(-0.34, -0.22), 0.145);
            let mtn_main = sd_triangle(p, Pt(-0.22, 0.56), Pt(0.24, -0.10), Pt(0.72, 0.56)) - 0.04;
            let mtn_left = sd_triangle(p, Pt(-0.72, 0.56), Pt(-0.32, 0.14), Pt(0.10, 0.56)) - 0.04;
            let interior = outer + 0.06;
            let peaks = mtn_main.min(mtn_left).max(interior);
            IconSample::with_fill(border.min(sun).min(peaks), outer)
        }
        ObsIcon::Slideshow => {
            let back = sd_round_box(p, Pt(0.20, -0.18), Pt(0.58, 0.50), 0.12);
            let back_border = back.abs() - 0.088;
            let front = sd_round_box(p, Pt(-0.18, 0.18), Pt(0.60, 0.52), 0.12);
            let front_border = front.abs() - 0.092;
            let play = sd_triangle(p, Pt(-0.32, -0.04), Pt(0.08, 0.18), Pt(-0.32, 0.40)) - 0.04;
            // Occlude rear card behind front card cleanly
            let back_visible = op_sub(back_border, front - 0.05);
            IconSample::with_fill(back_visible.min(front_border).min(play), front)
        }
        ObsIcon::Media => {
            let play = sd_triangle(p, Pt(-0.42, -0.60), Pt(0.64, 0.0), Pt(-0.42, 0.60)) - 0.12;
            IconSample::fg_only(play)
        }
        ObsIcon::Color => {
            let swatch = sd_round_box(p, Pt(0.0, 0.0), Pt(0.68, 0.68), 0.22);
            IconSample::fg_only(swatch)
        }
        ObsIcon::Text => {
            // Razor-sharp typographic "T" with crisp end ticks and sturdy stem
            let top = sd_segment(p, Pt(-0.64, -0.58), Pt(0.64, -0.58), 0.11);
            let tick_l = sd_segment(p, Pt(-0.64, -0.58), Pt(-0.64, -0.34), 0.095);
            let tick_r = sd_segment(p, Pt(0.64, -0.58), Pt(0.64, -0.34), 0.095);
            let stem = sd_segment(p, Pt(0.0, -0.58), Pt(0.0, 0.64), 0.115);
            let foot = sd_segment(p, Pt(-0.32, 0.64), Pt(0.32, 0.64), 0.098);
            IconSample::fg_only(top.min(tick_l).min(tick_r).min(stem).min(foot))
        }
        ObsIcon::Scene => {
            let mut fg = 1e6_f32;
            for ry in [-0.52_f32, 0.0, 0.52] {
                let bullet = sd_round_box(p, Pt(-0.60, ry), Pt(0.14, 0.14), 0.06);
                let bar = sd_segment(p, Pt(-0.22, ry), Pt(0.72, ry), 0.095);
                fg = fg.min(bullet).min(bar);
            }
            IconSample::fg_only(fg)
        }
        ObsIcon::Group => {
            // Solid sculpted folder with angled top-left tab and crisp inner groove
            let body = sd_round_box(p, Pt(0.0, 0.12), Pt(0.78, 0.52), 0.15);
            let tab = sd_trapezoid(p, -0.36, -0.60, -0.32, 0.30, 0.44) - 0.07;
            let folder = op_smooth_union(body, tab, 0.04);
            let groove = sd_segment(p, Pt(-0.56, -0.14), Pt(0.56, -0.14), 0.052);
            IconSample::fg_only(op_sub(folder, groove))
        }
        ObsIcon::Mic => {
            let cap = sd_round_box(p, Pt(0.0, -0.26), Pt(0.27, 0.46), 0.27);
            let cradle = sd_arc(p, Pt(0.0, -0.02), 0.49, 0.0, std::f32::consts::PI, 0.088);
            let stem = sd_segment(p, Pt(0.0, 0.47), Pt(0.0, 0.74), 0.088);
            let base = sd_segment(p, Pt(-0.36, 0.74), Pt(0.36, 0.74), 0.088);
            IconSample::fg_only(cap.min(cradle).min(stem).min(base))
        }
        ObsIcon::AppAudio => {
            let outer = sd_round_box(p, Pt(0.0, 0.0), Pt(0.80, 0.64), 0.16);
            let border = outer.abs() - 0.092;
            let b1 = sd_segment(p, Pt(-0.36, -0.22), Pt(-0.36, 0.22), 0.096);
            let b2 = sd_segment(p, Pt(0.0, -0.38), Pt(0.0, 0.38), 0.096);
            let b3 = sd_segment(p, Pt(0.36, -0.26), Pt(0.36, 0.26), 0.096);
            IconSample::with_fill(border.min(b1).min(b2).min(b3), outer)
        }
        ObsIcon::CloudDownload => {
            let crown = sd_circle(p, Pt(-0.12, -0.14), 0.55);
            let shoulder = sd_circle(p, Pt(0.42, 0.01), 0.35);
            let base = sd_segment(p, Pt(-0.53, 0.20), Pt(0.53, 0.20), 0.40);
            let cloud = op_smooth_union(crown, shoulder, 0.08).min(base);
            // Cut the arrow out so it stays legible in both the menu and title bar.
            let stem = sd_segment(p, Pt(0.0, -0.32), Pt(0.0, 0.25), 0.105);
            let head = sd_segment(Pt(x.abs(), y), Pt(0.0, 0.30), Pt(0.28, 0.02), 0.105);
            IconSample::fg_only(op_sub(cloud, stem.min(head)))
        }
        ObsIcon::Refresh => {
            // Bold 277-degree clockwise circular arrow + solid tangential triangle head at top-right
            let a0 = 0.58_f32;
            let a1 = a0 + std::f32::consts::TAU * 0.77;
            let sweep_arc = sd_arc(p, Pt(0.0, 0.0), 0.58, a0, a1, 0.102);
            let ce = a1.cos();
            let se = a1.sin();
            let rad = Pt(ce, se);
            let tan = Pt(-se, ce); // clockwise forward tangent in screen (+y down) coords
            let base = Pt(ce * 0.58, se * 0.58);
            let tip = Pt(base.0 + tan.0 * 0.34, base.1 + tan.1 * 0.34);
            let wing_out = Pt(
                base.0 - tan.0 * 0.08 + rad.0 * 0.28,
                base.1 - tan.1 * 0.08 + rad.1 * 0.28,
            );
            let wing_in = Pt(
                base.0 - tan.0 * 0.08 - rad.0 * 0.28,
                base.1 - tan.1 * 0.08 - rad.1 * 0.28,
            );
            let head = sd_triangle(p, tip, wing_out, wing_in) - 0.035;
            IconSample::fg_only(sweep_arc.min(head))
        }
        ObsIcon::Phone => {
            // Crisp smartphone outline with subtle screen fill and bottom home pill
            let body = sd_round_box(p, Pt(0.0, 0.0), Pt(0.46, 0.78), 0.16);
            let outline = body.abs() - 0.085;
            let speaker = sd_segment(p, Pt(-0.14, -0.54), Pt(0.14, -0.54), 0.05);
            let home_pill = sd_segment(p, Pt(-0.16, 0.56), Pt(0.16, 0.56), 0.055);
            IconSample::with_fill(outline.min(speaker).min(home_pill), body)
        }
        ObsIcon::Browser => {
            // Crisp globe icon: outer ring + equator + meridian ellipse
            let globe = sd_circle(p, Pt(0.0, 0.0), 0.76);
            let outer = globe.abs() - 0.085;
            let eq = sd_segment(p, Pt(-0.74, 0.0), Pt(0.74, 0.0), 0.065);
            let meridian_v = sd_segment(p, Pt(0.0, -0.74), Pt(0.0, 0.74), 0.065);
            let oval = (Pt(p.0 * 1.95, p.1).len() - 0.72).abs() / 1.5 - 0.06;
            let clipped_oval = oval.max(globe);
            IconSample::with_fill(outer.min(eq).min(meridian_v).min(clipped_oval), globe)
        }
        ObsIcon::AlertBox => {
            // Crisp notification bell icon
            let dome = sd_round_box(p, Pt(0.0, -0.06), Pt(0.46, 0.48), 0.42);
            let skirt = sd_round_box(p, Pt(0.0, 0.36), Pt(0.68, 0.10), 0.08);
            let bell = dome.min(skirt);
            let outline = bell.abs() - 0.08;
            let top_pin = sd_circle(p, Pt(0.0, -0.64), 0.11);
            let clapper = sd_circle(p, Pt(0.0, 0.62), 0.14);
            IconSample::with_fill(outline.min(top_pin).min(clapper), bell)
        }
    }
}

/// Rasterizes an `ObsIcon` at exact physical pixel size `px × px` using 4×4 stratified
/// supersampling (16 analytic SDF samples per pixel) into straight-alpha white RGBA pixels.
pub fn rasterize_hd_icon_rgba(icon: ObsIcon, px: u32) -> Vec<u8> {
    let side = px.clamp(12, 256) as usize;
    let inv_side = 1.0 / (side as f32);
    // Crisp half-subpixel filter width for smooth yet razor-sharp edges
    let aa_w = 0.42 * (2.0 * inv_side);
    let mut out = vec![0u8; side * side * 4];

    for iy in 0..side {
        for ix in 0..side {
            let mut alpha_sum = 0.0_f32;
            for sy in 0..4 {
                let ny = ((iy as f32 + (sy as f32 + 0.5) * 0.25) * inv_side) * 2.0 - 1.0;
                for sx in 0..4 {
                    let nx = ((ix as f32 + (sx as f32 + 0.5) * 0.25) * inv_side) * 2.0 - 1.0;
                    let sample = eval_icon_sdf(icon, nx, ny);
                    let fg_cov = smoothstep(aa_w, -aa_w, sample.fg);
                    let fill_cov = if sample.fill < aa_w {
                        smoothstep(aa_w, -aa_w, sample.fill) * 0.18
                    } else {
                        0.0
                    };
                    alpha_sum += fg_cov.max(fill_cov);
                }
            }
            let raw_a = (alpha_sum * (1.0 / 16.0)).clamp(0.0, 1.0);
            // Subtle perceptual contrast lift so light icons stay vivid on dark UI chrome
            let boosted_a = if raw_a > 0.0 { raw_a.powf(0.86) } else { 0.0 };
            let a_u8 = (boosted_a * 255.0).round() as u8;
            let idx = (iy * side + ix) * 4;
            out[idx] = 255;
            out[idx + 1] = 255;
            out[idx + 2] = 255;
            out[idx + 3] = a_u8;
        }
    }
    out
}

fn cached_hd_icon_texture(ctx: &egui::Context, icon: ObsIcon, px: u32) -> TextureHandle {
    let cache = ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<HdIconCache>(Id::new("studio_hd_icon_cache_v1"))
            .clone()
    });
    let mut map = cache.textures.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(handle) = map.get(&(icon, px)) {
        return handle.clone();
    }
    let rgba = rasterize_hd_icon_rgba(icon, px);
    let image = ColorImage::from_rgba_unmultiplied([px as usize, px as usize], &rgba);
    let name = format!("hd_icon_{icon:?}_{px}");
    let handle = ctx.load_texture(name, image, TextureOptions::LINEAR);
    map.insert((icon, px), handle.clone());
    handle
}

/// Paints a crisp, physical-pixel-snapped, 4×4 supersampled HD icon tinted with `color`.
pub fn paint_icon(painter: &egui::Painter, rect: Rect, icon: ObsIcon, color: Color32) {
    let ppp = painter.ctx().pixels_per_point().max(0.5);
    let logical_side = rect.width().min(rect.height()).max(10.0);
    let px = (logical_side * ppp).round().clamp(14.0, 128.0) as u32;
    let tex = cached_hd_icon_texture(painter.ctx(), icon, px);

    // Snap min corner strictly to an integer physical pixel for 1:1 texel-to-pixel sharpness
    let min_x_px = (rect.center().x * ppp - (px as f32) * 0.5).round();
    let min_y_px = (rect.center().y * ppp - (px as f32) * 0.5).round();
    let snapped = Rect::from_min_size(
        Pos2::new(min_x_px / ppp, min_y_px / ppp),
        Vec2::splat(px as f32 / ppp),
    );
    painter.image(
        tex.id(),
        snapped,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        color,
    );
}

/// Interactive square icon button with subtle hover fill, crisp HD icon, and tooltip.
pub fn icon_button(
    ui: &mut egui::Ui,
    icon: ObsIcon,
    size: f32,
    fg: Color32,
    hover_bg: Color32,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), hover_bg);
    }
    let icon_rect = rect.shrink((size * 0.14).max(2.0));
    paint_icon(ui.painter(), icon_rect, icon, fg);
    resp.on_hover_text(tooltip)
}

/// Compact OBS-style button with crisp HD icon on the left and text label on the right.
pub fn icon_label_button(
    ui: &mut egui::Ui,
    icon: ObsIcon,
    label: &str,
    min_width: f32,
    height: f32,
    enabled: bool,
) -> egui::Response {
    let font = FontId::proportional(12.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), Color32::WHITE);
    let icon_sz = 16.5_f32;
    let total_w = (8.0 + icon_sz + 6.0 + galley.size().x + 9.0).max(min_width);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(total_w, height), sense);
    let fill = if !enabled {
        Color32::from_rgb(30, 35, 46)
    } else if resp.is_pointer_button_down_on() {
        Color32::from_rgb(46, 54, 70)
    } else if resp.hovered() {
        Color32::from_rgb(50, 58, 76)
    } else {
        Color32::from_rgb(38, 44, 58)
    };
    let fg = if enabled {
        if resp.hovered() {
            Color32::WHITE
        } else {
            Color32::from_rgb(236, 240, 248)
        }
    } else {
        Color32::from_rgb(112, 122, 140)
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(4),
        fill,
        Stroke::new(1.0_f32, Color32::from_rgb(56, 65, 84)),
        StrokeKind::Inside,
    );
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.min.x + 8.0 + icon_sz * 0.5, rect.center().y),
        Vec2::splat(icon_sz),
    );
    paint_icon(ui.painter(), icon_rect, icon, fg);
    ui.painter().text(
        Pos2::new(icon_rect.max.x + 6.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        fg,
    );
    resp
}

/// Equal-width segmented tab with crisp HD icon and centered label for OBS dialogs.
pub fn segmented_icon_tab(
    ui: &mut egui::Ui,
    icon: ObsIcon,
    label: &str,
    selected: bool,
    width: f32,
    height: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click());
    let fill = if selected {
        Color32::from_rgb(47, 87, 198)
    } else if resp.hovered() {
        Color32::from_rgb(30, 36, 50)
    } else {
        Color32::TRANSPARENT
    };
    let fg = if selected {
        Color32::WHITE
    } else if resp.hovered() {
        Color32::from_rgb(236, 240, 248)
    } else {
        Color32::from_rgb(184, 194, 212)
    };
    ui.painter().rect_filled(rect, CornerRadius::same(5), fill);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), FontId::proportional(12.0), fg);
    let icon_sz = 16.5_f32;
    let gap = 6.0_f32;
    let content_w = icon_sz + gap + galley.size().x;
    let start_x = rect.center().x - content_w * 0.5;
    let icon_rect = Rect::from_center_size(
        Pos2::new(start_x + icon_sz * 0.5, rect.center().y),
        Vec2::splat(icon_sz),
    );
    paint_icon(ui.painter(), icon_rect, icon, fg);
    ui.painter().galley(
        Pos2::new(
            icon_rect.max.x + gap,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        fg,
    );
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_hd_icons_rasterize_cleanly_with_visible_opaque_and_transparent_pixels() {
        for icon in ObsIcon::ALL {
            for px in [18u32, 24u32, 48u32] {
                let rgba = rasterize_hd_icon_rgba(icon, px);
                assert_eq!(rgba.len(), (px * px * 4) as usize);
                let mut opaque_count = 0usize;
                let mut empty_count = 0usize;
                for chunk in rgba.as_chunks::<4>().0 {
                    assert_eq!((chunk[0], chunk[1], chunk[2]), (255, 255, 255));
                    if chunk[3] >= 220 {
                        opaque_count += 1;
                    } else if chunk[3] == 0 {
                        empty_count += 1;
                    }
                }
                assert!(
                    opaque_count > 12,
                    "icon {icon:?} at {px}px had too few solid pixels ({opaque_count})"
                );
                assert!(
                    empty_count > 12,
                    "icon {icon:?} at {px}px had too few transparent margin pixels ({empty_count})"
                );
            }
        }
    }

    #[test]
    fn hd_icon_rasterizer_produces_distinct_open_vs_closed_states() {
        let eye_open = rasterize_hd_icon_rgba(ObsIcon::EyeOpen, 32);
        let eye_closed = rasterize_hd_icon_rgba(ObsIcon::EyeClosed, 32);
        assert_ne!(eye_open, eye_closed);

        let lock_closed = rasterize_hd_icon_rgba(ObsIcon::LockClosed, 32);
        let lock_open = rasterize_hd_icon_rgba(ObsIcon::LockOpen, 32);
        assert_ne!(lock_closed, lock_open);

        let spk_on = rasterize_hd_icon_rgba(ObsIcon::SpeakerOn, 32);
        let spk_muted = rasterize_hd_icon_rgba(ObsIcon::SpeakerMuted, 32);
        assert_ne!(spk_on, spk_muted);
    }
}
