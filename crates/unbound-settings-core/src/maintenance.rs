//! 正交统一重置与清理领域契约（`ResetTargetRegistry`、`PendingResetPlan` 与执行报告）。
//!
//! 严格遵循 ADR-0062（零磁盘 I/O）与零 UI/GPU/平台重依赖原则，仅提供纯内存描述符、
//! 风险分层、三阶段执行排序、跨重启交接计划 JSON 契约与执行结果聚合。
//!
//! 与既有 [`crate::reset::ResetRegistry`] 的关系：
//! - 既有 [`crate::reset::ResetRegistry`] 仅管理 `SettingsStore` 键值重置，保持零破坏；
//! - 本模块正交管理框架级与宿主应用注册的全部重置/清理目标（设置、缓存、记忆状态、数据库等）；
//! - 内置目标 [`RESET_TARGET_SETTINGS_ALL`] 通过 [`execute_settings_all_target`] 组合委托给
//!   [`SettingsStore::reset`]`(&ResetLevel::All)`。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::i18n::LocalizedText;
use crate::reset::ResetLevel;
use crate::schema_i18n;
use crate::store::SettingsStore;

/// 内置目标 ID：重置全部已注册且允许重置的 `SettingsStore` 设置项。
pub const RESET_TARGET_SETTINGS_ALL: &str = "unbound.settings.all";
/// 内置目标 ID：清空通用弹窗记忆决策（`GenericList` 与未注册旧键）。
pub const RESET_TARGET_PROMPT_DECISIONS_GENERIC: &str = "unbound.app.prompt_decisions.generic";
/// 内置目标 ID：清空受保护的专用控制决策（`DedicatedControl`，默认排除于所有一键动作之外）。
pub const RESET_TARGET_PROMPT_DECISIONS_DEDICATED: &str = "unbound.app.prompt_decisions.dedicated";
/// 内置目标 ID：清空持久化的弹窗尺寸记忆。
pub const RESET_TARGET_POPUP_SIZES: &str = "unbound.app.popup_sizes.persistent";
/// 内置目标 ID：重置持久化可重排布局覆盖层。
pub const RESET_TARGET_REORDER_LAYOUT: &str = "unbound.app.reorder_layout";
/// 内置目标 ID：清空滚动位置持久化状态。
pub const RESET_TARGET_SCROLL_PERSISTENCE: &str = "unbound.app.scroll_persistence";
/// 内置目标 ID：清空跨窗共享托管快照缓存池。
pub const RESET_TARGET_SNAPSHOT_CACHE: &str = "unbound.app.snapshot_cache";
/// 内置目标 ID：清空工作区已关闭历史记录。
pub const RESET_TARGET_WORKSPACE_CLOSED_HISTORY: &str = "unbound.workspace.closed_history";
/// 内置目标 ID：作废并清理 GPU 磁盘管线缓存（需置位跳过退出回写守卫）。
pub const RESET_TARGET_GPU_PIPELINE_CACHE: &str = "unbound.gpu.pipeline_cache";
/// 内置目标 ID：清空 GPU 内存重放缓存。
pub const RESET_TARGET_GPU_REPLAY_CACHE: &str = "unbound.gpu.replay_cache";

/// [`PendingResetPlan`] 当前 JSON Schema 版本号。
pub const CURRENT_PENDING_RESET_PLAN_SCHEMA_VERSION: u32 = 1;

/// 重置/清理目标风险分层。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResetRiskTier {
    /// 安全缓存：可随时自动重建，不影响用户偏好与业务数据。
    SafeCache,
    /// 偏好状态：恢复默认设置、记忆状态或界面布局，不删除业务数据。
    PreferenceState,
    /// 破坏性数据：可能永久删除数据库、历史记录或受保护控制决策，需显式二次确认。
    DestructiveData,
}

impl ResetRiskTier {
    /// 返回稳定的 `snake_case` 标识字符串。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SafeCache => "safe_cache",
            Self::PreferenceState => "preference_state",
            Self::DestructiveData => "destructive_data",
        }
    }
}

/// 重置/清理执行生命周期阶段。
///
/// 枚举变体顺序定义严格执行序：
/// `LiveHot` < `InvalidateAndSkipFlush` < `OnRestartCold`。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResetExecutionPhase {
    /// 运行期在线热清理，无需重启，立即生效。
    LiveHot,
    /// 置位跳过退出回写守卫后立即作废/清理，阻断退出时旧句柄回写覆盖。
    InvalidateAndSkipFlush,
    /// 需在旧进程释放全部句柄并重启交接后，于新进程打开数据库之前冷清理。
    OnRestartCold,
}

impl ResetExecutionPhase {
    /// 该阶段是否需要重启交接方可完成清理。
    #[must_use]
    pub const fn requires_restart(self) -> bool {
        matches!(self, Self::OnRestartCold)
    }

    /// 返回稳定的 `snake_case` 标识字符串。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LiveHot => "live_hot",
            Self::InvalidateAndSkipFlush => "invalidate_and_skip_flush",
            Self::OnRestartCold => "on_restart_cold",
        }
    }
}

/// 一键重置预设档位。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResetPreset {
    /// 安全清理：仅包含 [`ResetRiskTier::SafeCache`] 目标。
    Safe,
    /// 软重置：包含 [`ResetRiskTier::SafeCache`] 与 [`ResetRiskTier::PreferenceState`] 目标。
    SoftReset,
    /// 硬重置：包含所有 `default_selected_in_hard_reset == true` 的目标；
    /// 明确排除 `default_selected_in_hard_reset == false` 的受保护目标（如 `DedicatedControl`）。
    HardReset,
}

