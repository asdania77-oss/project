use super::*;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Origin application/format detected when discovering or importing a scene collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportSourceApp {
    ObsStudio,
    StreamlabsDesktop,
    StreamlabsOverlay,
    StudioLite,
}

impl ImportSourceApp {
    pub fn label(self) -> &'static str {
        match self {
            Self::ObsStudio => "OBS Studio",
            Self::StreamlabsDesktop => "Streamlabs",
            Self::StreamlabsOverlay => "Streamlabs Overlay",
            Self::StudioLite => "TikTok Rust Lite",
        }
    }
}

/// One discovered local scene collection JSON file (OBS Studio or Streamlabs Desktop).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObsCollectionFile {
    pub app: ImportSourceApp,
    pub name: String,
    pub path: PathBuf,
}

/// Summary and converted scenes produced from an imported scene collection.
#[derive(Debug, Clone)]
pub struct ObsImportReport {
    pub source_app: ImportSourceApp,
    pub collection_name: String,
    pub scenes: Vec<ObsScene>,
    pub active_scene_index: usize,
    pub imported_sources: usize,
    pub skipped_sources: Vec<String>,
    pub other_layout: Option<SceneLayout>,
}

/// Output format for TikTok Rust Lite scene exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SceneExportFormat {
    /// Portable `.ttls` ZIP archive containing `scenes.json` plus bundled local images, media, and LUTs.
    #[default]
    PortableBundle,
    /// Lightweight `.json` scene file referencing local file paths without copying media files.
    Json,
}

impl SceneExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::PortableBundle => "ttls",
            Self::Json => "json",
        }
    }
}

/// User-selected options when exporting TikTok Rust Lite scenes.
#[derive(Debug, Clone)]
pub struct SceneExportOptions {
    pub format: SceneExportFormat,
    /// Specific scene IDs to export from the active orientation. Empty means all scenes.
    pub selected_scene_ids: Vec<String>,
    /// Include the alternate Landscape/Portrait layout if present.
    pub include_other_layout: bool,
    /// Strip Browser Source URLs (such as SociaBuzz/Saweria alert keys) for safe sharing.
    pub strip_browser_urls: bool,
}

impl Default for SceneExportOptions {
    fn default() -> Self {
        Self {
            format: SceneExportFormat::PortableBundle,
            selected_scene_ids: Vec::new(),
            include_other_layout: true,
            strip_browser_urls: false,
        }
    }
}

/// Live preview metrics shown in the Export Scenes modal before writing the archive.
#[derive(Debug, Clone, Default)]
pub struct SceneExportSummary {
    pub scene_count: usize,
    pub auto_included_nested: Vec<String>,
    pub other_layout_scenes: usize,
    pub layer_count: usize,
    pub browser_url_count: usize,
    pub local_asset_count: usize,
    pub local_asset_bytes: u64,
    pub missing_asset_count: usize,
}

/// Lists local OBS Studio (`%APPDATA%\obs-studio\basic\scenes`) and Streamlabs Desktop
/// (`%APPDATA%\slobs-client\SceneCollections`) scene collection files, ordered by most recently
/// modified first.
pub fn discover_obs_scene_collections() -> Vec<ObsCollectionFile> {
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return Vec::new();
    };
    let appdata_path = PathBuf::from(appdata);
    let obs_dir = appdata_path.join("obs-studio").join("basic").join("scenes");
    let slobs_dir = appdata_path.join("slobs-client").join("SceneCollections");

    let mut combined: Vec<(std::time::SystemTime, ObsCollectionFile)> = Vec::new();
    for item in discover_obs_scene_collections_in(&obs_dir) {
        let mtime = std::fs::metadata(&item.path)
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        combined.push((mtime, item));
    }
    for item in discover_streamlabs_scene_collections_in(&slobs_dir) {
        let mtime = std::fs::metadata(&item.path)
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        combined.push((mtime, item));
    }
    combined.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    combined.into_iter().map(|(_, item)| item).collect()
}

pub fn discover_obs_scene_collections_in(dir: &Path) -> Vec<ObsCollectionFile> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<(std::time::SystemTime, ObsCollectionFile)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !ext.eq_ignore_ascii_case("json") {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("OBS Collection")
            .trim()
            .to_string();
        let mtime = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        found.push((
            mtime,
            ObsCollectionFile {
                app: ImportSourceApp::ObsStudio,
                name: if stem.is_empty() {
                    "OBS Collection".into()
                } else {
                    stem
                },
                path,
            },
        ));
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    found.into_iter().map(|(_, item)| item).collect()
}

fn read_streamlabs_manifest(dir: &Path) -> (HashMap<String, String>, HashSet<String>) {
    let mut names = HashMap::new();
    let mut deleted = HashSet::new();
    let manifest_path = dir.join("manifest.json");
    let Ok(raw) = std::fs::read_to_string(&manifest_path) else {
        return (names, deleted);
    };
    let Ok(root) = serde_json::from_str::<Value>(raw.trim_start_matches('\u{feff}')) else {
        return (names, deleted);
    };
    let Some(cols) = root.get("collections").and_then(Value::as_array) else {
        return (names, deleted);
    };
    for col in cols {
        let Some(raw_id) = col["id"].as_str().map(str::trim) else {
            continue;
        };
        if raw_id.is_empty() {
            continue;
        }
        let stem_id = raw_id
            .strip_suffix(".json")
            .or_else(|| raw_id.strip_suffix(".JSON"))
            .unwrap_or(raw_id);
        if col.get("deleted").and_then(Value::as_bool).unwrap_or(false) {
            deleted.insert(raw_id.to_ascii_lowercase());
            deleted.insert(stem_id.to_ascii_lowercase());
            continue;
        }
        if let Some(name) = col["name"].as_str().map(str::trim)
            && !name.is_empty()
        {
            names.insert(raw_id.to_ascii_lowercase(), name.to_string());
            names.insert(stem_id.to_ascii_lowercase(), name.to_string());
        }
    }
    (names, deleted)
}

/// Resolves the friendly Streamlabs Desktop collection name from a sibling `manifest.json`, if any.
pub fn resolve_streamlabs_manifest_name(json_path: &Path) -> Option<String> {
    let dir = json_path.parent()?;
    let (names, _) = read_streamlabs_manifest(dir);
    let file_name = json_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let stem = json_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    names.get(&file_name).or_else(|| names.get(&stem)).cloned()
}

/// Lists Streamlabs Desktop scene collections inside `dir` (typically
/// `%APPDATA%\slobs-client\SceneCollections`), resolving collection names from sibling
/// `manifest.json` and skipping deleted collections.
pub fn discover_streamlabs_scene_collections_in(dir: &Path) -> Vec<ObsCollectionFile> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let (manifest_names, deleted_ids) = read_streamlabs_manifest(dir);
    let mut found: Vec<(std::time::SystemTime, ObsCollectionFile)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if file_name.starts_with('.') || file_name.eq_ignore_ascii_case("manifest.json") {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !ext.eq_ignore_ascii_case("json") {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let file_low = file_name.to_ascii_lowercase();
        let stem_low = stem.to_ascii_lowercase();
        if deleted_ids.contains(&file_low) || deleted_ids.contains(&stem_low) {
            continue;
        }
        let display_name = manifest_names
            .get(&file_low)
            .or_else(|| manifest_names.get(&stem_low))
            .cloned()
            .unwrap_or_else(|| {
                if stem.is_empty() {
                    "Streamlabs Collection".into()
                } else {
                    stem
                }
            });
        let mtime = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        found.push((
            mtime,
            ObsCollectionFile {
                app: ImportSourceApp::StreamlabsDesktop,
                name: display_name,
                path,
            },
        ));
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    found.into_iter().map(|(_, item)| item).collect()
}

/// Decodes OBS Studio's 32-bit packed ABGR integer (`0xAABBGGRR`) into `[R, G, B, A]`.
pub fn obs_abgr_to_rgba(abgr: u32, fallback_alpha: u8) -> [u8; 4] {
    let r = (abgr & 0xff) as u8;
    let g = ((abgr >> 8) & 0xff) as u8;
    let b = ((abgr >> 16) & 0xff) as u8;
    let raw_a = ((abgr >> 24) & 0xff) as u8;
    let a = if raw_a == 0 && (abgr & 0x00ff_ffff) != 0 {
        fallback_alpha
    } else {
        raw_a
    };
    [r, g, b, a]
}

/// Splits OBS Studio's `window` string (`"Title:ClassName:executable.exe"`) from the right
/// so window titles containing colons remain intact.
pub fn parse_obs_window_spec(raw: &str) -> (String, String, String) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (String::new(), String::new(), String::new());
    }
    let Some(last_colon) = trimmed.rfind(':') else {
        return (trimmed.to_string(), String::new(), String::new());
    };
    let exe = decode_obs_window_part(&trimmed[last_colon + 1..]);
    let before_exe = &trimmed[..last_colon];
    if let Some(mid_colon) = before_exe.rfind(':') {
        let title = decode_obs_window_part(&before_exe[..mid_colon]);
        let class_name = decode_obs_window_part(&before_exe[mid_colon + 1..]);
        (title, class_name, exe)
    } else {
        (decode_obs_window_part(before_exe), String::new(), exe)
    }
}

fn decode_obs_window_part(part: &str) -> String {
    // OBS encodes literal colons inside window title/class as "#3A" and '#' as "#22".
    part.replace("#3A", ":")
        .replace("#22", "#")
        .trim()
        .to_string()
}

fn normalize_obs_id(source: &Value) -> String {
    source["id"]
        .as_str()
        .or_else(|| source["versioned_id"].as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

fn json_f32(val: &Value, fallback: f32) -> f32 {
    val.as_f64()
        .filter(|v| v.is_finite())
        .map(|v| v as f32)
        .unwrap_or(fallback)
}

fn json_u32(val: &Value, fallback: u32) -> u32 {
    val.as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .or_else(|| {
            val.as_i64()
                .filter(|&v| v >= 0)
                .and_then(|v| u32::try_from(v).ok())
        })
        .unwrap_or(fallback)
}

fn convert_obs_filters(
    source: &Value,
    id_gen: &mut dyn FnMut(&str) -> String,
) -> Vec<VisualFilterConfig> {
    let Some(arr) = source.get("filters").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for f in arr {
        let fid = normalize_obs_id(f);
        let settings = f.get("settings").unwrap_or(&Value::Null);
        let enabled = f.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let name = f["name"].as_str().unwrap_or("").trim();

        let mut cfg = match fid.as_str() {
            "chroma_key_filter" | "chroma_key_filter_v2" => {
                let mut c = VisualFilterConfig::new(id_gen("flt"), VisualFilterKind::ChromaKey);
                let key_type = settings["key_color_type"].as_str().unwrap_or("green");
                c.color = match key_type {
                    "blue" => [0, 0, 255, 255],
                    "magenta" => [255, 0, 255, 255],
                    "custom" => {
                        let raw = json_u32(&settings["key_color"], 0xff00_ff00);
                        let mut rgba = obs_abgr_to_rgba(raw, 255);
                        rgba[3] = 255;
                        rgba
                    }
                    _ => [0, 255, 0, 255],
                };
                // OBS similarity/smoothness/spill use 1..1000; TikTok Rust Lite sliders use 0..100.
                if let Some(sim) = settings["similarity"].as_f64() {
                    c.similarity = ((sim as f32) / 10.0).clamp(0.0, 100.0);
                }
                if let Some(sm) = settings["smoothness"].as_f64() {
                    c.smoothness = ((sm as f32) / 10.0).clamp(0.0, 100.0);
                }
                if let Some(sp) = settings["spill"].as_f64() {
                    c.spill = ((sp as f32) / 10.0).clamp(0.0, 100.0);
                }
                if let Some(op) = settings["opacity"].as_f64() {
                    let pct = if op <= 1.0 { op * 100.0 } else { op };
                    c.opacity = (pct as f32).clamp(0.0, 100.0);
                }
                c
            }
            "color_filter" | "color_filter_v2" => {
                let mut c =
                    VisualFilterConfig::new(id_gen("flt"), VisualFilterKind::ColorCorrection);
                c.gamma = (json_f32(&settings["gamma"], 0.0) * 33.0).clamp(-100.0, 100.0);
                c.contrast = (json_f32(&settings["contrast"], 0.0) * 50.0).clamp(-100.0, 100.0);
                c.brightness =
                    (json_f32(&settings["brightness"], 0.0) * 100.0).clamp(-100.0, 100.0);
                c.saturation = (json_f32(&settings["saturation"], 0.0) * 50.0).clamp(-100.0, 100.0);
                c.hue_shift = json_f32(&settings["hue_shift"], 0.0).clamp(-180.0, 180.0);
                if let Some(op) = settings["opacity"].as_f64() {
                    let pct = if op <= 1.0 { op * 100.0 } else { op };
                    c.opacity = (pct as f32).clamp(0.0, 100.0);
                }
                c
            }
            "sharpness_filter" | "sharpness_filter_v2" => {
                let mut c = VisualFilterConfig::new(id_gen("flt"), VisualFilterKind::Sharpen);
                c.sharpness = json_f32(&settings["sharpness"], 0.08).clamp(0.0, 1.0);
                c
            }
            "clut_filter" | "clut_filter_v2" => {
                let mut c = VisualFilterConfig::new(id_gen("flt"), VisualFilterKind::ApplyLut);
                c.lut_path = settings["image_path"]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .to_string();
                c.lut_amount = json_f32(&settings["clut_amount"], 1.0).clamp(0.0, 1.0);
                c
            }
            _ => continue,
        };
        cfg.enabled = enabled;
        if !name.is_empty() {
            cfg.name = name.to_string();
        }
        out.push(cfg);
    }
    out
}

fn apply_obs_item_transform(layer: &mut ObsLayer, item: &Value, canvas_w: f32, canvas_h: f32) {
    layer.visible = item.get("visible").and_then(Value::as_bool).unwrap_or(true);
    layer.locked = item.get("locked").and_then(Value::as_bool).unwrap_or(false);

    let crop_l = json_f32(&item["crop_left"], 0.0).max(0.0);
    let crop_t = json_f32(&item["crop_top"], 0.0).max(0.0);
    let crop_r = json_f32(&item["crop_right"], 0.0).max(0.0);
    let crop_b = json_f32(&item["crop_bottom"], 0.0).max(0.0);
    layer.crop_left = crop_l;
    layer.crop_top = crop_t;
    layer.crop_right = crop_r;
    layer.crop_bottom = crop_b;

    let raw_sx = json_f32(&item["scale"]["x"], 1.0);
    let raw_sy = json_f32(&item["scale"]["y"], 1.0);
    layer.flip_h = raw_sx < 0.0;
    layer.flip_v = raw_sy < 0.0;
    let sx = if raw_sx.abs() > 0.001 {
        raw_sx.abs()
    } else {
        1.0
    };
    let sy = if raw_sy.abs() > 0.001 {
        raw_sy.abs()
    } else {
        1.0
    };

    let eff_src_w = (layer.source_width - crop_l - crop_r).max(1.0);
    let eff_src_h = (layer.source_height - crop_t - crop_b).max(1.0);

    let bounds_type = item["bounds_type"].as_i64().unwrap_or(0);
    let bx = json_f32(&item["bounds"]["x"], 0.0);
    let by = json_f32(&item["bounds"]["y"], 0.0);

    let (w, h) = if bounds_type > 0 && bx >= 1.0 && by >= 1.0 {
        match bounds_type {
            // 1 = OBS_BOUNDS_STRETCH
            1 => (bx, by),
            // 2 = OBS_BOUNDS_SCALE_INNER (fit inside box preserving aspect)
            2 => {
                let s = (bx / eff_src_w).min(by / eff_src_h);
                ((eff_src_w * s).max(16.0), (eff_src_h * s).max(16.0))
            }
            // 3 = OBS_BOUNDS_SCALE_OUTER (fill box preserving aspect)
            3 => {
                let s = (bx / eff_src_w).max(by / eff_src_h);
                ((eff_src_w * s).max(16.0), (eff_src_h * s).max(16.0))
            }
            // 4 = OBS_BOUNDS_SCALE_TO_WIDTH
            4 => {
                let s = bx / eff_src_w;
                (bx.max(16.0), (eff_src_h * s).max(16.0))
            }
            // 5 = OBS_BOUNDS_SCALE_TO_HEIGHT
            5 => {
                let s = by / eff_src_h;
                ((eff_src_w * s).max(16.0), by.max(16.0))
            }
            // 6 = OBS_BOUNDS_MAX_ONLY
            _ => {
                let s = (bx / eff_src_w).min(by / eff_src_h).min(1.0);
                ((eff_src_w * s).max(16.0), (eff_src_h * s).max(16.0))
            }
        }
    } else {
        (
            (eff_src_w * sx).clamp(16.0, canvas_w.max(1920.0) * 4.0),
            (eff_src_h * sy).clamp(16.0, canvas_h.max(1920.0) * 4.0),
        )
    };

    layer.width = w.round().max(16.0);
    layer.height = h.round().max(16.0);

    let pos_x = json_f32(&item["pos"]["x"], 0.0);
    let pos_y = json_f32(&item["pos"]["y"], 0.0);
    // OBS alignment bitmask: 1 = LEFT, 2 = RIGHT, 4 = TOP, 8 = BOTTOM; 0 in axis = CENTER.
    // Default OBS item alignment is 5 (LEFT | TOP).
    let align = item["align"].as_u64().unwrap_or(5);
    let x = if (align & 1) != 0 {
        pos_x
    } else if (align & 2) != 0 {
        pos_x - layer.width
    } else {
        pos_x - layer.width * 0.5
    };
    let y = if (align & 4) != 0 {
        pos_y
    } else if (align & 8) != 0 {
        pos_y - layer.height
    } else {
        pos_y - layer.height * 0.5
    };
    layer.x = x.round();
    layer.y = y.round();
}

fn match_monitor_candidate<'a>(
    settings: &Value,
    catalog: &'a HardwareCatalog,
) -> Option<&'a SourceCandidate> {
    if catalog.monitors.is_empty() {
        return None;
    }
    if let Some(mon_id) = settings["monitor_id"].as_str().map(str::trim)
        && !mon_id.is_empty()
        && let Some(found) = catalog.monitors.iter().find(|m| {
            m.key.eq_ignore_ascii_case(mon_id)
                || m.payload["name"]
                    .as_str()
                    .is_some_and(|n| n.eq_ignore_ascii_case(mon_id))
        })
    {
        return Some(found);
    }
    let idx = settings["monitor"].as_u64().unwrap_or(0) as usize;
    catalog
        .monitors
        .get(idx)
        .or_else(|| catalog.monitors.first())
}

