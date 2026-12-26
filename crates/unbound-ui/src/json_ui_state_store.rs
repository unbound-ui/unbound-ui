use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use unbound_app::PersistedUiStateSnapshot;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonUiStateStore {
    path: PathBuf,
}

impl JsonUiStateStore {
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    #[must_use]
    pub fn load_or_default(&self) -> PersistedUiStateSnapshot {
        let Ok(raw) = fs::read_to_string(&self.path) else {
            return PersistedUiStateSnapshot::default();
        };
        serde_json::from_str::<PersistedUiStateSnapshot>(&raw).unwrap_or_default()
    }

    pub fn try_load(&self) -> io::Result<PersistedUiStateSnapshot> {
        let raw = fs::read_to_string(&self.path)?;
        serde_json::from_str::<PersistedUiStateSnapshot>(&raw)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
    }

    pub fn save(&self, snapshot: &PersistedUiStateSnapshot) -> io::Result<()> {
        let encoded = serde_json::to_string_pretty(snapshot)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        crate::settings::persistence::write_bytes_atomic(&self.path, encoded.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    use unbound_app::{
        LinearOrderNode, LinearOrderOverlay, PERSISTED_UI_STATE_SCHEMA_VERSION, PersistedPopupSize,
        PersistedReorderLayout, PersistedScrollEntry, PersistedUiStateSnapshot,
        ReorderLayoutOverlay, ReorderNode, UserGroupKind,
    };
    use unbound_widgets::PersistKey;

    use super::JsonUiStateStore;

    fn unique_test_dir(tag: &str) -> std::path::PathBuf {
        static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "unbound_ui_state_store_test_{tag}_{}_{seq}",
            std::process::id()
        ))
    }

    #[test]
    fn json_ui_state_store_missing_corrupt_and_atomic_roundtrip() {
        let dir = unique_test_dir("roundtrip");
        let path = dir.join("nested").join("ui_state.json");
        let _ = fs::remove_dir_all(&dir);

        let store = JsonUiStateStore::new(&path);
        assert_eq!(store.path(), path.as_path());
        assert_eq!(store.load_or_default(), PersistedUiStateSnapshot::default());
        assert!(store.try_load().is_err());

        let mut snapshot = PersistedUiStateSnapshot::default();
        snapshot.scroll_offsets.insert(
            PersistKey::new("nav/main/scroll"),
            PersistedScrollEntry { x: 0.0, y: 128.0 },
        );
        snapshot.popup_sizes.insert(
            PersistKey::new("popup/shortcuts"),
            PersistedPopupSize::new(640.0, 420.0),
        );
        snapshot.reorder_layouts.insert(
            PersistKey::new("nav/main/layout"),
            PersistedReorderLayout::Hierarchical(ReorderLayoutOverlay {
                nodes: vec![
                    ReorderNode::ItemRef("item:home".to_owned()),
                    ReorderNode::UserSeparator {
                        id: "user_sep:1".to_owned(),
                    },
                    ReorderNode::UserGroup {
                        id: "user_grp:1".to_owned(),
                        title: "Workspace".to_owned(),
                        kind: UserGroupKind::Collapsible,
                        collapsed: true,
                        children: vec![ReorderNode::ItemRef("item:files".to_owned())],
                    },
                ],
            }),
        );
        snapshot.reorder_layouts.insert(
            PersistKey::new("table/main/columns"),
            PersistedReorderLayout::Linear(LinearOrderOverlay {
                nodes: vec![
                    LinearOrderNode::ItemRef("Name".to_owned()),
                    LinearOrderNode::ItemRef("Size".to_owned()),
                ],
            }),
        );

        assert!(store.save(&snapshot).is_ok());
        assert_eq!(store.load_or_default(), snapshot);
        assert_eq!(store.try_load().ok(), Some(snapshot.clone()));

        let parent = path.parent().expect("nested parent");
        let leftover_tmp = fs::read_dir(parent)
            .expect("read parent dir")
            .filter_map(Result::ok)
            .any(|entry| entry.file_name().to_string_lossy().contains(".tmp."));
        assert!(!leftover_tmp);

        let mut updated = snapshot;
        updated
            .reorder_layouts
            .remove(&PersistKey::new("table/main/columns"));
        assert!(store.save(&updated).is_ok());
        assert_eq!(store.load_or_default(), updated);

        assert!(fs::write(&path, "{ invalid json !!!").is_ok());
        assert_eq!(store.load_or_default(), PersistedUiStateSnapshot::default());
        let err = store.try_load().expect_err("corrupt json must fail");
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_ui_state_store_loads_legacy_v1_without_reorder_layouts() {
        let dir = unique_test_dir("legacy_v1");
        let path = dir.join("legacy_ui_state.json");
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(&dir).is_ok());

        let legacy_json = r#"{
  "schema_version": 1,
  "scroll_offsets": {
    "main/list": { "x": 0.0, "y": 42.0 }
  }
}"#;
        assert!(fs::write(&path, legacy_json).is_ok());

        let store = JsonUiStateStore::new(&path);
        let loaded = store.load_or_default();
        assert_eq!(loaded.schema_version, PERSISTED_UI_STATE_SCHEMA_VERSION);
        assert!(loaded.reorder_layouts.is_empty());
        assert_eq!(
            loaded.scroll_offsets.get(&PersistKey::new("main/list")),
            Some(&PersistedScrollEntry { x: 0.0, y: 42.0 })
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_ui_state_store_saves_atomically_for_long_filename() {
        let dir = unique_test_dir("long_filename");
        let _ = fs::remove_dir_all(&dir);
        let long_name = format!("{}.json", "a".repeat(220));
        let path = dir.join(long_name);
        let store = JsonUiStateStore::new(&path);
        let snapshot = PersistedUiStateSnapshot::default();
        assert!(store.save(&snapshot).is_ok());
        assert_eq!(store.load_or_default(), snapshot);
        let _ = fs::remove_dir_all(&dir);
    }
}
