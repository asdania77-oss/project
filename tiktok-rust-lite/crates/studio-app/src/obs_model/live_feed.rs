use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

pub const MAX_LIVE_FEED_ITEMS: usize = 300;
pub const MAX_LIKED_USER_CACHE: usize = 300;
pub const MAX_KNOWN_USER_AVATARS: usize = 512;
pub const MAX_AVATAR_TEXTURES: usize = 128;
pub const MAX_AVATAR_FAILED: usize = 256;
pub const MAX_AVATAR_PENDING: usize = 128;

/// Records a failed avatar download while keeping `avatar_failed` strictly bounded.
/// Evicts expired or oldest entries instead of clearing the whole map so broken URLs
/// remain rate-limited over multi-hour streams without retry storms.
pub fn record_avatar_failure(
    avatar_failed: &mut HashMap<String, (Instant, u8)>,
    store_key: String,
    raw_url: &str,
    now: Instant,
) {
    let prev_tries = avatar_failed
        .get(&store_key)
        .or_else(|| {
            (store_key != raw_url)
                .then(|| avatar_failed.get(raw_url))
                .flatten()
        })
        .map_or(0, |(_, n)| *n);
    if !avatar_failed.contains_key(&store_key) && avatar_failed.len() >= MAX_AVATAR_FAILED {
        avatar_failed.retain(|_, (at, tries)| {
            *tries >= 3 || now.saturating_duration_since(*at) < Duration::from_secs(60)
        });
        if avatar_failed.len() >= MAX_AVATAR_FAILED {
            let target_len = MAX_AVATAR_FAILED / 2;
            let mut oldest: Vec<(Instant, String)> = avatar_failed
                .iter()
                .map(|(k, (at, _))| (*at, k.clone()))
                .collect();
            oldest.sort_by_key(|(at, _)| *at);
            let remove_n = avatar_failed.len().saturating_sub(target_len).max(1);
            for (_, k) in oldest.into_iter().take(remove_n) {
                avatar_failed.remove(&k);
            }
        }
    }
    avatar_failed.insert(store_key, (now, prev_tries.saturating_add(1)));
}

/// Reserves an in-flight avatar fetch slot while keeping `avatar_pending` strictly bounded.
pub fn try_reserve_avatar_pending(
    avatar_pending: &mut HashSet<String>,
    pending_key: String,
) -> bool {
    if avatar_pending.len() >= MAX_AVATAR_PENDING {
        return false;
    }
    avatar_pending.insert(pending_key)
}

pub const CHAT_ZOOM_MIN_PCT: u16 = 75;
pub const CHAT_ZOOM_MAX_PCT: u16 = 225;
pub const CHAT_ZOOM_DEFAULT_PCT: u16 = 100;
pub const CHAT_ZOOM_STEP_PCT: i16 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveFeedKind {
    Chat,
    HostChat,
    Gift,
    Follow,
    Share,
    Like,
    Join,
    Subscribe,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LiveFeedFilter {
    #[default]
    All,
    Chat,
    Gifts,
    Activity,
}

impl LiveFeedFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::Chat, Self::Gifts, Self::Activity];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Chat => "Chat",
            Self::Gifts => "Gifts",
            Self::Activity => "Activity",
        }
    }

    pub fn matches(self, kind: LiveFeedKind) -> bool {
        match self {
            Self::All => true,
            Self::Chat => matches!(kind, LiveFeedKind::Chat | LiveFeedKind::HostChat),
            Self::Gifts => matches!(kind, LiveFeedKind::Gift),
            Self::Activity => matches!(
                kind,
                LiveFeedKind::Follow
                    | LiveFeedKind::Share
                    | LiveFeedKind::Like
                    | LiveFeedKind::Join
                    | LiveFeedKind::Subscribe
                    | LiveFeedKind::System
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveFeedSettings {
    #[serde(default)]
    pub filter: LiveFeedFilter,
    #[serde(default)]
    pub light_cards: bool,
    #[serde(default = "default_chat_zoom_pct")]
    pub chat_zoom_pct: u16,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub feed_css: String,
    #[serde(default = "default_true")]
    pub auto_scroll: bool,
    #[serde(default = "default_true")]
    pub show_chat: bool,
    #[serde(default = "default_true")]
    pub show_gifts: bool,
    #[serde(default = "default_true")]
    pub show_follows_shares: bool,
    #[serde(default = "default_true")]
    pub show_likes: bool,
    #[serde(default = "default_true")]
    pub show_joins: bool,
    #[serde(default = "default_true")]
    pub sound_enabled: bool,
    #[serde(default = "default_true")]
    pub sound_follow: bool,
    #[serde(default = "default_true")]
    pub sound_gift: bool,
    #[serde(default = "default_true")]
    pub sound_share: bool,
    #[serde(default)]
    pub custom_sound_follow: String,
    #[serde(default)]
    pub custom_sound_gift: String,
    #[serde(default)]
    pub custom_sound_share: String,
    #[serde(default = "default_true")]
    pub popout_always_on_top: bool,
    #[serde(default)]
    pub popout_transparent: bool,
    #[serde(default = "default_popout_opacity_pct")]
    pub popout_opacity_pct: u8,
    #[serde(default)]
    pub popout_clear_bg: bool,
    #[serde(default)]
    pub popout_click_through: bool,
    #[serde(default = "default_true")]
    pub pin_join_bar: bool,
    #[serde(default)]
    pub alert_custom_css: String,
    #[serde(default)]
    pub alert_bg_image_path: String,
    #[serde(default)]
    pub alert_use_custom_bg_color: bool,
    #[serde(default = "default_alert_bg_rgba")]
    pub alert_bg_rgba: [u8; 4],
    /// Gift Goal (Target Hadiah): target in coins/diamonds for 100%.
    #[serde(default = "default_gift_goal_target_coins")]
    pub gift_goal_target_coins: u64,
    /// Gift Goal collected total; persists until the host resets it.
    #[serde(default)]
    pub gift_goal_collected_coins: u64,
}

fn default_gift_goal_target_coins() -> u64 {
    1000
}

/// Strips invisible Unicode variation selectors and zero-width formatting marks that
/// egui's font shaper otherwise renders as empty tofu boxes (`□`).
pub fn sanitize_unicode_display(input: &str) -> std::borrow::Cow<'_, str> {
    let needs_clean = input.chars().any(is_invisible_tofu_char);
    if !needs_clean {
        return std::borrow::Cow::Borrowed(input);
    }
    let cleaned: String = input
        .chars()
        .filter(|&c| !is_invisible_tofu_char(c))
        .collect();
    std::borrow::Cow::Owned(cleaned)
}

fn is_invisible_tofu_char(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
    )
}

fn default_chat_zoom_pct() -> u16 {
    CHAT_ZOOM_DEFAULT_PCT
}

fn default_popout_opacity_pct() -> u8 {
    45
}

fn default_alert_bg_rgba() -> [u8; 4] {
    [20, 24, 33, 244]
}

impl Default for LiveFeedSettings {
    fn default() -> Self {
        Self {
            filter: LiveFeedFilter::All,
            light_cards: false,
            chat_zoom_pct: default_chat_zoom_pct(),
            feed_css: FeedCssPreset::Comic.feed_source().into(),
            auto_scroll: true,
            show_chat: true,
            show_gifts: true,
            show_follows_shares: true,
            show_likes: true,
            show_joins: true,
            sound_enabled: true,
            sound_follow: true,
            sound_gift: true,
            sound_share: true,
            custom_sound_follow: String::new(),
            custom_sound_gift: String::new(),
            custom_sound_share: String::new(),
            popout_always_on_top: true,
            popout_transparent: false,
            popout_opacity_pct: default_popout_opacity_pct(),
            popout_clear_bg: false,
            popout_click_through: false,
            pin_join_bar: true,
            alert_custom_css: FeedCssPreset::Comic.css_source().into(),
            alert_bg_image_path: String::new(),
            alert_use_custom_bg_color: false,
            alert_bg_rgba: default_alert_bg_rgba(),
            gift_goal_target_coins: default_gift_goal_target_coins(),
            gift_goal_collected_coins: 0,
        }
    }
}

impl LiveFeedSettings {
    pub fn effective_chat_zoom_pct(&self) -> u16 {
        if self.chat_zoom_pct == 0 {
            CHAT_ZOOM_DEFAULT_PCT
        } else {
            self.chat_zoom_pct
                .clamp(CHAT_ZOOM_MIN_PCT, CHAT_ZOOM_MAX_PCT)
        }
    }

    pub fn chat_zoom_factor(&self) -> f32 {
        self.effective_chat_zoom_pct() as f32 / 100.0
    }

    pub fn step_chat_zoom(&mut self, delta_pct: i16) -> bool {
        let before = self.effective_chat_zoom_pct();
        let next = (before as i32 + delta_pct as i32)
            .clamp(CHAT_ZOOM_MIN_PCT as i32, CHAT_ZOOM_MAX_PCT as i32) as u16;
        self.chat_zoom_pct = next;
        next != before
    }

    pub fn reset_chat_zoom(&mut self) -> bool {
        let before = self.effective_chat_zoom_pct();
        self.chat_zoom_pct = CHAT_ZOOM_DEFAULT_PCT;
        before != CHAT_ZOOM_DEFAULT_PCT
    }

    /// Returns the effective background alpha (`0..=255`) for the Live Feed surface.
    /// Docked mode or disabled Glass mode always returns `255` (solid background).
    /// In Pop-Out Glass mode, only the background alpha is reduced (`0..=255`), keeping
    /// viewer chat text, usernames, badges, and profile avatars at `255` (100% opaque).
    pub fn effective_popout_bg_alpha(&self, is_popout: bool) -> u8 {
        if !is_popout || !self.popout_transparent {
            return 255;
        }
        if self.popout_clear_bg {
            return 0;
        }
        let pct = self.popout_opacity_pct.min(100) as u32;
        ((pct * 255 + 50) / 100) as u8
    }

    pub fn sound_enabled_for(&self, kind: LiveFeedKind) -> bool {
        if !self.sound_enabled {
            return false;
        }
        match kind {
            LiveFeedKind::Follow => self.sound_follow,
            LiveFeedKind::Gift => self.sound_gift,
            LiveFeedKind::Share => self.sound_share,
            _ => false,
        }
    }

    pub fn custom_sound_for(&self, kind: LiveFeedKind) -> &str {
        match kind {
            LiveFeedKind::Follow => self.custom_sound_follow.trim(),
            LiveFeedKind::Gift => self.custom_sound_gift.trim(),
            LiveFeedKind::Share => self.custom_sound_share.trim(),
            _ => "",
        }
    }

    pub fn matches(&self, kind: LiveFeedKind) -> bool {
        if !self.filter.matches(kind) {
            return false;
        }
        match kind {
            LiveFeedKind::Chat | LiveFeedKind::HostChat => self.show_chat,
            LiveFeedKind::Gift => self.show_gifts,
            LiveFeedKind::Follow | LiveFeedKind::Share | LiveFeedKind::Subscribe => {
                self.show_follows_shares
            }
            LiveFeedKind::Like => self.show_likes,
            LiveFeedKind::Join => self.show_joins,
            LiveFeedKind::System => true,
        }
    }

    pub fn is_filtered(&self) -> bool {
        self.filter != LiveFeedFilter::All
            || !self.show_chat
            || !self.show_gifts
            || !self.show_follows_shares
            || !self.show_likes
            || !self.show_joins
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveFeedItem {
    pub id: String,
    pub kind: LiveFeedKind,
    pub user_id: String,
    pub username: String,
    pub display_id: String,
    pub text: String,
    pub gift_id: String,
    pub gift_name: String,
    pub group_id: String,
    pub count: u64,
    pub diamonds: u64,
    pub repeat_end: bool,
    pub avatar_url: String,
    pub avatar_fallback_urls: Vec<String>,
    pub is_follower: bool,
    pub badge_level: u32,
    pub fan_tier: String,
}

/// Strips rotating signed TikTok CDN query tokens (`?x-expires=...&x-signature=...`) so
/// repeated messages from the same viewer hit the already-loaded GPU texture immediately.
pub fn canonical_avatar_key(url: &str) -> &str {
    let trimmed = url.trim();
    trimmed.split('?').next().unwrap_or(trimmed)
}

/// Key capturing all viewport/style parameters that affect rendered Live Feed row heights.
/// Any change to this key invalidates cached row heights cleanly in O(1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeedLayoutKey {
    pub width_bucket: u32,
    pub chat_zoom_pct: u16,
    pub light_cards: bool,
    pub style_sig: u64,
    pub filter_sig: u16,
    pub pixels_per_point_x100: u16,
}

impl FeedLayoutKey {
    pub fn from_state(
        content_width: f32,
        settings: &LiveFeedSettings,
        style: &LiveFeedStyle,
        pixels_per_point: f32,
    ) -> Self {
        let mut h: u64 = 0xcbf29ce484222325;
        let mix = |hash: &mut u64, bytes: &[u8]| {
            for &b in bytes {
                *hash ^= u64::from(b);
                *hash = hash.wrapping_mul(0x100000001b3);
            }
        };
        mix(&mut h, &[u8::from(style.ribbon)]);
        mix(&mut h, &style.avatar_size.to_bits().to_le_bytes());
        mix(&mut h, &style.card.font_size.to_bits().to_le_bytes());
        mix(&mut h, &style.card.border_width.to_bits().to_le_bytes());
        mix(&mut h, &[u8::from(style.card.avatar_brackets)]);
        mix(&mut h, &[u8::from(style.card.inner_border.is_some())]);
        mix(&mut h, &[u8::from(style.card.card_bg[3] != 0)]);

        let c = &style.card;
        mix(&mut h, &c.corner_radius);
        mix(
            &mut h,
            &[
                c.frame as u8,
                c.layout.map_or(255, |x| x as u8),
                c.avatar_shape as u8,
                c.avatar_px.unwrap_or(255),
                c.padding.unwrap_or(255),
                c.gap.unwrap_or(255),
                c.item_spacing.unwrap_or(255),
                c.gradient.is_some() as u8,
                c.shadow as u8,
                c.accent_bar as u8,
                c.accent_width,
                c.bold as u8,
                c.center as u8,
                c.show_badge as u8,
                c.solid as u8,
            ],
        );
        let filter_bits = match settings.filter {
            LiveFeedFilter::All => 0u16,
            LiveFeedFilter::Chat => 1u16,
            LiveFeedFilter::Gifts => 2u16,
            LiveFeedFilter::Activity => 3u16,
        };
        let filter_sig = filter_bits
            | (u16::from(settings.show_chat) << 2)
            | (u16::from(settings.show_gifts) << 3)
            | (u16::from(settings.show_follows_shares) << 4)
            | (u16::from(settings.show_likes) << 5)
            | (u16::from(settings.show_joins) << 6);

        Self {
            width_bucket: content_width.max(1.0).round() as u32,
            chat_zoom_pct: settings.effective_chat_zoom_pct(),
            light_cards: settings.light_cards,
            style_sig: h,
            filter_sig,
            pixels_per_point_x100: (pixels_per_point.clamp(0.5, 8.0) * 100.0).round() as u16,
        }
    }
}

/// Per-item measured height cache for virtualized Live Feed rendering.
/// Bounded to the active feed window (`<= MAX_LIVE_FEED_ITEMS`) and invalidated automatically
/// whenever `FeedLayoutKey` changes (width, zoom, light/dark, custom CSS, filter, DPI).
#[derive(Debug, Clone, Default)]
pub struct FeedHeightCache {
    layout_key: Option<FeedLayoutKey>,
    heights: HashMap<u64, f32>,
}

impl FeedHeightCache {
    /// Ensures the cache matches `key`; clears stale heights and returns `true` if invalidated.
    pub fn prepare(&mut self, key: FeedLayoutKey) -> bool {
        if self.layout_key == Some(key) {
            return false;
        }
        self.heights.clear();
        self.layout_key = Some(key);
        true
    }

    pub fn get(&self, seq: u64) -> Option<f32> {
        self.heights.get(&seq).copied()
    }

    pub fn insert(&mut self, seq: u64, height: f32) {
        if height.is_finite() && height > 0.0 {
            self.heights.insert(seq, height);
        }
    }

    pub fn remove(&mut self, seq: u64) {
        self.heights.remove(&seq);
    }

    pub fn clear(&mut self) {
        self.heights.clear();
    }

    pub fn retain_seqs(&mut self, keep: &HashSet<u64>) {
        self.heights.retain(|seq, _| keep.contains(seq));
    }

    pub fn len(&self) -> usize {
        self.heights.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.heights.is_empty()
    }

    #[cfg(test)]
    pub fn layout_key(&self) -> Option<FeedLayoutKey> {
        self.layout_key
    }
}

fn fallback_item_seq(index: usize, item: &LiveFeedItem) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mix = |hash: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *hash ^= u64::from(b);
            *hash = hash.wrapping_mul(0x100000001b3);
        }
    };
    mix(&mut h, &(index as u64).to_le_bytes());
    mix(&mut h, item.id.as_bytes());
    mix(&mut h, &[item.kind as u8]);
    mix(&mut h, &item.count.to_le_bytes());
    mix(&mut h, &item.diamonds.to_le_bytes());
    mix(&mut h, &(item.text.len() as u64).to_le_bytes());
    h
}