// Only bind a unique, exact game on import. Keep the OBS identity intact for the
// live resolver when a title, executable or class changed (or the game is closed).
fn match_game_candidate<'a>(
    title: &str,
    class_name: &str,
    exe: &str,
    catalog: &'a HardwareCatalog,
) -> Option<&'a SourceCandidate> {
    if title.is_empty() || exe.is_empty() {
        return None;
    }
    let exe = normalize_exe_name(exe);
    let mut matches = catalog.games.iter().chain(&catalog.windows).filter(|c| {
        let p = &c.payload;
        let live_title = p["titleName"]
            .as_str()
            .or_else(|| p["windowTitle"].as_str());
        let live_exe = p["executeName"].as_str().or_else(|| p["exeName"].as_str());
        let live_class = p["className"].as_str().unwrap_or("");
        live_title.is_some_and(|t| t.trim().eq_ignore_ascii_case(title))
            && (class_name.is_empty()
                || live_class.is_empty()
                || live_class.eq_ignore_ascii_case(class_name))
            && live_exe.is_some_and(|e| normalize_exe_name(e).eq_ignore_ascii_case(&exe))
    });
    let first = matches.next()?;
    let hwnd = parse_json_u64(&first.payload["hwnd"]);
    (hwnd != 0 && matches.all(|c| parse_json_u64(&c.payload["hwnd"]) == hwnd)).then_some(first)
}

fn match_window_candidate<'a>(
    title: &str,
    exe: &str,
    candidates: &'a [SourceCandidate],
) -> Option<&'a SourceCandidate> {
    let exe_low = exe.trim().to_ascii_lowercase();
    let title_low = title.trim().to_ascii_lowercase();
    if !exe_low.is_empty()
        && let Some(found) = candidates.iter().find(|c| {
            c.payload["executeName"]
                .as_str()
                .or_else(|| c.payload["exeName"].as_str())
                .is_some_and(|e| e.eq_ignore_ascii_case(&exe_low))
        })
    {
        return Some(found);
    }
    if !title_low.is_empty()
        && let Some(found) = candidates.iter().find(|c| {
            c.payload["titleName"]
                .as_str()
                .or_else(|| c.payload["windowTitle"].as_str())
                .is_some_and(|t| t.to_ascii_lowercase().contains(&title_low))
                || c.label.to_ascii_lowercase().contains(&title_low)
        })
    {
        return Some(found);
    }
    None
}

fn match_camera_candidate<'a>(
    settings: &Value,
    catalog: &'a HardwareCatalog,
) -> Option<&'a SourceCandidate> {
    if catalog.cameras.is_empty() {
        return None;
    }
    if let Some(raw_id) = settings["video_device_id"].as_str().map(str::trim)
        && !raw_id.is_empty()
    {
        let dev_name = raw_id.split(':').next().unwrap_or(raw_id).trim();
        if let Some(found) = catalog.cameras.iter().find(|c| {
            c.key.eq_ignore_ascii_case(raw_id)
                || c.label.eq_ignore_ascii_case(dev_name)
                || c.label
                    .to_ascii_lowercase()
                    .contains(&dev_name.to_ascii_lowercase())
        }) {
            return Some(found);
        }
    }
    catalog.cameras.first()
}

#[allow(clippy::too_many_arguments)]
fn convert_obs_source_to_layer(
    source: &Value,
    item: &Value,
    canvas_w: f32,
    canvas_h: f32,
    catalog: &HardwareCatalog,
    scene_name_to_id: &HashMap<String, String>,
    current_scene_name: &str,
    id_gen: &mut dyn FnMut(&str) -> String,
) -> Result<ObsLayer, String> {
    let obs_id = normalize_obs_id(source);
    let name = source["name"]
        .as_str()
        .or_else(|| item["name"].as_str())
        .unwrap_or("Imported Source")
        .trim()
        .to_string();
    let settings = source.get("settings").unwrap_or(&Value::Null);
    let filters = convert_obs_filters(source, id_gen);

    let mut layer = match obs_id.as_str() {
        "monitor_capture" | "display_capture" => {
            let show_cursor = settings
                .get("capture_cursor")
                .or_else(|| settings.get("cursor"))
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if let Some(cand) = match_monitor_candidate(settings, catalog) {
                ObsLayer {
                    id: id_gen("layer"),
                    name,
                    kind: LayerKind::Monitor,
                    source_key: cand.key.clone(),
                    payload: cand.payload.clone(),
                    width: cand.source_width,
                    height: cand.source_height,
                    source_width: cand.source_width,
                    source_height: cand.source_height,
                    show_cursor,
                    filters,
                    ..ObsLayer::default()
                }
            } else {
                ObsLayer {
                    id: id_gen("layer"),
                    name,
                    kind: LayerKind::Monitor,
                    source_key: "monitor_0".into(),
                    payload: json!({
                        "rect": { "left": 0, "top": 0, "right": canvas_w as i32, "bottom": canvas_h as i32 }
                    }),
                    width: canvas_w,
                    height: canvas_h,
                    source_width: canvas_w,
                    source_height: canvas_h,
                    show_cursor,
                    filters,
                    ..ObsLayer::default()
                }
            }
        }
        "game_capture" => {
            let raw_win = settings["window"].as_str().unwrap_or("");
            let (title, class_name, exe) = parse_obs_window_spec(raw_win);
            let show_cursor = settings
                .get("capture_cursor")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let forbid_game_inject = !settings
                .get("anti_cheat_hook")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if let Some(cand) = match_game_candidate(&title, &class_name, &exe, catalog) {
                ObsLayer {
                    id: id_gen("layer"),
                    name,
                    kind: LayerKind::Game,
                    source_key: cand.key.clone(),
                    payload: cand.payload.clone(),
                    width: cand.source_width,
                    height: cand.source_height,
                    source_width: cand.source_width,
                    source_height: cand.source_height,
                    show_cursor,
                    forbid_game_inject,
                    filters,
                    ..ObsLayer::default()
                }
            } else {
                ObsLayer {
                    id: id_gen("layer"),
                    name,
                    kind: LayerKind::Game,
                    source_key: if !exe.is_empty() {
                        format!("obs_game:{exe}")
                    } else {
                        "obs_game:any".into()
                    },
                    payload: json!({
                        "titleName": title,
                        "windowTitle": title,
                        "executeName": exe,
                        "exeName": exe,
                        "className": class_name,
                    }),
                    width: canvas_w,
                    height: canvas_h,
                    source_width: canvas_w,
                    source_height: canvas_h,
                    show_cursor,
                    forbid_game_inject,
                    filters,
                    ..ObsLayer::default()
                }
            }
        }
        "window_capture" => {
            let raw_win = settings["window"].as_str().unwrap_or("");
            let (title, class_name, exe) = parse_obs_window_spec(raw_win);
            let show_cursor = settings
                .get("cursor")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if let Some(cand) = match_window_candidate(&title, &exe, &catalog.windows)
                .or_else(|| match_window_candidate(&title, &exe, &catalog.games))
            {
                ObsLayer {
                    id: id_gen("layer"),
                    name,
                    kind: LayerKind::Window,
                    source_key: cand.key.clone(),
                    payload: cand.payload.clone(),
                    width: cand.source_width,
                    height: cand.source_height,
                    source_width: cand.source_width,
                    source_height: cand.source_height,
                    show_cursor,
                    filters,
                    ..ObsLayer::default()
                }
            } else {
                ObsLayer {
                    id: id_gen("layer"),
                    name,
                    kind: LayerKind::Window,
                    source_key: format!("obs_win:{exe}:{title}"),
                    payload: json!({
                        "titleName": title,
                        "windowTitle": title,
                        "executeName": exe,
                        "exeName": exe,
                        "className": class_name,
                    }),
                    width: canvas_w,
                    height: canvas_h,
                    source_width: canvas_w,
                    source_height: canvas_h,
                    show_cursor,
                    filters,
                    ..ObsLayer::default()
                }
            }
        }
        "dshow_input" => {
            let (source_key, payload, sw, sh) =
                if let Some(cand) = match_camera_candidate(settings, catalog) {
                    (
                        cand.key.clone(),
                        cand.payload.clone(),
                        cand.source_width,
                        cand.source_height,
                    )
                } else {
                    let raw = settings["video_device_id"].as_str().unwrap_or("").trim();
                    (
                        raw.to_string(),
                        json!({ "name": raw.split(':').next().unwrap_or(&name) }),
                        1280.0,
                        720.0,
                    )
                };
            ObsLayer {
                id: id_gen("layer"),
                name,
                kind: LayerKind::Camera,
                source_key,
                payload,
                width: sw,
                height: sh,
                source_width: sw,
                source_height: sh,
                filters,
                ..ObsLayer::default()
            }
        }
        "browser_source" => {
            let url = settings["url"].as_str().unwrap_or("").trim().to_string();
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return Err(format!("{name} (browser_source: non-http URL)"));
            }
            let bw = json_u32(&settings["width"], 800).clamp(16, 1920) as f32;
            let bh = json_u32(&settings["height"], 600).clamp(16, 1920) as f32;
            let bfps = json_u32(&settings["fps"], 30).clamp(5, 60) as i32;
            let css = settings["css"].as_str().unwrap_or("").trim().to_string();
            let muted = settings
                .get("muted")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            ObsLayer {
                id: id_gen("browser"),
                name,
                kind: LayerKind::Browser,
                source_key: url.clone(),
                image_path: String::new(),
                payload: json!({
                    "url": url,
                    "muted": muted,
                    "customCss": css,
                    "autoFitBounds": false,
                }),
                width: bw,
                height: bh,
                source_width: bw,
                source_height: bh,
                camera_fps: bfps,
                show_cursor: false,
                force_winrt: false,
                filters,
                ..ObsLayer::default()
            }
        }
        "image_source" => {
            let file = settings["file"].as_str().unwrap_or("").trim().to_string();
            if file.is_empty() {
                return Err(format!("{name} (image_source: empty path)"));
            }
            let (iw, ih) = if Path::new(&file).is_file() {
                image::image_dimensions(&file)
                    .map(|(w, h)| (w as f32, h as f32))
                    .unwrap_or((512.0, 512.0))
            } else {
                (512.0, 512.0)
            };
            ObsLayer {
                id: id_gen("layer"),
                name,
                kind: LayerKind::Image,
                source_key: file.clone(),
                payload: json!({ "path": file }),
                image_path: file,
                width: iw,
                height: ih,
                source_width: iw,
                source_height: ih,
                show_cursor: false,
                force_winrt: false,
                filters,
                ..ObsLayer::default()
            }
        }
        "ffmpeg_source" => {
            let file = settings["local_file"]
                .as_str()
                .or_else(|| settings["input"].as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if file.is_empty() {
                return Err(format!("{name} (ffmpeg_source: empty path)"));
            }
            let media_loop = settings
                .get("looping")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let media_hard_decode = settings
                .get("hw_decode")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let media_restart_on_active = settings
                .get("restart_on_activate")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            ObsLayer {
                id: id_gen("layer"),
                name,
                kind: LayerKind::Media,
                source_key: file.clone(),
                payload: json!({ "path": file }),
                media_path: file,
                media_loop,
                media_hard_decode,
                media_restart_on_active,
                width: canvas_w,
                height: canvas_h,
                source_width: canvas_w,
                source_height: canvas_h,
                show_cursor: false,
                force_winrt: false,
                filters,
                ..ObsLayer::default()
            }
        }
        "color_source" | "color_source_v2" | "color_source_v3" => {
            let raw_color = json_u32(&settings["color"], 0xffff_ffff);
            let rgba = obs_abgr_to_rgba(raw_color, 255);
            let cw = json_u32(&settings["width"], 400).clamp(16, 3840) as f32;
            let ch = json_u32(&settings["height"], 400).clamp(16, 2160) as f32;
            ObsLayer {
                id: id_gen("layer"),
                name,
                kind: LayerKind::Color,
                color_rgba: rgba,
                width: cw,
                height: ch,
                source_width: cw,
                source_height: ch,
                show_cursor: false,
                force_winrt: false,
                filters,
                ..ObsLayer::default()
            }
        }
        "text_gdiplus" | "text_gdiplus_v2" | "text_gdiplus_v3" | "text_ft2_source"
        | "text_ft2_source_v2" => {
            let text_content = settings["text"].as_str().unwrap_or(&name).to_string();
            let font_face = settings["font"]["face"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Segoe UI")
                .to_string();
            let font_size = json_u32(&settings["font"]["size"], 48).clamp(12, 240);
            let font_flags = settings["font"]["flags"].as_u64().unwrap_or(0);
            let text_bold = (font_flags & 1) != 0;
            let text_italic = (font_flags & 2) != 0;
            let text_color = obs_abgr_to_rgba(json_u32(&settings["color"], 0xffff_ffff), 255);
            let bk_opacity = json_u32(&settings["bk_opacity"], 0).min(100);
            let mut text_bg_color =
                obs_abgr_to_rgba(json_u32(&settings["bk_color"], 0x0000_0000), 0);
            text_bg_color[3] = ((bk_opacity as f32 / 100.0) * 255.0).round() as u8;
            let text_outline = settings
                .get("outline")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let text_outline_color =
                obs_abgr_to_rgba(json_u32(&settings["outline_color"], 0xff00_0000), 220);
            ObsLayer {
                id: id_gen("layer"),
                name,
                kind: LayerKind::Text,
                text_content,
                text_font_family: font_face,
                text_font_size: font_size,
                text_bold,
                text_italic,
                text_color,
                text_bg_color,
                text_outline,
                text_outline_color,
                width: 640.0,
                height: 140.0,
                source_width: 640.0,
                source_height: 140.0,
                show_cursor: false,
                force_winrt: false,
                filters,
                ..ObsLayer::default()
            }
        }
        "slideshow" | "slideshow_v2" => {
            let paths: Vec<String> = settings
                .get("files")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|e| e["value"].as_str().map(str::trim))
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if paths.is_empty() {
                return Err(format!("{name} (slideshow: no images)"));
            }
            let first = paths[0].clone();
            let slide_ms = json_f32(&settings["slide_time"], 8000.0).max(1000.0);
            let slideshow_loop = settings
                .get("loop")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            ObsLayer {
                id: id_gen("layer"),
                name,
                kind: LayerKind::ImageSlideshow,
                source_key: first.clone(),
                image_path: first,
                slideshow_paths: paths,
                slideshow_interval_sec: (slide_ms / 1000.0).clamp(1.0, 300.0),
                slideshow_loop,
                width: canvas_w,
                height: canvas_h,
                source_width: canvas_w,
                source_height: canvas_h,
                show_cursor: false,
                force_winrt: false,
                filters,
                ..ObsLayer::default()
            }
        }
        "scene" => {
            if name == current_scene_name {
                return Err(format!("{name} (recursive self-scene)"));
            }
            let Some(target_scene_id) = scene_name_to_id.get(&name) else {
                return Err(format!("{name} (nested scene not found)"));
            };
            ObsLayer {
                id: id_gen("layer"),
                name,
                kind: LayerKind::NestedScene,
                source_key: target_scene_id.clone(),
                nested_scene_id: target_scene_id.clone(),
                payload: json!({ "sceneId": target_scene_id }),
                width: canvas_w,
                height: canvas_h,
                source_width: canvas_w,
                source_height: canvas_h,
                show_cursor: false,
                force_winrt: false,
                filters,
                ..ObsLayer::default()
            }
        }
        other => {
            return Err(format!("{name} ({other})"));
        }
    };

    apply_obs_item_transform(&mut layer, item, canvas_w, canvas_h);
    Ok(layer)
}

