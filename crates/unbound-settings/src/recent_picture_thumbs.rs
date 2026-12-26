use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use unbound_app::{AppEventSender, ViewBuilder, decode_and_resize_thumbnail_png};
use unbound_asset::AssetId;
use unbound_widgets::{ImageAssetResolver, RecentAssetStatus, ResolvedImage};

pub const RECENT_PICTURE_THUMB_MAX_DIM: u32 = 256;

const MAX_THUMBNAIL_SOURCE_BYTES: u64 = 64 * 1024 * 1024;

pub const SETTINGS_RECENT_PICTURE_THUMB_READY_EVENT_ID: u64 = 0x554E_4253_5448_554D;

#[must_use]
pub const fn is_recent_picture_thumb_ready_event(id: u64) -> bool {
    id == SETTINGS_RECENT_PICTURE_THUMB_READY_EVENT_ID
}

#[derive(Clone, Debug)]
enum ThumbCacheEntry {
    Loading,
    DecodedPng(Vec<u8>),
    Uploaded(AssetId),
    Missing,
}

#[derive(Clone, Debug, Default)]
pub struct RecentPictureThumbnailCache {
    entries: Arc<Mutex<HashMap<String, ThumbCacheEntry>>>,
}

impl PartialEq for RecentPictureThumbnailCache {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for RecentPictureThumbnailCache {}

impl RecentPictureThumbnailCache {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn prune_to(&self, active_paths: &[String]) {
        let Ok(mut map) = self.entries.lock() else {
            return;
        };
        map.retain(|path, _| active_paths.iter().any(|p| p == path));
    }

    #[must_use]
    pub fn poll_and_resolve(
        &self,
        path: &str,
        ui: &mut ViewBuilder<'_>,
    ) -> (RecentAssetStatus, Option<ResolvedImage>) {
        if path.trim().is_empty() {
            return (RecentAssetStatus::Missing, None);
        }

        let wake = ui.event_sender();
        let mut pending_png: Option<Vec<u8>> = None;
        let mut uploaded_id: Option<AssetId> = None;
        let mut spawn_worker = false;

        {
            let Ok(mut map) = self.entries.lock() else {
                return (RecentAssetStatus::Loading, None);
            };
            match map.get_mut(path) {
                Some(ThumbCacheEntry::Loading) => {
                    return (RecentAssetStatus::Loading, None);
                }
                Some(ThumbCacheEntry::Missing) => {
                    return (RecentAssetStatus::Missing, None);
                }
                Some(ThumbCacheEntry::Uploaded(id)) => {
                    uploaded_id = Some(*id);
                }
                Some(ThumbCacheEntry::DecodedPng(bytes)) => {
                    pending_png = Some(std::mem::take(bytes));
                }
                None => {
                    map.insert(path.to_owned(), ThumbCacheEntry::Loading);
                    spawn_worker = true;
                }
            }
        }

        if spawn_worker {
            self.spawn_load_worker(path.to_owned(), wake);
            return (RecentAssetStatus::Loading, None);
        }

        if let Some(png_bytes) = pending_png {
            let id = ui.request_png(png_bytes);
            if let Ok(mut map) = self.entries.lock() {
                map.insert(path.to_owned(), ThumbCacheEntry::Uploaded(id));
            }
            uploaded_id = Some(id);
        }

        if let Some(id) = uploaded_id {
            if let Some(resolved) = ui.assets().resolve(id) {
                return (RecentAssetStatus::Ready, Some(resolved));
            }
            return (RecentAssetStatus::Loading, None);
        }

        (RecentAssetStatus::Loading, None)
    }

    pub fn seed_missing_for_test(&self, path: impl Into<String>) {
        if let Ok(mut map) = self.entries.lock() {
            map.insert(path.into(), ThumbCacheEntry::Missing);
        }
    }

    pub fn seed_loading_for_test(&self, path: impl Into<String>) {
        if let Ok(mut map) = self.entries.lock() {
            map.insert(path.into(), ThumbCacheEntry::Loading);
        }
    }

