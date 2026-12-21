use super::*;
use std::fmt::Write as _;

pub(in crate::app) const MAX_REPORT_CHAT_LOG: usize = 2_000;
const MAX_UNIQUE_VIEWER_IDS: usize = 50_000;
const MAX_VIEWER_RECORDS: usize = 4_096;
const MAX_TOP_RANKED_ROWS: usize = 10;
const MAX_ACTIVE_COMBOS: usize = 64;
const MAX_SAVED_REPORT_FILES: usize = 20;
const LIVE_SUMMARY_MODAL_WIDTH: f32 = 748.0;
const KPI_CARD_HEIGHT: f32 = 68.0;
const RANKED_ROW_HEIGHT: f32 = 33.0;
const RANKED_ROW_GAP: f32 = 2.5;
const RANKED_LIST_MAX_HEIGHT: f32 = 176.0;

const TT_ROSE: Color32 = Color32::from_rgb(254, 44, 85);
const TT_CYAN: Color32 = Color32::from_rgb(0, 242, 234);
const TT_GOLD: Color32 = Color32::from_rgb(245, 158, 11);
const TT_SKY: Color32 = Color32::from_rgb(56, 189, 248);
const HERO_CARD_BG: Color32 = Color32::from_rgb(18, 22, 32);
const HERO_CARD_BORDER: Color32 = Color32::from_rgb(36, 44, 62);
const KPI_CARD_BG: Color32 = Color32::from_rgb(16, 20, 29);
const KPI_CARD_BORDER: Color32 = Color32::from_rgb(34, 42, 58);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app) struct ReportChatEntry {
    pub elapsed_secs: u64,
    pub username: String,
    pub display_id: String,
    pub text: String,
    pub is_host: bool,
    viewer_key: String,
    avatar: Option<Arc<(String, Vec<String>)>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app) struct GifterSummary {
    pub username: String,
    pub display_id: String,
    pub avatar_url: String,
    pub avatar_fallback_urls: Vec<String>,
    pub diamonds: u64,
    pub gift_items: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app) struct ViewerSummary {
    pub username: String,
    pub display_id: String,
    pub avatar_url: String,
    pub avatar_fallback_urls: Vec<String>,
    pub chat_count: u64,
    pub like_count: u64,
    pub share_count: u64,
    pub followed: bool,
    pub score: u64,
    pub first_seen_secs: u64,
    pub last_seen_secs: u64,
}

#[derive(Debug, Clone, Default)]
struct ViewerRecord {
    username: String,
    display_id: String,
    avatar_url: String,
    avatar_fallback_urls: Vec<String>,
    chat_count: u64,
    like_count: u64,
    share_count: u64,
    followed: bool,
    diamonds: u64,
    gift_items: u64,
    first_seen_secs: u64,
    last_seen_secs: u64,
}

#[derive(Debug, Clone)]
pub(in crate::app) struct LiveSessionInput {
    pub room_id: String,
    pub title: String,
    pub category: String,
    pub width: i32,
    pub height: i32,
    pub fps: i32,
    pub bitrate_kbps: i32,
}

#[derive(Debug)]
struct ActiveLiveSession {
    started_at: Instant,
    started_unix_secs: i64,
    input: LiveSessionInput,
    encoder: &'static str,
    peak_viewers: u64,
    unique_viewers: HashSet<String>,
    total_chat_messages: u64,
    chat_log: VecDeque<ReportChatEntry>,
    total_gift_items: u64,
    viewers: HashMap<String, ViewerRecord>,
    active_combos: VecDeque<(String, u64, u64)>,
    telemetry_samples: u64,
    sum_bitrate_kbps: f64,
    peak_bitrate_kbps: f64,
    sum_fps: f64,
    last_total_drops: u64,
    sum_delay_ms: u64,
    peak_delay_ms: u64,
    sum_cpu_pct: f64,
    peak_cpu_pct: f64,
    sum_gpu_pct: f64,
    peak_gpu_pct: f64,
    auto_adapt_steps: u32,
}

#[derive(Debug, Clone, Copy)]
pub(in crate::app) struct LiveTelemetrySample {
    pub send_bitrate_kbps: f64,
    pub enc_fps: f64,
    pub total_drops: i64,
    pub delay_ms: i64,
    pub cpu_percent: f64,
    pub gpu_percent: f64,
    pub adapted: bool,
}

#[derive(Debug, Clone)]
pub(in crate::app) struct CompletedLiveReport {
    pub duration_secs: u64,
    pub title: String,
    pub category: String,
    pub width: i32,
    pub height: i32,
    pub target_fps: i32,
    pub target_bitrate_kbps: i32,
    pub encoder: String,
    pub ended_cleanly: bool,
    pub end_note: String,
    pub peak_viewers: u64,
    pub unique_viewers: u64,
    pub total_chat_messages: u64,
    pub total_likes: u64,
    pub total_diamonds: u64,
    pub total_gift_items: u64,
    pub new_followers: u64,
    pub shares: u64,
    pub telemetry_samples: u64,
    pub avg_bitrate_kbps: u64,
    pub peak_bitrate_kbps: u64,
    pub avg_fps: f64,
    pub total_drops: u64,
    pub avg_delay_ms: u64,
    pub peak_delay_ms: u64,
    pub avg_cpu_pct: f64,
    pub peak_cpu_pct: f64,
    pub avg_gpu_pct: f64,
    pub peak_gpu_pct: f64,
    pub auto_adapt_steps: u32,
    pub top_viewers: Vec<ViewerSummary>,
    pub top_gifters: Vec<GifterSummary>,
    pub chat_log: Vec<ReportChatEntry>,
    pub summary_text: String,
    pub chat_text: String,
    pub saved_file_name: Option<String>,
}

