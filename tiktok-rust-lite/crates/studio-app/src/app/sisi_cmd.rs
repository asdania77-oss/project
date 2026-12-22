//! Sisi command channel: sisi (Muse) appends JSON lines to
//! Downloads\WuwuHost\commands.jsonl and the app executes them from inside,
//! writing one result line per command to commands-result.jsonl.
//! All I/O is failure-silent so streaming can never break because of this.
//!
//! Commands (one JSON object per line, optional "id" echoed in the result):
//!   {"cmd":"ping"}
//!   {"cmd":"status"}
//!   {"cmd":"switch_scene","index":1}            or {"cmd":"switch_scene","name":"Scene 2"}
//!   {"cmd":"start_stream"}
//!   {"cmd":"stop_stream"}
//!   {"cmd":"set_source_visible","name":"musik-wuwu","visible":false}
//!   {"cmd":"set_volume","channel":"speaker","volume":0.35}   channel: speaker|mic|app|<name>
//!   {"cmd":"set_title","title":"Ngobrol bareng sisi"}
//!   {"cmd":"boost_status"}                       Boost Card resmi: kartu + boosted users
//!   {"cmd":"open_boost_cards"}                   buka modal Boost Card
//! (Guest request commands were removed on host order 2026-12-22; all
//! chat/events push straight to the bundled sisi server 127.0.0.1:8767.)

use super::*;
use std::io::{Read, Seek, SeekFrom, Write};

fn wuwu_host_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(|home| {
        PathBuf::from(home)
            .join("Downloads")
            .join("WuwuHost")
    })
}

fn append_result(line: &Value) {
    let Some(dir) = wuwu_host_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("commands-result.jsonl"))
    {
        let _ = writeln!(file, "{line}");
    }
}

