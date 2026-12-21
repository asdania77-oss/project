//! Guest (tamu / co-host) request queue for the Live Feed dock.
//!
//! Honest scope, verified against this source tree (2026-12-22):
//! - No MediaSDK/bridge guest API exists here: grep for
//!   guest/cohost/co-host/multi-guest/linkmic/link_mic/invite over the Rust
//!   source, bridge JS and docs finds no such method (only "guest Wi-Fi" and a
//!   CHANGELOG note that Multi-Guest ships in the closed Windows beta
//!   installer, not in this public source). The MediaSDK namespaces used by
//!   the bridge are ls_audio/ls_layout/ls_rtmp/ls_visual/... — none is a
//!   guest/link-mic namespace, and no RPC method accepts or invites a guest.
//! - The Webcast IM proto embedded in bridge/app/protocol/boost_feed.js has
//!   no LinkMic/Guest message type (Chat/Gift/Social/Like/Member/
//!   RoomUserSeq/SubNotify/EmoteChat/Room/Notice/Perception/Control/Punish
//!   only), so a native guest-request event cannot be decoded today.
//!
//! What this module therefore does, without inventing any SDK call:
//! 1. Collects explicit guest requests viewers type in chat
//!    ("request tamu", "minta naik", "co-host", ...) into a queue.
//! 2. Surfaces unknown IM events whose method name looks guest-related
//!    (forwarded by the bridge as kind="guestRequest", payload undecoded)
//!    so a future native event is at least visible instead of dropped.
//! 3. Lets the host mark each request Accepted/Rejected *locally*.
//!    Accepting here does NOT bring the guest on air — that needs a real
//!    MediaSDK/bridge guest API that this source does not have yet. The UI
//!    says so next to the buttons.

use serde_json::Value;
use std::collections::VecDeque;

pub(in crate::app) const MAX_GUEST_REQUESTS: usize = 50;

/// Chat phrases (lowercase) treated as an explicit guest/co-host request.
/// Kept as full phrases, not single words, to avoid flagging normal chat
/// that merely mentions "tamu" or "naik".
const GUEST_REQUEST_PHRASES: &[&str] = &[
    "request tamu",
    "minta naik",
    "naik tamu",
    "jadi tamu",
    "izin naik",
    "mau naik",
    "request naik",
    "naik live",
    "guest request",
    "request guest",
    "co-host",
    "cohost",
    "join as guest",
    "live bareng dong",
    "minta live bareng",
];