pub(in crate::app) struct LiveReportTracker {
    pub(in crate::app) open: bool,
    active: Option<ActiveLiveSession>,
    last_report: Option<CompletedLiveReport>,
    chat_filter: String,
    copied_label: Option<(&'static str, Instant)>,
    modal_y_offset: Option<f32>,
}

pub(in crate::app) fn stream_reports_dir(project_root: &Path) -> PathBuf {
    userdata_dir(project_root).join("stream_reports")
}

pub(in crate::app) fn format_duration_hms(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

fn format_chat_offset(secs: u64) -> String {
    if secs >= 3600 {
        format_duration_hms(secs)
    } else {
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }
}

impl LiveReportTracker {
    pub(in crate::app) fn new() -> Self {
        let mut tracker = Self {
            open: false,
            active: None,
            last_report: None,
            chat_filter: String::new(),
            copied_label: None,
            modal_y_offset: None,
        };
        if !cfg!(test)
            && std::env::var("TTL_AUTO_SCREENSHOT_PATH")
                .ok()
                .is_some_and(|s| !s.trim().is_empty())
            && std::env::var("TTL_AUTO_OPEN_MODAL")
                .or_else(|_| std::env::var("TTL_DEMO_MODAL"))
                .ok()
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("live_summary"))
        {
            tracker.last_report = Some(build_showcase_live_report());
            tracker.open = true;
        }
        tracker
    }

    pub(in crate::app) fn begin_session(&mut self, input: LiveSessionInput) {
        self.open = false;
        self.chat_filter.clear();
        self.copied_label = None;
        self.modal_y_offset = None;
        self.active = Some(ActiveLiveSession {
            started_at: Instant::now(),
            started_unix_secs: now_unix_secs(),
            input,
            encoder: "",
            peak_viewers: 0,
            unique_viewers: HashSet::new(),
            total_chat_messages: 0,
            chat_log: VecDeque::new(),
            total_gift_items: 0,
            viewers: HashMap::new(),
            active_combos: VecDeque::new(),
            telemetry_samples: 0,
            sum_bitrate_kbps: 0.0,
            peak_bitrate_kbps: 0.0,
            sum_fps: 0.0,
            last_total_drops: 0,
            sum_delay_ms: 0,
            peak_delay_ms: 0,
            sum_cpu_pct: 0.0,
            peak_cpu_pct: 0.0,
            sum_gpu_pct: 0.0,
            peak_gpu_pct: 0.0,
            auto_adapt_steps: 0,
        });
    }

    pub(in crate::app) fn record_encoder(&mut self, encoder: &'static str) {
        if let Some(active) = &mut self.active
            && !encoder.is_empty()
            && encoder != "unknown encoder"
        {
            active.encoder = encoder;
        }
    }

    pub(in crate::app) fn record_telemetry(&mut self, sample: LiveTelemetrySample) {
        let Some(active) = &mut self.active else {
            return;
        };
        active.telemetry_samples = active.telemetry_samples.saturating_add(1);
        let br = sample.send_bitrate_kbps.max(0.0);
        let fps = sample.enc_fps.max(0.0);
        let drops = sample.total_drops.max(0) as u64;
        let delay = sample.delay_ms.max(0) as u64;
        let cpu = sample.cpu_percent.clamp(0.0, 100.0);
        let gpu = sample.gpu_percent.clamp(0.0, 100.0);

        active.sum_bitrate_kbps += br;
        active.peak_bitrate_kbps = active.peak_bitrate_kbps.max(br);
        active.sum_fps += fps;
        active.last_total_drops = active.last_total_drops.max(drops);
        active.sum_delay_ms = active.sum_delay_ms.saturating_add(delay);
        active.peak_delay_ms = active.peak_delay_ms.max(delay);
        active.sum_cpu_pct += cpu;
        active.peak_cpu_pct = active.peak_cpu_pct.max(cpu);
        active.sum_gpu_pct += gpu;
        active.peak_gpu_pct = active.peak_gpu_pct.max(gpu);
        if sample.adapted {
            active.auto_adapt_steps = active.auto_adapt_steps.saturating_add(1);
        }
    }

    pub(in crate::app) fn record_host_chat(
        &mut self,
        nickname: &str,
        content: &str,
        host_avatar: &str,
    ) {
        let Some(active) = &mut self.active else {
            return;
        };
        let text = content.trim();
        if text.is_empty() {
            return;
        }
        let username = if nickname.trim().is_empty() {
            "Host"
        } else {
            nickname.trim()
        };
        let elapsed_secs = active.started_at.elapsed().as_secs();
        active.push_chat(ReportChatEntry {
            elapsed_secs,
            username: username.to_string(),
            display_id: String::new(),
            text: text.to_string(),
            is_host: true,
            viewer_key: String::new(),
            avatar: (!host_avatar.is_empty())
                .then(|| Arc::new((host_avatar.to_string(), Vec::new()))),
        });
    }

    pub(in crate::app) fn record_im_events(&mut self, data: &Value, host_uid: &str) {
        let Some(active) = &mut self.active else {
            return;
        };
        if let Some(v) = data["viewerCount"].as_u64() {
            active.peak_viewers = active.peak_viewers.max(v);
        }
        let Some(events) = data["events"].as_array() else {
            return;
        };
        let elapsed_secs = active.started_at.elapsed().as_secs();
        for ev in events {
            let kind = ev["kind"].as_str().unwrap_or("");
            let user_id = ev["userId"].as_str().unwrap_or("").trim();
            let display_id = ev["displayId"]
                .as_str()
                .unwrap_or("")
                .trim()
                .trim_start_matches('@');
            let raw_username = ev["username"].as_str().map(str::trim).unwrap_or("");
            let username = if !raw_username.is_empty() {
                raw_username
            } else if !display_id.is_empty() {
                display_id
            } else {
                "Viewer"
            };
            let mut avatar_url = ev["avatarUrl"].as_str().unwrap_or("").trim().to_string();
            let mut avatar_fallback_urls: Vec<String> = ev["avatarUrls"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .take(6)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if avatar_url.is_empty() && !avatar_fallback_urls.is_empty() {
                avatar_url = avatar_fallback_urls.remove(0);
            }
            avatar_fallback_urls.retain(|u| u != &avatar_url);
            avatar_fallback_urls.truncate(5);

            let viewer_key = if !user_id.is_empty() {
                user_id
            } else {
                display_id
            };
            let is_host = !host_uid.is_empty() && (user_id == host_uid || viewer_key == host_uid);
            if !viewer_key.is_empty()
                && !is_host
                && active.unique_viewers.len() < MAX_UNIQUE_VIEWER_IDS
            {
                active.unique_viewers.insert(viewer_key.to_string());
            }

            match kind {
                "chat" => {
                    let text = ev["text"].as_str().unwrap_or("").trim();
                    if text.is_empty() || is_host {
                        continue;
                    }
                    if let Some(entry) = active.upsert_viewer(
                        viewer_key,
                        is_host,
                        raw_username,
                        username,
                        display_id,
                        &avatar_url,
                        &avatar_fallback_urls,
                        elapsed_secs,
                    ) {
                        entry.chat_count = entry.chat_count.saturating_add(1);
                    }
                    active.push_chat(ReportChatEntry {
                        viewer_key: viewer_key.to_string(),
                        avatar: None,
                        elapsed_secs,
                        username: username.to_string(),
                        display_id: display_id.to_string(),
                        text: text.to_string(),
                        is_host: false,
                    });
                }
                "like" => {
                    let count = ev["count"].as_u64().unwrap_or(1).max(1);
                    if let Some(entry) = active.upsert_viewer(
                        viewer_key,
                        is_host,
                        raw_username,
                        username,
                        display_id,
                        &avatar_url,
                        &avatar_fallback_urls,
                        elapsed_secs,
                    ) {
                        entry.like_count = entry.like_count.saturating_add(count);
                    }
                }
                "share" => {
                    if let Some(entry) = active.upsert_viewer(
                        viewer_key,
                        is_host,
                        raw_username,
                        username,
                        display_id,
                        &avatar_url,
                        &avatar_fallback_urls,
                        elapsed_secs,
                    ) {
                        entry.share_count = entry.share_count.saturating_add(1);
                    }
                }
                "follow" => {
                    if let Some(entry) = active.upsert_viewer(
                        viewer_key,
                        is_host,
                        raw_username,
                        username,
                        display_id,
                        &avatar_url,
                        &avatar_fallback_urls,
                        elapsed_secs,
                    ) {
                        entry.followed = true;
                    }
                }
                "gift" => {
                    let gift_id = ev["giftId"].as_str().unwrap_or("").trim();
                    let group_id = ev["groupId"].as_str().unwrap_or("").trim();
                    let count = ev["count"].as_u64().unwrap_or(1).max(1);
                    let diamonds = ev["diamonds"].as_u64().unwrap_or(0);
                    let is_combo = ev["isCombo"].as_bool().unwrap_or(false);
                    let repeat_end = ev["repeatEnd"].as_bool().unwrap_or(false);

                    let (delta_count, delta_diamonds) = if is_combo && !viewer_key.is_empty() {
                        let combo_key = format!("{viewer_key}:{gift_id}:{group_id}");
                        if let Some(pos) = active
                            .active_combos
                            .iter()
                            .position(|(k, _, _)| k == &combo_key)
                        {
                            let (_, prev_c, prev_d) = active.active_combos[pos];
                            let dc = count.saturating_sub(prev_c);
                            let dd = diamonds.saturating_sub(prev_d);
                            if repeat_end {
                                active.active_combos.remove(pos);
                            } else {
                                active.active_combos[pos].1 = prev_c.max(count);
                                active.active_combos[pos].2 = prev_d.max(diamonds);
                            }
                            (dc, dd)
                        } else {
                            if !repeat_end {
                                if active.active_combos.len() >= MAX_ACTIVE_COMBOS {
                                    active.active_combos.pop_front();
                                }
                                active.active_combos.push_back((combo_key, count, diamonds));
                            }
                            (count, diamonds)
                        }
                    } else {
                        (count, diamonds)
                    };

                    active.total_gift_items = active.total_gift_items.saturating_add(delta_count);
                    if let Some(entry) = active.upsert_viewer(
                        viewer_key,
                        is_host,
                        raw_username,
                        username,
                        display_id,
                        &avatar_url,
                        &avatar_fallback_urls,
                        elapsed_secs,
                    ) {
                        entry.diamonds = entry.diamonds.saturating_add(delta_diamonds);
                        entry.gift_items = entry.gift_items.saturating_add(delta_count);
                    }
                }
                "join" | "subscribe" => {
                    let _ = active.upsert_viewer(
                        viewer_key,
                        is_host,
                        raw_username,
                        username,
                        display_id,
                        &avatar_url,
                        &avatar_fallback_urls,
                        elapsed_secs,
                    );
                }
                _ => {}
            }
        }
    }

    pub(in crate::app) fn finish_session(
        &mut self,
        feed: &LiveFeedState,
        dropped_reason: Option<&str>,
        project_root: &Path,
        open_modal: bool,
    ) {
        let Some(active) = self.active.take() else {
            return;
        };
        let duration_secs = active.started_at.elapsed().as_secs().max(1);
        let ended_unix_secs = now_unix_secs().max(active.started_unix_secs + 1);
        let samples = active.telemetry_samples;
        let avg_bitrate_kbps = if samples > 0 {
            (active.sum_bitrate_kbps / samples as f64).round() as u64
        } else {
            0
        };
        let avg_fps = if samples > 0 {
            active.sum_fps / samples as f64
        } else {
            0.0
        };
        let avg_delay_ms = if samples > 0 {
            active.sum_delay_ms / samples
        } else {
            0
        };
        let avg_cpu_pct = if samples > 0 {
            active.sum_cpu_pct / samples as f64
        } else {
            0.0
        };
        let avg_gpu_pct = if samples > 0 {
            active.sum_gpu_pct / samples as f64
        } else {
            0.0
        };

        let sum_gifter_diamonds: u64 = active
            .viewers
            .values()
            .fold(0u64, |acc, v| acc.saturating_add(v.diamonds));
        let top_viewers = rank_top_viewers(&active.viewers, MAX_TOP_RANKED_ROWS);
        let top_gifters = rank_top_gifters(&active.viewers, MAX_TOP_RANKED_ROWS);

        let total_diamonds = feed.total_diamonds.max(sum_gifter_diamonds);
        let unique_viewers = (active.unique_viewers.len().max(feed.known_user_count()) as u64)
            .max(active.peak_viewers);
        let peak_viewers = active.peak_viewers.max(feed.viewer_count);
        let title = if active.input.title.trim().is_empty() {
            "TikTok LIVE".to_string()
        } else {
            active.input.title.trim().to_string()
        };
        let encoder = if active.encoder.is_empty() {
            "Auto".to_string()
        } else {
            active.encoder.to_string()
        };
        let (ended_cleanly, end_note) = match dropped_reason {
            Some(reason) if !reason.trim().is_empty() => (false, reason.trim().to_string()),
            _ => (true, "Broadcast ended normally".to_string()),
        };
        let _ = &active.input.room_id;

        let mut chat_log: Vec<ReportChatEntry> = active.chat_log.into_iter().collect();
        // Resolve late profile data once per identity, never by nickname.
        let mut photos = HashMap::new();
        for chat in &mut chat_log {
            let key = std::mem::take(&mut chat.viewer_key);
            if chat.is_host || key.is_empty() {
                continue;
            }
            if let Some(viewer) = active.viewers.get(&key) {
                chat.username.clone_from(&viewer.username);
                chat.display_id.clone_from(&viewer.display_id);
                if !viewer.avatar_url.is_empty() {
                    chat.avatar = Some(Arc::clone(photos.entry(key).or_insert_with(|| {
                        Arc::new((
                            viewer.avatar_url.clone(),
                            viewer.avatar_fallback_urls.clone(),
                        ))
                    })));
                }
            }
        }
        let mut report = CompletedLiveReport {
            duration_secs,
            title,
            category: active.input.category.trim().to_string(),
            width: active.input.width,
            height: active.input.height,
            target_fps: active.input.fps,
            target_bitrate_kbps: active.input.bitrate_kbps,
            encoder,
            ended_cleanly,
            end_note,
            peak_viewers,
            unique_viewers,
            total_chat_messages: active.total_chat_messages,
            total_likes: feed.total_likes,
            total_diamonds,
            total_gift_items: active.total_gift_items,
            new_followers: feed.follow_count,
            shares: feed.share_count,
            telemetry_samples: samples,
            avg_bitrate_kbps,
            peak_bitrate_kbps: active.peak_bitrate_kbps.round() as u64,
            avg_fps,
            total_drops: active.last_total_drops,
            avg_delay_ms,
            peak_delay_ms: active.peak_delay_ms,
            avg_cpu_pct,
            peak_cpu_pct: active.peak_cpu_pct,
            avg_gpu_pct,
            peak_gpu_pct: active.peak_gpu_pct,
            auto_adapt_steps: active.auto_adapt_steps,
            top_viewers,
            top_gifters,
            chat_log,
            summary_text: String::new(),
            chat_text: String::new(),
            saved_file_name: None,
        };
        report.summary_text = build_summary_markdown(&report);
        report.chat_text = build_chat_transcript_text(&report.chat_log);
        let full_md = build_full_report_markdown(&report);
        let reports_dir = stream_reports_dir(project_root);
        if let Ok(file_name) = write_and_prune_report_file(&reports_dir, ended_unix_secs, &full_md)
        {
            report.saved_file_name = Some(file_name);
        }

        self.chat_filter.clear();
        self.copied_label = None;
        self.modal_y_offset = None;
        self.last_report = Some(report);
        if open_modal {
            self.open = true;
        }
    }

    pub(in crate::app) fn ranked_avatar_keys(&self) -> impl Iterator<Item = &str> {
        self.last_report
            .iter()
            .flat_map(|report| {
                report
                    .top_viewers
                    .iter()
                    .map(|v| v.avatar_url.as_str())
                    .chain(report.top_gifters.iter().map(|g| g.avatar_url.as_str()))
            })
            .filter(|url| !url.is_empty())
            .map(crate::obs_model::canonical_avatar_key)
    }

    pub(in crate::app) fn show(
        &mut self,
        ctx: &egui::Context,
        project_root: &Path,
        avatar_textures: &HashMap<String, TextureHandle>,
    ) -> Vec<(String, Vec<String>)> {
        let modal_layer = egui::LayerId::new(egui::Order::Middle, Id::new("post_live_summary"));
        if !self.open {
            if self.modal_y_offset.take().is_some() {
                ctx.set_transform_layer(modal_layer, egui::emath::TSTransform::IDENTITY);
            }
            return Vec::new();
        }
        let mut open = self.open;
        let mut close_clicked = false;
        let mut open_folder = false;
        let reports_dir = stream_reports_dir(project_root);
        let has_reports_folder = reports_dir.is_dir();
        let mut uncached_avatars = self
            .last_report
            .as_ref()
            .map(|rep| collect_uncached_summary_avatars(rep, avatar_textures))
            .unwrap_or_default();

        show_studio_modal(
            ctx,
            "post_live_summary",
            "LIVE Summary",
            Some(ObsIcon::Monitor),
            LIVE_SUMMARY_MODAL_WIDTH,
            &mut open,
            |ui, width| {
                let full_w = ui.available_width().max(width);
                ui.set_min_width(full_w);
                ui.set_max_width(full_w);
                ui.spacing_mut().item_spacing.y = 0.0;

                let Some(rep) = &self.last_report else {
                    paint_empty_summary_state(
                        ui,
                        full_w,
                        has_reports_folder,
                        &mut close_clicked,
                        &mut open_folder,
                    );
                    return;
                };

                let hero_rect = paint_hero_broadcast_card(ui, full_w, rep);
                ui.add_space(6.0);

                // Section: LIVE Overview (Uniform 3-Column x 2-Row Bento KPI Grid)
                ui.allocate_ui_with_layout(
                    Vec2::new(full_w, 18.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.label(
                            RichText::new("LIVE Overview")
                                .strong()
                                .size(12.0)
                                .color(TEXT_PRIMARY),
                        );
                    },
                );
                ui.add_space(4.0);

                let gap = 10.0_f32;
                let card_w = ((full_w - gap * 2.0) / 3.0).floor().max(150.0);
                let last_col_w = (full_w - (card_w + gap) * 2.0).max(card_w);

                let unique_or_peak = rep.unique_viewers.max(rep.peak_viewers);
                let likes_sub = if rep.duration_secs >= 60 && rep.total_likes > 0 {
                    format!(
                        "{:.1} / min rate",
                        rep.total_likes as f64 / (rep.duration_secs as f64 / 60.0)
                    )
                } else {
                    "Audience likes".to_string()
                };
                let health_hero = if rep.telemetry_samples > 0 {
                    format!("{:.0} FPS · {} kbps", rep.avg_fps, rep.avg_bitrate_kbps)
                } else {
                    format!("{} FPS · {}x{}", rep.target_fps, rep.width, rep.height)
                };
                let health_sub = format_stream_health_sub(rep);
                let health_accent = if rep.telemetry_samples > 0 && rep.total_drops > 0 {
                    STATE_AMBER
                } else {
                    STATE_EMERALD
                };

                let row1 = [
                    KpiCardSpec {
                        icon: KpiIcon::Views,
                        accent: TT_CYAN,
                        label: "Unique Viewers",
                        primary: format_compact_count(unique_or_peak),
                        sub: format!("{} peak concurrent", format_compact_count(rep.peak_viewers)),
                    },
                    KpiCardSpec {
                        icon: KpiIcon::Diamonds,
                        accent: TT_GOLD,
                        label: "Diamonds",
                        primary: format_compact_count(rep.total_diamonds),
                        sub: format!(
                            "{} gifts received",
                            format_compact_count(rep.total_gift_items)
                        ),
                    },
                    KpiCardSpec {
                        icon: KpiIcon::Followers,
                        accent: STATE_EMERALD,
                        label: "New Followers",
                        primary: format!("+{}", format_compact_count(rep.new_followers)),
                        sub: format!("{} shares", format_compact_count(rep.shares)),
                    },
                ];
                let row2 = [
                    KpiCardSpec {
                        icon: KpiIcon::Likes,
                        accent: TT_ROSE,
                        label: "Likes",
                        primary: format_compact_count(rep.total_likes),
                        sub: likes_sub,
                    },
                    KpiCardSpec {
                        icon: KpiIcon::Chat,
                        accent: TT_SKY,
                        label: "Live Chat",
                        primary: format_compact_count(rep.total_chat_messages),
                        sub: format!("{} saved in transcript", rep.chat_log.len()),
                    },
                    KpiCardSpec {
                        icon: KpiIcon::Health,
                        accent: health_accent,
                        label: "Stream Health",
                        primary: health_hero,
                        sub: health_sub,
                    },
                ];

                let mut kpi_row_rect = Rect::NOTHING;
                for (row_idx, row) in [&row1, &row2].into_iter().enumerate() {
                    let row_resp = ui.allocate_ui_with_layout(
                        Vec2::new(full_w, KPI_CARD_HEIGHT),
                        Layout::left_to_right(Align::Min),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for (col_idx, spec) in row.iter().enumerate() {
                                let w = if col_idx == 2 { last_col_w } else { card_w };
                                paint_kpi_card(ui, w, KPI_CARD_HEIGHT, spec);
                            }
                        },
                    );
                    if row_idx == 0 {
                        kpi_row_rect = row_resp.response.rect;
                        ui.add_space(6.0);
                    }
                }

                ui.add_space(6.0);

                // Section: Side-by-side Top Viewers | Top Gifters Ranked Panels
                let panel_gap = 10.0_f32;
                let left_panel_w = ((full_w - panel_gap) * 0.5).floor().max(180.0);
                let right_panel_w = (full_w - left_panel_w - panel_gap).max(left_panel_w);
                let max_rows = rep.top_viewers.len().max(rep.top_gifters.len());
                let panel_list_h = if max_rows == 0 {
                    52.0
                } else {
                    let visible = max_rows.min(5) as f32;
                    (visible * RANKED_ROW_HEIGHT + (visible - 1.0).max(0.0) * RANKED_ROW_GAP + 2.0)
                        .min(RANKED_LIST_MAX_HEIGHT)
                };

                let mut viewers_panel_rect = Rect::NOTHING;
                let mut gifters_panel_rect = Rect::NOTHING;
                ui.allocate_ui_with_layout(
                    Vec2::new(full_w, 0.0),
                    Layout::left_to_right(Align::Min),
                    |ui| {
                        ui.set_min_width(full_w);
                        ui.set_max_width(full_w);
                        ui.spacing_mut().item_spacing.x = panel_gap;

                        viewers_panel_rect = ui
                            .allocate_ui_with_layout(
                                Vec2::new(left_panel_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_min_width(left_panel_w);
                                    ui.set_max_width(left_panel_w);
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    paint_top_viewers_panel(
                                        ui,
                                        left_panel_w,
                                        panel_list_h,
                                        rep,
                                        avatar_textures,
                                    );
                                },
                            )
                            .response
                            .rect;

                        gifters_panel_rect = ui
                            .allocate_ui_with_layout(
                                Vec2::new(right_panel_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_min_width(right_panel_w);
                                    ui.set_max_width(right_panel_w);
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    paint_top_gifters_panel(
                                        ui,
                                        right_panel_w,
                                        panel_list_h,
                                        rep,
                                        avatar_textures,
                                    );
                                },
                            )
                            .response
                            .rect;
                    },
                );

                ui.add_space(6.0);

                // Section: Full-Width Searchable Chat Transcript
                let needle = self.chat_filter.trim().to_lowercase();
                let filtered_entries: Vec<&ReportChatEntry> = rep
                    .chat_log
                    .iter()
                    .filter(|entry| {
                        needle.is_empty()
                            || entry.username.to_lowercase().contains(&needle)
                            || entry.display_id.to_lowercase().contains(&needle)
                            || entry.text.to_lowercase().contains(&needle)
                    })
                    .collect();
                let total_chat_count = rep.total_chat_messages.max(rep.chat_log.len() as u64);
                let chat_count_badge = if needle.is_empty() {
                    format_compact_count(total_chat_count)
                } else {
                    format!(
                        "{} / {}",
                        filtered_entries.len(),
                        format_compact_count(total_chat_count)
                    )
                };

                ui.allocate_ui_with_layout(
                    Vec2::new(full_w, 24.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 7.0;
                        ui.label(
                            RichText::new("Chat Transcript")
                                .strong()
                                .size(12.0)
                                .color(TEXT_PRIMARY),
                        );
                        paint_inline_pill(
                            ui,
                            &chat_count_badge,
                            Color32::from_rgb(24, 31, 44),
                            BORDER_CONTROL,
                            TEXT_SECONDARY,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            if !self.chat_filter.is_empty()
                                && icon_button(
                                    ui,
                                    ObsIcon::Close,
                                    24.0,
                                    ICON_IDLE,
                                    Color32::from_rgb(44, 52, 68),
                                    "Clear filter",
                                )
                                .clicked()
                            {
                                self.chat_filter.clear();
                            }
                            ui.add(
                                egui::TextEdit::singleline(&mut self.chat_filter)
                                    .hint_text("Filter chat...")
                                    .desired_width(210.0)
                                    .margin(Margin::symmetric(8, 4)),
                            );
                        });
                    },
                );
                ui.add_space(4.0);

                let tx_frame = egui::Frame::new()
                    .fill(BG_STAGE)
                    .stroke(Stroke::new(1.0_f32, BORDER_DOCK))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(10, 6));
                let tx_inner_w = (full_w - tx_frame.total_margin().sum().x).max(200.0);
                let tx_resp = tx_frame.show(ui, |ui| {
                    ui.set_min_width(tx_inner_w);
                    ui.set_max_width(tx_inner_w);
                    ui.set_min_height(64.0);
                    egui::ScrollArea::vertical()
                        .id_salt("post_live_chat_transcript_scroll")
                        .max_height(88.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let scroll_w = ui.available_width().max(tx_inner_w - 10.0);
                            ui.set_min_width(scroll_w);
                            ui.spacing_mut().item_spacing.y = 3.0;
                            if rep.chat_log.is_empty() {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new("No chat messages during this broadcast.")
                                        .color(TEXT_MUTED)
                                        .size(11.5),
                                );
                            } else if filtered_entries.is_empty() {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new("No matching messages.")
                                        .color(TEXT_MUTED)
                                        .size(11.5),
                                );
                            } else {
                                for (row_i, entry) in filtered_entries.iter().enumerate() {
                                    paint_transcript_chat_row(
                                        ui,
                                        row_i,
                                        entry,
                                        avatar_textures,
                                        &mut uncached_avatars,
                                    );
                                }
                            }
                        });
                });

                #[cfg(test)]
                ctx.data_mut(|d| {
                    d.insert_temp(
                        Id::new("post_live_summary_debug_rects"),
                        SummaryLayoutRects {
                            hero: hero_rect,
                            kpi_row: kpi_row_rect,
                            viewers_panel: viewers_panel_rect,
                            gifters_panel: gifters_panel_rect,
                            transcript: tx_resp.response.rect,
                        },
                    );
                });
                #[cfg(not(test))]
                let _ = (
                    hero_rect,
                    kpi_row_rect,
                    viewers_panel_rect,
                    gifters_panel_rect,
                    &tx_resp,
                );

                if let Some(ref fname) = rep.saved_file_name {
                    ui.add_space(5.0);
                    ui.label(
                        RichText::new(format!("Saved locally to stream_reports/{fname}"))
                            .color(TEXT_MUTED)
                            .size(11.0),
                    );
                }

                modal_footer_sep(ui, full_w);
                ui.allocate_ui_with_layout(
                    Vec2::new(full_w, 28.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if report_action_button(ui, "Copy Summary", 104.0, true).clicked() {
                            ctx.copy_text(rep.summary_text.clone());
                            self.copied_label = Some(("Summary copied", Instant::now()));
                            ctx.request_repaint_after(Duration::from_secs(2));
                        }
                        if report_action_button(ui, "Copy Chat", 88.0, !rep.chat_log.is_empty())
                            .clicked()
                        {
                            ctx.copy_text(rep.chat_text.clone());
                            self.copied_label = Some(("Chat copied", Instant::now()));
                            ctx.request_repaint_after(Duration::from_secs(2));
                        }
                        if has_reports_folder
                            && report_action_button(ui, "Open Folder", 96.0, true).clicked()
                        {
                            open_folder = true;
                        }
                        if let Some((msg, at)) = self.copied_label
                            && at.elapsed() < Duration::from_secs(2)
                        {
                            ui.label(RichText::new(msg).color(STATE_EMERALD).size(11.5));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if modal_primary_button(ui, "Done", true).clicked() {
                                close_clicked = true;
                            }
                        });
                    },
                );
            },
        );

        if close_clicked {
            open = false;
        }
        self.open = open;

        if open
            && let Some(raw_rect) = ctx.memory(|m| m.area_rect(modal_layer.id))
            && raw_rect.height() > 40.0
        {
            let screen = ctx.screen_rect();
            let pad = 14.0_f32;
            let mut dy = *self.modal_y_offset.get_or_insert_with(|| {
                let centered_top =
                    (screen.center().y - raw_rect.height() * 0.5).max(screen.min.y + pad);
                (centered_top - raw_rect.min.y).round()
            });
            if raw_rect.max.y + dy > screen.max.y - pad {
                dy = (screen.max.y - pad - raw_rect.max.y).round();
            }
            if raw_rect.min.y + dy < screen.min.y + pad {
                dy = (screen.min.y + pad - raw_rect.min.y).round();
            }
            self.modal_y_offset = Some(dy);
            ctx.set_transform_layer(
                modal_layer,
                egui::emath::TSTransform::from_translation(Vec2::new(0.0, dy)),
            );
        } else {
            self.modal_y_offset = None;
            ctx.set_transform_layer(modal_layer, egui::emath::TSTransform::IDENTITY);
        }

        if open_folder && reports_dir.is_dir() {
            let _ = Command::new("explorer.exe").arg(&reports_dir).spawn();
        }
        if self.open {
            uncached_avatars
        } else {
            Vec::new()
        }
    }
}

