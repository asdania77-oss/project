use super::*;
use std::sync::OnceLock;

// Offline snapshot: https://www.eulerstream.com/docs/tiktok-gifts-list and
// https://github.com/WaGi-Coding/tiktok-gift-ids/blob/main/gift-ids.json.
// Metadata only: ID, name, coins, CDN path, preferred match for legacy named wishes.
struct Offline {
    gifts: Vec<Gift>,
    ids: HashMap<String, usize>,
    names: HashMap<String, usize>,
}

#[derive(serde::Deserialize, Debug)]
pub(in crate::app) struct Gift {
    pub id: String,
    pub name: String,
    pub coins: u32,
    pub icon: String,
}

#[derive(serde::Deserialize)]
struct PackageGift {
    id: u64,
    name: String,
    coins: u32,
    icon: String,
}

fn parse_package(bytes: &[u8]) -> Result<Vec<PackageGift>, String> {
    let invalid = || "Invalid Viewer Wishes catalog. Download it again.".to_string();
    if bytes.len() > 4 * 1024 * 1024 {
        return Err(invalid());
    }
    let gifts: Vec<PackageGift> = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    if gifts.is_empty()
        || gifts.iter().any(|g| {
            g.id == 0
                || g.name.trim().is_empty()
                || g.name.len() > 256
                || !g.icon.starts_with("https://p16-webcast.tiktokcdn.com/img/")
                || g.icon.len() > 2048
        })
    {
        return Err(invalid());
    }
    Ok(gifts)
}

pub(in crate::app) fn install_package(
    path: &Path,
    bytes: &[u8],
    cancel: &AtomicBool,
) -> Result<(), String> {
    parse_package(bytes)?;
    let tmp = path.with_extension("json.part");
    let write = || -> Result<(), String> {
        std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
        if cancel.load(Ordering::SeqCst) {
            return Err("Download canceled".into());
        }
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())
    };
    let result = write();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}

static OFFLINE: OnceLock<Offline> = OnceLock::new();

// Only the startup path publishes the package. A successful download never changes
// lookups or enables an editor in the session which requested it.
pub(in crate::app) fn load_package(path: &Path) -> Result<bool, String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.to_string()),
    };
    let gifts = parse_package(&bytes)?;
    OFFLINE.get_or_init(|| build_offline(gifts));
    Ok(true)
}
fn offline_catalog() -> &'static Offline {
    OFFLINE.get_or_init(|| build_offline(Vec::new()))
}
fn build_offline(gifts: Vec<PackageGift>) -> Offline {
    // Additional EulerStream entries and preferred IDs for existing named wishes.
    let mut rows: Vec<(String, String, u32, String, bool)> =
        serde_json::from_str(include_str!("gifts.json")).expect("embedded gift aliases");
    let mut ids: HashSet<_> = rows.iter().map(|r| r.0.clone()).collect();
    for gift in gifts {
        let id = gift.id.to_string();
        if ids.insert(id.clone()) {
            rows.push((
                id,
                gift.name.trim().to_owned(),
                gift.coins,
                gift.icon["https://p16-webcast.tiktokcdn.com/img/".len()..].to_owned(),
                false,
            ));
        }
    }
    rows.sort_by_key(|r| r.2);
    let mut offline = Offline {
        gifts: Vec::with_capacity(rows.len()),
        ids: HashMap::new(),
        names: HashMap::new(),
    };
    for (i, (id, name, coins, path, preferred)) in rows.into_iter().enumerate() {
        offline.ids.insert(id.clone(), i);
        let key = name.to_ascii_lowercase();
        if preferred {
            offline.names.insert(key, i);
        } else {
            offline.names.entry(key).or_insert(i);
        }
        offline.gifts.push(Gift {
            id,
            name,
            coins,
            icon: format!("https://p16-webcast.tiktokcdn.com/img/{path}"),
        });
    }
    offline
}

pub(super) fn lookup(value: &str) -> Option<usize> {
    let key = value.trim();
    let catalog = offline_catalog();
    catalog
        .ids
        .get(key)
        .or_else(|| catalog.names.get(&key.to_ascii_lowercase()))
        .copied()
}
pub(super) fn offline(idx: usize) -> &'static Gift {
    &offline_catalog().gifts[idx]
}