#[derive(Debug, Clone, Default)]
pub struct LiveFeedState {
    pub items: VecDeque<LiveFeedItem>,
    item_seqs: VecDeque<u64>,
    pub height_cache: FeedHeightCache,
    liked_users: VecDeque<String>,
    liked_users_set: HashSet<String>,
    known_user_avatars: HashMap<String, (String, Vec<String>)>,
    known_user_avatar_order: VecDeque<String>,
    pub viewer_count: u64,
    pub total_likes: u64,
    pub total_diamonds: u64,
    pub follow_count: u64,
    pub share_count: u64,
    pub connected: bool,
    pub transport: String,
    pub unread_while_scrolled: usize,
    next_seq: u64,
    next_item_seq: u64,
    wuwu_emit: bool,
}

/// WuwuHost companion hook: appends each new live event as one JSON line to
/// %USERPROFILE%\Downloads\WuwuHost\events.jsonl so sisi can greet viewers,
/// read comments and thank gifts out loud with no delay, and pushes the
/// same line instantly as a UDP datagram to 127.0.0.1:8766 so a listening
/// companion never has to poll the file. The UDP/SSE push happens
/// synchronously in the ingest call (no delay); the file write goes to a
/// background writer thread so a slow disk can never stall chat ingest.
/// Fails silently: any I/O problem is ignored and never affects streaming.
fn wuwu_host_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("USERPROFILE").map(|home| {
        std::path::PathBuf::from(home)
            .join("Downloads")
            .join("WuwuHost")
    })
}

enum WuwuIo {
    Line(String),
    Status(String),
}

/// events.jsonl rotates to events.1.jsonl (one backup, overwritten)
/// past this size so a long-lived install cannot grow it without bound.
const WUWU_EVENTS_MAX_BYTES: u64 = 8 * 1024 * 1024;

fn wuwu_io_sender() -> Option<&'static std::sync::mpsc::SyncSender<WuwuIo>> {
    use std::sync::OnceLock;
    static SENDER: OnceLock<Option<std::sync::mpsc::SyncSender<WuwuIo>>> = OnceLock::new();
    SENDER
        .get_or_init(|| {
            let dir = wuwu_host_dir()?;
            // Bounded: if the disk stalls, file-backup lines drop
            // instead of growing memory; the SSE/UDP push already
            // delivered every event synchronously.
            let (tx, rx) = std::sync::mpsc::sync_channel::<WuwuIo>(4096);
            std::thread::Builder::new()
                .name("wuwu-io".into())
                .spawn(move || wuwu_writer_loop(dir, rx))
                .ok()?;
            Some(tx)
        })
        .as_ref()
}

fn wuwu_writer_loop(dir: std::path::PathBuf, rx: std::sync::mpsc::Receiver<WuwuIo>) {
    use std::io::Write as _;
    let mut events_file: Option<std::fs::File> = None;
    while let Ok(first) = rx.recv() {
        // Drain everything already queued: one flush per batch, and
        // only the newest status body is written.
        let mut lines: Vec<String> = Vec::new();
        let mut status: Option<String> = None;
        let mut push = |item: WuwuIo| match item {
            WuwuIo::Line(line) => lines.push(line),
            WuwuIo::Status(body) => status = Some(body),
        };
        push(first);
        while let Ok(item) = rx.try_recv() {
            push(item);
        }
        if !lines.is_empty() {
            if events_file.is_none() {
                let _ = std::fs::create_dir_all(&dir);
                rotate_events_if_needed(&dir, WUWU_EVENTS_MAX_BYTES);
                events_file = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(dir.join("events.jsonl"))
                    .ok();
            }
            if let Some(file) = events_file.as_mut() {
                let mut ok = true;
                for line in &lines {
                    if writeln!(file, "{line}").is_err() {
                        ok = false;
                        break;
                    }
                }
                if ok && file.flush().is_err() {
                    ok = false;
                }
                // Rotate after the batch so the next open starts fresh.
                let oversized = file
                    .metadata()
                    .is_ok_and(|m| m.len() > WUWU_EVENTS_MAX_BYTES);
                if !ok || oversized {
                    events_file = None;
                    if oversized {
                        rotate_events_if_needed(&dir, WUWU_EVENTS_MAX_BYTES);
                    }
                }
            }
        }
        if let Some(body) = status {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join("live-status.json"), body);
        }
    }
}

/// Move an oversized events.jsonl to events.1.jsonl (replacing the
/// previous backup). Returns whether a rotation happened.
fn rotate_events_if_needed(dir: &std::path::Path, max_bytes: u64) -> bool {
    let path = dir.join("events.jsonl");
    let oversized = std::fs::metadata(&path).is_ok_and(|m| m.len() > max_bytes);
    if !oversized {
        return false;
    }
    let backup = dir.join("events.1.jsonl");
    let _ = std::fs::remove_file(&backup);
    std::fs::rename(&path, &backup).is_ok()
}

fn wuwu_emit_line(line: &str) {
    use std::sync::OnceLock;
    // Real-time push for sisi: one UDP datagram per event to localhost.
    // Fire-and-forget; nobody listening is fine, events.jsonl remains the
    // durable record a reader can catch up from.
    static PUSH_SOCKET: OnceLock<Option<std::net::UdpSocket>> = OnceLock::new();
    let socket = PUSH_SOCKET.get_or_init(|| {
        let sock = std::net::UdpSocket::bind("127.0.0.1:0").ok()?;
        sock.set_nonblocking(true).ok()?;
        Some(sock)
    });
    if let Some(sock) = socket {
        let _ = sock.send_to(line.as_bytes(), "127.0.0.1:8766");
    }
    // Bundled sisi server (127.0.0.1:8767 SSE): same event, pushed to a
    // connected sisi in this same call — no polling, no delay, and the
    // server replays recent events on reconnect so none are missed.
    if let Ok(event) = serde_json::from_str::<Value>(line) {
        crate::sisi_server::publish_event(event);
    }
    // Durable file copy via the background writer (never blocks ingest).
    if let Some(tx) = wuwu_io_sender() {
        let _ = tx.try_send(WuwuIo::Line(line.to_string()));
    }
}

fn wuwu_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn wuwu_emit_event(item: &LiveFeedItem) {
    // Anti-suspend safeguard: thank each sender once per gift per 3s.
    // A combo streak re-emitting must not make sisi spam thanks; the
    // gift still shows in the Live Feed, only the thanks event paces.
    if item.kind == LiveFeedKind::Gift {
        use std::sync::{Mutex, OnceLock};
        static LAST_GIFT_THANKS: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
        let cell = LAST_GIFT_THANKS.get_or_init(|| Mutex::new(HashMap::new()));
        if let Ok(mut map) = cell.lock() {
            let key = format!("{}:{}", item.user_id, item.gift_name);
            let now = Instant::now();
            map.retain(|_, at| now.saturating_duration_since(*at) < Duration::from_secs(60));
            if let Some(at) = map.get(&key)
                && now.saturating_duration_since(*at) < Duration::from_secs(3)
                && !item.repeat_end
            {
                return;
            }
            map.insert(key, now);
        }
    }
    let kind = match item.kind {
        LiveFeedKind::Chat => "chat",
        LiveFeedKind::Join => "join",
        LiveFeedKind::Gift => "gift",
        LiveFeedKind::Like => "like",
        LiveFeedKind::Share => "share",
        LiveFeedKind::Follow => "follow",
        LiveFeedKind::Subscribe => "subscribe",
        LiveFeedKind::HostChat | LiveFeedKind::System => return,
    };
    let ts_ms = wuwu_now_ms();
    let line = json!({
        "ts": ts_ms / 1000,
        "ts_ms": ts_ms,
        "kind": kind,
        "id": item.id,
        "user_id": item.user_id,
        "name": item.username,
        "display_id": item.display_id,
        "text": item.text,
        "gift_name": item.gift_name,
        "count": item.count,
        "diamonds": item.diamonds,
        // Foto profil asli pemberi hadiah, diteruskan apa adanya dari
        // data event yang sudah ada (tanpa request tambahan) supaya
        // overlay plugin (mis. Top 3 bermahkota) bisa menampilkannya.
        "avatar_url": item.avatar_url,
        "avatar_fallback_urls": item.avatar_fallback_urls,
    })
    .to_string();
    wuwu_emit_line(&line);
}

/// WuwuHost bridge status: latest live counters for the Muse agent.
/// Fails silently like the event hook.
fn wuwu_write_status(state: &LiveFeedState) {
    let ts_ms = wuwu_now_ms();
    let body = json!({
        "ts": ts_ms / 1000,
        "ts_ms": ts_ms,
        "connected": state.connected,
        "transport": state.transport,
        "viewer_count": state.viewer_count,
        "total_likes": state.total_likes,
        "total_diamonds": state.total_diamonds,
        "follow_count": state.follow_count,
        "share_count": state.share_count,
    })
    .to_string();
    if let Ok(status) = serde_json::from_str::<Value>(&body) {
        crate::sisi_server::publish_status(status);
    }
    // File copy via the background writer, coalesced per batch.
    if let Some(tx) = wuwu_io_sender() {
        let _ = tx.try_send(WuwuIo::Status(body));
    }
}

impl LiveFeedState {
    fn gen_id(&mut self, prefix: &str) -> String {
        self.next_seq = self.next_seq.saturating_add(1);
        format!("{prefix}_{}", self.next_seq)
    }

    fn alloc_item_seq(&mut self) -> u64 {
        self.next_item_seq = self.next_item_seq.wrapping_add(1);
        if self.next_item_seq == 0 {
            self.next_item_seq = 1;
        }
        self.next_item_seq
    }

    pub fn item_seq(&self, index: usize) -> u64 {
        if self.item_seqs.len() == self.items.len()
            && let Some(&seq) = self.item_seqs.get(index)
        {
            return seq;
        }
        self.items
            .get(index)
            .map_or(index as u64, |item| fallback_item_seq(index, item))
    }

    pub fn reset_for_new_room(&mut self) {
        self.items.clear();
        self.item_seqs.clear();
        self.height_cache.clear();
        self.liked_users.clear();
        self.liked_users_set.clear();
        self.known_user_avatars.clear();
        self.known_user_avatar_order.clear();
        self.viewer_count = 0;
        self.total_likes = 0;
        self.total_diamonds = 0;
        self.follow_count = 0;
        self.share_count = 0;
        self.connected = false;
        self.transport.clear();
        self.unread_while_scrolled = 0;
    }

    pub fn clear_messages(&mut self) {
        self.items.clear();
        self.item_seqs.clear();
        self.height_cache.clear();
        self.liked_users.clear();
        self.liked_users_set.clear();
        self.unread_while_scrolled = 0;
    }

    pub fn known_user_count(&self) -> usize {
        self.known_user_avatars.len()
    }

    #[cfg(test)]
    pub(crate) fn internal_collection_lens(&self) -> (usize, usize, usize, usize, usize, usize) {
        (
            self.items.len(),
            self.item_seqs.len(),
            self.height_cache.len(),
            self.liked_users.len(),
            self.liked_users_set.len(),
            self.known_user_avatar_order.len(),
        )
    }

    fn push_bounded(&mut self, item: LiveFeedItem) {
        while self.item_seqs.len() > self.items.len() {
            if let Some(stale) = self.item_seqs.pop_front() {
                self.height_cache.remove(stale);
            }
        }
        while self.item_seqs.len() < self.items.len() {
            let seq = self.alloc_item_seq();
            self.item_seqs.push_back(seq);
        }
        while self.items.len() >= MAX_LIVE_FEED_ITEMS {
            self.items.pop_front();
            if let Some(evicted_seq) = self.item_seqs.pop_front() {
                self.height_cache.remove(evicted_seq);
            }
        }
        if self.wuwu_emit {
            wuwu_emit_event(&item);
        }
        let seq = self.alloc_item_seq();
        self.items.push_back(item);
        self.item_seqs.push_back(seq);
        if self.height_cache.len() > MAX_LIVE_FEED_ITEMS {
            let keep: HashSet<u64> = self.item_seqs.iter().copied().collect();
            self.height_cache.retain_seqs(&keep);
        }
    }

    pub fn push_host_chat(&mut self, nickname: &str, avatar_url: &str, content: &str) {
        let text = content.trim();
        if text.is_empty() {
            return;
        }
        let user = if nickname.trim().is_empty() {
            "Host"
        } else {
            nickname.trim()
        };
        let id = self.gen_id("host_chat");
        self.push_bounded(LiveFeedItem {
            id,
            kind: LiveFeedKind::HostChat,
            user_id: String::new(),
            username: user.to_string(),
            display_id: String::new(),
            text: text.to_string(),
            gift_id: String::new(),
            gift_name: String::new(),
            group_id: String::new(),
            count: 1,
            diamonds: 0,
            repeat_end: true,
            avatar_url: avatar_url.trim().to_string(),
            avatar_fallback_urls: Vec::new(),
            is_follower: false,
            badge_level: 0,
            fan_tier: String::new(),
        });
    }

    pub fn ingest_im_events(&mut self, data: &Value, host_uid: &str) -> usize {
        self.ingest_im_events_emit(data, host_uid, true)
    }