impl StudioLiteApp {
    pub(in crate::app) fn enqueue_live_report_avatars(
        &mut self,
        avatars: Vec<(String, Vec<String>)>,
    ) {
        if avatars.is_empty() {
            return;
        }
        let Some(client) = self.bridge.clone() else {
            return;
        };
        for (url, fallbacks) in avatars {
            if self.avatar_pending.len() >= crate::obs_model::MAX_AVATAR_PENDING {
                break;
            }
            let trimmed = url.trim();
            if trimmed.is_empty() {
                continue;
            }
            let canon = crate::obs_model::canonical_avatar_key(trimmed);
            if self.avatar_textures.contains_key(trimmed)
                || (!canon.is_empty() && self.avatar_textures.contains_key(canon))
            {
                continue;
            }
            let retry_blocked = self
                .avatar_failed
                .get(trimmed)
                .or_else(|| {
                    (!canon.is_empty())
                        .then(|| self.avatar_failed.get(canon))
                        .flatten()
                })
                .is_some_and(|(at, tries)| *tries >= 3 || at.elapsed() < Duration::from_secs(12));
            if retry_blocked
                || self.avatar_pending.contains(trimmed)
                || (!canon.is_empty() && self.avatar_pending.contains(canon))
            {
                continue;
            }
            let pending_key = if canon.is_empty() {
                trimmed.to_string()
            } else {
                canon.to_string()
            };
            if self.avatar_pending.insert(pending_key.clone())
                && self
                    .avatar_worker_tx
                    .try_send(ImageRequest {
                        client: Some(Arc::clone(&client)),
                        url: trimmed.to_string(),
                        fallbacks,
                        gift_cache: None,
                    })
                    .is_err()
            {
                self.avatar_pending.remove(&pending_key);
            }
        }
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug)]
struct SummaryLayoutRects {
    hero: Rect,
    kpi_row: Rect,
    viewers_panel: Rect,
    gifters_panel: Rect,
    transcript: Rect,
}

pub(in crate::app) fn viewer_engagement_score(
    chat_count: u64,
    like_count: u64,
    share_count: u64,
    followed: bool,
) -> u64 {
    chat_count
        .saturating_mul(5)
        .saturating_add(share_count.saturating_mul(10))
        .saturating_add(u64::from(followed) * 10)
        .saturating_add(like_count.min(300))
}

fn format_viewer_breakdown(viewer: &ViewerSummary) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(4);
    if viewer.chat_count > 0 {
        parts.push(format!(
            "{} {}",
            format_compact_count(viewer.chat_count),
            if viewer.chat_count == 1 {
                "chat"
            } else {
                "chats"
            }
        ));
    }
    if viewer.like_count > 0 {
        parts.push(format!(
            "{} {}",
            format_compact_count(viewer.like_count),
            if viewer.like_count == 1 {
                "like"
            } else {
                "likes"
            }
        ));
    }
    if viewer.share_count == 1 {
        parts.push("shared".to_string());
    } else if viewer.share_count > 1 {
        parts.push(format!(
            "{} shares",
            format_compact_count(viewer.share_count)
        ));
    }
    if viewer.followed {
        parts.push("followed".to_string());
    }
    if parts.is_empty() {
        "active viewer".to_string()
    } else {
        parts.join(" · ")
    }
}

fn rank_top_viewers(viewers: &HashMap<String, ViewerRecord>, limit: usize) -> Vec<ViewerSummary> {
    let mut ranked: Vec<ViewerSummary> = viewers
        .values()
        .filter_map(|v| {
            let score =
                viewer_engagement_score(v.chat_count, v.like_count, v.share_count, v.followed);
            (score > 0).then(|| ViewerSummary {
                username: v.username.clone(),
                display_id: v.display_id.clone(),
                avatar_url: v.avatar_url.clone(),
                avatar_fallback_urls: v.avatar_fallback_urls.clone(),
                chat_count: v.chat_count,
                like_count: v.like_count,
                share_count: v.share_count,
                followed: v.followed,
                score,
                first_seen_secs: v.first_seen_secs,
                last_seen_secs: v.last_seen_secs,
            })
        })
        .collect();
    ranked.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| b.like_count.cmp(&a.like_count))
            .then_with(|| b.last_seen_secs.cmp(&a.last_seen_secs))
            .then_with(|| a.username.cmp(&b.username))
    });
    ranked.truncate(limit);
    ranked
}

fn rank_top_gifters(viewers: &HashMap<String, ViewerRecord>, limit: usize) -> Vec<GifterSummary> {
    let mut ranked: Vec<GifterSummary> = viewers
        .values()
        .filter(|v| v.diamonds > 0 || v.gift_items > 0)
        .map(|v| GifterSummary {
            username: v.username.clone(),
            display_id: v.display_id.clone(),
            avatar_url: v.avatar_url.clone(),
            avatar_fallback_urls: v.avatar_fallback_urls.clone(),
            diamonds: v.diamonds,
            gift_items: v.gift_items,
        })
        .collect();
    ranked.sort_by(|a, b| {
        b.diamonds
            .cmp(&a.diamonds)
            .then_with(|| b.gift_items.cmp(&a.gift_items))
            .then_with(|| a.username.cmp(&b.username))
    });
    ranked.truncate(limit);
    ranked
}

fn lookup_avatar_texture<'a>(
    avatar_textures: &'a HashMap<String, TextureHandle>,
    avatar_url: &str,
) -> Option<&'a TextureHandle> {
    let url = avatar_url.trim();
    if url.is_empty() {
        return None;
    }
    let canon = crate::obs_model::canonical_avatar_key(url);
    avatar_textures.get(url).or_else(|| {
        (!canon.is_empty())
            .then(|| avatar_textures.get(canon))
            .flatten()
    })
}

fn collect_uncached_summary_avatars(
    rep: &CompletedLiveReport,
    avatar_textures: &HashMap<String, TextureHandle>,
) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let candidates = rep
        .top_viewers
        .iter()
        .map(|v| (v.avatar_url.as_str(), v.avatar_fallback_urls.as_slice()))
        .chain(
            rep.top_gifters
                .iter()
                .map(|g| (g.avatar_url.as_str(), g.avatar_fallback_urls.as_slice())),
        );
    for (url, fallbacks) in candidates {
        let trimmed = url.trim();
        if trimmed.is_empty() || lookup_avatar_texture(avatar_textures, trimmed).is_some() {
            continue;
        }
        let canon = crate::obs_model::canonical_avatar_key(trimmed);
        let dedup_key = if canon.is_empty() {
            trimmed.to_string()
        } else {
            canon.to_string()
        };
        if seen.insert(dedup_key) {
            out.push((trimmed.to_string(), fallbacks.to_vec()));
        }
    }
    out
}

impl ActiveLiveSession {
    fn push_chat(&mut self, entry: ReportChatEntry) {
        self.total_chat_messages = self.total_chat_messages.saturating_add(1);
        if self.chat_log.len() >= MAX_REPORT_CHAT_LOG {
            self.chat_log.pop_front();
        }
        self.chat_log.push_back(entry);
    }

    #[allow(clippy::too_many_arguments)]
    fn upsert_viewer(
        &mut self,
        viewer_key: &str,
        is_host: bool,
        raw_username: &str,
        username: &str,
        display_id: &str,
        avatar_url: &str,
        avatar_fallback_urls: &[String],
        elapsed_secs: u64,
    ) -> Option<&mut ViewerRecord> {
        if viewer_key.is_empty() || is_host {
            return None;
        }
        if !self.viewers.contains_key(viewer_key) && self.viewers.len() >= MAX_VIEWER_RECORDS {
            return None;
        }
        let entry = self
            .viewers
            .entry(viewer_key.to_string())
            .or_insert_with(|| ViewerRecord {
                username: username.to_string(),
                display_id: display_id.to_string(),
                avatar_url: String::new(),
                avatar_fallback_urls: Vec::new(),
                chat_count: 0,
                like_count: 0,
                share_count: 0,
                followed: false,
                diamonds: 0,
                gift_items: 0,
                first_seen_secs: elapsed_secs,
                last_seen_secs: elapsed_secs,
            });
        // Sparse events can carry a placeholder or handle instead of the nickname.
        if !raw_username.is_empty()
            && raw_username != "Viewer"
            && (raw_username != display_id
                || entry.username == "Viewer"
                || entry.username == entry.display_id)
        {
            entry.username = raw_username.to_string();
        } else if entry.username == "Viewer" && !display_id.is_empty() {
            entry.username = display_id.to_string();
        }
        if !display_id.is_empty() {
            entry.display_id = display_id.to_string();
        }
        if !avatar_url.is_empty() {
            entry.avatar_url = avatar_url.to_string();
            entry.avatar_fallback_urls = avatar_fallback_urls.to_vec();
        }
        entry.last_seen_secs = elapsed_secs;
        Some(entry)
    }
}

#[derive(Clone, Copy)]
enum KpiIcon {
    Views,
    Diamonds,
    Followers,
    Likes,
    Chat,
    Health,
}

struct KpiCardSpec<'a> {
    icon: KpiIcon,
    accent: Color32,
    label: &'a str,
    primary: String,
    sub: String,
}