#[derive(Default)]
pub(super) struct Catalog {
    scope: Option<(String, String)>,
    pub loading: bool,
    pub failed: bool,
    pub revision: u64,
    pub current: Vec<Gift>,
    index: HashMap<String, usize>,
}
impl Catalog {
    pub fn find(&self, key: &str) -> Option<&Gift> {
        let local = lookup(key).map(offline);
        let id = local.map_or(key, |g| g.id.as_str());
        self.index.get(id).map(|i| &self.current[*i]).or(local)
    }
    pub fn items(&self, only_current: bool) -> impl Iterator<Item = &Gift> {
        self.current.iter().chain(
            offline_catalog()
                .gifts
                .iter()
                .filter(move |g| !only_current && !self.index.contains_key(&g.id)),
        )
    }
    fn update(&mut self, mut gifts: Vec<Gift>) {
        self.loading = false;
        self.failed = gifts.is_empty();
        if !self.failed {
            for g in &mut gifts {
                if g.icon.is_empty()
                    && let Some(i) = lookup(&g.id)
                {
                    g.icon.clone_from(&offline(i).icon);
                }
            }
            self.index = gifts
                .iter()
                .enumerate()
                .map(|(i, g)| (g.id.clone(), i))
                .collect();
            self.current = gifts;
            self.revision += 1;
        }
    }
}
impl StudioLiteApp {
    pub(in crate::app) fn accept_gifts(&mut self, scope: (String, String), gifts: Vec<Gift>) {
        let cat = &mut self.wish_session.catalog;
        if cat.scope.as_ref() != Some(&scope)
            || scope.0 != self.uid
            || scope.1 != self.active_room_id
        {
            return;
        }
        cat.update(gifts);
        self.invalidate_visible_wishes();
    }
    pub(in crate::app) fn invalidate_visible_wishes(&mut self) {
        for scene_idx in [self.profile.active_scene_idx, self.program_scene_idx_safe()] {
            for layer in &self.profile.scenes[scene_idx].layers {
                if layer.visible && layer.kind == LayerKind::ViewerWishes {
                    self.wish_session.dirty.insert(layer.id.clone());
                }
            }
        }
    }
    pub(super) fn request_gifts(&mut self, force: bool) {
        let cat = &mut self.wish_session.catalog;
        let Some(client) = self.bridge.as_ref().filter(|_| self.logged_in) else {
            if cat.scope.is_some() {
                *cat = Catalog {
                    revision: cat.revision + 1,
                    ..Default::default()
                };
            }
            return;
        };
        if cat
            .scope
            .as_ref()
            .is_some_and(|(uid, room)| uid == &self.uid && room == &self.active_room_id)
        {
            if cat.loading || !force {
                return;
            }
        } else {
            *cat = Catalog {
                scope: Some((self.uid.clone(), self.active_room_id.clone())),
                revision: cat.revision + 1,
                ..Default::default()
            };
        }
        cat.loading = true;
        let scope = (self.uid.clone(), self.active_room_id.clone());
        let client = Arc::clone(client);
        let tx = self.tx.clone();
        thread::spawn(move || {
            let gifts = client
                .call(
                    "webcast.getGifts",
                    json!({"roomId":scope.1}),
                    Duration::from_secs(15),
                )
                .ok()
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default();
            let _ = tx.send(WorkerMsg::GiftsLoaded(scope, gifts));
        });
    }
    pub(super) fn request_gift_icon(&mut self, url: String) {
        let canon = crate::obs_model::canonical_avatar_key(&url);
        if !self.hub.wishes_active
            || !self.profile.download_gift_images
            || url.is_empty()
            || (self.bridge.is_none() && self.wish_session.cache_misses.contains(&url))
            || self.avatar_raw_images.contains_key(canon)
            || self.avatar_raw_images.contains_key(&url)
            || self.avatar_pending.contains(canon)
            || self.avatar_pending.contains(&url)
            || self
                .avatar_failed
                .get(canon)
                .or_else(|| self.avatar_failed.get(&url))
                .is_some_and(|(t, n)| *n >= 3 || t.elapsed() < Duration::from_secs(15))
        {
            return;
        }
        let store_key = if canon.is_empty() {
            url.clone()
        } else {
            canon.to_string()
        };
        let request = ImageRequest {
            client: self.bridge.clone(),
            url,
            fallbacks: Vec::new(),
            gift_cache: Some(self.userdata_dir().join("gift_icons")),
        };
        if self.avatar_worker_tx.try_send(request).is_ok() {
            self.avatar_pending.insert(store_key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_or_invalid_download_cannot_activate_a_feature() {
        let dir = std::env::temp_dir().join(next_unique_id("wishes_package"));
        let path = dir.join("wishes.json");
        let cancel = AtomicBool::new(true);
        let bytes=br#"[{"id":1234567,"name":"Party","coins":3,"icon":"https://p16-webcast.tiktokcdn.com/img/party.webp"}]"#;
        assert!(install_package(&path, bytes, &cancel).is_err());
        assert!(!load_package(&path).unwrap());
        cancel.store(false, Ordering::SeqCst);
        for bad in [
            b"[]".as_slice(),
            b"invalid",
            br#"[{"id":1,"name":"Bad","coins":1,"icon":"file:///bad"}]"#,
        ] {
            assert!(install_package(&path, bad, &cancel).is_err());
        }
        assert!(!load_package(&path).unwrap());
        install_package(&path, bytes, &cancel).unwrap();
        assert!(lookup("1234567").is_none());
        let next = build_offline(parse_package(&std::fs::read(&path).unwrap()).unwrap());
        assert_eq!(next.gifts[next.ids["1234567"]].name, "Party");
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn offline_gifts_have_unique_ids_and_reference_cdn_artwork() {
        for (i, g) in offline_catalog().gifts.iter().enumerate() {
            assert_eq!(lookup(&g.id), Some(i));
            assert!(!g.name.is_empty());
            assert!(g.icon.starts_with("https://p16-webcast.tiktokcdn.com/img/"));
            assert!(!g.icon.contains('?'));
        }
    }
    #[test]
    fn live_prices_and_new_ids_override_offline_entries_without_name_collisions() {
        let mut cat = Catalog::default();
        let gift = |id: &str, name: &str| Gift {
            id: id.into(),
            name: name.into(),
            coins: 47,
            icon: String::new(),
        };
        cat.update(vec![gift("5655", "Mawar"), gift("999999999", "Mawar")]);
        assert_eq!(cat.find("Rose").unwrap().coins, 47);
        assert_eq!(cat.items(false).filter(|g| g.id == "5655").count(), 1);
        assert_eq!(cat.items(true).filter(|g| g.name == "Mawar").count(), 2);
        cat.update(Vec::new());
        assert!(cat.failed && cat.find("999999999").is_some());
    }
}