    /// `emit=false` for demo/sample/test data: it must never reach the sisi
    /// server, events.jsonl, or live-status as if it were a real viewer.
    pub fn ingest_im_events_emit(&mut self, data: &Value, host_uid: &str, emit: bool) -> usize {
        if let Some(v) = data["viewerCount"].as_u64() {
            self.viewer_count = v;
        }
        if let Some(l) = data["totalLikes"].as_u64()
            && l >= self.total_likes
        {
            self.total_likes = l;
        }
        if let Some(t) = data["transport"].as_str()
            && !t.is_empty()
        {
            self.transport = t.to_string();
            self.connected = true;
        }

        let Some(events) = data["events"].as_array() else {
            return 0;
        };
        let mut added = 0usize;
        self.wuwu_emit = emit;

        for ev in events {
            let kind_str = ev["kind"].as_str().unwrap_or("");
            let msg_id = ev["msgId"].as_str().unwrap_or("").to_string();
            let user_id = ev["userId"].as_str().unwrap_or("").to_string();
            let username = ev["username"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("Viewer")
                .trim()
                .to_string();
            let display_id = ev["displayId"].as_str().unwrap_or("").trim().to_string();
            let text = ev["text"].as_str().unwrap_or("").trim().to_string();
            let mut avatar_url = ev["avatarUrl"].as_str().unwrap_or("").trim().to_string();
            let mut avatar_fallback_urls: Vec<String> = ev["avatarUrls"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && *s != avatar_url.as_str())
                        .take(5)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if !user_id.is_empty() {
                if !avatar_url.is_empty() {
                    let is_new_user = !self.known_user_avatars.contains_key(&user_id);
                    if is_new_user {
                        while self.known_user_avatars.len() >= MAX_KNOWN_USER_AVATARS {
                            if let Some(stale_uid) = self.known_user_avatar_order.pop_front() {
                                self.known_user_avatars.remove(&stale_uid);
                            } else if let Some(stale_uid) =
                                self.known_user_avatars.keys().next().cloned()
                            {
                                self.known_user_avatars.remove(&stale_uid);
                            } else {
                                break;
                            }
                        }
                        self.known_user_avatar_order.push_back(user_id.clone());
                    }
                    self.known_user_avatars.insert(
                        user_id.clone(),
                        (avatar_url.clone(), avatar_fallback_urls.clone()),
                    );
                    if is_new_user {
                        for existing in &mut self.items {
                            if existing.user_id == user_id && existing.avatar_url.is_empty() {
                                existing.avatar_url = avatar_url.clone();
                                existing.avatar_fallback_urls = avatar_fallback_urls.clone();
                            }
                        }
                    }
                } else if let Some((cached_url, cached_fallbacks)) =
                    self.known_user_avatars.get(&user_id)
                {
                    avatar_url = cached_url.clone();
                    avatar_fallback_urls = cached_fallbacks.clone();
                }
            }
            let is_follower = ev["isFollower"].as_bool().unwrap_or(false);
            let badge_level = ev["badgeLevel"].as_u64().unwrap_or(0).min(999) as u32;
            let fan_tier = ev["fanTier"].as_str().unwrap_or("").trim().to_string();

            match kind_str {
                "chat" => {
                    if text.is_empty() {
                        continue;
                    }
                    // Host's own replies are already shown optimistically on send
                    if !host_uid.is_empty() && user_id == host_uid {
                        continue;
                    }
                    let id = if msg_id.is_empty() {
                        self.gen_id("chat")
                    } else {
                        msg_id
                    };
                    self.push_bounded(LiveFeedItem {
                        id,
                        kind: LiveFeedKind::Chat,
                        user_id,
                        username,
                        display_id,
                        text,
                        gift_id: String::new(),
                        gift_name: String::new(),
                        group_id: String::new(),
                        count: 1,
                        diamonds: 0,
                        repeat_end: true,
                        avatar_url,
                        avatar_fallback_urls,
                        is_follower,
                        badge_level,
                        fan_tier,
                    });
                    added += 1;
                }
                "gift" => {
                    let gift_id = ev["giftId"].as_str().unwrap_or("").to_string();
                    let gift_name = ev["giftName"]
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("Gift")
                        .trim()
                        .to_string();
                    let group_id = ev["groupId"].as_str().unwrap_or("").to_string();
                    let count = ev["count"].as_u64().unwrap_or(1).max(1);
                    let diamonds = ev["diamonds"].as_u64().unwrap_or(0);
                    let repeat_end = ev["repeatEnd"].as_bool().unwrap_or(false);
                    let is_combo = ev["isCombo"].as_bool().unwrap_or(false);

                    // Merge live combo streak in-place when same sender + gift + group is still active
                    let merged = if is_combo {
                        let mut did_merge = false;
                        let mut layout_changed_idx = None;
                        let total = self.items.len();
                        let start = total.saturating_sub(40);
                        for idx in (start..total).rev() {
                            let existing = &mut self.items[idx];
                            if existing.kind == LiveFeedKind::Gift
                                && !existing.repeat_end
                                && existing.user_id == user_id
                                && existing.gift_id == gift_id
                                && (group_id.is_empty() || existing.group_id == group_id)
                            {
                                let prev_count = existing.count;
                                let prev_diamonds = existing.diamonds;
                                let delta_diamonds = diamonds.saturating_sub(existing.diamonds);
                                self.total_diamonds =
                                    self.total_diamonds.saturating_add(delta_diamonds);
                                existing.count = existing.count.max(count);
                                existing.diamonds = existing.diamonds.max(diamonds);
                                existing.repeat_end = repeat_end;
                                if existing.avatar_url.is_empty() && !avatar_url.is_empty() {
                                    existing.avatar_url = avatar_url.clone();
                                    existing.avatar_fallback_urls = avatar_fallback_urls.clone();
                                }
                                if existing.count != prev_count
                                    || existing.diamonds != prev_diamonds
                                {
                                    layout_changed_idx = Some(idx);
                                }
                                did_merge = true;
                                break;
                            }
                        }
                        if let Some(idx) = layout_changed_idx
                            && idx < self.item_seqs.len()
                        {
                            let old_seq = self.item_seqs[idx];
                            self.height_cache.remove(old_seq);
                            let new_seq = self.alloc_item_seq();
                            self.item_seqs[idx] = new_seq;
                        }
                        did_merge
                    } else {
                        false
                    };

                    if merged && repeat_end {
                        // Combo streak finished: emit one final gift event
                        // with the merged totals for the WuwuHost companion.
                        wuwu_emit_event(&LiveFeedItem {
                            id: msg_id.clone(),
                            kind: LiveFeedKind::Gift,
                            user_id: user_id.clone(),
                            username: username.clone(),
                            display_id: display_id.clone(),
                            text: format!("sent {gift_name}"),
                            gift_id: gift_id.clone(),
                            gift_name: gift_name.clone(),
                            group_id: group_id.clone(),
                            count,
                            diamonds,
                            repeat_end: true,
                            avatar_url: String::new(),
                            avatar_fallback_urls: Vec::new(),
                            is_follower,
                            badge_level,
                            fan_tier: fan_tier.clone(),
                        });
                    }

                    if !merged {
                        self.total_diamonds = self.total_diamonds.saturating_add(diamonds);
                        let id = if msg_id.is_empty() {
                            self.gen_id("gift")
                        } else {
                            msg_id
                        };
                        self.push_bounded(LiveFeedItem {
                            id,
                            kind: LiveFeedKind::Gift,
                            user_id,
                            username,
                            display_id,
                            text: format!("sent {gift_name}"),
                            gift_id,
                            gift_name,
                            group_id,
                            count,
                            diamonds,
                            repeat_end: repeat_end || !is_combo,
                            avatar_url,
                            avatar_fallback_urls,
                            is_follower,
                            badge_level,
                            fan_tier,
                        });
                        added += 1;
                    }
                }
                "follow" => {
                    self.follow_count = self.follow_count.saturating_add(1);
                    let id = if msg_id.is_empty() {
                        self.gen_id("follow")
                    } else {
                        msg_id
                    };
                    self.push_bounded(LiveFeedItem {
                        id,
                        kind: LiveFeedKind::Follow,
                        user_id,
                        username,
                        display_id,
                        text: "followed you".into(),
                        gift_id: String::new(),
                        gift_name: String::new(),
                        group_id: String::new(),
                        count: 1,
                        diamonds: 0,
                        repeat_end: true,
                        avatar_url,
                        avatar_fallback_urls,
                        is_follower: true,
                        badge_level,
                        fan_tier,
                    });
                    added += 1;
                }
                "share" => {
                    self.share_count = self.share_count.saturating_add(1);
                    let id = if msg_id.is_empty() {
                        self.gen_id("share")
                    } else {
                        msg_id
                    };
                    self.push_bounded(LiveFeedItem {
                        id,
                        kind: LiveFeedKind::Share,
                        user_id,
                        username,
                        display_id,
                        text: "shared the LIVE".into(),
                        gift_id: String::new(),
                        gift_name: String::new(),
                        group_id: String::new(),
                        count: 1,
                        diamonds: 0,
                        repeat_end: true,
                        avatar_url,
                        avatar_fallback_urls,
                        is_follower,
                        badge_level,
                        fan_tier,
                    });
                    added += 1;
                }
                "like" => {
                    let count = ev["count"].as_u64().unwrap_or(1).max(1);
                    if let Some(tot) = ev["totalLikes"].as_u64()
                        && tot >= self.total_likes
                    {
                        self.total_likes = tot;
                    }
                    // Match OG 8504.a255e9e0.js: show each liker once per 300-user window
                    let like_key = if !user_id.is_empty() {
                        user_id.clone()
                    } else {
                        username.clone()
                    };
                    if self.liked_users_set.contains(&like_key) {
                        continue;
                    }
                    while self.liked_users.len() >= MAX_LIKED_USER_CACHE {
                        if let Some(evicted) = self.liked_users.pop_front() {
                            self.liked_users_set.remove(&evicted);
                        }
                    }
                    self.liked_users_set.insert(like_key.clone());
                    self.liked_users.push_back(like_key);
                    let id = if msg_id.is_empty() {
                        self.gen_id("like")
                    } else {
                        msg_id
                    };
                    self.push_bounded(LiveFeedItem {
                        id,
                        kind: LiveFeedKind::Like,
                        user_id,
                        username,
                        display_id,
                        text: "liked the LIVE".into(),
                        gift_id: String::new(),
                        gift_name: String::new(),
                        group_id: String::new(),
                        count,
                        diamonds: 0,
                        repeat_end: true,
                        avatar_url,
                        avatar_fallback_urls,
                        is_follower,
                        badge_level,
                        fan_tier,
                    });
                    added += 1;
                }
                "join" => {
                    let count = ev["count"].as_u64().unwrap_or(0);
                    let id = if msg_id.is_empty() {
                        self.gen_id("join")
                    } else {
                        msg_id
                    };
                    self.push_bounded(LiveFeedItem {
                        id,
                        kind: LiveFeedKind::Join,
                        user_id,
                        username,
                        display_id,
                        text: "joined".into(),
                        gift_id: String::new(),
                        gift_name: String::new(),
                        group_id: String::new(),
                        count,
                        diamonds: 0,
                        repeat_end: true,
                        avatar_url,
                        avatar_fallback_urls,
                        is_follower,
                        badge_level,
                        fan_tier,
                    });
                    added += 1;
                }
                "subscribe" => {
                    let months = ev["count"].as_u64().unwrap_or(1).max(1);
                    let txt = if text.is_empty() {
                        if months > 1 {
                            format!("subscribed ({months} months)")
                        } else {
                            "subscribed".into()
                        }
                    } else {
                        text
                    };
                    let id = if msg_id.is_empty() {
                        self.gen_id("sub")
                    } else {
                        msg_id
                    };
                    self.push_bounded(LiveFeedItem {
                        id,
                        kind: LiveFeedKind::Subscribe,
                        user_id,
                        username,
                        display_id,
                        text: txt,
                        gift_id: String::new(),
                        gift_name: String::new(),
                        group_id: String::new(),
                        count: months,
                        diamonds: 0,
                        repeat_end: true,
                        avatar_url,
                        avatar_fallback_urls,
                        is_follower: true,
                        badge_level,
                        fan_tier,
                    });
                    added += 1;
                }
                "system" => {
                    if text.is_empty() {
                        continue;
                    }
                    let id = if msg_id.is_empty() {
                        self.gen_id("sys")
                    } else {
                        msg_id
                    };
                    self.push_bounded(LiveFeedItem {
                        id,
                        kind: LiveFeedKind::System,
                        user_id: String::new(),
                        username: "TikTok LIVE".into(),
                        display_id: String::new(),
                        text,
                        gift_id: String::new(),
                        gift_name: String::new(),
                        group_id: String::new(),
                        count: 0,
                        diamonds: 0,
                        repeat_end: true,
                        avatar_url: String::new(),
                        avatar_fallback_urls: Vec::new(),
                        is_follower: false,
                        badge_level: 0,
                        fan_tier: String::new(),
                    });
                    added += 1;
                }
                "guestRequest" => {
                    // Guest request feature removed (host order
                    // 2026-12-22): native linkmic/guest events are
                    // ignored here — all chat/events push straight to
                    // the bundled sisi server for sisi to read.
                }
                _ => {}
            }
        }
        self.wuwu_emit = false;
        if emit {
            wuwu_write_status(self);
        }
        added
    }

    pub fn populate_demo_preview(&mut self) {
        self.reset_for_new_room();
        self.connected = true;
        self.transport = "ws".into();
        self.viewer_count = 148;
        self.total_likes = 2450;
        let sample = json!({
            "transport": "ws",
            "viewerCount": 148,
            "totalLikes": 2450,
            "events": [
                { "kind": "share", "msgId": "d5", "userId": "14", "username": "Budi", "text": "shared the LIVE", "badgeLevel": 8 },
                { "kind": "subscribe", "msgId": "d7", "userId": "16", "username": "Tia", "count": 3, "text": "subscribed (3 months)", "fanTier": "III", "isFollower": true },
                { "kind": "join", "msgId": "d1", "userId": "11", "username": "Raka", "text": "joined" },
                { "kind": "chat", "msgId": "d3", "userId": "11", "username": "Raka", "text": "Gas mabar Minecraft bang, lancar banget streamnya!", "badgeLevel": 21 },
                { "kind": "follow", "msgId": "d2", "userId": "12", "username": "Dika", "text": "followed the host", "badgeLevel": 21, "fanTier": "IV", "isFollower": true },
                { "kind": "like", "msgId": "d6", "userId": "15", "username": "Sari", "count": 30, "totalLikes": 2480 },
                { "kind": "gift", "msgId": "d4", "userId": "13", "username": "Nadia", "giftId": "5655", "giftName": "Rose", "count": 15, "diamonds": 15, "isCombo": true, "repeatEnd": true, "groupId": "g1", "badgeLevel": 15 }
            ]
        });
        let _ = self.ingest_im_events_emit(&sample, "", false);
        self.push_host_chat("hayyzeed", "", "Makasih gift & follow-nya guys!");
    }
}

pub fn detect_alert_sound_kind(
    im_data: &Value,
    settings: &LiveFeedSettings,
) -> Option<LiveFeedKind> {
    if !settings.sound_enabled {
        return None;
    }
    let events = im_data.get("events").and_then(Value::as_array)?;
    let mut found_follow = false;
    let mut found_share = false;
    for ev in events {
        match ev.get("kind").and_then(Value::as_str).unwrap_or("") {
            "gift" if settings.sound_enabled_for(LiveFeedKind::Gift) => {
                return Some(LiveFeedKind::Gift);
            }
            "follow" | "subscribe" if settings.sound_enabled_for(LiveFeedKind::Follow) => {
                found_follow = true
            }
            "share" if settings.sound_enabled_for(LiveFeedKind::Share) => found_share = true,
            _ => {}
        }
    }
    if found_follow {
        Some(LiveFeedKind::Follow)
    } else if found_share {
        Some(LiveFeedKind::Share)
    } else {
        None
    }
}

pub fn format_compact_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedCssPreset {
    Comic,
    Royal,
    Signal,
    TacticalDefault,
    MinimalClean,
    TikTokNeon,
    GlassOverlay,
    PillNeon,
    MinimalGlass,
    CardCompact,
}

impl FeedCssPreset {
    pub const FEATURED: [Self; 3] = [Self::Comic, Self::Royal, Self::Signal];
    pub const NATIVE: [Self; 3] = [Self::PillNeon, Self::MinimalGlass, Self::CardCompact];
    pub const ALL: [Self; 4] = [
        Self::TacticalDefault,
        Self::MinimalClean,
        Self::TikTokNeon,
        Self::GlassOverlay,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Comic => "Comic Pop",
            Self::Royal => "Royal Gold",
            Self::Signal => "Signal HUD",
            Self::TacticalDefault => "Tactical HUD",
            Self::MinimalClean => "Minimal Clean",
            Self::TikTokNeon => "TikTok Neon",
            Self::GlassOverlay => "Glass Overlay",
            Self::PillNeon => "Pill Neon",
            Self::MinimalGlass => "Minimal Glass",
            Self::CardCompact => "Card Compact",
        }
    }