fn paint_empty_summary_state(
    ui: &mut egui::Ui,
    full_w: f32,
    has_reports_folder: bool,
    close_clicked: &mut bool,
    open_folder: &mut bool,
) {
    let frame = egui::Frame::new()
        .fill(HERO_CARD_BG)
        .stroke(Stroke::new(1.0_f32, HERO_CARD_BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(16, 16));
    let inner_w = (full_w - frame.total_margin().sum().x).max(180.0);
    frame.show(ui, |ui| {
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.label(
            RichText::new("No completed broadcast in this session")
                .strong()
                .size(14.0)
                .color(TEXT_PRIMARY),
        );
        ui.label(
            RichText::new("End a LIVE broadcast to review audience stats and chat history.")
                .color(TEXT_SECONDARY)
                .size(12.0),
        );
    });
    modal_footer_sep(ui, full_w);
    ui.allocate_ui_with_layout(
        Vec2::new(full_w, 28.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if modal_primary_button(ui, "Done", true).clicked() {
                *close_clicked = true;
            }
            if has_reports_folder && report_action_button(ui, "Open Folder", 96.0, true).clicked() {
                *open_folder = true;
            }
        },
    );
}

fn paint_hero_broadcast_card(ui: &mut egui::Ui, full_w: f32, rep: &CompletedLiveReport) -> Rect {
    let bg_slot = ui.painter().add(egui::Shape::Noop);
    let inner_w = (full_w - 28.0).max(200.0);

    let frame_resp = egui::Frame::NONE
        .inner_margin(Margin::symmetric(14, 9))
        .show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.spacing_mut().item_spacing.y = 0.0;

            let (dot, pill_bg, pill_border, pill_fg, status_label) = if rep.ended_cleanly {
                (
                    STATE_EMERALD,
                    Color32::from_rgb(14, 39, 31),
                    Color32::from_rgb(26, 82, 63),
                    STATE_EMERALD,
                    format!("Completed · {}", format_duration_hms(rep.duration_secs)),
                )
            } else {
                (
                    STATE_AMBER,
                    Color32::from_rgb(46, 31, 14),
                    Color32::from_rgb(96, 62, 22),
                    STATE_AMBER,
                    format!("Interrupted · {}", format_duration_hms(rep.duration_secs)),
                )
            };

            let status_galley = ui.painter().layout_no_wrap(
                status_label.clone(),
                FontId::proportional(11.5),
                pill_fg,
            );
            let status_w = status_galley.size().x + 24.0;
            let left_w = (inner_w - status_w - 14.0).max(180.0);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.allocate_ui_with_layout(
                    Vec2::new(left_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_min_width(left_w);
                        ui.set_max_width(left_w);
                        ui.spacing_mut().item_spacing.y = 5.0;

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 7.0;
                            paint_live_badge_pill(ui);

                            let cat_text = truncate_chars(rep.category.trim(), 28);
                            let cat_reserve = if cat_text.is_empty() {
                                0.0
                            } else {
                                let cg = ui.painter().layout_no_wrap(
                                    cat_text.clone(),
                                    FontId::proportional(11.0),
                                    TT_CYAN,
                                );
                                cg.size().x + 24.0
                            };
                            let title_max_w = (ui.available_width() - cat_reserve).max(90.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(title_max_w, 20.0),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.set_max_width(title_max_w);
                                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                                    ui.label(
                                        RichText::new(&rep.title)
                                            .strong()
                                            .size(15.5)
                                            .color(TEXT_PRIMARY),
                                    );
                                },
                            );
                            if !cat_text.is_empty() {
                                paint_inline_pill(
                                    ui,
                                    &cat_text,
                                    Color32::from_rgb(15, 36, 46),
                                    Color32::from_rgb(26, 78, 96),
                                    Color32::from_rgb(103, 232, 249),
                                );
                            }
                        });

                        let tech_summary = format!(
                            "{}x{}  ·  {} FPS  ·  {} kbps target  ·  {}",
                            rep.width,
                            rep.height,
                            rep.target_fps,
                            rep.target_bitrate_kbps,
                            rep.encoder
                        );
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                        ui.label(RichText::new(tech_summary).color(TEXT_SECONDARY).size(11.5));
                    },
                );

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let _ =
                        paint_status_pill(ui, dot, pill_bg, pill_border, pill_fg, &status_label);
                });
            });

            if !rep.ended_cleanly && !rep.end_note.trim().is_empty() {
                ui.add_space(8.0);
                let note_frame = egui::Frame::new()
                    .fill(Color32::from_rgb(40, 27, 13))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(92, 58, 20)))
                    .corner_radius(CornerRadius::same(5))
                    .inner_margin(Margin::symmetric(10, 6));
                let note_w = (inner_w - note_frame.total_margin().sum().x).max(120.0);
                note_frame.show(ui, |ui| {
                    ui.set_min_width(note_w);
                    ui.set_max_width(note_w);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (dot_r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                        ui.painter().circle_filled(dot_r.center(), 3.0, STATE_AMBER);
                        ui.label(
                            RichText::new(&rep.end_note)
                                .color(Color32::from_rgb(252, 211, 77))
                                .size(11.5),
                        );
                    });
                });
            }
        });

    let hero_rect = Rect::from_min_size(
        frame_resp.response.rect.min,
        Vec2::new(full_w, frame_resp.response.rect.height()),
    );

    let shapes = vec![
        egui::Shape::rect_filled(hero_rect, CornerRadius::same(8), HERO_CARD_BG),
        build_tiktok_top_accent_bar(hero_rect),
        egui::Shape::rect_stroke(
            hero_rect,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, HERO_CARD_BORDER),
            StrokeKind::Inside,
        ),
    ];
    ui.painter().set(bg_slot, egui::Shape::Vec(shapes));

    hero_rect
}

fn build_tiktok_top_accent_bar(card_rect: Rect) -> egui::Shape {
    let x0 = card_rect.min.x + 6.0;
    let x3 = (card_rect.max.x - 6.0).max(x0 + 12.0);
    let span = x3 - x0;
    let x1 = x0 + span * 0.56;
    let x2 = x0 + span * 0.72;
    let y0 = card_rect.min.y + 1.0;
    let y1 = card_rect.min.y + 3.0;
    let mid_col = Color32::from_rgb(138, 128, 224);

    let mut mesh = egui::Mesh::default();
    for (x, col) in [(x0, TT_ROSE), (x1, TT_ROSE), (x2, mid_col), (x3, TT_CYAN)] {
        mesh.colored_vertex(Pos2::new(x, y0), col);
        mesh.colored_vertex(Pos2::new(x, y1), col);
    }
    for seg in 0..3u32 {
        let base = seg * 2;
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base + 1, base + 3, base + 2);
    }
    egui::Shape::Mesh(Arc::new(mesh))
}

fn paint_live_badge_pill(ui: &mut egui::Ui) {
    let galley = ui.painter().layout_no_wrap(
        "LIVE".to_string(),
        FontId::proportional(10.5),
        Color32::WHITE,
    );
    let w = galley.size().x + 20.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 19.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(4), TT_ROSE);
    painter.circle_filled(
        Pos2::new(rect.min.x + 7.5, rect.center().y),
        2.3,
        Color32::WHITE,
    );
    painter.galley(
        Pos2::new(rect.min.x + 13.0, rect.center().y - galley.size().y * 0.5),
        galley,
        Color32::WHITE,
    );
}

fn paint_inline_pill(ui: &mut egui::Ui, text: &str, bg: Color32, border: Color32, fg: Color32) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(10.5), fg);
    let w = (galley.size().x + 14.0).max(24.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 19.0), Sense::hover());
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(9),
        bg,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    painter.galley(
        Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        fg,
    );
}

fn paint_kpi_card(ui: &mut egui::Ui, card_w: f32, card_h: f32, spec: &KpiCardSpec<'_>) {
    ui.allocate_ui_with_layout(
        Vec2::new(card_w, card_h),
        Layout::top_down(Align::Min),
        |ui| {
            let card_rect = Rect::from_min_size(ui.cursor().min, Vec2::new(card_w, card_h));
            ui.set_clip_rect(ui.clip_rect().intersect(card_rect));
            ui.set_min_size(Vec2::new(card_w, card_h));
            ui.set_max_size(Vec2::new(card_w, card_h));

            let hovered = ui.rect_contains_pointer(card_rect);
            let fill = if hovered {
                Color32::from_rgb(20, 25, 36)
            } else {
                KPI_CARD_BG
            };
            let border = if hovered {
                Color32::from_rgb(50, 62, 86)
            } else {
                KPI_CARD_BORDER
            };
            ui.painter().rect(
                card_rect,
                CornerRadius::same(7),
                fill,
                Stroke::new(1.0_f32, border),
                StrokeKind::Inside,
            );

            egui::Frame::NONE
                .inner_margin(Margin::symmetric(12, 5))
                .show(ui, |ui| {
                    let inner_w = (card_w - 24.0).max(80.0);
                    ui.set_min_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    ui.spacing_mut().item_spacing.y = 1.5;

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 7.0;
                        let (badge_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(19.0), Sense::hover());
                        paint_kpi_icon_badge(ui.painter(), badge_rect, spec.icon, spec.accent);
                        ui.label(RichText::new(spec.label).size(11.5).color(TEXT_SECONDARY));
                    });

                    ui.label(
                        RichText::new(&spec.primary)
                            .strong()
                            .size(17.5)
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(RichText::new(&spec.sub).size(10.5).color(TEXT_MUTED));
                });

            let used_h = (ui.cursor().min.y - card_rect.min.y).max(0.0);
            if used_h < card_h {
                ui.add_space(card_h - used_h);
            }
        },
    );
}

fn paint_kpi_icon_badge(painter: &egui::Painter, rect: Rect, icon: KpiIcon, accent: Color32) {
    let bg = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 30);
    let border = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 72);
    painter.rect(
        rect,
        CornerRadius::same(5),
        bg,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    let c = rect.center();
    match icon {
        KpiIcon::Views => {
            paint_icon(painter, rect.shrink(2.5), ObsIcon::EyeOpen, accent);
        }
        KpiIcon::Diamonds => {
            paint_gold_diamond(painter, c, 5.6);
        }
        KpiIcon::Followers => {
            let stroke = Stroke::new(1.35_f32, accent);
            painter.circle_stroke(Pos2::new(c.x - 1.7, c.y - 2.3), 2.2, stroke);
            painter.line_segment(
                [
                    Pos2::new(c.x - 5.1, c.y + 4.3),
                    Pos2::new(c.x - 4.1, c.y + 1.8),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - 4.1, c.y + 1.8),
                    Pos2::new(c.x + 0.7, c.y + 1.8),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + 0.7, c.y + 1.8),
                    Pos2::new(c.x + 1.7, c.y + 4.3),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + 2.3, c.y - 1.2),
                    Pos2::new(c.x + 5.7, c.y - 1.2),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + 4.0, c.y - 2.9),
                    Pos2::new(c.x + 4.0, c.y + 0.5),
                ],
                stroke,
            );
        }
        KpiIcon::Likes => {
            let r = 5.2_f32;
            painter.circle_filled(Pos2::new(c.x - r * 0.42, c.y - r * 0.24), r * 0.48, accent);
            painter.circle_filled(Pos2::new(c.x + r * 0.42, c.y - r * 0.24), r * 0.48, accent);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(c.x - r * 0.88, c.y - r * 0.05),
                    Pos2::new(c.x + r * 0.88, c.y - r * 0.05),
                    Pos2::new(c.x, c.y + r * 0.92),
                ],
                accent,
                Stroke::NONE,
            ));
            painter.circle_filled(
                Pos2::new(c.x - r * 0.38, c.y - r * 0.34),
                r * 0.18,
                Color32::from_rgba_unmultiplied(255, 210, 220, 175),
            );
        }
        KpiIcon::Chat => {
            let bubble = Rect::from_min_max(
                Pos2::new(c.x - 5.2, c.y - 4.5),
                Pos2::new(c.x + 5.2, c.y + 2.5),
            );
            painter.rect(
                bubble,
                CornerRadius::same(3),
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 24),
                Stroke::new(1.3_f32, accent),
                StrokeKind::Inside,
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(c.x - 2.8, c.y + 2.1),
                    Pos2::new(c.x - 4.2, c.y + 4.8),
                    Pos2::new(c.x - 0.5, c.y + 2.1),
                ],
                accent,
                Stroke::NONE,
            ));
            let line_s = Stroke::new(1.2_f32, accent);
            painter.line_segment(
                [
                    Pos2::new(c.x - 2.7, c.y - 1.8),
                    Pos2::new(c.x + 2.7, c.y - 1.8),
                ],
                line_s,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - 2.7, c.y + 0.3),
                    Pos2::new(c.x + 1.0, c.y + 0.3),
                ],
                line_s,
            );
        }
        KpiIcon::Health => {
            let pts = vec![
                Pos2::new(c.x - 5.4, c.y + 0.4),
                Pos2::new(c.x - 2.7, c.y + 0.4),
                Pos2::new(c.x - 1.1, c.y - 4.1),
                Pos2::new(c.x + 1.1, c.y + 4.1),
                Pos2::new(c.x + 2.7, c.y - 0.6),
                Pos2::new(c.x + 5.4, c.y - 0.6),
            ];
            painter.add(egui::Shape::line(pts, Stroke::new(1.45_f32, accent)));
        }
    }
}

fn paint_gold_diamond(painter: &egui::Painter, center: Pos2, r: f32) {
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center.x, center.y - r),
            Pos2::new(center.x + r * 0.88, center.y),
            Pos2::new(center.x, center.y + r),
            Pos2::new(center.x - r * 0.88, center.y),
        ],
        TT_GOLD,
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

fn rank_visual_palette(rank_idx: usize) -> (Color32, Color32, Color32, Color32) {
    match rank_idx {
        0 => (
            Color32::from_rgb(245, 158, 11),
            Color32::from_rgb(22, 23, 31),
            Color32::from_rgb(108, 79, 25),
            Color32::from_rgb(54, 39, 14),
        ),
        1 => (
            Color32::from_rgb(148, 163, 184),
            Color32::from_rgb(18, 22, 31),
            Color32::from_rgb(58, 70, 88),
            Color32::from_rgb(31, 38, 52),
        ),
        2 => (
            Color32::from_rgb(217, 119, 6),
            Color32::from_rgb(20, 21, 30),
            Color32::from_rgb(90, 55, 23),
            Color32::from_rgb(46, 29, 14),
        ),
        _ => (
            Color32::from_rgb(100, 116, 139),
            KPI_CARD_BG,
            KPI_CARD_BORDER,
            Color32::from_rgb(25, 31, 43),
        ),
    }
}