impl ResetPreset {
    /// 返回稳定的 `snake_case` 标识字符串。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Safe => "safe",
            Self::SoftReset => "soft_reset",
            Self::HardReset => "hard_reset",
        }
    }
}

/// 单个重置/清理目标描述符。
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ResetTarget {
    /// 全局唯一目标 ID（如 `"unbound.settings.all"` 或宿主自定义域 ID）。
    pub id: String,
    /// 逻辑分组域（如 `"settings"`、`"prompts"`、`"cache"`、`"gpu"`、`"data"`）。
    pub domain: String,
    /// 面向 UI 展示的简短标题（强类型多语种文本，支持 7 语种编译期词典校验）。
    pub title: LocalizedText,
    /// 面向 UI 展示的说明文案（强类型多语种文本，支持 7 语种编译期词典校验）。
    pub description: LocalizedText,
    /// 风险分层。
    pub risk_tier: ResetRiskTier,
    /// 执行生命周期阶段。
    pub phase: ResetExecutionPhase,
    /// 在 [`ResetPreset::HardReset`] 预设展开时是否默认勾选。
    ///
    /// `DedicatedControl` 等受保护控制决策必须设为 `false`，仅允许用户显式勾选。
    pub default_selected_in_hard_reset: bool,
    /// 执行前是否要求显式勾选「确认不可恢复」复选框。
    pub requires_irreversible_ack: bool,
    /// 是否为框架内置目标（`false` 表示宿主应用扩展注册）。
    pub builtin: bool,
}

/// 构建全部框架内置重置/清理目标描述符。
///
/// 其中 [`RESET_TARGET_PROMPT_DECISIONS_DEDICATED`] 严格隔离：
/// `risk_tier = DestructiveData`、`default_selected_in_hard_reset = false`、
/// `requires_irreversible_ack = true`。
#[must_use]
pub fn builtin_framework_reset_targets() -> Vec<ResetTarget> {
    let (settings_all_title, settings_all_desc) = schema_i18n::reset_target_settings_all();
    let (prompt_generic_title, prompt_generic_desc) =
        schema_i18n::reset_target_prompt_decisions_generic();
    let (prompt_dedicated_title, prompt_dedicated_desc) =
        schema_i18n::reset_target_prompt_decisions_dedicated();
    let (popup_sizes_title, popup_sizes_desc) = schema_i18n::reset_target_popup_sizes();
    let (reorder_layout_title, reorder_layout_desc) = schema_i18n::reset_target_reorder_layout();
    let (scroll_persistence_title, scroll_persistence_desc) =
        schema_i18n::reset_target_scroll_persistence();
    let (snapshot_cache_title, snapshot_cache_desc) = schema_i18n::reset_target_snapshot_cache();
    let (workspace_history_title, workspace_history_desc) =
        schema_i18n::reset_target_workspace_closed_history();
    let (gpu_pipeline_title, gpu_pipeline_desc) = schema_i18n::reset_target_gpu_pipeline_cache();
    let (gpu_replay_title, gpu_replay_desc) = schema_i18n::reset_target_gpu_replay_cache();

    vec![
        ResetTarget {
            id: RESET_TARGET_SETTINGS_ALL.to_owned(),
            domain: "settings".to_owned(),
            title: settings_all_title,
            description: settings_all_desc,
            risk_tier: ResetRiskTier::PreferenceState,
            phase: ResetExecutionPhase::LiveHot,
            default_selected_in_hard_reset: true,
            requires_irreversible_ack: false,
            builtin: true,
        },
        ResetTarget {
            id: RESET_TARGET_PROMPT_DECISIONS_GENERIC.to_owned(),
            domain: "prompts".to_owned(),
            title: prompt_generic_title,
            description: prompt_generic_desc,
            risk_tier: ResetRiskTier::PreferenceState,
            phase: ResetExecutionPhase::LiveHot,
            default_selected_in_hard_reset: true,
            requires_irreversible_ack: false,
            builtin: true,
        },
        ResetTarget {
            id: RESET_TARGET_PROMPT_DECISIONS_DEDICATED.to_owned(),
            domain: "prompts".to_owned(),
            title: prompt_dedicated_title,
            description: prompt_dedicated_desc,
            risk_tier: ResetRiskTier::DestructiveData,
            phase: ResetExecutionPhase::LiveHot,
            default_selected_in_hard_reset: false,
            requires_irreversible_ack: true,
            builtin: true,
        },
        ResetTarget {
            id: RESET_TARGET_POPUP_SIZES.to_owned(),
            domain: "ui_state".to_owned(),
            title: popup_sizes_title,
            description: popup_sizes_desc,
            risk_tier: ResetRiskTier::PreferenceState,
            phase: ResetExecutionPhase::LiveHot,
            default_selected_in_hard_reset: true,
            requires_irreversible_ack: false,
            builtin: true,
        },
        ResetTarget {
            id: RESET_TARGET_REORDER_LAYOUT.to_owned(),
            domain: "ui_state".to_owned(),
            title: reorder_layout_title,
            description: reorder_layout_desc,
            risk_tier: ResetRiskTier::PreferenceState,
            phase: ResetExecutionPhase::LiveHot,
            default_selected_in_hard_reset: true,
            requires_irreversible_ack: false,
            builtin: true,
        },
        ResetTarget {
            id: RESET_TARGET_SCROLL_PERSISTENCE.to_owned(),
            domain: "ui_state".to_owned(),
            title: scroll_persistence_title,
            description: scroll_persistence_desc,
            risk_tier: ResetRiskTier::SafeCache,
            phase: ResetExecutionPhase::LiveHot,
            default_selected_in_hard_reset: true,
            requires_irreversible_ack: false,
            builtin: true,
        },
        ResetTarget {
            id: RESET_TARGET_SNAPSHOT_CACHE.to_owned(),
            domain: "cache".to_owned(),
            title: snapshot_cache_title,
            description: snapshot_cache_desc,
            risk_tier: ResetRiskTier::SafeCache,
            phase: ResetExecutionPhase::LiveHot,
            default_selected_in_hard_reset: true,
            requires_irreversible_ack: false,
            builtin: true,
        },
        ResetTarget {
            id: RESET_TARGET_WORKSPACE_CLOSED_HISTORY.to_owned(),
            domain: "workspace".to_owned(),
            title: workspace_history_title,
            description: workspace_history_desc,
            risk_tier: ResetRiskTier::PreferenceState,
            phase: ResetExecutionPhase::LiveHot,
            default_selected_in_hard_reset: true,
            requires_irreversible_ack: false,
            builtin: true,
        },
        ResetTarget {
            id: RESET_TARGET_GPU_PIPELINE_CACHE.to_owned(),
            domain: "gpu".to_owned(),
            title: gpu_pipeline_title,
            description: gpu_pipeline_desc,
            risk_tier: ResetRiskTier::SafeCache,
            phase: ResetExecutionPhase::InvalidateAndSkipFlush,
            default_selected_in_hard_reset: true,
            requires_irreversible_ack: false,
            builtin: true,
        },
        ResetTarget {
            id: RESET_TARGET_GPU_REPLAY_CACHE.to_owned(),
            domain: "gpu".to_owned(),
            title: gpu_replay_title,
            description: gpu_replay_desc,
            risk_tier: ResetRiskTier::SafeCache,
            phase: ResetExecutionPhase::LiveHot,
            default_selected_in_hard_reset: true,
            requires_irreversible_ack: false,
            builtin: true,
        },
    ]
}

