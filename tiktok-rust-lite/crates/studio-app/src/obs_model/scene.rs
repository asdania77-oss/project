use super::*;
use eframe::egui::{Pos2, Rect, Vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const DEFAULT_ZOOM_FOLLOW_SCALE: f32 = 2.0;
pub const MIN_ZOOM_FOLLOW_SCALE: f32 = 1.0;
pub const MAX_ZOOM_FOLLOW_SCALE: f32 = 4.0;

/// Sanitizes a Browser Source layer ID for frame filenames (`browser_<safe_id>_*.png`).
/// Must stay in lockstep with `sanitizeBrowserLayerId` in `bridge/app/protocol_core.js`
/// (tested with identical vectors on both sides).
pub fn sanitize_browser_layer_id(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    if cleaned.is_empty() {
        "browser".to_string()
    } else {
        cleaned
    }
}

/// Computes the runtime `_latest.png` preview path for a Browser Source layer inside `userdata_dir`.
pub fn browser_frame_latest_path(userdata_dir: &Path, layer_id: &str) -> PathBuf {
    let safe_id = sanitize_browser_layer_id(layer_id);
    userdata_dir
        .join("browser_frames")
        .join(format!("browser_{safe_id}_latest.png"))
}

/// Match the stage orientation without upscaling a 4:3 browser viewport for HD video.
pub fn default_browser_source_dimensions(canvas_w: i32, canvas_h: i32) -> (u32, u32) {
    match canvas_w.cmp(&canvas_h) {
        std::cmp::Ordering::Less => (1080, 1920),
        std::cmp::Ordering::Equal => (1080, 1080),
        std::cmp::Ordering::Greater => (1920, 1080),
    }
}

/// Non-transparent pixel bounding box measured from a Browser Source's `_latest.png`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserContentBounds {
    pub layer_id: String,
    pub img_w: u32,
    pub img_h: u32,
    pub min_x: u32,
    pub min_y: u32,
    pub max_x: u32,
    pub max_y: u32,
}