fn paint_rank_and_avatar(
    ui: &mut egui::Ui,
    rect: Rect,
    rank_idx: usize,
    username: &str,
    accent: Color32,
    rank_bg: Color32,
    avatar_tex: Option<&TextureHandle>,
) -> f32 {
    let cy = rect.center().y;
    let rank_text = format!("#{}", rank_idx + 1);
    let rank_galley = ui
        .painter()
        .layout_no_wrap(rank_text, FontId::proportional(10.5), accent);
    let rank_w = (rank_galley.size().x + 9.0).max(22.0);
    let rank_rect = Rect::from_center_size(
        Pos2::new(rect.min.x + 7.0 + rank_w * 0.5, cy),
        Vec2::new(rank_w, 19.0),
    );
    ui.painter().rect(
        rank_rect,
        CornerRadius::same(5),
        rank_bg,
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 88),
        ),
        StrokeKind::Inside,
    );
    ui.painter().galley(
        Pos2::new(
            rank_rect.center().x - rank_galley.size().x * 0.5,
            rank_rect.center().y - rank_galley.size().y * 0.5,
        ),
        rank_galley,
        accent,
    );

    let av_center = Pos2::new(rank_rect.max.x + 6.0 + 11.0, cy);
    let av_rect = Rect::from_center_size(av_center, Vec2::splat(22.0));
    let av_ring = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 140);
    if let Some(tex) = avatar_tex {
        egui::Image::new((tex.id(), av_rect.size()))
            .corner_radius(CornerRadius::same(11))
            .paint_at(ui, av_rect);
        ui.painter()
            .circle_stroke(av_center, 11.0, Stroke::new(1.15_f32, av_ring));
    } else {
        let av_bg = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 36);
        ui.painter().circle_filled(av_center, 11.0, av_bg);
        ui.painter()
            .circle_stroke(av_center, 11.0, Stroke::new(1.15_f32, av_ring));
        let initial = username
            .chars()
            .find(|ch| ch.is_alphanumeric())
            .or_else(|| username.chars().next())
            .unwrap_or('U')
            .to_uppercase()
            .to_string();
        ui.painter().text(
            av_center,
            egui::Align2::CENTER_CENTER,
            initial,
            FontId::proportional(10.5),
            TEXT_PRIMARY,
        );
    }

    av_center.x + 11.0 + 7.0
}

fn paint_top_viewers_panel(
    ui: &mut egui::Ui,
    panel_w: f32,
    list_h: f32,
    rep: &CompletedLiveReport,
    avatar_textures: &HashMap<String, TextureHandle>,
) {
    ui.allocate_ui_with_layout(
        Vec2::new(panel_w, 20.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            ui.label(
                RichText::new("Top Viewers")
                    .strong()
                    .size(12.0)
                    .color(TEXT_PRIMARY),
            );
            if rep.top_viewers.is_empty() {
                paint_inline_pill(
                    ui,
                    "0 active",
                    Color32::from_rgb(24, 31, 44),
                    BORDER_CONTROL,
                    TEXT_MUTED,
                );
            } else {
                let pill = format!("Top {}", rep.top_viewers.len());
                paint_inline_pill(
                    ui,
                    &pill,
                    Color32::from_rgb(15, 36, 46),
                    Color32::from_rgb(26, 78, 96),
                    Color32::from_rgb(103, 232, 249),
                );
            }
        },
    );
    ui.add_space(4.0);

    let frame = egui::Frame::new()
        .fill(BG_STAGE)
        .stroke(Stroke::new(1.0_f32, BORDER_DOCK))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(7, 5));
    let inner_w = (panel_w - frame.total_margin().sum().x).max(140.0);
    frame.show(ui, |ui| {
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        ui.set_min_height(list_h);
        ui.set_max_height(list_h);
        if rep.top_viewers.is_empty() {
            ui.allocate_ui_with_layout(
                Vec2::new(inner_w, list_h),
                Layout::centered_and_justified(egui::Direction::TopDown),
                |ui| {
                    ui.label(
                        RichText::new("No viewer activity recorded")
                            .color(TEXT_MUTED)
                            .size(11.5),
                    );
                },
            );
        } else {
            let scroll_reserve = if rep.top_viewers.len() > 5 { 10.0 } else { 0.0 };
            egui::ScrollArea::vertical()
                .id_salt("post_live_top_viewers_scroll")
                .max_height(list_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let row_w = (inner_w - scroll_reserve)
                        .min(ui.available_width())
                        .max(120.0);
                    ui.set_min_width(row_w);
                    ui.set_max_width(row_w);
                    ui.spacing_mut().item_spacing.y = RANKED_ROW_GAP;
                    for (idx, viewer) in rep.top_viewers.iter().enumerate() {
                        let avatar_tex = lookup_avatar_texture(avatar_textures, &viewer.avatar_url);
                        paint_top_viewer_row(ui, row_w, idx, viewer, avatar_tex);
                    }
                });
        }
    });
}

fn paint_top_gifters_panel(
    ui: &mut egui::Ui,
    panel_w: f32,
    list_h: f32,
    rep: &CompletedLiveReport,
    avatar_textures: &HashMap<String, TextureHandle>,
) {
    ui.allocate_ui_with_layout(
        Vec2::new(panel_w, 20.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            ui.label(
                RichText::new("Top Gifters")
                    .strong()
                    .size(12.0)
                    .color(TEXT_PRIMARY),
            );
            if rep.top_gifters.is_empty() {
                paint_inline_pill(
                    ui,
                    "0 gifts",
                    Color32::from_rgb(24, 31, 44),
                    BORDER_CONTROL,
                    TEXT_MUTED,
                );
            } else {
                let g_count = rep.top_gifters.len();
                let pill = format!(
                    "{} {} · {} {}",
                    g_count,
                    if g_count == 1 { "gifter" } else { "gifters" },
                    format_compact_count(rep.total_gift_items),
                    if rep.total_gift_items == 1 {
                        "gift"
                    } else {
                        "gifts"
                    }
                );
                paint_inline_pill(
                    ui,
                    &pill,
                    Color32::from_rgb(38, 29, 14),
                    Color32::from_rgb(92, 66, 20),
                    Color32::from_rgb(251, 191, 36),
                );
            }
        },
    );
    ui.add_space(4.0);

    let frame = egui::Frame::new()
        .fill(BG_STAGE)
        .stroke(Stroke::new(1.0_f32, BORDER_DOCK))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(7, 5));
    let inner_w = (panel_w - frame.total_margin().sum().x).max(140.0);
    frame.show(ui, |ui| {
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        ui.set_min_height(list_h);
        ui.set_max_height(list_h);
        if rep.top_gifters.is_empty() {
            ui.allocate_ui_with_layout(
                Vec2::new(inner_w, list_h),
                Layout::centered_and_justified(egui::Direction::TopDown),
                |ui| {
                    ui.label(
                        RichText::new("No gifts this LIVE")
                            .color(TEXT_MUTED)
                            .size(11.5),
                    );
                },
            );
        } else {
            let scroll_reserve = if rep.top_gifters.len() > 5 { 10.0 } else { 0.0 };
            egui::ScrollArea::vertical()
                .id_salt("post_live_top_gifters_scroll")
                .max_height(list_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let row_w = (inner_w - scroll_reserve)
                        .min(ui.available_width())
                        .max(120.0);
                    ui.set_min_width(row_w);
                    ui.set_max_width(row_w);
                    ui.spacing_mut().item_spacing.y = RANKED_ROW_GAP;
                    for (idx, gifter) in rep.top_gifters.iter().enumerate() {
                        let avatar_tex = lookup_avatar_texture(avatar_textures, &gifter.avatar_url);
                        paint_top_gifter_row(ui, row_w, idx, gifter, avatar_tex);
                    }
                });
        }
    });
}

fn paint_top_viewer_row(
    ui: &mut egui::Ui,
    row_w: f32,
    rank_idx: usize,
    viewer: &ViewerSummary,
    avatar_tex: Option<&TextureHandle>,
) {
    let (accent, card_bg, card_border, rank_bg) = rank_visual_palette(rank_idx);
    let breakdown = format_viewer_breakdown(viewer);

    ui.allocate_ui_with_layout(
        Vec2::new(row_w, RANKED_ROW_HEIGHT),
        Layout::top_down(Align::Min),
        |ui| {
            let rect = Rect::from_min_size(ui.cursor().min, Vec2::new(row_w, RANKED_ROW_HEIGHT));
            ui.set_clip_rect(ui.clip_rect().intersect(rect));
            let resp = ui
                .allocate_exact_size(Vec2::new(row_w, RANKED_ROW_HEIGHT), Sense::hover())
                .1;

            let hovered = ui.rect_contains_pointer(rect);
            let fill = if hovered {
                Color32::from_rgb(
                    card_bg.r().saturating_add(5),
                    card_bg.g().saturating_add(6),
                    card_bg.b().saturating_add(8),
                )
            } else {
                card_bg
            };
            ui.painter().rect(
                rect,
                CornerRadius::same(6),
                fill,
                Stroke::new(1.0_f32, card_border),
                StrokeKind::Inside,
            );

            let cy = rect.center().y;
            let text_x0 = paint_rank_and_avatar(
                ui,
                rect,
                rank_idx,
                &viewer.username,
                accent,
                rank_bg,
                avatar_tex,
            );

            // Right-aligned engagement score pill
            let score_txt = format!("{} pts", format_compact_count(viewer.score));
            let score_fg = Color32::from_rgb(103, 232, 249);
            let score_galley =
                ui.painter()
                    .layout_no_wrap(score_txt, FontId::proportional(10.5), score_fg);
            let pill_w = (score_galley.size().x + 14.0).max(46.0);
            let pill_rect = Rect::from_center_size(
                Pos2::new(rect.max.x - 7.0 - pill_w * 0.5, cy),
                Vec2::new(pill_w, 21.0),
            );
            ui.painter().rect(
                pill_rect,
                CornerRadius::same(10),
                Color32::from_rgb(15, 34, 46),
                Stroke::new(1.0_f32, Color32::from_rgb(28, 76, 98)),
                StrokeKind::Inside,
            );
            ui.painter().galley(
                Pos2::new(
                    pill_rect.center().x - score_galley.size().x * 0.5,
                    pill_rect.center().y - score_galley.size().y * 0.5,
                ),
                score_galley,
                score_fg,
            );

            // Clipped username + @handle (line 1) and engagement breakdown (line 2)
            let text_x1 = (pill_rect.min.x - 6.0).max(text_x0 + 20.0);
            let text_clip = Rect::from_min_max(
                Pos2::new(text_x0, rect.min.y + 3.0),
                Pos2::new(text_x1, rect.max.y - 3.0),
            );
            let sub_painter = ui
                .painter()
                .with_clip_rect(ui.clip_rect().intersect(text_clip));
            let name_galley = sub_painter.layout_no_wrap(
                viewer.username.clone(),
                FontId::proportional(11.5),
                TEXT_PRIMARY,
            );
            let name_w = name_galley.size().x;
            sub_painter.galley(
                Pos2::new(text_x0, cy - 6.5 - name_galley.size().y * 0.5),
                name_galley,
                TEXT_PRIMARY,
            );
            if !viewer.display_id.trim().is_empty() {
                sub_painter.text(
                    Pos2::new(text_x0 + name_w + 5.0, cy - 6.0),
                    egui::Align2::LEFT_CENTER,
                    format!("@{}", viewer.display_id),
                    FontId::proportional(10.0),
                    TEXT_MUTED,
                );
            }
            sub_painter.text(
                Pos2::new(text_x0, cy + 7.0),
                egui::Align2::LEFT_CENTER,
                &breakdown,
                FontId::proportional(10.0),
                Color32::from_rgb(148, 163, 184),
            );

            let tip = if viewer.display_id.trim().is_empty() {
                format!("{} — {} pts\n{}", viewer.username, viewer.score, breakdown)
            } else {
                format!(
                    "{} (@{}) — {} pts\n{}",
                    viewer.username, viewer.display_id, viewer.score, breakdown
                )
            };
            resp.on_hover_text(tip);
        },
    );
}

fn paint_top_gifter_row(
    ui: &mut egui::Ui,
    row_w: f32,
    rank_idx: usize,
    gifter: &GifterSummary,
    avatar_tex: Option<&TextureHandle>,
) {
    let (accent, card_bg, card_border, rank_bg) = rank_visual_palette(rank_idx);

    ui.allocate_ui_with_layout(
        Vec2::new(row_w, RANKED_ROW_HEIGHT),
        Layout::top_down(Align::Min),
        |ui| {
            let rect = Rect::from_min_size(ui.cursor().min, Vec2::new(row_w, RANKED_ROW_HEIGHT));
            ui.set_clip_rect(ui.clip_rect().intersect(rect));
            let resp = ui
                .allocate_exact_size(Vec2::new(row_w, RANKED_ROW_HEIGHT), Sense::hover())
                .1;

            let hovered = ui.rect_contains_pointer(rect);
            let fill = if hovered {
                Color32::from_rgb(
                    card_bg.r().saturating_add(5),
                    card_bg.g().saturating_add(6),
                    card_bg.b().saturating_add(8),
                )
            } else {
                card_bg
            };
            ui.painter().rect(
                rect,
                CornerRadius::same(6),
                fill,
                Stroke::new(1.0_f32, card_border),
                StrokeKind::Inside,
            );

            let cy = rect.center().y;
            let text_x0 = paint_rank_and_avatar(
                ui,
                rect,
                rank_idx,
                &gifter.username,
                accent,
                rank_bg,
                avatar_tex,
            );

            // Right-aligned gold diamond + gift count pill
            let diamond_txt = format_compact_count(gifter.diamonds);
            let long_gift_txt = format!(
                "· {} {}",
                format_compact_count(gifter.gift_items),
                if gifter.gift_items == 1 {
                    "gift"
                } else {
                    "gifts"
                }
            );
            let d_galley = ui.painter().layout_no_wrap(
                diamond_txt,
                FontId::proportional(11.0),
                Color32::from_rgb(251, 191, 36),
            );
            let mut g_galley = ui.painter().layout_no_wrap(
                long_gift_txt,
                FontId::proportional(10.0),
                Color32::from_rgb(214, 180, 118),
            );
            let mut pill_w = 20.0 + d_galley.size().x + 4.5 + g_galley.size().x + 8.0;
            if pill_w > 108.0 {
                g_galley = ui.painter().layout_no_wrap(
                    format!("· {}x", format_compact_count(gifter.gift_items)),
                    FontId::proportional(10.0),
                    Color32::from_rgb(214, 180, 118),
                );
                pill_w = 20.0 + d_galley.size().x + 4.5 + g_galley.size().x + 8.0;
            }
            let pill_rect = Rect::from_center_size(
                Pos2::new(rect.max.x - 7.0 - pill_w * 0.5, cy),
                Vec2::new(pill_w, 22.0),
            );
            ui.painter().rect(
                pill_rect,
                CornerRadius::same(11),
                Color32::from_rgb(36, 28, 14),
                Stroke::new(1.0_f32, Color32::from_rgb(92, 66, 20)),
                StrokeKind::Inside,
            );
            paint_gold_diamond(
                ui.painter(),
                Pos2::new(pill_rect.min.x + 10.5, pill_rect.center().y),
                4.2,
            );
            let d_x = pill_rect.min.x + 18.0;
            let g_x = d_x + d_galley.size().x + 4.0;
            ui.painter().galley(
                Pos2::new(d_x, pill_rect.center().y - d_galley.size().y * 0.5),
                d_galley,
                Color32::from_rgb(251, 191, 36),
            );
            ui.painter().galley(
                Pos2::new(g_x, pill_rect.center().y - g_galley.size().y * 0.5),
                g_galley,
                Color32::from_rgb(214, 180, 118),
            );

            // Clipped username + @handle block between avatar and diamond pill
            let text_x1 = (pill_rect.min.x - 6.0).max(text_x0 + 20.0);
            let text_clip = Rect::from_min_max(
                Pos2::new(text_x0, rect.min.y + 3.0),
                Pos2::new(text_x1, rect.max.y - 3.0),
            );
            let sub_painter = ui
                .painter()
                .with_clip_rect(ui.clip_rect().intersect(text_clip));
            if gifter.display_id.trim().is_empty() {
                sub_painter.text(
                    Pos2::new(text_x0, cy),
                    egui::Align2::LEFT_CENTER,
                    &gifter.username,
                    FontId::proportional(11.5),
                    TEXT_PRIMARY,
                );
            } else {
                sub_painter.text(
                    Pos2::new(text_x0, cy - 6.5),
                    egui::Align2::LEFT_CENTER,
                    &gifter.username,
                    FontId::proportional(11.5),
                    TEXT_PRIMARY,
                );
                sub_painter.text(
                    Pos2::new(text_x0, cy + 7.0),
                    egui::Align2::LEFT_CENTER,
                    format!("@{}", gifter.display_id),
                    FontId::proportional(10.0),
                    TEXT_MUTED,
                );
            }

            let tip = if gifter.display_id.trim().is_empty() {
                format!(
                    "{} — {} diamonds ({} {})",
                    gifter.username,
                    gifter.diamonds,
                    gifter.gift_items,
                    if gifter.gift_items == 1 {
                        "gift"
                    } else {
                        "gifts"
                    }
                )
            } else {
                format!(
                    "{} (@{}) — {} diamonds ({} {})",
                    gifter.username,
                    gifter.display_id,
                    gifter.diamonds,
                    gifter.gift_items,
                    if gifter.gift_items == 1 {
                        "gift"
                    } else {
                        "gifts"
                    }
                )
            };
            resp.on_hover_text(tip);
        },
    );
}