fn allocate_unique_name(used: &mut HashSet<String>, raw: &str, fallback: &str) -> String {
    let base = raw.trim();
    let base = if base.is_empty() { fallback } else { base };
    if used.insert(base.to_string()) {
        return base.to_string();
    }
    let mut copy = 1u32;
    loop {
        let candidate = format!("{base} ({copy})");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        copy += 1;
    }
}

fn translate_streamlabs_filters(raw_filters: Option<&Value>) -> Vec<Value> {
    let arr = raw_filters.and_then(|v| {
        v.as_array()
            .or_else(|| v.get("items").and_then(Value::as_array))
    });
    let Some(items) = arr else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    for f in items {
        let Some(obj) = f.as_object() else {
            continue;
        };
        let mut cloned = obj.clone();
        if let Some(ftype) = cloned
            .get("type")
            .and_then(Value::as_str)
            .map(str::to_string)
        {
            cloned
                .entry("id".to_string())
                .or_insert(Value::String(ftype));
        }
        out.push(Value::Object(cloned));
    }
    out
}

/// Translates Streamlabs Desktop's combined `screen_capture` source into the corresponding
/// standard libobs source type (`game_capture`, `monitor_capture`, or `window_capture`).
/// Schema verified against `obsproject/obs-studio/frontend/importers/sl.cpp` (`translate_screen_capture`).
fn translate_streamlabs_screen_capture(
    settings: &mut serde_json::Map<String, Value>,
) -> &'static str {
    let subtype_info = settings
        .get("capture_source_list")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let (subtype, rest) = match subtype_info.find(':') {
        Some(pos) => (&subtype_info[..pos], &subtype_info[pos + 1..]),
        None => (subtype_info.as_str(), ""),
    };
    let win_line = settings
        .get("capture_window_line")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let mapped = match subtype {
        "game" => {
            if !win_line.is_empty() && !settings.contains_key("window") {
                settings.insert("window".into(), Value::String(win_line));
            }
            "game_capture"
        }
        "monitor" => {
            let trimmed = rest.trim();
            if let Ok(idx) = trimmed.parse::<u64>() {
                settings.insert("monitor".into(), Value::Number(idx.into()));
            } else if !trimmed.is_empty() {
                settings.insert("monitor_id".into(), Value::String(trimmed.to_string()));
            }
            "monitor_capture"
        }
        "window" => {
            if let Some(cursor) = settings.get("capture_cursor").cloned() {
                settings.insert("cursor".into(), cursor);
            }
            if !win_line.is_empty() {
                settings.insert("window".into(), Value::String(win_line));
            }
            "window_capture"
        }
        _ => "monitor_capture",
    };

    settings.remove("capture_source_list");
    settings.remove("capture_window_line");
    mapped
}

fn select_dual_output_display(
    nodes: &[Value],
    canvas_w: f32,
    canvas_h: f32,
) -> Option<&'static str> {
    let mut has_h = false;
    let mut has_v = false;
    for n in nodes {
        match n.get("display").and_then(Value::as_str) {
            Some("horizontal") => has_h = true,
            Some("vertical") => has_v = true,
            _ => {}
        }
    }
    if has_h && has_v {
        if canvas_h > canvas_w {
            Some("vertical")
        } else {
            Some("horizontal")
        }
    } else {
        None
    }
}

fn node_matches_display(node: &Value, preferred: Option<&str>) -> bool {
    let Some(pref) = preferred else {
        return true;
    };
    match node.get("display").and_then(Value::as_str) {
        Some(d) => d.eq_ignore_ascii_case(pref),
        None => true,
    }
}

fn slobs_item_to_obs_item(
    item: &Value,
    target_name: &str,
    target_uuid: &str,
    pos_scale: (f32, f32),
    scale_mul: (f32, f32),
    force_unit_scale: bool,
) -> Value {
    let x = json_f32(&item["x"], 0.0) * pos_scale.0;
    let y = json_f32(&item["y"], 0.0) * pos_scale.1;
    let (sx, sy) = if force_unit_scale {
        (1.0_f32, 1.0_f32)
    } else {
        let raw_sx = json_f32(&item["scaleX"], 1.0 / scale_mul.0.max(1e-6));
        let raw_sy = json_f32(&item["scaleY"], 1.0 / scale_mul.1.max(1e-6));
        (raw_sx * scale_mul.0, raw_sy * scale_mul.1)
    };
    let crop = item.get("crop").unwrap_or(&Value::Null);
    json!({
        "name": target_name,
        "source_uuid": target_uuid,
        "pos": { "x": x, "y": y },
        "scale": { "x": sx, "y": sy },
        "rot": json_f32(&item["rotation"], 0.0),
        "align": 5,
        "visible": item.get("visible").and_then(Value::as_bool).unwrap_or(true),
        "locked": item.get("locked").and_then(Value::as_bool).unwrap_or(false),
        "crop_left": json_f32(&crop["left"], 0.0),
        "crop_top": json_f32(&crop["top"], 0.0),
        "crop_right": json_f32(&crop["right"], 0.0),
        "crop_bottom": json_f32(&crop["bottom"], 0.0),
    })
}

/// Translates a Streamlabs Desktop local Scene Collection JSON (`nodeType == "RootNode"` with
/// `sources.items` and `scenes.items`) into OBS-shaped JSON for the shared converter.
fn translate_streamlabs_desktop_to_obs_json(
    root: &Value,
    canvas_w: f32,
    canvas_h: f32,
    fallback_name: Option<&str>,
) -> Result<Value, String> {
    let source_arr = root
        .get("sources")
        .and_then(|s| s.get("items"))
        .and_then(Value::as_array)
        .ok_or_else(|| "Streamlabs collection is missing 'sources.items'".to_string())?;
    let scenes_arr = root
        .get("scenes")
        .and_then(|s| s.get("items"))
        .and_then(Value::as_array)
        .ok_or_else(|| "Streamlabs collection is missing 'scenes.items'".to_string())?;

    let mut used_names: HashSet<String> = HashSet::new();
    let mut sl_id_to_name: HashMap<String, String> = HashMap::new();
    let mut out_sources: Vec<Value> = Vec::with_capacity(source_arr.len() + scenes_arr.len());
    let mut out_groups: Vec<Value> = Vec::new();

    for src in source_arr {
        let sl_id = src["id"].as_str().unwrap_or("").trim().to_string();
        let out_name = allocate_unique_name(
            &mut used_names,
            src["name"].as_str().unwrap_or(""),
            "Imported Source",
        );
        if !sl_id.is_empty() {
            sl_id_to_name.insert(sl_id.clone(), out_name.clone());
        }
        let mut settings = src
            .get("settings")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let raw_type = src["type"].as_str().unwrap_or("").trim().to_string();
        let obs_type = if raw_type == "screen_capture" {
            translate_streamlabs_screen_capture(&mut settings).to_string()
        } else {
            raw_type
        };
        let filters = translate_streamlabs_filters(src.get("filters"));
        out_sources.push(json!({
            "id": obs_type,
            "name": out_name,
            "uuid": sl_id,
            "settings": Value::Object(settings),
            "filters": filters,
        }));
    }

    // Pre-register all scene names so nested scene items resolve regardless of scene order.
    let mut scene_out_names: Vec<(String, String)> = Vec::with_capacity(scenes_arr.len());
    for scene in scenes_arr {
        let sl_id = scene["id"].as_str().unwrap_or("").trim().to_string();
        let out_name = allocate_unique_name(
            &mut used_names,
            scene["name"].as_str().unwrap_or(""),
            "Scene",
        );
        if !sl_id.is_empty() {
            sl_id_to_name.insert(sl_id.clone(), out_name.clone());
        }
        scene_out_names.push((sl_id, out_name));
    }

    let mut scene_order: Vec<Value> = Vec::with_capacity(scenes_arr.len());
    let mut group_seq = 0usize;

    for (idx, scene) in scenes_arr.iter().enumerate() {
        let (sl_id, out_name) = &scene_out_names[idx];
        scene_order.push(json!({ "name": out_name }));

        let empty_vec = Vec::new();
        let raw_nodes = scene
            .get("sceneItems")
            .and_then(|s| s.get("items"))
            .and_then(Value::as_array)
            .unwrap_or(&empty_vec);
        let preferred_display = select_dual_output_display(raw_nodes, canvas_w, canvas_h);

        let mut node_by_id: HashMap<&str, &Value> = HashMap::new();
        let mut child_ids_in_folders: HashSet<&str> = HashSet::new();
        for node in raw_nodes {
            if !node_matches_display(node, preferred_display) {
                continue;
            }
            if let Some(nid) = node["id"].as_str() {
                node_by_id.insert(nid, node);
            }
            if node["sceneNodeType"].as_str() == Some("folder")
                && let Some(children) = node.get("childrenIds").and_then(Value::as_array)
            {
                for cid in children.iter().filter_map(Value::as_str) {
                    child_ids_in_folders.insert(cid);
                }
            }
        }

        let mut obs_items: Vec<Value> = Vec::new();
        for node in raw_nodes {
            if !node_matches_display(node, preferred_display) {
                continue;
            }
            let node_id = node["id"].as_str().unwrap_or("");
            if node["sceneNodeType"].as_str() == Some("folder") {
                group_seq += 1;
                let group_uuid = format!("sl_group_{group_seq}");
                let group_name = allocate_unique_name(
                    &mut used_names,
                    node["name"].as_str().unwrap_or(""),
                    "Folder",
                );
                let mut child_obs_items = Vec::new();
                if let Some(children) = node.get("childrenIds").and_then(Value::as_array) {
                    for cid in children.iter().filter_map(Value::as_str) {
                        if let Some(child_node) = node_by_id.get(cid).copied()
                            && child_node["sceneNodeType"].as_str() != Some("folder")
                        {
                            let src_id = child_node["sourceId"].as_str().unwrap_or("");
                            let target_name = sl_id_to_name
                                .get(src_id)
                                .map(String::as_str)
                                .unwrap_or(src_id);
                            child_obs_items.push(slobs_item_to_obs_item(
                                child_node,
                                target_name,
                                src_id,
                                (1.0, 1.0),
                                (1.0, 1.0),
                                false,
                            ));
                        }
                    }
                }
                out_groups.push(json!({
                    "id": "group",
                    "name": group_name,
                    "uuid": group_uuid,
                    "settings": { "items": child_obs_items },
                }));
                obs_items.push(json!({
                    "name": group_name,
                    "source_uuid": group_uuid,
                    "pos": { "x": 0.0, "y": 0.0 },
                    "scale": { "x": 1.0, "y": 1.0 },
                    "align": 5,
                    "visible": true,
                    "locked": false,
                }));
                continue;
            }
            if !node_id.is_empty() && child_ids_in_folders.contains(node_id) {
                continue;
            }
            let src_id = node["sourceId"].as_str().unwrap_or("");
            if src_id.is_empty() {
                continue;
            }
            let target_name = sl_id_to_name
                .get(src_id)
                .map(String::as_str)
                .unwrap_or(src_id);
            obs_items.push(slobs_item_to_obs_item(
                node,
                target_name,
                src_id,
                (1.0, 1.0),
                (1.0, 1.0),
                false,
            ));
        }

        let filters = translate_streamlabs_filters(scene.get("filters"));
        out_sources.push(json!({
            "id": "scene",
            "name": out_name,
            "uuid": sl_id,
            "settings": { "items": obs_items },
            "filters": filters,
        }));
    }

    let active_scene_id = root["activeSceneId"].as_str().unwrap_or("");
    let current_scene = sl_id_to_name
        .get(active_scene_id)
        .cloned()
        .or_else(|| scene_out_names.first().map(|(_, n)| n.clone()))
        .unwrap_or_default();
    let collection_name = fallback_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            root["name"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("Streamlabs Collection");

    Ok(json!({
        "name": collection_name,
        "current_scene": current_scene,
        "scene_order": scene_order,
        "sources": out_sources,
        "groups": out_groups,
    }))
}

fn resolve_overlay_asset_path(assets_dir: Option<&Path>, raw_filename: &str) -> String {
    let trimmed = raw_filename.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let normalized = trimmed.replace('\\', "/");
    if normalized.starts_with('/') || normalized.contains(':') {
        return String::new();
    }
    let mut rel = PathBuf::new();
    for seg in normalized.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return String::new();
        }
        rel.push(seg);
    }
    if rel.as_os_str().is_empty() {
        return String::new();
    }
    match assets_dir {
        Some(base) => base.join(rel).to_string_lossy().into_owned(),
        None => rel.to_string_lossy().into_owned(),
    }
}

