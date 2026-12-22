use super::*;

mod catalog;
mod editor;
pub(super) use catalog::{Gift, install_package, load_package};
pub(super) use editor::WishEditor;

fn gift_key(value: &str) -> &str {
    catalog::lookup(value).map_or(value.trim(), |idx| catalog::offline(idx).id.as_str())
}
pub(super) fn valid_wishes(rows: &[ViewerWish]) -> bool {
    (2..=6).contains(&rows.len())
        && rows.iter().enumerate().all(|(i, row)| {
            let gift = row.gift.trim();
            !gift.is_empty()
                && !row.action.trim().is_empty()
                && !rows[..i]
                    .iter()
                    .any(|prev| gift_key(&prev.gift).eq_ignore_ascii_case(gift_key(gift)))
        })
}

#[derive(Default)]
pub(super) struct WishSession {
    catalog: catalog::Catalog,
    history: VecDeque<Vec<(String, String, u64)>>,
    pub(super) rounds: HashMap<String, WishRound>,
    dirty: HashSet<String>,
    pub(super) cache_misses: HashSet<String>,
    last_draw: Option<Instant>,
}

#[derive(Default)]
pub(super) struct WishRound {
    points: [u64; 6],
    icons: [String; 6],
    recent: VecDeque<String>,
    combos: VecDeque<(String, u64)>,
}

impl WishRound {
    fn record(&mut self, rows: &[ViewerWish], event: &Value) -> Option<usize> {
        let field = |key: &str| event[key].as_str().unwrap_or("").trim();
        let id = field("giftId");
        let name = field("giftName");
        let index = rows
            .iter()
            .take(6)
            .position(|r| !id.is_empty() && gift_key(&r.gift) == id)
            .or_else(|| {
                rows.iter()
                    .take(6)
                    .position(|r| !name.is_empty() && r.gift.trim().eq_ignore_ascii_case(name))
            })?;
        let msg = field("msgId");
        if !msg.is_empty() && msg != "0" {
            if self.recent.iter().any(|m| m == msg) {
                return None;
            }
            if self.recent.len() == 512 {
                self.recent.pop_front();
            }
            self.recent.push_back(msg.into());
        }
        let mut count = event["count"].as_u64().unwrap_or(1).max(1);
        if event["isCombo"].as_bool() == Some(true) {
            let group = field("groupId");
            let key = format!("{}:{index}:{group}", field("userId"));
            let old = self
                .combos
                .iter()
                .position(|(k, _)| *k == key)
                .and_then(|i| self.combos.remove(i))
                .map_or(0, |(_, n)| n);
            // Repeat counts are cumulative. Keep completed groups to ignore late packets.
            if !(group.is_empty() || group == "0") || event["repeatEnd"].as_bool() != Some(true) {
                if self.combos.len() == 256 {
                    self.combos.pop_front();
                }
                self.combos.push_back((key, old.max(count)));
            }
            count = count.saturating_sub(old);
        }
        let icon = field("giftIcon");
        let new_icon = self.icons[index].is_empty()
            && icon.starts_with("https://")
            && rows[index].icon.is_empty();
        if new_icon {
            self.icons[index] = icon.to_owned();
        }
        self.points[index] = self.points[index].saturating_add(count);
        (count != 0 || new_icon).then_some(index)
    }
}

impl StudioLiteApp {
    pub(super) fn reset_wishes(&mut self) {
        if !self.hub.wishes_active {
            return;
        }
        let rounds = std::mem::take(&mut self.wish_session.rounds);
        for (id, round) in rounds {
            self.archive_wish_round(&id, round);
        }
        self.wish_session.dirty.clear();
        let ids: Vec<_> = self
            .profile
            .scenes
            .iter()
            .flat_map(|s| &s.layers)
            .filter(|l| l.kind == LayerKind::ViewerWishes)
            .map(|l| l.id.clone())
            .collect();
        for id in ids {
            self.refresh_wishes(&id);
        }
    }

