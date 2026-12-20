//! 顶层 `schema_version` 与有序配置迁移管线（[`MigrationPipeline`]）。
//!
//! - 支持宿主按顺序注入 `v1 -> v2 -> ... -> vN` 历史迁移链（框架不硬编码任何下游业务字段）；
//! - 遇到磁盘/输入配置版本号高于当前支持版本时，返回 [`MigrationError::FutureSchemaVersion`]
//!   并明确拒绝盲目覆写。

use std::collections::BTreeMap;
use std::fmt;

use serde_json::{Map, Value};

/// 框架当前内置设置存储顶层 Schema 版本号。
pub const CURRENT_SCHEMA_VERSION: u32 = 1;

/// 迁移执行回调类型：就地变换配置 JSON 对象。
pub type MigrationFn = Box<dyn Fn(&mut Map<String, Value>) -> Result<(), String> + Send + Sync>;

/// 单步有序配置迁移定义。
pub struct Migration {
    /// 源版本号。
    pub from_version: u32,
    /// 目标版本号（必须严格大于 `from_version`）。
    pub to_version: u32,
    /// 人类可读迁移说明。
    pub description: String,
    /// 就地变换逻辑。
    apply: MigrationFn,
}

impl fmt::Debug for Migration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Migration")
            .field("from_version", &self.from_version)
            .field("to_version", &self.to_version)
            .field("description", &self.description)
            .finish()
    }
}

impl Migration {
    /// 创建单步迁移。
    #[must_use]
    pub fn new<F>(
        from_version: u32,
        to_version: u32,
        description: impl Into<String>,
        apply: F,
    ) -> Self
    where
        F: Fn(&mut Map<String, Value>) -> Result<(), String> + Send + Sync + 'static,
    {
        Self {
            from_version,
            to_version,
            description: description.into(),
            apply: Box::new(apply),
        }
    }

    /// 执行当前迁移步骤。
    pub fn run(&self, root: &mut Map<String, Value>) -> Result<(), String> {
        (self.apply)(root)
    }
}

/// 迁移管线错误。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MigrationError {
    /// 输入配置版本高于当前支持版本，拒绝加载覆写以防止数据损毁。
    FutureSchemaVersion {
        /// 输入中发现的版本号。
        found: u32,
        /// 当前引擎支持的最高版本号。
        current: u32,
    },
    /// 根文档不是 JSON 对象。
    InvalidRootDocument,
    /// `schema_version` 字段类型非法（非非负整数）。
    InvalidSchemaVersionField,
    /// 缺失从 `from` 到目标版本的迁移路径。
    MissingMigrationStep {
        /// 停滞的源版本号。
        from: u32,
        /// 目标版本号。
        target: u32,
    },
    /// 注册的迁移步骤无效（目标版本不大于源版本或存在重复源版本）。
    InvalidMigrationRegistration {
        /// 错误说明。
        detail: String,
    },
    /// 某步迁移执行失败。
    StepFailed {
        /// 失败步骤源版本。
        from_version: u32,
        /// 失败步骤目标版本。
        to_version: u32,
        /// 失败原因。
        reason: String,
    },
}

impl fmt::Display for MigrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FutureSchemaVersion { found, current } => write!(
                f,
                "future schema version {found} exceeds supported version {current}; refusing to overwrite"
            ),
            Self::InvalidRootDocument => write!(f, "settings document root must be a JSON object"),
            Self::InvalidSchemaVersionField => {
                write!(f, "schema_version must be a non-negative integer")
            }
            Self::MissingMigrationStep { from, target } => write!(
                f,
                "no migration step registered from schema version {from} towards {target}"
            ),
            Self::InvalidMigrationRegistration { detail } => {
                write!(f, "invalid migration registration: {detail}")
            }
            Self::StepFailed {
                from_version,
                to_version,
                reason,
            } => write!(
                f,
                "migration v{from_version} -> v{to_version} failed: {reason}"
            ),
        }
    }
}

impl std::error::Error for MigrationError {}

/// 迁移执行结果摘要。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationReport {
    /// 原始输入版本号。
    pub initial_version: u32,
    /// 迁移后的最终版本号。
    pub final_version: u32,
    /// 实际执行过的迁移步骤列表（`(from, to, description)`）。
    pub applied_steps: Vec<(u32, u32, String)>,
}

impl MigrationReport {
    /// 是否执行了至少一步升级迁移。
    #[must_use]
    pub fn was_migrated(&self) -> bool {
        !self.applied_steps.is_empty()
    }
}

/// 有序配置迁移管线。
#[derive(Debug)]
pub struct MigrationPipeline {
    target_version: u32,
    steps: BTreeMap<u32, Migration>,
}

impl Default for MigrationPipeline {
    fn default() -> Self {
        Self::new(CURRENT_SCHEMA_VERSION)
    }
}

impl MigrationPipeline {
    /// 创建以 `target_version` 为目标版本的迁移管线。
    #[must_use]
    pub const fn new(target_version: u32) -> Self {
        Self {
            target_version,
            steps: BTreeMap::new(),
        }
    }