pub fn browser_auto_fit_enabled(layer: &ObsLayer) -> bool {
    layer
        .payload
        .get("autoFitBounds")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Fits a Browser Source's crop and canvas box tightly around its visible non-transparent content
/// while keeping every visible pixel locked at the exact same screen position and scale.
/// On first visible content it trims empty transparent margins; on later frames it only expands
/// (monotonic union) so animations or taller/wider alerts are never clipped.
pub fn apply_browser_auto_fit_bounds(layer: &mut ObsLayer, bounds: &BrowserContentBounds) -> bool {
    if layer.kind != LayerKind::Browser
        || layer.locked
        || layer.ratio_locked
        || !browser_auto_fit_enabled(layer)
    {
        return false;
    }
    if bounds.img_w < 32
        || bounds.img_h < 32
        || bounds.max_x <= bounds.min_x
        || bounds.max_y <= bounds.min_y
    {
        return false;
    }

    let src_w = layer.source_width.max(1.0);
    let src_h = layer.source_height.max(1.0);
    let sx = src_w / bounds.img_w as f32;
    let sy = src_h / bounds.img_h as f32;
    let fx0 = (bounds.min_x as f32 * sx).clamp(0.0, src_w);
    let fy0 = (bounds.min_y as f32 * sy).clamp(0.0, src_h);
    let fx1 = (bounds.max_x as f32 * sx).clamp(fx0, src_w);
    let fy1 = (bounds.max_y as f32 * sy).clamp(fy0, src_h);

    // Ignore thin transient bars/glints (e.g. a 5px loading bar before the video appears).
    if (fx1 - fx0) < 24.0 || (fy1 - fy0) < 24.0 {
        return false;
    }

    const PAD_PX: f32 = 8.0;
    let want_l = (fx0 - PAD_PX).max(0.0).floor();
    let want_t = (fy0 - PAD_PX).max(0.0).floor();
    let want_r = (src_w - (fx1 + PAD_PX)).max(0.0).floor();
    let want_b = (src_h - (fy1 + PAD_PX)).max(0.0).floor();
    if (src_w - want_l - want_r) < 24.0 || (src_h - want_t - want_b) < 24.0 {
        return false;
    }

    let is_uncropped = layer.crop_left < 0.5
        && layer.crop_top < 0.5
        && layer.crop_right < 0.5
        && layer.crop_bottom < 0.5;

    let (new_l, new_t, new_r, new_b) = if is_uncropped {
        // Leave near-full-canvas overlays uncropped.
        if (want_l + want_r) < 16.0 && (want_t + want_b) < 16.0 {
            return false;
        }
        (want_l, want_t, want_r, want_b)
    } else {
        // Monotonic expand-only union so taller/wider overlays are never clipped.
        let nl = layer.crop_left.min(want_l);
        let nt = layer.crop_top.min(want_t);
        let nr = layer.crop_right.min(want_r);
        let nb = layer.crop_bottom.min(want_b);
        if (layer.crop_left - nl).abs() < 1.0
            && (layer.crop_top - nt).abs() < 1.0
            && (layer.crop_right - nr).abs() < 1.0
            && (layer.crop_bottom - nb).abs() < 1.0
        {
            return false;
        }
        (nl, nt, nr, nb)
    };

    apply_crop_preserving_visual_position(layer, new_l, new_t, new_r, new_b)
}

/// Resets a layer's crop to zero while preserving the current visual scale and pixel alignment.
pub fn reset_layer_crop_preserving_visual_position(layer: &mut ObsLayer) -> bool {
    if layer.crop_left < 0.5
        && layer.crop_top < 0.5
        && layer.crop_right < 0.5
        && layer.crop_bottom < 0.5
    {
        return false;
    }
    apply_crop_preserving_visual_position(layer, 0.0, 0.0, 0.0, 0.0)
}

fn apply_crop_preserving_visual_position(
    layer: &mut ObsLayer,
    new_l: f32,
    new_t: f32,
    new_r: f32,
    new_b: f32,
) -> bool {
    if layer.locked || (layer.ratio_locked && layer.kind != LayerKind::Media) {
        return false;
    }
    let src_w = layer.source_width.max(1.0);
    let src_h = layer.source_height.max(1.0);
    let old_clipped_w = (src_w - layer.crop_left - layer.crop_right).max(1.0);
    let old_clipped_h = (src_h - layer.crop_top - layer.crop_bottom).max(1.0);
    let new_clipped_w = (src_w - new_l - new_r).max(1.0);
    let new_clipped_h = (src_h - new_t - new_b).max(1.0);

    let scale_x = layer.width / old_clipped_w;
    let scale_y = layer.height / old_clipped_h;
    if !scale_x.is_finite() || !scale_y.is_finite() || scale_x <= 0.0 || scale_y <= 0.0 {
        return false;
    }

    let dx = if layer.flip_h {
        (new_r - layer.crop_right) * scale_x
    } else {
        (new_l - layer.crop_left) * scale_x
    };
    let dy = if layer.flip_v {
        (new_b - layer.crop_bottom) * scale_y
    } else {
        (new_t - layer.crop_top) * scale_y
    };

    // Preserve fractional canvas coordinates during repeated media crop drags.
    let coord = |v: f32| {
        if layer.kind == LayerKind::Media {
            v
        } else {
            v.round()
        }
    };
    let min_dim = layer.kind.min_display_size();
    layer.x = coord(layer.x + dx);
    layer.y = coord(layer.y + dy);
    layer.width = coord(new_clipped_w * scale_x).max(min_dim);
    layer.height = coord(new_clipped_h * scale_y).max(min_dim);
    layer.crop_left = new_l;
    layer.crop_top = new_t;
    layer.crop_right = new_r;
    layer.crop_bottom = new_b;
    true
}

fn apply_manual_crop_preserving_visual_position(
    layer: &mut ObsLayer,
    new_l: f32,
    new_t: f32,
    new_r: f32,
    new_b: f32,
) -> bool {
    if layer.locked {
        return false;
    }
    let src_w = layer.source_width.max(1.0);
    let src_h = layer.source_height.max(1.0);
    let old_clipped_w = (src_w - layer.crop_left - layer.crop_right).max(1.0);
    let old_clipped_h = (src_h - layer.crop_top - layer.crop_bottom).max(1.0);
    let new_clipped_w = (src_w - new_l - new_r).max(1.0);
    let new_clipped_h = (src_h - new_t - new_b).max(1.0);

    let scale_x = layer.width / old_clipped_w;
    let scale_y = layer.height / old_clipped_h;
    if !scale_x.is_finite() || !scale_y.is_finite() || scale_x <= 0.0 || scale_y <= 0.0 {
        return false;
    }

    let dx = if layer.flip_h {
        (new_r - layer.crop_right) * scale_x
    } else {
        (new_l - layer.crop_left) * scale_x
    };
    let dy = if layer.flip_v {
        (new_b - layer.crop_bottom) * scale_y
    } else {
        (new_t - layer.crop_top) * scale_y
    };

    let min_dim = layer.kind.min_display_size();
    layer.x += dx;
    layer.y += dy;
    layer.width = (new_clipped_w * scale_x).max(min_dim);
    layer.height = (new_clipped_h * scale_y).max(min_dim);
    layer.crop_left = new_l;
    layer.crop_top = new_t;
    layer.crop_right = new_r;
    layer.crop_bottom = new_b;
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LayerKind {
    Monitor,
    Game,
    Window,
    Camera,
    MobileCast,
    Browser,
    AlertBox,
    ViewerWishes,
    Image,
    Media,
    Color,
    Text,
    ImageSlideshow,
    NestedScene,
    Group,
}

impl LayerKind {
    pub fn bridge_key(self) -> &'static str {
        match self {
            Self::Monitor => "monitor",
            Self::Game => "game",
            Self::Window => "window",
            Self::Camera => "camera",
            Self::MobileCast => "mobile_cast",
            Self::Browser => "browser",
            Self::AlertBox => "alert_box",
            Self::Image | Self::ViewerWishes => "image",
            Self::Media => "media",
            Self::Color => "color",
            Self::Text => "text",
            Self::ImageSlideshow => "slideshow",
            Self::NestedScene => "scene",
            Self::Group => "group",
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::Monitor => "Display",
            Self::Game => "Game",
            Self::Window => "Window",
            Self::Camera => "Camera",
            Self::MobileCast => "Mobile",
            Self::Browser => "Browser",
            Self::AlertBox => "Alert",
            Self::ViewerWishes => "Wishes",
            Self::Image => "Image",
            Self::Media => "Media",
            Self::Color => "Color",
            Self::Text => "Text",
            Self::ImageSlideshow => "Slideshow",
            Self::NestedScene => "Scene",
            Self::Group => "Group",
        }
    }

    pub fn obs_name(self) -> &'static str {
        match self {
            Self::Monitor => "Display Capture",
            Self::Game => "Game Capture",
            Self::Window => "Window Capture",
            Self::Camera => "Camera / Video Capture Device",
            Self::ViewerWishes => "Viewer Wishes",
            Self::MobileCast => "Mobile Cast (iOS / Android)",
            Self::Browser => "Browser",
            Self::AlertBox => "Alert Box (Follow / Gift / Share)",
            Self::Image => "Image",
            Self::Media => "Media Source",
            Self::Color => "Color Source",
            Self::Text => "Text (GDI+)",
            Self::ImageSlideshow => "Image Slide Show",
            Self::NestedScene => "Scene",
            Self::Group => "Group",
        }
    }

    pub fn is_visual_renderable(self) -> bool {
        !matches!(self, Self::Group | Self::NestedScene)
    }

    pub fn supports_crop(self) -> bool {
        self.is_visual_renderable() && !matches!(self, Self::Color)
    }

    pub fn min_display_size(self) -> f32 {
        if self == Self::Browser { 16.0 } else { 32.0 }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextMotion {
    #[default]
    Static,
    ScrollLeft,
    ScrollRight,
    Fade,
    Pulse,
    Blink,
    Bounce,
}

pub const DEFAULT_TEXT_SCROLL_SPEED: f32 = 100.0;
pub const MIN_TEXT_SCROLL_SPEED: f32 = 20.0;
pub const MAX_TEXT_SCROLL_SPEED: f32 = 300.0;

fn default_text_scroll_speed() -> f32 {
    DEFAULT_TEXT_SCROLL_SPEED
}

impl TextMotion {
    pub const ALL: [Self; 7] = [
        Self::Static,
        Self::ScrollLeft,
        Self::ScrollRight,
        Self::Fade,
        Self::Pulse,
        Self::Blink,
        Self::Bounce,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Static => "Static",
            Self::ScrollLeft => "Scroll left",
            Self::ScrollRight => "Scroll right",
            Self::Fade => "Fade",
            Self::Pulse => "Pulse",
            Self::Blink => "Blink",
            Self::Bounce => "Bounce",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VisualFilterKind {
    ChromaKey,
    ColorCorrection,
    Sharpen,
    RoundedCorners,
    Border,
    ApplyLut,
    BackgroundBlur,
}

impl VisualFilterKind {
    pub fn bridge_key(self) -> &'static str {
        match self {
            Self::ChromaKey => "chroma_key",
            Self::ColorCorrection => "color_correction",
            Self::Sharpen => "sharpen",
            Self::RoundedCorners => "rounded_corners",
            Self::Border => "border",
            Self::ApplyLut => "apply_lut",
            Self::BackgroundBlur => "background_blur",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ChromaKey => "Chroma Key",
            Self::ColorCorrection => "Color Correction",
            Self::Sharpen => "Sharpen",
            Self::RoundedCorners => "Rounded Corners",
            Self::Border => "Border",
            Self::ApplyLut => "Apply LUT",
            Self::BackgroundBlur => "Background Blur (Camera)",
        }
    }

    pub const ALL: [Self; 7] = [
        Self::ChromaKey,
        Self::ColorCorrection,
        Self::Sharpen,
        Self::RoundedCorners,
        Self::Border,
        Self::ApplyLut,
        Self::BackgroundBlur,
    ];
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisualFilterConfig {
    pub id: String,
    pub name: String,
    pub kind: VisualFilterKind,
    #[serde(default = "default_true")]
    pub enabled: bool,
    // Chroma Key / Border color as [R, G, B, A]
    #[serde(default = "default_chroma_color")]
    pub color: [u8; 4],
    #[serde(default = "default_similarity")]
    pub similarity: f32,
    #[serde(default = "default_smoothness")]
    pub smoothness: f32,
    #[serde(default = "default_spill")]
    pub spill: f32,
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    #[serde(default)]
    pub gamma: f32,
    #[serde(default)]
    pub contrast: f32,
    #[serde(default)]
    pub brightness: f32,
    #[serde(default)]
    pub saturation: f32,
    #[serde(default)]
    pub hue_shift: f32,
    #[serde(default = "default_sharpness")]
    pub sharpness: f32,
    #[serde(default = "default_corner_radius")]
    pub radius: f32,
    #[serde(default = "default_border_width")]
    pub border_width: f32,
    #[serde(default)]
    pub lut_path: String,
    #[serde(default = "default_one")]
    pub lut_amount: f32,
    #[serde(default = "default_blur_amount")]
    pub blur_amount: f32,
}

impl VisualFilterConfig {
    pub fn new(id: String, kind: VisualFilterKind) -> Self {
        let color = match kind {
            VisualFilterKind::Border => [225, 29, 72, 255],
            _ => [0, 255, 0, 255],
        };
        Self {
            id,
            name: kind.label().into(),
            kind,
            enabled: true,
            color,
            similarity: 14.0,
            smoothness: 5.0,
            spill: 10.0,
            opacity: 100.0,
            gamma: 0.0,
            contrast: 0.0,
            brightness: 0.0,
            saturation: 0.0,
            hue_shift: 0.0,
            sharpness: 0.08,
            radius: 24.0,
            border_width: 4.0,
            lut_path: String::new(),
            lut_amount: 1.0,
            blur_amount: 18.0,
        }
    }

    pub fn to_bridge_json(&self) -> Value {
        let rgb =
            ((self.color[0] as u32) << 16) | ((self.color[1] as u32) << 8) | (self.color[2] as u32);
        // Black/white/gray keys cannot be expressed in chroma space
        // (all grays share chroma (0,0)): flag them as color keys with
        // the exact RGB so the live path can key by RGB distance like
        // the local preview does, instead of erasing gray subject parts
        // or leaving the background up.
        let max = self.color[..3].iter().max().copied().unwrap_or(0) as i32;
        let min = self.color[..3].iter().min().copied().unwrap_or(0) as i32;
        let color_key = self.kind == VisualFilterKind::ChromaKey && max - min <= 24;
        json!({
            "id": self.id,
            "kind": self.kind.bridge_key(),
            "enabled": self.enabled,
            "color": rgb,
            "colorKey": color_key,
            "keyColorRgb": [self.color[0], self.color[1], self.color[2]],
            "similarity": self.similarity,
            "smoothness": self.smoothness,
            "spill": self.spill,
            "opacity": self.opacity,
            "gamma": self.gamma,
            "contrast": self.contrast,
            "brightness": self.brightness,
            "saturation": self.saturation,
            "hueShift": self.hue_shift,
            "sharpness": self.sharpness,
            "radius": self.radius,
            "width": self.border_width,
            "filePath": self.lut_path,
            "amount": self.lut_amount,
            "blurAmount": self.blur_amount,
        })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewerWish {
    pub gift: String,
    pub action: String,
    #[serde(default)]
    pub icon: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObsLayer {
    pub id: String,
    pub name: String,
    pub kind: LayerKind,
    pub source_key: String,
    pub payload: Value,
    pub image_path: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub source_width: f32,
    pub source_height: f32,
    pub crop_left: f32,
    pub crop_top: f32,
    pub crop_right: f32,
    pub crop_bottom: f32,
    pub visible: bool,
    pub locked: bool,
    #[serde(default)]
    pub ratio_locked: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wishes: Vec<ViewerWish>,
    #[serde(default)]
    pub wishes_horizontal: bool,
    pub flip_h: bool,
    pub flip_v: bool,
    pub show_cursor: bool,
    pub force_winrt: bool,
    pub forbid_game_inject: bool,
    pub camera_fps: i32,
    #[serde(default)]
    pub filters: Vec<VisualFilterConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
    #[serde(default)]
    pub group_collapsed: bool,
    /// Parent Group/NestedScene clip rect `[left, top, right, bottom]` in
    /// canvas coordinates (right/bottom exclusive), set only on flattened
    /// render copies by `flatten_scene_layers` when a parent transform is
    /// non-identity. Saved profile layers keep this `None` (it is skipped
    /// when serializing). The local preview composer intersects painting
    /// with it, and `to_bridge_json` sends it as `parentClip` so the
    /// MediaSDK live canvas cuts the child at the parent's resize line
    /// too instead of spilling past it on air.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_clip: Option<[f32; 4]>,
    #[serde(default = "default_color_source_rgba")]
    pub color_rgba: [u8; 4],
    #[serde(default)]
    pub text_content: String,
    #[serde(default = "default_text_font_family")]
    pub text_font_family: String,
    #[serde(default = "default_text_font_size")]
    pub text_font_size: u32,
    #[serde(default)]
    pub text_bold: bool,
    #[serde(default)]
    pub text_italic: bool,
    #[serde(default = "default_text_color")]
    pub text_color: [u8; 4],
    #[serde(default)]
    pub text_bg_color: [u8; 4],
    #[serde(default = "default_true")]
    pub text_outline: bool,
    #[serde(default = "default_text_outline_color")]
    pub text_outline_color: [u8; 4],
    #[serde(default)]
    pub text_motion: TextMotion,
    #[serde(default = "default_text_scroll_speed")]
    pub text_scroll_speed: f32,
    #[serde(default)]
    pub media_path: String,
    #[serde(default = "default_true")]
    pub media_loop: bool,
    #[serde(default = "default_true")]
    pub media_hard_decode: bool,
    #[serde(default)]
    pub media_restart_on_active: bool,
    #[serde(default = "default_one")]
    pub media_volume: f32,
    #[serde(default)]
    pub media_muted: bool,
    #[serde(default)]
    pub slideshow_paths: Vec<String>,
    #[serde(default = "default_slideshow_interval")]
    pub slideshow_interval_sec: f32,
    #[serde(default = "default_true")]
    pub slideshow_loop: bool,
    #[serde(default)]
    pub slideshow_index: usize,
    #[serde(default)]
    pub nested_scene_id: String,
    #[serde(default = "default_true")]
    pub alert_show_follow: bool,
    #[serde(default = "default_true")]
    pub alert_show_gift: bool,
    #[serde(default = "default_true")]
    pub alert_show_share: bool,
    #[serde(default = "default_alert_duration_sec")]
    pub alert_duration_sec: f32,
    #[serde(default)]
    pub alert_light_card: bool,
    #[serde(default)]
    pub alert_preview_always: bool,
}

fn default_alert_duration_sec() -> f32 {
    5.0
}

impl Default for ObsLayer {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            kind: LayerKind::Monitor,
            source_key: String::new(),
            payload: json!({}),
            image_path: String::new(),
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
            source_width: 1920.0,
            source_height: 1080.0,
            crop_left: 0.0,
            crop_top: 0.0,
            crop_right: 0.0,
            crop_bottom: 0.0,
            visible: true,
            locked: false,
            ratio_locked: false,
            wishes: Vec::new(),
            wishes_horizontal: false,
            flip_h: false,
            flip_v: false,
            show_cursor: true,
            force_winrt: true,
            forbid_game_inject: false,
            camera_fps: 30,
            filters: Vec::new(),
            group_id: None,
            group_collapsed: false,
            parent_clip: None,
            color_rgba: default_color_source_rgba(),
            text_content: String::new(),
            text_font_family: default_text_font_family(),
            text_font_size: default_text_font_size(),
            text_bold: false,
            text_italic: false,
            text_color: default_text_color(),
            text_bg_color: [0, 0, 0, 0],
            text_outline: true,
            text_outline_color: default_text_outline_color(),
            text_motion: TextMotion::default(),
            text_scroll_speed: default_text_scroll_speed(),
            media_path: String::new(),
            media_loop: true,
            media_hard_decode: true,
            media_restart_on_active: false,
            media_volume: 1.0,
            media_muted: false,
            slideshow_paths: Vec::new(),
            slideshow_interval_sec: default_slideshow_interval(),
            slideshow_loop: true,
            slideshow_index: 0,
            nested_scene_id: String::new(),
            alert_show_follow: true,
            alert_show_gift: true,
            alert_show_share: true,
            alert_duration_sec: default_alert_duration_sec(),
            alert_light_card: false,
            alert_preview_always: false,
        }
    }
}

/// Crop (left, top, right, bottom, in source pixels) for cursor-follow zoom.
///
/// The zoom window is `visible / zoom_factor` on each axis, positioned so the
/// focus point (the cursor, in source coordinates) is its exact center:
/// `zoom_left = focus_x - zoom_w / 2`. That position is then clamped inside
/// the layer's existing visible region `[crop_left, source_w - crop_right]`
/// (likewise vertically), so near an edge the window stops at the edge and
/// the cursor sits off-center by exactly the clamped amount instead of the
/// window showing area outside the source. Because the layer box on the
/// canvas is unchanged, the cropped window is stretched back over the same
/// box and the cursor lands at the center of the displayed zoom area
/// whenever the clamp does not engage.
///
/// Returns `None` (caller keeps the unzoomed crop) when the focus lies
/// outside the visible region: the cursor is over source area the user
/// cropped away, so zooming to the clamped edge would center on a point
/// that is not the cursor and the cursor would not even be visible.
pub fn zoom_follow_crop(
    layer: &ObsLayer,
    focus_x: f32,
    focus_y: f32,
    zoom_factor: f32,
) -> Option<(f32, f32, f32, f32)> {
    if !matches!(
        layer.kind,
        LayerKind::Monitor | LayerKind::Window | LayerKind::Game
    ) || !focus_x.is_finite()
        || !focus_y.is_finite()
        || !zoom_factor.is_finite()
    {
        return None;
    }

    let source_w = layer.source_width;
    let source_h = layer.source_height;
    if !source_w.is_finite() || !source_h.is_finite() || source_w <= 1.0 || source_h <= 1.0 {
        return None;
    }

    // A non-finite saved crop edge must not propagate NaN into the zoom
    // crop sent to the bridge/compositor; treat it as no crop on that edge.
    let crop_edge = |value: f32| if value.is_finite() { value } else { 0.0 };
    let left = crop_edge(layer.crop_left).clamp(0.0, source_w - 1.0);
    let top = crop_edge(layer.crop_top).clamp(0.0, source_h - 1.0);
    let right = crop_edge(layer.crop_right).clamp(0.0, (source_w - left - 1.0).max(0.0));
    let bottom = crop_edge(layer.crop_bottom).clamp(0.0, (source_h - top - 1.0).max(0.0));
    let visible_w = source_w - left - right;
    let visible_h = source_h - top - bottom;
    if focus_x < left || focus_x > source_w - right || focus_y < top || focus_y > source_h - bottom
    {
        return None;
    }
    let zoom_factor = zoom_factor.clamp(MIN_ZOOM_FOLLOW_SCALE, MAX_ZOOM_FOLLOW_SCALE);
    // Keep at least one source pixel, but never wider than the visible
    // region, so the clamp range below can never invert.
    let zoom_w = (visible_w / zoom_factor).clamp(1.0_f32.min(visible_w), visible_w);
    let zoom_h = (visible_h / zoom_factor).clamp(1.0_f32.min(visible_h), visible_h);
    let zoom_left = (focus_x - zoom_w / 2.0).clamp(left, source_w - right - zoom_w);
    let zoom_top = (focus_y - zoom_h / 2.0).clamp(top, source_h - bottom - zoom_h);

    Some((
        zoom_left,
        zoom_top,
        source_w - zoom_left - zoom_w,
        source_h - zoom_top - zoom_h,
    ))
}

/// Relative aspect-ratio tolerance within which `Fill` and new-Game auto-fill cover the full
/// canvas with zero edge cropping instead of slicing off left/right HUD corners.
/// Maximized 16:9 Windows games lose ~71px to the titlebar + taskbar (`1920x1009` on `1920x1080`
/// is a 7.04% aspect delta), while genuine aspect mismatches like 16:10 (`10%`), 4:3 (`25%`),
/// 21:9 (`33%`), and portrait (`216%`) stay above this threshold and use aspect-preserving crop.
pub const FILL_UNCROPPED_ASPECT_TOLERANCE: f32 = 0.085;

fn is_symmetric_full_canvas_fill_crop(layer: &ObsLayer, canvas_w: f32, canvas_h: f32) -> bool {
    let cw = canvas_w.max(16.0);
    let ch = canvas_h.max(16.0);
    let has_h_crop = layer.crop_left > 0.5 && layer.crop_right > 0.5;
    let has_v_crop = layer.crop_top > 0.5 && layer.crop_bottom > 0.5;
    let symmetric_only_one_axis = (has_h_crop
        && layer.crop_top <= 0.5
        && layer.crop_bottom <= 0.5
        && (layer.crop_left - layer.crop_right).abs() <= 2.0)
        || (has_v_crop
            && layer.crop_left <= 0.5
            && layer.crop_right <= 0.5
            && (layer.crop_top - layer.crop_bottom).abs() <= 2.0);
    symmetric_only_one_axis
        && layer.x.abs() <= 2.5
        && layer.y.abs() <= 2.5
        && (layer.width - cw).abs() <= 2.5
        && (layer.height - ch).abs() <= 2.5
}

impl ObsLayer {
    pub fn zoom_follow_enabled(&self) -> bool {
        self.payload["zoomFollow"].as_bool().unwrap_or(false)
    }

    pub fn zoom_follow_scale(&self) -> f32 {
        self.payload["zoomFollowScale"]
            .as_f64()
            .map(|scale| (scale as f32).clamp(MIN_ZOOM_FOLLOW_SCALE, MAX_ZOOM_FOLLOW_SCALE))
            .filter(|scale| scale.is_finite())
            .unwrap_or(DEFAULT_ZOOM_FOLLOW_SCALE)
    }

    pub fn set_zoom_follow_enabled(&mut self, enabled: bool) {
        if enabled {
            if !self.payload.is_object() {
                self.payload = json!({});
            }
            self.payload["zoomFollow"] = json!(true);
        } else if let Some(payload) = self.payload.as_object_mut() {
            payload.remove("zoomFollow");
        }
    }

    pub fn set_zoom_follow_scale(&mut self, scale: f32) {
        let scale_tenths = if scale.is_finite() {
            (scale.clamp(MIN_ZOOM_FOLLOW_SCALE, MAX_ZOOM_FOLLOW_SCALE) * 10.0).round() as u8
        } else {
            (DEFAULT_ZOOM_FOLLOW_SCALE * 10.0) as u8
        };
        let scale = f64::from(scale_tenths) / 10.0;
        if (scale - f64::from(DEFAULT_ZOOM_FOLLOW_SCALE)).abs() < 0.05 {
            if let Some(payload) = self.payload.as_object_mut() {
                payload.remove("zoomFollowScale");
            }
        } else {
            if !self.payload.is_object() {
                self.payload = json!({});
            }
            self.payload["zoomFollowScale"] = json!(scale);
        }
    }

    pub fn to_bridge_json(&self) -> Value {
        let filters: Vec<Value> = self
            .filters
            .iter()
            .map(VisualFilterConfig::to_bridge_json)
            .collect();
        let active_image = if self.kind == LayerKind::Browser {
            String::new()
        } else if self.kind == LayerKind::ImageSlideshow
            && let Some(p) = self
                .slideshow_paths
                .get(self.slideshow_index)
                .or_else(|| self.slideshow_paths.first())
        {
            p.clone()
        } else {
            self.image_path.clone()
        };
        let animated_text = self.kind == LayerKind::Text && self.text_motion != TextMotion::Static;
        let bridge_kind = if animated_text {
            "media"
        } else {
            self.kind.bridge_key()
        };
        let bridge_media_path = if animated_text {
            active_image.clone()
        } else {
            self.media_path.clone()
        };
        let mut payload = self.payload.clone();
        if let Some(payload) = payload.as_object_mut() {
            payload.remove("zoomFollow");
            payload.remove("zoomFollowScale");
        }
        json!({
            "id": self.id,
            "name": self.name,
            "kind": bridge_kind,
            "sourceKey": self.source_key,
            "payload": payload,
            "zoomFollow": self.zoom_follow_enabled(),
            "zoomFollowScale": f64::from((self.zoom_follow_scale() * 10.0).round() as u8) / 10.0,
            "imagePath": active_image,
            "mediaPath": bridge_media_path,
            "animatedText": animated_text,
            "mediaLoop": self.media_loop,
            "mediaHardDecode": self.media_hard_decode,
            "mediaRestartOnActive": self.media_restart_on_active,
            "mediaVolume": self.media_volume,
            "mediaMuted": self.media_muted,
            "x": self.x,
            "y": self.y,
            "width": self.width,
            "height": self.height,
            "sourceWidth": self.source_width,
            "sourceHeight": self.source_height,
            "cropLeft": self.crop_left,
            "cropTop": self.crop_top,
            "cropRight": self.crop_right,
            "cropBottom": self.crop_bottom,
            "parentClip": self.parent_clip
                .filter(|c| c.iter().all(|v| v.is_finite())),
            "visible": self.visible,
            "locked": self.locked,
            "ratioLocked": self.ratio_locked,
            "flipH": self.flip_h,
            "flipV": self.flip_v,
            "showCursor": self.show_cursor,
            "forceWinrt": self.force_winrt,
            "forbidGameInject": self.forbid_game_inject,
            "cameraFps": self.camera_fps,
            "filters": filters,
        })
    }

    pub fn crop_edges(&self) -> [f32; 4] {
        [
            self.crop_left,
            self.crop_top,
            self.crop_right,
            self.crop_bottom,
        ]
    }

    pub fn has_crop(&self) -> bool {
        self.crop_left > 0.0
            || self.crop_top > 0.0
            || self.crop_right > 0.0
            || self.crop_bottom > 0.0
    }

    pub fn set_media_crop(&mut self, mut edges: [f32; 4]) -> bool {
        if !self.kind.supports_crop() || self.locked || !edges.iter().all(|n| n.is_finite()) {
            return false;
        }
        let min_disp = self.kind.min_display_size();
        let old = self.crop_edges();
        for (i, src, display) in [
            (0, self.source_width, self.width),
            (1, self.source_height, self.height),
        ] {
            if src < 1.0 || display <= 0.0 {
                return false;
            }
            let visible = (src - old[i] - old[i + 2]).max(1.0);
            let limit = (src - (min_disp.min(display) * visible / display).max(1.0)).max(0.0);
            // Keep the opposite edge fixed even if the pointer crosses it.
            let (first, second) = if edges[i] == old[i] {
                (i, i + 2)
            } else {
                (i + 2, i)
            };
            edges[first] = edges[first].clamp(0.0, limit);
            edges[second] = edges[second].clamp(0.0, limit - edges[first]);
        }
        if edges == old
            || !apply_manual_crop_preserving_visual_position(
                self, edges[0], edges[1], edges[2], edges[3],
            )
        {
            return false;
        }
        if self.kind == LayerKind::Browser
            && self.has_crop()
            && let Some(obj) = self.payload.as_object_mut()
        {
            obj.insert("autoFitBounds".into(), json!(false));
        }
        true
    }

    pub fn drag_media_crop(&mut self, handle: DragHandle, delta: Vec2) {
        use DragHandle::*;
        let mut edges = self.crop_edges();
        let dx = delta.x * (self.source_width - edges[0] - edges[2]) / self.width;
        let dy = delta.y * (self.source_height - edges[1] - edges[3]) / self.height;
        if matches!(handle, Left | TopLeft | BottomLeft) {
            edges[if self.flip_h { 2 } else { 0 }] += dx;
        } else if matches!(handle, Right | TopRight | BottomRight) {
            edges[if self.flip_h { 0 } else { 2 }] -= dx;
        }
        if matches!(handle, Top | TopLeft | TopRight) {
            edges[if self.flip_v { 3 } else { 1 }] += dy;
        } else if matches!(handle, Bottom | BottomLeft | BottomRight) {
            edges[if self.flip_v { 1 } else { 3 }] -= dy;
        }
        self.set_media_crop(edges);
    }

    pub fn allows_drag(&self, handle: DragHandle) -> bool {
        !self.locked
            || matches!(
                handle,
                DragHandle::Right | DragHandle::Bottom | DragHandle::BottomRight
            )
    }

    /// Scale the displayed rectangle, not the native or uncropped source.
    pub fn resize_by(&mut self, dw: f32, dh: f32, max_size: f32) {
        let (w, h) = (self.width, self.height);
        if !dw.is_finite() || !dh.is_finite() || (dw == 0.0 && dh == 0.0) {
            return;
        }
        let min_dim = self.kind.min_display_size();
        if self.ratio_locked {
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let dx = dw / w;
            let dy = dh / h;
            let scale = 1.0 + if dx.abs() >= dy.abs() { dx } else { dy };
            // For extreme ratios the minimum may preclude the numeric field's upper limit.
            let min = min_dim / w.min(h);
            let scale = scale.clamp(min, (max_size / w.max(h)).max(min));
            self.width = w * scale;
            self.height = h * scale;
        } else {
            if dw != 0.0 {
                self.width = (w + dw).clamp(min_dim, max_size);
            }
            if dh != 0.0 {
                self.height = (h + dh).clamp(min_dim, max_size);
            }
        }
    }

    // Recognize Fit in either orientation, including the letterboxed result of a prior rotation.
    fn fits_canvas(&self, w: f32, h: f32) -> bool {
        self.width <= w + 1.0
            && self.height <= h + 1.0
            && ((w - self.width) * 0.5 - self.x).abs() <= 1.0
            && ((h - self.height) * 0.5 - self.y).abs() <= 1.0
            && ((self.width - w).abs() <= 1.0 || (self.height - h).abs() <= 1.0)
    }

    fn can_refit_media(&self, w: f32, h: f32) -> bool {
        self.kind == LayerKind::Media
            && !self.locked
            && !self.ratio_locked
            && !self.has_crop()
            && self.fits_canvas(w, h)
    }

    fn reframe_canvas(&mut self, old_w: f32, old_h: f32, w: f32, h: f32) {
        // Group members have canvas coordinates of their own. Leave deliberately
        // off-stage sources and non-rendered group/nested scene headers alone.
        if !self.kind.is_visual_renderable()
            || self.x >= old_w
            || self.y >= old_h
            || self.x + self.width <= 0.0
            || self.y + self.height <= 0.0
            || self.width <= 0.0
            || self.height <= 0.0
        {
            return;
        }

        // A layer that filled the whole old canvas must fill the whole new
        // canvas too. Fitting it "contain" instead left a black bar above
        // and below the picture when the canvas grew taller (720x1280 ->
        // 720x1600 full-phone portrait). HTML/text layers reflow into the
        // new box; capture/media layers cover-crop like Fill to Canvas.
        // Only for a modest aspect change (9:16 -> 9:20 full-phone). A
        // landscape<->portrait flip keeps the old contain-fit behaviour.
        let aspect_change = (w / h) / (old_w / old_h);
        let filled_old_canvas = (0.66..=1.5).contains(&aspect_change)
            && self.x.abs() <= 1.0
            && self.y.abs() <= 1.0
            && (self.width - old_w).abs() <= 1.0
            && (self.height - old_h).abs() <= 1.0;
        if filled_old_canvas && !self.ratio_locked {
            match self.kind {
                LayerKind::Browser
                | LayerKind::AlertBox
                | LayerKind::ViewerWishes
                | LayerKind::Text
                | LayerKind::Color
                | LayerKind::NestedScene => {
                    (self.x, self.y, self.width, self.height) = (0.0, 0.0, w, h);
                    self.crop_left = 0.0;
                    self.crop_right = 0.0;
                    self.crop_top = 0.0;
                    self.crop_bottom = 0.0;
                }
                _ => {
                    // Lock blocks user transforms, not a canvas resize.
                    let was_locked = self.locked;
                    self.locked = false;
                    self.fill_to_canvas(w, h);
                    self.locked = was_locked;
                }
            }
            return;
        }

        let fitted = self.fits_canvas(old_w, old_h);
        // Bottom-anchored overlays (ticker, chat) stay glued to the bottom
        // edge when the canvas grows taller instead of floating mid-screen.
        let bottom_anchored =
            !fitted && h > old_h && ((self.y + self.height) - old_h).abs() <= 2.0;
        if fitted && !self.has_crop() && !self.ratio_locked {
            if self.kind == LayerKind::Color {
                (self.x, self.y, self.width, self.height) = (0.0, 0.0, w, h);
                return;
            }
            if !self.locked && self.source_width > 0.0 && self.source_height > 0.0 {
                self.fit_to_canvas(w, h);
                return;
            }
        }

        // Locks prevent user transforms, not a change of coordinate space. Keep
        // the displayed aspect and crop, and never enlarge custom placements.
        let moved_off = self.x >= w || self.y >= h;
        if fitted || (w < old_w && self.width > w) || (h < old_h && self.height > h) {
            let scale = (w / self.width).min(h / self.height);
            self.width *= scale;
            self.height *= scale;
            // Scale any intentional overhang with its source. Keeping the old
            // negative offset could push the smaller box entirely off-stage.
            if self.x < 0.0 {
                self.x *= scale;
            }
            if self.y < 0.0 {
                self.y *= scale;
            }
        }
        if bottom_anchored {
            self.y += h - old_h;
        } else if fitted || moved_off {
            self.x = ((w - self.width) * 0.5).round();
            self.y = ((h - self.height) * 0.5).round();
        } else {
            if w < old_w {
                self.x = self.x.min((w - self.width).max(0.0));
            }
            if h < old_h {
                self.y = self.y.min((h - self.height).max(0.0));
            }
        }
    }

    pub fn fit_to_canvas(&mut self, canvas_w: f32, canvas_h: f32) {
        if self.locked {
            return;
        }
        if self.ratio_locked {
            if self.width > 0.0 && self.height > 0.0 {
                let scale = (canvas_w / self.width).min(canvas_h / self.height);
                self.width *= scale;
                self.height *= scale;
                self.center_on_canvas(canvas_w, canvas_h);
            }
            return;
        }
        if is_symmetric_full_canvas_fill_crop(self, canvas_w, canvas_h) {
            self.crop_left = 0.0;
            self.crop_top = 0.0;
            self.crop_right = 0.0;
            self.crop_bottom = 0.0;
        }
        let eff_w = (self.source_width - self.crop_left - self.crop_right).max(16.0);
        let eff_h = (self.source_height - self.crop_top - self.crop_bottom).max(16.0);
        let scale = (canvas_w / eff_w).min(canvas_h / eff_h);
        self.width = (eff_w * scale).round();
        self.height = (eff_h * scale).round();
        self.x = ((canvas_w - self.width) * 0.5).round();
        self.y = ((canvas_h - self.height) * 0.5).round();
    }

    pub fn fill_to_canvas(&mut self, canvas_w: f32, canvas_h: f32) {
        if self.locked || self.ratio_locked {
            return;
        }
        let src_w = self.source_width.max(16.0);
        let src_h = self.source_height.max(16.0);
        let cw = canvas_w.max(16.0);
        let ch = canvas_h.max(16.0);
        let src_aspect = src_w / src_h;
        let canvas_aspect = cw / ch;

        self.x = 0.0;
        self.y = 0.0;
        self.width = cw;
        self.height = ch;
        self.crop_left = 0.0;
        self.crop_right = 0.0;
        self.crop_top = 0.0;
        self.crop_bottom = 0.0;

        let rel_aspect_diff = (src_aspect - canvas_aspect).abs() / canvas_aspect;
        if rel_aspect_diff > FILL_UNCROPPED_ASPECT_TOLERANCE + 1e-6 {
            if src_aspect > canvas_aspect {
                let vis_w = (src_h * canvas_aspect).clamp(16.0, src_w);
                let crop_each = ((src_w - vis_w) * 0.5).max(0.0);
                self.crop_left = crop_each;
                self.crop_right = crop_each;
            } else {
                let vis_h = (src_w / canvas_aspect).clamp(16.0, src_h);
                let crop_each = ((src_h - vis_h) * 0.5).max(0.0);
                self.crop_top = crop_each;
                self.crop_bottom = crop_each;
            }
        }
    }

    /// Clears stale symmetric `Fill` crops saved by older builds on maximized 16:9 games/windows
    /// (e.g. `1920x1009` on `1920x1080` with `crop_left/right ~= 63px`) so all HUD corners show.
    pub fn heal_stale_maximized_fill_crop(&mut self, canvas_w: f32, canvas_h: f32) -> bool {
        if !matches!(self.kind, LayerKind::Game | LayerKind::Window) {
            return false;
        }
        if !is_symmetric_full_canvas_fill_crop(self, canvas_w, canvas_h) {
            return false;
        }
        let src_w = self.source_width.max(16.0);
        let src_h = self.source_height.max(16.0);
        let cw = canvas_w.max(16.0);
        let ch = canvas_h.max(16.0);
        let src_aspect = src_w / src_h;
        let canvas_aspect = cw / ch;
        let rel_aspect_diff = (src_aspect - canvas_aspect).abs() / canvas_aspect;
        if rel_aspect_diff <= FILL_UNCROPPED_ASPECT_TOLERANCE + 1e-6 {
            self.crop_left = 0.0;
            self.crop_top = 0.0;
            self.crop_right = 0.0;
            self.crop_bottom = 0.0;
            return true;
        }
        false
    }

    pub fn apply_default_framing(&mut self, canvas_w: f32, canvas_h: f32) {
        if self.locked || self.ratio_locked {
            return;
        }
        self.crop_left = 0.0;
        self.crop_top = 0.0;
        self.crop_right = 0.0;
        self.crop_bottom = 0.0;
        if self.kind == LayerKind::Game
            && should_fill_new_game_layer(self.source_width, self.source_height, canvas_w, canvas_h)
        {
            self.fill_to_canvas(canvas_w, canvas_h);
        } else {
            self.fit_to_canvas(canvas_w, canvas_h);
        }
    }

    pub fn stretch_to_canvas(&mut self, canvas_w: f32, canvas_h: f32) {
        if self.locked || self.ratio_locked {
            return;
        }
        self.crop_left = 0.0;
        self.crop_top = 0.0;
        self.crop_right = 0.0;
        self.crop_bottom = 0.0;
        self.x = 0.0;
        self.y = 0.0;
        self.width = canvas_w;
        self.height = canvas_h;
    }

    pub fn center_on_canvas(&mut self, canvas_w: f32, canvas_h: f32) {
        if self.locked {
            return;
        }
        self.x = ((canvas_w - self.width) * 0.5).round();
        self.y = ((canvas_h - self.height) * 0.5).round();
    }

    pub fn reset_crop_and_transform(&mut self, canvas_w: f32, canvas_h: f32) {
        if self.locked || self.ratio_locked {
            return;
        }
        self.crop_left = 0.0;
        self.crop_top = 0.0;
        self.crop_right = 0.0;
        self.crop_bottom = 0.0;
        self.flip_h = false;
        self.flip_v = false;
        self.fit_to_canvas(canvas_w, canvas_h);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObsScene {
    pub id: String,
    pub name: String,
    // Ordered bottom-to-top (index 0 = background, last = top-most overlay)
    pub layers: Vec<ObsLayer>,
}

/// Keeps grouped children contiguous immediately below their parent `LayerKind::Group` in
/// bottom-to-top `layers` order (so in the reversed top-to-bottom Sources dock every child row
/// renders directly beneath its folder row), while clearing orphaned or circular `group_id`s.
pub fn normalize_group_layer_positions(layers: &mut Vec<ObsLayer>) {
    let valid_groups: std::collections::HashSet<String> = layers
        .iter()
        .filter(|l| l.kind == LayerKind::Group)
        .map(|l| l.id.clone())
        .collect();

    for l in layers.iter_mut() {
        if l.kind == LayerKind::Group {
            l.group_id = None;
        } else if let Some(gid) = l.group_id.as_deref()
            && !valid_groups.contains(gid)
        {
            l.group_id = None;
        }
    }

    if valid_groups.is_empty() {
        return;
    }

    let mut children_by_group: std::collections::HashMap<String, Vec<ObsLayer>> =
        std::collections::HashMap::new();
    let mut top_level: Vec<ObsLayer> = Vec::with_capacity(layers.len());

    for l in layers.drain(..) {
        if let Some(gid) = l.group_id.clone() {
            children_by_group.entry(gid).or_default().push(l);
        } else {
            top_level.push(l);
        }
    }

    for item in top_level {
        if item.kind == LayerKind::Group
            && let Some(mut kids) = children_by_group.remove(&item.id)
        {
            layers.append(&mut kids);
        }
        layers.push(item);
    }
}

pub fn can_move_layer_up(layers: &[ObsLayer], pos: usize) -> bool {
    let Some(layer) = layers.get(pos) else {
        return false;
    };
    if layer.group_id.is_some() {
        return pos + 1 < layers.len();
    }
    layers[pos + 1..].iter().any(|l| l.group_id.is_none())
}

pub fn can_move_layer_down(layers: &[ObsLayer], pos: usize) -> bool {
    let Some(layer) = layers.get(pos) else {
        return false;
    };
    if layer.group_id.is_some() {
        return true;
    }
    layers[..pos].iter().any(|l| l.group_id.is_none())
}

pub fn move_layer_up(layers: &mut Vec<ObsLayer>, pos: usize) -> bool {
    if pos >= layers.len() {
        return false;
    }
    let before = layers.clone();
    if let Some(gid) = layers[pos].group_id.clone() {
        if pos + 1 < layers.len() && layers[pos + 1].group_id.as_deref() == Some(gid.as_str()) {
            move_item(layers, pos, pos + 1);
        } else if let Some(grp_pos) = layers
            .iter()
            .position(|l| l.kind == LayerKind::Group && l.id == gid)
        {
            // Leaving the group: bake the header transform so the layer
            // stays where it was drawn instead of jumping to raw coords.
            assign_layer_to_group(layers, pos, None);
            move_item(layers, pos, grp_pos);
        }
    } else if let Some(rel) = layers[pos + 1..].iter().position(|l| l.group_id.is_none()) {
        let next_top = pos + 1 + rel;
        move_item(layers, pos, next_top);
    }
    normalize_group_layer_positions(layers);
    *layers != before
}

pub fn move_layer_down(layers: &mut Vec<ObsLayer>, pos: usize) -> bool {
    if pos >= layers.len() {
        return false;
    }
    let before = layers.clone();
    if let Some(gid) = layers[pos].group_id.clone() {
        if pos > 0 && layers[pos - 1].group_id.as_deref() == Some(gid.as_str()) {
            move_item(layers, pos, pos - 1);
        } else {
            assign_layer_to_group(layers, pos, None);
        }
    } else if let Some(prev_top) = layers[..pos].iter().rposition(|l| l.group_id.is_none()) {
        move_item(layers, pos, prev_top);
    }
    normalize_group_layer_positions(layers);
    *layers != before
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceTreeRow {
    pub id: String,
    pub kind: LayerKind,
    pub group_id: Option<String>,
    pub group_collapsed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceTreeDrop {
    IntoGroup(String),
    AtSlot {
        slot: usize,
        group_id: Option<String>,
    },
}

pub fn apply_source_tree_drop(
    layers: &mut Vec<ObsLayer>,
    visible_rows: &[SourceTreeRow],
    drag_id: &str,
    drop: SourceTreeDrop,
) -> bool {
    let Some(from) = layers.iter().position(|l| l.id == drag_id) else {
        return false;
    };
    let before = layers.clone();
    match drop {
        SourceTreeDrop::IntoGroup(target_gid) => {
            if layers[from].kind == LayerKind::Group
                || drag_id == target_gid
                || !layers
                    .iter()
                    .any(|l| l.id == target_gid && l.kind == LayerKind::Group)
            {
                return false;
            }
            if let Some(g) = layers
                .iter_mut()
                .find(|l| l.id == target_gid && l.kind == LayerKind::Group)
            {
                g.group_collapsed = false;
            }
            // Bake old/new parent transforms so the layer stays put on
            // canvas when its group changes.
            assign_layer_to_group(layers, from, Some(target_gid.clone()));
            let mut moved = layers.remove(from);
            moved.group_id = Some(target_gid.clone());
            if let Some(grp_pos) = layers
                .iter()
                .position(|l| l.id == target_gid && l.kind == LayerKind::Group)
            {
                layers.insert(grp_pos, moved);
            } else {
                layers.push(moved);
            }
        }
        SourceTreeDrop::AtSlot { slot, mut group_id } => {
            if layers[from].kind == LayerKind::Group {
                group_id = None;
            } else if let Some(ref gid) = group_id {
                if let Some(g) = layers
                    .iter_mut()
                    .find(|l| l.id == *gid && l.kind == LayerKind::Group)
                {
                    g.group_collapsed = false;
                } else {
                    group_id = None;
                }
            }
            assign_layer_to_group(layers, from, group_id.clone());
            let mut moved = layers.remove(from);
            moved.group_id = group_id.clone();
            let tail = &visible_rows[slot.min(visible_rows.len())..];
            if let Some(ref gid) = group_id {
                if let Some(sib) = tail
                    .iter()
                    .find(|r| r.id != drag_id && r.group_id.as_deref() == Some(gid.as_str()))
                    && let Some(anchor_pos) = layers.iter().position(|l| l.id == sib.id)
                {
                    layers.insert(anchor_pos + 1, moved);
                } else if let Some(bottom_pos) = layers
                    .iter()
                    .position(|l| l.id == *gid || l.group_id.as_deref() == Some(gid.as_str()))
                {
                    layers.insert(bottom_pos, moved);
                } else {
                    layers.insert(0, moved);
                }
            } else if let Some(top_row) = tail
                .iter()
                .find(|r| r.id != drag_id && r.group_id.is_none())
                && let Some(anchor_pos) = layers.iter().position(|l| l.id == top_row.id)
            {
                layers.insert(anchor_pos + 1, moved);
            } else {
                layers.insert(0, moved);
            }
        }
    }
    normalize_group_layer_positions(layers);
    *layers != before
}

impl ObsScene {
    pub(crate) fn resize_canvas(&mut self, old_size: (i32, i32), size: (i32, i32)) {
        // A resolution change with the same aspect ratio only changes canvas units.
        // Keep crop and native source dimensions in source pixels.
        if old_size.0 > 0
            && old_size.1 > 0
            && size.0 > 0
            && size.1 > 0
            && i64::from(old_size.0) * i64::from(size.1)
                == i64::from(old_size.1) * i64::from(size.0)
        {
            let scale = f64::from(size.0) / f64::from(old_size.0);
            for layer in &mut self.layers {
                if layer.kind.is_visual_renderable() {
                    for value in [
                        &mut layer.x,
                        &mut layer.y,
                        &mut layer.width,
                        &mut layer.height,
                    ] {
                        *value = (f64::from(*value) * scale) as f32;
                    }
                }
            }
            return;
        }
        for layer in &mut self.layers {
            layer.reframe_canvas(
                old_size.0 as f32,
                old_size.1 as f32,
                size.0 as f32,
                size.1 as f32,
            );
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SyncedLayerInfo {
    pub id: String,
    pub preview_hwnd: Option<u64>,
    pub source_width: f32,
    pub source_height: f32,
    pub method: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SceneTransitionKind {
    Cut,
    #[default]
    Fade,
    Slide,
    Swipe,
    FadeToColor,
}

impl SceneTransitionKind {
    pub fn bridge_key(self) -> &'static str {
        match self {
            Self::Cut => "cut",
            Self::Fade => "fade",
            Self::Slide => "slide",
            Self::Swipe => "swipe",
            Self::FadeToColor => "fade_to_color",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Cut => "Cut",
            Self::Fade => "Fade",
            Self::Slide => "Slide",
            Self::Swipe => "Swipe",
            Self::FadeToColor => "Fade to Color",
        }
    }

    pub const ALL: [Self; 5] = [
        Self::Cut,
        Self::Fade,
        Self::Slide,
        Self::Swipe,
        Self::FadeToColor,
    ];
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneTransitionConfig {
    #[serde(default)]
    pub kind: SceneTransitionKind,
    #[serde(default = "default_transition_ms")]
    pub duration_ms: u32,
    #[serde(default)]
    pub direction: i32,
    #[serde(default)]
    pub color: [u8; 4],
}

fn default_transition_ms() -> u32 {
    300
}

impl Default for SceneTransitionConfig {
    fn default() -> Self {
        Self {
            kind: SceneTransitionKind::Fade,
            duration_ms: 300,
            direction: 0,
            color: [0, 0, 0, 255],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransitionLayerDraw {
    pub rect: Rect,
    pub uv: Rect,
    pub alpha: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransitionComposite {
    pub from: Option<TransitionLayerDraw>,
    pub to: Option<TransitionLayerDraw>,
    pub overlay_color: Option<([u8; 3], f32)>,
}

/// Smooth ease-in-out sine matching MediaSDK's `TRANSITION_PROGRESS_FUNCTION_EASE_IN_OUT_SINE`.
pub fn ease_in_out_sine(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    0.5 * (1.0 - (std::f32::consts::PI * x).cos())
}

/// Computes pure frame-by-frame compositing geometry for OBS-style scene transitions.
pub fn compute_transition_composite(
    stage: Rect,
    kind: SceneTransitionKind,
    direction: i32,
    color: [u8; 4],
    raw_progress: f32,
) -> TransitionComposite {
    let full_uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    let full = |alpha: f32| TransitionLayerDraw {
        rect: stage,
        uv: full_uv,
        alpha,
    };
    let raw = raw_progress.clamp(0.0, 1.0);
    if raw >= 1.0 || kind == SceneTransitionKind::Cut {
        return TransitionComposite {
            from: None,
            to: Some(full(1.0)),
            overlay_color: None,
        };
    }

    match kind {
        SceneTransitionKind::Cut => TransitionComposite {
            from: None,
            to: Some(full(1.0)),
            overlay_color: None,
        },
        SceneTransitionKind::Fade => {
            let p = ease_in_out_sine(raw);
            TransitionComposite {
                from: Some(full(1.0)),
                to: Some(full(p)),
                overlay_color: None,
            }
        }
        SceneTransitionKind::FadeToColor => {
            let rgb = [color[0], color[1], color[2]];
            if raw < 0.5 {
                let k = ease_in_out_sine(raw * 2.0);
                TransitionComposite {
                    from: Some(full(1.0)),
                    to: None,
                    overlay_color: Some((rgb, k)),
                }
            } else {
                let k = ease_in_out_sine((raw - 0.5) * 2.0);
                TransitionComposite {
                    from: None,
                    to: Some(full(1.0)),
                    overlay_color: Some((rgb, 1.0 - k)),
                }
            }
        }
        SceneTransitionKind::Slide => {
            let p = ease_in_out_sine(raw);
            let w = stage.width();
            let h = stage.height();
            let (dx, dy) = match direction {
                1 => (w, 0.0),  // Right
                2 => (0.0, -h), // Up
                3 => (0.0, h),  // Down
                _ => (-w, 0.0), // Left
            };
            TransitionComposite {
                from: Some(TransitionLayerDraw {
                    rect: stage.translate(Vec2::new(dx * p, dy * p)),
                    uv: full_uv,
                    alpha: 1.0,
                }),
                to: Some(TransitionLayerDraw {
                    rect: stage.translate(Vec2::new(dx * (p - 1.0), dy * (p - 1.0))),
                    uv: full_uv,
                    alpha: 1.0,
                }),
                overlay_color: None,
            }
        }
        SceneTransitionKind::Swipe => {
            let p = ease_in_out_sine(raw);
            let w = stage.width();
            let h = stage.height();
            let to = if p > 0.0005 {
                let (rect, uv) = match direction {
                    1 => (
                        // Right: reveal left -> right
                        Rect::from_min_max(stage.min, Pos2::new(stage.min.x + w * p, stage.max.y)),
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(p, 1.0)),
                    ),
                    2 => (
                        // Up: reveal bottom -> top
                        Rect::from_min_max(Pos2::new(stage.min.x, stage.max.y - h * p), stage.max),
                        Rect::from_min_max(Pos2::new(0.0, 1.0 - p), Pos2::new(1.0, 1.0)),
                    ),
                    3 => (
                        // Down: reveal top -> bottom
                        Rect::from_min_max(stage.min, Pos2::new(stage.max.x, stage.min.y + h * p)),
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, p)),
                    ),
                    _ => (
                        // Left: reveal right -> left
                        Rect::from_min_max(Pos2::new(stage.max.x - w * p, stage.min.y), stage.max),
                        Rect::from_min_max(Pos2::new(1.0 - p, 0.0), Pos2::new(1.0, 1.0)),
                    ),
                };
                Some(TransitionLayerDraw {
                    rect,
                    uv,
                    alpha: 1.0,
                })
            } else {
                None
            };
            TransitionComposite {
                from: Some(full(1.0)),
                to,
                overlay_color: None,
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CanvasZoomMode {
    ScaleToWindow,
    Manual(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragHandle {
    MoveInside,
    TopLeft,
    Top,
    TopRight,
    Left,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

pub fn compute_stage_rect(viewport: Rect, canvas_w: f32, canvas_h: f32) -> Rect {
    let pad = 14.0_f32;
    let avail_w = (viewport.width() - pad * 2.0).max(64.0);
    let avail_h = (viewport.height() - pad * 2.0).max(64.0);
    let scale = (avail_w / canvas_w.max(1.0)).min(avail_h / canvas_h.max(1.0));
    let stage_w = canvas_w * scale;
    let stage_h = canvas_h * scale;
    let center = viewport.center();
    Rect::from_center_size(center, Vec2::new(stage_w, stage_h))
}

fn valid_pixel_scale(pixels_per_point: f32) -> f32 {
    if pixels_per_point.is_finite() && pixels_per_point > 0.0 {
        pixels_per_point
    } else {
        1.0
    }
}

pub fn snap_rect_to_physical_pixels(rect: Rect, pixels_per_point: f32) -> (Rect, (u32, u32)) {
    let ppp = valid_pixel_scale(pixels_per_point);
    // Rounding both edges independently adds a pixel when a panned stage
    // straddles zero and the edges land on opposite half pixels.
    let origin = (rect.min * ppp).round();
    let size = (rect.size() * ppp).round().max(Vec2::splat(1.0));
    let snapped = Rect::from_min_max(origin / ppp, (origin + size) / ppp);
    (snapped, (size.x as u32, size.y as u32))
}

#[cfg(test)]
pub fn compute_physical_stage_rect(
    viewport: Rect,
    canvas_w: f32,
    canvas_h: f32,
    pixels_per_point: f32,
) -> (Rect, (u32, u32)) {
    let raw = compute_stage_rect(viewport, canvas_w, canvas_h);
    snap_rect_to_physical_pixels(raw, pixels_per_point)
}

pub fn compute_zoomed_stage_rect(
    viewport: Rect,
    canvas_w: f32,
    canvas_h: f32,
    zoom: CanvasZoomMode,
    pan: Vec2,
    pixels_per_point: f32,
) -> (Rect, (u32, u32), f32) {
    let cw = canvas_w.max(1.0);
    let ch = canvas_h.max(1.0);
    // Zoom is a ratio of physical pixels, not egui points. At 125% Windows
    // scaling, 100% must still map each canvas pixel to one display pixel.
    let ppp = valid_pixel_scale(pixels_per_point);
    let (raw, scale) = match zoom {
        CanvasZoomMode::ScaleToWindow => {
            let r = compute_stage_rect(viewport, cw, ch);
            let s = (r.width() * ppp / cw).clamp(0.05, 4.0);
            (r, s)
        }
        CanvasZoomMode::Manual(z) => {
            let s = if z.is_finite() {
                z.clamp(0.15, 3.0)
            } else {
                1.0
            };
            let stage_w = cw * s / ppp;
            let stage_h = ch * s / ppp;
            let center = viewport.center() + pan;
            (
                Rect::from_center_size(center, Vec2::new(stage_w, stage_h)),
                s,
            )
        }
    };
    let (snapped, phys) = snap_rect_to_physical_pixels(raw, pixels_per_point);
    (snapped, phys, scale)
}

/// Axis-aligned affine transform a parent Group/NestedScene header applies
/// to its children: `canvas = offset + scale * child`, per axis. A negative
/// scale mirrors the child (parent flip) and toggles the child's flip flag.
///
/// `flatten_scene_layers` applies this for rendering/live sync; the canvas
/// editor uses the same transform (via `layer_parent_transform`) so the
/// selection box, picking, and child drags land where the child is actually
/// drawn instead of at its raw stored coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParentTransform {
    pub(crate) scale_x: f32,
    pub(crate) scale_y: f32,
    pub(crate) offset_x: f32,
    pub(crate) offset_y: f32,
}

impl ParentTransform {
    const IDENTITY: Self = Self {
        scale_x: 1.0,
        scale_y: 1.0,
        offset_x: 0.0,
        offset_y: 0.0,
    };

    fn is_identity(self) -> bool {
        self == Self::IDENTITY
    }

    /// Inverse transform: maps canvas coordinates back into the child's
    /// stored coordinates. Used to bake a child's displayed geometry into
    /// a new parent (or out of its old one) without it jumping.
    pub(crate) fn inverse(self) -> Self {
        Self {
            scale_x: 1.0 / self.scale_x,
            scale_y: 1.0 / self.scale_y,
            offset_x: -self.offset_x / self.scale_x,
            offset_y: -self.offset_y / self.scale_y,
        }
    }

    /// A drag delta measured in canvas coordinates, expressed in the
    /// child's stored coordinates (sign included: under a flipped parent,
    /// dragging right on canvas moves the stored rect left).
    pub(crate) fn canvas_delta_to_child(self, delta: Vec2) -> Vec2 {
        Vec2::new(delta.x / self.scale_x, delta.y / self.scale_y)
    }

    /// The stored-rect handle that corresponds to a canvas-space handle:
    /// a flipped parent mirrors which stored edge the canvas edge is.
    pub(crate) fn child_handle(self, handle: DragHandle) -> DragHandle {
        use DragHandle::*;
        let flip_x = self.scale_x < 0.0;
        let flip_y = self.scale_y < 0.0;
        match handle {
            MoveInside => MoveInside,
            TopLeft => match (flip_x, flip_y) {
                (false, false) => TopLeft,
                (true, false) => TopRight,
                (false, true) => BottomLeft,
                (true, true) => BottomRight,
            },
            Top => {
                if flip_y {
                    Bottom
                } else {
                    Top
                }
            }
            TopRight => match (flip_x, flip_y) {
                (false, false) => TopRight,
                (true, false) => TopLeft,
                (false, true) => BottomRight,
                (true, true) => BottomLeft,
            },
            Left => {
                if flip_x {
                    Right
                } else {
                    Left
                }
            }
            Right => {
                if flip_x {
                    Left
                } else {
                    Right
                }
            }
            BottomLeft => match (flip_x, flip_y) {
                (false, false) => BottomLeft,
                (true, false) => BottomRight,
                (false, true) => TopLeft,
                (true, true) => TopRight,
            },
            Bottom => {
                if flip_y {
                    Top
                } else {
                    Bottom
                }
            }
            BottomRight => match (flip_x, flip_y) {
                (false, false) => BottomRight,
                (true, false) => BottomLeft,
                (false, true) => TopRight,
                (true, true) => TopLeft,
            },
        }
    }

    /// `outer(inner(child))`, O(1) regardless of nesting depth.
    fn compose(outer: Self, inner: Self) -> Self {
        Self {
            scale_x: outer.scale_x * inner.scale_x,
            scale_y: outer.scale_y * inner.scale_y,
            offset_x: outer.offset_x + outer.scale_x * inner.offset_x,
            offset_y: outer.offset_y + outer.scale_y * inner.offset_y,
        }
    }

    /// Maps a rect `[left, top, right, bottom]` through the transform,
    /// normalizing corner order for mirrored axes.
    pub(crate) fn map_rect(self, rect: [f32; 4]) -> [f32; 4] {
        let x0 = self.offset_x + self.scale_x * rect[0];
        let x1 = self.offset_x + self.scale_x * rect[2];
        let y0 = self.offset_y + self.scale_y * rect[1];
        let y1 = self.offset_y + self.scale_y * rect[3];
        [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)]
    }

    pub(crate) fn apply_to_layer(self, layer: &mut ObsLayer) {
        if self.is_identity() {
            return;
        }
        let rect = self.map_rect([
            layer.x,
            layer.y,
            layer.x + layer.width,
            layer.y + layer.height,
        ]);
        layer.x = rect[0];
        layer.y = rect[1];
        layer.width = rect[2] - rect[0];
        layer.height = rect[3] - rect[1];
        if self.scale_x < 0.0 {
            layer.flip_h = !layer.flip_h;
        }
        if self.scale_y < 0.0 {
            layer.flip_v = !layer.flip_v;
        }
    }
}

/// Transform + clip rect (in the header's own scene coordinates) for one
/// Group/NestedScene header, or `None` when the header must not move or
/// clip its children at all:
///
/// - Identity headers (offset 0, size == source size, no flip) are the
///   default every in-app Group/NestedScene is created with, and children
///   already carry absolute canvas coordinates. Returning `None` keeps
///   those scenes rendering exactly as before this transform existed,
///   including children deliberately placed outside the header's default
///   1920x1080 box on a larger canvas.
/// - Degenerate headers (non-finite or non-positive size/source size) also
///   fall back to no transform instead of collapsing children to a point.
///
/// A non-identity header maps child coordinates through its rect: dragging
/// the header offsets every child by the same delta, and resizing any
/// side/corner handle scales child offsets/sizes by
/// `header_size / header_source_size` on the affected axis only, anchored
/// at the header's origin edge. The clip rect is the header rect itself, so
/// children stay inside the parent's resize box.
fn parent_header_transform(header: &ObsLayer) -> Option<(ParentTransform, [f32; 4])> {
    let finite = [
        header.x,
        header.y,
        header.width,
        header.height,
        header.source_width,
        header.source_height,
    ]
    .iter()
    .all(|v| v.is_finite());
    if !finite
        || header.width <= 0.0
        || header.height <= 0.0
        || header.source_width <= 0.0
        || header.source_height <= 0.0
    {
        return None;
    }
    if !header.flip_h
        && !header.flip_v
        && header.x == 0.0
        && header.y == 0.0
        && header.width == header.source_width
        && header.height == header.source_height
    {
        return None;
    }
    // Bound the scale so a corrupt or extreme header rect cannot produce
    // absurd child geometry for the composer or the bridge sync.
    let scale = |size: f32, source: f32, flip: bool| {
        let magnitude = (size / source).clamp(1.0 / 64.0, 64.0);
        if flip { -magnitude } else { magnitude }
    };
    let scale_x = scale(header.width, header.source_width, header.flip_h);
    let scale_y = scale(header.height, header.source_height, header.flip_v);
    let transform = ParentTransform {
        scale_x,
        scale_y,
        // Mirrored axes anchor at the far edge: child 0 lands on the
        // header's right/bottom edge, child source_size on its left/top.
        offset_x: if header.flip_h {
            header.x + header.width
        } else {
            header.x
        },
        offset_y: if header.flip_v {
            header.y + header.height
        } else {
            header.y
        },
    };
    let clip = [
        header.x,
        header.y,
        header.x + header.width,
        header.y + header.height,
    ];
    Some((transform, clip))
}

/// The transform `layer`'s Group header applies to it within its own
/// scene, or `None` for an ungrouped layer, a missing/identity header
/// (children already carry canvas coordinates), or a degenerate header —
/// exactly the cases where `flatten_scene_layers` leaves the layer's
/// stored geometry untouched.
pub fn layer_parent_transform(layers: &[ObsLayer], layer: &ObsLayer) -> Option<ParentTransform> {
    let gid = layer.group_id.as_deref()?;
    let header = layers
        .iter()
        .find(|l| l.id == gid && l.kind == LayerKind::Group)?;
    parent_header_transform(header).map(|(transform, _clip)| transform)
}

/// `layer`'s rect in canvas coordinates as actually drawn: its stored
/// rect mapped through its Group header's transform. For a Group or
/// NestedScene header this is the header's own rect (plus its own group
/// transform when the header itself is grouped). Identity/ungrouped
/// layers return their stored rect unchanged.
pub fn displayed_layer_rect(layers: &[ObsLayer], layer: &ObsLayer) -> Rect {
    let raw = [
        layer.x,
        layer.y,
        layer.x + layer.width,
        layer.y + layer.height,
    ];
    let rect = match layer_parent_transform(layers, layer) {
        Some(transform) => transform.map_rect(raw),
        None => raw,
    };
    Rect::from_min_max(Pos2::new(rect[0], rect[1]), Pos2::new(rect[2], rect[3]))
}

/// Rewrites `layer`'s stored geometry so its displayed canvas rect stays
/// exactly where it is when its parent changes from `old_header` to
/// `new_header` (`None` = ungrouped): bake the old header's transform
/// into the layer, then apply the inverse of the new header's. Without
/// this, assigning/ungrouping a child of a moved/resized/flipped group
/// makes it jump back to its raw coordinates. Identity headers are
/// no-ops, matching `flatten_scene_layers`.
pub fn reparent_layer_geometry(
    layer: &mut ObsLayer,
    old_header: Option<&ObsLayer>,
    new_header: Option<&ObsLayer>,
) {
    if let Some(transform) = old_header.and_then(parent_header_transform) {
        transform.0.apply_to_layer(layer);
    }
    if let Some(transform) = new_header.and_then(parent_header_transform) {
        transform.0.inverse().apply_to_layer(layer);
    }
}

/// Assigns `layers[pos]` to group `new_gid` (or ungroups it with `None`),
/// baking the old/new parent transforms into its stored geometry so it
/// does not jump on canvas. Does not reorder; callers run
/// `normalize_group_layer_positions` as before. Returns false (changing
/// nothing) for a Group layer or a missing target group.
pub fn assign_layer_to_group(layers: &mut [ObsLayer], pos: usize, new_gid: Option<String>) -> bool {
    let Some(layer) = layers.get(pos) else {
        return false;
    };
    if layer.kind == LayerKind::Group || layer.group_id == new_gid {
        return layer.kind != LayerKind::Group;
    }
    let header_of = |gid: &Option<String>| {
        gid.as_deref().and_then(|gid| {
            layers
                .iter()
                .find(|l| l.id == gid && l.kind == LayerKind::Group)
                .cloned()
        })
    };
    if new_gid.is_some() && header_of(&new_gid).is_none() {
        return false;
    }
    let old_header = header_of(&layers[pos].group_id.clone());
    let new_header = header_of(&new_gid);
    reparent_layer_geometry(&mut layers[pos], old_header.as_ref(), new_header.as_ref());
    layers[pos].group_id = new_gid;
    true
}

/// Ungroups every child of group `gid`, baking the header's transform
/// into each child so none of them jump when the header goes away.
/// The header itself is left in place for the caller to remove.
pub fn ungroup_layers(layers: &mut [ObsLayer], gid: &str) {
    let Some(header) = layers
        .iter()
        .find(|l| l.id == gid && l.kind == LayerKind::Group)
        .cloned()
    else {
        return;
    };
    for layer in layers.iter_mut() {
        if layer.group_id.as_deref() == Some(gid) {
            reparent_layer_geometry(layer, Some(&header), None);
            layer.group_id = None;
        }
    }
}

fn intersect_clip(a: Option<[f32; 4]>, b: Option<[f32; 4]>) -> Option<[f32; 4]> {
    match (a, b) {
        (Some(a), Some(b)) => Some([
            a[0].max(b[0]),
            a[1].max(b[1]),
            a[2].min(b[2]),
            a[3].min(b[3]),
        ]),
        (Some(a), None) => Some(a),
        (None, b) => b,
    }
}

/// Flattens a scene's layers for rendering and MediaSDK sync:
/// expands NestedScene references (cycle-safe, max depth 4), applies parent
/// Group visibility onto member layers, omits non-renderable Group headers,
/// and applies each non-identity Group/NestedScene header's transform to
/// its children (drag offsets them, per-side/corner resize scales them),
/// recording the intersected parent clip rect on each flattened child for
/// the local preview composer. Identity headers change nothing, so scenes
/// that never moved/resized a parent render exactly as before.
pub fn flatten_scene_layers(scenes: &[ObsScene], scene_idx: usize) -> Vec<ObsLayer> {
    #[allow(clippy::too_many_arguments)]
    fn visit(
        scenes: &[ObsScene],
        scene_idx: usize,
        parent_visible: bool,
        transform: ParentTransform,
        clip: Option<[f32; 4]>,
        id_prefix: &str,
        visited: &mut HashSet<String>,
        depth: usize,
        out: &mut Vec<ObsLayer>,
    ) {
        if depth > 4 {
            return;
        }
        let Some(scene) = scenes.get(scene_idx) else {
            return;
        };
        if !visited.insert(scene.id.clone()) {
            return;
        }
        let mut groups: std::collections::HashMap<&str, &ObsLayer> =
            std::collections::HashMap::new();
        for layer in &scene.layers {
            if layer.kind == LayerKind::Group {
                groups.insert(layer.id.as_str(), layer);
            }
        }
        for layer in &scene.layers {
            if layer.kind == LayerKind::Group {
                continue;
            }
            let group = layer
                .group_id
                .as_deref()
                .and_then(|gid| groups.get(gid).copied());
            let group_vis = group.map_or(true, |g| g.visible);
            let effective_vis = parent_visible && group_vis && layer.visible;
            // The group header lives in this scene's coordinates; its clip
            // rect must be mapped through the outer transform into canvas
            // coordinates before intersecting with the outer clip.
            let (effective_transform, effective_clip) =
                match group.and_then(parent_header_transform) {
                    Some((group_transform, group_clip)) => (
                        ParentTransform::compose(transform, group_transform),
                        intersect_clip(clip, Some(transform.map_rect(group_clip))),
                    ),
                    None => (transform, clip),
                };
            if layer.kind == LayerKind::NestedScene {
                if let Some(target_idx) = scenes.iter().position(|s| s.id == layer.nested_scene_id)
                {
                    let nested_prefix = if id_prefix.is_empty() {
                        format!("{}_", layer.id)
                    } else {
                        format!("{id_prefix}{}_", layer.id)
                    };
                    let (nested_transform, nested_clip) = match parent_header_transform(layer) {
                        Some((header_transform, header_clip)) => (
                            ParentTransform::compose(effective_transform, header_transform),
                            intersect_clip(
                                effective_clip,
                                Some(effective_transform.map_rect(header_clip)),
                            ),
                        ),
                        None => (effective_transform, effective_clip),
                    };
                    visit(
                        scenes,
                        target_idx,
                        effective_vis,
                        nested_transform,
                        nested_clip,
                        &nested_prefix,
                        visited,
                        depth + 1,
                        out,
                    );
                }
                continue;
            }
            let mut resolved = layer.clone();
            if !id_prefix.is_empty() {
                resolved.id = format!("{id_prefix}{}", resolved.id);
            }
            resolved.visible = effective_vis;
            effective_transform.apply_to_layer(&mut resolved);
            // Always overwrite: a stale clip on a saved layer must never
            // leak into rendering; only the composed parent clip counts.
            resolved.parent_clip = effective_clip;
            if resolved.kind == LayerKind::ImageSlideshow
                && let Some(p) = resolved
                    .slideshow_paths
                    .get(resolved.slideshow_index)
                    .or_else(|| resolved.slideshow_paths.first())
            {
                resolved.image_path = p.clone();
            }
            out.push(resolved);
        }
        visited.remove(&scene.id);
    }

    let mut out = Vec::new();
    let mut visited = HashSet::new();
    visit(
        scenes,
        scene_idx,
        true,
        ParentTransform::IDENTITY,
        None,
        "",
        &mut visited,
        0,
        &mut out,
    );
    out
}

pub fn canvas_to_screen_rect(
    stage_rect: Rect,
    canvas_w: f32,
    canvas_h: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) -> Rect {
    let sx = stage_rect.width() / canvas_w.max(1.0);
    let sy = stage_rect.height() / canvas_h.max(1.0);
    let min = Pos2::new(stage_rect.min.x + x * sx, stage_rect.min.y + y * sy);
    let max = Pos2::new(min.x + w * sx, min.y + h * sy);
    Rect::from_min_max(min, max)
}

/// Approximate viewer safe area for a portrait TikTok LIVE canvas, in
/// canvas coordinates. The stream itself is NOT cropped — preview and
/// live output share the exact same canvas geometry — but the TikTok
/// phone UI covers the edges on the viewer's screen: host/title bar on
/// top, comments + input + gift bar across the bottom, and the action
/// button rail on the right. Overlay content kept inside this rect
/// stays fully visible to viewers; content outside it may be covered.
pub fn tiktok_safe_area_rect(canvas_w: f32, canvas_h: f32) -> Rect {
    let cw = canvas_w.max(1.0);
    let ch = canvas_h.max(1.0);
    Rect::from_min_max(
        Pos2::new(cw * 0.04, ch * 0.12),
        Pos2::new(cw * 0.84, ch * 0.70),
    )
}

pub fn handle_positions(layer_screen_rect: Rect) -> [(DragHandle, Pos2); 8] {
    let r = layer_screen_rect;
    let cx = r.center().x;
    let cy = r.center().y;
    [
        (DragHandle::TopLeft, r.left_top()),
        (DragHandle::Top, Pos2::new(cx, r.top())),
        (DragHandle::TopRight, r.right_top()),
        (DragHandle::Left, Pos2::new(r.left(), cy)),
        (DragHandle::Right, Pos2::new(r.right(), cy)),
        (DragHandle::BottomLeft, r.left_bottom()),
        (DragHandle::Bottom, Pos2::new(cx, r.bottom())),
        (DragHandle::BottomRight, r.right_bottom()),
    ]
}

pub fn hit_test_handles(layer_screen_rect: Rect, pos: Pos2, radius: f32) -> Option<DragHandle> {
    for (h, p) in handle_positions(layer_screen_rect) {
        if p.distance(pos) <= radius {
            return Some(h);
        }
    }
    if layer_screen_rect.contains(pos) {
        return Some(DragHandle::MoveInside);
    }
    None
}

/// Pure canvas-space rectangle math for one resize-handle drag step.
///
/// Free mode (`preserve_aspect == false`, the default): only the edge(s) the
/// handle belongs to move, by exactly `delta_canvas`. An edge handle moves
/// that one edge (dragging `Bottom` changes only the bottom edge; x, width
/// and the top edge stay put), and a corner handle moves its two edges while
/// the opposite corner stays anchored. The dragged edge stops at
/// `min_size` instead of crossing the opposite edge.
///
/// Aspect-locked mode (`preserve_aspect == true`, only when the layer's
/// "Lock aspect ratio" toggle is on or Shift is held for a temporary lock):
/// the rectangle scales proportionally, anchored at the opposite edge/corner
/// (for edge handles the perpendicular start edge stays fixed, as before).
pub fn resize_rect_by_handle(
    rect: Rect,
    handle: DragHandle,
    delta_canvas: Vec2,
    min_size: Vec2,
    preserve_aspect: bool,
) -> Rect {
    use DragHandle::*;
    if !delta_canvas.x.is_finite() || !delta_canvas.y.is_finite() {
        return rect;
    }
    if handle == MoveInside {
        return rect.translate(delta_canvas);
    }
    let min_w = if min_size.x.is_finite() {
        min_size.x.max(0.0)
    } else {
        0.0
    };
    let min_h = if min_size.y.is_finite() {
        min_size.y.max(0.0)
    } else {
        0.0
    };
    let drags_left = matches!(handle, Left | TopLeft | BottomLeft);
    let drags_right = matches!(handle, Right | TopRight | BottomRight);
    let drags_top = matches!(handle, Top | TopLeft | TopRight);
    let drags_bottom = matches!(handle, Bottom | BottomLeft | BottomRight);

    if preserve_aspect {
        let (w, h) = (rect.width(), rect.height());
        if w <= 0.0 || h <= 0.0 {
            return rect;
        }
        let dw = if drags_left {
            -delta_canvas.x
        } else if drags_right {
            delta_canvas.x
        } else {
            0.0
        };
        let dh = if drags_top {
            -delta_canvas.y
        } else if drags_bottom {
            delta_canvas.y
        } else {
            0.0
        };
        if dw == 0.0 && dh == 0.0 {
            return rect;
        }
        let dx = dw / w;
        let dy = dh / h;
        let scale = 1.0 + if dx.abs() >= dy.abs() { dx } else { dy };
        // Never shrink either dimension below its minimum.
        let min_scale = (min_w / w).max(min_h / h);
        let scale = scale.max(min_scale);
        let size = Vec2::new(w * scale, h * scale);
        let min = Pos2::new(
            if drags_left {
                rect.right() - size.x
            } else {
                rect.left()
            },
            if drags_top {
                rect.bottom() - size.y
            } else {
                rect.top()
            },
        );
        return Rect::from_min_size(min, size);
    }

    let mut min = rect.min;
    let mut max = rect.max;
    if drags_left {
        min.x = (min.x + delta_canvas.x).min(max.x - min_w);
    } else if drags_right {
        max.x = (max.x + delta_canvas.x).max(min.x + min_w);
    }
    if drags_top {
        min.y = (min.y + delta_canvas.y).min(max.y - min_h);
    } else if drags_bottom {
        max.y = (max.y + delta_canvas.y).max(min.y + min_h);
    }
    Rect::from_min_max(min, max)
}

pub fn apply_handle_drag(
    layer: &mut ObsLayer,
    handle: DragHandle,
    delta_canvas: Vec2,
    canvas_w: f32,
    canvas_h: f32,
    snap_threshold: f32,
) {
    if !layer.allows_drag(handle) {
        return;
    }
    if handle == DragHandle::MoveInside {
        layer.x += delta_canvas.x;
        layer.y += delta_canvas.y;
        snap_layer_to_guides(layer, canvas_w, canvas_h, snap_threshold);
        return;
    }
    // One-sided resize by default; proportional only under the layer's
    // aspect-ratio lock (the scratch layer carries a temporary Shift lock).
    let rect = Rect::from_min_size(
        Pos2::new(layer.x, layer.y),
        Vec2::new(layer.width, layer.height),
    );
    let min_dim = layer.kind.min_display_size();
    let resized = resize_rect_by_handle(
        rect,
        handle,
        delta_canvas,
        Vec2::splat(min_dim),
        layer.ratio_locked,
    );
    layer.x = resized.min.x;
    layer.y = resized.min.y;
    layer.width = resized.width();
    layer.height = resized.height();
}

/// Canvas-space guide lines a layer snapped to: `x` is a vertical line, `y` a horizontal one.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SnapGuides {
    pub x: Option<f32>,
    pub y: Option<f32>,
}

pub fn snap_layer_to_guides(
    layer: &mut ObsLayer,
    canvas_w: f32,
    canvas_h: f32,
    threshold: f32,
) -> SnapGuides {
    let mut guides = SnapGuides::default();
    if layer.locked || threshold <= 0.0 {
        return guides;
    }
    if layer.x.abs() <= threshold {
        layer.x = 0.0;
        guides.x = Some(0.0);
    } else if (layer.x + layer.width - canvas_w).abs() <= threshold {
        layer.x = canvas_w - layer.width;
        guides.x = Some(canvas_w);
    } else if ((layer.x + layer.width * 0.5) - canvas_w * 0.5).abs() <= threshold {
        layer.x = (canvas_w - layer.width) * 0.5;
        guides.x = Some(canvas_w * 0.5);
    }

    if layer.y.abs() <= threshold {
        layer.y = 0.0;
        guides.y = Some(0.0);
    } else if (layer.y + layer.height - canvas_h).abs() <= threshold {
        layer.y = canvas_h - layer.height;
        guides.y = Some(canvas_h);
    } else if ((layer.y + layer.height * 0.5) - canvas_h * 0.5).abs() <= threshold {
        layer.y = (canvas_h - layer.height) * 0.5;
        guides.y = Some(canvas_h * 0.5);
    }
    guides
}

/// Canvas handle resize rule: free one-sided resize by default (only the
/// dragged edge/corner moves); holding `Shift` applies a temporary
/// aspect-ratio lock for that drag. A layer whose persistent "Lock aspect
/// ratio" toggle (`ratio_locked`) is on stays proportional either way; see
/// `apply_drag_step`.
pub fn canvas_resize_preserves_aspect(shift_held: bool) -> bool {
    shift_held
}

/// One drag frame. `raw` accumulates the unsnapped geometry so slow drags can leave a snap
/// line; `target` receives the raw geometry and is then snapped when moving.
pub fn apply_drag_step(
    raw: &mut ObsLayer,
    target: &mut ObsLayer,
    handle: DragHandle,
    delta_canvas: Vec2,
    canvas: Vec2,
    snap_threshold: f32,
    preserve_aspect: bool,
) -> SnapGuides {
    let (canvas_w, canvas_h) = (canvas.x, canvas.y);
    if !target.allows_drag(handle) {
        return SnapGuides::default();
    }
    raw.locked = target.locked;
    // Only the scratch layer carries the canvas aspect constraint, so the
    // temporary Shift lock never mutates the persistent `target.ratio_locked`
    // toggle. The toggle itself still forces proportional resizing.
    raw.ratio_locked = preserve_aspect || target.ratio_locked;
    apply_handle_drag(raw, handle, delta_canvas, canvas_w, canvas_h, 0.0);
    if !target.locked {
        target.x = raw.x;
        target.y = raw.y;
    }
    target.width = raw.width;
    target.height = raw.height;
    if handle == DragHandle::MoveInside {
        snap_layer_to_guides(target, canvas_w, canvas_h, snap_threshold)
    } else {
        SnapGuides::default()
    }
}

pub fn nudge_layer(layer: &mut ObsLayer, dir_x: i32, dir_y: i32, fast: bool) {
    if layer.locked {
        return;
    }
    let step = if fast { 10.0 } else { 1.0 };
    layer.x += dir_x.signum() as f32 * step;
    layer.y += dir_y.signum() as f32 * step;
}

pub fn duplicate_layer(src: &ObsLayer, new_id: String) -> ObsLayer {
    let mut copy = src.clone();
    // A flattened render copy carries a parent clip; a duplicated profile
    // layer must not inherit that transient clip.
    copy.parent_clip = None;
    copy.id = new_id;
    copy.name = format!("{} Copy", layer_display_name(&src.name));
    copy.x += 20.0;
    copy.y += 20.0;
    copy.locked = false;
    copy
}

/// Strips a trailing " (1920x1080)" size suffix that device labels carry.
pub fn layer_display_name(name: &str) -> &str {
    let trimmed = name.trim_end();
    if let Some(open) = trimmed.rfind(" (")
        && let Some(inner) = trimmed[open + 2..].strip_suffix(')')
        && let Some((w, h)) = inner.split_once('x')
        && !w.is_empty()
        && !h.is_empty()
        && w.bytes().all(|b| b.is_ascii_digit())
        && h.bytes().all(|b| b.is_ascii_digit())
    {
        return &trimmed[..open];
    }
    trimmed
}

/// Sources list shows layers top-most first. Maps a drop slot in that display order
/// (0 = above the first row, len = below the last) to the final index in bottom-to-top order.
#[cfg(test)]
pub fn display_slot_to_layer_index(from_index: usize, slot: usize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let from_disp = len - 1 - from_index.min(len - 1);
    let slot = slot.min(len);
    let final_disp = if slot > from_disp { slot - 1 } else { slot };
    len - 1 - final_disp.min(len - 1)
}

pub fn move_item<T>(items: &mut Vec<T>, from: usize, to: usize) -> bool {
    if from >= items.len() || to >= items.len() || from == to {
        return false;
    }
    let item = items.remove(from);
    items.insert(to, item);
    true
}

pub fn should_fill_new_game_layer(
    source_w: f32,
    source_h: f32,
    canvas_w: f32,
    canvas_h: f32,
) -> bool {
    if !source_w.is_finite()
        || !source_h.is_finite()
        || !canvas_w.is_finite()
        || !canvas_h.is_finite()
        || source_w <= 0.0
        || source_h <= 0.0
        || canvas_w <= 0.0
        || canvas_h <= 0.0
    {
        return false;
    }
    let src_aspect = source_w / source_h;
    let canvas_aspect = canvas_w / canvas_h;
    ((src_aspect - canvas_aspect).abs() / canvas_aspect) <= FILL_UNCROPPED_ASPECT_TOLERANCE + 1e-6
}

pub fn parse_synced_layers(raw: &Value) -> Vec<SyncedLayerInfo> {
    let Some(arr) = raw.get("layers").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let id = item["id"].as_str().unwrap_or("").trim();
        let w = item["sourceWidth"].as_f64().unwrap_or(0.0) as f32;
        let h = item["sourceHeight"].as_f64().unwrap_or(0.0) as f32;
        if id.is_empty() || !w.is_finite() || !h.is_finite() || w < 16.0 || h < 16.0 {
            continue;
        }
        let method = item["method"].as_str().unwrap_or("").trim().to_string();
        out.push(SyncedLayerInfo {
            id: id.to_string(),
            preview_hwnd: item["previewHwnd"]
                .as_str()
                .and_then(|s| s.parse().ok())
                .filter(|&h| h != 0),
            source_width: w,
            source_height: h,
            method,
        });
    }
    out
}

/// Crop edges are authored as fractions of the profile source size
/// (the local preview and the bridge both map them by ratio), so when
/// the live source size changes — window resized, DPI change, frame
/// vs client size — the crop must scale with it or the crop window
/// silently changes size/position against the real texture.
fn rescale_crop_for_source_change(layer: &mut ObsLayer, old_w: f32, old_h: f32) {
    if old_w < 16.0 || old_h < 16.0 || layer.source_width < 16.0 || layer.source_height < 16.0 {
        return;
    }
    let ratio_x = layer.source_width / old_w;
    let ratio_y = layer.source_height / old_h;
    if (ratio_x - 1.0).abs() < f32::EPSILON && (ratio_y - 1.0).abs() < f32::EPSILON {
        return;
    }
    let edge = |v: f32, ratio: f32| {
        if v.is_finite() {
            (v.max(0.0) * ratio).max(0.0)
        } else {
            0.0
        }
    };
    layer.crop_left = edge(layer.crop_left, ratio_x);
    layer.crop_right = edge(layer.crop_right, ratio_x);
    layer.crop_top = edge(layer.crop_top, ratio_y);
    layer.crop_bottom = edge(layer.crop_bottom, ratio_y);
}

pub fn apply_synced_layer_sizes(
    layers: &mut [ObsLayer],
    synced: &[SyncedLayerInfo],
    just_added: &mut HashSet<String>,
    canvas_w: f32,
    canvas_h: f32,
) -> Vec<ObsLayer> {
    let mut updated = Vec::new();
    for info in synced {
        let Some(layer) = layers.iter_mut().find(|l| l.id == info.id) else {
            continue;
        };
        let size_changed = (layer.source_width - info.source_width).abs() > 0.5
            || (layer.source_height - info.source_height).abs() > 0.5;
        let prev_geom = (
            layer.x,
            layer.y,
            layer.width,
            layer.height,
            layer.crop_left,
            layer.crop_top,
            layer.crop_right,
            layer.crop_bottom,
        );
        let (old_source_w, old_source_h) = (layer.source_width, layer.source_height);
        layer.source_width = info.source_width;
        layer.source_height = info.source_height;
        if size_changed {
            rescale_crop_for_source_change(layer, old_source_w, old_source_h);
        }

        let was_just_added = just_added.remove(&layer.id);
        if size_changed && layer.can_refit_media(canvas_w, canvas_h) {
            layer.fit_to_canvas(canvas_w, canvas_h);
        } else if was_just_added
            && matches!(
                layer.kind,
                LayerKind::Game | LayerKind::Window | LayerKind::Monitor
            )
        {
            layer.apply_default_framing(canvas_w, canvas_h);
        }

        let new_geom = (
            layer.x,
            layer.y,
            layer.width,
            layer.height,
            layer.crop_left,
            layer.crop_top,
            layer.crop_right,
            layer.crop_bottom,
        );
        if size_changed || new_geom != prev_geom {
            updated.push(layer.clone());
        }
    }
    updated
}

/// Applies a live source resolution update (e.g. Minecraft resizing 854x480 -> 1920x1009 -> 1920x1080)
/// while keeping Fit/Fill full-canvas framing aligned and leaving custom PiP placements untouched.
/// Returns `(source_changed, geometry_changed)`.
pub fn apply_runtime_layer_resize(
    layer: &mut ObsLayer,
    new_source_w: f32,
    new_source_h: f32,
    canvas_w: f32,
    canvas_h: f32,
) -> (bool, bool) {
    if !new_source_w.is_finite()
        || !new_source_h.is_finite()
        || new_source_w < 16.0
        || new_source_h < 16.0
    {
        return (false, false);
    }
    let source_changed = (layer.source_width - new_source_w).abs() > 1.5
        || (layer.source_height - new_source_h).abs() > 1.5;
    if !source_changed {
        return (false, false);
    }

    let cw = canvas_w.max(16.0);
    let ch = canvas_h.max(16.0);
    let has_crop = layer.crop_left > 0.5
        || layer.crop_top > 0.5
        || layer.crop_right > 0.5
        || layer.crop_bottom > 0.5;
    let old_src_aspect = layer.source_width.max(16.0) / layer.source_height.max(16.0);
    let canvas_aspect = cw / ch;
    let was_cropped_fill = has_crop
        && layer.x.abs() <= 2.5
        && layer.y.abs() <= 2.5
        && (layer.width - cw).abs() <= 2.5
        && (layer.height - ch).abs() <= 2.5
        && (layer.crop_left - layer.crop_right).abs() <= 2.0
        && (layer.crop_top - layer.crop_bottom).abs() <= 2.0;
    let was_uncropped_fill = !has_crop
        && layer.x.abs() <= 0.5
        && layer.y.abs() <= 0.5
        && (layer.width - cw).abs() <= 0.5
        && (layer.height - ch).abs() <= 0.5
        && ((old_src_aspect - canvas_aspect).abs() / canvas_aspect) > 0.005;
    let was_fill = was_cropped_fill || was_uncropped_fill;
    // A centered custom box can span one canvas edge without being an auto-fit transform.
    let old_fit_scale = (cw / layer.source_width.max(16.0)).min(ch / layer.source_height.max(16.0));
    let old_fit_width = (layer.source_width.max(16.0) * old_fit_scale).round();
    let old_fit_height = (layer.source_height.max(16.0) * old_fit_scale).round();
    let was_fit = !has_crop
        && (layer.width - old_fit_width).abs() <= 3.0
        && (layer.height - old_fit_height).abs() <= 3.0
        && (((cw - layer.width) * 0.5 - layer.x).abs() <= 3.0)
        && (((ch - layer.height) * 0.5 - layer.y).abs() <= 3.0);

    let prev_geom = (
        layer.x,
        layer.y,
        layer.width,
        layer.height,
        layer.crop_left,
        layer.crop_top,
        layer.crop_right,
        layer.crop_bottom,
    );

    let old_landscape = layer.source_width > layer.source_height;
    let mut new_landscape = new_source_w > new_source_h;
    if (new_source_w - new_source_h).abs() <= 1.0 {
        new_landscape = old_landscape;
    }
    let mobile_cast_rotated = layer.kind == LayerKind::MobileCast && old_landscape != new_landscape;

    let (old_source_w, old_source_h) = (layer.source_width, layer.source_height);
    layer.source_width = new_source_w;
    layer.source_height = new_source_h;
    rescale_crop_for_source_change(layer, old_source_w, old_source_h);

    // A native media size can arrive after sync. Never infer Fill from a
    // placeholder size or turn a browser viewport into a cropped source.
    let capture = !matches!(layer.kind, LayerKind::Media | LayerKind::Browser);
    if mobile_cast_rotated {
        let canvas_landscape = cw > ch;
        if was_fill && new_landscape == canvas_landscape {
            layer.fill_to_canvas(cw, ch);
        } else {
            layer.fit_to_canvas(cw, ch);
        }
    } else if capture && was_fill {
        layer.fill_to_canvas(cw, ch);
    } else if (capture && was_fit) || layer.can_refit_media(cw, ch) {
        layer.fit_to_canvas(cw, ch);
    } else {
        let max_h_crop = (new_source_w - 16.0).max(0.0);
        let max_v_crop = (new_source_h - 16.0).max(0.0);
        layer.crop_left = layer.crop_left.clamp(0.0, max_h_crop);
        layer.crop_right = layer
            .crop_right
            .clamp(0.0, (max_h_crop - layer.crop_left).max(0.0));
        layer.crop_top = layer.crop_top.clamp(0.0, max_v_crop);
        layer.crop_bottom = layer
            .crop_bottom
            .clamp(0.0, (max_v_crop - layer.crop_top).max(0.0));
    }

    let new_geom = (
        layer.x,
        layer.y,
        layer.width,
        layer.height,
        layer.crop_left,
        layer.crop_top,
        layer.crop_right,
        layer.crop_bottom,
    );
    (true, new_geom != prev_geom)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_overlay_geometry_is_identical_for_preview_and_live() {
        // Acceptance: an overlay flush with the canvas edge must reach
        // the live output uncropped. Preview paints the layer box scaled
        // from canvas coords; the live bridge JSON carries the same box
        // verbatim and the stream size equals the canvas size, so both
        // paths describe the identical rect.
        let layer = ObsLayer {
            kind: LayerKind::Browser,
            x: 0.0,
            y: 0.0,
            width: 720.0,
            height: 1280.0,
            source_width: 720.0,
            source_height: 1280.0,
            ..ObsLayer::default()
        };
        let json = layer.to_bridge_json();
        assert_eq!(json["x"], 0.0);
        assert_eq!(json["y"], 0.0);
        assert_eq!(json["width"], 720.0);
        assert_eq!(json["height"], 1280.0);
        assert_eq!(json["cropLeft"], 0.0);
        assert_eq!(json["cropRight"], 0.0);
        // Preview: full-canvas layer maps exactly onto the stage rect.
        let stage = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(360.0, 640.0));
        let shown = canvas_to_screen_rect(stage, 720.0, 1280.0, 0.0, 0.0, 720.0, 1280.0);
        assert_eq!(shown, stage);
        // Bottom-edge overlay (alert bar) ends exactly at canvas bottom.
        let bar = canvas_to_screen_rect(stage, 720.0, 1280.0, 0.0, 1120.0, 720.0, 160.0);
        assert_eq!(bar.max.y, stage.max.y);
        assert_eq!(bar.min.x, stage.min.x);
        assert_eq!(bar.max.x, stage.max.x);
    }

    #[test]
    fn tiktok_safe_area_keeps_overlay_clear_of_viewer_ui() {
        let safe = tiktok_safe_area_rect(720.0, 1280.0);
        assert!((safe.left() - 28.8).abs() < 0.01);
        assert!((safe.top() - 153.6).abs() < 0.01);
        assert!((safe.right() - 604.8).abs() < 0.01);
        assert!((safe.bottom() - 896.0).abs() < 0.01);
        // Scales with the canvas, never exceeds it.
        let safe = tiktok_safe_area_rect(1080.0, 1920.0);
        assert!(safe.left() >= 0.0 && safe.top() >= 0.0);
        assert!(safe.right() <= 1080.0 && safe.bottom() <= 1920.0);
    }

    #[test]
    fn crop_rescales_when_live_source_size_changes() {
        // Custom PiP placement (not Fill/Fit): crop authored against a
        // 1536x864 logical source must keep the same fraction when the
        // live texture is 1920x1080 physical.
        let mut layer = ObsLayer {
            kind: LayerKind::Window,
            x: 588.0,
            y: -23.0,
            width: 1016.0,
            height: 1080.0,
            source_width: 1536.0,
            source_height: 864.0,
            crop_left: 384.0,
            crop_right: 384.0,
            crop_top: 54.0,
            crop_bottom: 54.0,
            ..Default::default()
        };
        let (changed, _) = apply_runtime_layer_resize(&mut layer, 1920.0, 1080.0, 1920.0, 1080.0);
        assert!(changed);
        assert_eq!(
            (
                layer.crop_left,
                layer.crop_right,
                layer.crop_top,
                layer.crop_bottom
            ),
            (480.0, 480.0, 67.5, 67.5)
        );
        // Box geometry is untouched: only the crop units followed.
        assert_eq!(
            (layer.x, layer.y, layer.width, layer.height),
            (588.0, -23.0, 1016.0, 1080.0)
        );
    }

    #[test]
    fn zoom_follow_crop_tracks_focus_and_stays_inside_existing_crop() {
        let mut layer = ObsLayer {
            kind: LayerKind::Monitor,
            source_width: 1920.0,
            source_height: 1080.0,
            crop_left: 100.0,
            crop_top: 40.0,
            crop_right: 120.0,
            crop_bottom: 60.0,
            ..ObsLayer::default()
        };
        assert_eq!(
            zoom_follow_crop(&layer, 500.0, 300.0, 2.0),
            Some((100.0, 55.0, 970.0, 535.0))
        );
        assert_eq!(
            zoom_follow_crop(&layer, 1800.0, 1000.0, 2.0),
            Some((950.0, 530.0, 120.0, 60.0))
        );
        assert_eq!(
            zoom_follow_crop(&layer, 500.0, 300.0, 4.0),
            Some((287.5, 177.5, 1207.5, 657.5))
        );
        assert_eq!(
            zoom_follow_crop(&layer, 500.0, 300.0, 1.0),
            Some((100.0, 40.0, 120.0, 60.0))
        );
        layer.kind = LayerKind::Camera;
        assert_eq!(zoom_follow_crop(&layer, 500.0, 300.0, 2.0), None);
    }

    #[test]
    fn zoom_follow_crop_centers_focus_and_clamps_at_visible_edges() {
        let layer = ObsLayer {
            kind: LayerKind::Monitor,
            source_width: 1920.0,
            source_height: 1080.0,
            ..ObsLayer::default()
        };
        // Interior focus: exact center of the zoom window on both axes,
        // for a range of scales and off-center cursor positions.
        for (focus_x, focus_y, scale) in [
            (960.0, 540.0, 2.0),
            (500.5, 300.5, 4.0),
            (1234.25, 777.75, 2.5),
            (960.0, 540.0, 1.0),
        ] {
            let (l, t, r, b) =
                zoom_follow_crop(&layer, focus_x, focus_y, scale).expect("interior zoom");
            let center_x = l + (1920.0 - l - r) / 2.0;
            let center_y = t + (1080.0 - t - b) / 2.0;
            assert!(
                (center_x - focus_x).abs() < 0.001,
                "x {center_x} != {focus_x}"
            );
            assert!(
                (center_y - focus_y).abs() < 0.001,
                "y {center_y} != {focus_y}"
            );
            assert!(((1920.0 - l - r) - 1920.0 / scale).abs() < 0.001);
            assert!(((1080.0 - t - b) - 1080.0 / scale).abs() < 0.001);
        }
        // Corner focus: window clamps flush to the corner, cursor off-center
        // by exactly half the window, never outside the source.
        assert_eq!(
            zoom_follow_crop(&layer, 0.0, 0.0, 2.0),
            Some((0.0, 0.0, 960.0, 540.0))
        );
        assert_eq!(
            zoom_follow_crop(&layer, 1920.0, 1080.0, 2.0),
            Some((960.0, 540.0, 0.0, 0.0))
        );
        // Focus outside the source is not zoomable.
        assert_eq!(zoom_follow_crop(&layer, -1.0, 540.0, 2.0), None);
        assert_eq!(zoom_follow_crop(&layer, 960.0, 1081.0, 2.0), None);
    }

    #[test]
    fn zoom_follow_crop_ignores_focus_over_cropped_away_area() {
        // Fill-style crop: only x in [420, 1500] of the source is visible.
        let mut layer = ObsLayer {
            kind: LayerKind::Monitor,
            source_width: 1920.0,
            source_height: 1080.0,
            crop_left: 420.0,
            crop_right: 420.0,
            ..ObsLayer::default()
        };
        // Cursor over the cropped-away left strip: no zoom, caller keeps the
        // unzoomed crop instead of centering on the crop edge.
        assert_eq!(zoom_follow_crop(&layer, 100.0, 540.0, 2.0), None);
        assert_eq!(zoom_follow_crop(&layer, 1800.0, 540.0, 2.0), None);
        // Cursor at the visible center stays centered; window is half the
        // visible width (1080 / 2), not half the full source width.
        let (l, t, r, b) = zoom_follow_crop(&layer, 960.0, 540.0, 2.0).expect("visible zoom");
        assert_eq!((l, t, r, b), (690.0, 270.0, 690.0, 270.0));
        // A corrupted non-finite crop edge degrades to no crop, not NaN out.
        layer.crop_left = f32::NAN;
        layer.crop_right = f32::INFINITY;
        let crop = zoom_follow_crop(&layer, 960.0, 540.0, 2.0).expect("sanitized zoom");
        assert!(
            crop.0.is_finite() && crop.1.is_finite() && crop.2.is_finite() && crop.3.is_finite()
        );
    }

    #[test]
    fn zoom_follow_flag_is_saved_but_not_forwarded_as_source_payload() {
        let mut layer = ObsLayer {
            payload: json!({"deviceId": "screen-1"}),
            ..ObsLayer::default()
        };
        layer.set_zoom_follow_enabled(true);
        layer.set_zoom_follow_scale(3.4);
        assert!(layer.zoom_follow_enabled());
        assert!((layer.zoom_follow_scale() - 3.4).abs() < 0.001);
        let persisted: ObsLayer = serde_json::from_value(
            serde_json::to_value(&layer).expect("serialize zoom-follow source"),
        )
        .expect("restore zoom-follow source");
        assert!(persisted.zoom_follow_enabled());
        assert!((persisted.zoom_follow_scale() - 3.4).abs() < 0.001);
        let bridge = layer.to_bridge_json();
        assert_eq!(bridge["zoomFollow"], true);
        assert_eq!(bridge["zoomFollowScale"], 3.4);
        assert_eq!(bridge["payload"], json!({"deviceId": "screen-1"}));
        layer.set_zoom_follow_enabled(false);
        assert!(!layer.zoom_follow_enabled());
        assert_eq!(layer.payload["deviceId"], "screen-1");
        assert_eq!(layer.payload["zoomFollowScale"], 3.4);
    }

    #[test]
    fn runtime_capture_resize_preserves_custom_full_width_layouts() {
        for kind in [
            LayerKind::Monitor,
            LayerKind::Window,
            LayerKind::Game,
            LayerKind::Camera,
        ] {
            let mut layer = ObsLayer {
                kind,
                source_width: 1440.0,
                source_height: 1080.0,
                x: 0.0,
                y: 140.0,
                width: 1920.0,
                height: 800.0,
                ..ObsLayer::default()
            };
            let original_geometry = (layer.x, layer.y, layer.width, layer.height);

            assert_eq!(
                apply_runtime_layer_resize(&mut layer, 1920.0, 1080.0, 1920.0, 1080.0),
                (true, false),
                "{kind:?}"
            );
            assert_eq!(
                (layer.x, layer.y, layer.width, layer.height),
                original_geometry,
                "{kind:?}"
            );
        }
    }

    #[test]
    fn just_added_monitor_reframes_to_live_size_inside_resize_box() {
        // Catalog guessed 1920x1080 and the layer was fit to a portrait
        // canvas; the live display is 1366x768. The box must re-fit to
        // the live aspect instead of keeping the guessed geometry.
        let mut layer = ObsLayer {
            id: "mon1".into(),
            kind: LayerKind::Monitor,
            source_width: 1920.0,
            source_height: 1080.0,
            x: 0.0,
            y: 437.0,
            width: 720.0,
            height: 405.0,
            ..ObsLayer::default()
        };
        let synced = [SyncedLayerInfo {
            id: "mon1".into(),
            preview_hwnd: None,
            source_width: 1366.0,
            source_height: 768.0,
            method: "monitor".into(),
        }];
        let mut just_added = std::collections::HashSet::from(["mon1".to_string()]);
        let updated = apply_synced_layer_sizes(
            std::slice::from_mut(&mut layer),
            &synced,
            &mut just_added,
            720.0,
            1280.0,
        );
        assert_eq!(updated.len(), 1);
        assert_eq!((layer.source_width, layer.source_height), (1366.0, 768.0));
        assert!(
            (layer.width / layer.height - 1366.0 / 768.0).abs() < 0.01,
            "box {}x{} does not match live aspect",
            layer.width,
            layer.height
        );
        assert!(layer.x >= 0.0 && layer.x + layer.width <= 720.0);
        assert!(layer.y >= 0.0 && layer.y + layer.height <= 1280.0);
    }

    #[test]
    fn text_motion_defaults_for_older_layers_and_serializes_by_name() {
        let mut stored =
            serde_json::to_value(ObsLayer::default()).expect("serialize default source");
        stored
            .as_object_mut()
            .expect("source object")
            .remove("text_motion");
        stored
            .as_object_mut()
            .expect("source object")
            .remove("text_scroll_speed");
        let old: ObsLayer = serde_json::from_value(stored).expect("deserialize old source");
        assert_eq!(old.text_motion, TextMotion::Static);
        assert_eq!(old.text_scroll_speed, DEFAULT_TEXT_SCROLL_SPEED);
        assert_eq!(
            serde_json::to_value(TextMotion::ScrollLeft).expect("serialize text motion"),
            serde_json::json!("scroll_left")
        );
    }

    #[test]
    fn resize_rect_by_handle_moves_only_the_dragged_edges() {
        // Rect (200,150)..(840,510): 640x360.
        let rect = Rect::from_min_size(Pos2::new(200.0, 150.0), Vec2::new(640.0, 360.0));
        let min = Vec2::splat(32.0);
        for (handle, delta, expected) in [
            // Edge handles move one edge only; the perpendicular cursor
            // component is ignored and the opposite edge stays anchored.
            (
                DragHandle::Bottom,
                Vec2::new(37.0, 90.0),
                (200.0, 150.0, 640.0, 450.0),
            ),
            (
                DragHandle::Top,
                Vec2::new(-37.0, -90.0),
                (200.0, 60.0, 640.0, 450.0),
            ),
            (
                DragHandle::Left,
                Vec2::new(-160.0, 55.0),
                (40.0, 150.0, 800.0, 360.0),
            ),
            (
                DragHandle::Right,
                Vec2::new(160.0, -55.0),
                (200.0, 150.0, 800.0, 360.0),
            ),
            // Corner handles move their two edges; the opposite corner
            // stays exactly in place (no scaling from the center).
            (
                DragHandle::BottomRight,
                Vec2::new(160.0, 10.0),
                (200.0, 150.0, 800.0, 370.0),
            ),
            (
                DragHandle::TopLeft,
                Vec2::new(-160.0, -20.0),
                (40.0, 130.0, 800.0, 380.0),
            ),
            (
                DragHandle::TopRight,
                Vec2::new(160.0, -30.0),
                (200.0, 120.0, 800.0, 390.0),
            ),
            (
                DragHandle::BottomLeft,
                Vec2::new(-160.0, 25.0),
                (40.0, 150.0, 800.0, 385.0),
            ),
        ] {
            let out = resize_rect_by_handle(rect, handle, delta, min, false);
            assert_eq!(
                (out.min.x, out.min.y, out.width(), out.height()),
                expected,
                "handle {handle:?}"
            );
        }
    }

    #[test]
    fn resize_rect_by_handle_stops_at_minimum_size_without_moving_opposite_edge() {
        let rect = Rect::from_min_size(Pos2::new(200.0, 150.0), Vec2::new(640.0, 360.0));
        let min = Vec2::splat(32.0);
        // Dragging Bottom far past the top edge stops at the minimum
        // height; the top edge and the width never move.
        let out = resize_rect_by_handle(
            rect,
            DragHandle::Bottom,
            Vec2::new(0.0, -1000.0),
            min,
            false,
        );
        assert_eq!(
            (out.min.x, out.min.y, out.width(), out.height()),
            (200.0, 150.0, 640.0, 32.0)
        );
        // Dragging a corner past the opposite corner stops at the minimum
        // size with the opposite corner still anchored.
        let out = resize_rect_by_handle(
            rect,
            DragHandle::TopLeft,
            Vec2::new(1000.0, 1000.0),
            min,
            false,
        );
        assert_eq!(
            (out.min.x, out.min.y, out.width(), out.height()),
            (808.0, 478.0, 32.0, 32.0)
        );
        assert_eq!(out.max, rect.max);
        // Non-finite deltas are ignored; MoveInside just translates.
        assert_eq!(
            resize_rect_by_handle(
                rect,
                DragHandle::Bottom,
                Vec2::new(f32::NAN, 10.0),
                min,
                false
            ),
            rect
        );
        assert_eq!(
            resize_rect_by_handle(
                rect,
                DragHandle::MoveInside,
                Vec2::new(5.0, -7.0),
                min,
                false
            ),
            rect.translate(Vec2::new(5.0, -7.0))
        );
    }

    #[test]
    fn resize_rect_by_handle_aspect_lock_scales_from_opposite_corner() {
        let rect = Rect::from_min_size(Pos2::new(200.0, 150.0), Vec2::new(640.0, 360.0));
        let min = Vec2::splat(32.0);
        // Locked TopLeft drag: proportional 1.25x, bottom-right anchored.
        let out = resize_rect_by_handle(
            rect,
            DragHandle::TopLeft,
            Vec2::new(-160.0, -20.0),
            min,
            true,
        );
        assert_eq!(
            (out.min.x, out.min.y, out.width(), out.height()),
            (40.0, 60.0, 800.0, 450.0)
        );
        assert_eq!(out.max, rect.max);
        // Locked Bottom drag keeps the aspect (the one case where the
        // perpendicular dimension must follow), anchored top-left.
        let out = resize_rect_by_handle(rect, DragHandle::Bottom, Vec2::new(0.0, 90.0), min, true);
        assert_eq!(
            (out.min.x, out.min.y, out.width(), out.height()),
            (200.0, 150.0, 800.0, 450.0)
        );
    }

    #[test]
    fn default_canvas_drag_step_resizes_one_side_only() {
        let canvas = Vec2::new(1920.0, 1080.0);
        for (handle, delta, expected) in [
            (
                DragHandle::Bottom,
                Vec2::new(0.0, 90.0),
                (200.0, 150.0, 640.0, 450.0),
            ),
            (
                DragHandle::Top,
                Vec2::new(0.0, -90.0),
                (200.0, 60.0, 640.0, 450.0),
            ),
            (
                DragHandle::Left,
                Vec2::new(-160.0, 0.0),
                (40.0, 150.0, 800.0, 360.0),
            ),
            (
                DragHandle::Right,
                Vec2::new(160.0, 0.0),
                (200.0, 150.0, 800.0, 360.0),
            ),
            (
                DragHandle::BottomRight,
                Vec2::new(160.0, 10.0),
                (200.0, 150.0, 800.0, 370.0),
            ),
            (
                DragHandle::TopLeft,
                Vec2::new(-160.0, -20.0),
                (40.0, 130.0, 800.0, 380.0),
            ),
        ] {
            let mut target = ObsLayer {
                kind: LayerKind::Monitor,
                x: 200.0,
                y: 150.0,
                width: 640.0,
                height: 360.0,
                ratio_locked: false,
                ..ObsLayer::default()
            };
            let mut raw = target.clone();
            apply_drag_step(
                &mut raw,
                &mut target,
                handle,
                delta,
                canvas,
                12.0,
                canvas_resize_preserves_aspect(false),
            );
            assert_eq!(
                (target.x, target.y, target.width, target.height),
                expected,
                "handle {handle:?}"
            );
            assert!(!target.ratio_locked);
        }
    }

    #[test]
    fn shift_or_ratio_lock_toggle_preserves_aspect_on_canvas_drag() {
        let canvas = Vec2::new(1920.0, 1080.0);
        // Shift held: temporary lock even though the toggle is off, and
        // the toggle itself is not mutated.
        let mut layer = ObsLayer {
            kind: LayerKind::Monitor,
            x: 100.0,
            y: 80.0,
            width: 480.0,
            height: 270.0,
            ratio_locked: false,
            ..ObsLayer::default()
        };
        let mut raw = layer.clone();
        apply_drag_step(
            &mut raw,
            &mut layer,
            DragHandle::Right,
            Vec2::new(120.0, 0.0),
            canvas,
            12.0,
            canvas_resize_preserves_aspect(true),
        );
        assert_eq!(
            (layer.x, layer.y, layer.width, layer.height),
            (100.0, 80.0, 600.0, 337.5)
        );
        assert!(!layer.ratio_locked);

        // "Lock aspect ratio" toggle on: proportional with or without
        // Shift, anchored at the opposite corner/edge.
        let mut cam = ObsLayer {
            kind: LayerKind::Camera,
            x: 200.0,
            y: 150.0,
            width: 640.0,
            height: 360.0,
            ratio_locked: true,
            ..ObsLayer::default()
        };
        let mut raw = cam.clone();
        apply_drag_step(
            &mut raw,
            &mut cam,
            DragHandle::Bottom,
            Vec2::new(0.0, 90.0),
            canvas,
            12.0,
            canvas_resize_preserves_aspect(false),
        );
        assert_eq!(
            (cam.x, cam.y, cam.width, cam.height),
            (200.0, 150.0, 800.0, 450.0)
        );
        assert!(cam.ratio_locked);

        apply_drag_step(
            &mut raw,
            &mut cam,
            DragHandle::TopLeft,
            Vec2::new(-80.0, 0.0),
            canvas,
            12.0,
            canvas_resize_preserves_aspect(true),
        );
        // 800x450 scaled by 1.1 from the anchored bottom-right (1000, 600).
        assert_eq!(
            (cam.x, cam.y, cam.width, cam.height),
            (120.0, 105.0, 880.0, 495.0)
        );
        assert!(cam.ratio_locked);
    }

    fn parent_test_layer(id: &str, kind: LayerKind, x: f32, y: f32, w: f32, h: f32) -> ObsLayer {
        ObsLayer {
            id: id.into(),
            kind,
            x,
            y,
            width: w,
            height: h,
            source_width: 1920.0,
            source_height: 1080.0,
            ..ObsLayer::default()
        }
    }

    fn geom(layer: &ObsLayer) -> (f32, f32, f32, f32) {
        (layer.x, layer.y, layer.width, layer.height)
    }

    #[test]
    fn identity_group_and_nested_headers_leave_children_exactly_as_before() {
        // Default in-app headers: 0,0 with size == source size. Children
        // keep absolute canvas coordinates, get no clip, and a child placed
        // outside the default 1920x1080 box (larger canvas) is not cut.
        let group = parent_test_layer("grp", LayerKind::Group, 0.0, 0.0, 1920.0, 1080.0);
        let mut grouped =
            parent_test_layer("grouped", LayerKind::Image, 2100.0, 1200.0, 300.0, 200.0);
        grouped.group_id = Some("grp".into());
        let mut nested =
            parent_test_layer("nest", LayerKind::NestedScene, 0.0, 0.0, 1920.0, 1080.0);
        nested.nested_scene_id = "sub".into();
        let sub_child =
            parent_test_layer("sub_child", LayerKind::Image, 2100.0, 1200.0, 300.0, 200.0);
        let scenes = vec![
            ObsScene {
                id: "main".into(),
                name: "Main".into(),
                layers: vec![grouped, group, nested],
            },
            ObsScene {
                id: "sub".into(),
                name: "Sub".into(),
                layers: vec![sub_child],
            },
        ];
        let flat = flatten_scene_layers(&scenes, 0);
        assert_eq!(flat.len(), 2);
        for layer in &flat {
            assert_eq!(geom(layer), (2100.0, 1200.0, 300.0, 200.0), "{}", layer.id);
            assert_eq!(layer.parent_clip, None, "{}", layer.id);
        }
    }

    #[test]
    fn dragging_a_group_header_offsets_every_child_by_the_same_delta() {
        let group = parent_test_layer("grp", LayerKind::Group, 100.0, 50.0, 1920.0, 1080.0);
        let mut child = parent_test_layer("child", LayerKind::Image, 200.0, 150.0, 400.0, 300.0);
        child.group_id = Some("grp".into());
        let outside = parent_test_layer("outside", LayerKind::Image, 200.0, 150.0, 400.0, 300.0);
        let scenes = vec![ObsScene {
            id: "main".into(),
            name: "Main".into(),
            layers: vec![outside, child, group],
        }];
        let flat = flatten_scene_layers(&scenes, 0);
        assert_eq!(geom(&flat[0]), (200.0, 150.0, 400.0, 300.0));
        assert_eq!(flat[0].parent_clip, None);
        assert_eq!(geom(&flat[1]), (300.0, 200.0, 400.0, 300.0));
        assert_eq!(flat[1].parent_clip, Some([100.0, 50.0, 2020.0, 1130.0]));
    }

    #[test]
    fn displayed_rect_and_reparent_bake_keep_group_children_from_jumping() {
        // Header moved to (100, 50) and resized to half size, flipped
        // horizontally: child stored (480, 270, 960x540) is drawn at
        // x' = 100 + 960 - 0.5*(480+960) = 340, y' = 50 + 0.5*270 = 185,
        // 480x270, with its flip toggled by the parent.
        let mut group = parent_test_layer("grp", LayerKind::Group, 100.0, 50.0, 960.0, 540.0);
        group.flip_h = true;
        let other = parent_test_layer("other", LayerKind::Group, 0.0, 0.0, 1920.0, 1080.0);
        let mut child = parent_test_layer("child", LayerKind::Image, 480.0, 270.0, 960.0, 540.0);
        child.group_id = Some("grp".into());
        let mut layers = vec![child, group, other];

        // The editor's displayed rect matches the flattened render rect.
        let shown = displayed_layer_rect(&layers, &layers[0]);
        assert_eq!(
            (shown.left(), shown.top(), shown.width(), shown.height()),
            (340.0, 185.0, 480.0, 270.0)
        );
        let scenes = vec![ObsScene {
            id: "main".into(),
            name: "Main".into(),
            layers: layers.clone(),
        }];
        assert_eq!(
            geom(&flatten_scene_layers(&scenes, 0)[0]),
            (340.0, 185.0, 480.0, 270.0)
        );

        // Ungroup: geometry bakes the header transform (flip included),
        // so the child stays exactly where it was drawn.
        assert!(assign_layer_to_group(&mut layers, 0, None));
        assert_eq!(layers[0].group_id, None);
        assert_eq!(geom(&layers[0]), (340.0, 185.0, 480.0, 270.0));
        assert!(layers[0].flip_h);

        // Assign back into the same moved/flipped group: inverse bake
        // restores the original stored geometry and flip.
        assert!(assign_layer_to_group(&mut layers, 0, Some("grp".into())));
        assert_eq!(geom(&layers[0]), (480.0, 270.0, 960.0, 540.0));
        assert!(!layers[0].flip_h);
        assert_eq!(
            displayed_layer_rect(&layers, &layers[0]).min,
            Pos2::new(340.0, 185.0)
        );

        // Assign to an identity group and ungroup_layers both bake too.
        assert!(assign_layer_to_group(&mut layers, 0, Some("other".into())));
        assert_eq!(geom(&layers[0]), (340.0, 185.0, 480.0, 270.0));
        assert!(assign_layer_to_group(&mut layers, 0, Some("grp".into())));
        ungroup_layers(&mut layers, "grp");
        assert_eq!(layers[0].group_id, None);
        assert_eq!(geom(&layers[0]), (340.0, 185.0, 480.0, 270.0));

        // Identity group membership is a geometry no-op, and assigning a
        // header or into a missing group changes nothing.
        assert!(assign_layer_to_group(&mut layers, 0, Some("other".into())));
        assert_eq!(geom(&layers[0]), (340.0, 185.0, 480.0, 270.0));
        assert!(!assign_layer_to_group(&mut layers, 1, None));
        assert!(!assign_layer_to_group(
            &mut layers,
            0,
            Some("missing".into())
        ));
        assert_eq!(layers[0].group_id.as_deref(), Some("other"));
    }

    #[test]
    fn leaving_a_group_by_move_or_tree_drop_bakes_the_header_transform() {
        let group = parent_test_layer("grp", LayerKind::Group, 100.0, 50.0, 960.0, 540.0);
        let mut child = parent_test_layer("child", LayerKind::Image, 480.0, 270.0, 960.0, 540.0);
        child.group_id = Some("grp".into());
        // Drawn at (340, 185) sized 480x270 under the half-size header.
        let mut layers = vec![child.clone(), group.clone()];
        assert!(move_layer_down(&mut layers, 0));
        let moved = layers.iter().find(|l| l.id == "child").unwrap();
        assert_eq!(moved.group_id, None);
        assert_eq!(geom(moved), (340.0, 185.0, 480.0, 270.0));

        // Tree drop out of the group bakes; dropping back in inverts.
        let rows = vec![
            SourceTreeRow {
                id: "grp".into(),
                kind: LayerKind::Group,
                group_id: None,
                group_collapsed: false,
            },
            SourceTreeRow {
                id: "child".into(),
                kind: LayerKind::Image,
                group_id: Some("grp".into()),
                group_collapsed: false,
            },
        ];
        let mut layers = vec![child, group];
        assert!(apply_source_tree_drop(
            &mut layers,
            &rows,
            "child",
            SourceTreeDrop::AtSlot {
                slot: 0,
                group_id: None
            }
        ));
        let moved = layers.iter().find(|l| l.id == "child").unwrap();
        assert_eq!(moved.group_id, None);
        assert_eq!(geom(moved), (340.0, 185.0, 480.0, 270.0));
        assert!(apply_source_tree_drop(
            &mut layers,
            &rows,
            "child",
            SourceTreeDrop::IntoGroup("grp".into())
        ));
        let moved = layers.iter().find(|l| l.id == "child").unwrap();
        assert_eq!(moved.group_id.as_deref(), Some("grp"));
        assert_eq!(geom(moved), (480.0, 270.0, 960.0, 540.0));
    }

    #[test]
    fn resizing_a_group_header_by_each_handle_scales_children_on_that_axis() {
        // Start from the identity header rect and drag one handle at a time
        // through the real per-side/corner resize math, then flatten.
        let child = {
            let mut c = parent_test_layer("child", LayerKind::Image, 480.0, 270.0, 960.0, 540.0);
            c.group_id = Some("grp".into());
            c
        };
        for (handle, delta, expected_child, expected_clip) in [
            // Bottom edge up: only height halves; x/width untouched.
            (
                DragHandle::Bottom,
                Vec2::new(0.0, -540.0),
                (480.0, 135.0, 960.0, 270.0),
                [0.0, 0.0, 1920.0, 540.0],
            ),
            // Right edge left: only width halves.
            (
                DragHandle::Right,
                Vec2::new(-960.0, 0.0),
                (240.0, 270.0, 480.0, 540.0),
                [0.0, 0.0, 960.0, 1080.0],
            ),
            // Left edge right: header origin moves to 960 and width halves,
            // so the child compresses into the right half.
            (
                DragHandle::Left,
                Vec2::new(960.0, 0.0),
                (1200.0, 270.0, 480.0, 540.0),
                [960.0, 0.0, 1920.0, 1080.0],
            ),
            // Top edge down: origin moves to 540, height halves.
            (
                DragHandle::Top,
                Vec2::new(0.0, 540.0),
                (480.0, 675.0, 960.0, 270.0),
                [0.0, 540.0, 1920.0, 1080.0],
            ),
            // Corner: both axes scale, opposite corner anchored.
            (
                DragHandle::BottomRight,
                Vec2::new(-960.0, -540.0),
                (240.0, 135.0, 480.0, 270.0),
                [0.0, 0.0, 960.0, 540.0],
            ),
            (
                DragHandle::TopLeft,
                Vec2::new(960.0, 540.0),
                (1200.0, 675.0, 480.0, 270.0),
                [960.0, 540.0, 1920.0, 1080.0],
            ),
        ] {
            let rect = resize_rect_by_handle(
                Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0)),
                handle,
                delta,
                Vec2::splat(32.0),
                false,
            );
            let group = parent_test_layer(
                "grp",
                LayerKind::Group,
                rect.min.x,
                rect.min.y,
                rect.width(),
                rect.height(),
            );
            let scenes = vec![ObsScene {
                id: "main".into(),
                name: "Main".into(),
                layers: vec![child.clone(), group],
            }];
            let flat = flatten_scene_layers(&scenes, 0);
            assert_eq!(geom(&flat[0]), expected_child, "{handle:?}");
            assert_eq!(flat[0].parent_clip, Some(expected_clip), "{handle:?}");
            // The transformed child stays inside the parent resize box.
            let clip = flat[0].parent_clip.unwrap();
            assert!(flat[0].x >= clip[0] && flat[0].y >= clip[1], "{handle:?}");
            assert!(
                flat[0].x + flat[0].width <= clip[2] && flat[0].y + flat[0].height <= clip[3],
                "{handle:?}"
            );
        }
    }

    #[test]
    fn nested_scene_header_drag_and_resize_transform_and_clip_children() {
        // Header dragged to (100, 50) and resized to half size: children
        // scale by 0.5 around the header origin and clip to its box, even
        // a child that overhangs the nested scene's own canvas edge.
        let mut nested =
            parent_test_layer("nest", LayerKind::NestedScene, 100.0, 50.0, 960.0, 540.0);
        nested.nested_scene_id = "sub".into();
        let child = parent_test_layer("child", LayerKind::Image, 480.0, 270.0, 960.0, 540.0);
        let overhang = parent_test_layer("over", LayerKind::Image, 1800.0, 900.0, 400.0, 300.0);
        let scenes = vec![
            ObsScene {
                id: "main".into(),
                name: "Main".into(),
                layers: vec![nested],
            },
            ObsScene {
                id: "sub".into(),
                name: "Sub".into(),
                layers: vec![child, overhang],
            },
        ];
        let flat = flatten_scene_layers(&scenes, 0);
        assert_eq!(flat[0].id, "nest_child");
        assert_eq!(geom(&flat[0]), (340.0, 185.0, 480.0, 270.0));
        assert_eq!(flat[0].parent_clip, Some([100.0, 50.0, 1060.0, 590.0]));
        assert_eq!(geom(&flat[1]), (1000.0, 500.0, 200.0, 150.0));
        // Geometry extends past the clip; the composer cuts painting there.
        assert_eq!(flat[1].parent_clip, Some([100.0, 50.0, 1060.0, 590.0]));
    }

    #[test]
    fn group_inside_nested_scene_composes_transforms_and_intersects_clips() {
        let mut nested =
            parent_test_layer("nest", LayerKind::NestedScene, 100.0, 0.0, 960.0, 1080.0);
        nested.nested_scene_id = "sub".into();
        let group = parent_test_layer("grp", LayerKind::Group, 0.0, 100.0, 1920.0, 540.0);
        let mut child = parent_test_layer("child", LayerKind::Image, 480.0, 270.0, 960.0, 540.0);
        child.group_id = Some("grp".into());
        let scenes = vec![
            ObsScene {
                id: "main".into(),
                name: "Main".into(),
                layers: vec![nested],
            },
            ObsScene {
                id: "sub".into(),
                name: "Sub".into(),
                layers: vec![child, group],
            },
        ];
        let flat = flatten_scene_layers(&scenes, 0);
        // Group: y' = 100 + 0.5*y, x unchanged. Nested: x' = 100 + 0.5*x.
        assert_eq!(geom(&flat[0]), (340.0, 235.0, 480.0, 270.0));
        // Clip: nested box [100,0,1060,1080] intersect group box mapped
        // through the nested transform ([100,100,1060,640]).
        assert_eq!(flat[0].parent_clip, Some([100.0, 100.0, 1060.0, 640.0]));
    }

    #[test]
    fn nested_scene_inside_a_group_inherits_the_group_transform() {
        let group = parent_test_layer("grp", LayerKind::Group, 200.0, 0.0, 960.0, 1080.0);
        let mut nested =
            parent_test_layer("nest", LayerKind::NestedScene, 0.0, 0.0, 1920.0, 1080.0);
        nested.nested_scene_id = "sub".into();
        nested.group_id = Some("grp".into());
        let child = parent_test_layer("child", LayerKind::Image, 480.0, 270.0, 960.0, 540.0);
        let scenes = vec![
            ObsScene {
                id: "main".into(),
                name: "Main".into(),
                layers: vec![nested, group],
            },
            ObsScene {
                id: "sub".into(),
                name: "Sub".into(),
                layers: vec![child],
            },
        ];
        let flat = flatten_scene_layers(&scenes, 0);
        assert_eq!(geom(&flat[0]), (440.0, 270.0, 480.0, 540.0));
        assert_eq!(flat[0].parent_clip, Some([200.0, 0.0, 1160.0, 1080.0]));
    }

    #[test]
    fn flipped_parent_mirrors_children_and_toggles_child_flip() {
        let mut group = parent_test_layer("grp", LayerKind::Group, 0.0, 0.0, 1920.0, 1080.0);
        group.flip_h = true;
        let mut child = parent_test_layer("child", LayerKind::Image, 100.0, 100.0, 400.0, 300.0);
        child.group_id = Some("grp".into());
        let scenes = vec![ObsScene {
            id: "main".into(),
            name: "Main".into(),
            layers: vec![child, group],
        }];
        let flat = flatten_scene_layers(&scenes, 0);
        assert_eq!(geom(&flat[0]), (1420.0, 100.0, 400.0, 300.0));
        assert!(flat[0].flip_h);
        assert!(!flat[0].flip_v);
        assert_eq!(flat[0].parent_clip, Some([0.0, 0.0, 1920.0, 1080.0]));
    }

    #[test]
    fn degenerate_parent_header_falls_back_to_no_transform() {
        for (w, h, sw, sh) in [
            (0.0, 1080.0, 1920.0, 1080.0),
            (960.0, -10.0, 1920.0, 1080.0),
            (960.0, 540.0, 0.0, 1080.0),
            (f32::NAN, 540.0, 1920.0, 1080.0),
            (960.0, 540.0, 1920.0, f32::INFINITY),
        ] {
            let mut group = parent_test_layer("grp", LayerKind::Group, 100.0, 50.0, w, h);
            group.source_width = sw;
            group.source_height = sh;
            let mut child =
                parent_test_layer("child", LayerKind::Image, 200.0, 150.0, 400.0, 300.0);
            child.group_id = Some("grp".into());
            let scenes = vec![ObsScene {
                id: "main".into(),
                name: "Main".into(),
                layers: vec![child, group],
            }];
            let flat = flatten_scene_layers(&scenes, 0);
            assert_eq!(
                geom(&flat[0]),
                (200.0, 150.0, 400.0, 300.0),
                "{w} {h} {sw} {sh}"
            );
            assert_eq!(flat[0].parent_clip, None, "{w} {h} {sw} {sh}");
        }
    }

    #[test]
    fn parent_clip_is_transient_in_profile_but_bridged_for_live_clip() {
        let mut layer = parent_test_layer("child", LayerKind::Image, 0.0, 0.0, 400.0, 300.0);
        layer.parent_clip = Some([0.0, 0.0, 100.0, 100.0]);
        let value = serde_json::to_value(&layer).expect("serialize layer");
        // Flattened copies are not saved, but even if one were, the clip is
        // the only extra field and older builds ignore unknown fields.
        let restored: ObsLayer = serde_json::from_value(value).expect("restore layer");
        assert_eq!(restored.parent_clip, Some([0.0, 0.0, 100.0, 100.0]));
        let mut saved = layer.clone();
        saved.parent_clip = None;
        let value = serde_json::to_value(&saved).expect("serialize saved layer");
        assert!(value.get("parent_clip").is_none());
        // The live canvas needs the clip or the child spills past the
        // parent's resize line on air (local preview already clipped).
        let bridge = layer.to_bridge_json();
        assert_eq!(bridge["parentClip"], json!([0.0, 0.0, 100.0, 100.0]));
        assert!(bridge.get("parent_clip").is_none());
        let mut unclipped = layer.clone();
        unclipped.parent_clip = None;
        assert!(unclipped.to_bridge_json()["parentClip"].is_null());
        // Duplicating a flattened copy must not inherit the clip.
        assert_eq!(duplicate_layer(&layer, "copy".into()).parent_clip, None);
    }
}