pub(in crate::app) fn is_guest_request_text(text: &str) -> bool {
    let lower = text.to_lowercase();
    GUEST_REQUEST_PHRASES.iter().any(|p| lower.contains(p))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum GuestRequestStatus {
    Pending,
    /// Marked accepted by the host in this app only; the guest is not on
    /// air until a real guest API exists / TikTok prompts elsewhere.
    AcceptedLocal,
    Rejected,
}

impl GuestRequestStatus {
    pub(in crate::app) fn label(self) -> &'static str {
        match self {
            Self::Pending => "Pending",
            Self::AcceptedLocal => "Accepted (local mark)",
            Self::Rejected => "Rejected",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app) enum GuestRequestSource {
    /// Viewer explicitly asked in chat; carries the chat text.
    Chat,
    /// Unknown IM method forwarded by the bridge; payload not decoded
    /// because no proto schema for it exists in this source.
    ImMethod(String),
}

impl GuestRequestSource {
    pub(in crate::app) fn label(&self) -> String {
        match self {
            Self::Chat => "chat".to_string(),
            Self::ImMethod(method) => format!("IM event: {method} (undecoded)"),
        }
    }
}

#[derive(Debug, Clone)]
pub(in crate::app) struct GuestRequest {
    pub id: u64,
    pub user_id: String,
    pub username: String,
    pub display_id: String,
    pub text: String,
    pub source: GuestRequestSource,
    pub status: GuestRequestStatus,
}

#[derive(Debug, Default)]
pub(in crate::app) struct GuestRequestQueue {
    pub items: VecDeque<GuestRequest>,
    pub panel_open: bool,
    next_id: u64,
}

impl GuestRequestQueue {
    pub(in crate::app) fn reset(&mut self) {
        self.items.clear();
    }

    pub(in crate::app) fn pending_count(&self) -> usize {
        self.items
            .iter()
            .filter(|r| r.status == GuestRequestStatus::Pending)
            .count()
    }

    fn push(&mut self, mut req: GuestRequest) {
        // One pending entry per viewer: a repeat ask refreshes the text
        // instead of flooding the queue.
        if !req.user_id.is_empty() {
            if let Some(existing) = self.items.iter_mut().find(|r| {
                r.user_id == req.user_id && r.status == GuestRequestStatus::Pending
            }) {
                existing.text = req.text;
                existing.username = req.username;
                existing.display_id = req.display_id;
                existing.source = req.source;
                return;
            }
        }
        self.next_id = self.next_id.wrapping_add(1);
        req.id = self.next_id;
        while self.items.len() >= MAX_GUEST_REQUESTS {
            // Evict the oldest finished entry first, else the oldest overall.
            let pos = self
                .items
                .iter()
                .position(|r| r.status != GuestRequestStatus::Pending)
                .unwrap_or(0);
            self.items.remove(pos);
        }
        self.items.push_back(req);
        self.panel_open = true;
    }

    /// Scan one bridge `im.events` payload. Returns how many requests were
    /// added/refreshed. Chat events still flow to the normal Live Feed;
    /// this only mirrors explicit guest asks into the queue.
    pub(in crate::app) fn ingest_im_events(&mut self, data: &Value, host_uid: &str) -> usize {
        let Some(events) = data["events"].as_array() else {
            return 0;
        };
        let mut added = 0usize;
        for ev in events {
            let kind = ev["kind"].as_str().unwrap_or("");
            let user_id = ev["userId"].as_str().unwrap_or("").trim().to_string();
            if !host_uid.is_empty() && user_id == host_uid {
                continue;
            }
            let username = ev["username"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("Viewer")
                .trim()
                .to_string();
            let display_id = ev["displayId"].as_str().unwrap_or("").trim().to_string();
            let text = ev["text"].as_str().unwrap_or("").trim().to_string();
            match kind {
                "chat" if is_guest_request_text(&text) => {
                    self.push(GuestRequest {
                        id: 0,
                        user_id,
                        username,
                        display_id,
                        text,
                        source: GuestRequestSource::Chat,
                        status: GuestRequestStatus::Pending,
                    });
                    added += 1;
                }
                "guestRequest" => {
                    let method = ev["method"]
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("unknown")
                        .trim()
                        .to_string();
                    self.push(GuestRequest {
                        id: 0,
                        user_id,
                        username,
                        display_id,
                        text: if text.is_empty() {
                            format!("Guest request event ({method})")
                        } else {
                            text
                        },
                        source: GuestRequestSource::ImMethod(method),
                        status: GuestRequestStatus::Pending,
                    });
                    added += 1;
                }
                _ => {}
            }
        }
        added
    }

    pub(in crate::app) fn set_status(&mut self, id: u64, status: GuestRequestStatus) {
        if let Some(req) = self.items.iter_mut().find(|r| r.id == id) {
            req.status = status;
        }
    }

    pub(in crate::app) fn clear_finished(&mut self) {
        self.items
            .retain(|r| r.status == GuestRequestStatus::Pending);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn detects_explicit_guest_phrases_only() {
        assert!(is_guest_request_text("Bang request tamu dong"));
        assert!(is_guest_request_text("minta naik kak"));
        assert!(is_guest_request_text("CO-HOST please"));
        assert!(!is_guest_request_text("tamu kemarin seru banget"));
        assert!(!is_guest_request_text("naik level berapa bang"));
        assert!(!is_guest_request_text("halo bang"));
    }

    #[test]
    fn queues_chat_and_im_guest_requests_and_dedupes_pending() {
        let mut q = GuestRequestQueue::default();
        let data = json!({"events": [
            {"kind": "chat", "userId": "11", "username": "Raka", "displayId": "raka", "text": "request tamu bang"},
            {"kind": "chat", "userId": "12", "username": "Sari", "text": "halo"},
            {"kind": "chat", "userId": "11", "username": "Raka", "displayId": "raka", "text": "minta naik please"},
            {"kind": "guestRequest", "method": "WebcastLinkMicMessage", "msgId": "9", "text": ""},
            {"kind": "chat", "userId": "host1", "username": "Host", "text": "request tamu"}
        ]});
        assert_eq!(q.ingest_im_events(&data, "host1"), 3);
        assert_eq!(q.items.len(), 2);
        assert_eq!(q.pending_count(), 2);
        assert_eq!(q.items[0].text, "minta naik please");
        assert!(matches!(
            q.items[1].source,
            GuestRequestSource::ImMethod(ref m) if m == "WebcastLinkMicMessage"
        ));
        let id = q.items[0].id;
        q.set_status(id, GuestRequestStatus::AcceptedLocal);
        assert_eq!(q.pending_count(), 1);
        q.clear_finished();
        assert_eq!(q.items.len(), 1);
    }

    #[test]
    fn queue_is_bounded() {
        let mut q = GuestRequestQueue::default();
        for i in 0..(MAX_GUEST_REQUESTS + 10) {
            q.push(GuestRequest {
                id: 0,
                user_id: format!("u{i}"),
                username: format!("User{i}"),
                display_id: String::new(),
                text: "request tamu".into(),
                source: GuestRequestSource::Chat,
                status: GuestRequestStatus::Pending,
            });
        }
        assert_eq!(q.items.len(), MAX_GUEST_REQUESTS);
    }
}