fn paint_transcript_chat_row(
    ui: &mut egui::Ui,
    row_idx: usize,
    entry: &ReportChatEntry,
    textures: &HashMap<String, TextureHandle>,
    missing: &mut Vec<(String, Vec<String>)>,
) {
    let base_fill = if row_idx % 2 == 1 {
        Color32::from_rgb(15, 18, 25)
    } else {
        Color32::TRANSPARENT
    };
    let row_frame = egui::Frame::new()
        .fill(base_fill)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(6, 4));
    let row_w = (ui.available_width() - row_frame.total_margin().sum().x).max(120.0);
    row_frame.show(ui, |ui| {
        ui.set_min_width(row_w);
        ui.set_max_width(row_w);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 2.0);
            paint_timestamp_badge(ui, &format_chat_offset(entry.elapsed_secs));
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(20.0), egui::Sense::hover());
            if ui.is_rect_visible(rect) {
                let photo = entry.avatar.as_deref();
                if let Some(tex) = photo.and_then(|(url, _)| lookup_avatar_texture(textures, url)) {
                    egui::Image::new((tex.id(), rect.size()))
                        .corner_radius(CornerRadius::same(10))
                        .paint_at(ui, rect);
                } else {
                    if let Some((url, fallbacks)) = photo
                        && missing.len() < 40
                        && !missing.iter().any(|(other, _)| {
                            crate::obs_model::canonical_avatar_key(other)
                                == crate::obs_model::canonical_avatar_key(url)
                        })
                    {
                        missing.push((url.clone(), fallbacks.clone()));
                    }
                    ui.painter()
                        .circle_filled(rect.center(), 10.0, Color32::from_rgb(43, 58, 78));
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        entry.username.chars().next().unwrap_or('?').to_string(),
                        FontId::proportional(10.0),
                        TEXT_PRIMARY,
                    );
                }
            }
            if entry.is_host {
                paint_host_badge(ui);
            }
            let author_color = if entry.is_host {
                STATE_EMERALD
            } else {
                Color32::from_rgb(125, 211, 252)
            };
            if entry.display_id.is_empty() {
                ui.label(
                    RichText::new(format!("{}:", entry.username))
                        .strong()
                        .size(11.5)
                        .color(author_color),
                );
            } else {
                ui.label(
                    RichText::new(&entry.username)
                        .strong()
                        .size(11.5)
                        .color(author_color),
                );
                ui.label(
                    RichText::new(format!("@{}:", entry.display_id))
                        .size(11.0)
                        .color(TEXT_MUTED),
                );
            }
            ui.label(RichText::new(&entry.text).size(11.5).color(TEXT_PRIMARY));
        });
    });
}

fn paint_timestamp_badge(ui: &mut egui::Ui, ts: &str) {
    let label = format!("[{ts}]");
    let galley = ui
        .painter()
        .layout_no_wrap(label, FontId::monospace(10.5), TEXT_MUTED);
    let w = galley.size().x + 8.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 17.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(3), Color32::from_rgb(20, 25, 35));
    painter.galley(
        Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        TEXT_MUTED,
    );
}

fn paint_host_badge(ui: &mut egui::Ui) {
    let galley =
        ui.painter()
            .layout_no_wrap("HOST".to_string(), FontId::proportional(9.5), STATE_EMERALD);
    let w = galley.size().x + 10.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 16.0), Sense::hover());
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(3),
        Color32::from_rgb(14, 42, 32),
        Stroke::new(1.0_f32, Color32::from_rgb(26, 86, 65)),
        StrokeKind::Inside,
    );
    painter.galley(
        Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        STATE_EMERALD,
    );
}

fn report_action_button(
    ui: &mut egui::Ui,
    label: &str,
    min_width: f32,
    enabled: bool,
) -> egui::Response {
    let fg = if enabled { TEXT_PRIMARY } else { TEXT_MUTED };
    ui.add_enabled_ui(enabled, |ui| {
        ui.add_sized(
            [min_width, 28.0],
            egui::Button::new(RichText::new(label).color(fg).size(12.0))
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_CONTROL))
                .corner_radius(CornerRadius::same(5)),
        )
    })
    .inner
}