    #[must_use]
    pub fn is_cached_missing(&self, path: &str) -> bool {
        self.entries
            .lock()
            .ok()
            .is_some_and(|map| matches!(map.get(path), Some(ThumbCacheEntry::Missing)))
    }

    #[must_use]
    pub fn is_cached_decoded_or_uploaded(&self, path: &str) -> bool {
        self.entries.lock().ok().is_some_and(|map| {
            matches!(
                map.get(path),
                Some(ThumbCacheEntry::DecodedPng(_) | ThumbCacheEntry::Uploaded(_))
            )
        })
    }

    fn spawn_load_worker(&self, path: String, wake: Option<AppEventSender>) {
        let entries = Arc::clone(&self.entries);
        let _ = std::thread::Builder::new()
            .name("unbound-recent-pic-thumb".to_owned())
            .spawn(move || {
                let next_entry = match load_thumbnail_png_from_disk(&path) {
                    Ok(png_bytes) => ThumbCacheEntry::DecodedPng(png_bytes),
                    Err(()) => ThumbCacheEntry::Missing,
                };
                if let Ok(mut map) = entries.lock() {
                    if map.contains_key(&path) {
                        map.insert(path, next_entry);
                    }
                }
                if let Some(sender) = wake {
                    sender.send_custom(SETTINGS_RECENT_PICTURE_THUMB_READY_EVENT_ID, "");
                }
            });
    }
}

fn load_thumbnail_png_from_disk(path: &str) -> Result<Vec<u8>, ()> {
    use std::io::Read;

    let file = std::fs::File::open(path).map_err(|_| ())?;
    let meta = file.metadata().map_err(|_| ())?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_THUMBNAIL_SOURCE_BYTES {
        return Err(());
    }
    let mut bytes = Vec::with_capacity(meta.len().min(MAX_THUMBNAIL_SOURCE_BYTES) as usize);
    file.take(MAX_THUMBNAIL_SOURCE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_THUMBNAIL_SOURCE_BYTES {
        return Err(());
    }
    decode_and_resize_thumbnail_png(&bytes, RECENT_PICTURE_THUMB_MAX_DIM).map_err(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn thumb_ready_event_id_predicate_matches_only_own_id() {
        assert!(is_recent_picture_thumb_ready_event(
            SETTINGS_RECENT_PICTURE_THUMB_READY_EVENT_ID
        ));
        assert!(!is_recent_picture_thumb_ready_event(
            SETTINGS_RECENT_PICTURE_THUMB_READY_EVENT_ID + 1
        ));
    }

    #[test]
    fn missing_file_resolves_asynchronously_to_missing_status() {
        let cache = RecentPictureThumbnailCache::new();
        let path = "/nonexistent/unbound_settings_test_missing_thumb_2782.png".to_owned();
        {
            let mut map = cache.entries.lock().unwrap();
            map.insert(path.clone(), ThumbCacheEntry::Loading);
        }
        cache.spawn_load_worker(path.clone(), None);

        let deadline = Instant::now() + Duration::from_secs(2);
        while !cache.is_cached_missing(&path) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(cache.is_cached_missing(&path));
    }

    #[test]
    fn prune_to_removes_stale_paths() {
        let cache = RecentPictureThumbnailCache::new();
        cache.seed_missing_for_test("a.png");
        cache.seed_missing_for_test("b.png");
        cache.prune_to(&["b.png".to_owned()]);
        assert!(!cache.is_cached_missing("a.png"));
        assert!(cache.is_cached_missing("b.png"));
    }

    #[test]
    fn load_thumbnail_rejects_oversized_file() {
        let dir = std::env::temp_dir().join(format!(
            "unbound_thumb_oversize_test_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let file_path = dir.join("too_big.png");
        let f = std::fs::File::create(&file_path).expect("create temp file");
        f.set_len(MAX_THUMBNAIL_SOURCE_BYTES + 1)
            .expect("extend temp file");
        drop(f);

        let path_str = file_path.to_str().expect("utf-8 temp path");
        assert!(load_thumbnail_png_from_disk(path_str).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