/// Translates a Streamlabs `.overlay` package `config.json` (`ScenesNode` + `SlotsNode` with
/// normalized coordinates/scales) into OBS-shaped JSON for the shared converter.
/// Schema verified against `stream-labs/desktop/app/services/scene-collections/nodes/overlays/`.
fn translate_streamlabs_overlay_to_obs_json(
    root: &Value,
    canvas_w: f32,
    canvas_h: f32,
    assets_dir: Option<&Path>,
    fallback_name: Option<&str>,
) -> Result<Value, String> {
    let scenes_arr = root
        .get("scenes")
        .and_then(|s| s.get("items"))
        .and_then(Value::as_array)
        .ok_or_else(|| "Streamlabs overlay config is missing 'scenes.items'".to_string())?;

    let mut used_names: HashSet<String> = HashSet::new();
    let mut scene_id_to_name: HashMap<String, String> = HashMap::new();
    let mut scene_meta: Vec<(String, String)> = Vec::with_capacity(scenes_arr.len());
    for scene in scenes_arr {
        let sid = scene["sceneId"]
            .as_str()
            .or_else(|| scene["id"].as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let out_name = allocate_unique_name(
            &mut used_names,
            scene["name"].as_str().unwrap_or(""),
            "Scene",
        );
        if !sid.is_empty() {
            scene_id_to_name.insert(sid.clone(), out_name.clone());
        }
        scene_meta.push((sid, out_name));
    }

    let mut out_sources: Vec<Value> = Vec::new();
    let mut out_groups: Vec<Value> = Vec::new();
    let mut scene_order: Vec<Value> = Vec::with_capacity(scenes_arr.len());
    let mut slot_seq = 0usize;
    let mut group_seq = 0usize;

    let mut build_slot_item = |slot: &Value,
                               out_sources: &mut Vec<Value>,
                               used_names: &mut HashSet<String>|
     -> Option<Value> {
        let content = slot.get("content")?;
        let node_type = content["nodeType"].as_str().unwrap_or("").trim();
        let slot_name = slot["name"].as_str().unwrap_or("Overlay Layer").trim();
        let filters = translate_streamlabs_filters(slot.get("filters"));

        if node_type == "SceneSourceNode" {
            let target_sid = content["sceneId"].as_str().unwrap_or("").trim();
            let target_name = scene_id_to_name.get(target_sid)?.clone();
            let exp_w = json_f32(&content["width"], 1920.0).max(1.0);
            let exp_h = json_f32(&content["height"], 1080.0).max(1.0);
            return Some(slobs_item_to_obs_item(
                slot,
                &target_name,
                target_sid,
                (canvas_w, canvas_h),
                (exp_w, exp_h),
                false,
            ));
        }

        slot_seq += 1;
        let src_uuid = format!("slov_src_{slot_seq}");
        let src_name = allocate_unique_name(used_names, slot_name, "Overlay Layer");

        let (obs_type, settings, force_unit_scale) = match node_type {
            "ImageNode" | "IconLibraryNode" => {
                let file = resolve_overlay_asset_path(
                    assets_dir,
                    content["filename"].as_str().unwrap_or(""),
                );
                ("image_source", json!({ "file": file }), false)
            }
            "VideoNode" => {
                let file = resolve_overlay_asset_path(
                    assets_dir,
                    content["filename"].as_str().unwrap_or(""),
                );
                let mut map = content
                    .get("settings")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                map.insert("local_file".into(), Value::String(file));
                ("ffmpeg_source", Value::Object(map), false)
            }
            "TextNode" | "StreamlabelNode" => {
                let mut map = content
                    .get("settings")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                if !map.contains_key("text") {
                    map.insert("text".into(), Value::String(slot_name.to_string()));
                }
                ("text_gdiplus", Value::Object(map), false)
            }
            "WebcamNode" => ("dshow_input", json!({}), false),
            "GameCaptureNode" => ("game_capture", json!({}), true),
            "SmartBrowserNode" => (
                "browser_source",
                content
                    .get("settings")
                    .cloned()
                    .unwrap_or_else(|| json!({})),
                false,
            ),
            "WidgetNode" => {
                let settings = content
                    .get("settings")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let url = settings["url"].as_str().unwrap_or("").trim();
                if url.starts_with("http://") || url.starts_with("https://") {
                    ("browser_source", settings, false)
                } else {
                    ("streamlabs_widget", settings, false)
                }
            }
            other => (
                if other.is_empty() { "unknown" } else { other },
                json!({}),
                false,
            ),
        };

        out_sources.push(json!({
            "id": obs_type,
            "name": src_name,
            "uuid": src_uuid,
            "settings": settings,
            "filters": filters,
        }));

        Some(slobs_item_to_obs_item(
            slot,
            &src_name,
            &src_uuid,
            (canvas_w, canvas_h),
            (canvas_w, canvas_h),
            force_unit_scale,
        ))
    };

    for (idx, scene) in scenes_arr.iter().enumerate() {
        let (sid, out_name) = &scene_meta[idx];
        scene_order.push(json!({ "name": out_name }));

        let empty_vec = Vec::new();
        let raw_slots = scene
            .get("slots")
            .and_then(|s| s.get("items"))
            .and_then(Value::as_array)
            .unwrap_or(&empty_vec);
        let preferred_display = select_dual_output_display(raw_slots, canvas_w, canvas_h);

        let mut slot_by_id: HashMap<&str, &Value> = HashMap::new();
        let mut child_ids_in_folders: HashSet<&str> = HashSet::new();
        for slot in raw_slots {
            if !node_matches_display(slot, preferred_display) {
                continue;
            }
            if let Some(id) = slot["id"].as_str() {
                slot_by_id.insert(id, slot);
            }
            if slot["sceneNodeType"].as_str() == Some("folder")
                && let Some(children) = slot.get("childrenIds").and_then(Value::as_array)
            {
                for cid in children.iter().filter_map(Value::as_str) {
                    child_ids_in_folders.insert(cid);
                }
            }
        }

        let mut obs_items: Vec<Value> = Vec::new();
        for slot in raw_slots {
            if !node_matches_display(slot, preferred_display) {
                continue;
            }
            let slot_id = slot["id"].as_str().unwrap_or("");
            if slot["sceneNodeType"].as_str() == Some("folder") {
                group_seq += 1;
                let group_uuid = format!("slov_group_{group_seq}");
                let group_name = allocate_unique_name(
                    &mut used_names,
                    slot["name"].as_str().unwrap_or(""),
                    "Folder",
                );
                let mut child_obs_items = Vec::new();
                if let Some(children) = slot.get("childrenIds").and_then(Value::as_array) {
                    for cid in children.iter().filter_map(Value::as_str) {
                        if let Some(child_slot) = slot_by_id.get(cid).copied()
                            && child_slot["sceneNodeType"].as_str() != Some("folder")
                            && let Some(obs_item) =
                                build_slot_item(child_slot, &mut out_sources, &mut used_names)
                        {
                            child_obs_items.push(obs_item);
                        }
                    }
                }
                out_groups.push(json!({
                    "id": "group",
                    "name": group_name,
                    "uuid": group_uuid,
                    "settings": { "items": child_obs_items },
                }));
                obs_items.push(json!({
                    "name": group_name,
                    "source_uuid": group_uuid,
                    "pos": { "x": 0.0, "y": 0.0 },
                    "scale": { "x": 1.0, "y": 1.0 },
                    "align": 5,
                    "visible": true,
                    "locked": false,
                }));
                continue;
            }
            if !slot_id.is_empty() && child_ids_in_folders.contains(slot_id) {
                continue;
            }
            if let Some(obs_item) = build_slot_item(slot, &mut out_sources, &mut used_names) {
                obs_items.push(obs_item);
            }
        }

        out_sources.push(json!({
            "id": "scene",
            "name": out_name,
            "uuid": sid,
            "settings": { "items": obs_items },
        }));
    }

    let current_scene = scene_meta
        .first()
        .map(|(_, n)| n.clone())
        .unwrap_or_default();
    let collection_name = fallback_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Streamlabs Overlay");

    Ok(json!({
        "name": collection_name,
        "current_scene": current_scene,
        "scene_order": scene_order,
        "sources": out_sources,
        "groups": out_groups,
    }))
}

const MAX_BUNDLE_ASSET_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_BUNDLE_TOTAL_ASSET_BYTES: u64 = 128 * 1024 * 1024;

fn nested_target_id(layer: &ObsLayer) -> Option<&str> {
    if layer.kind != LayerKind::NestedScene {
        return None;
    }
    if !layer.nested_scene_id.trim().is_empty() {
        return Some(layer.nested_scene_id.trim());
    }
    if let Some(sid) = layer.payload.get("sceneId").and_then(Value::as_str)
        && !sid.trim().is_empty()
    {
        return Some(sid.trim());
    }
    let key = layer.source_key.trim();
    (!key.is_empty()).then_some(key)
}

fn select_scenes_with_nested_closure(
    scenes: &[ObsScene],
    selected_ids: &[String],
) -> (Vec<ObsScene>, Vec<String>) {
    if selected_ids.is_empty() {
        return (scenes.to_vec(), Vec::new());
    }
    let explicit: HashSet<&str> = selected_ids.iter().map(String::as_str).collect();
    let mut included: HashSet<String> = scenes
        .iter()
        .filter(|s| explicit.contains(s.id.as_str()))
        .map(|s| s.id.clone())
        .collect();
    let mut queue: Vec<String> = included.iter().cloned().collect();
    let by_id: HashMap<&str, &ObsScene> = scenes.iter().map(|s| (s.id.as_str(), s)).collect();
    while let Some(sid) = queue.pop() {
        let Some(sc) = by_id.get(sid.as_str()) else {
            continue;
        };
        for layer in &sc.layers {
            if let Some(target_id) = nested_target_id(layer)
                && by_id.contains_key(target_id)
                && included.insert(target_id.to_string())
            {
                queue.push(target_id.to_string());
            }
        }
    }
    let mut auto_included = Vec::new();
    let mut chosen = Vec::new();
    for sc in scenes {
        if included.contains(&sc.id) {
            if !explicit.contains(sc.id.as_str()) {
                auto_included.push(sc.name.clone());
            }
            chosen.push(sc.clone());
        }
    }
    (chosen, auto_included)
}

fn sanitize_export_asset_filename(path: &Path) -> String {
    let raw = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("asset.bin");
    let clean: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let trimmed = clean.trim_matches('.');
    if trimmed.is_empty() {
        "asset.bin".to_string()
    } else {
        trimmed.to_string()
    }
}

fn collect_layer_asset_paths(layer: &ObsLayer, out: &mut Vec<String>) {
    match layer.kind {
        LayerKind::Image => {
            let p = layer.image_path.trim();
            if !p.is_empty() {
                out.push(p.to_string());
            }
        }
        LayerKind::Media => {
            let p = layer.media_path.trim();
            if !p.is_empty() {
                out.push(p.to_string());
            }
        }
        LayerKind::ImageSlideshow => {
            for p in &layer.slideshow_paths {
                let t = p.trim();
                if !t.is_empty() {
                    out.push(t.to_string());
                }
            }
            let first = layer.image_path.trim();
            if !first.is_empty() {
                out.push(first.to_string());
            }
        }
        _ => {}
    }
    for flt in &layer.filters {
        if flt.kind == VisualFilterKind::ApplyLut {
            let p = flt.lut_path.trim();
            if !p.is_empty() {
                out.push(p.to_string());
            }
        }
    }
}

fn sanitize_exported_layer(layer: &mut ObsLayer, strip_browser_urls: bool) {
    match layer.kind {
        LayerKind::Browser => {
            layer.image_path.clear();
            if strip_browser_urls {
                layer.source_key.clear();
                if let Some(obj) = layer.payload.as_object_mut() {
                    obj.insert("url".into(), Value::String(String::new()));
                }
            }
        }
        LayerKind::Color | LayerKind::Text | LayerKind::AlertBox | LayerKind::ViewerWishes => {
            // Runtime-generated PNG caches under .userdata are regenerated on import.
            layer.image_path.clear();
        }
        _ => {}
    }
}

fn rewrite_layer_assets_for_bundle(layer: &mut ObsLayer, remap: &HashMap<String, String>) {
    let map_path = |raw: &str| -> Option<String> {
        let key = raw.trim().to_ascii_lowercase();
        remap.get(&key).cloned()
    };
    match layer.kind {
        LayerKind::Image => {
            if let Some(rel) = map_path(&layer.image_path) {
                layer.image_path = rel.clone();
                layer.source_key = rel.clone();
                if !layer.payload.is_object() {
                    layer.payload = json!({});
                }
                layer.payload["path"] = Value::String(rel);
            }
        }
        LayerKind::Media => {
            if let Some(rel) = map_path(&layer.media_path) {
                layer.media_path = rel.clone();
                layer.source_key = rel.clone();
                if !layer.payload.is_object() {
                    layer.payload = json!({});
                }
                layer.payload["path"] = Value::String(rel);
            }
        }
        LayerKind::ImageSlideshow => {
            for p in &mut layer.slideshow_paths {
                if let Some(rel) = map_path(p) {
                    *p = rel;
                }
            }
            if let Some(rel) = map_path(&layer.image_path) {
                layer.image_path = rel.clone();
                layer.source_key = rel;
            } else if let Some(first) = layer.slideshow_paths.first() {
                layer.image_path = first.clone();
                layer.source_key = first.clone();
            }
        }
        _ => {}
    }
    for flt in &mut layer.filters {
        if flt.kind == VisualFilterKind::ApplyLut
            && let Some(rel) = map_path(&flt.lut_path)
        {
            flt.lut_path = rel;
        }
    }
}

fn resolve_bundled_relative_path(raw: &str, assets_dir: &Path) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = trimmed.replace('\\', "/");
    if !normalized.starts_with("assets/") {
        return None;
    }
    let mut rel = PathBuf::new();
    for part in normalized.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains(':') {
            return None;
        }
        rel.push(part);
    }
    let full = assets_dir.join(rel);
    full.is_file().then(|| full.to_string_lossy().to_string())
}