fn format_stream_health_sub(rep: &CompletedLiveReport) -> String {
    if rep.telemetry_samples == 0 {
        return format!("{} kbps target · {}", rep.target_bitrate_kbps, rep.encoder);
    }
    let mut sub = if rep.total_drops == 0 {
        "0 drops · Stable".to_string()
    } else {
        format!("{} drops", format_compact_count(rep.total_drops))
    };
    let show_cpu = rep.avg_cpu_pct > 0.05;
    let show_gpu = rep.avg_gpu_pct > 0.05;
    match (show_cpu, show_gpu) {
        (true, true) => {
            let _ = write!(
                sub,
                " · CPU {:.0}% / GPU {:.0}%",
                rep.avg_cpu_pct.max(1.0),
                rep.avg_gpu_pct.max(1.0)
            );
        }
        (true, false) => {
            let _ = write!(sub, " · CPU {:.0}%", rep.avg_cpu_pct.max(1.0));
        }
        (false, true) => {
            let _ = write!(sub, " · GPU {:.0}%", rep.avg_gpu_pct.max(1.0));
        }
        (false, false) => {}
    }
    sub
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn build_showcase_live_report() -> CompletedLiveReport {
    let chat_log = vec![
        ReportChatEntry {
            viewer_key: String::new(),
            avatar: None,
            elapsed_secs: 1842,
            username: "drazen".into(),
            display_id: "drazen7777".into(),
            text: "semangat push glory bang, fanny nya ngeri!".into(),
            is_host: false,
        },
        ReportChatEntry {
            viewer_key: String::new(),
            avatar: None,
            elapsed_secs: 3510,
            username: "ZZYYAARREEEE".into(),
            display_id: "zzyyaarreeee".into(),
            text: "gg win streak lanjut besok bang".into(),
            is_host: false,
        },
    ];
    let mut rep = CompletedLiveReport {
        duration_secs: 3574,
        title: "Push Imo 1000".into(),
        category: "Mobile Legends: Bang Bang".into(),
        width: 1920,
        height: 1080,
        target_fps: 60,
        target_bitrate_kbps: 8000,
        encoder: "H264 NVENC".into(),
        ended_cleanly: true,
        end_note: "Broadcast ended normally".into(),
        peak_viewers: 8,
        unique_viewers: 96,
        total_chat_messages: 164,
        total_likes: 1400,
        total_diamonds: 3,
        total_gift_items: 3,
        new_followers: 1,
        shares: 32,
        telemetry_samples: 595,
        avg_bitrate_kbps: 7940,
        peak_bitrate_kbps: 8240,
        avg_fps: 60.0,
        total_drops: 0,
        avg_delay_ms: 24,
        peak_delay_ms: 42,
        avg_cpu_pct: 0.0,
        peak_cpu_pct: 0.0,
        avg_gpu_pct: 0.0,
        peak_gpu_pct: 0.0,
        auto_adapt_steps: 0,
        top_viewers: vec![
            ViewerSummary {
                username: "drazen".into(),
                display_id: "drazen7777".into(),
                avatar_url: String::new(),
                avatar_fallback_urls: Vec::new(),
                chat_count: 14,
                like_count: 340,
                share_count: 2,
                followed: true,
                score: viewer_engagement_score(14, 340, 2, true),
                first_seen_secs: 120,
                last_seen_secs: 3540,
            },
            ViewerSummary {
                username: "ZZYYAARREEEE".into(),
                display_id: "zzyyaarreeee".into(),
                avatar_url: String::new(),
                avatar_fallback_urls: Vec::new(),
                chat_count: 11,
                like_count: 260,
                share_count: 1,
                followed: false,
                score: viewer_engagement_score(11, 260, 1, false),
                first_seen_secs: 310,
                last_seen_secs: 3510,
            },
            ViewerSummary {
                username: "Panorama".into(),
                display_id: "panorama.zone".into(),
                avatar_url: String::new(),
                avatar_fallback_urls: Vec::new(),
                chat_count: 9,
                like_count: 190,
                share_count: 1,
                followed: false,
                score: viewer_engagement_score(9, 190, 1, false),
                first_seen_secs: 45,
                last_seen_secs: 3200,
            },
            ViewerSummary {
                username: "RakaGaming".into(),
                display_id: "raka.mlbb".into(),
                avatar_url: String::new(),
                avatar_fallback_urls: Vec::new(),
                chat_count: 7,
                like_count: 145,
                share_count: 0,
                followed: false,
                score: viewer_engagement_score(7, 145, 0, false),
                first_seen_secs: 640,
                last_seen_secs: 2980,
            },
            ViewerSummary {
                username: "Nadia_K".into(),
                display_id: "nadiak09".into(),
                avatar_url: String::new(),
                avatar_fallback_urls: Vec::new(),
                chat_count: 5,
                like_count: 110,
                share_count: 1,
                followed: false,
                score: viewer_engagement_score(5, 110, 1, false),
                first_seen_secs: 900,
                last_seen_secs: 2740,
            },
            ViewerSummary {
                username: "BimaPro".into(),
                display_id: "bimaplayz".into(),
                avatar_url: String::new(),
                avatar_fallback_urls: Vec::new(),
                chat_count: 4,
                like_count: 85,
                share_count: 0,
                followed: false,
                score: viewer_engagement_score(4, 85, 0, false),
                first_seen_secs: 1120,
                last_seen_secs: 2510,
            },
        ],
        top_gifters: vec![
            GifterSummary {
                username: "drazen".into(),
                display_id: "drazen7777".into(),
                avatar_url: String::new(),
                avatar_fallback_urls: Vec::new(),
                diamonds: 2,
                gift_items: 2,
            },
            GifterSummary {
                username: "ZZYYAARREEEE".into(),
                display_id: "zzyyaarreeee".into(),
                avatar_url: String::new(),
                avatar_fallback_urls: Vec::new(),
                diamonds: 1,
                gift_items: 1,
            },
        ],
        chat_log,
        summary_text: String::new(),
        chat_text: String::new(),
        saved_file_name: Some("live_report_1765980000.md".into()),
    };
    rep.summary_text = build_summary_markdown(&rep);
    rep.chat_text = build_chat_transcript_text(&rep.chat_log);
    rep
}

fn build_chat_transcript_text(entries: &[ReportChatEntry]) -> String {
    let mut out = String::new();
    for entry in entries {
        let who = if entry.is_host {
            format!("{} [HOST]", entry.username)
        } else if entry.display_id.is_empty() {
            entry.username.clone()
        } else {
            format!("{} (@{})", entry.username, entry.display_id)
        };
        let _ = writeln!(
            out,
            "[{}] {}: {}",
            format_chat_offset(entry.elapsed_secs),
            who,
            entry.text
        );
    }
    out
}

fn build_summary_markdown(rep: &CompletedLiveReport) -> String {
    let mut s = String::new();
    let status = if rep.ended_cleanly {
        "Completed"
    } else {
        "Interrupted"
    };
    let _ = writeln!(
        s,
        "TikTok Rust Lite v{} — LIVE Summary",
        env!("CARGO_PKG_VERSION")
    );
    if rep.category.is_empty() {
        let _ = writeln!(s, "Title: {}", rep.title);
    } else {
        let _ = writeln!(s, "Title: {} ({})", rep.title, rep.category);
    }
    let _ = writeln!(
        s,
        "Status: {} | Duration: {}",
        status,
        format_duration_hms(rep.duration_secs)
    );
    let _ = writeln!(
        s,
        "Output: {}x{} @ {} FPS ({} kbps target) | Encoder: {}",
        rep.width, rep.height, rep.target_fps, rep.target_bitrate_kbps, rep.encoder
    );
    let _ = writeln!(
        s,
        "Viewers: {} peak / {} unique | Chat: {} messages",
        rep.peak_viewers, rep.unique_viewers, rep.total_chat_messages
    );
    let _ = writeln!(
        s,
        "Engagement: {} likes | {} diamonds ({} gifts) | +{} followers | {} shares",
        rep.total_likes, rep.total_diamonds, rep.total_gift_items, rep.new_followers, rep.shares
    );
    if rep.telemetry_samples > 0 {
        let mut perf_line = format!(
            "Performance: {:.1} avg FPS | {} avg kbps ({} peak) | {} dropped frames | {} ms avg delay ({} ms peak)",
            rep.avg_fps,
            rep.avg_bitrate_kbps,
            rep.peak_bitrate_kbps,
            rep.total_drops,
            rep.avg_delay_ms,
            rep.peak_delay_ms,
        );
        if rep.avg_cpu_pct > 0.05 {
            let _ = write!(
                perf_line,
                " | CPU {:.0}% ({:.0}% peak)",
                rep.avg_cpu_pct.max(1.0),
                rep.peak_cpu_pct.max(rep.avg_cpu_pct).max(1.0)
            );
        }
        if rep.avg_gpu_pct > 0.05 {
            let _ = write!(
                perf_line,
                " | GPU {:.0}% ({:.0}% peak)",
                rep.avg_gpu_pct.max(1.0),
                rep.peak_gpu_pct.max(rep.avg_gpu_pct).max(1.0)
            );
        }
        let _ = writeln!(s, "{perf_line}");
        if rep.auto_adapt_steps > 0 {
            let _ = writeln!(s, "Auto-Adapt adjustments: {}", rep.auto_adapt_steps);
        }
    }
    if !rep.top_viewers.is_empty() {
        let _ = writeln!(s, "Top Viewers:");
        for (i, viewer) in rep.top_viewers.iter().enumerate() {
            let who = if viewer.display_id.is_empty() {
                viewer.username.clone()
            } else {
                format!("{} (@{})", viewer.username, viewer.display_id)
            };
            let _ = writeln!(
                s,
                "  {}. {} — {} pts ({})",
                i + 1,
                who,
                viewer.score,
                format_viewer_breakdown(viewer)
            );
        }
    }
    if !rep.top_gifters.is_empty() {
        let _ = writeln!(s, "Top Gifters:");
        for (i, gifter) in rep.top_gifters.iter().enumerate() {
            let who = if gifter.display_id.is_empty() {
                gifter.username.clone()
            } else {
                format!("{} (@{})", gifter.username, gifter.display_id)
            };
            let _ = writeln!(
                s,
                "  {}. {} — {} diamonds ({} {})",
                i + 1,
                who,
                gifter.diamonds,
                gifter.gift_items,
                if gifter.gift_items == 1 {
                    "gift"
                } else {
                    "gifts"
                }
            );
        }
    }
    s
}

fn build_full_report_markdown(rep: &CompletedLiveReport) -> String {
    let mut md = String::new();
    let _ = writeln!(md, "# LIVE Summary — {}\n", rep.title);
    md.push_str("```\n");
    md.push_str(&rep.summary_text);
    md.push_str("```\n\n");
    let _ = writeln!(
        md,
        "## Chat Transcript ({} saved / {} total)\n",
        rep.chat_log.len(),
        rep.total_chat_messages
    );
    if rep.chat_log.is_empty() {
        md.push_str("_No chat messages recorded during this broadcast._\n");
    } else {
        md.push_str(&rep.chat_text);
    }
    md
}

fn write_and_prune_report_file(
    reports_dir: &Path,
    ended_unix_secs: i64,
    markdown: &str,
) -> std::io::Result<String> {
    std::fs::create_dir_all(reports_dir)?;
    let mut seq = 0u32;
    let (file_name, final_path) = loop {
        let name = if seq == 0 {
            format!("live_report_{ended_unix_secs}.md")
        } else {
            format!("live_report_{ended_unix_secs}_{seq}.md")
        };
        let candidate = reports_dir.join(&name);
        if !candidate.exists() {
            break (name, candidate);
        }
        seq += 1;
    };

    let tmp = reports_dir.join(format!(
        ".live_report_{ended_unix_secs}_{}.tmp",
        std::process::id()
    ));
    std::fs::write(&tmp, markdown.as_bytes())?;
    if let Err(err) = std::fs::rename(&tmp, &final_path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }

    if let Ok(entries) = std::fs::read_dir(reports_dir) {
        let mut managed: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("live_report_") && n.ends_with(".md"))
            })
            .collect();
        if managed.len() > MAX_SAVED_REPORT_FILES {
            managed.sort();
            let remove_count = managed.len() - MAX_SAVED_REPORT_FILES;
            for old in managed.into_iter().take(remove_count) {
                let _ = std::fs::remove_file(old);
            }
        }
    }

    Ok(file_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_report_preserves_all_chat_despite_join_and_like_flood_and_deduplicates_gift_combos() {
        let tmp = std::env::temp_dir().join(format!(
            "ttl_live_report_test_{}_{}",
            std::process::id(),
            now_unix_ms()
        ));
        let _ = std::fs::create_dir_all(&tmp);

        let mut tracker = LiveReportTracker::new();
        let mut feed = LiveFeedState::default();
        tracker.begin_session(LiveSessionInput {
            room_id: "room_1".into(),
            title: "Minecraft Hardcore".into(),
            category: "Minecraft".into(),
            width: 1920,
            height: 1080,
            fps: 60,
            bitrate_kbps: 6000,
        });
        tracker.record_encoder("H264 NVENC");

        // Early chat message before a 600-event Join/Like flood
        let early_batch = json!({
            "viewerCount": 42,
            "totalLikes": 10,
            "events": [
                {
                    "kind": "chat",
                    "msgId": "1",
                    "userId": "u_early",
                    "username": "Panorama",
                    "displayId": "panorama.zone",
                    "text": "awal stream hadir bang"
                }
            ]
        });
        feed.ingest_im_events(&early_batch, "host_uid");
        tracker.record_im_events(&early_batch, "host_uid");
        tracker.record_host_chat("Hayzeed", "halo selamat datang!", "");

        // Flood 600 joins & likes (exceeds MAX_LIVE_FEED_ITEMS = 300 in UI feed!)
        for i in 0..600 {
            let flood = json!({
                "viewerCount": 85,
                "totalLikes": 10 + i,
                "events": [
                    {
                        "kind": if i % 2 == 0 { "join" } else { "like" },
                        "msgId": format!("f_{i}"),
                        "userId": format!("u_{i}"),
                        "username": format!("Viewer{i}"),
                        "displayId": format!("viewer_{i}")
                    }
                ]
            });
            feed.ingest_im_events(&flood, "host_uid");
            tracker.record_im_events(&flood, "host_uid");
        }

        // Multi-step gift combo streak (1 -> 3 -> 5 Roses = 5 diamonds total, NOT 1+3+5=9!)
        for (cnt, end) in [(1, false), (3, false), (5, true)] {
            let gift_ev = json!({
                "events": [{
                    "kind": "gift",
                    "msgId": format!("g_{cnt}"),
                    "userId": "u_supporter",
                    "username": "TIPS ANIMASI",
                    "displayId": "tipsanimasi3",
                    "giftId": "5655",
                    "giftName": "Rose",
                    "groupId": "grp_1",
                    "count": cnt,
                    "diamonds": cnt,
                    "isCombo": true,
                    "repeatEnd": end
                }]
            });
            feed.ingest_im_events(&gift_ev, "host_uid");
            tracker.record_im_events(&gift_ev, "host_uid");
        }

        // Late chat + follow + share
        let late_batch = json!({
            "viewerCount": 60,
            "totalLikes": 1250,
            "events": [
                {
                    "kind": "follow",
                    "msgId": "fol_1",
                    "userId": "u_fol",
                    "username": "NewFan",
                    "displayId": "newfan1"
                },
                {
                    "kind": "share",
                    "msgId": "sh_1",
                    "userId": "u_early",
                    "username": "Panorama",
                    "displayId": "panorama.zone"
                },
                {
                    "kind": "chat",
                    "msgId": "999",
                    "userId": "u_late",
                    "username": "drazen",
                    "displayId": "drazen7777",
                    "text": "akhir stream mantap"
                }
            ]
        });
        feed.ingest_im_events(&late_batch, "host_uid");
        tracker.record_im_events(&late_batch, "host_uid");

        tracker.record_telemetry(LiveTelemetrySample {
            send_bitrate_kbps: 5900.0,
            enc_fps: 60.0,
            total_drops: 2,
            delay_ms: 35,
            cpu_percent: 18.0,
            gpu_percent: 26.0,
            adapted: false,
        });
        tracker.record_telemetry(LiveTelemetrySample {
            send_bitrate_kbps: 6100.0,
            enc_fps: 59.0,
            total_drops: 4,
            delay_ms: 45,
            cpu_percent: 22.0,
            gpu_percent: 30.0,
            adapted: true,
        });

        tracker.finish_session(&feed, None, &tmp, true);
        assert!(tracker.open);
        let rep = tracker.last_report.as_ref().expect("completed report");

        // UI feed evicted early chat after 600 joins/likes, but LiveReportTracker kept 100% of chats!
        assert_eq!(rep.total_chat_messages, 3);
        assert_eq!(rep.chat_log.len(), 3);
        assert_eq!(rep.chat_log[0].text, "awal stream hadir bang");
        assert!(rep.chat_log[1].is_host);
        assert_eq!(rep.chat_log[1].text, "halo selamat datang!");
        assert_eq!(rep.chat_log[2].text, "akhir stream mantap");

        assert_eq!(rep.peak_viewers, 85);
        assert!(rep.unique_viewers >= 603);
        assert_eq!(rep.total_likes, 1250);
        assert_eq!(rep.total_diamonds, 5);
        assert_eq!(rep.total_gift_items, 5);
        assert_eq!(rep.new_followers, 1);
        assert_eq!(rep.shares, 1);
        assert_eq!(rep.top_gifters.len(), 1);
        assert_eq!(rep.top_gifters[0].diamonds, 5);
        assert_eq!(rep.top_gifters[0].gift_items, 5);
        assert_eq!(rep.top_viewers.len(), MAX_TOP_RANKED_ROWS);
        assert_eq!(rep.top_viewers[0].username, "Panorama");
        assert_eq!(rep.top_viewers[0].chat_count, 1);
        assert_eq!(rep.top_viewers[0].share_count, 1);
        assert_eq!(rep.top_viewers[0].score, 15);
        assert_eq!(rep.top_viewers[1].username, "NewFan");
        assert!(rep.top_viewers[1].followed);
        assert_eq!(rep.top_viewers[1].score, 10);
        assert_eq!(rep.top_viewers[2].username, "drazen");
        assert_eq!(rep.top_viewers[2].score, 5);
        assert!(rep.summary_text.contains("Top Viewers:"));
        assert!(rep.summary_text.contains("Top Gifters:"));
        assert!(!rep.summary_text.contains("Top Supporters:"));
        assert_eq!(rep.avg_bitrate_kbps, 6000);
        assert_eq!(rep.total_drops, 4);
        assert_eq!(rep.encoder, "H264 NVENC");
        let saved_name = rep
            .saved_file_name
            .as_ref()
            .expect("saved markdown report file");
        let saved_md = std::fs::read_to_string(stream_reports_dir(&tmp).join(saved_name)).unwrap();
        assert!(saved_md.contains("Top Viewers:"));
        assert!(saved_md.contains("Top Gifters:"));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn saved_report_rotation_writes_markdown_and_keeps_at_most_twenty_files() {
        let dir = std::env::temp_dir().join(format!(
            "ttl_report_prune_{}_{}",
            std::process::id(),
            now_unix_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("keep_note.txt"), b"keep").unwrap();

        for i in 0..24 {
            let name = write_and_prune_report_file(&dir, 1_797_400_000 + i, "# Summary\n").unwrap();
            assert!(name.starts_with("live_report_"));
        }

        let md_count = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| {
                e.file_name()
                    .to_str()
                    .is_some_and(|n| n.starts_with("live_report_") && n.ends_with(".md"))
            })
            .count();
        assert_eq!(md_count, MAX_SAVED_REPORT_FILES);
        assert!(dir.join("keep_note.txt").is_file());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn top_viewers_and_gifters_rank_with_tie_breaks_host_exclusion_and_4096_cap() {
        // Pure scoring + breakdown checks
        assert_eq!(viewer_engagement_score(12, 340, 1, true), 380);
        assert_eq!(viewer_engagement_score(0, 500, 0, false), 300);
        assert_eq!(viewer_engagement_score(0, 0, 0, false), 0);

        let sample_viewer = ViewerSummary {
            username: "drazen".into(),
            display_id: "drazen7777".into(),
            avatar_url: String::new(),
            avatar_fallback_urls: Vec::new(),
            chat_count: 12,
            like_count: 340,
            share_count: 1,
            followed: true,
            score: 380,
            first_seen_secs: 0,
            last_seen_secs: 100,
        };
        assert_eq!(
            format_viewer_breakdown(&sample_viewer),
            "12 chats · 340 likes · shared · followed"
        );

        // Tie-break ordering: score desc -> like_count desc -> last_seen_secs desc -> username asc
        let mut records: HashMap<String, ViewerRecord> = HashMap::new();
        records.insert(
            "u_like_hi".into(),
            ViewerRecord {
                username: "Zed".into(),
                like_count: 450,
                last_seen_secs: 10,
                ..Default::default()
            },
        );
        records.insert(
            "u_like_lo_recent".into(),
            ViewerRecord {
                username: "Beta".into(),
                like_count: 300,
                last_seen_secs: 50,
                ..Default::default()
            },
        );
        records.insert(
            "u_like_lo_old_a".into(),
            ViewerRecord {
                username: "Alpha".into(),
                like_count: 300,
                last_seen_secs: 20,
                ..Default::default()
            },
        );
        records.insert(
            "u_like_lo_old_c".into(),
            ViewerRecord {
                username: "Charlie".into(),
                like_count: 300,
                last_seen_secs: 20,
                ..Default::default()
            },
        );
        records.insert(
            "u_join_only".into(),
            ViewerRecord {
                username: "Lurker".into(),
                last_seen_secs: 99,
                ..Default::default()
            },
        );
        let ranked = rank_top_viewers(&records, MAX_TOP_RANKED_ROWS);
        let names: Vec<&str> = ranked.iter().map(|v| v.username.as_str()).collect();
        assert_eq!(names, vec!["Zed", "Beta", "Alpha", "Charlie"]);

        // Gifter ranking: diamonds desc -> gift_items desc -> username asc, capped at 10
        let mut gifter_records: HashMap<String, ViewerRecord> = HashMap::new();
        for i in 0..12u64 {
            gifter_records.insert(
                format!("g_{i}"),
                ViewerRecord {
                    username: format!("Gifter{i:02}"),
                    diamonds: 100 + i,
                    gift_items: 1,
                    ..Default::default()
                },
            );
        }
        gifter_records.insert(
            "g_tie_more_items".into(),
            ViewerRecord {
                username: "Zeta".into(),
                diamonds: 500,
                gift_items: 5,
                ..Default::default()
            },
        );
        gifter_records.insert(
            "g_tie_less_items".into(),
            ViewerRecord {
                username: "Aardvark".into(),
                diamonds: 500,
                gift_items: 2,
                ..Default::default()
            },
        );
        gifter_records.insert(
            "g_tie_alpha".into(),
            ViewerRecord {
                username: "Aaron".into(),
                diamonds: 500,
                gift_items: 5,
                ..Default::default()
            },
        );
        let top_g = rank_top_gifters(&gifter_records, MAX_TOP_RANKED_ROWS);
        assert_eq!(top_g.len(), 10);
        assert_eq!(top_g[0].username, "Aaron");
        assert_eq!(top_g[1].username, "Zeta");
        assert_eq!(top_g[2].username, "Aardvark");

        // Cap at 4096 + existing viewer continues updating + host excluded + avatarUrls stored
        let tmp = std::env::temp_dir().join(format!(
            "ttl_live_report_cap_{}_{}",
            std::process::id(),
            now_unix_ms()
        ));
        let _ = std::fs::create_dir_all(&tmp);
        let mut tracker = LiveReportTracker::new();
        let feed = LiveFeedState::default();
        tracker.begin_session(LiveSessionInput {
            room_id: "cap_room".into(),
            title: "Cap Test".into(),
            category: "Gaming".into(),
            width: 1920,
            height: 1080,
            fps: 60,
            bitrate_kbps: 6000,
        });

        // Host events must NEVER enter viewer map or rankings
        tracker.record_im_events(
            &json!({
                "events": [
                    {"kind": "chat", "userId": "host_1", "username": "HostUser", "displayId": "host", "text": "hi"},
                    {"kind": "like", "userId": "host_1", "username": "HostUser", "displayId": "host", "count": 999},
                    {"kind": "share", "userId": "host_1", "username": "HostUser", "displayId": "host"},
                    {"kind": "follow", "userId": "host_1", "username": "HostUser", "displayId": "host"},
                    {"kind": "gift", "userId": "host_1", "username": "HostUser", "displayId": "host", "giftId": "1", "count": 10, "diamonds": 9999}
                ]
            }),
            "host_1",
        );

        // Fill exact 4096 viewer slots
        let mut fill_events = Vec::with_capacity(MAX_VIEWER_RECORDS);
        for i in 0..MAX_VIEWER_RECORDS {
            fill_events.push(json!({
                "kind": "join",
                "userId": format!("v_{i}"),
                "username": format!("Viewer{i}"),
                "displayId": format!("viewer_{i}"),
                "avatarUrl": format!("https://p16-sign-sg.tiktokcdn.com/avt/{i}.webp?x-expires=1"),
                "avatarUrls": [
                    format!("https://p16-sign-sg.tiktokcdn.com/avt/{i}.webp?x-expires=1"),
                    format!("https://p19-sign-sg.tiktokcdn.com/avt/{i}.webp?x-expires=1")
                ]
            }));
        }
        tracker.record_im_events(&json!({ "events": fill_events }), "host_1");
        assert_eq!(
            tracker.active.as_ref().unwrap().viewers.len(),
            MAX_VIEWER_RECORDS
        );

        // New viewer #4097 beyond cap is ignored for per-viewer map, while existing viewer v_0 keeps updating!
        tracker.record_im_events(
            &json!({
                "events": [
                    {
                        "kind": "chat",
                        "userId": "v_overflow",
                        "username": "OverflowViewer",
                        "displayId": "overflow",
                        "text": "should not enter viewer map"
                    },
                    {
                        "kind": "like",
                        "userId": "v_overflow",
                        "username": "OverflowViewer",
                        "displayId": "overflow",
                        "count": 500
                    },
                    {
                        "kind": "chat",
                        "userId": "v_0",
                        "username": "Viewer0",
                        "displayId": "viewer_0",
                        "text": "existing viewer updates"
                    },
                    {
                        "kind": "like",
                        "userId": "v_0",
                        "username": "Viewer0",
                        "displayId": "viewer_0",
                        "count": 25
                    },
                    {
                        "kind": "share",
                        "userId": "v_0",
                        "username": "Viewer0",
                        "displayId": "viewer_0"
                    },
                    {
                        "kind": "follow",
                        "userId": "v_0",
                        "username": "Viewer0",
                        "displayId": "viewer_0"
                    }
                ]
            }),
            "host_1",
        );
        assert_eq!(
            tracker.active.as_ref().unwrap().viewers.len(),
            MAX_VIEWER_RECORDS
        );

        tracker.finish_session(&feed, None, &tmp, false);
        let rep = tracker.last_report.as_ref().unwrap();
        assert_eq!(rep.top_viewers.len(), 1);
        assert_eq!(rep.top_viewers[0].username, "Viewer0");
        assert_eq!(rep.top_viewers[0].chat_count, 1);
        assert_eq!(rep.top_viewers[0].like_count, 25);
        assert_eq!(rep.top_viewers[0].share_count, 1);
        assert!(rep.top_viewers[0].followed);
        assert_eq!(rep.top_viewers[0].score, 50);
        assert_eq!(
            rep.top_viewers[0].avatar_url,
            "https://p16-sign-sg.tiktokcdn.com/avt/0.webp?x-expires=1"
        );
        assert_eq!(
            rep.top_viewers[0].avatar_fallback_urls,
            vec!["https://p19-sign-sg.tiktokcdn.com/avt/0.webp?x-expires=1".to_string()]
        );
        assert!(rep.top_gifters.is_empty());
        assert!(!rep.top_viewers.iter().any(|v| v.username == "HostUser"));
        assert!(
            !rep.top_viewers
                .iter()
                .any(|v| v.username == "OverflowViewer")
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn live_report_modal_renders_empty_and_completed_states_in_headless_egui() {
        let tmp = std::env::temp_dir().join(format!(
            "ttl_live_report_ui_{}_{}",
            std::process::id(),
            now_unix_ms()
        ));
        let _ = std::fs::create_dir_all(&tmp);

        let ctx = egui::Context::default();
        configure_studio_theme(&ctx);
        let mut tracker = LiveReportTracker::new();
        tracker.open = true;
        let mut textures: HashMap<String, TextureHandle> = HashMap::new();

        // Pass 1: empty state before any broadcast
        ctx.begin_pass(egui::RawInput::default());
        let missing_empty = tracker.show(&ctx, &tmp, &textures);
        let _ = ctx.end_pass();
        assert!(tracker.open);
        assert!(missing_empty.is_empty());

        // Pass 2: completed broadcast with cached canonical avatar texture + uncached avatar fetch request
        let mut feed = LiveFeedState::default();
        tracker.begin_session(LiveSessionInput {
            room_id: "r1".into(),
            title: "Test Stream".into(),
            category: "Minecraft".into(),
            width: 1920,
            height: 1080,
            fps: 60,
            bitrate_kbps: 6000,
        });
        let cached_url_v1 = "https://p16-sign-sg.tiktokcdn.com/avt/alice.webp?x-expires=111";
        let cached_url_v2 = "https://p16-sign-sg.tiktokcdn.com/avt/alice.webp?x-expires=222";
        let uncached_url = "https://p16-sign-sg.tiktokcdn.com/avt/bob.webp?x-expires=333";
        let uncached_fb = "https://p19-sign-sg.tiktokcdn.com/avt/bob.webp?x-expires=333";
        let batch = json!({
            "viewerCount": 19,
            "totalLikes": 420,
            "events": [
                {
                    "kind": "chat",
                    "msgId": "1",
                    "userId": "u1",
                    "username": "Alice",
                    "displayId": "alice1",
                    "avatarUrl": cached_url_v2,
                    "text": "keren bang"
                },
                {
                    "kind": "gift",
                    "msgId": "2",
                    "userId": "u2",
                    "username": "Bob",
                    "displayId": "bob2",
                    "avatarUrl": uncached_url,
                    "avatarUrls": [uncached_url, uncached_fb],
                    "giftId": "1",
                    "giftName": "Rose",
                    "count": 3,
                    "diamonds": 3
                }
            ]
        });
        feed.ingest_im_events(&batch, "");
        tracker.record_im_events(&batch, "");
        tracker.record_im_events(&json!({"events":[
            {"kind":"chat","userId":"u1","username":"Viewer","text":"again"},
            {"kind":"like","userId":"u1","username":"alice1","displayId":"@alice1","count":1},
            {"kind":"chat","userId":"u3","username":"Alice","text":"same nickname"},
            {"kind":"like","userId":"u3","username":"Alice","displayId":"@another","avatarUrl":uncached_url,"avatarUrls":[uncached_fb],"count":1}
        ]}), "");
        tracker.record_telemetry(LiveTelemetrySample {
            send_bitrate_kbps: 5800.0,
            enc_fps: 60.0,
            total_drops: 0,
            delay_ms: 28,
            cpu_percent: 14.0,
            gpu_percent: 21.0,
            adapted: false,
        });
        tracker.finish_session(&feed, None, &tmp, true);

        let report = tracker.last_report.as_ref().unwrap();
        let chat = &report.chat_log;
        assert_eq!(chat[1].username, "Alice");
        assert_eq!(chat[1].display_id, "alice1");
        assert_eq!(chat[1].avatar.as_ref().unwrap().0, cached_url_v2);
        assert!(Arc::ptr_eq(
            chat[0].avatar.as_ref().unwrap(),
            chat[1].avatar.as_ref().unwrap()
        ));
        assert_eq!(chat[2].display_id, "another");
        assert_eq!(chat[2].avatar.as_ref().unwrap().0, uncached_url);
        assert!(
            tracker
                .ranked_avatar_keys()
                .any(|key| key == crate::obs_model::canonical_avatar_key(cached_url_v1))
        );
        assert!(!report.chat_text.contains("https://"));
        let tex = ctx.load_texture(
            "alice_avatar",
            ColorImage::new([4, 4], Color32::from_rgb(0, 242, 234)),
            TextureOptions::LINEAR,
        );
        textures.insert(
            crate::obs_model::canonical_avatar_key(cached_url_v1).to_string(),
            tex,
        );

        ctx.begin_pass(egui::RawInput::default());
        let missing = tracker.show(&ctx, &tmp, &textures);
        let _ = ctx.end_pass();
        assert!(tracker.open);
        // Alice hit canonical texture cache, Bob is queued for fetch with fallback URL
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].0, uncached_url);
        assert_eq!(missing[0].1, vec![uncached_fb.to_string()]);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn live_summary_modal_renders_vertical_kpi_grid_and_full_width_transcript_without_overflow() {
        let tmp = std::env::temp_dir().join(format!(
            "ttl_live_summary_layout_{}_{}",
            std::process::id(),
            now_unix_ms()
        ));
        let _ = std::fs::create_dir_all(&tmp);

        let ctx = egui::Context::default();
        configure_studio_theme(&ctx);
        let textures: HashMap<String, TextureHandle> = HashMap::new();

        let mut tracker = LiveReportTracker::new();
        let rep = build_showcase_live_report();
        assert_eq!(rep.title, "Push Imo 1000");
        assert_eq!(rep.category, "Mobile Legends: Bang Bang");
        assert_eq!(rep.duration_secs, 3574);
        assert_eq!(rep.peak_viewers, 8);
        assert_eq!(rep.unique_viewers, 96);
        assert_eq!(rep.total_chat_messages, 164);
        assert_eq!(rep.total_likes, 1400);
        assert_eq!(rep.total_diamonds, 3);
        assert_eq!(rep.total_gift_items, 3);
        assert_eq!(rep.new_followers, 1);
        assert_eq!(rep.shares, 32);
        assert_eq!(rep.top_viewers.len(), 6);
        assert_eq!(rep.top_gifters.len(), 2);
        assert_eq!(rep.chat_log.len(), 2);
        assert!(rep.summary_text.contains("Top Viewers:"));
        assert!(rep.summary_text.contains("Top Gifters:"));

        // Zero CPU/GPU telemetry counters must NEVER display misleading "CPU 0% / GPU 0%"
        let health_zero = format_stream_health_sub(&rep);
        assert_eq!(health_zero, "0 drops · Stable");
        assert!(!health_zero.contains("CPU 0%"));
        assert!(!health_zero.contains("GPU 0%"));

        // Non-zero CPU/GPU counters append cleanly
        let mut rep_with_perf = rep.clone();
        rep_with_perf.avg_cpu_pct = 14.2;
        rep_with_perf.avg_gpu_pct = 21.8;
        assert_eq!(
            format_stream_health_sub(&rep_with_perf),
            "0 drops · Stable · CPU 14% / GPU 22%"
        );

        tracker.last_report = Some(rep);
        tracker.open = true;

        let raw_input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1220.0, 760.0))),
            ..Default::default()
        };

        for _ in 0..2 {
            ctx.begin_pass(raw_input.clone());
            let _ = tracker.show(&ctx, &tmp, &textures);
            let _ = ctx.end_pass();
        }
        assert!(tracker.open);

        let modal_layer = egui::LayerId::new(egui::Order::Middle, Id::new("post_live_summary"));
        let raw_modal_rect = ctx
            .memory(|m| m.area_rect(modal_layer.id))
            .expect("rendered LIVE Summary window rect");
        let modal_rect = ctx
            .layer_transform_to_global(modal_layer)
            .unwrap_or_default()
            * raw_modal_rect;
        assert!(
            modal_rect.width() >= 740.0 && modal_rect.width() <= 800.0,
            "modal width overflowed expected 748px bound: {}",
            modal_rect.width()
        );
        assert!(
            modal_rect.min.y >= 0.0 && modal_rect.max.y <= 760.0,
            "modal should fit inside 1220x760 viewport: {modal_rect:?}"
        );

        let rects = ctx
            .data(|d| d.get_temp::<SummaryLayoutRects>(Id::new("post_live_summary_debug_rects")))
            .expect("recorded layout section rects");
        let expected_inner_w = LIVE_SUMMARY_MODAL_WIDTH - 32.0;
        assert!(
            (rects.hero.width() - expected_inner_w).abs() <= 1.0,
            "hero width {} != expected {}",
            rects.hero.width(),
            expected_inner_w
        );
        assert!(
            (rects.kpi_row.width() - expected_inner_w).abs() <= 1.0,
            "KPI grid row width {} != expected {}",
            rects.kpi_row.width(),
            expected_inner_w
        );
        assert!(
            (rects.transcript.width() - expected_inner_w).abs() <= 1.0,
            "transcript width {} != expected {}",
            rects.transcript.width(),
            expected_inner_w
        );
        assert!(
            (rects.hero.max.x - rects.transcript.max.x).abs() <= 1.0,
            "transcript right edge ({}) must align flush with hero right edge ({})",
            rects.transcript.max.x,
            rects.hero.max.x
        );

        // Both ranked panels sit side-by-side within exact full_w (716 px) without overlap or overflow
        assert!(
            (rects.viewers_panel.min.x - rects.hero.min.x).abs() <= 1.0,
            "Top Viewers left edge ({}) must align with hero left edge ({})",
            rects.viewers_panel.min.x,
            rects.hero.min.x
        );
        assert!(
            rects.gifters_panel.min.x >= rects.viewers_panel.max.x + 8.0,
            "Top Viewers ({}) and Top Gifters ({}) must be separated cleanly",
            rects.viewers_panel.max.x,
            rects.gifters_panel.min.x
        );
        assert!(
            (rects.gifters_panel.max.x - rects.hero.max.x).abs() <= 1.0,
            "Top Gifters right edge ({}) must align flush with hero right edge ({})",
            rects.gifters_panel.max.x,
            rects.hero.max.x
        );
        assert!(
            (rects.viewers_panel.width() - rects.gifters_panel.width()).abs() <= 1.0,
            "Top Viewers ({}) and Top Gifters ({}) widths must match",
            rects.viewers_panel.width(),
            rects.gifters_panel.width()
        );
        assert!(
            (rects.viewers_panel.height() - rects.gifters_panel.height()).abs() <= 1.0,
            "Top Viewers ({}) and Top Gifters ({}) heights must stay synchronized",
            rects.viewers_panel.height(),
            rects.gifters_panel.height()
        );

        // Empty-panels state also renders cleanly without overflow
        let mut empty_panels_rep = build_showcase_live_report();
        empty_panels_rep.top_viewers.clear();
        empty_panels_rep.top_gifters.clear();
        tracker.last_report = Some(empty_panels_rep);
        tracker.modal_y_offset = None;
        for _ in 0..2 {
            ctx.begin_pass(raw_input.clone());
            let _ = tracker.show(&ctx, &tmp, &textures);
            let _ = ctx.end_pass();
        }
        let empty_rects = ctx
            .data(|d| d.get_temp::<SummaryLayoutRects>(Id::new("post_live_summary_debug_rects")))
            .expect("recorded layout rects for empty panels");
        assert!(
            (empty_rects.gifters_panel.max.x - empty_rects.hero.max.x).abs() <= 1.0,
            "empty Top Gifters panel must still align flush with hero right edge"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