/// 由 [`ResetTargetRegistry::plan_targets`] / [`ResetTargetRegistry::plan_preset`] 生成的有序执行计划。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResetTargetPlan {
    /// 已按 [`ResetExecutionPhase`] 稳定排序（`LiveHot` → `InvalidateAndSkipFlush` → `OnRestartCold`）的目标列表。
    pub targets: Vec<ResetTarget>,
    /// 请求中包含但未在注册表登记的未知目标 ID（按去重后的请求顺序保留）。
    pub unknown_ids: Vec<String>,
    /// 是否包含至少一个 [`ResetExecutionPhase::OnRestartCold`] 目标。
    pub requires_restart: bool,
    /// 是否包含至少一个 `requires_irreversible_ack == true` 的目标。
    pub requires_irreversible_ack: bool,
}

impl ResetTargetPlan {
    /// 计划中是否没有可执行目标。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.targets.is_empty()
    }

    /// 返回按执行序排列的目标 ID 切片列表。
    #[must_use]
    pub fn target_ids(&self) -> Vec<&str> {
        self.targets.iter().map(|t| t.id.as_str()).collect()
    }

    /// 返回无需重启的即时目标（`LiveHot` 与 `InvalidateAndSkipFlush`）。
    #[must_use]
    pub fn immediate_targets(&self) -> Vec<&ResetTarget> {
        self.targets
            .iter()
            .filter(|t| !t.phase.requires_restart())
            .collect()
    }

    /// 返回需推迟到退出后重启交接执行的目标（`OnRestartCold`）。
    #[must_use]
    pub fn deferred_restart_targets(&self) -> Vec<&ResetTarget> {
        self.targets
            .iter()
            .filter(|t| t.phase.requires_restart())
            .collect()
    }
}

/// 正交统一重置与清理目标注册表（纯内存、零磁盘 I/O）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResetTargetRegistry {
    targets: Vec<ResetTarget>,
}

impl ResetTargetRegistry {
    /// 创建空注册表。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 创建并预注册全部框架内置目标（[`builtin_framework_reset_targets`]）。
    #[must_use]
    pub fn with_builtin_framework_targets() -> Self {
        let mut registry = Self::new();
        registry.register_many(builtin_framework_reset_targets());
        registry
    }

    /// 注册目标；若存在相同 `id`，则原地覆写并返回被替换的旧描述符。
    pub fn register(&mut self, target: ResetTarget) -> Option<ResetTarget> {
        if let Some(existing) = self.targets.iter_mut().find(|t| t.id == target.id) {
            Some(std::mem::replace(existing, target))
        } else {
            self.targets.push(target);
            None
        }
    }

    /// 批量注册目标。
    pub fn register_many<I>(&mut self, targets: I)
    where
        I: IntoIterator<Item = ResetTarget>,
    {
        for target in targets {
            let _ = self.register(target);
        }
    }

    /// 移除指定 ID 的目标。
    pub fn unregister(&mut self, id: &str) -> Option<ResetTarget> {
        let pos = self.targets.iter().position(|t| t.id == id)?;
        Some(self.targets.remove(pos))
    }

    /// 按 ID 查询目标描述符。
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&ResetTarget> {
        self.targets.iter().find(|t| t.id == id)
    }

    /// 判断目标 ID 是否已注册。
    #[must_use]
    pub fn contains(&self, id: &str) -> bool {
        self.targets.iter().any(|t| t.id == id)
    }