    /// 返回当前管线的目标 Schema 版本号。
    #[must_use]
    pub const fn target_version(&self) -> u32 {
        self.target_version
    }

    /// 注册单步迁移（校验 `to_version > from_version` 且无重复 `from_version`）。
    pub fn register(&mut self, migration: Migration) -> Result<(), MigrationError> {
        if migration.to_version <= migration.from_version {
            return Err(MigrationError::InvalidMigrationRegistration {
                detail: format!(
                    "to_version ({}) must be greater than from_version ({})",
                    migration.to_version, migration.from_version
                ),
            });
        }
        if migration.to_version > self.target_version {
            return Err(MigrationError::InvalidMigrationRegistration {
                detail: format!(
                    "to_version ({}) exceeds pipeline target_version ({})",
                    migration.to_version, self.target_version
                ),
            });
        }
        if self.steps.contains_key(&migration.from_version) {
            return Err(MigrationError::InvalidMigrationRegistration {
                detail: format!(
                    "duplicate migration registered for from_version {}",
                    migration.from_version
                ),
            });
        }
        self.steps.insert(migration.from_version, migration);
        Ok(())
    }

    /// 读取并校验文档版本号（缺失 `schema_version` 时按遗留 `v0` 处理）。
    pub fn read_version(root: &Map<String, Value>) -> Result<u32, MigrationError> {
        match root.get("schema_version") {
            None => Ok(0),
            Some(v) => {
                let raw = v
                    .as_u64()
                    .ok_or(MigrationError::InvalidSchemaVersionField)?;
                u32::try_from(raw).map_err(|_| MigrationError::InvalidSchemaVersionField)
            }
        }
    }

    /// 对输入 JSON 文档执行有序迁移，直至达到 `target_version`。
    ///
    /// 若输入版本高于 `target_version`，立即返回 [`MigrationError::FutureSchemaVersion`]。
    pub fn migrate_value(&self, doc: &mut Value) -> Result<MigrationReport, MigrationError> {
        let root = doc
            .as_object_mut()
            .ok_or(MigrationError::InvalidRootDocument)?;
        let initial_version = Self::read_version(root)?;

        if initial_version > self.target_version {
            return Err(MigrationError::FutureSchemaVersion {
                found: initial_version,
                current: self.target_version,
            });
        }

        let mut current = initial_version;
        let mut applied_steps = Vec::new();

        // 若输入缺失版本号（v0）且未注册 v0 迁移步骤、目标为 v1，直接标注为目标版本以兼容无版本遗留文件。
        if current == 0
            && !self.steps.contains_key(&0)
            && self.target_version == CURRENT_SCHEMA_VERSION
        {
            root.insert(
                "schema_version".to_owned(),
                Value::from(self.target_version),
            );
            return Ok(MigrationReport {
                initial_version,
                final_version: self.target_version,
                applied_steps,
            });
        }

        while current < self.target_version {
            let step = self
                .steps
                .get(&current)
                .ok_or(MigrationError::MissingMigrationStep {
                    from: current,
                    target: self.target_version,
                })?;
            step.run(root)
                .map_err(|reason| MigrationError::StepFailed {
                    from_version: step.from_version,
                    to_version: step.to_version,
                    reason,
                })?;
            current = step.to_version;
            root.insert("schema_version".to_owned(), Value::from(current));
            applied_steps.push((step.from_version, step.to_version, step.description.clone()));
        }

        Ok(MigrationReport {
            initial_version,
            final_version: current,
            applied_steps,
        })
    }
}

/// 将遗留 `input_and_search.mouse_drag_threshold_px` 单向迁移至
/// `input_and_search.drag_guard.drag_start_dp`（按安全下限 `>= 5.0dp` 钳制）。
///
/// 仅当文档中不存在非空 `input_and_search.drag_guard` 对象且存在有限数值
/// `input_and_search.mouse_drag_threshold_px` 时执行写入，避免覆盖新结构配置。
/// 返回本次是否实际写入了迁移结果。
pub fn migrate_legacy_drag_threshold_in_document(root: &mut Map<String, Value>) -> bool {
    let Some(section) = root
        .get_mut("input_and_search")
        .and_then(Value::as_object_mut)
    else {
        return false;
    };
    let has_drag_guard = section.get("drag_guard").is_some_and(|val| match val {
        Value::Null => false,
        Value::Object(map) => !map.is_empty(),
        _ => true,
    });
    if has_drag_guard {
        return false;
    }
    let Some(legacy_px) = section
        .get("mouse_drag_threshold_px")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
    else {
        return false;
    };
    let clamped_dp = legacy_px.max(crate::model::MIN_DRAG_GUARD_START_DP);
    let mut drag_guard = Map::new();
    drag_guard.insert("drag_start_dp".to_owned(), Value::from(clamped_dp));
    section.insert("drag_guard".to_owned(), Value::Object(drag_guard));
    true
}