impl StudioLiteApp {
    /// Poll commands.jsonl for new lines and execute them. Called every
    /// frame from update(); internally throttled to ~20x per second so a
    /// sisi command lands with no visible delay.
    pub(super) fn poll_sisi_commands(&mut self) {
        if self.sisi_cmd_last_poll.elapsed() < Duration::from_millis(50) {
            return;
        }
        self.sisi_cmd_last_poll = Instant::now();
        let Some(dir) = wuwu_host_dir() else { return };
        let path = dir.join("commands.jsonl");
        let Ok(mut file) = std::fs::File::open(&path) else {
            return;
        };
        let Ok(meta) = file.metadata() else { return };
        let len = meta.len();
        // First poll after launch: skip anything written while the app was
        // closed so stale commands (e.g. an old start_stream) never fire.
        if self.sisi_cmd_offset == u64::MAX {
            self.sisi_cmd_offset = len;
            return;
        }
        if len < self.sisi_cmd_offset {
            // File was truncated/rotated; start over.
            self.sisi_cmd_offset = 0;
        }
        if len == self.sisi_cmd_offset {
            return;
        }
        if file.seek(SeekFrom::Start(self.sisi_cmd_offset)).is_err() {
            return;
        }
        let mut raw = Vec::new();
        if file.read_to_end(&mut raw).is_err() {
            return;
        }
        // One invalid UTF-8 byte must not wedge the command channel forever.
        let buf = String::from_utf8_lossy(&raw).into_owned();
        // Only consume complete lines; a partial last line waits for the
        // writer to finish it.
        let Some(last_nl) = buf.rfind('\n') else {
            return;
        };
        self.sisi_cmd_offset += (last_nl + 1) as u64;
        for line in buf[..=last_nl].lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            self.execute_sisi_command(line);
        }
    }

    fn execute_sisi_command(&mut self, line: &str) {
        let parsed: Result<Value, _> = serde_json::from_str(line);
        let Ok(cmd) = parsed else {
            append_result(&json!({"ok": false, "error": "invalid json", "raw": line}));
            return;
        };
        let id = cmd.get("id").cloned().unwrap_or(Value::Null);
        let name = cmd
            .get("cmd")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let result = self.run_sisi_command(&name, &cmd);
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        match result {
            Ok(detail) => append_result(&json!({
                "ts": ts, "id": id, "cmd": name, "ok": true, "detail": detail,
            })),
            Err(error) => append_result(&json!({
                "ts": ts, "id": id, "cmd": name, "ok": false, "error": error,
            })),
        }
    }

    fn run_sisi_command(&mut self, name: &str, cmd: &Value) -> Result<Value, String> {
        // Anti-suspend safeguard: commands that touch TikTok outbound
        // (start/stop/title) are paced to a human rhythm
        // (cap per minute + spacing + circuit breaker). Read-only
        // ping/status and inbound comment reading are never paced.
        if matches!(
            name,
            "start_stream" | "stop_stream" | "set_title"
        ) {
            super::safeguard::outbound_command_allowed()?;
        }
        match name {
            "ping" => Ok(json!("pong")),
            "status" => Ok(json!({
                "is_live": self.is_live,
                "logged_in": self.logged_in,
                "active_scene_idx": self.profile.active_scene_idx,
                "scenes": self.profile.scenes.iter().map(|s| s.name.clone()).collect::<Vec<_>>(),
                "room_title": self.profile.room_title,
                "sisi_server": "127.0.0.1:8767 (SSE /events, token di Downloads\\WuwuHost\\server-token.txt)",
                "safeguard": {
                    "outbound_max_per_minute": super::safeguard::OUTBOUND_MAX_PER_MINUTE,
                    "outbound_min_spacing_ms": super::safeguard::OUTBOUND_MIN_SPACING_MS,
                    "gift_thanks_cooldown_secs": super::safeguard::GIFT_THANKS_COOLDOWN_SECS,
                },
                "content_guard": {
                    "frame_status": self.content_guard.status().label(),
                    "static_warn_secs": self.content_guard_warn_secs,
                    "static_critical_secs": self.content_guard_critical_secs,
                    "last_restriction": self.host_notices.last_restriction().map(|r| r.summary()),
                },
                "audio_channels": self.profile.audio_channels.iter().map(|c| json!({
                    "name": c.name, "kind": c.kind.bridge_key(),
                    "volume": c.volume, "muted": c.muted,
                })).collect::<Vec<_>>(),
            })),
            "switch_scene" => {
                let idx = if let Some(i) = cmd.get("index").and_then(Value::as_u64) {
                    i as usize
                } else if let Some(want) = cmd.get("name").and_then(Value::as_str) {
                    self.profile
                        .scenes
                        .iter()
                        .position(|s| s.name.eq_ignore_ascii_case(want))
                        .ok_or_else(|| format!("scene not found: {want}"))?
                } else {
                    return Err("switch_scene needs index or name".into());
                };
                if idx >= self.profile.scenes.len() {
                    return Err(format!(
                        "scene index {idx} out of range ({} scenes)",
                        self.profile.scenes.len()
                    ));
                }
                let scene_name = self.profile.scenes[idx].name.clone();
                self.switch_scene(idx);
                Ok(json!({"active_scene_idx": self.profile.active_scene_idx, "scene": scene_name}))
            }
            "start_stream" => {
                if self.is_live {
                    return Err("already live".into());
                }
                self.start_live_broadcast();
                Ok(json!({"requested": true, "note": "start requested; watch live-status.json / error banner"}))
            }
            "stop_stream" => {
                if !self.is_live {
                    return Err("not live".into());
                }
                self.stop_live_broadcast();
                Ok(json!({"requested": true}))
            }
            "set_source_visible" => {
                let visible = cmd
                    .get("visible")
                    .and_then(Value::as_bool)
                    .ok_or("set_source_visible needs visible: true/false")?;
                let want_name = cmd.get("name").and_then(Value::as_str).unwrap_or("");
                let want_id = cmd.get("id_source").and_then(Value::as_str).unwrap_or("");
                if want_name.is_empty() && want_id.is_empty() {
                    return Err("set_source_visible needs name or id_source".into());
                }
                let mut hits = Vec::new();
                for scene in self.profile.scenes.iter_mut() {
                    for layer in scene.layers.iter_mut() {
                        if (!want_id.is_empty() && layer.id == want_id)
                            || (!want_name.is_empty()
                                && layer.name.eq_ignore_ascii_case(want_name))
                        {
                            layer.visible = visible;
                            hits.push(json!({"scene": scene.name, "source": layer.name}));
                        }
                    }
                }
                if hits.is_empty() {
                    return Err(format!("source not found: {want_name}{want_id}"));
                }
                self.mark_scene_dirty();
                Ok(json!({"visible": visible, "changed": hits}))
            }
            "set_volume" => {
                let volume = cmd
                    .get("volume")
                    .and_then(Value::as_f64)
                    .ok_or("set_volume needs volume (0.0..2.0, 1.0 = 100%)")?
                    .clamp(0.0, 2.0) as f32;
                let want = cmd
                    .get("channel")
                    .and_then(Value::as_str)
                    .unwrap_or("speaker")
                    .to_string();
                let mut hits = Vec::new();
                for ch in self.profile.audio_channels.iter_mut() {
                    if ch.kind.bridge_key() == want || ch.name.eq_ignore_ascii_case(&want) {
                        ch.volume = volume;
                        if volume > 0.0 {
                            ch.muted = false;
                        }
                        hits.push(json!({"name": ch.name, "kind": ch.kind.bridge_key(), "volume": ch.volume}));
                    }
                }
                if hits.is_empty() {
                    return Err(format!("audio channel not found: {want}"));
                }
                self.mark_scene_dirty();
                Ok(json!({"changed": hits}))
            }
            "set_title" => {
                let title = cmd
                    .get("title")
                    .and_then(Value::as_str)
                    .ok_or("set_title needs title")?
                    .trim()
                    .to_string();
                if title.is_empty() {
                    return Err("title is empty".into());
                }
                self.profile.room_title = title.clone();
                self.save_profile();
                Ok(json!({"room_title": title, "note": "applies to next live; TikTok may not allow changing title mid-live"}))
            }
            "boost_status" => Ok(json!({
                "boost_cards": self.boost_cards.iter().map(|c| json!({
                    "id": c.id, "name": c.name, "status": c.status,
                    "expire_time": c.expire_time,
                    "effective_duration_sec": c.effective_duration_sec,
                    "card_source": c.card_source,
                })).collect::<Vec<_>>(),
                "boosted_users": self.boosted_users,
                "fetched": self.boost_cards_fetched_session,
            })),
            "open_boost_cards" => {
                self.open_boost_cards();
                Ok(json!({"opened": true, "boost_cards": self.boost_cards.len()}))
            }
            other => Err(format!("unknown cmd: {other}")),
        }
    }
}