    /// 返回已注册目标总数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.targets.len()
    }

    /// 注册表是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.targets.is_empty()
    }

    /// 按注册顺序遍历全部目标。
    pub fn iter(&self) -> impl Iterator<Item = &ResetTarget> {
        self.targets.iter()
    }

    /// 返回指定风险分层的全部目标（保留注册顺序）。
    #[must_use]
    pub fn targets_by_tier(&self, tier: ResetRiskTier) -> Vec<&ResetTarget> {
        self.targets
            .iter()
            .filter(|t| t.risk_tier == tier)
            .collect()
    }

    /// 按风险分层分组返回目标集合（按 `SafeCache`、`PreferenceState`、`DestructiveData` 有序排列）。
    #[must_use]
    pub fn grouped_by_tier(&self) -> BTreeMap<ResetRiskTier, Vec<&ResetTarget>> {
        let mut grouped: BTreeMap<ResetRiskTier, Vec<&ResetTarget>> = BTreeMap::new();
        for target in &self.targets {
            grouped.entry(target.risk_tier).or_default().push(target);
        }
        grouped
    }

    /// 按预设档位展开目标列表，并严格按
    /// `LiveHot` → `InvalidateAndSkipFlush` → `OnRestartCold` 稳定排序。
    #[must_use]
    pub fn expand_preset(&self, preset: ResetPreset) -> Vec<&ResetTarget> {
        let mut matched: Vec<&ResetTarget> = self
            .targets
            .iter()
            .filter(|t| match preset {
                ResetPreset::Safe => t.risk_tier == ResetRiskTier::SafeCache,
                ResetPreset::SoftReset => matches!(
                    t.risk_tier,
                    ResetRiskTier::SafeCache | ResetRiskTier::PreferenceState
                ),
                ResetPreset::HardReset => t.default_selected_in_hard_reset,
            })
            .collect();
        matched.sort_by_key(|t| t.phase);
        matched
    }

    /// 按预设档位生成有序执行计划。
    #[must_use]
    pub fn plan_preset(&self, preset: ResetPreset) -> ResetTargetPlan {
        let targets: Vec<ResetTarget> = self.expand_preset(preset).into_iter().cloned().collect();
        let requires_restart = targets.iter().any(|t| t.phase.requires_restart());
        let requires_irreversible_ack = targets.iter().any(|t| t.requires_irreversible_ack);
        ResetTargetPlan {
            targets,
            unknown_ids: Vec::new(),
            requires_restart,
            requires_irreversible_ack,
        }
    }

    /// 根据用户/宿主勾选的目标 ID 列表生成去重、有序的执行计划。
    ///
    /// 返回的 `targets` 严格按 `LiveHot` → `InvalidateAndSkipFlush` → `OnRestartCold`
    /// 稳定排序，并自动标记是否包含 `OnRestartCold` 与 `requires_irreversible_ack`。
    #[must_use]
    pub fn plan_targets<I, S>(&self, selected_ids: I) -> ResetTargetPlan
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut seen_known: BTreeSet<&str> = BTreeSet::new();
        let mut seen_unknown: BTreeSet<String> = BTreeSet::new();
        let mut targets = Vec::new();
        let mut unknown_ids = Vec::new();

        for raw_id in selected_ids {
            let id = raw_id.as_ref();
            if let Some(target) = self.get(id) {
                if seen_known.insert(target.id.as_str()) {
                    targets.push(target.clone());
                }
            } else if !seen_unknown.contains(id) {
                let owned = id.to_owned();
                seen_unknown.insert(owned.clone());
                unknown_ids.push(owned);
            }
        }

        targets.sort_by_key(|t| t.phase);
        let requires_restart = targets.iter().any(|t| t.phase.requires_restart());
        let requires_irreversible_ack = targets.iter().any(|t| t.requires_irreversible_ack);

        ResetTargetPlan {
            targets,
            unknown_ids,
            requires_restart,
            requires_irreversible_ack,
        }
    }
}

/// 单个目标的执行状态。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ResetTargetStatus {
    /// 已成功完成重置或清理。
    Succeeded,
    /// 已跳过（如无变更、策略排除或环境不支持）。
    Skipped {
        /// 跳过原因说明。
        reason: String,
    },
    /// 已推迟至退出后重启交接阶段执行冷清理。
    DeferredToRestart,
    /// 执行失败（按 best-effort 语义记录，绝不静默吞错）。
    Failed {
        /// 失败原因说明。
        reason: String,
    },
}

/// 单个目标的执行结果记录。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResetTargetOutcome {
    /// 目标唯一 ID。
    pub target_id: String,
    /// 执行阶段。
    pub phase: ResetExecutionPhase,
    /// 执行状态。
    pub status: ResetTargetStatus,
}

/// 统一重置/清理执行汇总报告。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResetExecutionReport {
    /// 各目标执行明细。
    pub outcomes: Vec<ResetTargetOutcome>,
}

/// 维护报告与待执行重置计划 JSON 反序列化体积上限（256 KiB），防止超大输入导致过度分配。
pub const MAX_MAINTENANCE_JSON_BYTES: usize = 256 * 1024;

impl ResetExecutionReport {
    /// 创建空报告。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 追加一条目标执行记录。
    pub fn push(&mut self, outcome: ResetTargetOutcome) {
        self.outcomes.push(outcome);
    }

    /// 统计成功目标数量。
    #[must_use]
    pub fn succeeded_count(&self) -> usize {
        self.outcomes
            .iter()
            .filter(|o| matches!(o.status, ResetTargetStatus::Succeeded))
            .count()
    }

    /// 统计失败目标数量。
    #[must_use]
    pub fn failed_count(&self) -> usize {
        self.outcomes
            .iter()
            .filter(|o| matches!(o.status, ResetTargetStatus::Failed { .. }))
            .count()
    }