fn resolve_imported_layer_bundle_assets(layer: &mut ObsLayer, assets_dir: &Path) {
    match layer.kind {
        LayerKind::Image => {
            if let Some(abs) = resolve_bundled_relative_path(&layer.image_path, assets_dir) {
                layer.image_path = abs.clone();
                layer.source_key = abs.clone();
                if !layer.payload.is_object() {
                    layer.payload = json!({});
                }
                layer.payload["path"] = Value::String(abs);
            }
        }
        LayerKind::Media => {
            if let Some(abs) = resolve_bundled_relative_path(&layer.media_path, assets_dir) {
                layer.media_path = abs.clone();
                layer.source_key = abs.clone();
                if !layer.payload.is_object() {
                    layer.payload = json!({});
                }
                layer.payload["path"] = Value::String(abs);
            }
        }
        LayerKind::ImageSlideshow => {
            for p in &mut layer.slideshow_paths {
                if let Some(abs) = resolve_bundled_relative_path(p, assets_dir) {
                    *p = abs;
                }
            }
            if let Some(abs) = resolve_bundled_relative_path(&layer.image_path, assets_dir) {
                layer.image_path = abs.clone();
                layer.source_key = abs;
            } else if let Some(first) = layer.slideshow_paths.first() {
                layer.image_path = first.clone();
                layer.source_key = first.clone();
            }
        }
        _ => {}
    }
    for flt in &mut layer.filters {
        if flt.kind == VisualFilterKind::ApplyLut
            && let Some(abs) = resolve_bundled_relative_path(&flt.lut_path, assets_dir)
        {
            flt.lut_path = abs;
        }
    }
}

/// Computes scene, layer, browser URL, and local asset counts/sizes for the Export Scenes modal.
pub fn summarize_scene_export(
    profile: &ObsProfile,
    opts: &SceneExportOptions,
) -> SceneExportSummary {
    let (selected_scenes, auto_included_nested) =
        select_scenes_with_nested_closure(&profile.scenes, &opts.selected_scene_ids);
    let other_scenes: &[ObsScene] = if opts.include_other_layout {
        profile
            .other_layout
            .as_ref()
            .map(|l| l.scenes.as_slice())
            .unwrap_or(&[])
    } else {
        &[]
    };

    let mut summary = SceneExportSummary {
        scene_count: selected_scenes.len(),
        auto_included_nested,
        other_layout_scenes: other_scenes.len(),
        ..SceneExportSummary::default()
    };

    let mut seen_assets = HashSet::new();
    let mut raw_paths = Vec::new();
    for sc in selected_scenes.iter().chain(other_scenes.iter()) {
        for layer in &sc.layers {
            if layer.kind != LayerKind::Group {
                summary.layer_count += 1;
            }
            if layer.kind == LayerKind::Browser {
                let url = layer
                    .payload
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or(&layer.source_key)
                    .trim();
                if !url.is_empty() {
                    summary.browser_url_count += 1;
                }
            }
            raw_paths.clear();
            collect_layer_asset_paths(layer, &mut raw_paths);
            for p in &raw_paths {
                let key = p.to_ascii_lowercase();
                if !seen_assets.insert(key) {
                    continue;
                }
                let path = Path::new(p);
                if let Ok(meta) = std::fs::metadata(path)
                    && meta.is_file()
                {
                    summary.local_asset_count += 1;
                    summary.local_asset_bytes =
                        summary.local_asset_bytes.saturating_add(meta.len());
                } else {
                    summary.missing_asset_count += 1;
                }
            }
        }
    }
    summary
}

/// Exports scenes using explicit options: either lightweight JSON (`.json`) or a portable
/// `.ttls` ZIP archive bundling local images, media files, and LUTs.
pub fn export_lite_scenes_with_options(
    profile: &ObsProfile,
    opts: &SceneExportOptions,
) -> Result<Vec<u8>, String> {
    let (mut scenes, _) =
        select_scenes_with_nested_closure(&profile.scenes, &opts.selected_scene_ids);
    if scenes.is_empty() {
        return Err("Select at least one scene to export.".into());
    }

    let active_scene_id = profile
        .scenes
        .get(profile.active_scene_idx)
        .map(|s| s.id.as_str())
        .unwrap_or("");
    let active_scene_idx = scenes
        .iter()
        .position(|s| s.id == active_scene_id)
        .unwrap_or(0);

    let mut other_layout = if opts.include_other_layout {
        profile
            .other_layout
            .clone()
            .filter(|l| !l.scenes.is_empty() && l.width > 0 && l.height > 0)
    } else {
        None
    };

    for sc in &mut scenes {
        for layer in &mut sc.layers {
            sanitize_exported_layer(layer, opts.strip_browser_urls);
        }
    }
    if let Some(other) = &mut other_layout {
        for sc in &mut other.scenes {
            for layer in &mut sc.layers {
                sanitize_exported_layer(layer, opts.strip_browser_urls);
            }
        }
    }

    if opts.format == SceneExportFormat::Json {
        let data = json!({
            "format": "studio-lite-scenes-v1",
            "width": profile.width,
            "height": profile.height,
            "active_scene_idx": active_scene_idx,
            "scenes": scenes,
            "other_layout": other_layout,
        });
        let bytes = serde_json::to_vec_pretty(&data).map_err(|e| e.to_string())?;
        if bytes.len() > 16 * 1024 * 1024 {
            return Err("Scene collection exceeds the 16 MB JSON import limit.".into());
        }
        return Ok(bytes);
    }

    // Portable `.ttls` ZIP bundle: collect deduplicated local assets, rewrite paths to
    // relative `assets/<idx>_<filename>`, and package with `scenes.json`.
    let mut remap: HashMap<String, String> = HashMap::new();
    let mut zip_entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut total_asset_bytes: u64 = 0;
    let mut raw_paths = Vec::new();

    for sc in scenes
        .iter()
        .chain(other_layout.iter().flat_map(|o| o.scenes.iter()))
    {
        for layer in &sc.layers {
            raw_paths.clear();
            collect_layer_asset_paths(layer, &mut raw_paths);
            for raw in &raw_paths {
                let key = raw.to_ascii_lowercase();
                if remap.contains_key(&key) {
                    continue;
                }
                let src = Path::new(raw);
                let Ok(meta) = std::fs::metadata(src) else {
                    continue;
                };
                if !meta.is_file() {
                    continue;
                }
                if meta.len() > MAX_BUNDLE_ASSET_FILE_BYTES {
                    return Err(format!(
                        "Asset '{}' is {} MB (exceeds {} MB per-file bundle limit). Export as .json instead.",
                        src.file_name().and_then(|n| n.to_str()).unwrap_or(raw),
                        meta.len() / (1024 * 1024),
                        MAX_BUNDLE_ASSET_FILE_BYTES / (1024 * 1024)
                    ));
                }
                total_asset_bytes = total_asset_bytes.saturating_add(meta.len());
                if total_asset_bytes > MAX_BUNDLE_TOTAL_ASSET_BYTES {
                    return Err(format!(
                        "Bundled media exceeds {} MB total limit. Export as .json or deselect scenes with large videos.",
                        MAX_BUNDLE_TOTAL_ASSET_BYTES / (1024 * 1024)
                    ));
                }
                let file_bytes = std::fs::read(src)
                    .map_err(|e| format!("Failed reading asset '{}': {e}", src.display()))?;
                let idx = zip_entries.len();
                let rel = format!("assets/{idx}_{}", sanitize_export_asset_filename(src));
                remap.insert(key, rel.clone());
                zip_entries.push((rel, file_bytes));
            }
        }
    }

    for sc in &mut scenes {
        for layer in &mut sc.layers {
            rewrite_layer_assets_for_bundle(layer, &remap);
        }
    }
    if let Some(other) = &mut other_layout {
        for sc in &mut other.scenes {
            for layer in &mut sc.layers {
                rewrite_layer_assets_for_bundle(layer, &remap);
            }
        }
    }

    let manifest = json!({
        "format": "studio-lite-scenes-v1",
        "bundle_assets": true,
        "width": profile.width,
        "height": profile.height,
        "active_scene_idx": active_scene_idx,
        "scenes": scenes,
        "other_layout": other_layout,
    });
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    let mut all_entries = Vec::with_capacity(zip_entries.len() + 1);
    all_entries.push(("scenes.json".to_string(), manifest_bytes));
    all_entries.extend(zip_entries);
    studio_core::zip_extract::write_zip_entries(&all_entries)
}

/// Include only scene data. The user can restore each orientation independently.
#[cfg(test)]
pub(crate) fn export_lite_scenes(profile: &ObsProfile) -> Result<Vec<u8>, String> {
    export_lite_scenes_with_options(
        profile,
        &SceneExportOptions {
            format: SceneExportFormat::Json,
            selected_scene_ids: Vec::new(),
            include_other_layout: true,
            strip_browser_urls: false,
        },
    )
}

/// Regenerates all scene, layer, group, filter, and nested-scene IDs for a list of TikTok Rust Lite
/// scenes and resolves any bundled relative `assets/...` paths against `assets_dir`.
fn regenerate_studio_lite_scenes(
    mut scenes: Vec<ObsScene>,
    assets_dir: Option<&Path>,
    id_gen: &mut dyn FnMut(&str) -> String,
) -> (Vec<ObsScene>, usize, Vec<String>) {
    let mut scene_id_map: HashMap<String, String> = HashMap::new();
    for sc in &mut scenes {
        let new_id = id_gen("scene");
        scene_id_map.insert(sc.id.clone(), new_id.clone());
        sc.id = new_id;
    }

    let mut imported_sources = 0usize;
    let mut skipped_sources = Vec::new();
    for sc in &mut scenes {
        let mut layer_id_map: HashMap<String, String> = HashMap::new();
        for layer in &mut sc.layers {
            let prefix = match layer.kind {
                LayerKind::Browser => "browser",
                LayerKind::Group => "group",
                _ => "layer",
            };
            let new_id = id_gen(prefix);
            layer_id_map.insert(layer.id.clone(), new_id.clone());
            layer.id = new_id;
            for flt in &mut layer.filters {
                flt.id = id_gen("flt");
            }
            if layer.kind == LayerKind::Browser {
                // Phase 3 invariant: Browser frame paths are computed at runtime from layer.id.
                layer.image_path.clear();
            }
            if let Some(dir) = assets_dir {
                resolve_imported_layer_bundle_assets(layer, dir);
            }
        }
        let mut kept_layers = Vec::with_capacity(sc.layers.len());
        for mut layer in std::mem::take(&mut sc.layers) {
            if let Some(old_gid) = layer.group_id.take() {
                layer.group_id = layer_id_map.get(&old_gid).cloned();
            }
            if layer.kind == LayerKind::NestedScene {
                let target_old = nested_target_id(&layer).unwrap_or("");
                if let Some(new_sid) = scene_id_map.get(target_old) {
                    layer.nested_scene_id = new_sid.clone();
                    layer.source_key = new_sid.clone();
                    layer.payload = json!({ "sceneId": new_sid });
                } else {
                    skipped_sources.push(format!("{} (nested scene not found)", layer.name));
                    continue;
                }
            }
            if layer.kind != LayerKind::Group {
                imported_sources += 1;
            }
            kept_layers.push(layer);
        }
        sc.layers = kept_layers;
    }
    (scenes, imported_sources, skipped_sources)
}

/// Imports scenes directly from a TikTok Rust Lite profile JSON (`obs_studio_profile.json`)
/// or exported scene bundle (`scenes.json`), regenerating all scene, layer, group, and filter IDs
/// so merging into an existing profile never causes ID collisions.
fn parse_studio_lite_profile_scenes(
    root: &Value,
    assets_dir: Option<&Path>,
    fallback_name: Option<&str>,
    id_gen: &mut dyn FnMut(&str) -> String,
) -> Result<ObsImportReport, String> {
    let scenes_val = root
        .get("scenes")
        .ok_or_else(|| "TikTok Rust Lite profile is missing 'scenes'".to_string())?;
    let raw_scenes: Vec<ObsScene> = serde_json::from_value(scenes_val.clone())
        .map_err(|e| format!("Invalid TikTok Rust Lite scenes JSON: {e}"))?;
    if raw_scenes.is_empty() {
        return Err("TikTok Rust Lite profile contains no scenes".into());
    }

    let (scenes, imported_sources, skipped_sources) =
        regenerate_studio_lite_scenes(raw_scenes, assets_dir, id_gen);

    let active_scene_index = root
        .get("active_scene_idx")
        .and_then(Value::as_u64)
        .map(|i| (i as usize).min(scenes.len().saturating_sub(1)))
        .unwrap_or(0);
    let collection_name = fallback_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("TikTok Rust Lite Profile")
        .to_string();

    Ok(ObsImportReport {
        source_app: ImportSourceApp::StudioLite,
        collection_name,
        scenes,
        active_scene_index,
        imported_sources,
        skipped_sources,
        other_layout: None,
    })
}

fn parse_studio_lite_other_layout(
    layout: &Value,
    assets_dir: Option<&Path>,
    id_gen: &mut dyn FnMut(&str) -> String,
) -> Option<SceneLayout> {
    let w = layout.get("width").and_then(Value::as_i64)?;
    let h = layout.get("height").and_then(Value::as_i64)?;
    if !(1..=32768).contains(&w) || !(1..=32768).contains(&h) {
        return None;
    }
    let scenes_val = layout.get("scenes")?;
    let raw_scenes: Vec<ObsScene> = serde_json::from_value(scenes_val.clone()).ok()?;
    if raw_scenes.is_empty() {
        return None;
    }
    let (scenes, _, _) = regenerate_studio_lite_scenes(raw_scenes, assets_dir, id_gen);
    let active_scene_idx = layout
        .get("active_scene_idx")
        .and_then(Value::as_u64)
        .map(|i| (i as usize).min(scenes.len().saturating_sub(1)))
        .unwrap_or(0);
    Some(SceneLayout {
        width: w as i32,
        height: h as i32,
        scenes,
        active_scene_idx,
    })
}