    pub fn feed_source(self) -> &'static str {
        match self {
            Self::Comic => {
                ":root {
  --layout: ribbon;
  --frame: comic;
  --card-bg: #fff;
  --card-text: #111116;
  --card-padding: 8px;
  --avatar-shape: square;
  --avatar-size: 31px;
  --card-gap: 13px;
  --item-spacing: 8px;
  --font-size: 13px;
  --follow-color: #438200;
}"
            }
            Self::Royal => {
                ":root {
  --layout: ribbon;
  --frame: royal;
  --card-bg: #fffaf1;
  --card-text: #282229;
  --avatar-shape: square;
  --avatar-brackets: true;
  --avatar-size: 32px;
  --card-gap: 16px;
  --card-padding: 10px;
  --item-spacing: 10px;
  --gift-color: #dc8700;
  --sub-color: #dc8700;
  --chat-color: #423e43;
}"
            }
            Self::Signal => {
                ":root {
  --layout: ribbon;
  --frame: signal;
  --card-bg: #06141d;
  --card-text: #edfeff;
  --card-padding: 11px;
  --avatar-shape: circle;
  --avatar-size: 28px;
  --card-gap: 16px;
  --item-spacing: 9px;
  --chat-color: #17eaff;
  --host-color: #ff4653;
  --gift-color: #ff4653;
  --follow-color: #17eaff;
}"
            }
            _ => self.css_source(),
        }
    }

    pub fn css_source(self) -> &'static str {
        match self {
            Self::Comic => include_str!("presets/comic.css"),
            Self::Royal => include_str!("presets/gold.css"),
            Self::Signal => include_str!("presets/cyber.css"),
            Self::TacticalDefault => "",
            Self::PillNeon => {
                ":root {
  --layout: pill;
  --card-gradient: #14243a, #12132a;
  --username-color: #5efae1;
  --message-color: #f1f5ff;
  --avatar-shape: circle;
  --border-width: 1px;
  --chat-color: #19d3c5;
  --card-shadow: soft;
}"
            }
            Self::MinimalGlass => {
                ":root {
  --layout: minimal;
  --card-bg: rgba(14, 22, 37, 0.64);
  --card-radius: 8px 8px 8px 2px;
  --card-padding: 5px;
  --username-color: #a5ccff;
  --message-color: #ffffff;
  --accent-bar: left;
  --accent-bar-width: 2px;
  --chat-color: #8bbcff;
}"
            }
            Self::CardCompact => {
                ":root {
  --layout: compact;
  --card-bg: #1b2431;
  --card-radius: 5px;
  --card-padding: 4px;
  --avatar-shape: rounded;
  --username-color: #ffd887;
  --message-color: #f8fafc;
  --font-size: 12px;
  --item-spacing: 3px;
}"
            }
            Self::MinimalClean => {
                ":root {\n  --card-bg: rgba(18, 22, 30, 0.96);\n  --card-text: #f1f5f9;\n  --card-radius: 8px;\n  --border-width: 1.5px;\n  --inner-border: none;\n  --avatar-brackets: false;\n  --follow-color: #22c55e;\n  --gift-color: #f59e0b;\n  --share-color: #38bdf8;\n  --like-color: #fb7185;\n  --join-color: #64748b;\n  --chat-color: #334155;\n}"
            }
            Self::TikTokNeon => {
                ":root {\n  --card-bg: #0b0e16;\n  --card-text: #f8fafc;\n  --card-radius: 6px;\n  --border-width: 2.2px;\n  --inner-border: none;\n  --avatar-brackets: true;\n  --follow-color: #00f2ea;\n  --gift-color: #facc15;\n  --share-color: #38bdf8;\n  --like-color: #fe2c55;\n  --join-color: #2563eb;\n  --chat-color: #3b4254;\n}"
            }
            Self::GlassOverlay => {
                ":root {\n  --card-bg: rgba(14, 18, 26, 0.62);\n  --card-text: #f8fafc;\n  --card-radius: 10px;\n  --border-width: 1.4px;\n  --inner-border: none;\n  --avatar-brackets: false;\n  --follow-color: #34d399;\n  --gift-color: #fbbf24;\n  --share-color: #38bdf8;\n}"
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeedEventColors {
    pub ribbon_top: [u8; 3],
    pub ribbon_bot: [u8; 3],
    pub ribbon_tail: [u8; 3],
    pub frame_outer: [u8; 3],
    pub frame_corner_dark: [u8; 3],
    pub avatar_bg: [u8; 3],
    pub avatar_fg: [u8; 3],
}

impl FeedEventColors {
    pub fn from_accent(rgb: [u8; 3]) -> Self {
        let scale = |c: u8, f: f32| -> u8 { ((c as f32) * f).round().clamp(0.0, 255.0) as u8 };
        let tint = |c: u8, f: f32| -> u8 {
            ((c as f32) + (255.0 - c as f32) * f)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Self {
            ribbon_top: [tint(rgb[0], 0.14), tint(rgb[1], 0.14), tint(rgb[2], 0.14)],
            ribbon_bot: [
                scale(rgb[0], 0.66),
                scale(rgb[1], 0.66),
                scale(rgb[2], 0.66),
            ],
            ribbon_tail: [
                scale(rgb[0], 0.46),
                scale(rgb[1], 0.46),
                scale(rgb[2], 0.46),
            ],
            frame_outer: rgb,
            frame_corner_dark: [
                scale(rgb[0], 0.58),
                scale(rgb[1], 0.58),
                scale(rgb[2], 0.58),
            ],
            avatar_bg: [
                scale(rgb[0], 0.22).max(14),
                scale(rgb[1], 0.22).max(16),
                scale(rgb[2], 0.22).max(22),
            ],
            avatar_fg: [tint(rgb[0], 0.72), tint(rgb[1], 0.72), tint(rgb[2], 0.72)],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedFrame {
    Plain,
    Comic,
    Royal,
    Signal,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedLayout {
    Ribbon,
    Card,
    Pill,
    Compact,
    Minimal,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvatarShape {
    Auto,
    Circle,
    Rounded,
    Square,
    None,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedShadow {
    None,
    Soft,
    Hard,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccentBar {
    None,
    Left,
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompiledFeedTheme {
    pub frame: FeedFrame,
    pub layout: Option<FeedLayout>,
    pub card_bg: [u8; 4],
    pub card_text: [u8; 4],
    pub inner_border: Option<[u8; 4]>,
    pub corner_radius: [u8; 4],
    pub avatar_shape: AvatarShape,
    pub avatar_px: Option<u8>,
    pub padding: Option<u8>,
    pub gap: Option<u8>,
    pub item_spacing: Option<u8>,
    pub gradient: Option<[[u8; 4]; 2]>,
    pub shadow: FeedShadow,
    pub accent_bar: AccentBar,
    pub accent_width: u8,
    pub username_color: Option<[u8; 4]>,
    pub message_color: Option<[u8; 4]>,
    pub bold: bool,
    pub center: bool,
    pub show_badge: bool,
    pub solid: bool,
    pub border_width: f32,
    pub font_size: f32,
    pub avatar_brackets: bool,
    pub corner_bars: bool,
    pub follow: FeedEventColors,
    pub gift: FeedEventColors,
    pub share: FeedEventColors,
    pub like: FeedEventColors,
    pub join: FeedEventColors,
    pub subscribe: FeedEventColors,
    pub host: FeedEventColors,
    pub chat: FeedEventColors,
    pub chat_follower: FeedEventColors,
}

impl CompiledFeedTheme {
    pub fn default_for(light_cards: bool) -> Self {
        let (card_bg, card_text, inner_border) = if light_cards {
            (
                [244, 246, 249, 255],
                [30, 36, 44, 255],
                Some([186, 158, 108, 255]),
            )
        } else {
            (
                [20, 24, 33, 255],
                [238, 242, 248, 255],
                Some([148, 124, 82, 255]),
            )
        };
        Self {
            card_bg,
            card_text,
            inner_border,
            frame: FeedFrame::Plain,
            layout: None,
            corner_radius: [0; 4],
            avatar_shape: AvatarShape::Auto,
            avatar_px: None,
            padding: None,
            gap: None,
            item_spacing: None,
            gradient: None,
            shadow: FeedShadow::None,
            accent_bar: AccentBar::None,
            accent_width: 4,
            username_color: None,
            message_color: None,
            bold: false,
            center: false,
            show_badge: true,
            solid: true,
            border_width: 2.8,
            font_size: 11.5,
            avatar_brackets: true,
            corner_bars: true,
            follow: FeedEventColors {
                ribbon_top: [146, 212, 34],
                ribbon_bot: [86, 138, 10],
                ribbon_tail: [62, 104, 8],
                frame_outer: [118, 178, 20],
                frame_corner_dark: [76, 122, 12],
                avatar_bg: [28, 48, 20],
                avatar_fg: [224, 252, 168],
            },
            gift: FeedEventColors {
                ribbon_top: [232, 162, 28],
                ribbon_bot: [168, 98, 10],
                ribbon_tail: [124, 70, 6],
                frame_outer: [198, 124, 16],
                frame_corner_dark: [138, 82, 10],
                avatar_bg: [54, 34, 14],
                avatar_fg: [254, 240, 138],
            },
            share: FeedEventColors {
                ribbon_top: [36, 174, 206],
                ribbon_bot: [18, 114, 142],
                ribbon_tail: [12, 82, 106],
                frame_outer: [26, 142, 174],
                frame_corner_dark: [16, 94, 120],
                avatar_bg: [16, 42, 56],
                avatar_fg: [186, 230, 253],
            },
            like: FeedEventColors {
                ribbon_top: [244, 72, 114],
                ribbon_bot: [180, 24, 66],
                ribbon_tail: [132, 16, 48],
                frame_outer: [218, 44, 88],
                frame_corner_dark: [148, 22, 58],
                avatar_bg: [56, 20, 34],
                avatar_fg: [255, 214, 224],
            },
            join: FeedEventColors {
                ribbon_top: [58, 146, 184],
                ribbon_bot: [30, 88, 122],
                ribbon_tail: [20, 62, 88],
                frame_outer: [46, 118, 154],
                frame_corner_dark: [26, 74, 102],
                avatar_bg: [18, 38, 52],
                avatar_fg: [186, 234, 252],
            },
            subscribe: FeedEventColors {
                ribbon_top: [148, 98, 250],
                ribbon_bot: [94, 44, 198],
                ribbon_tail: [66, 28, 148],
                frame_outer: [124, 68, 232],
                frame_corner_dark: [80, 38, 168],
                avatar_bg: [38, 22, 68],
                avatar_fg: [233, 213, 255],
            },
            host: FeedEventColors {
                ribbon_top: [254, 52, 92],
                ribbon_bot: [184, 22, 58],
                ribbon_tail: [134, 14, 42],
                frame_outer: [225, 34, 76],
                frame_corner_dark: [154, 18, 50],
                avatar_bg: [58, 18, 32],
                avatar_fg: [255, 228, 230],
            },
            chat: FeedEventColors {
                ribbon_top: [80, 84, 92],
                ribbon_bot: [44, 47, 54],
                ribbon_tail: [30, 33, 38],
                frame_outer: [64, 67, 74],
                frame_corner_dark: [44, 46, 52],
                avatar_bg: [42, 47, 58],
                avatar_fg: [226, 232, 240],
            },
            chat_follower: FeedEventColors {
                ribbon_top: [138, 198, 30],
                ribbon_bot: [88, 136, 10],
                ribbon_tail: [64, 102, 8],
                frame_outer: [112, 168, 18],
                frame_corner_dark: [76, 118, 12],
                avatar_bg: [30, 48, 22],
                avatar_fg: [217, 249, 157],
            },
        }
    }
}

fn strip_css_comments(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    let mut in_quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            if b == b'\\' {
                if let Some(ch) = raw[i..].chars().next() {
                    out.push(ch);
                    i += ch.len_utf8();
                }
                if i < bytes.len()
                    && let Some(next_ch) = raw[i..].chars().next()
                {
                    out.push(next_ch);
                    i += next_ch.len_utf8();
                }
                continue;
            }
            if b == q {
                in_quote = None;
            }
            if let Some(ch) = raw[i..].chars().next() {
                out.push(ch);
                i += ch.len_utf8();
            } else {
                break;
            }
            continue;
        }
        if b == b'\'' || b == b'"' {
            in_quote = Some(b);
            out.push(b as char);
            i += 1;
            continue;
        }
        if i + 1 < bytes.len() && b == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            let Some(end_rel) = raw[i..].find("*/") else {
                break;
            };
            i += end_rel + 2;
            continue;
        }
        if let Some(ch) = raw[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn strip_important_suffix(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.len() >= 10
        && trimmed.as_bytes()[trimmed.len() - 10..].eq_ignore_ascii_case(b"!important")
    {
        trimmed[..trimmed.len() - 10].trim()
    } else {
        trimmed
    }
}

pub fn parse_css_color_rgba(raw: &str) -> Option<[u8; 4]> {
    let s = strip_important_suffix(raw);
    if s.eq_ignore_ascii_case("transparent") {
        return Some([0, 0, 0, 0]);
    }
    match s.to_ascii_lowercase().as_str() {
        "black" => return Some([0, 0, 0, 255]),
        "white" => return Some([255, 255, 255, 255]),
        "red" => return Some([255, 0, 0, 255]),
        "green" => return Some([0, 128, 0, 255]),
        "lime" => return Some([0, 255, 0, 255]),
        "blue" => return Some([0, 0, 255, 255]),
        "yellow" => return Some([255, 255, 0, 255]),
        "cyan" | "aqua" => return Some([0, 255, 255, 255]),
        "magenta" | "fuchsia" => return Some([255, 0, 255, 255]),
        "orange" => return Some([255, 165, 0, 255]),
        "purple" => return Some([128, 0, 128, 255]),
        "pink" => return Some([255, 192, 203, 255]),
        "gray" | "grey" => return Some([128, 128, 128, 255]),
        "gold" => return Some([255, 215, 0, 255]),
        "silver" => return Some([192, 192, 192, 255]),
        "navy" => return Some([0, 0, 128, 255]),
        "teal" => return Some([0, 128, 128, 255]),
        "maroon" => return Some([128, 0, 0, 255]),
        "olive" => return Some([128, 128, 0, 255]),
        _ => {}
    }
    if let Some(hex) = s.strip_prefix('#') {
        let hex = hex.trim();
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        return match hex.len() {
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                Some([r, g, b, 255])
            }
            4 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                let a = u8::from_str_radix(&hex[3..4], 16).ok()? * 17;
                Some([r, g, b, a])
            }
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                Some([r, g, b, 255])
            }
            8 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
                Some([r, g, b, a])
            }
            _ => None,
        };
    }
    let low = s.to_ascii_lowercase();
    let inner = low
        .strip_prefix("rgba(")
        .or_else(|| low.strip_prefix("rgb("))
        .and_then(|rest| rest.strip_suffix(')'))?;
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if !(3..=4).contains(&parts.len()) {
        return None;
    }
    let parse_chan = |p: &str| -> Option<u8> {
        if let Some(pct) = p.strip_suffix('%') {
            let v: f32 = pct.trim().parse().ok()?;
            Some((v.clamp(0.0, 100.0) * 2.55).round() as u8)
        } else {
            let v: f32 = p.parse().ok()?;
            Some(v.round().clamp(0.0, 255.0) as u8)
        }
    };
    let r = parse_chan(parts[0])?;
    let g = parse_chan(parts[1])?;
    let b = parse_chan(parts[2])?;
    let a = if let Some(ap) = parts.get(3) {
        if let Some(pct) = ap.strip_suffix('%') {
            let v: f32 = pct.trim().parse().ok()?;
            (v.clamp(0.0, 100.0) * 2.55).round() as u8
        } else {
            let v: f32 = ap.parse().ok()?;
            if v <= 1.0 {
                (v.clamp(0.0, 1.0) * 255.0).round() as u8
            } else {
                v.round().clamp(0.0, 255.0) as u8
            }
        }
    } else {
        255
    };
    Some([r, g, b, a])
}

fn parse_css_px(raw: &str) -> Option<f32> {
    let s = strip_important_suffix(raw);
    let num = if s.len() >= 2 && s.as_bytes()[s.len() - 2..].eq_ignore_ascii_case(b"px") {
        s[..s.len() - 2].trim()
    } else {
        s
    };
    num.parse::<f32>().ok().filter(|px| px.is_finite())
}

fn parse_css_bool(raw: &str) -> Option<bool> {
    match strip_important_suffix(raw).to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "show" | "on" => Some(true),
        "false" | "0" | "no" | "none" | "hide" | "off" | "hidden" => Some(false),
        _ => None,
    }
}

fn split_top_level_css(input: &str, sep: u8) -> Vec<&str> {
    let mut parts = Vec::new();
    let bytes = input.as_bytes();
    let mut start = 0;
    let mut i = 0;
    let mut in_quote: Option<u8> = None;
    let mut paren_depth = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            if b == b'\\' {
                i = (i + 2).min(bytes.len());
                continue;
            }
            if b == q {
                in_quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' | b'"' => in_quote = Some(b),
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            _ if b == sep && paren_depth == 0 => {
                parts.push(&input[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(&input[start..]);
    parts
}

fn split_first_top_level_colon(input: &str) -> Option<(&str, &str)> {
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut in_quote: Option<u8> = None;
    let mut paren_depth = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            if b == b'\\' {
                i = (i + 2).min(bytes.len());
                continue;
            }
            if b == q {
                in_quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' | b'"' => in_quote = Some(b),
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b':' if paren_depth == 0 => {
                return Some((&input[..i], &input[i + 1..]));
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn split_css_whitespace_tokens(raw: &str) -> Vec<&str> {
    let s = strip_important_suffix(raw);
    let bytes = s.as_bytes();
    let mut tokens = Vec::new();
    let mut start: Option<usize> = None;
    let mut i = 0;
    let mut in_quote: Option<u8> = None;
    let mut paren_depth = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            if b == b'\\' {
                i = (i + 2).min(bytes.len());
                continue;
            }
            if b == q {
                in_quote = None;
            }
            i += 1;
            continue;
        }
        if b.is_ascii_whitespace() && paren_depth == 0 {
            if let Some(st) = start.take() {
                tokens.push(&s[st..i]);
            }
            i += 1;
            continue;
        }
        if start.is_none() {
            start = Some(i);
        }
        match b {
            b'\'' | b'"' => in_quote = Some(b),
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            _ => {}
        }
        i += 1;
    }
    if let Some(st) = start {
        tokens.push(&s[st..]);
    }
    tokens
}

fn is_css_border_style_keyword(tok: &str) -> bool {
    matches!(
        tok.to_ascii_lowercase().as_str(),
        "none"
            | "hidden"
            | "solid"
            | "dashed"
            | "dotted"
            | "double"
            | "groove"
            | "ridge"
            | "inset"
            | "outset"
    )
}

fn parse_css_border_shorthand(raw: &str) -> Option<(Option<f32>, Option<[u8; 4]>)> {
    let tokens = split_css_whitespace_tokens(raw);
    if tokens.is_empty() {
        return None;
    }
    let mut width_px: Option<f32> = None;
    let mut color_rgba: Option<[u8; 4]> = None;
    let mut recognized = false;
    for tok in tokens {
        let low = tok.to_ascii_lowercase();
        if low == "none" || low == "hidden" {
            width_px = Some(0.0);
            recognized = true;
        } else if is_css_border_style_keyword(&low) {
            recognized = true;
        } else if (low.ends_with("px") || low == "0")
            && let Some(px) = parse_css_px(tok)
        {
            width_px = Some(px);
            recognized = true;
        } else if let Some(c) = parse_css_color_rgba(tok) {
            color_rgba = Some(c);
            recognized = true;
        } else if low.starts_with("var(") {
            recognized = true;
        } else {
            return None;
        }
    }
    recognized.then_some((width_px, color_rgba))
}

const ACCENT_FOLLOW: u8 = 1 << 0;
const ACCENT_GIFT: u8 = 1 << 1;
const ACCENT_SHARE: u8 = 1 << 2;
const ACCENT_LIKE: u8 = 1 << 3;
const ACCENT_JOIN: u8 = 1 << 4;
const ACCENT_SUB: u8 = 1 << 5;
const ACCENT_HOST: u8 = 1 << 6;
const ACCENT_CHAT: u8 = 1 << 7;

#[derive(Default)]
struct ThemeCompileFlags {
    explicit_card_bg: bool,
    explicit_card_text: bool,
    explicit_accents: u8,
}

fn is_pseudo_element_selector(sc: &str) -> bool {
    sc.contains("::") || sc.ends_with(":before") || sc.ends_with(":after")
}

fn is_page_backdrop_selector(sc: &str) -> bool {
    matches!(sc, "html" | "body" | ".alert-body" | ".alert-root")
}

fn is_card_surface_selector(sc: &str) -> bool {
    sc == ":root"
        || sc == ".card"
        || sc == ".alert-card"
        || sc == ".alert-box"
        || sc.ends_with(" .card")
        || sc.ends_with(" .alert-card")
        || sc.starts_with(".card.")
        || sc.starts_with(".alert-card.")
}

fn is_message_text_selector(sc: &str) -> bool {
    sc == ".message"
        || sc == ".alert-message"
        || sc.ends_with(" .message")
        || sc.ends_with(" .alert-message")
}

fn selector_has_class_token(sc: &str, class_with_dot: &str) -> bool {
    let mut rest = sc;
    while let Some(idx) = rest.find(class_with_dot) {
        let after = idx + class_with_dot.len();
        let next_is_ident = rest
            .as_bytes()
            .get(after)
            .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_');
        if !next_is_ident {
            return true;
        }
        rest = &rest[idx + 1..];
    }
    false
}

fn apply_fallback_border_accent(
    theme: &mut CompiledFeedTheme,
    flags: &ThemeCompileFlags,
    rgb: [u8; 3],
) {
    let pal = FeedEventColors::from_accent(rgb);
    if flags.explicit_accents & ACCENT_FOLLOW == 0 {
        theme.follow = pal;
        theme.chat_follower = pal;
    }
    if flags.explicit_accents & ACCENT_GIFT == 0 {
        theme.gift = pal;
    }
    if flags.explicit_accents & ACCENT_SHARE == 0 {
        theme.share = pal;
    }
    if flags.explicit_accents & ACCENT_LIKE == 0 {
        theme.like = pal;
    }
    if flags.explicit_accents & ACCENT_JOIN == 0 {
        theme.join = pal;
    }
    if flags.explicit_accents & ACCENT_SUB == 0 {
        theme.subscribe = pal;
    }
    if flags.explicit_accents & ACCENT_HOST == 0 {
        theme.host = pal;
    }
    if flags.explicit_accents & ACCENT_CHAT == 0 {
        theme.chat = pal;
    }
}

// Shared by the strict dock editor and the tolerant theme compiler.
fn apply_feed_variable(
    theme: &mut CompiledFeedTheme,
    key: &str,
    val: &str,
) -> Result<bool, &'static str> {
    let val = strip_important_suffix(val);
    let value = val.to_ascii_lowercase();
    let px = |v: &str, min: f32, max: f32| {
        parse_css_px(v)
            .map(|n| n.round().clamp(min, max) as u8)
            .ok_or("Expected a finite pixel size.")
    };
    let color = |v: &str| parse_css_color_rgba(v).ok_or("Expected a CSS color.");
    match key {
        "--frame" => {
            theme.frame = match value.as_str() {
                "comic" => FeedFrame::Comic,
                "royal" => FeedFrame::Royal,
                "signal" => FeedFrame::Signal,
                "plain" => FeedFrame::Plain,
                _ => return Err("Use comic, royal, signal or plain."),
            }
        }
        "--layout" => {
            theme.layout = Some(match value.as_str() {
                "ribbon" => FeedLayout::Ribbon,
                "card" => FeedLayout::Card,
                "pill" => FeedLayout::Pill,
                "compact" => FeedLayout::Compact,
                "minimal" => FeedLayout::Minimal,
                _ => return Err("Use ribbon, card, pill, compact or minimal."),
            })
        }
        "--card-radius" => {
            let mut radii = [0; 4];
            let mut count = 0;
            for x in val.split_whitespace() {
                if count >= 4 {
                    return Err("Use one to four radii.");
                }
                radii[count] = px(x, 0., 28.)?;
                count += 1;
            }
            let [a, b, c, d] = radii;
            theme.corner_radius = match count {
                1 => [a; 4],
                2 => [a, b, a, b],
                3 => [a, b, c, b],
                4 => [a, b, c, d],
                _ => return Err("Expected a radius."),
            };
            if theme.corner_radius.iter().any(|&r| r >= 4) {
                theme.corner_bars = false;
            }
        }
        "--avatar-shape" => match value.as_str() {
            "auto" => theme.avatar_shape = AvatarShape::Auto,
            "circle" => theme.avatar_shape = AvatarShape::Circle,
            "rounded" => theme.avatar_shape = AvatarShape::Rounded,
            "square" => theme.avatar_shape = AvatarShape::Square,
            "none" => theme.avatar_shape = AvatarShape::None,
            _ => return Err("Invalid avatar_shape value."),
        },
        "--avatar-size" => theme.avatar_px = Some(px(val, 18., 96.)?),
        "--card-padding" => theme.padding = Some(px(val, 0., 32.)?),
        "--card-gap" => theme.gap = Some(px(val, 0., 32.)?),
        "--item-spacing" => theme.item_spacing = Some(px(val, 0., 40.)?),
        "--card-gradient" => {
            let colors = split_top_level_css(val, b',');
            let [a, b] = colors.as_slice() else {
                return Err("Use two colors separated by a comma.");
            };
            theme.gradient = Some([color(a)?, color(b)?]);
        }
        "--card-shadow" => match value.as_str() {
            "none" => theme.shadow = FeedShadow::None,
            "soft" => theme.shadow = FeedShadow::Soft,
            "hard" => theme.shadow = FeedShadow::Hard,
            _ => return Err("Invalid shadow value."),
        },
        "--accent-bar" => match value.as_str() {
            "none" => theme.accent_bar = AccentBar::None,
            "left" => theme.accent_bar = AccentBar::Left,
            "top" => theme.accent_bar = AccentBar::Top,
            "bottom" => theme.accent_bar = AccentBar::Bottom,
            _ => return Err("Invalid accent_bar value."),
        },
        "--accent-bar-width" => theme.accent_width = px(val, 1., 12.)?,
        "--username-color" => theme.username_color = Some(color(val)?),
        "--message-color" => theme.message_color = Some(color(val)?),
        "--font-weight" => {
            theme.bold = match value.as_str() {
                "normal" => false,
                "bold" => true,
                _ => return Err("Use normal or bold."),
            }
        }
        "--text-align" => {
            theme.center = match value.as_str() {
                "left" => false,
                "center" => true,
                _ => return Err("Use left or center."),
            }
        }
        "--show-badge" => {
            theme.show_badge = match value.as_str() {
                "true" => true,
                "false" => false,
                _ => return Err("Use true or false."),
            }
        }
        "--border-style" => {
            theme.solid = match value.as_str() {
                "solid" => true,
                "none" => false,
                _ => return Err("Use solid or none."),
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn apply_css_decl_tracked(
    theme: &mut CompiledFeedTheme,
    flags: &mut ThemeCompileFlags,
    scope: &str,
    prop: &str,
    val: &str,
) {
    let key = prop.trim().to_ascii_lowercase();
    let val = val.trim();
    if key.is_empty() || val.is_empty() {
        return;
    }
    let sc = scope.trim().to_ascii_lowercase();
    if is_pseudo_element_selector(&sc) {
        return;
    }

    let set_accent =
        |dst: &mut FeedEventColors, mask: u8, flags: &mut ThemeCompileFlags, rgba: [u8; 4]| {
            if rgba[3] > 0 {
                *dst = FeedEventColors::from_accent([rgba[0], rgba[1], rgba[2]]);
                flags.explicit_accents |= mask;
            }
        };

    // Event-scoped rules (.follow, .alert-card.follow, .gift, .share, .like, .join, .sub, .host, .chat)
    let event_target: Option<u8> = if selector_has_class_token(&sc, ".follow") {
        Some(ACCENT_FOLLOW)
    } else if selector_has_class_token(&sc, ".gift") {
        Some(ACCENT_GIFT)
    } else if selector_has_class_token(&sc, ".share") {
        Some(ACCENT_SHARE)
    } else if selector_has_class_token(&sc, ".like") {
        Some(ACCENT_LIKE)
    } else if selector_has_class_token(&sc, ".join") {
        Some(ACCENT_JOIN)
    } else if selector_has_class_token(&sc, ".sub") || selector_has_class_token(&sc, ".subscribe") {
        Some(ACCENT_SUB)
    } else if selector_has_class_token(&sc, ".host") {
        Some(ACCENT_HOST)
    } else if selector_has_class_token(&sc, ".chat") {
        Some(ACCENT_CHAT)
    } else {
        None
    };

    if let Some(mask) = event_target {
        let apply_event_rgba =
            |theme: &mut CompiledFeedTheme, flags: &mut ThemeCompileFlags, c: [u8; 4]| match mask {
                ACCENT_FOLLOW => {
                    set_accent(&mut theme.follow, ACCENT_FOLLOW, flags, c);
                    if c[3] > 0 {
                        theme.chat_follower = FeedEventColors::from_accent([c[0], c[1], c[2]]);
                    }
                }
                ACCENT_GIFT => set_accent(&mut theme.gift, ACCENT_GIFT, flags, c),
                ACCENT_SHARE => set_accent(&mut theme.share, ACCENT_SHARE, flags, c),
                ACCENT_LIKE => set_accent(&mut theme.like, ACCENT_LIKE, flags, c),
                ACCENT_JOIN => set_accent(&mut theme.join, ACCENT_JOIN, flags, c),
                ACCENT_SUB => set_accent(&mut theme.subscribe, ACCENT_SUB, flags, c),
                ACCENT_HOST => set_accent(&mut theme.host, ACCENT_HOST, flags, c),
                ACCENT_CHAT => set_accent(&mut theme.chat, ACCENT_CHAT, flags, c),
                _ => {}
            };

        match key.as_str() {
            "color" | "border-color" | "border-left-color" | "background" | "background-color"
            | "accent-color" | "--accent-color" | "--accent" => {
                if let Some(c) = parse_css_color_rgba(val) {
                    apply_event_rgba(theme, flags, c);
                }
                return;
            }
            "border" | "border-left" => {
                if let Some((w_opt, c_opt)) = parse_css_border_shorthand(val) {
                    if let Some(px) = w_opt
                        && is_card_surface_selector(&sc)
                    {
                        theme.border_width = px.clamp(0.0, 8.0);
                    }
                    if let Some(c) = c_opt {
                        apply_event_rgba(theme, flags, c);
                    }
                }
                return;
            }
            _ if !is_card_surface_selector(&sc) => return,
            _ => {}
        }
    }

    // Custom properties (`--*`)
    if key.starts_with("--") {
        if apply_feed_variable(theme, &key, val).unwrap_or(false) {
            return;
        }
        match key.as_str() {
            "--card-bg" => {
                if let Some(c) = parse_css_color_rgba(val) {
                    theme.card_bg = c;
                    flags.explicit_card_bg = true;
                }
            }
            "--card-text" => {
                if let Some(c) = parse_css_color_rgba(val) {
                    theme.card_text = c;
                    flags.explicit_card_text = true;
                }
            }
            "--border-width" => {
                if let Some(px) = parse_css_px(val) {
                    theme.border_width = px.clamp(0.0, 8.0);
                }
            }
            "--inner-border" => {
                if parse_css_bool(val) == Some(false) {
                    theme.inner_border = None;
                } else if let Some(c) = parse_css_color_rgba(val) {
                    theme.inner_border = if c[3] == 0 { None } else { Some(c) };
                }
            }
            "--avatar-brackets" => {
                if let Some(b) = parse_css_bool(val) {
                    theme.avatar_brackets = b;
                }
            }
            "--corner-bars" => {
                if let Some(b) = parse_css_bool(val) {
                    theme.corner_bars = b;
                }
            }
            "--font-size" => {
                if let Some(px) = parse_css_px(val) {
                    theme.font_size = px.clamp(9.0, 18.0);
                }
            }
            "--follow-color" => {
                if let Some(c) = parse_css_color_rgba(val) {
                    set_accent(&mut theme.follow, ACCENT_FOLLOW, flags, c);
                    if c[3] > 0 {
                        theme.chat_follower = FeedEventColors::from_accent([c[0], c[1], c[2]]);
                    }
                }
            }
            "--gift-color" => {
                if let Some(c) = parse_css_color_rgba(val) {
                    set_accent(&mut theme.gift, ACCENT_GIFT, flags, c);
                }
            }
            "--share-color" => {
                if let Some(c) = parse_css_color_rgba(val) {
                    set_accent(&mut theme.share, ACCENT_SHARE, flags, c);
                }
            }
            "--like-color" => {
                if let Some(c) = parse_css_color_rgba(val) {
                    set_accent(&mut theme.like, ACCENT_LIKE, flags, c);
                }
            }
            "--join-color" => {
                if let Some(c) = parse_css_color_rgba(val) {
                    set_accent(&mut theme.join, ACCENT_JOIN, flags, c);
                }
            }
            "--sub-color" => {
                if let Some(c) = parse_css_color_rgba(val) {
                    set_accent(&mut theme.subscribe, ACCENT_SUB, flags, c);
                }
            }
            "--host-color" => {
                if let Some(c) = parse_css_color_rgba(val) {
                    set_accent(&mut theme.host, ACCENT_HOST, flags, c);
                }
            }
            "--chat-color" => {
                if let Some(c) = parse_css_color_rgba(val) {
                    set_accent(&mut theme.chat, ACCENT_CHAT, flags, c);
                }
            }
            _ => {}
        }
        return;
    }

    let on_card = is_card_surface_selector(&sc);
    let on_page = is_page_backdrop_selector(&sc);
    let on_message = is_message_text_selector(&sc);
    if !on_card && !on_page && !on_message {
        return;
    }

    match key.as_str() {
        "background" | "background-color" => {
            if on_card {
                if let Some(c) = parse_css_color_rgba(val) {
                    theme.card_bg = c;
                    flags.explicit_card_bg = true;
                }
            } else if on_page
                && !flags.explicit_card_bg
                && let Some(c) = parse_css_color_rgba(val)
                && c[3] > 0
            {
                theme.card_bg = c;
            }
        }
        "color" => {
            if on_card || on_message {
                if let Some(c) = parse_css_color_rgba(val) {
                    theme.card_text = c;
                    flags.explicit_card_text = true;
                }
            } else if on_page
                && !flags.explicit_card_text
                && let Some(c) = parse_css_color_rgba(val)
            {
                theme.card_text = c;
            }
        }
        "border-radius" if on_card || on_page => {
            if let Some(px) = parse_css_px(val) {
                theme.corner_radius = [px.round().clamp(0.0, 28.0) as u8; 4];
                if theme.corner_radius[0] >= 4 {
                    theme.corner_bars = false;
                }
            }
        }
        "border-width" | "border-left-width" if on_card || on_page => {
            if let Some(px) = parse_css_px(val) {
                theme.border_width = px.clamp(0.0, 8.0);
            }
        }
        "border" | "border-left" if on_card || on_page => {
            if let Some((w_opt, c_opt)) = parse_css_border_shorthand(val) {
                if let Some(px) = w_opt {
                    theme.border_width = px.clamp(0.0, 8.0);
                }
                if let Some(c) = c_opt
                    && c[3] > 0
                {
                    apply_fallback_border_accent(theme, flags, [c[0], c[1], c[2]]);
                }
            }
        }
        "border-color" | "border-left-color" if on_card || on_page => {
            if let Some(c) = parse_css_color_rgba(val)
                && c[3] > 0
            {
                apply_fallback_border_accent(theme, flags, [c[0], c[1], c[2]]);
            }
        }
        "font-size" => {
            if let Some(px) = parse_css_px(val) {
                theme.font_size = px.clamp(9.0, 18.0);
            }
        }
        _ => {}
    }
}

/// Compiles user CSS rules / custom properties into a flat native `CompiledFeedTheme` struct
/// (0 MB Chromium overhead, parsed only when CSS text changes).
pub fn compile_feed_theme_css(raw_css: &str, light_cards: bool) -> CompiledFeedTheme {
    let mut theme = CompiledFeedTheme::default_for(light_cards);
    let cleaned = strip_css_comments(raw_css);
    if cleaned.trim().is_empty() {
        return theme;
    }

    // Unlock custom CSS from forced RPG tactical decorations unless explicitly requested
    // via `--corner-bars: true`, `--avatar-brackets: true`, or `--inner-border: <color>`.
    theme.corner_bars = false;
    theme.avatar_brackets = false;
    theme.inner_border = None;

    let mut flags = ThemeCompileFlags::default();
    // Preserve the permissive Alert Box editor, including partially typed rules.
    let _ = css_declarations_with_mode(&cleaned, false, &mut |scope, key, value| {
        apply_css_decl_tracked(&mut theme, &mut flags, scope, key, value);
        Ok(())
    });

    if flags.explicit_card_bg && !flags.explicit_card_text && theme.card_bg[3] >= 128 {
        let lum = (theme.card_bg[0] as u32 * 299
            + theme.card_bg[1] as u32 * 587
            + theme.card_bg[2] as u32 * 114)
            / 1000;
        if !light_cards && lum >= 180 {
            theme.card_text = [30, 36, 44, 255];
        } else if light_cards && lum <= 75 {
            theme.card_text = [238, 242, 248, 255];
        }
    }

    theme
}

fn validate_css_braces_and_quotes(css: &str) -> Result<(), &'static str> {
    let bytes = css.as_bytes();
    let mut i = 0;
    let mut in_quote: Option<u8> = None;
    let mut brace_depth: i32 = 0;
    let mut paren_depth: i32 = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            if b == b'\\' {
                i = (i + 2).min(bytes.len());
                continue;
            }
            if b == q {
                in_quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' | b'"' => in_quote = Some(b),
            b'(' => paren_depth += 1,
            b')' => {
                paren_depth -= 1;
                if paren_depth < 0 {
                    return Err("Check opening and closing parentheses.");
                }
            }
            b'{' => brace_depth += 1,
            b'}' => {
                brace_depth -= 1;
                if brace_depth < 0 {
                    return Err("Check opening and closing braces.");
                }
            }
            _ => {}
        }
        i += 1;
    }
    if in_quote.is_some() {
        return Err("Check unclosed quotes.");
    }
    if paren_depth != 0 {
        return Err("Check opening and closing parentheses.");
    }
    if brace_depth != 0 {
        return Err("Check opening and closing braces.");
    }
    Ok(())
}

fn is_skippable_at_statement(stmt_low: &str) -> bool {
    stmt_low.starts_with("@import")
        || stmt_low.starts_with("@charset")
        || stmt_low.starts_with("@namespace")
        || stmt_low.starts_with("@layer")
}

fn is_skippable_at_block(prelude_low: &str) -> bool {
    prelude_low.starts_with("@keyframes")
        || prelude_low.starts_with("@-webkit-keyframes")
        || prelude_low.starts_with("@-moz-keyframes")
        || prelude_low.starts_with("@-o-keyframes")
        || prelude_low.starts_with("@font-face")
        || prelude_low.starts_with("@property")
        || prelude_low.starts_with("@counter-style")
        || prelude_low.starts_with("@page")
}

fn is_recursive_at_block(prelude_low: &str) -> bool {
    prelude_low.starts_with("@media")
        || prelude_low.starts_with("@supports")
        || prelude_low.starts_with("@container")
        || prelude_low.starts_with("@layer")
}

fn emit_declaration_block<F>(selector: &str, block: &str, apply: &mut F) -> Result<(), &'static str>
where
    F: FnMut(&str, &str, &str) -> Result<(), &'static str>,
{
    let scopes: Vec<&str> = split_top_level_css(selector, b',')
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if scopes.is_empty() {
        return Ok(());
    }
    for raw_decl in split_top_level_css(block, b';') {
        let decl = raw_decl.trim();
        if decl.is_empty() {
            continue;
        }
        let (key, value) = split_first_top_level_colon(decl).unwrap_or((decl, ""));
        for scope in &scopes {
            apply(scope, key.trim(), value.trim())?;
        }
    }
    Ok(())
}

fn css_declarations_with_mode<F>(css: &str, strict: bool, apply: &mut F) -> Result<(), &'static str>
where
    F: FnMut(&str, &str, &str) -> Result<(), &'static str>,
{
    let bytes = css.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() {
        while pos < bytes.len() && (bytes[pos].is_ascii_whitespace() || bytes[pos] == b';') {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }

        // Scan forward respecting quotes and `(...)` to find the next top-level `;`, `{`, or `}`.
        let mut i = pos;
        let mut in_quote: Option<u8> = None;
        let mut paren_depth = 0usize;
        let mut delim: Option<(usize, u8)> = None;
        while i < bytes.len() {
            let b = bytes[i];
            if let Some(q) = in_quote {
                if b == b'\\' {
                    i = (i + 2).min(bytes.len());
                    continue;
                }
                if b == q {
                    in_quote = None;
                }
                i += 1;
                continue;
            }
            match b {
                b'\'' | b'"' => in_quote = Some(b),
                b'(' => paren_depth += 1,
                b')' => paren_depth = paren_depth.saturating_sub(1),
                b';' | b'{' | b'}' if paren_depth == 0 => {
                    delim = Some((i, b));
                    break;
                }
                _ => {}
            }
            i += 1;
        }

        match delim {
            Some((d_pos, b'}')) => {
                if strict {
                    return Err("Check opening and closing braces.");
                }
                let stray = css[pos..d_pos].trim();
                if !stray.is_empty() && split_first_top_level_colon(stray).is_some() {
                    emit_declaration_block(":root", stray, apply)?;
                }
                pos = d_pos + 1;
            }
            Some((semi_pos, b';')) => {
                let stmt = css[pos..semi_pos].trim();
                pos = semi_pos + 1;
                if stmt.is_empty() {
                    continue;
                }
                let stmt_low = stmt.to_ascii_lowercase();
                if is_skippable_at_statement(&stmt_low) {
                    continue;
                }
                if stmt_low.starts_with('@') {
                    if strict {
                        return Err("Unsupported rule. See CSS help for supported selectors.");
                    }
                    continue;
                }
                emit_declaration_block(":root", stmt, apply)?;
            }
            None => {
                let stmt = css[pos..].trim();
                pos = bytes.len();
                if stmt.is_empty() {
                    break;
                }
                let stmt_low = stmt.to_ascii_lowercase();
                if is_skippable_at_statement(&stmt_low) {
                    break;
                }
                if stmt_low.starts_with('@') {
                    if strict {
                        return Err("Unsupported rule. See CSS help for supported selectors.");
                    }
                    break;
                }
                emit_declaration_block(":root", stmt, apply)?;
            }
            Some((open_pos, b'{')) => {
                let prelude = css[pos..open_pos].trim();
                // Find the balanced closing `}` matching `open_pos`.
                let mut j = open_pos + 1;
                let mut q_state: Option<u8> = None;
                let mut depth = 1usize;
                let mut close_pos: Option<usize> = None;
                while j < bytes.len() {
                    let b = bytes[j];
                    if let Some(q) = q_state {
                        if b == b'\\' {
                            j = (j + 2).min(bytes.len());
                            continue;
                        }
                        if b == q {
                            q_state = None;
                        }
                        j += 1;
                        continue;
                    }
                    match b {
                        b'\'' | b'"' => q_state = Some(b),
                        b'{' => depth += 1,
                        b'}' => {
                            depth -= 1;
                            if depth == 0 {
                                close_pos = Some(j);
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }

                let block = match close_pos {
                    Some(c_pos) => {
                        pos = c_pos + 1;
                        &css[open_pos + 1..c_pos]
                    }
                    None => {
                        if strict {
                            return Err("Check opening and closing braces.");
                        }
                        pos = bytes.len();
                        &css[open_pos + 1..]
                    }
                };

                if prelude.is_empty() {
                    if strict {
                        return Err("Expected a CSS rule.");
                    }
                    continue;
                }
                let prelude_low = prelude.to_ascii_lowercase();
                if is_skippable_at_block(&prelude_low) {
                    continue;
                }
                if is_recursive_at_block(&prelude_low) {
                    css_declarations_with_mode(block, strict, apply)?;
                    continue;
                }
                if prelude_low.starts_with('@') {
                    if strict {
                        return Err("Unsupported rule. See CSS help for supported selectors.");
                    }
                    continue;
                }
                emit_declaration_block(prelude, block, apply)?;
            }
            Some((_, _)) => unreachable!(),
        }
    }
    Ok(())
}

fn css_declarations(
    css: &str,
    mut apply: impl FnMut(&str, &str, &str) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    css_declarations_with_mode(css, true, &mut apply)
}

/// Editor-only styling. Alert Box keeps its own CSS and original themed defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiveFeedStyle {
    pub card: CompiledFeedTheme,
    pub ribbon: bool,
    pub username: Option<[u8; 4]>,
    pub avatar_size: f32,
}

impl LiveFeedStyle {
    pub const HUD_CSS: &'static str = ":root {
  --ribbon: true;
  --inner-border: #947c52;
  --avatar-brackets: true;
  --corner-bars: true;
}
.card {
  background: #141821;
  color: #eef2f8;
  border-width: 3px;
  font-size: 12px;
}
.avatar { width: 30px; }
.username { color: #fff; }
.join { border-color: #2e769a; }";

    pub fn standard(light: bool) -> Self {
        let mut card = CompiledFeedTheme::default_for(light);
        card.card_bg = [0; 4];
        card.inner_border = None;
        card.border_width = 0.0;
        card.avatar_brackets = false;
        card.corner_bars = false;
        card.font_size = 12.5;
        Self {
            card,
            ribbon: false,
            username: None,
            avatar_size: 26.0,
        }
    }

    pub fn compile(css: &str, light: bool) -> Result<Self, &'static str> {
        let mut style = Self::standard(light);
        let mut explicit_avatar = false;
        if css.trim().is_empty() {
            return Ok(style);
        }
        let cleaned = strip_css_comments(css);
        validate_css_braces_and_quotes(&cleaned)?;
        let mut flags = ThemeCompileFlags::default();
        css_declarations(&cleaned, |selector, key, value| {
            let value = strip_important_suffix(value);
            let key_low = key.trim().to_ascii_lowercase();
            let sel_low = selector.trim().to_ascii_lowercase();
            let color =
                || parse_css_color_rgba(value).ok_or("Use hex, rgb(), rgba() or transparent.");
            let px = || parse_css_px(value).ok_or("Expected a size in px.");
            let boolean = || parse_css_bool(value).ok_or("Expected true or false.");
            explicit_avatar |=
                sel_low == ".avatar" && matches!(key_low.as_str(), "width" | "display");
            match (sel_low.as_str(), key_low.as_str()) {
                (".username", "color") => {
                    style.username = Some(color()?);
                    style.card.username_color = None;
                }
                (".message", "color") => {
                    style.card.message_color = None;
                    style.card.card_text = color()?;
                }
                (".avatar", "width") => {
                    style.card.avatar_px = None;
                    style.avatar_size = px()?.clamp(0.0, 96.0);
                }
                (".avatar", "display") if value.eq_ignore_ascii_case("none") => {
                    style.card.avatar_px = None;
                    style.avatar_size = 0.0;
                }
                (".ribbon", "display") => {
                    style.ribbon = !value.eq_ignore_ascii_case("none");
                }
                (".message", "font-size") | (":root" | ".card", _) => {
                    if apply_feed_variable(&mut style.card, &key_low, value)? {
                        return Ok(());
                    }
                    match key_low.as_str() {
                        "--ribbon" => {
                            style.ribbon = boolean()?;
                            return Ok(());
                        }
                        "--corner-bars" | "--avatar-brackets" => {
                            boolean()?;
                        }
                        "border-radius" | "--border-width" | "border-width"
                        | "border-left-width" | "--font-size" | "font-size" => {
                            px()?;
                        }
                        "border" | "border-left" => {
                            parse_css_border_shorthand(value)
                                .ok_or("Expected border shorthand (e.g. 2px solid #d4af37).")?;
                        }
                        "--inner-border" if value.eq_ignore_ascii_case("none") => {}
                        "--inner-border" | "--card-bg" | "background" | "background-color"
                        | "--card-text" | "color" | "border-color" | "border-left-color"
                        | "--join-color" | "--chat-color" | "--host-color" | "--gift-color"
                        | "--follow-color" | "--sub-color" | "--share-color" | "--like-color" => {
                            color()?;
                        }
                        // Allow any extra standard CSS property (padding, gap, margin, flex, shadow, etc.)
                        _ => return Ok(()),
                    }
                    apply_css_decl_tracked(&mut style.card, &mut flags, &sel_low, &key_low, value);
                }
                (
                    ".join" | ".follow" | ".chat" | ".gift" | ".like" | ".share" | ".host" | ".sub",
                    "border-color" | "border-left-color" | "accent-color",
                ) => {
                    color()?;
                    let var_key = format!("--{}-color", &sel_low[1..]);
                    apply_css_decl_tracked(&mut style.card, &mut flags, ":root", &var_key, value);
                }
                (
                    ".join" | ".follow" | ".chat" | ".gift" | ".like" | ".share" | ".host" | ".sub",
                    "border" | "border-left",
                ) => {
                    let (_, c_opt) = parse_css_border_shorthand(value)
                        .ok_or("Expected border shorthand (e.g. 2px solid #d4af37).")?;
                    if let Some(c) = c_opt {
                        let hex = format!("#{:02x}{:02x}{:02x}{:02x}", c[0], c[1], c[2], c[3]);
                        let var_key = format!("--{}-color", &sel_low[1..]);
                        apply_css_decl_tracked(
                            &mut style.card,
                            &mut flags,
                            ":root",
                            &var_key,
                            &hex,
                        );
                    }
                }
                // Allow custom user selectors/layout rules without locking the editor to `.card` only.
                _ => {
                    apply_css_decl_tracked(&mut style.card, &mut flags, &sel_low, &key_low, value);
                }
            }
            Ok(())
        })?;
        // An omitted layout keeps the existing Standard / --ribbon behavior.
        if let Some(layout) = style.card.layout {
            style.ribbon = layout == FeedLayout::Ribbon;
            let c = &mut style.card;
            match layout {
                FeedLayout::Card | FeedLayout::Pill => {
                    if !flags.explicit_card_bg {
                        c.card_bg = CompiledFeedTheme::default_for(light).card_bg;
                    }
                    c.padding
                        .get_or_insert(if layout == FeedLayout::Pill { 6 } else { 8 });
                }
                FeedLayout::Compact => {
                    if !explicit_avatar {
                        style.avatar_size = 20.;
                    }
                    c.padding.get_or_insert(2);
                    c.gap.get_or_insert(4);
                    c.item_spacing.get_or_insert(3);
                }
                FeedLayout::Minimal => {
                    if !explicit_avatar {
                        style.avatar_size = 0.;
                    }
                    c.padding.get_or_insert(0);
                    c.item_spacing.get_or_insert(4);
                }
                FeedLayout::Ribbon => {}
            }
        }
        Ok(style)
    }
}

#[cfg(test)]
mod feed_style_tests {
    #[test]
    fn featured_frames_keep_old_css_and_use_separate_html() {
        let fresh = LiveFeedSettings::default();
        assert_eq!(fresh.feed_css, FeedCssPreset::Comic.feed_source());
        assert_eq!(fresh.alert_custom_css, FeedCssPreset::Comic.css_source());
        let mut keys = std::collections::HashSet::new();
        for p in FeedCssPreset::FEATURED {
            let parsed = LiveFeedStyle::compile(p.feed_source(), false).unwrap();
            assert!(parsed.ribbon && parsed.card.frame != FeedFrame::Plain);
            assert!(p.css_source().contains(".alert-card"));
            let mut style = LiveFeedStyle::standard(false);
            style.card.frame = parsed.card.frame;
            assert!(keys.insert(FeedLayoutKey::from_state(300., &fresh, &style, 1.).style_sig));
        }
        assert!(LiveFeedStyle::compile(":root{--frame:unknown}", false).is_err());
    }
    #[test]
    fn native_presets_and_variable_bounds() {
        for preset in FeedCssPreset::NATIVE {
            for light in [false, true] {
                let style = LiveFeedStyle::compile(preset.css_source(), light).unwrap();
                assert!(style.card.layout.is_some());
                assert!(!style.ribbon);
            }
        }
        let css = ":root{--card-gap:-1;--card-padding:-2;--item-spacing:-1;--avatar-size:1000;--accent-bar-width:100;--font-size:99;--border-width:20;--avatar-shape:square;--accent-bar:bottom;--card-shadow:soft;}";
        let c = LiveFeedStyle::compile(css, false).unwrap().card;
        assert_eq!(
            (
                c.gap,
                c.padding,
                c.item_spacing,
                c.avatar_px,
                c.accent_width
            ),
            (Some(0), Some(0), Some(0), Some(96), 12)
        );
        assert_eq!((c.font_size, c.border_width), (18., 8.));
        assert_eq!(
            (c.avatar_shape, c.accent_bar, c.shadow),
            (AvatarShape::Square, AccentBar::Bottom, FeedShadow::Soft)
        );
        assert_eq!(
            compile_feed_theme_css(
                ":root{--avatar-size:oops;--card-gradient:green;--unknown:42}",
                false
            ),
            compile_feed_theme_css(":root{--unknown:42}", false)
        );
    }
    #[test]
    fn layout_selection_is_explicit_and_independent_of_declaration_order() {
        let parse = |css: &str| LiveFeedStyle::compile(css, false).unwrap();
        assert_eq!(parse("").card.layout, None);
        assert!(parse(":root{--layout:ribbon}").ribbon);
        assert!(LiveFeedStyle::compile(":root{--layout:float}", false).is_err());
        assert_eq!(parse(":root{--layout:compact}").avatar_size, 20.);
        assert_eq!(parse(":root{--layout:minimal}").avatar_size, 0.);
        assert_eq!(
            parse(":root{--layout:card;--card-bg:transparent}")
                .card
                .card_bg,
            [0; 4]
        );
        assert_eq!(
            parse(":root{--card-padding:7;--layout:pill}"),
            parse(":root{--layout:pill;--card-padding:7}")
        );
        let mut keys = std::collections::HashSet::new();
        for layout in ["card", "pill", "ribbon", "minimal", "compact"] {
            let style = parse(&format!(
                ":root{{--layout:{layout};--avatar-size:22;--card-gap:3;--card-padding:4;--item-spacing:5}}"
            ));
            assert!(keys.insert(
                FeedLayoutKey::from_state(300., &LiveFeedSettings::default(), &style, 1.).style_sig
            ));
        }
    }
    #[test]
    fn feed_variables_defaults_ranges_and_cache() {
        let compile = |s: &str| LiveFeedStyle::compile(&format!(":root {{ {s} }}"), false);
        let base = LiveFeedStyle::standard(false);
        assert_eq!(compile("--unknown: purple").unwrap(), base);
        assert_eq!(compile("--border-style:solid; --font-weight:normal; --text-align:left; --show-badge:true; --card-shadow:none; --accent-bar:none; --card-radius:0;").unwrap(),base);
        let key = |s: &LiveFeedStyle| {
            FeedLayoutKey::from_state(240., &LiveFeedSettings::default(), s, 1.)
        };
        for (k, v) in [
            ("card-radius", "10px 8px 0 5px"),
            ("avatar-shape", "none"),
            ("avatar-size", "39"),
            ("card-padding", "6px"),
            ("card-gap", "5px"),
            ("item-spacing", "5px"),
            ("card-gradient", "rgba(1,2,3,0.5), #fff"),
            ("card-shadow", "hard"),
            ("accent-bar", "top"),
            ("accent-bar-width", "6"),
            ("font-weight", "bold"),
            ("text-align", "center"),
            ("show-badge", "false"),
            ("border-style", "none"),
        ] {
            let item = compile(&format!("--{k}:{v};")).unwrap();
            let mut cache = FeedHeightCache::default();
            cache.prepare(key(&base));
            cache.insert(42, 60.);
            assert!(cache.prepare(key(&item)), "{k}");
            assert_eq!(cache.get(42), None, "{k}");
            assert!(compile(&format!("--{k}:invalid;")).is_err(), "{k}");
        }
        let t=compile("--avatar-size:-1; --card-gap:100; --item-spacing:999; --card-padding:200; --accent-bar-width:-3; --username-color:#f00; --message-color:#123; --card-gradient:rgba(1,2,3,1), #fff;").unwrap().card;
        assert_eq!(
            (
                t.avatar_px,
                t.gap,
                t.item_spacing,
                t.padding,
                t.accent_width
            ),
            (Some(18), Some(32), Some(40), Some(32), 1)
        );
        assert_eq!(t.username_color, Some([255, 0, 0, 255]));
        assert_eq!(t.message_color, Some([17, 34, 51, 255]));
        assert_eq!(t.gradient, Some([[1, 2, 3, 255], [255; 4]]));
        for raw in [
            "--username-color:bad!",
            "--message-color:bad!",
            "--card-gradient:red,blue,green",
            "--card-radius:1 2 3 4 5",
            "--avatar-size:NaN",
            "--card-padding:9界",
            "--avatar-size:界12345678",
        ] {
            assert!(compile(raw).is_err(), "{raw}");
        }
        for (v, r) in [
            ("8px", [8; 4]),
            ("4 3", [4, 3, 4, 3]),
            ("4 1 6", [4, 1, 6, 1]),
            ("4 1 -4 40", [4, 1, 0, 28]),
        ] {
            let css = format!("--card-radius:{v};");
            assert_eq!(compile(&css).unwrap().card.corner_radius, r);
            assert_eq!(
                compile_feed_theme_css(&format!(":root {{ {css} }}"), false).corner_radius,
                r
            );
        }
    }

    use super::*;

    #[test]
    fn old_profile_is_plain_even_with_a_custom_alert_and_roundtrips_hud_separately() {
        let mut settings: LiveFeedSettings = serde_json::from_value(json!({
            "alert_custom_css": "--card-bg: #abc;", "light_cards": true
        }))
        .unwrap();
        let plain = LiveFeedStyle::compile(&settings.feed_css, settings.light_cards).unwrap();
        assert!(!plain.ribbon && !plain.card.avatar_brackets && !plain.card.corner_bars);
        assert_eq!(plain.card.card_bg[3], 0);
        assert_eq!(plain.card.border_width, 0.0);
        assert_eq!(plain.card.inner_border, None);
        settings.feed_css = LiveFeedStyle::HUD_CSS.to_owned();
        let saved: LiveFeedSettings =
            serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        let hud = LiveFeedStyle::compile(&saved.feed_css, saved.light_cards).unwrap();
        assert!(hud.ribbon && hud.card.avatar_brackets && hud.card.corner_bars);
        assert_eq!(hud.card.join.frame_outer, [46, 118, 154]);
        assert_eq!(hud.card.inner_border, Some([148, 124, 82, 255]));
        assert_eq!(saved.alert_custom_css, "--card-bg: #abc;");
    }

    #[test]
    fn native_feed_css_accepts_partial_styles_without_turning_on_decorations() {
        let css = "/* warna */ .username {color:#abcdef} .message {font-size:15px} .join, .gift {border-color:#f80}";
        let style = LiveFeedStyle::compile(css, false).unwrap();
        assert!(!style.ribbon && !style.card.avatar_brackets);
        assert_eq!(style.username, Some([171, 205, 239, 255]));
        assert_eq!(style.card.font_size, 15.0);
        assert_eq!(style.card.join.frame_outer, [255, 136, 0]);
        assert_eq!(style.card.gift.frame_outer, style.card.join.frame_outer);
        assert_ne!(style.card.chat.frame_outer, style.card.join.frame_outer);
        for bad in [
            ".card { color: #éa; }",
            "font-size: NaN",
            ".avatar { width: 32px",
        ] {
            assert!(LiveFeedStyle::compile(bad, false).is_err(), "{bad}");
        }
        // Standard CSS colors and custom layout rules are now accepted freely.
        let free = LiveFeedStyle::compile(
            ".card { color: white; background: black; padding: 14px; gap: 8px; } .avatar { display: none; } .ribbon { display: none; } .custom-row { display: flex; justify-content: space-between; }",
            false,
        )
        .unwrap();
        assert_eq!(free.avatar_size, 0.0);
        assert!(!free.ribbon);
        assert_eq!(free.card.card_bg, [0, 0, 0, 255]);
        assert_eq!(free.card.card_text, [255, 255, 255, 255]);
    }

    #[test]
    fn popout_glass_scales_only_background_alpha_across_full_zero_to_hundred_range() {
        let mut s = LiveFeedSettings::default();
        assert_eq!(s.effective_popout_bg_alpha(false), 255);
        assert_eq!(s.effective_popout_bg_alpha(true), 255);

        s.popout_transparent = true;
        s.popout_opacity_pct = 0;
        assert_eq!(s.effective_popout_bg_alpha(false), 255);
        assert_eq!(s.effective_popout_bg_alpha(true), 0);

        s.popout_opacity_pct = 50;
        assert_eq!(s.effective_popout_bg_alpha(true), 128);

        s.popout_opacity_pct = 100;
        assert_eq!(s.effective_popout_bg_alpha(true), 255);

        s.popout_clear_bg = true;
        assert_eq!(s.effective_popout_bg_alpha(true), 0);
        assert_eq!(s.effective_popout_bg_alpha(false), 255);
    }

    #[test]
    fn alert_css_compiler_handles_google_font_import_nested_keyframes_transparent_body_and_unlocks_rpg_chrome()
     {
        let user_css = r#"
@import url('https://fonts.googleapis.com/css2?family=Plus+Jakarta+Sans:wght@600;700;800&display=swap');

:root {
  --card-bg: rgba(250, 248, 242, 0.96);
  --card-radius: 6px;
  --follow-color: #10B981;
  --gift-color: #D4AF37;
  --share-color: #065F46;
  --like-color: #E11D48;
}

@keyframes hudAlertIn {
  0% { opacity: 0; transform: translateX(-18px) scale(0.97); }
  100% { opacity: 1; transform: translateX(0) scale(1); }
}

@-webkit-keyframes pulseGlow {
  0% { opacity: 0.4; }
  100% { opacity: 1; }
}

html, body {
  background: transparent !important;
  font-family: 'Plus Jakarta Sans', sans-serif !important;
  overflow: hidden !important;
}

.alert-card {
  border: 1px solid rgba(212, 175, 55, 0.45);
  border-left: 5px solid #10B981;
  border-radius: 6px;
}

.alert-badge {
  background: rgba(16, 185, 129, 0.14);
  border-radius: 999px;
  font-size: 9px;
}
"#;
        let theme = compile_feed_theme_css(user_css, false);
        assert_eq!(
            theme.card_bg,
            [250, 248, 242, 245],
            "html/body transparent backdrop must never clobber :root --card-bg"
        );
        assert_eq!(theme.corner_radius, [6; 4]);
        assert_eq!(theme.border_width, 5.0);
        assert!(!theme.corner_bars);
        assert!(!theme.avatar_brackets);
        assert_eq!(theme.inner_border, None);
        assert_eq!(theme.follow.frame_outer, [0x10, 0xB9, 0x81]);
        assert_eq!(theme.gift.frame_outer, [0xD4, 0xAF, 0x37]);
        assert_eq!(theme.share.frame_outer, [0x06, 0x5F, 0x46]);
        assert_eq!(theme.like.frame_outer, [0xE1, 0x1D, 0x48]);
        assert_eq!(
            theme.card_text,
            [30, 36, 44, 255],
            "bright cream card background auto-selects high-contrast dark text when --card-text is unset"
        );

        // Empty CSS / TacticalDefault preset keeps full RPG tactical HUD decorations intact.
        let default_hud =
            compile_feed_theme_css(FeedCssPreset::TacticalDefault.css_source(), false);
        assert!(default_hud.corner_bars);
        assert!(default_hud.avatar_brackets);
        assert!(default_hud.inner_border.is_some());

        // @media and @supports unwrap inner declarations recursively, and border shorthand extracts px & color.
        let media_css = r#"
@import url(https://fonts.googleapis.com/css2?family=Inter:wght@500;700&display=swap);
@media (min-width: 100px) {
  @supports (display: flex) {
    .card {
      background: #111827;
      color: #f8fafc;
      border: 2px solid #D4AF37;
      border-radius: 12px;
    }
  }
}
"#;
        let media_theme = compile_feed_theme_css(media_css, false);
        assert_eq!(media_theme.card_bg, [0x11, 0x18, 0x27, 255]);
        assert_eq!(media_theme.card_text, [0xF8, 0xFA, 0xFC, 255]);
        assert_eq!(media_theme.border_width, 2.0);
        assert_eq!(media_theme.corner_radius, [12; 4]);
        assert_eq!(media_theme.follow.frame_outer, [0xD4, 0xAF, 0x37]);
    }

    #[test]
    fn chat_zoom_pct_defaults_backward_compatibly_and_clamps_step_and_reset() {
        // Legacy profile JSON without `chat_zoom_pct` deserializes to 100% (factor 1.0).
        let legacy: LiveFeedSettings = serde_json::from_value(json!({
            "light_cards": false
        }))
        .unwrap();
        assert_eq!(legacy.chat_zoom_pct, CHAT_ZOOM_DEFAULT_PCT);
        assert_eq!(legacy.effective_chat_zoom_pct(), 100);
        assert!((legacy.chat_zoom_factor() - 1.0).abs() < 1e-6);

        // Zero and out-of-range persisted values normalize safely to 75..=225 (0 -> 100).
        let mut s = LiveFeedSettings {
            chat_zoom_pct: 0,
            ..Default::default()
        };
        assert_eq!(s.effective_chat_zoom_pct(), 100);
        s.chat_zoom_pct = 20;
        assert_eq!(s.effective_chat_zoom_pct(), CHAT_ZOOM_MIN_PCT);
        s.chat_zoom_pct = 999;
        assert_eq!(s.effective_chat_zoom_pct(), CHAT_ZOOM_MAX_PCT);

        // Stepping and resetting respect min/max bounds and report whether value changed.
        s.reset_chat_zoom();
        assert_eq!(s.effective_chat_zoom_pct(), 100);
        assert!(!s.reset_chat_zoom());

        assert!(s.step_chat_zoom(CHAT_ZOOM_STEP_PCT));
        assert_eq!(s.effective_chat_zoom_pct(), 110);
        assert!(s.step_chat_zoom(500));
        assert_eq!(s.effective_chat_zoom_pct(), CHAT_ZOOM_MAX_PCT);
        assert!(!s.step_chat_zoom(CHAT_ZOOM_STEP_PCT));

        assert!(s.step_chat_zoom(-500));
        assert_eq!(s.effective_chat_zoom_pct(), CHAT_ZOOM_MIN_PCT);
        assert!(!s.step_chat_zoom(-CHAT_ZOOM_STEP_PCT));

        assert!(s.reset_chat_zoom());
        assert_eq!(s.effective_chat_zoom_pct(), CHAT_ZOOM_DEFAULT_PCT);

        // Round-trip serialization preserves explicit zoom percentage.
        s.step_chat_zoom(50);
        let saved: LiveFeedSettings =
            serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(saved.effective_chat_zoom_pct(), 150);
        assert!((saved.chat_zoom_factor() - 1.5).abs() < 1e-6);
    }

    #[test]
    fn multi_hour_ingest_keeps_all_feed_caches_and_dedupe_sets_strictly_bounded() {
        let mut feed = LiveFeedState::default();
        let style = LiveFeedStyle::compile(LiveFeedStyle::HUD_CSS, false).unwrap();
        let settings = LiveFeedSettings::default();
        let layout_key = FeedLayoutKey::from_state(290.0, &settings, &style, 1.0);
        feed.height_cache.prepare(layout_key);

        // Simulate a multi-hour busy stream: 2,500 unique users sending chats, likes, gifts, joins.
        for batch in 0..50 {
            let mut events = Vec::with_capacity(100);
            for j in 0..50 {
                let uid = batch * 50 + j;
                let avatar = format!(
                    "https://p16-sign-va.tiktokcdn.com/u{uid}.jpeg?x-expires=1700000{uid}&sig=abc"
                );
                events.push(json!({
                    "kind": if j % 4 == 0 { "gift" } else if j % 4 == 1 { "join" } else { "chat" },
                    "msgId": format!("m_{uid}"),
                    "userId": format!("{uid}"),
                    "username": format!("Viewer_{uid}"),
                    "text": format!("Pesan chat panjang ke-{uid} biar realistis multi jam"),
                    "giftId": "5655",
                    "giftName": "Rose",
                    "count": 3,
                    "diamonds": 3,
                    "avatarUrl": avatar,
                    "badgeLevel": (uid % 50) as u32,
                }));
                events.push(json!({
                    "kind": "like",
                    "msgId": format!("l_{uid}"),
                    "userId": format!("{uid}"),
                    "username": format!("Viewer_{uid}"),
                    "count": 10,
                    "avatarUrl": avatar,
                }));
            }
            let _ = feed.ingest_im_events(&json!({ "events": events }), "");
            // Simulate rendered rows inserting heights into the cache every batch.
            for idx in 0..feed.items.len() {
                let seq = feed.item_seq(idx);
                feed.height_cache.insert(seq, 64.0 + (idx % 5) as f32 * 4.0);
            }

            let (items_n, seqs_n, heights_n, likes_n, likes_set_n, known_order_n) =
                feed.internal_collection_lens();
            assert!(items_n <= MAX_LIVE_FEED_ITEMS);
            assert_eq!(seqs_n, items_n);
            assert!(heights_n <= MAX_LIVE_FEED_ITEMS);
            assert!(likes_n <= MAX_LIKED_USER_CACHE);
            assert_eq!(likes_set_n, likes_n);
            assert!(feed.known_user_count() <= MAX_KNOWN_USER_AVATARS);
            assert_eq!(known_order_n, feed.known_user_count());
        }

        // Duplicate like from a very recent liker is still suppressed.
        let recent_uid = 2499;
        let dup_added = feed.ingest_im_events(
            &json!({
                "events": [{
                    "kind": "like",
                    "msgId": "dup_recent",
                    "userId": format!("{recent_uid}"),
                    "username": format!("Viewer_{recent_uid}"),
                    "count": 5
                }]
            }),
            "",
        );
        assert_eq!(dup_added, 0);

        // An evicted old liker (>300 unique likers ago) is allowed again cleanly.
        let old_added = feed.ingest_im_events(
            &json!({
                "events": [{
                    "kind": "like",
                    "msgId": "old_again",
                    "userId": "0",
                    "username": "Viewer_0",
                    "count": 5
                }]
            }),
            "",
        );
        assert_eq!(old_added, 1);

        // Reset & clear wipe transient caches cleanly.
        feed.clear_messages();
        assert_eq!(feed.items.len(), 0);
        assert_eq!(feed.height_cache.len(), 0);
        feed.reset_for_new_room();
        assert_eq!(feed.known_user_count(), 0);
    }

    #[test]
    fn feed_height_cache_invalidates_on_layout_changes_eviction_and_gift_combo_updates() {
        let mut feed = LiveFeedState::default();
        let mut settings = LiveFeedSettings::default();
        let hud_dark = LiveFeedStyle::compile(LiveFeedStyle::HUD_CSS, false).unwrap();
        let hud_light = LiveFeedStyle::compile(LiveFeedStyle::HUD_CSS, true).unwrap();
        let plain_dark = LiveFeedStyle::standard(false);

        let _ = feed.ingest_im_events(
            &json!({
                "events": [{
                    "kind": "gift",
                    "msgId": "combo_1",
                    "userId": "u42",
                    "username": "Gifter42",
                    "giftId": "5655",
                    "giftName": "Rose",
                    "groupId": "grp1",
                    "count": 5,
                    "diamonds": 5,
                    "isCombo": true,
                    "repeatEnd": false
                }]
            }),
            "",
        );
        let initial_seq = feed.item_seq(0);
        let key0 = FeedLayoutKey::from_state(290.0, &settings, &hud_dark, 1.0);
        assert!(feed.height_cache.prepare(key0));
        feed.height_cache.insert(initial_seq, 72.5);
        assert_eq!(feed.height_cache.get(initial_seq), Some(72.5));
        assert!(!feed.height_cache.prepare(key0));

        // In-place gift combo merge bumps seq and invalidates that item's cached height.
        let _ = feed.ingest_im_events(
            &json!({
                "events": [{
                    "kind": "gift",
                    "msgId": "combo_2",
                    "userId": "u42",
                    "username": "Gifter42",
                    "giftId": "5655",
                    "giftName": "Rose",
                    "groupId": "grp1",
                    "count": 150,
                    "diamonds": 150,
                    "isCombo": true,
                    "repeatEnd": false
                }]
            }),
            "",
        );
        assert_eq!(feed.items.len(), 1);
        let updated_seq = feed.item_seq(0);
        assert_ne!(updated_seq, initial_seq);
        assert_eq!(feed.height_cache.get(initial_seq), None);
        feed.height_cache.insert(updated_seq, 88.0);
        assert_eq!(feed.height_cache.get(updated_seq), Some(88.0));

        // Width bucket change invalidates.
        let key_w = FeedLayoutKey::from_state(312.0, &settings, &hud_dark, 1.0);
        assert!(feed.height_cache.prepare(key_w));
        assert!(feed.height_cache.is_empty());

        // Zoom change invalidates.
        feed.height_cache.insert(updated_seq, 88.0);
        settings.chat_zoom_pct = 130;
        let key_zoom = FeedLayoutKey::from_state(312.0, &settings, &hud_dark, 1.0);
        assert!(feed.height_cache.prepare(key_zoom));
        assert!(feed.height_cache.is_empty());

        // Light/dark switch invalidates.
        feed.height_cache.insert(updated_seq, 104.0);
        settings.light_cards = true;
        let key_light = FeedLayoutKey::from_state(312.0, &settings, &hud_light, 1.0);
        assert!(feed.height_cache.prepare(key_light));
        assert!(feed.height_cache.is_empty());

        // Custom CSS style change invalidates.
        feed.height_cache.insert(updated_seq, 104.0);
        let key_plain = FeedLayoutKey::from_state(312.0, &settings, &plain_dark, 1.0);
        assert!(feed.height_cache.prepare(key_plain));
        assert!(feed.height_cache.is_empty());

        // Filter change invalidates.
        feed.height_cache.insert(updated_seq, 60.0);
        settings.filter = LiveFeedFilter::Gifts;
        let key_filter = FeedLayoutKey::from_state(312.0, &settings, &plain_dark, 1.0);
        assert!(feed.height_cache.prepare(key_filter));
        assert!(feed.height_cache.is_empty());

        // Eviction from ring buffer removes the evicted item's cached height.
        feed.height_cache.insert(updated_seq, 60.0);
        for i in 0..MAX_LIVE_FEED_ITEMS {
            feed.push_host_chat("Host", "", &format!("msg {i}"));
        }
        assert_eq!(feed.height_cache.get(updated_seq), None);
    }

    #[test]
    fn avatar_failed_and_avatar_pending_helpers_enforce_strict_multi_hour_bounds() {
        let mut failed: HashMap<String, (Instant, u8)> = HashMap::new();
        let base = Instant::now();
        for i in 0..(MAX_AVATAR_FAILED * 4) {
            let key = format!("https://cdn.example.invalid/av_{i}.jpeg");
            let raw = format!("{key}?x-expires=999");
            let ts = base + Duration::from_millis(i as u64);
            record_avatar_failure(&mut failed, key.clone(), &raw, ts);
            assert!(
                failed.len() <= MAX_AVATAR_FAILED,
                "avatar_failed exceeded cap at iter {i}: {}",
                failed.len()
            );
        }
        // Recent failures are retained rather than wiped by a full clear.
        let latest_key = format!(
            "https://cdn.example.invalid/av_{}.jpeg",
            MAX_AVATAR_FAILED * 4 - 1
        );
        assert!(failed.contains_key(&latest_key));
        // Re-failing an existing key increments tries without growing map length.
        let len_before = failed.len();
        record_avatar_failure(
            &mut failed,
            latest_key.clone(),
            &latest_key,
            base + Duration::from_secs(10),
        );
        assert_eq!(failed.len(), len_before);
        assert_eq!(failed.get(&latest_key).map(|(_, n)| *n), Some(2));

        // avatar_pending reservation refuses unbounded growth beyond MAX_AVATAR_PENDING.
        let mut pending: HashSet<String> = HashSet::new();
        for i in 0..(MAX_AVATAR_PENDING + 40) {
            let inserted = try_reserve_avatar_pending(&mut pending, format!("key_{i}"));
            if i < MAX_AVATAR_PENDING {
                assert!(inserted);
            } else {
                assert!(!inserted);
            }
            assert!(pending.len() <= MAX_AVATAR_PENDING);
        }
        assert_eq!(pending.len(), MAX_AVATAR_PENDING);
    }
}

#[cfg(test)]
mod wuwu_io_tests {
    use super::*;

    #[test]
    fn events_file_rotates_past_max_bytes() {
        let dir = std::env::temp_dir().join(format!(
            "ttl-wuwu-rotate-{}-{}",
            std::process::id(),
            wuwu_now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("events.jsonl"), "x".repeat(2048)).unwrap();
        assert!(rotate_events_if_needed(&dir, 1024));
        assert!(!dir.join("events.jsonl").exists());
        assert_eq!(
            std::fs::metadata(dir.join("events.1.jsonl")).unwrap().len(),
            2048
        );
        // Under the cap: no rotation, file untouched.
        std::fs::write(dir.join("events.jsonl"), "small\n").unwrap();
        assert!(!rotate_events_if_needed(&dir, 1024));
        assert_eq!(
            std::fs::read_to_string(dir.join("events.jsonl")).unwrap(),
            "small\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
