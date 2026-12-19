//! 门面层可选 UI 状态快照 JSON 原子持久化适配器（ADR-0062 / ADR-0125）。
//!
//! 严格遵循 ADR-0062 核心层零磁盘 I/O 红线：
//! - `unbound-widgets`、`unbound-app` 与 `unbound-settings` 核心层绝不直接读写文件系统；
//! - 本模块仅位于 `unbound-ui` 门面层，对齐 [`crate::settings::FileSettingsPersistence`] 风格，
//!   为宿主应用提供开箱即用的 [`PersistedUiStateSnapshot`] 原子读取与写入适配器。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use unbound_app::PersistedUiStateSnapshot;

/// 可选 JSON 文件 UI 状态快照持久化适配器（仅存在于 `unbound-ui` 门面层，零强制 I/O）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonUiStateStore {
    path: PathBuf,
}

impl JsonUiStateStore {
    /// 基于目标快照文件路径创建持久化适配器。
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// 返回当前绑定的快照文件路径。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 从磁盘读取并反序列化 [`PersistedUiStateSnapshot`]；若文件不存在、无法读取或 JSON 损坏，
    /// 安全回退至 [`PersistedUiStateSnapshot::default`]，绝不 panic。
    #[must_use]
    pub fn load_or_default(&self) -> PersistedUiStateSnapshot {
        let Ok(raw) = fs::read_to_string(&self.path) else {
            return PersistedUiStateSnapshot::default();
        };
        serde_json::from_str::<PersistedUiStateSnapshot>(&raw).unwrap_or_default()
    }

    /// 从磁盘读取并反序列化 [`PersistedUiStateSnapshot`]，保留原始 I/O 与解析错误供宿主自行处理。
    ///
    /// # Errors
    /// 文件读取失败返回底层 [`io::Error`]；JSON 解析失败返回 [`io::ErrorKind::InvalidData`]。
    pub fn try_load(&self) -> io::Result<PersistedUiStateSnapshot> {
        let raw = fs::read_to_string(&self.path)?;
        serde_json::from_str::<PersistedUiStateSnapshot>(&raw)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
    }

    /// 将 [`PersistedUiStateSnapshot`] 以美化 JSON 格式原子写入磁盘（先写同目录临时文件再 `rename`，避免半写损坏）。
    ///
    /// # Errors
    /// 创建父目录、序列化、写临时文件或原子重命名失败时返回对应 [`io::Error`]。
    pub fn save(&self, snapshot: &PersistedUiStateSnapshot) -> io::Result<()> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let encoded = serde_json::to_string_pretty(snapshot)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;

        let file_name = self
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("ui-state.json");
        static TMP_SAVE_SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = TMP_SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!(".{file_name}.tmp.{}.{seq}", std::process::id());
        let tmp_path = match self.path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.join(tmp_name),
            _ => PathBuf::from(tmp_name),
        };

        fs::write(&tmp_path, encoded.as_bytes())?;
        if let Err(err) = fs::rename(&tmp_path, &self.path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }
        Ok(())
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
        // 冷启动文件不存在时安全回退默认快照。
        assert_eq!(store.load_or_default(), PersistedUiStateSnapshot::default());
        assert!(store.try_load().is_err());

        // 构造包含滚动偏移、弹窗尺寸与层级/一维排序覆盖层的完整快照。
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

        // 确认原子写入目录内没有残留临时文件。
        let parent = path.parent().expect("nested parent");
        let leftover_tmp = fs::read_dir(parent)
            .expect("read parent dir")
            .filter_map(Result::ok)
            .any(|entry| entry.file_name().to_string_lossy().contains(".tmp."));
        assert!(!leftover_tmp);

        // 再次覆盖写入应保持原子替换且内容最新。
        let mut updated = snapshot;
        updated
            .reorder_layouts
            .remove(&PersistKey::new("table/main/columns"));
        assert!(store.save(&updated).is_ok());
        assert_eq!(store.load_or_default(), updated);

        // 损坏 JSON 时必须安全回退默认值，try_load 返回 InvalidData。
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
}