/// Auto-detects and parses an OBS Studio scene collection JSON, Streamlabs Desktop local JSON,
/// Streamlabs `.overlay` `config.json`, or TikTok Rust Lite profile JSON into TikTok Rust Lite
/// scenes and layers.
pub fn parse_scene_collection_with_assets(
    json_str: &str,
    canvas_w: f32,
    canvas_h: f32,
    catalog: &HardwareCatalog,
    assets_dir: Option<&Path>,
    fallback_name: Option<&str>,
    id_gen: &mut dyn FnMut(&str) -> String,
) -> Result<ObsImportReport, String> {
    let trimmed = json_str.trim_start_matches('\u{feff}').trim();
    let root: Value =
        serde_json::from_str(trimmed).map_err(|e| format!("Invalid scene collection JSON: {e}"))?;

    if root["nodeType"].as_str() == Some("RootNode") {
        let is_overlay = root
            .get("scenes")
            .and_then(|s| s.get("nodeType"))
            .and_then(Value::as_str)
            == Some("ScenesNode")
            || root
                .get("scenes")
                .and_then(|s| s.get("items"))
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .is_some_and(|sc| sc.get("slots").is_some());
        if is_overlay {
            let translated = translate_streamlabs_overlay_to_obs_json(
                &root,
                canvas_w,
                canvas_h,
                assets_dir,
                fallback_name,
            )?;
            return parse_obs_root_value(
                &translated,
                ImportSourceApp::StreamlabsOverlay,
                canvas_w,
                canvas_h,
                catalog,
                id_gen,
            );
        }
        let translated =
            translate_streamlabs_desktop_to_obs_json(&root, canvas_w, canvas_h, fallback_name)?;
        return parse_obs_root_value(
            &translated,
            ImportSourceApp::StreamlabsDesktop,
            canvas_w,
            canvas_h,
            catalog,
            id_gen,
        );
    }

    if root.get("sources").and_then(Value::as_array).is_some() {
        return parse_obs_root_value(
            &root,
            ImportSourceApp::ObsStudio,
            canvas_w,
            canvas_h,
            catalog,
            id_gen,
        );
    }

    if root
        .get("scenes")
        .and_then(Value::as_array)
        .is_some_and(|arr| arr.iter().any(|s| s.get("layers").is_some()))
    {
        let bundle_dir = if root["bundle_assets"].as_bool().unwrap_or(false) {
            assets_dir
        } else {
            None
        };
        if root["format"] == "studio-lite-scenes-v1" {
            let target = (canvas_w as i32, canvas_h as i32);
            let candidates = [&root, &root["other_layout"]];
            let matched_idx = candidates
                .iter()
                .position(|l| {
                    let (Some(w), Some(h)) = (l["width"].as_i64(), l["height"].as_i64()) else {
                        return false;
                    };
                    (1..=32768).contains(&w)
                        && (1..=32768).contains(&h)
                        && (h > w) == (target.1 > target.0)
                })
                .ok_or("This export only contains the other orientation. Switch canvas orientation before importing.")?;
            let layout = candidates[matched_idx];
            let alt_layout = candidates[1 - matched_idx];
            let size = (
                layout["width"].as_i64().unwrap() as i32,
                layout["height"].as_i64().unwrap() as i32,
            );
            let mut report =
                parse_studio_lite_profile_scenes(layout, bundle_dir, fallback_name, id_gen)?;
            if size != target {
                for scene in &mut report.scenes {
                    scene.resize_canvas(size, target);
                }
            }
            report.other_layout = parse_studio_lite_other_layout(alt_layout, bundle_dir, id_gen);
            return Ok(report);
        }
        let mut report =
            parse_studio_lite_profile_scenes(&root, bundle_dir, fallback_name, id_gen)?;
        report.other_layout =
            parse_studio_lite_other_layout(&root["other_layout"], bundle_dir, id_gen);
        return Ok(report);
    }

    Err(
        "Unrecognized scene collection format (expected OBS Studio .json, Streamlabs .json/.overlay, or TikTok Rust Lite profile)"
            .to_string(),
    )
}

#[cfg(test)]
/// Parses an OBS Studio, Streamlabs Desktop, or TikTok Rust Lite scene collection JSON string into
/// TikTok Rust Lite scenes and layers.
pub fn parse_obs_scene_collection(
    json_str: &str,
    canvas_w: f32,
    canvas_h: f32,
    catalog: &HardwareCatalog,
    id_gen: &mut dyn FnMut(&str) -> String,
) -> Result<ObsImportReport, String> {
    parse_scene_collection_with_assets(json_str, canvas_w, canvas_h, catalog, None, None, id_gen)
}