    fn archive_wish_round(&mut self, id: &str, round: WishRound) {
        if let Some(layer) = self
            .profile
            .scenes
            .iter()
            .flat_map(|scene| &scene.layers)
            .find(|l| l.id == id)
        {
            self.wish_session.history.push_front(
                layer
                    .wishes
                    .iter()
                    .zip(round.points)
                    .map(|(r, n)| (r.gift.clone(), r.action.clone(), n))
                    .collect(),
            );
            self.wish_session.history.truncate(30);
        }
    }

    pub(super) fn receive_wishes(&mut self, data: &Value) {
        if !self.is_live || self.wish_session.rounds.is_empty() {
            return;
        }
        let Some(events) = data["events"].as_array() else {
            return;
        };
        let idx = self.program_scene_idx_safe();
        for layer in &self.profile.scenes[idx].layers {
            if !layer.visible
                || layer.kind != LayerKind::ViewerWishes
                || layer.group_id.as_ref().is_some_and(|group| {
                    self.profile.scenes[idx]
                        .layers
                        .iter()
                        .any(|l| l.id == *group && !l.visible)
                })
            {
                continue;
            }
            let Some(round) = self.wish_session.rounds.get_mut(&layer.id) else {
                continue;
            };
            for event in events.iter().filter(|ev| ev["kind"] == "gift") {
                if round.record(&layer.wishes, event).is_some() {
                    self.wish_session.dirty.insert(layer.id.clone());
                }
            }
        }
    }

    pub(super) fn wish_image_ready(&mut self, url: &str) {
        let cat = &self.wish_session.catalog;
        if self.hub.wishes_active && self.profile.download_gift_images {
            for layer in self.profile.scenes.iter().flat_map(|s| &s.layers) {
                if layer
                    .wishes
                    .iter()
                    .any(|w| cat.find(&w.gift).is_some_and(|g| g.icon == url))
                {
                    self.wish_session.dirty.insert(layer.id.clone());
                }
            }
        }
        for (id, round) in &self.wish_session.rounds {
            if round.icons.iter().any(|icon| icon == url) {
                self.wish_session.dirty.insert(id.clone());
            }
        }
    }

    pub(super) fn tick_wishes(&mut self) {
        if !self.is_live && !self.wish_session.rounds.is_empty() {
            self.reset_wishes();
        }
        if self.wish_session.dirty.is_empty()
            || self
                .wish_session
                .last_draw
                .is_some_and(|t| t.elapsed() < Duration::from_millis(150))
        {
            return;
        }
        self.wish_session.last_draw = Some(Instant::now());
        for id in std::mem::take(&mut self.wish_session.dirty) {
            self.refresh_wishes(&id);
        }
    }