    /// 统计跳过目标数量。
    #[must_use]
    pub fn skipped_count(&self) -> usize {
        self.outcomes
            .iter()
            .filter(|o| matches!(o.status, ResetTargetStatus::Skipped { .. }))
            .count()
    }

    /// 统计推迟到重启执行的目标数量。
    #[must_use]
    pub fn deferred_count(&self) -> usize {
        self.outcomes
            .iter()
            .filter(|o| matches!(o.status, ResetTargetStatus::DeferredToRestart))
            .count()
    }

    /// 是否存在至少一项失败记录。
    #[must_use]
    pub fn has_failures(&self) -> bool {
        self.outcomes
            .iter()
            .any(|o| matches!(o.status, ResetTargetStatus::Failed { .. }))
    }

    /// 是否存在至少一项推迟至重启执行的目标。
    #[must_use]
    pub fn has_deferred_restart(&self) -> bool {
        self.outcomes
            .iter()
            .any(|o| matches!(o.status, ResetTargetStatus::DeferredToRestart))
    }

    /// 序列化为 JSON 字符串。
    pub fn to_json_string(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// 从 JSON 字符串反序列化。
    pub fn from_json_str(json: &str) -> Result<Self, serde_json::Error> {
        if json.len() > MAX_MAINTENANCE_JSON_BYTES {
            return Err(serde::de::Error::custom(format!(
                "maintenance report JSON exceeds maximum size of {MAX_MAINTENANCE_JSON_BYTES} bytes"
            )));
        }
        serde_json::from_str(json)
    }
}

/// 将内置目标 [`RESET_TARGET_SETTINGS_ALL`] 组合委托给既有 [`SettingsStore::reset`]`(&ResetLevel::All)`。
///
/// - 至少一项设置被实际复位时返回 [`ResetTargetStatus::Succeeded`]；
/// - 全部可重置项已处于默认值时返回 [`ResetTargetStatus::Skipped`]；
/// - 底层返回错误时映射为 [`ResetTargetStatus::Failed`]。
pub fn execute_settings_all_target(store: &mut SettingsStore) -> ResetTargetOutcome {
    let status = match store.reset(&ResetLevel::All) {
        Ok((outcome, _patch)) if outcome.any_changed() => ResetTargetStatus::Succeeded,
        Ok((outcome, _patch)) => {
            let reason = if outcome.skipped_keys.is_empty() {
                "all settings already at default values".to_owned()
            } else {
                format!(
                    "all resettable settings already at default values ({} skipped by ResetScope)",
                    outcome.skipped_keys.len()
                )
            };
            ResetTargetStatus::Skipped { reason }
        }
        Err(err) => ResetTargetStatus::Failed {
            reason: err.to_string(),
        },
    };

    ResetTargetOutcome {
        target_id: RESET_TARGET_SETTINGS_ALL.to_owned(),
        phase: ResetExecutionPhase::LiveHot,
        status,
    }
}

/// 跨重启交接的待执行冷清理计划（纯内存 JSON 契约，由宿主应用负责原子夺取与消费）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingResetPlan {
    /// 协议版本号，当前固定为 [`CURRENT_PENDING_RESET_PLAN_SCHEMA_VERSION`]。
    pub schema_version: u32,
    /// 创建时间戳（Unix 毫秒）。
    pub created_at_unix_ms: i64,
    /// 待在冷启动阶段执行的目标 ID 列表。
    pub target_ids: Vec<String>,
    /// 清理后是否同步复位宿主启动健康哨兵异常计数，防止误触安全模式。
    pub reset_boot_sentinel: bool,
}

/// [`PendingResetPlan`] 反序列化与校验错误。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingResetPlanError {
    /// JSON 解析失败。
    Json(String),
    /// `schema_version` 高于当前支持上限（拒写拒执行保护）。
    UnsupportedSchemaVersion {
        /// 文档中的版本号。
        found: u32,
        /// 当前实现支持的最高版本号。
        max_supported: u32,
    },
    /// `schema_version` 非法（如 `0`）。
    InvalidSchemaVersion(u32),
    /// `target_ids` 为空，无可执行目标。
    EmptyTargets,
    /// `target_ids` 中包含空字符串或纯空白目标 ID。
    EmptyTargetId,
}

impl fmt::Display for PendingResetPlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(msg) => write!(f, "failed to parse pending reset plan JSON: {msg}"),
            Self::UnsupportedSchemaVersion {
                found,
                max_supported,
            } => write!(
                f,
                "unsupported pending reset plan schema_version {found} (max supported: {max_supported})"
            ),
            Self::InvalidSchemaVersion(found) => {
                write!(f, "invalid pending reset plan schema_version {found}")
            }
            Self::EmptyTargets => write!(f, "pending reset plan target_ids must not be empty"),
            Self::EmptyTargetId => {
                write!(
                    f,
                    "pending reset plan target_ids must not contain empty entries"
                )
            }
        }
    }
}

impl std::error::Error for PendingResetPlanError {}

impl PendingResetPlan {
    /// 使用当前协议版本号创建待执行冷清理计划。
    #[must_use]
    pub fn new(
        created_at_unix_ms: i64,
        target_ids: Vec<String>,
        reset_boot_sentinel: bool,
    ) -> Self {
        Self {
            schema_version: CURRENT_PENDING_RESET_PLAN_SCHEMA_VERSION,
            created_at_unix_ms,
            target_ids,
            reset_boot_sentinel,
        }
    }