fn parse_obs_root_value(
    root: &Value,
    source_app: ImportSourceApp,
    canvas_w: f32,
    canvas_h: f32,
    catalog: &HardwareCatalog,
    id_gen: &mut dyn FnMut(&str) -> String,
) -> Result<ObsImportReport, String> {
    let sources = root
        .get("sources")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            "Not an OBS Studio scene collection (missing 'sources' array)".to_string()
        })?;

    let mut by_name: HashMap<String, &Value> = HashMap::new();
    let mut by_uuid: HashMap<String, &Value> = HashMap::new();
    let mut scene_sources: Vec<&Value> = Vec::new();
    for src in sources {
        if let Some(n) = src["name"].as_str() {
            by_name.insert(n.to_string(), src);
        }
        if let Some(u) = src["uuid"].as_str()
            && !u.is_empty()
        {
            by_uuid.insert(u.to_string(), src);
        }
        if normalize_obs_id(src) == "scene" {
            scene_sources.push(src);
        }
    }
    if let Some(groups) = root.get("groups").and_then(Value::as_array) {
        for g in groups {
            if let Some(n) = g["name"].as_str() {
                by_name.entry(n.to_string()).or_insert(g);
            }
            if let Some(u) = g["uuid"].as_str()
                && !u.is_empty()
            {
                by_uuid.entry(u.to_string()).or_insert(g);
            }
        }
    }

    if scene_sources.is_empty() {
        return Err("OBS scene collection contains no scenes".to_string());
    }

    // Order scenes according to `scene_order`, then append any unlisted scenes.
    let mut ordered_scene_names: Vec<String> = Vec::new();
    let mut seen_scenes: HashSet<String> = HashSet::new();
    if let Some(order) = root.get("scene_order").and_then(Value::as_array) {
        for entry in order {
            if let Some(name) = entry["name"].as_str()
                && by_name
                    .get(name)
                    .is_some_and(|s| normalize_obs_id(s) == "scene")
                && seen_scenes.insert(name.to_string())
            {
                ordered_scene_names.push(name.to_string());
            }
        }
    }
    for src in &scene_sources {
        if let Some(name) = src["name"].as_str()
            && seen_scenes.insert(name.to_string())
        {
            ordered_scene_names.push(name.to_string());
        }
    }

    // Pre-allocate scene IDs so nested scene sources can resolve target scene IDs in one pass.
    let mut scene_name_to_id: HashMap<String, String> = HashMap::new();
    for name in &ordered_scene_names {
        scene_name_to_id.insert(name.clone(), id_gen("scene"));
    }

    let mut out_scenes: Vec<ObsScene> = Vec::with_capacity(ordered_scene_names.len());
    let mut imported_sources = 0usize;
    let mut skipped_sources: Vec<String> = Vec::new();

    for scene_name in &ordered_scene_names {
        let Some(scene_val) = by_name.get(scene_name).copied() else {
            continue;
        };
        let scene_id = scene_name_to_id
            .get(scene_name)
            .cloned()
            .unwrap_or_else(|| id_gen("scene"));
        let items = scene_val
            .get("settings")
            .and_then(|s| s.get("items"))
            .and_then(Value::as_array);
        let mut layers: Vec<ObsLayer> = Vec::new();

        if let Some(items) = items {
            for item in items {
                let item_name = item["name"].as_str().unwrap_or("");
                let item_uuid = item["source_uuid"].as_str().unwrap_or("");
                let Some(src) = (!item_uuid.is_empty())
                    .then(|| by_uuid.get(item_uuid).copied())
                    .flatten()
                    .or_else(|| by_name.get(item_name).copied())
                else {
                    if !item_name.is_empty() {
                        skipped_sources.push(format!("{item_name} (missing source)"));
                    }
                    continue;
                };

                if normalize_obs_id(src) == "group" {
                    let group_id = id_gen("group");
                    let group_visible =
                        item.get("visible").and_then(Value::as_bool).unwrap_or(true);
                    let group_locked = item.get("locked").and_then(Value::as_bool).unwrap_or(false);
                    let group_name = src["name"].as_str().unwrap_or(item_name).trim().to_string();
                    let mut group_layer = ObsLayer {
                        id: group_id.clone(),
                        name: if group_name.is_empty() {
                            "Group".into()
                        } else {
                            group_name
                        },
                        kind: LayerKind::Group,
                        visible: group_visible,
                        locked: group_locked,
                        width: canvas_w,
                        height: canvas_h,
                        source_width: canvas_w,
                        source_height: canvas_h,
                        ..ObsLayer::default()
                    };
                    apply_obs_item_transform(&mut group_layer, item, canvas_w, canvas_h);
                    // OBS group children carry coordinates relative to the
                    // group item, whose pos/scale/flip transform places them
                    // on the canvas. Bake that whole transform into each
                    // child (below) and reset the header to the identity
                    // rect in-app groups are created with: group children in
                    // this app carry absolute canvas coordinates, and
                    // `flatten_scene_layers` applies a non-identity header
                    // transform on top of them, so leaving the OBS transform
                    // on the header would move/scale children twice. The
                    // scale is also baked, which the old offset-only import
                    // dropped entirely.
                    let (gx, gy, gw, gh) = (
                        group_layer.x,
                        group_layer.y,
                        group_layer.width,
                        group_layer.height,
                    );
                    let eff_w = (canvas_w - group_layer.crop_left - group_layer.crop_right)
                        .max(1.0);
                    let eff_h = (canvas_h - group_layer.crop_top - group_layer.crop_bottom)
                        .max(1.0);
                    let gsx = if gw.is_finite() && gw > 0.0 {
                        gw / eff_w
                    } else {
                        1.0
                    };
                    let gsy = if gh.is_finite() && gh > 0.0 {
                        gh / eff_h
                    } else {
                        1.0
                    };
                    let (gflip_h, gflip_v) = (group_layer.flip_h, group_layer.flip_v);
                    // The group item's own crop shifts the visible window
                    // inside group space: children are placed relative to
                    // the crop origin, not the group origin.
                    let (gcrop_l, gcrop_t) = (group_layer.crop_left, group_layer.crop_top);
                    group_layer.x = 0.0;
                    group_layer.y = 0.0;
                    group_layer.width = canvas_w;
                    group_layer.height = canvas_h;
                    group_layer.source_width = canvas_w;
                    group_layer.source_height = canvas_h;
                    group_layer.crop_left = 0.0;
                    group_layer.crop_top = 0.0;
                    group_layer.crop_right = 0.0;
                    group_layer.crop_bottom = 0.0;
                    group_layer.flip_h = false;
                    group_layer.flip_v = false;

                    if let Some(sub_items) = src
                        .get("settings")
                        .and_then(|s| s.get("items"))
                        .and_then(Value::as_array)
                    {
                        for sub in sub_items {
                            let sub_name = sub["name"].as_str().unwrap_or("");
                            let sub_uuid = sub["source_uuid"].as_str().unwrap_or("");
                            let Some(sub_src) = (!sub_uuid.is_empty())
                                .then(|| by_uuid.get(sub_uuid).copied())
                                .flatten()
                                .or_else(|| by_name.get(sub_name).copied())
                            else {
                                continue;
                            };
                            match convert_obs_source_to_layer(
                                sub_src,
                                sub,
                                canvas_w,
                                canvas_h,
                                catalog,
                                &scene_name_to_id,
                                scene_name,
                                id_gen,
                            ) {
                                Ok(mut child) => {
                                    child.group_id = Some(group_id.clone());
                                    child.x = if gflip_h {
                                        gx + gw - (child.x + child.width - gcrop_l) * gsx
                                    } else {
                                        gx + (child.x - gcrop_l) * gsx
                                    };
                                    child.y = if gflip_v {
                                        gy + gh - (child.y + child.height - gcrop_t) * gsy
                                    } else {
                                        gy + (child.y - gcrop_t) * gsy
                                    };
                                    child.width *= gsx;
                                    child.height *= gsy;
                                    if gflip_h {
                                        child.flip_h = !child.flip_h;
                                    }
                                    if gflip_v {
                                        child.flip_v = !child.flip_v;
                                    }
                                    layers.push(child);
                                    imported_sources += 1;
                                }
                                Err(skip_reason) => skipped_sources.push(skip_reason),
                            }
                        }
                    }
                    layers.push(group_layer);
                    continue;
                }

                match convert_obs_source_to_layer(
                    src,
                    item,
                    canvas_w,
                    canvas_h,
                    catalog,
                    &scene_name_to_id,
                    scene_name,
                    id_gen,
                ) {
                    Ok(layer) => {
                        layers.push(layer);
                        imported_sources += 1;
                    }
                    Err(skip_reason) => skipped_sources.push(skip_reason),
                }
            }
        }

        out_scenes.push(ObsScene {
            id: scene_id,
            name: scene_name.clone(),
            layers,
        });
    }

    let current_scene = root["current_scene"].as_str().unwrap_or("");
    let active_scene_index = out_scenes
        .iter()
        .position(|s| s.name == current_scene)
        .unwrap_or(0);
    let collection_name = root["name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("OBS Collection")
        .to_string();

    Ok(ObsImportReport {
        source_app,
        collection_name,
        scenes: out_scenes,
        active_scene_index,
        imported_sources,
        skipped_sources,
        other_layout: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_catalog() -> HardwareCatalog {
        HardwareCatalog {
            monitors: vec![SourceCandidate {
                kind: LayerKind::Monitor,
                key: "mon_0".into(),
                label: "Display 1 (1920x1080)".into(),
                payload: json!({ "name": "DISPLAY1", "rect": { "left": 0, "top": 0, "right": 1920, "bottom": 1080 } }),
                source_width: 1920.0,
                source_height: 1080.0,
            }],
            games: vec![SourceCandidate {
                kind: LayerKind::Game,
                key: "game_123".into(),
                label: "[valorant.exe] VALORANT".into(),
                payload: json!({ "hwnd": "123", "executeName": "valorant.exe", "titleName": "VALORANT" }),
                source_width: 1920.0,
                source_height: 1080.0,
            }],
            ..HardwareCatalog::default()
        }
    }

    #[test]
    fn game_import_does_not_pin_a_launcher_or_unrelated_window_before_reconnect() {
        let mut catalog = test_catalog();
        let candidate = &mut catalog.games[0];
        candidate.payload = json!({
            "hwnd": 123, "executeName": "javaw.exe", "titleName": "Minecraft Launcher"
        });
        assert!(match_game_candidate("Minecraft", "GLFW30", "javaw.exe", &catalog).is_none());
        assert!(
            match_game_candidate("VALORANT", "UnrealWindow", "valorant.exe", &catalog).is_none()
        );

        let mut game = catalog.games[0].clone();
        game.payload = json!({
            "hwnd": "124", "executeName": "C:\\bin\\javaw.exe", "titleName": "Minecraft", "className": "GLFW30"
        });
        catalog.games.push(game.clone());
        catalog.windows.push(game);
        let resolved = match_game_candidate("Minecraft", "GLFW30", "javaw.exe", &catalog).unwrap();
        assert_eq!(resolved.payload["hwnd"], "124");
        catalog.windows[0].payload["hwnd"] = json!(125);
        assert!(match_game_candidate("Minecraft", "GLFW30", "javaw.exe", &catalog).is_none());
    }

    #[test]
    fn obs_window_spec_and_abgr_color_decode_accurately() {
        assert_eq!(
            parse_obs_window_spec("My#3A Game:SDL_app:airplay-windows.exe"),
            (
                "My: Game".to_string(),
                "SDL_app".to_string(),
                "airplay-windows.exe".to_string()
            )
        );
        // OBS ABGR 0xFF00CC44 => R=0x44, G=0xCC, B=0x00, A=0xFF
        assert_eq!(obs_abgr_to_rgba(0xff00_cc44, 255), [0x44, 0xcc, 0x00, 0xff]);
    }

    #[test]
    fn parse_obs_scene_collection_maps_sources_transforms_filters_and_skips_plugins() {
        let obs_json = r#"{
            "name": "Stream Setup",
            "current_scene": "Main",
            "scene_order": [{ "name": "Main" }, { "name": "BRB" }],
            "sources": [
                {
                    "id": "scene",
                    "name": "Main",
                    "settings": {
                        "items": [
                            { "name": "Display", "visible": true, "pos": {"x": 0, "y": 0}, "scale": {"x": 1, "y": 1}, "align": 5 },
                            { "name": "Valorant", "visible": true, "pos": {"x": 0, "y": 0}, "scale": {"x": 1, "y": 1}, "bounds_type": 2, "bounds": {"x": 1920, "y": 1080}, "align": 5 },
                            { "name": "Alert", "visible": true, "pos": {"x": 960, "y": 540}, "scale": {"x": 1, "y": 1}, "align": 0, "crop_left": 10 },
                            { "name": "UnsafeBrowser", "visible": true, "pos": {"x": 0, "y": 0} },
                            { "name": "AirPlay Plugin", "visible": false, "pos": {"x": 0, "y": 0} },
                            { "name": "Banner", "visible": true, "pos": {"x": 20, "y": 40}, "scale": {"x": 1, "y": 1}, "align": 5 }
                        ]
                    }
                },
                {
                    "id": "scene",
                    "name": "BRB",
                    "settings": {
                        "items": [
                            { "name": "BG", "visible": true, "pos": {"x": 0, "y": 0}, "scale": {"x": 1, "y": 1}, "align": 5 },
                            { "name": "Main", "visible": true, "pos": {"x": 0, "y": 0}, "scale": {"x": 0.5, "y": 0.5}, "align": 5 }
                        ]
                    }
                },
                { "id": "monitor_capture", "name": "Display", "settings": { "capture_cursor": false } },
                { "id": "game_capture", "name": "Valorant", "settings": { "window": "VALORANT:UnrealWindow:valorant.exe" } },
                {
                    "id": "browser_source",
                    "name": "Alert",
                    "settings": { "url": "https://saweria.co/widgets/alert?streamKey=test", "width": 800, "height": 600, "fps": 30 },
                    "filters": [
                        { "id": "chroma_key_filter_v2", "name": "Green Screen", "enabled": true, "settings": { "key_color_type": "green", "similarity": 400 } }
                    ]
                },
                { "id": "browser_source", "name": "UnsafeBrowser", "settings": { "url": "file:///C:/Windows/win.ini" } },
                { "id": "airplay_receiver_source", "name": "AirPlay Plugin", "settings": {} },
                {
                    "id": "text_gdiplus_v3",
                    "name": "Banner",
                    "settings": { "text": "LIVE NOW", "color": 4278255360, "font": { "face": "Arial", "size": 64, "flags": 1 }, "outline": true }
                },
                { "id": "color_source_v3", "name": "BG", "settings": { "color": 4280295456, "width": 1920, "height": 1080 } }
            ]
        }"#;

        let mut seq = 0u64;
        let mut make_id = |prefix: &str| {
            seq += 1;
            format!("{prefix}_{seq}")
        };
        let report =
            parse_obs_scene_collection(obs_json, 1920.0, 1080.0, &test_catalog(), &mut make_id)
                .expect("valid OBS collection");

        assert_eq!(report.collection_name, "Stream Setup");
        assert_eq!(report.scenes.len(), 2);
        assert_eq!(report.active_scene_index, 0);
        assert_eq!(report.scenes[0].name, "Main");
        assert_eq!(report.scenes[0].layers.len(), 4);
        assert_eq!(report.skipped_sources.len(), 2);

        // Display Capture matched catalog monitor with cursor off
        let mon = &report.scenes[0].layers[0];
        assert_eq!(mon.kind, LayerKind::Monitor);
        assert_eq!(mon.source_key, "mon_0");
        assert!(!mon.show_cursor);

        // Game Capture matched live Valorant entry
        let game = &report.scenes[0].layers[1];
        assert_eq!(game.kind, LayerKind::Game);
        assert_eq!(game.source_key, "game_123");

        // Browser Source center-aligned (align=0) with Chroma Key filter and empty image_path
        let browser = &report.scenes[0].layers[2];
        assert_eq!(browser.kind, LayerKind::Browser);
        assert!(browser.image_path.is_empty());
        assert_eq!(browser.crop_left, 10.0);
        assert_eq!(browser.width, 790.0);
        assert_eq!(browser.x, (960.0_f32 - 790.0 * 0.5).round());
        assert_eq!(browser.filters.len(), 1);
        assert_eq!(browser.filters[0].kind, VisualFilterKind::ChromaKey);
        assert_eq!(browser.filters[0].similarity, 40.0);

        // Text GDI+
        let text = &report.scenes[0].layers[3];
        assert_eq!(text.kind, LayerKind::Text);
        assert_eq!(text.text_content, "LIVE NOW");
        assert!(text.text_bold);
        assert_eq!(text.text_font_size, 64);

        // Nested scene in BRB points to Main's allocated scene ID
        let nested = &report.scenes[1].layers[1];
        assert_eq!(nested.kind, LayerKind::NestedScene);
        assert_eq!(nested.source_key, report.scenes[0].id);
        assert_eq!(nested.width, 960.0);
        assert_eq!(nested.height, 540.0);
    }

    #[test]
    fn obs_group_transform_is_baked_into_children_and_header_reset_to_identity() {
        // Group item at (100, 50) scaled 0.5; its color child sits at
        // (200, 100) with size 400x300 in group coordinates. The imported
        // child must carry the baked absolute geometry (200, 100, 200x150)
        // and the header the identity rect, so flattening does not apply
        // the group transform a second time.
        let obs_json = r#"{
            "name": "Grouped",
            "current_scene": "Main",
            "scene_order": [{ "name": "Main" }],
            "sources": [
                {
                    "id": "scene",
                    "name": "Main",
                    "settings": {
                        "items": [
                            { "name": "Folder", "visible": true, "pos": {"x": 100, "y": 50}, "scale": {"x": 0.5, "y": 0.5}, "align": 5 }
                        ]
                    }
                },
                {
                    "id": "group",
                    "name": "Folder",
                    "settings": {
                        "items": [
                            { "name": "BG", "visible": true, "pos": {"x": 200, "y": 100}, "scale": {"x": 1, "y": 1}, "align": 5 }
                        ]
                    }
                },
                { "id": "color_source_v3", "name": "BG", "settings": { "color": 4280295456, "width": 400, "height": 300 } }
            ]
        }"#;
        let mut seq = 0u64;
        let mut make_id = |prefix: &str| {
            seq += 1;
            format!("{prefix}_{seq}")
        };
        let report =
            parse_obs_scene_collection(obs_json, 1920.0, 1080.0, &test_catalog(), &mut make_id)
                .expect("valid OBS collection with group");
        let layers = &report.scenes[0].layers;
        assert_eq!(layers.len(), 2);
        let child = &layers[0];
        assert_eq!(child.kind, LayerKind::Color);
        assert_eq!(
            (child.x, child.y, child.width, child.height),
            (200.0, 100.0, 200.0, 150.0)
        );
        let header = &layers[1];
        assert_eq!(header.kind, LayerKind::Group);
        assert_eq!(child.group_id.as_deref(), Some(header.id.as_str()));
        assert_eq!(
            (
                header.x,
                header.y,
                header.width,
                header.height,
                header.source_width,
                header.source_height
            ),
            (0.0, 0.0, 1920.0, 1080.0, 1920.0, 1080.0)
        );
        let flat = flatten_scene_layers(&report.scenes, 0);
        assert_eq!(flat.len(), 1);
        assert_eq!(
            (flat[0].x, flat[0].y, flat[0].width, flat[0].height),
            (200.0, 100.0, 200.0, 150.0)
        );
        assert_eq!(flat[0].parent_clip, None);
    }

    #[test]
    fn obs_group_crop_offset_is_baked_into_children() {
        // Group item cropped 200 left / 100 top: the visible window in
        // group space starts at (200, 100), so a child there lands on
        // the group origin (100, 50), not 200*0.5 further right/down.
        let obs_json = r#"{
            "name": "GroupedCrop",
            "current_scene": "Main",
            "scene_order": [{ "name": "Main" }],
            "sources": [
                {
                    "id": "scene",
                    "name": "Main",
                    "settings": {
                        "items": [
                            { "name": "Folder", "visible": true, "pos": {"x": 100, "y": 50}, "scale": {"x": 0.5, "y": 0.5}, "align": 5, "crop_left": 200, "crop_top": 100 }
                        ]
                    }
                },
                {
                    "id": "group",
                    "name": "Folder",
                    "settings": {
                        "items": [
                            { "name": "BG", "visible": true, "pos": {"x": 200, "y": 100}, "scale": {"x": 1, "y": 1}, "align": 5 }
                        ]
                    }
                },
                { "id": "color_source_v3", "name": "BG", "settings": { "color": 4280295456, "width": 400, "height": 300 } }
            ]
        }"#;
        let mut seq = 0u64;
        let mut make_id = |prefix: &str| {
            seq += 1;
            format!("{prefix}_{seq}")
        };
        let report =
            parse_obs_scene_collection(obs_json, 1920.0, 1080.0, &test_catalog(), &mut make_id)
                .expect("valid OBS collection with cropped group");
        let child = &report.scenes[0].layers[0];
        assert_eq!(
            (child.x, child.y, child.width, child.height),
            (100.0, 50.0, 200.0, 150.0)
        );
    }

    #[test]
    fn parse_obs_scene_collection_rejects_invalid_or_empty_json() {
        let mut make_id = |p: &str| format!("{p}_1");
        assert!(
            parse_obs_scene_collection(
                "not json",
                1920.0,
                1080.0,
                &HardwareCatalog::default(),
                &mut make_id
            )
            .is_err()
        );
        assert!(
            parse_obs_scene_collection(
                "{}",
                1920.0,
                1080.0,
                &HardwareCatalog::default(),
                &mut make_id
            )
            .is_err()
        );
        assert!(
            parse_obs_scene_collection(
                r#"{"sources": []}"#,
                1920.0,
                1080.0,
                &HardwareCatalog::default(),
                &mut make_id
            )
            .is_err()
        );
    }

    #[test]
    fn discover_streamlabs_scene_collections_reads_manifest_and_skips_deleted() {
        let dir = std::env::temp_dir().join(format!(
            "ttl_slobs_discover_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("manifest.json"),
            r#"{
                "collections": [
                    { "id": "col_active", "name": "Gaming Setup", "deleted": false },
                    { "id": "col_deleted", "name": "Old Setup", "deleted": true }
                ]
            }"#,
        )
        .unwrap();
        std::fs::write(dir.join("col_active.json"), r#"{"nodeType":"RootNode"}"#).unwrap();
        std::fs::write(dir.join("col_deleted.json"), r#"{"nodeType":"RootNode"}"#).unwrap();
        std::fs::write(dir.join("col_unlisted.json"), r#"{"nodeType":"RootNode"}"#).unwrap();

        let found = discover_streamlabs_scene_collections_in(&dir);
        assert_eq!(found.len(), 2);
        assert!(
            found
                .iter()
                .all(|c| c.app == ImportSourceApp::StreamlabsDesktop)
        );
        assert!(found.iter().any(|c| c.name == "Gaming Setup"));
        assert!(found.iter().any(|c| c.name == "col_unlisted"));
        assert!(!found.iter().any(|c| c.name == "Old Setup"));
        assert_eq!(
            resolve_streamlabs_manifest_name(&dir.join("col_active.json")).as_deref(),
            Some("Gaming Setup")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_streamlabs_desktop_maps_screen_capture_folders_filters_and_dual_output() {
        let slobs_json = r#"{
            "nodeType": "RootNode",
            "activeSceneId": "scene_main",
            "sources": {
                "items": [
                    {
                        "id": "src_game",
                        "name": "Valorant Capture",
                        "type": "screen_capture",
                        "settings": {
                            "capture_source_list": "game:valorant",
                            "capture_window_line": "VALORANT:UnrealWindow:valorant.exe",
                            "capture_cursor": false
                        }
                    },
                    {
                        "id": "src_mon",
                        "name": "Desktop Screen",
                        "type": "screen_capture",
                        "settings": {
                            "capture_source_list": "monitor:0"
                        }
                    },
                    {
                        "id": "src_browser",
                        "name": "Saweria Alert",
                        "type": "browser_source",
                        "settings": {
                            "url": "https://saweria.co/widgets/alert?streamKey=slobs",
                            "width": 800,
                            "height": 600,
                            "fps": 25
                        },
                        "filters": {
                            "items": [
                                { "type": "chroma_key_filter_v2", "name": "Key", "enabled": true, "settings": { "key_color_type": "green", "similarity": 350 } }
                            ]
                        }
                    }
                ]
            },
            "scenes": {
                "items": [
                    {
                        "id": "scene_main",
                        "name": "Main Stream",
                        "sceneItems": {
                            "items": [
                                { "id": "it_game_h", "sceneNodeType": "item", "sourceId": "src_game", "x": 0, "y": 0, "scaleX": 1, "scaleY": 1, "visible": true, "display": "horizontal" },
                                { "id": "it_mon_v", "sceneNodeType": "item", "sourceId": "src_mon", "x": 0, "y": 0, "scaleX": 1, "scaleY": 1, "visible": true, "display": "vertical" },
                                { "id": "it_alert", "sceneNodeType": "item", "sourceId": "src_browser", "x": 100, "y": 50, "scaleX": 1, "scaleY": 1, "visible": true, "crop": { "left": 20, "top": 0, "right": 0, "bottom": 0 }, "display": "horizontal" },
                                { "id": "fld_1", "sceneNodeType": "folder", "name": "Overlays", "childrenIds": ["it_alert"], "display": "horizontal" }
                            ]
                        }
                    },
                    {
                        "id": "scene_brb",
                        "name": "BRB",
                        "sceneItems": {
                            "items": [
                                { "id": "it_nested", "sceneNodeType": "item", "sourceId": "scene_main", "x": 0, "y": 0, "scaleX": 0.5, "scaleY": 0.5, "visible": true }
                            ]
                        }
                    }
                ]
            }
        }"#;

        let mut seq = 0u64;
        let mut make_id = |prefix: &str| {
            seq += 1;
            format!("{prefix}_{seq}")
        };
        let report = parse_scene_collection_with_assets(
            slobs_json,
            1920.0,
            1080.0,
            &test_catalog(),
            None,
            Some("My Streamlabs"),
            &mut make_id,
        )
        .expect("valid streamlabs collection");

        assert_eq!(report.source_app, ImportSourceApp::StreamlabsDesktop);
        assert_eq!(report.collection_name, "My Streamlabs");
        assert_eq!(report.scenes.len(), 2);
        assert_eq!(report.active_scene_index, 0);

        // Landscape canvas (1920x1080) selects Dual Output horizontal items (Game + Folder{Browser}).
        let main_layers = &report.scenes[0].layers;
        assert_eq!(main_layers.len(), 3);
        assert_eq!(main_layers[0].kind, LayerKind::Game);
        assert_eq!(main_layers[0].source_key, "game_123");
        assert_eq!(main_layers[1].kind, LayerKind::Browser);
        assert_eq!(main_layers[1].crop_left, 20.0);
        assert_eq!(main_layers[1].width, 780.0);
        assert_eq!(main_layers[1].filters.len(), 1);
        assert_eq!(main_layers[2].kind, LayerKind::Group);
        assert_eq!(
            main_layers[1].group_id.as_deref(),
            Some(main_layers[2].id.as_str())
        );

        // Nested scene in BRB points to Main Stream's scene ID.
        let nested = &report.scenes[1].layers[0];
        assert_eq!(nested.kind, LayerKind::NestedScene);
        assert_eq!(nested.source_key, report.scenes[0].id);
        assert_eq!(nested.width, 960.0);
    }

    #[test]
    fn parse_streamlabs_overlay_config_maps_normalized_slots_and_assets() {
        let overlay_json = r#"{
            "nodeType": "RootNode",
            "scenes": {
                "nodeType": "ScenesNode",
                "items": [
                    {
                        "name": "Starting Soon",
                        "sceneId": "ov_scene_1",
                        "slots": {
                            "nodeType": "SlotsNode",
                            "items": [
                                {
                                    "id": "sl_img",
                                    "name": "Frame",
                                    "sceneNodeType": "item",
                                    "x": 0.1,
                                    "y": 0.2,
                                    "scaleX": 0.0005208333,
                                    "scaleY": 0.0009259259,
                                    "visible": true,
                                    "locked": false,
                                    "content": { "nodeType": "ImageNode", "filename": "1.png" }
                                },
                                {
                                    "id": "sl_txt",
                                    "name": "Title",
                                    "sceneNodeType": "item",
                                    "x": 0.25,
                                    "y": 0.5,
                                    "scaleX": 0.0005208333,
                                    "scaleY": 0.0009259259,
                                    "visible": true,
                                    "locked": false,
                                    "content": {
                                        "nodeType": "TextNode",
                                        "settings": { "text": "STARTING SOON", "font": { "face": "Segoe UI", "size": 52 } }
                                    }
                                },
                                {
                                    "id": "sl_widget",
                                    "name": "Alertbox",
                                    "sceneNodeType": "item",
                                    "x": 0.0,
                                    "y": 0.0,
                                    "scaleX": 0.0005208333,
                                    "scaleY": 0.0009259259,
                                    "visible": true,
                                    "locked": false,
                                    "content": { "nodeType": "WidgetNode", "type": 0, "settings": { "url": "" } }
                                }
                            ]
                        }
                    }
                ]
            }
        }"#;

        let assets_dir = PathBuf::from("C:\\temp\\overlay_assets");
        let mut seq = 0u64;
        let mut make_id = |p: &str| {
            seq += 1;
            format!("{p}_{seq}")
        };
        let report = parse_scene_collection_with_assets(
            overlay_json,
            1920.0,
            1080.0,
            &test_catalog(),
            Some(&assets_dir),
            Some("Neon Theme"),
            &mut make_id,
        )
        .expect("valid streamlabs overlay");

        assert_eq!(report.source_app, ImportSourceApp::StreamlabsOverlay);
        assert_eq!(report.collection_name, "Neon Theme");
        assert_eq!(report.scenes.len(), 1);
        assert_eq!(report.scenes[0].layers.len(), 2);
        assert_eq!(report.skipped_sources.len(), 1);
        assert!(report.skipped_sources[0].contains("streamlabs_widget"));

        let img = &report.scenes[0].layers[0];
        assert_eq!(img.kind, LayerKind::Image);
        assert_eq!(img.image_path, assets_dir.join("1.png").to_string_lossy());
        assert_eq!(img.x, 192.0);
        assert_eq!(img.y, 216.0);

        let txt = &report.scenes[0].layers[1];
        assert_eq!(txt.kind, LayerKind::Text);
        assert_eq!(txt.text_content, "STARTING SOON");
        assert_eq!(txt.x, 480.0);
        assert_eq!(txt.y, 540.0);
    }

    #[test]
    fn lite_export_round_trip_chooses_orientation_and_omits_account() {
        let mut p = ObsProfile {
            width: 1920,
            height: 1080,
            last_uid: "private-user".into(),
            ..Default::default()
        };
        p.scenes[0].name = "Wide".into();
        let layer = ObsLayer {
            id: "movie".into(),
            kind: LayerKind::Media,
            media_path: "movie.mp4".into(),
            crop_left: 40.,
            ratio_locked: true,
            ..Default::default()
        };
        p.other_layout = Some(SceneLayout {
            width: 1080,
            height: 1920,
            active_scene_idx: 0,
            scenes: vec![ObsScene {
                id: "p".into(),
                name: "Tall".into(),
                layers: vec![layer],
            }],
        });
        let raw = String::from_utf8(export_lite_scenes(&p).unwrap()).unwrap();
        assert!(!raw.contains("private-user") && !raw.contains("audio_channels"));
        let import = |w, h| {
            parse_scene_collection_with_assets(
                &raw,
                w,
                h,
                &HardwareCatalog::default(),
                None,
                None,
                &mut |id| format!("new_{id}"),
            )
            .unwrap()
        };
        assert_eq!(import(1920., 1080.).scenes[0].name, "Wide");
        let tall = import(1080., 1920.);
        assert_eq!(tall.scenes[0].name, "Tall");
        let l = &tall.scenes[0].layers[0];
        assert_ne!(l.id, "movie");
        assert_eq!(
            (l.crop_left, l.ratio_locked, l.media_path.as_str()),
            (40., true, "movie.mp4")
        );
    }

    #[test]
    fn parse_studio_lite_profile_imports_and_regenerates_ids() {
        let mut orig_browser = ObsLayer {
            id: "browser_old".into(),
            name: "Alert".into(),
            kind: LayerKind::Browser,
            source_key: "https://saweria.co/widgets/alert?streamKey=x".into(),
            image_path: "C:\\old\\path\\latest.png".into(),
            group_id: Some("group_old".into()),
            ..ObsLayer::default()
        };
        orig_browser.filters.push(VisualFilterConfig::new(
            "flt_old".into(),
            VisualFilterKind::ChromaKey,
        ));
        let orig_group = ObsLayer {
            id: "group_old".into(),
            name: "Group 1".into(),
            kind: LayerKind::Group,
            ..ObsLayer::default()
        };
        let orig_nested = ObsLayer {
            id: "nested_old".into(),
            name: "Main".into(),
            kind: LayerKind::NestedScene,
            source_key: "scene_old_1".into(),
            payload: json!({ "sceneId": "scene_old_1" }),
            ..ObsLayer::default()
        };
        let profile = json!({
            "active_scene_idx": 1,
            "scenes": [
                { "id": "scene_old_1", "name": "Main", "layers": [orig_browser, orig_group] },
                { "id": "scene_old_2", "name": "BRB", "layers": [orig_nested] }
            ]
        });

        let mut seq = 0u64;
        let mut make_id = |p: &str| {
            seq += 1;
            format!("{p}_new_{seq}")
        };
        let report = parse_scene_collection_with_assets(
            &profile.to_string(),
            1920.0,
            1080.0,
            &HardwareCatalog::default(),
            None,
            Some("Backup"),
            &mut make_id,
        )
        .expect("valid studio lite profile");

        assert_eq!(report.source_app, ImportSourceApp::StudioLite);
        assert_eq!(report.active_scene_index, 1);
        assert_eq!(report.scenes.len(), 2);
        assert_ne!(report.scenes[0].id, "scene_old_1");
        let b = &report.scenes[0].layers[0];
        let g = &report.scenes[0].layers[1];
        assert_ne!(b.id, "browser_old");
        assert!(b.image_path.is_empty());
        assert_eq!(b.group_id.as_deref(), Some(g.id.as_str()));
        assert_ne!(b.filters[0].id, "flt_old");
        let n = &report.scenes[1].layers[0];
        assert_eq!(n.nested_scene_id, report.scenes[0].id);
        assert_eq!(n.source_key, report.scenes[0].id);
        assert_eq!(
            n.payload["sceneId"].as_str(),
            Some(report.scenes[0].id.as_str())
        );
    }

    #[test]
    fn export_lite_scenes_bundle_roundtrips_assets_nested_closure_other_layout_and_strips_urls() {
        let base = std::env::temp_dir().join(format!(
            "ttl_export_bundle_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let src_dir = base.join("src");
        let ext_dir = base.join("extracted");
        std::fs::create_dir_all(&src_dir).unwrap();

        let img_path = src_dir.join("frame.png");
        let vid_path = src_dir.join("intro.mp4");
        let lut_path = src_dir.join("warm.cube");
        std::fs::write(&img_path, b"\x89PNG\r\n\x1a\nFRAME").unwrap();
        std::fs::write(&vid_path, b"MP4DATA_1234567890").unwrap();
        std::fs::write(&lut_path, b"TITLE \"Warm\"\nLUT_3D_SIZE 2\n").unwrap();

        let mut img_layer = ObsLayer {
            id: "l_img".into(),
            name: "Frame".into(),
            kind: LayerKind::Image,
            source_key: img_path.to_string_lossy().into(),
            image_path: img_path.to_string_lossy().into(),
            payload: json!({ "path": img_path.to_string_lossy() }),
            ..ObsLayer::default()
        };
        let mut lut_flt = VisualFilterConfig::new("f_lut".into(), VisualFilterKind::ApplyLut);
        lut_flt.lut_path = lut_path.to_string_lossy().into();
        img_layer.filters.push(lut_flt);

        let browser_layer = ObsLayer {
            id: "b_alert".into(),
            name: "SociaBuzz".into(),
            kind: LayerKind::Browser,
            source_key: "https://sociabuzz.com/pro/tribe/alert1/v3/SECRET_KEY".into(),
            image_path: "C:\\stale\\latest.png".into(),
            payload: json!({ "url": "https://sociabuzz.com/pro/tribe/alert1/v3/SECRET_KEY" }),
            ..ObsLayer::default()
        };

        // TikTok Rust Lite adds NestedScene setting only nested_scene_id (empty source_key/payload).
        let nested_layer = ObsLayer {
            id: "l_nest".into(),
            name: "Alerts Overlay".into(),
            kind: LayerKind::NestedScene,
            nested_scene_id: "sc_nested".into(),
            ..ObsLayer::default()
        };

        let media_layer = ObsLayer {
            id: "l_vid".into(),
            name: "Intro".into(),
            kind: LayerKind::Media,
            source_key: vid_path.to_string_lossy().into(),
            media_path: vid_path.to_string_lossy().into(),
            payload: json!({ "path": vid_path.to_string_lossy() }),
            ..ObsLayer::default()
        };

        let profile = ObsProfile {
            width: 1920,
            height: 1080,
            active_scene_idx: 0,
            scenes: vec![
                ObsScene {
                    id: "sc_main".into(),
                    name: "Main".into(),
                    layers: vec![img_layer, nested_layer],
                },
                ObsScene {
                    id: "sc_nested".into(),
                    name: "Shared Alerts".into(),
                    layers: vec![browser_layer],
                },
                ObsScene {
                    id: "sc_unused".into(),
                    name: "Unused".into(),
                    layers: vec![],
                },
            ],
            other_layout: Some(SceneLayout {
                width: 1080,
                height: 1920,
                active_scene_idx: 0,
                scenes: vec![ObsScene {
                    id: "sc_port".into(),
                    name: "Portrait Main".into(),
                    layers: vec![media_layer],
                }],
            }),
            ..ObsProfile::default()
        };

        let opts = SceneExportOptions {
            format: SceneExportFormat::PortableBundle,
            selected_scene_ids: vec!["sc_main".into()],
            include_other_layout: true,
            strip_browser_urls: true,
        };
        let summary = summarize_scene_export(&profile, &opts);
        assert_eq!(summary.scene_count, 2);
        assert_eq!(
            summary.auto_included_nested,
            vec!["Shared Alerts".to_string()]
        );
        assert_eq!(summary.other_layout_scenes, 1);
        assert_eq!(summary.browser_url_count, 1);
        assert_eq!(summary.local_asset_count, 3);
        assert_eq!(summary.missing_asset_count, 0);

        let bundle = export_lite_scenes_with_options(&profile, &opts).expect("export .ttls");
        studio_core::zip_extract::extract_safe_zip_bytes_to_dir(&bundle, &ext_dir)
            .expect("extract .ttls");
        // Remove originals to prove the imported scenes are 100% self-contained.
        std::fs::remove_dir_all(&src_dir).unwrap();

        let manifest = std::fs::read_to_string(ext_dir.join("scenes.json")).unwrap();
        assert!(!manifest.contains("SECRET_KEY"));

        let mut seq = 0u64;
        let mut make_id = |p: &str| {
            seq += 1;
            format!("{p}_{seq}")
        };
        let report = parse_scene_collection_with_assets(
            &manifest,
            1920.0,
            1080.0,
            &HardwareCatalog::default(),
            Some(&ext_dir),
            Some("MyBundle"),
            &mut make_id,
        )
        .expect("import .ttls");

        assert_eq!(report.scenes.len(), 2);
        assert_eq!(report.scenes[0].name, "Main");
        assert_eq!(report.scenes[1].name, "Shared Alerts");
        // Nested scene points to the freshly regenerated ID in all 3 fields.
        let imported_nested = &report.scenes[0].layers[1];
        assert_eq!(imported_nested.nested_scene_id, report.scenes[1].id);
        assert_eq!(imported_nested.source_key, report.scenes[1].id);
        assert_eq!(
            imported_nested.payload["sceneId"].as_str(),
            Some(report.scenes[1].id.as_str())
        );
        // Bundled image + LUT resolved to existing extracted files.
        let imported_img = &report.scenes[0].layers[0];
        assert_eq!(
            std::fs::read(&imported_img.image_path).unwrap(),
            b"\x89PNG\r\n\x1a\nFRAME"
        );
        assert_eq!(
            std::fs::read(&imported_img.filters[0].lut_path).unwrap(),
            b"TITLE \"Warm\"\nLUT_3D_SIZE 2\n"
        );
        // Browser URL was stripped cleanly.
        let imported_browser = &report.scenes[1].layers[0];
        assert!(imported_browser.source_key.is_empty());
        assert_eq!(imported_browser.payload["url"].as_str(), Some(""));
        // Portrait alternate layout restored automatically with its bundled MP4.
        let other = report.other_layout.expect("restored other_layout");
        assert_eq!((other.width, other.height), (1080, 1920));
        assert_eq!(other.scenes[0].name, "Portrait Main");
        assert_eq!(
            std::fs::read(&other.scenes[0].layers[0].media_path).unwrap(),
            b"MP4DATA_1234567890"
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