    pub(super) fn refresh_wishes(&mut self, id: &str) {
        if !self.hub.wishes_active {
            return;
        }
        let dir = self.generated_assets_dir();
        let active_idx = self.profile.active_scene_idx;
        let program_idx = self.program_scene_idx_safe();
        let Some((scene_idx, layer)) =
            self.profile
                .scenes
                .iter_mut()
                .enumerate()
                .find_map(|(i, scene)| {
                    scene
                        .layers
                        .iter_mut()
                        .find(|l| l.id == id && l.kind == LayerKind::ViewerWishes)
                        .map(|l| (i, l))
                })
        else {
            return;
        };
        if !valid_wishes(&layer.wishes) {
            return;
        }
        let round = self.wish_session.rounds.get(id);
        let mut points = [0; 6];
        if let Some(r) = round {
            points = r.points;
        }
        let mut missing = Vec::new();
        let mut labels = [""; 6];
        let mut icons = [None; 6];
        let active = layer.visible && (scene_idx == active_idx || scene_idx == program_idx);
        for (i, row) in layer.wishes.iter().take(icons.len()).enumerate() {
            let gift = self.wish_session.catalog.find(&row.gift);
            labels[i] = gift.map_or(row.gift.trim(), |g| g.name.as_str());
            if !self.profile.download_gift_images || !row.icon.trim().is_empty() {
                continue;
            }
            let url = gift
                .map(|g| g.icon.as_str())
                .filter(|url| !url.is_empty())
                .or_else(|| round.map(|r| r.icons[i].as_str()));
            if let Some(url) = url.filter(|url| !url.is_empty()) {
                let canon = crate::obs_model::canonical_avatar_key(url);
                // Carry the URL as the icon cache key so refreshes reuse the
                // decoded/thumbnailled icon until the URL itself changes.
                match self
                    .avatar_raw_images
                    .get(canon)
                    .or_else(|| self.avatar_raw_images.get(url))
                {
                    Some(img) => icons[i] = Some((Some(url), img)),
                    None if active => missing.push(url.to_owned()),
                    None => {}
                }
            }
        }
        let key = id.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "_");
        let slot = u8::from(layer.image_path.ends_with("_0.png"));
        let path = dir.join(format!("wishes_{key}_{slot}.png"));
        let style = crate::source_render::WishStyle::from_payload(&layer.payload);
        if let Err(err) = crate::source_render::render_wishes_styled(
            &path,
            &layer.wishes,
            &points,
            &labels,
            &icons,
            layer.wishes_horizontal,
            &style,
        ) {
            self.error_banner = Some(format!("Viewer Wishes: {err}"));
            return;
        }
        let file = path.to_string_lossy().into_owned();
        self.preview_worker.invalidate_image(&file);
        self.preview_frames_after_sync = 0;
        layer.image_path.clone_from(&file);
        // Live scores are not user edits and must not fill the undo history.
        if let Some(saved) = self
            .history_baseline
            .scenes
            .iter_mut()
            .flat_map(|s| &mut s.layers)
            .find(|l| l.id == id)
        {
            saved.image_path.clone_from(&file);
        }
        for url in missing {
            self.request_gift_icon(url);
        }
        if let Some(client) = self.bridge.clone() {
            let id = id.to_owned();
            thread::spawn(move || {
                let _ = client.call(
                    "mediasdk.setImageFile",
                    json!({"clientId":id,"path":file}),
                    Duration::from_secs(3),
                );
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gift_limits_and_distinct_actions() {
        let mut rows: Vec<_> = (0..7)
            .map(|i| ViewerWish {
                gift: format!("gift{i}"),
                action: "Jump".into(),
                ..Default::default()
            })
            .collect();
        for n in 0..=7 {
            assert_eq!(valid_wishes(&rows[..n]), (2..=6).contains(&n));
        }
        rows[1].gift = " Gift0 ".into();
        assert!(!valid_wishes(&rows[..2]));
    }

    #[test]
    fn gift_id_matches_localized_names_without_duplicate_choices() {
        let rows = ["Rose", "5655"].map(|gift| ViewerWish {
            gift: gift.into(),
            action: "Dance".into(),
            ..Default::default()
        });
        assert!(!valid_wishes(&rows));
        let mut round = WishRound::default();
        round.record(
            &rows[..1],
            &json!({"giftId":"5655","giftName":"Mawar","count":3}),
        );
        assert_eq!(round.points[0], 3);
    }

    #[test]
    fn five_wishes_match_ids_names_and_count_combos_once() {
        let rows: Vec<_> = ["Rose", "5656", "Cap", "Heart", "Star"]
            .iter()
            .map(|gift| ViewerWish {
                gift: gift.to_string(),
                action: "Jump".into(),
                ..Default::default()
            })
            .collect();
        let mut r = WishRound::default();
        for (msg, count) in [("a", 2), ("b", 5), ("c", 5), ("d", 3)] {
            r.record(&rows,&json!({"giftName":"rose","msgId":msg,"userId":"one","isCombo":true,"groupId":"9","count":count,"repeatEnd":msg=="c"}));
        }
        for _ in 0..2 {
            r.record(&rows, &json!({"giftId":"5656","msgId":"e","count":3}));
        }
        r.record(&rows, &json!({"giftName":"other","count":99}));
        assert_eq!(r.points, [5, 3, 0, 0, 0, 0]);
    }
}