    /// 校验计划版本号与目标清单合法性。
    pub fn validate(&self) -> Result<(), PendingResetPlanError> {
        if self.schema_version == 0 {
            return Err(PendingResetPlanError::InvalidSchemaVersion(
                self.schema_version,
            ));
        }
        if self.schema_version > CURRENT_PENDING_RESET_PLAN_SCHEMA_VERSION {
            return Err(PendingResetPlanError::UnsupportedSchemaVersion {
                found: self.schema_version,
                max_supported: CURRENT_PENDING_RESET_PLAN_SCHEMA_VERSION,
            });
        }
        if self.target_ids.is_empty() {
            return Err(PendingResetPlanError::EmptyTargets);
        }
        if self.target_ids.iter().any(|id| id.trim().is_empty()) {
            return Err(PendingResetPlanError::EmptyTargetId);
        }
        Ok(())
    }

    /// 序列化为 JSON 字符串。
    pub fn to_json_string(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// 从 JSON 字符串反序列化并执行严格契约校验。
    pub fn from_json_str(json: &str) -> Result<Self, PendingResetPlanError> {
        if json.len() > MAX_MAINTENANCE_JSON_BYTES {
            return Err(PendingResetPlanError::Json(format!(
                "pending reset plan JSON exceeds maximum size of {MAX_MAINTENANCE_JSON_BYTES} bytes"
            )));
        }
        let plan: Self =
            serde_json::from_str(json).map_err(|e| PendingResetPlanError::Json(e.to_string()))?;
        plan.validate()?;
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn custom_target(
        id: &str,
        risk_tier: ResetRiskTier,
        phase: ResetExecutionPhase,
        default_selected_in_hard_reset: bool,
        requires_irreversible_ack: bool,
    ) -> ResetTarget {
        ResetTarget {
            id: id.to_owned(),
            domain: "host_app".to_owned(),
            title: LocalizedText::new(id),
            description: LocalizedText::new(format!("Host app target {id}")),
            risk_tier,
            phase,
            default_selected_in_hard_reset,
            requires_irreversible_ack,
            builtin: false,
        }
    }

    #[test]
    fn execution_phase_ordering_is_strict() {
        assert!(ResetExecutionPhase::LiveHot < ResetExecutionPhase::InvalidateAndSkipFlush);
        assert!(ResetExecutionPhase::InvalidateAndSkipFlush < ResetExecutionPhase::OnRestartCold);
        assert!(!ResetExecutionPhase::LiveHot.requires_restart());
        assert!(!ResetExecutionPhase::InvalidateAndSkipFlush.requires_restart());
        assert!(ResetExecutionPhase::OnRestartCold.requires_restart());
    }

    #[test]
    fn builtin_registry_contains_all_expected_targets_and_isolates_dedicated_control() {
        let registry = ResetTargetRegistry::with_builtin_framework_targets();
        let expected_ids = [
            RESET_TARGET_SETTINGS_ALL,
            RESET_TARGET_PROMPT_DECISIONS_GENERIC,
            RESET_TARGET_PROMPT_DECISIONS_DEDICATED,
            RESET_TARGET_POPUP_SIZES,
            RESET_TARGET_REORDER_LAYOUT,
            RESET_TARGET_SCROLL_PERSISTENCE,
            RESET_TARGET_SNAPSHOT_CACHE,
            RESET_TARGET_WORKSPACE_CLOSED_HISTORY,
            RESET_TARGET_GPU_PIPELINE_CACHE,
            RESET_TARGET_GPU_REPLAY_CACHE,
        ];
        assert_eq!(registry.len(), expected_ids.len());
        for id in expected_ids {
            assert!(registry.contains(id), "missing built-in target: {id}");
        }

        let dedicated = registry
            .get(RESET_TARGET_PROMPT_DECISIONS_DEDICATED)
            .expect("dedicated control target must exist");
        assert_eq!(dedicated.risk_tier, ResetRiskTier::DestructiveData);
        assert!(!dedicated.default_selected_in_hard_reset);
        assert!(dedicated.requires_irreversible_ack);
        assert!(dedicated.builtin);

        let pipeline_cache = registry
            .get(RESET_TARGET_GPU_PIPELINE_CACHE)
            .expect("gpu pipeline cache target must exist");
        assert_eq!(
            pipeline_cache.phase,
            ResetExecutionPhase::InvalidateAndSkipFlush
        );
        assert_eq!(pipeline_cache.risk_tier, ResetRiskTier::SafeCache);
    }

    #[test]
    fn register_overwrites_in_place_and_groups_by_tier() {
        let mut registry = ResetTargetRegistry::new();
        assert!(
            registry
                .register(custom_target(
                    "host.cache.thumbs",
                    ResetRiskTier::SafeCache,
                    ResetExecutionPhase::LiveHot,
                    true,
                    false,
                ))
                .is_none()
        );
        let replaced = registry
            .register(custom_target(
                "host.cache.thumbs",
                ResetRiskTier::PreferenceState,
                ResetExecutionPhase::LiveHot,
                true,
                false,
            ))
            .expect("re-registering same id should overwrite and return old");
        assert_eq!(replaced.risk_tier, ResetRiskTier::SafeCache);
        assert_eq!(registry.len(), 1);

        let grouped = registry.grouped_by_tier();
        assert!(!grouped.contains_key(&ResetRiskTier::SafeCache));
        assert_eq!(
            grouped
                .get(&ResetRiskTier::PreferenceState)
                .map(Vec::len)
                .unwrap_or(0),
            1
        );
    }

    #[test]
    fn presets_filter_correctly_and_exclude_dedicated_control() {
        let mut registry = ResetTargetRegistry::with_builtin_framework_targets();
        registry.register(custom_target(
            "host.db.main",
            ResetRiskTier::DestructiveData,
            ResetExecutionPhase::OnRestartCold,
            true,
            true,
        ));

        let safe_ids: Vec<&str> = registry
            .expand_preset(ResetPreset::Safe)
            .into_iter()
            .map(|t| t.id.as_str())
            .collect();
        assert!(safe_ids.contains(&RESET_TARGET_SNAPSHOT_CACHE));
        assert!(safe_ids.contains(&RESET_TARGET_GPU_PIPELINE_CACHE));
        assert!(safe_ids.contains(&RESET_TARGET_GPU_REPLAY_CACHE));
        assert!(safe_ids.contains(&RESET_TARGET_SCROLL_PERSISTENCE));
        assert!(!safe_ids.contains(&RESET_TARGET_SETTINGS_ALL));
        assert!(!safe_ids.contains(&RESET_TARGET_PROMPT_DECISIONS_GENERIC));
        assert!(!safe_ids.contains(&RESET_TARGET_PROMPT_DECISIONS_DEDICATED));
        assert!(!safe_ids.contains(&"host.db.main"));
        // Safe preset ends with InvalidateAndSkipFlush (after LiveHot).
        assert_eq!(safe_ids.last(), Some(&RESET_TARGET_GPU_PIPELINE_CACHE));

        let soft_ids: Vec<&str> = registry
            .expand_preset(ResetPreset::SoftReset)
            .into_iter()
            .map(|t| t.id.as_str())
            .collect();
        assert!(soft_ids.contains(&RESET_TARGET_SETTINGS_ALL));
        assert!(soft_ids.contains(&RESET_TARGET_PROMPT_DECISIONS_GENERIC));
        assert!(soft_ids.contains(&RESET_TARGET_GPU_PIPELINE_CACHE));
        assert!(!soft_ids.contains(&RESET_TARGET_PROMPT_DECISIONS_DEDICATED));
        assert!(!soft_ids.contains(&"host.db.main"));

        let hard_plan = registry.plan_preset(ResetPreset::HardReset);
        let hard_ids = hard_plan.target_ids();
        assert!(hard_ids.contains(&RESET_TARGET_SETTINGS_ALL));
        assert!(hard_ids.contains(&RESET_TARGET_GPU_PIPELINE_CACHE));
        assert!(hard_ids.contains(&"host.db.main"));
        assert!(
            !hard_ids.contains(&RESET_TARGET_PROMPT_DECISIONS_DEDICATED),
            "DedicatedControl must never be selected by default even in HardReset"
        );
        assert!(hard_plan.requires_restart);
        assert!(hard_plan.requires_irreversible_ack);
        assert_eq!(hard_ids.last(), Some(&"host.db.main"));
    }

    #[test]
    fn plan_targets_deduplicates_sorts_stably_and_tracks_flags() {
        let mut registry = ResetTargetRegistry::with_builtin_framework_targets();
        registry.register(custom_target(
            "host.db.main",
            ResetRiskTier::DestructiveData,
            ResetExecutionPhase::OnRestartCold,
            true,
            true,
        ));
        registry.register(custom_target(
            "host.db.ledger",
            ResetRiskTier::DestructiveData,
            ResetExecutionPhase::OnRestartCold,
            false,
            true,
        ));

        let plan = registry.plan_targets([
            "host.db.main",
            RESET_TARGET_GPU_PIPELINE_CACHE,
            "unknown.target",
            RESET_TARGET_SETTINGS_ALL,
            "host.db.ledger",
            RESET_TARGET_SETTINGS_ALL,
            RESET_TARGET_SNAPSHOT_CACHE,
            "unknown.target",
        ]);

        assert_eq!(
            plan.target_ids(),
            vec![
                RESET_TARGET_SETTINGS_ALL,
                RESET_TARGET_SNAPSHOT_CACHE,
                RESET_TARGET_GPU_PIPELINE_CACHE,
                "host.db.main",
                "host.db.ledger",
            ]
        );
        assert_eq!(plan.unknown_ids, vec!["unknown.target".to_owned()]);
        assert!(plan.requires_restart);
        assert!(plan.requires_irreversible_ack);
        assert_eq!(plan.immediate_targets().len(), 3);
        assert_eq!(plan.deferred_restart_targets().len(), 2);

        let live_only_plan =
            registry.plan_targets([RESET_TARGET_SETTINGS_ALL, RESET_TARGET_GPU_PIPELINE_CACHE]);
        assert!(!live_only_plan.requires_restart);
        assert!(!live_only_plan.requires_irreversible_ack);

        let dedicated_plan = registry.plan_targets([RESET_TARGET_PROMPT_DECISIONS_DEDICATED]);
        assert!(!dedicated_plan.requires_restart);
        assert!(dedicated_plan.requires_irreversible_ack);
    }

    #[test]
    fn execute_settings_all_target_delegates_to_settings_store() {
        let mut store = SettingsStore::new();
        let initial = execute_settings_all_target(&mut store);
        assert_eq!(initial.target_id, RESET_TARGET_SETTINGS_ALL);
        assert_eq!(initial.phase, ResetExecutionPhase::LiveHot);
        assert!(matches!(initial.status, ResetTargetStatus::Skipped { .. }));

        store
            .set_value("display.ui_scale", json!(1.5))
            .expect("set display.ui_scale should succeed");
        assert!(!store.modified_keys().is_empty());

        let outcome = execute_settings_all_target(&mut store);
        assert_eq!(outcome.target_id, RESET_TARGET_SETTINGS_ALL);
        assert_eq!(outcome.phase, ResetExecutionPhase::LiveHot);
        assert_eq!(outcome.status, ResetTargetStatus::Succeeded);
        assert!(store.modified_keys().is_empty());
    }

    #[test]
    fn execution_report_counts_and_roundtrips_json() {
        let mut report = ResetExecutionReport::new();
        report.push(ResetTargetOutcome {
            target_id: RESET_TARGET_SETTINGS_ALL.to_owned(),
            phase: ResetExecutionPhase::LiveHot,
            status: ResetTargetStatus::Succeeded,
        });
        report.push(ResetTargetOutcome {
            target_id: RESET_TARGET_SCROLL_PERSISTENCE.to_owned(),
            phase: ResetExecutionPhase::LiveHot,
            status: ResetTargetStatus::Skipped {
                reason: "already empty".to_owned(),
            },
        });
        report.push(ResetTargetOutcome {
            target_id: "host.db.main".to_owned(),
            phase: ResetExecutionPhase::OnRestartCold,
            status: ResetTargetStatus::DeferredToRestart,
        });
        report.push(ResetTargetOutcome {
            target_id: RESET_TARGET_GPU_PIPELINE_CACHE.to_owned(),
            phase: ResetExecutionPhase::InvalidateAndSkipFlush,
            status: ResetTargetStatus::Failed {
                reason: "permission denied".to_owned(),
            },
        });

        assert_eq!(report.succeeded_count(), 1);
        assert_eq!(report.skipped_count(), 1);
        assert_eq!(report.deferred_count(), 1);
        assert_eq!(report.failed_count(), 1);
        assert!(report.has_failures());
        assert!(report.has_deferred_restart());

        let encoded = report.to_json_string().expect("serialize report");
        let decoded = ResetExecutionReport::from_json_str(&encoded).expect("deserialize report");
        assert_eq!(decoded, report);
    }

    #[test]
    fn pending_reset_plan_roundtrips_and_validates() {
        let plan = PendingResetPlan::new(
            1_766_189_820_000,
            vec!["host.db.main".to_owned(), "host.db.ledger".to_owned()],
            true,
        );
        assert_eq!(
            plan.schema_version,
            CURRENT_PENDING_RESET_PLAN_SCHEMA_VERSION
        );
        let raw = plan.to_json_string().expect("serialize plan");
        let value: serde_json::Value = serde_json::from_str(&raw).expect("parse json value");
        assert_eq!(value["schema_version"], json!(1));
        assert_eq!(value["created_at_unix_ms"], json!(1_766_189_820_000i64));
        assert_eq!(
            value["target_ids"],
            json!(["host.db.main", "host.db.ledger"])
        );
        assert_eq!(value["reset_boot_sentinel"], json!(true));

        let decoded = PendingResetPlan::from_json_str(&raw).expect("deserialize valid plan");
        assert_eq!(decoded, plan);

        let future_json = r#"{"schema_version":99,"created_at_unix_ms":1,"target_ids":["host.db.main"],"reset_boot_sentinel":true}"#;
        assert_eq!(
            PendingResetPlan::from_json_str(future_json),
            Err(PendingResetPlanError::UnsupportedSchemaVersion {
                found: 99,
                max_supported: CURRENT_PENDING_RESET_PLAN_SCHEMA_VERSION,
            })
        );

        let zero_version_json = r#"{"schema_version":0,"created_at_unix_ms":1,"target_ids":["host.db.main"],"reset_boot_sentinel":false}"#;
        assert_eq!(
            PendingResetPlan::from_json_str(zero_version_json),
            Err(PendingResetPlanError::InvalidSchemaVersion(0))
        );

        let empty_targets_json = r#"{"schema_version":1,"created_at_unix_ms":1,"target_ids":[],"reset_boot_sentinel":false}"#;
        assert_eq!(
            PendingResetPlan::from_json_str(empty_targets_json),
            Err(PendingResetPlanError::EmptyTargets)
        );

        let blank_target_id_json = r#"{"schema_version":1,"created_at_unix_ms":1,"target_ids":["  "],"reset_boot_sentinel":false}"#;
        assert_eq!(
            PendingResetPlan::from_json_str(blank_target_id_json),
            Err(PendingResetPlanError::EmptyTargetId)
        );
    }

    #[test]
    fn builtin_reset_targets_support_all_seven_locales_and_isolate_zh_tw() {
        use unbound_i18n::Locale;

        let targets = builtin_framework_reset_targets();
        assert_eq!(targets.len(), 10);

        for target in &targets {
            for locale in Locale::ALL {
                let title = target.title.resolve(locale);
                let desc = target.description.resolve(locale);
                assert!(
                    !title.trim().is_empty(),
                    "empty title for {} in {:?}",
                    target.id,
                    locale
                );
                assert!(
                    !desc.trim().is_empty(),
                    "empty description for {} in {:?}",
                    target.id,
                    locale
                );
            }

            assert_ne!(
                target.title.resolve(Locale::ZhCn),
                target.title.resolve(Locale::ZhTw),
                "zh-TW title must not silently reuse zh-CN for {}",
                target.id
            );
            assert_ne!(
                target.description.resolve(Locale::ZhCn),
                target.description.resolve(Locale::ZhTw),
                "zh-TW description must not silently reuse zh-CN for {}",
                target.id
            );
        }
    }

    #[test]
    fn from_json_str_rejects_oversized_payloads() {
        let oversized = " ".repeat(MAX_MAINTENANCE_JSON_BYTES + 1);
        assert!(ResetExecutionReport::from_json_str(&oversized).is_err());
        match PendingResetPlan::from_json_str(&oversized) {
            Err(PendingResetPlanError::Json(msg)) => {
                assert!(msg.contains("maximum size"), "unexpected msg: {msg}");
            }
            other => panic!("expected Json size-limit error, got {other:?}"),
        }
    }
}
