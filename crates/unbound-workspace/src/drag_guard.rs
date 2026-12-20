//! 框架级多层防误触拖拽守卫状态机与强类型落盘门禁（ADR-0140）。
//!
//! 本模块纯逻辑、零平台、零渲染、零磁盘 I/O，严禁读取系统实时墙钟或任何测试期门控绕过，
//! 全程由显式单调时间戳 `now_ms: u64` 确定性驱动。
//!
//! 四层正交防误触架构：
//! 1. **起拖消歧层（Source Gate）**：高风险载荷默认 `8.0dp`（重排 `6.0dp`），保留 `280ms` 双击防抖护栏并在位移 `>= 18.0dp` 时提前解锁，越阈值即刻跟手预览；
//! 2. **意图武装层（Intent Arming Guard）**：越阈值后进入 `Arming` 态，须同时满足拖拽持续时长 `>= 280ms` 且有效离原点位移 `>= 16.0dp` 才晋升 `Armed`，未武装松手裁决 `AccidentalQuickRelease`；
//! 3. **目标切换防抖与分级停留层（Target Dwell + Risk-Tiered Hold）**：切换稳定 [`DropTargetId`] 重置驻留计时，按 [`DropSafetyClass`] 分级执行停留门控（含 `3500ms` 连拖记忆窗口，且 `Copy` 语义自动将 `Mutating` 降档为 `Reversible`）；
//! 4. **原点取消与自落拦截层（Origin Cancel Zone & Self-Drop Guard）**：落回原点 `<= 14.0dp` 裁决 `ReturnedToOrigin`，落点与源条目或源容器同源裁决 `SelfDrop`。
//!
//! 类型安全门禁：
//! - [`DropCommitGrant`] 采用私有字段构造，**唯一签发入口**为 [`DragGuardSession::evaluate_release`]，
//!   下游应用与内置控件的最终落盘执行函数消费该凭证即可在编译期杜绝绕过守卫的旁路提交。

use serde::{Deserialize, Serialize};

use crate::drag::{
    ActiveDragKind, DEFAULT_DOUBLE_CLICK_GUARD_MS, DEFAULT_HOLD_GATE_CHAIN_WINDOW_MS,
    DragSessionArbitrator, DropEffect, DropResponse, DropSafetyClass, resolve_effective_safety,
};

// ============================================================================
// 默认参数与安全下限常量（ADR-0140）
// ============================================================================

/// `DataPayload` / `InteractiveMenu` 默认起拖位移阈值（dp）。
pub const DEFAULT_GUARD_DRAG_START_DP: f64 = 8.0;

/// `LayoutReorder` 默认起拖位移阈值（dp）。
pub const DEFAULT_GUARD_REORDER_DRAG_START_DP: f64 = 6.0;

/// 双击防抖窗口内大位移提前解锁起拖阈值（dp）。
pub const DEFAULT_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP: f64 = 18.0;

/// `DataPayload` 意图武装最小拖拽持续时长（ms）。
pub const DEFAULT_GUARD_INTENT_MS: u64 = 280;

/// `LayoutReorder` 意图武装最小拖拽持续时长（ms）。
pub const DEFAULT_GUARD_REORDER_INTENT_MS: u64 = 120;

/// `DataPayload` 意图武装最小有效离原点位移（dp）。
pub const DEFAULT_GUARD_INTENT_DISTANCE_DP: f64 = 16.0;

/// 原点取消区半径（dp，含边界 `<= 14.0dp`）。
pub const DEFAULT_GUARD_ORIGIN_CANCEL_RADIUS_DP: f64 = 14.0;

/// `Destructive` 高危落点首次停留确认时长（ms）。
pub const DEFAULT_GUARD_DESTRUCTIVE_HOLD_MS: u64 = 500;

/// `Destructive` 高危落点连拖窗口内停留确认时长（ms）。
pub const DEFAULT_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS: u64 = 200;

/// `Mutating` 变更落点首次停留确认时长（ms）。
pub const DEFAULT_GUARD_MUTATING_DWELL_MS: u64 = 220;

/// `Mutating` 变更落点连拖窗口内停留确认时长（ms）。
pub const DEFAULT_GUARD_MUTATING_CHAIN_DWELL_MS: u64 = 140;

/// `Reversible` 可逆落点首次停留确认时长（ms）。
pub const DEFAULT_GUARD_REVERSIBLE_DWELL_MS: u64 = 60;

/// `Reversible` 可逆落点连拖窗口内停留确认时长（ms）。
pub const DEFAULT_GUARD_REVERSIBLE_CHAIN_DWELL_MS: u64 = 40;

/// `ExternalInbound` 外部拖入针对 `Mutating` 目标的切换防抖时长（ms）。
pub const DEFAULT_GUARD_EXTERNAL_MUTATING_DWELL_MS: u64 = 80;

/// `ExternalInbound` 外部拖入针对 `Reversible` 或连拖 `Mutating` 目标的切换防抖时长（ms）。
pub const DEFAULT_GUARD_EXTERNAL_REVERSIBLE_DWELL_MS: u64 = 40;

/// 快速连拖记忆窗口默认时长（ms）。
pub const DEFAULT_GUARD_CHAIN_WINDOW_MS: u64 = DEFAULT_HOLD_GATE_CHAIN_WINDOW_MS;

/// 安全下限：起拖位移阈值（dp）。
pub const MIN_GUARD_DRAG_START_DP: f64 = 5.0;

/// 安全下限：意图武装最小时长（ms）。
pub const MIN_GUARD_INTENT_MS: u64 = 120;

/// 安全下限：意图武装最小有效位移（dp）。
pub const MIN_GUARD_INTENT_DISTANCE_DP: f64 = 10.0;

/// 安全下限：常规目标切换停留防抖时长（ms）。
pub const MIN_GUARD_TARGET_DWELL_MS: u64 = 40;

/// 安全下限：`Destructive` 高危落点首次停留时长（ms）。
pub const MIN_GUARD_DESTRUCTIVE_HOLD_MS: u64 = 250;

/// 安全下限：`Destructive` 高危落点连拖停留时长（ms）。
pub const MIN_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS: u64 = 100;

/// 安全下限：原点取消半径（dp）。
pub const MIN_GUARD_ORIGIN_CANCEL_RADIUS_DP: f64 = 8.0;

/// 安全下限：双击期提前解锁位移（dp）。
pub const MIN_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP: f64 = 12.0;

// ============================================================================
// 基础标识、档位与视觉态类型
// ============================================================================

/// 投放目标的稳定唯一标识（用于目标切换防抖计时重置与自落拦截）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DropTargetId(pub u64);

impl DropTargetId {
    /// 构造稳定投放目标标识。
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// 返回底层数值标识。
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// 六档正交拖拽防误触策略档案。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DragGuardProfile {
    /// 直接操纵控件（`Slider`、`SplitPane`、`ScrollBar`、`ColumnHeaderBar`、`Marquee`、画布平移缩放、文本框选）：
    /// 0ms 豁免延迟，仅接入 [`DragSessionArbitrator`] 互斥防串台。
    DirectManipulation,
    /// 工作区拓扑拖拽（`TabDrag`、`WindowDrag`）：
    /// 维持 ADR-0067 独立真窗视觉与 `36dp / 80ms / 12dp` 滞回，仅对齐全局仲裁与 `Esc` 取消。
    WorkspaceTopology,
    /// 布局与列表项重排（`ItemReorder`、`ReorderableList`、导航树/收藏/列头/工具栏重排）：
    /// 轻量防误触（`6.0dp` 起拖 + `120ms` 意图时长 + 原点取消 + 强制 `Esc` 取消）。
    LayoutReorder,
    /// 进程内文件、资产与数据载荷拖拽：完整四层正交防误触门控。
    #[default]
    DataPayload,
    /// 操作系统外部拖入（含提权 `WM_DROPFILES`）：
    /// 初始即 `Armed`，但强制保留目标切换防抖（`80ms`/`40ms`）与 `Destructive` 完整长按武装（`500ms`/`200ms`）。
    ExternalInbound,
    /// 交互菜单模式拖拽（右键拖拽或 `Alt` 菜单模式拖拽）：
    /// 仅保留 `8.0dp` 起拖防抖动，豁免意图时长与落点停留门控（松手即弹确认菜单）。
    InteractiveMenu,
}

/// 框架级防误触拖拽守卫灵敏度预设（与 [`DragGuardConfig::enabled`] 显式开关正交，严禁提供 `Off` 或 `Disabled` 档位）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DragGuardPreset {
    /// 默认平衡档位（ADR-0140 标准参数）。
    #[default]
    Standard,
    /// 严格防护档位（更长的意图武装与停留确认时长，适合高危资产库或触控板防误触）。
    Strict,
    /// 敏捷防护档位（贴近安全下限但仍强制执行完整四层门控，适合高频整理场景）。
    Relaxed,
}

/// [`DragGuardSession`] 的公开生命周期阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DragGuardPhase {
    /// 空闲态，无活跃手势。
    #[default]
    Idle,
    /// 已按下指针，等待越过起拖消歧门控（此时松手保留单击）。
    Pending,
    /// 已越过起拖门控并展示跟手预览，但尚未同时满足意图时长与有效位移（松手裁决 `AccidentalQuickRelease`）。
    Arming,
    /// 已完成意图武装（跨本进程窗口或折返原窗均不得回退至 `Arming`）。
    Armed,
}

/// 投射给 `DragFeedbackHud` 的结构化防误触守卫视觉状态。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum DragGuardVisualState {
    /// 意图武装阶段（`progress` 为 `0.0..=1.0`，取时长与位移进度的较小值）。
    Arming {
        /// 武装进度（`0.0..=1.0`）。
        progress: f32,
    },
    /// 会话已武装就绪，当前无未完成的目标停留计时。
    Armed,
    /// 正在目标落点执行切换防抖或高危长按停留确认。
    DwellConfirming {
        /// 停留确认进度（`0.0..=1.0`）。
        progress: f32,
        /// 当前是否为 `Destructive` 高危目标（驱动警示样式）。
        destructive: bool,
    },
    /// 指针回到起拖原点取消区内（松手将静默取消）。
    OriginCancel,
}

/// 防误触拖拽守卫裁决取消的具体原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DragGuardCancelReason {
    /// 当前无活跃拖拽会话或尚未越过起拖阈值（保留单击语义）。
    NotDragging,
    /// 在 `Arming` 意图武装阶段提前松手（拦截 80–279ms 或短距快速误甩）。
    AccidentalQuickRelease,
    /// 指针在目标落点上的稳定驻留时长未达到该风险等级所需阈值（拦截末帧擦边误落或高危误松手）。
    TargetDwellNotMet,
    /// 松手时指针落回起拖原点取消半径内（默认 `<= 14.0dp`）。
    ReturnedToOrigin,
    /// 落点与源条目或源容器同源（自落拦截）。
    SelfDrop,
    /// 目标协商结果为 [`DropResponse::Ignore`]、[`DropResponse::Reject`] 或缺少目标标识。
    TargetRejected,
    /// 被用户或系统信号显式取消（如 `Esc`、右键取消、`CaptureLost`、看门狗中断）。
    ExplicitCancel,
}

// ============================================================================
// 纯内存可序列化配置与构造期安全下限钳制（ADR-0062 / ADR-0140）
// ============================================================================

const fn default_true() -> bool {
    true
}

/// 反序列化中介结构，确保外部 JSON/TOML 恢复配置时同样强制执行安全下限钳制。
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(default)]
struct DragGuardConfigRaw {
    #[serde(default = "default_true")]
    enabled: bool,
    drag_start_dp: f64,
    reorder_drag_start_dp: f64,
    double_click_guard_ms: u64,
    double_click_early_unlock_dp: f64,
    min_intent_ms: u64,
    reorder_min_intent_ms: u64,
    min_intent_distance_dp: f64,
    origin_cancel_radius_dp: f64,
    chain_window_ms: u64,
    destructive_hold_ms: u64,
    destructive_chain_hold_ms: u64,
    mutating_dwell_ms: u64,
    mutating_chain_dwell_ms: u64,
    reversible_dwell_ms: u64,
    reversible_chain_dwell_ms: u64,
    external_mutating_dwell_ms: u64,
    external_reversible_dwell_ms: u64,
}

impl Default for DragGuardConfigRaw {
    fn default() -> Self {
        let std_cfg = DragGuardConfig::from_preset(DragGuardPreset::Standard);
        Self {
            enabled: std_cfg.enabled,
            drag_start_dp: std_cfg.drag_start_dp,
            reorder_drag_start_dp: std_cfg.reorder_drag_start_dp,
            double_click_guard_ms: std_cfg.double_click_guard_ms,
            double_click_early_unlock_dp: std_cfg.double_click_early_unlock_dp,
            min_intent_ms: std_cfg.min_intent_ms,
            reorder_min_intent_ms: std_cfg.reorder_min_intent_ms,
            min_intent_distance_dp: std_cfg.min_intent_distance_dp,
            origin_cancel_radius_dp: std_cfg.origin_cancel_radius_dp,
            chain_window_ms: std_cfg.chain_window_ms,
            destructive_hold_ms: std_cfg.destructive_hold_ms,
            destructive_chain_hold_ms: std_cfg.destructive_chain_hold_ms,
            mutating_dwell_ms: std_cfg.mutating_dwell_ms,
            mutating_chain_dwell_ms: std_cfg.mutating_chain_dwell_ms,
            reversible_dwell_ms: std_cfg.reversible_dwell_ms,
            reversible_chain_dwell_ms: std_cfg.reversible_chain_dwell_ms,
            external_mutating_dwell_ms: std_cfg.external_mutating_dwell_ms,
            external_reversible_dwell_ms: std_cfg.external_reversible_dwell_ms,
        }
    }
}

/// 纯内存可序列化防误触拖拽守卫配置（零磁盘 I/O，全部字段在构造与反序列化期强制安全下限钳制）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(from = "DragGuardConfigRaw")]
pub struct DragGuardConfig {
    #[serde(default = "default_true")]
    enabled: bool,
    drag_start_dp: f64,
    reorder_drag_start_dp: f64,
    double_click_guard_ms: u64,
    double_click_early_unlock_dp: f64,
    min_intent_ms: u64,
    reorder_min_intent_ms: u64,
    min_intent_distance_dp: f64,
    origin_cancel_radius_dp: f64,
    chain_window_ms: u64,
    destructive_hold_ms: u64,
    destructive_chain_hold_ms: u64,
    mutating_dwell_ms: u64,
    mutating_chain_dwell_ms: u64,
    reversible_dwell_ms: u64,
    reversible_chain_dwell_ms: u64,
    external_mutating_dwell_ms: u64,
    external_reversible_dwell_ms: u64,
}

impl Default for DragGuardConfig {
    fn default() -> Self {
        Self::from_preset(DragGuardPreset::Standard)
    }
}

impl From<DragGuardConfigRaw> for DragGuardConfig {
    fn from(raw: DragGuardConfigRaw) -> Self {
        Self {
            enabled: raw.enabled,
            drag_start_dp: raw.drag_start_dp,
            reorder_drag_start_dp: raw.reorder_drag_start_dp,
            double_click_guard_ms: raw.double_click_guard_ms,
            double_click_early_unlock_dp: raw.double_click_early_unlock_dp,
            min_intent_ms: raw.min_intent_ms,
            reorder_min_intent_ms: raw.reorder_min_intent_ms,
            min_intent_distance_dp: raw.min_intent_distance_dp,
            origin_cancel_radius_dp: raw.origin_cancel_radius_dp,
            chain_window_ms: raw.chain_window_ms,
            destructive_hold_ms: raw.destructive_hold_ms,
            destructive_chain_hold_ms: raw.destructive_chain_hold_ms,
            mutating_dwell_ms: raw.mutating_dwell_ms,
            mutating_chain_dwell_ms: raw.mutating_chain_dwell_ms,
            reversible_dwell_ms: raw.reversible_dwell_ms,
            reversible_chain_dwell_ms: raw.reversible_chain_dwell_ms,
            external_mutating_dwell_ms: raw.external_mutating_dwell_ms,
            external_reversible_dwell_ms: raw.external_reversible_dwell_ms,
        }
        .sanitized()
    }
}

/// 将有限浮点阈值钳制至安全下限；若为 `NaN`/无穷大则回退至默认值。
#[must_use]
fn clamp_dp_floor(value: f64, floor: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.max(floor)
    } else {
        fallback.max(floor)
    }
}

impl DragGuardConfig {
    /// 按预设档位创建已满足全部安全下限的守卫配置。
    #[must_use]
    pub const fn from_preset(preset: DragGuardPreset) -> Self {
        match preset {
            DragGuardPreset::Standard => Self {
                enabled: true,
                drag_start_dp: DEFAULT_GUARD_DRAG_START_DP,
                reorder_drag_start_dp: DEFAULT_GUARD_REORDER_DRAG_START_DP,
                double_click_guard_ms: DEFAULT_DOUBLE_CLICK_GUARD_MS,
                double_click_early_unlock_dp: DEFAULT_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP,
                min_intent_ms: DEFAULT_GUARD_INTENT_MS,
                reorder_min_intent_ms: DEFAULT_GUARD_REORDER_INTENT_MS,
                min_intent_distance_dp: DEFAULT_GUARD_INTENT_DISTANCE_DP,
                origin_cancel_radius_dp: DEFAULT_GUARD_ORIGIN_CANCEL_RADIUS_DP,
                chain_window_ms: DEFAULT_GUARD_CHAIN_WINDOW_MS,
                destructive_hold_ms: DEFAULT_GUARD_DESTRUCTIVE_HOLD_MS,
                destructive_chain_hold_ms: DEFAULT_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS,
                mutating_dwell_ms: DEFAULT_GUARD_MUTATING_DWELL_MS,
                mutating_chain_dwell_ms: DEFAULT_GUARD_MUTATING_CHAIN_DWELL_MS,
                reversible_dwell_ms: DEFAULT_GUARD_REVERSIBLE_DWELL_MS,
                reversible_chain_dwell_ms: DEFAULT_GUARD_REVERSIBLE_CHAIN_DWELL_MS,
                external_mutating_dwell_ms: DEFAULT_GUARD_EXTERNAL_MUTATING_DWELL_MS,
                external_reversible_dwell_ms: DEFAULT_GUARD_EXTERNAL_REVERSIBLE_DWELL_MS,
            },
            DragGuardPreset::Strict => Self {
                enabled: true,
                drag_start_dp: 10.0,
                reorder_drag_start_dp: 8.0,
                double_click_guard_ms: 320,
                double_click_early_unlock_dp: 22.0,
                min_intent_ms: 360,
                reorder_min_intent_ms: 180,
                min_intent_distance_dp: 22.0,
                origin_cancel_radius_dp: 18.0,
                chain_window_ms: 2500,
                destructive_hold_ms: 700,
                destructive_chain_hold_ms: 350,
                mutating_dwell_ms: 300,
                mutating_chain_dwell_ms: 180,
                reversible_dwell_ms: 100,
                reversible_chain_dwell_ms: 60,
                external_mutating_dwell_ms: 120,
                external_reversible_dwell_ms: 60,
            },
            DragGuardPreset::Relaxed => Self {
                enabled: true,
                drag_start_dp: 6.0,
                reorder_drag_start_dp: 5.0,
                double_click_guard_ms: 220,
                double_click_early_unlock_dp: 14.0,
                min_intent_ms: 140,
                reorder_min_intent_ms: 120,
                min_intent_distance_dp: 12.0,
                origin_cancel_radius_dp: 10.0,
                chain_window_ms: 4500,
                destructive_hold_ms: 350,
                destructive_chain_hold_ms: 150,
                mutating_dwell_ms: 80,
                mutating_chain_dwell_ms: 50,
                reversible_dwell_ms: 40,
                reversible_chain_dwell_ms: 40,
                external_mutating_dwell_ms: 60,
                external_reversible_dwell_ms: 40,
            },
        }
    }

    /// 创建一个关闭时间与位移防误触门控的配置（仍保留 `DropCommitGrant`、自落拦截、目标校验与显式取消底线）。
    #[must_use]
    pub const fn disabled() -> Self {
        Self::from_preset(DragGuardPreset::Standard).with_enabled(false)
    }

    /// 设置防误触时间与位移门控开关（保留原有预设与微调参数，重新开启可无损恢复）。
    #[must_use]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// 返回防误触时间与位移门控开关状态。
    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.enabled
    }

    /// 强制对全部配置项执行安全下限钳制，杜绝构造出零延迟或绕过门控的非法配置。
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        self.drag_start_dp = clamp_dp_floor(
            self.drag_start_dp,
            MIN_GUARD_DRAG_START_DP,
            DEFAULT_GUARD_DRAG_START_DP,
        );
        self.reorder_drag_start_dp = clamp_dp_floor(
            self.reorder_drag_start_dp,
            MIN_GUARD_DRAG_START_DP,
            DEFAULT_GUARD_REORDER_DRAG_START_DP,
        );
        self.double_click_early_unlock_dp = clamp_dp_floor(
            self.double_click_early_unlock_dp,
            MIN_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP.max(self.drag_start_dp),
            DEFAULT_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP,
        );
        self.min_intent_ms = self.min_intent_ms.max(MIN_GUARD_INTENT_MS);
        self.reorder_min_intent_ms = self.reorder_min_intent_ms.max(MIN_GUARD_INTENT_MS);
        self.min_intent_distance_dp = clamp_dp_floor(
            self.min_intent_distance_dp,
            MIN_GUARD_INTENT_DISTANCE_DP.max(self.drag_start_dp),
            DEFAULT_GUARD_INTENT_DISTANCE_DP,
        );
        self.origin_cancel_radius_dp = clamp_dp_floor(
            self.origin_cancel_radius_dp,
            MIN_GUARD_ORIGIN_CANCEL_RADIUS_DP,
            DEFAULT_GUARD_ORIGIN_CANCEL_RADIUS_DP,
        );
        self.destructive_hold_ms = self.destructive_hold_ms.max(MIN_GUARD_DESTRUCTIVE_HOLD_MS);
        self.destructive_chain_hold_ms = self
            .destructive_chain_hold_ms
            .max(MIN_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS)
            .min(self.destructive_hold_ms);
        self.mutating_dwell_ms = self.mutating_dwell_ms.max(MIN_GUARD_TARGET_DWELL_MS);
        self.mutating_chain_dwell_ms = self
            .mutating_chain_dwell_ms
            .max(MIN_GUARD_TARGET_DWELL_MS)
            .min(self.mutating_dwell_ms);
        self.reversible_dwell_ms = self.reversible_dwell_ms.max(MIN_GUARD_TARGET_DWELL_MS);
        self.reversible_chain_dwell_ms = self
            .reversible_chain_dwell_ms
            .max(MIN_GUARD_TARGET_DWELL_MS)
            .min(self.reversible_dwell_ms);
        self.external_mutating_dwell_ms = self
            .external_mutating_dwell_ms
            .max(MIN_GUARD_TARGET_DWELL_MS);
        self.external_reversible_dwell_ms = self
            .external_reversible_dwell_ms
            .max(MIN_GUARD_TARGET_DWELL_MS)
            .min(self.external_mutating_dwell_ms);
        self
    }

    /// 设置载荷起拖位移阈值（dp，自动钳制 `>= 5.0`）。
    #[must_use]
    pub fn with_drag_start_dp(mut self, dp: f64) -> Self {
        self.drag_start_dp = dp;
        self.sanitized()
    }

    /// 设置布局重排起拖位移阈值（dp，自动钳制 `>= 5.0`）。
    #[must_use]
    pub fn with_reorder_drag_start_dp(mut self, dp: f64) -> Self {
        self.reorder_drag_start_dp = dp;
        self.sanitized()
    }

    /// 设置双击防抖窗口（ms）与大位移提前解锁阈值（dp）。
    #[must_use]
    pub fn with_double_click_guard(mut self, guard_ms: u64, early_unlock_dp: f64) -> Self {
        self.double_click_guard_ms = guard_ms;
        self.double_click_early_unlock_dp = early_unlock_dp;
        self.sanitized()
    }

    /// 设置意图武装最小时长（ms，自动钳制 `>= 120`）与最小离原点位移（dp）。
    #[must_use]
    pub fn with_intent_guard(mut self, min_intent_ms: u64, min_intent_distance_dp: f64) -> Self {
        self.min_intent_ms = min_intent_ms;
        self.min_intent_distance_dp = min_intent_distance_dp;
        self.sanitized()
    }

    /// 设置原点取消区半径（dp，自动钳制 `>= 8.0`）。
    #[must_use]
    pub fn with_origin_cancel_radius_dp(mut self, radius_dp: f64) -> Self {
        self.origin_cancel_radius_dp = radius_dp;
        self.sanitized()
    }

    /// 设置 `Destructive` 高危落点首次与连拖停留时长（ms，首次自动钳制 `>= 250`）。
    #[must_use]
    pub fn with_destructive_hold_ms(mut self, initial_ms: u64, chain_ms: u64) -> Self {
        self.destructive_hold_ms = initial_ms;
        self.destructive_chain_hold_ms = chain_ms;
        self.sanitized()
    }

    /// 设置 `Mutating` 落点首次与连拖停留时长（ms，自动钳制 `>= 40`）。
    #[must_use]
    pub fn with_mutating_dwell_ms(mut self, initial_ms: u64, chain_ms: u64) -> Self {
        self.mutating_dwell_ms = initial_ms;
        self.mutating_chain_dwell_ms = chain_ms;
        self.sanitized()
    }

    /// 设置 `Reversible` 落点首次与连拖停留时长（ms，自动钳制 `>= 40`）。
    #[must_use]
    pub fn with_reversible_dwell_ms(mut self, initial_ms: u64, chain_ms: u64) -> Self {
        self.reversible_dwell_ms = initial_ms;
        self.reversible_chain_dwell_ms = chain_ms;
        self.sanitized()
    }

    /// 设置连拖记忆窗口时长（ms）。
    #[must_use]
    pub fn with_chain_window_ms(mut self, window_ms: u64) -> Self {
        self.chain_window_ms = window_ms;
        self.sanitized()
    }

    /// 返回 `DataPayload` / `InteractiveMenu` 起拖位移阈值（dp）。
    #[must_use]
    pub const fn drag_start_dp(&self) -> f64 {
        self.drag_start_dp
    }

    /// 返回 `LayoutReorder` 起拖位移阈值（dp）。
    #[must_use]
    pub const fn reorder_drag_start_dp(&self) -> f64 {
        self.reorder_drag_start_dp
    }

    /// 返回双击防抖窗口时长（ms）。
    #[must_use]
    pub const fn double_click_guard_ms(&self) -> u64 {
        self.double_click_guard_ms
    }

    /// 返回双击窗口内大位移提前解锁阈值（dp）。
    #[must_use]
    pub const fn double_click_early_unlock_dp(&self) -> f64 {
        self.double_click_early_unlock_dp
    }

    /// 返回 `DataPayload` 意图武装最小时长（ms）。
    #[must_use]
    pub const fn min_intent_ms(&self) -> u64 {
        self.min_intent_ms
    }

    /// 返回 `LayoutReorder` 意图武装最小时长（ms）。
    #[must_use]
    pub const fn reorder_min_intent_ms(&self) -> u64 {
        self.reorder_min_intent_ms
    }

    /// 返回 `DataPayload` 意图武装最小有效位移（dp）。
    #[must_use]
    pub const fn min_intent_distance_dp(&self) -> f64 {
        self.min_intent_distance_dp
    }

    /// 返回原点取消区半径（dp）。
    #[must_use]
    pub const fn origin_cancel_radius_dp(&self) -> f64 {
        self.origin_cancel_radius_dp
    }

    /// 返回快速连拖记忆窗口时长（ms）。
    #[must_use]
    pub const fn chain_window_ms(&self) -> u64 {
        self.chain_window_ms
    }

    /// 返回 `Destructive` 落点首次停留时长（ms）。
    #[must_use]
    pub const fn destructive_hold_ms(&self) -> u64 {
        self.destructive_hold_ms
    }

    /// 返回 `Destructive` 落点连拖停留时长（ms）。
    #[must_use]
    pub const fn destructive_chain_hold_ms(&self) -> u64 {
        self.destructive_chain_hold_ms
    }

    /// 返回 `Mutating` 落点首次停留时长（ms）。
    #[must_use]
    pub const fn mutating_dwell_ms(&self) -> u64 {
        self.mutating_dwell_ms
    }

    /// 返回 `Mutating` 落点连拖停留时长（ms）。
    #[must_use]
    pub const fn mutating_chain_dwell_ms(&self) -> u64 {
        self.mutating_chain_dwell_ms
    }

    /// 返回 `Reversible` 落点首次停留时长（ms）。
    #[must_use]
    pub const fn reversible_dwell_ms(&self) -> u64 {
        self.reversible_dwell_ms
    }

    /// 返回 `Reversible` 落点连拖停留时长（ms）。
    #[must_use]
    pub const fn reversible_chain_dwell_ms(&self) -> u64 {
        self.reversible_chain_dwell_ms
    }

    /// 返回外部拖入 `Mutating` 目标切换防抖时长（ms）。
    #[must_use]
    pub const fn external_mutating_dwell_ms(&self) -> u64 {
        self.external_mutating_dwell_ms
    }

    /// 返回外部拖入 `Reversible`（及连拖 `Mutating`）目标切换防抖时长（ms）。
    #[must_use]
    pub const fn external_reversible_dwell_ms(&self) -> u64 {
        self.external_reversible_dwell_ms
    }
}

// ============================================================================
// 私有构造提交凭证与松手裁决（类型系统防绕过门禁）
// ============================================================================

/// 私有构造的拖拽落盘提交凭证。
///
/// 仅能由 [`DragGuardSession::evaluate_release`] 在全部防误触门控通过后签发，
/// 外部模块与下游应用无法直接构造，从编译期保证所有落盘执行路径必经守卫审核。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropCommitGrant {
    target_id: DropTargetId,
    effect: DropEffect,
    declared_safety: DropSafetyClass,
    effective_safety: DropSafetyClass,
    profile: DragGuardProfile,
    issued_at_ms: u64,
    session_generation: u64,
    _private: (),
}

impl DropCommitGrant {
    /// 返回已通过审核的投放目标标识。
    #[must_use]
    pub const fn target_id(&self) -> DropTargetId {
        self.target_id
    }

    /// 返回协商生效的操作语义。
    #[must_use]
    pub const fn effect(&self) -> DropEffect {
        self.effect
    }

    /// 返回目标声明的原始 [`DropSafetyClass`]。
    #[must_use]
    pub const fn declared_safety(&self) -> DropSafetyClass {
        self.declared_safety
    }

    /// 返回经 `Copy` 自动降档后的实际生效 [`DropSafetyClass`]。
    #[must_use]
    pub const fn effective_safety(&self) -> DropSafetyClass {
        self.effective_safety
    }

    /// 返回签发该凭证时的拖拽档案。
    #[must_use]
    pub const fn profile(&self) -> DragGuardProfile {
        self.profile
    }

    /// 返回凭证签发时的单调时间戳（ms）。
    #[must_use]
    pub const fn issued_at_ms(&self) -> u64 {
        self.issued_at_ms
    }

    /// 返回对应拖拽会话的代次号。
    #[must_use]
    pub const fn session_generation(&self) -> u64 {
        self.session_generation
    }
}

/// 松手瞬间由 [`DragGuardSession::evaluate_release`] 产出的最终提交裁决。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropCommitVerdict {
    /// 全部防误触门控已通过，签发唯一提交凭证 [`DropCommitGrant`]。
    Commit(DropCommitGrant),
    /// 门控未通过或命中取消条件，静默取消并说明原因。
    Cancel(DragGuardCancelReason),
}

impl DropCommitVerdict {
    /// 判断本次松手是否获准提交。
    #[must_use]
    pub const fn is_commit(&self) -> bool {
        matches!(self, Self::Commit(_))
    }

    /// 消费裁决并提取提交凭证（仅在 `Commit` 时返回 `Some`）。
    #[must_use]
    pub fn into_grant(self) -> Option<DropCommitGrant> {
        match self {
            Self::Commit(grant) => Some(grant),
            Self::Cancel(_) => None,
        }
    }

    /// 若被取消则返回取消原因，否则返回 `None`。
    #[must_use]
    pub const fn cancel_reason(&self) -> Option<DragGuardCancelReason> {
        match self {
            Self::Commit(_) => None,
            Self::Cancel(reason) => Some(*reason),
        }
    }
}

// ============================================================================
// 框架级四层正交防误触拖拽守卫状态机（DragGuardSession）
// ============================================================================

/// 当前正在稳定驻留计时的悬停落点状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HoveredDropTarget {
    target_id: DropTargetId,
    entered_at_ms: u64,
    effect: DropEffect,
    declared_safety: DropSafetyClass,
    effective_safety: DropSafetyClass,
    required_dwell_ms: u64,
}

/// 框架级多层防误触拖拽守卫状态机。
///
/// 串联起拖消歧、意图武装、目标切换防抖与风险分级停留、原点取消与自落拦截四层门控，
/// 并通过 [`DragGuardSession::evaluate_release`] 作为 [`DropCommitGrant`] 的唯一签发入口。
#[derive(Debug, Clone, PartialEq)]
pub struct DragGuardSession {
    config: DragGuardConfig,
    profile: DragGuardProfile,
    phase: DragGuardPhase,
    session_generation: u64,
    origin: [f64; 2],
    current: [f64; 2],
    max_distance_dp: f64,
    pressed_at_ms: u64,
    drag_started_at_ms: u64,
    click_count: u8,
    source_item_id: Option<DropTargetId>,
    source_container_id: Option<DropTargetId>,
    hovered_target: Option<HoveredDropTarget>,
    last_commit_at_ms: Option<u64>,
    outbound_window_exited: bool,
}

impl Default for DragGuardSession {
    fn default() -> Self {
        Self::new()
    }
}

impl DragGuardSession {
    /// 使用默认 `Standard` 预设创建防误触拖拽守卫会话。
    #[must_use]
    pub const fn new() -> Self {
        Self::with_config(DragGuardConfig::from_preset(DragGuardPreset::Standard))
    }

    /// 使用指定预设档位创建防误触拖拽守卫会话。
    #[must_use]
    pub const fn with_preset(preset: DragGuardPreset) -> Self {
        Self::with_config(DragGuardConfig::from_preset(preset))
    }

    /// 使用已钳制的自定义配置创建防误触拖拽守卫会话。
    #[must_use]
    pub const fn with_config(config: DragGuardConfig) -> Self {
        Self {
            config,
            profile: DragGuardProfile::DataPayload,
            phase: DragGuardPhase::Idle,
            session_generation: 0,
            origin: [0.0, 0.0],
            current: [0.0, 0.0],
            max_distance_dp: 0.0,
            pressed_at_ms: 0,
            drag_started_at_ms: 0,
            click_count: 1,
            source_item_id: None,
            source_container_id: None,
            hovered_target: None,
            last_commit_at_ms: None,
            outbound_window_exited: false,
        }
    }

    /// 返回当前生效的守卫配置。
    #[must_use]
    pub const fn config(&self) -> &DragGuardConfig {
        &self.config
    }

    /// 运行期更新配置（自动经 [`DragGuardConfig::sanitized`] 执行安全下限钳制）。
    pub fn set_config(&mut self, config: DragGuardConfig) {
        self.config = config.sanitized();
        if !self.config.enabled
            && matches!(self.phase, DragGuardPhase::Pending | DragGuardPhase::Arming)
        {
            self.phase = DragGuardPhase::Armed;
        }
    }

    /// 返回当前拖拽档案。
    #[must_use]
    pub const fn profile(&self) -> DragGuardProfile {
        self.profile
    }

    /// 返回当前守卫生命周期阶段。
    #[must_use]
    pub const fn phase(&self) -> DragGuardPhase {
        self.phase
    }

    /// 当前是否已越过起拖门控并处于活跃拖拽（`Arming` 或 `Armed`）。
    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        matches!(self.phase, DragGuardPhase::Arming | DragGuardPhase::Armed)
    }

    /// 当前是否已处于意图武装就绪态（`Armed`）。
    #[must_use]
    pub const fn is_armed(&self) -> bool {
        matches!(self.phase, DragGuardPhase::Armed)
    }

    /// 返回会话代次号（每次开启新会话递增）。
    #[must_use]
    pub const fn session_generation(&self) -> u64 {
        self.session_generation
    }

    /// 返回当前指针相对起拖原点的欧氏距离（dp）。
    #[must_use]
    pub fn current_distance_dp(&self) -> f64 {
        let dx = self.current[0] - self.origin[0];
        let dy = self.current[1] - self.origin[1];
        dx.hypot(dy)
    }

    /// 判断 `now_ms` 时刻是否处于上次成功落盘后的快速连拖记忆窗口（默认 `3500ms`）内。
    #[must_use]
    pub const fn in_fast_chain_window(&self, now_ms: u64) -> bool {
        match self.last_commit_at_ms {
            Some(last) => now_ms.saturating_sub(last) <= self.config.chain_window_ms,
            None => false,
        }
    }

    /// 返回当前悬停目标标识（若有）。
    #[must_use]
    pub const fn hovered_target_id(&self) -> Option<DropTargetId> {
        match self.hovered_target {
            Some(h) => Some(h.target_id),
            None => None,
        }
    }

    /// 在指针按下时刻启动一次进程内拖拽监测会话。
    ///
    /// - `DirectManipulation` 与 `WorkspaceTopology`：0ms 豁免，直接进入 `Armed`；
    /// - `ExternalInbound`：建议使用 [`Self::begin_external_inbound`]，若通过本入口启动亦直接进入 `Armed`；
    /// - `DataPayload` / `LayoutReorder` / `InteractiveMenu`：进入 `Pending` 起拖消歧阶段。
    pub fn begin_pointer_down(
        &mut self,
        profile: DragGuardProfile,
        origin: [f64; 2],
        now_ms: u64,
        click_count: u8,
        source_item_id: Option<DropTargetId>,
        source_container_id: Option<DropTargetId>,
    ) -> DragGuardPhase {
        self.clear_active_session_fields();
        self.session_generation = self.session_generation.saturating_add(1);
        self.profile = profile;
        self.origin = origin;
        self.current = origin;
        self.pressed_at_ms = now_ms;
        self.drag_started_at_ms = now_ms;
        self.click_count = click_count.max(1);
        self.source_item_id = source_item_id;
        self.source_container_id = source_container_id;

        self.phase = if !self.config.enabled {
            DragGuardPhase::Armed
        } else {
            match profile {
                DragGuardProfile::DirectManipulation
                | DragGuardProfile::WorkspaceTopology
                | DragGuardProfile::ExternalInbound => DragGuardPhase::Armed,
                DragGuardProfile::LayoutReorder
                | DragGuardProfile::DataPayload
                | DragGuardProfile::InteractiveMenu => DragGuardPhase::Pending,
            }
        };
        self.phase
    }

    /// 启动操作系统外部拖入会话（`ExternalInbound`）：初始即 `Armed`，
    /// 但强制保留目标切换防抖与 `Destructive` 完整长按武装。
    pub fn begin_external_inbound(&mut self, pointer: [f64; 2], now_ms: u64) -> DragGuardPhase {
        self.begin_pointer_down(
            DragGuardProfile::ExternalInbound,
            pointer,
            now_ms,
            1,
            None,
            None,
        )
    }

    /// 推进指针移动并按显式单调时间戳 `now_ms` 驱动起拖消歧与意图武装状态转换。
    pub fn on_pointer_move(&mut self, pos: [f64; 2], now_ms: u64) -> DragGuardPhase {
        if self.phase == DragGuardPhase::Idle {
            return DragGuardPhase::Idle;
        }
        self.current = pos;
        let distance = self.current_distance_dp();
        if distance > self.max_distance_dp {
            self.max_distance_dp = distance;
        }

        if self.phase == DragGuardPhase::Pending {
            let start_threshold = match self.profile {
                DragGuardProfile::LayoutReorder => self.config.reorder_drag_start_dp,
                DragGuardProfile::DataPayload | DragGuardProfile::InteractiveMenu => {
                    self.config.drag_start_dp
                }
                DragGuardProfile::DirectManipulation
                | DragGuardProfile::WorkspaceTopology
                | DragGuardProfile::ExternalInbound => 0.0,
            };

            // 双击（及以上）按下后的防抖窗口内屏蔽中小幅抖动；位移达到提前解锁阈值时立即放行。
            let in_double_click_guard = self.click_count >= 2
                && now_ms.saturating_sub(self.pressed_at_ms) < self.config.double_click_guard_ms;
            if in_double_click_guard && distance < self.config.double_click_early_unlock_dp {
                return DragGuardPhase::Pending;
            }

            if distance < start_threshold {
                return DragGuardPhase::Pending;
            }

            self.drag_started_at_ms = now_ms;
            self.phase = match self.profile {
                DragGuardProfile::InteractiveMenu
                | DragGuardProfile::DirectManipulation
                | DragGuardProfile::WorkspaceTopology
                | DragGuardProfile::ExternalInbound => DragGuardPhase::Armed,
                DragGuardProfile::DataPayload | DragGuardProfile::LayoutReorder => {
                    DragGuardPhase::Arming
                }
            };
        }

        self.maybe_promote_to_armed(now_ms);
        self.phase
    }

    /// 无指针移动时仅按显式时钟推进意图武装与驻留进度（例如静止悬停等待武装或停留确认）。
    pub fn tick(&mut self, now_ms: u64) -> DragGuardPhase {
        self.maybe_promote_to_armed(now_ms);
        self.phase
    }

    /// 通知跨本进程窗口或延迟外拖折返原窗事件。
    ///
    /// 严格维持跨窗连续性不变量：已进入 `Armed` 的会话绝不因跨窗或回窗回退至 `Arming`。
    pub fn notify_window_transition(&mut self, inside_own_window: bool) {
        self.outbound_window_exited = !inside_own_window;
    }

    /// 判断当前是否满足延迟系统级外拖（Win32 OLE `DoDragDrop` / Linux XDND）交棒条件。
    ///
    /// 规则：须已进入 `Armed` 态，或已通过起拖门控进入 `Arming` 且显式越出本窗边界。
    #[must_use]
    pub const fn can_start_outbound_external_drag(&self, exited_source_window: bool) -> bool {
        match self.phase {
            DragGuardPhase::Armed => true,
            DragGuardPhase::Arming => exited_source_window || self.outbound_window_exited,
            DragGuardPhase::Idle | DragGuardPhase::Pending => false,
        }
    }

    /// 更新当前指针命中的投放目标及其协商响应，驱动目标切换防抖与分级停留计时。
    pub fn update_hover(
        &mut self,
        target_id: Option<DropTargetId>,
        response: &DropResponse,
        now_ms: u64,
    ) {
        self.maybe_promote_to_armed(now_ms);
        if !self.is_dragging() {
            self.hovered_target = None;
            return;
        }
        let (Some(tid), DropResponse::Accept { effect, safety, .. }) = (target_id, response) else {
            self.hovered_target = None;
            return;
        };

        let effective_safety = resolve_effective_safety(*safety, *effect);
        let required_dwell_ms = self.required_dwell_ms_for(effective_safety, now_ms);

        match self.hovered_target {
            Some(prev) if prev.target_id == tid => {
                // 同一稳定目标保留初次进入时间戳，动态同步修饰键切换后的降档/升档所需时长。
                self.hovered_target = Some(HoveredDropTarget {
                    target_id: tid,
                    entered_at_ms: prev.entered_at_ms,
                    effect: *effect,
                    declared_safety: *safety,
                    effective_safety,
                    required_dwell_ms,
                });
            }
            _ => {
                // 切换至新稳定目标立即重置驻留计时器，阻断末帧擦边误落。
                self.hovered_target = Some(HoveredDropTarget {
                    target_id: tid,
                    entered_at_ms: now_ms,
                    effect: *effect,
                    declared_safety: *safety,
                    effective_safety,
                    required_dwell_ms,
                });
            }
        }
    }

    /// 评估松手时刻的全部四层防误触门控，为 [`DropCommitGrant`] 的**唯一签发入口**。
    ///
    /// 调用结束后无论提交或取消，均原子复位本次会话活跃态（提交成功时同步刷新 `3500ms` 连拖记忆窗口）。
    pub fn evaluate_release(
        &mut self,
        release_pos: [f64; 2],
        target_id: Option<DropTargetId>,
        response: &DropResponse,
        now_ms: u64,
    ) -> DropCommitVerdict {
        if matches!(self.phase, DragGuardPhase::Idle | DragGuardPhase::Pending) {
            self.clear_active_session_fields();
            return DropCommitVerdict::Cancel(DragGuardCancelReason::NotDragging);
        }

        self.current = release_pos;
        let distance = self.current_distance_dp();
        if distance > self.max_distance_dp {
            self.max_distance_dp = distance;
        }
        self.maybe_promote_to_armed(now_ms);

        // 1. 原点取消区拦截（DataPayload 与 LayoutReorder 生效）：
        //    已 Armed 或曾拖出原点取消半径后再折返 <= 14.0dp 松手，裁决 ReturnedToOrigin。
        if self.uses_origin_cancel() && self.is_in_origin_cancel_zone() {
            self.clear_active_session_fields();
            return DropCommitVerdict::Cancel(DragGuardCancelReason::ReturnedToOrigin);
        }

        // 2. 意图武装层拦截：仍在 Arming 态松手一律裁决 AccidentalQuickRelease。
        if self.phase == DragGuardPhase::Arming {
            self.clear_active_session_fields();
            return DropCommitVerdict::Cancel(DragGuardCancelReason::AccidentalQuickRelease);
        }

        // 3. 目标协商校验。
        let (Some(tid), DropResponse::Accept { effect, safety, .. }) = (target_id, response) else {
            self.clear_active_session_fields();
            return DropCommitVerdict::Cancel(DragGuardCancelReason::TargetRejected);
        };

        // 4. 自落拦截：落点与源条目或源容器同源裁决 SelfDrop。
        if self.uses_self_drop_guard()
            && (self.source_item_id == Some(tid) || self.source_container_id == Some(tid))
        {
            self.clear_active_session_fields();
            return DropCommitVerdict::Cancel(DragGuardCancelReason::SelfDrop);
        }

        // 5. 目标切换防抖与风险分级停留校验。
        let effective_safety = resolve_effective_safety(*safety, *effect);
        let required_dwell_ms = self.required_dwell_ms_for(effective_safety, now_ms);
        if required_dwell_ms > 0 {
            let dwell_satisfied = match self.hovered_target {
                Some(hovered) if hovered.target_id == tid => {
                    now_ms.saturating_sub(hovered.entered_at_ms) >= required_dwell_ms
                }
                _ => false,
            };
            if !dwell_satisfied {
                self.clear_active_session_fields();
                return DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet);
            }
        }

        // 6. 全部门控通过：签发唯一私有构造凭证 DropCommitGrant 并刷新连拖记忆窗口。
        let grant = DropCommitGrant {
            target_id: tid,
            effect: *effect,
            declared_safety: *safety,
            effective_safety,
            profile: self.profile,
            issued_at_ms: now_ms,
            session_generation: self.session_generation,
            _private: (),
        };
        self.last_commit_at_ms = Some(now_ms);
        self.clear_active_session_fields();
        DropCommitVerdict::Commit(grant)
    }

    /// 计算当前时刻投射给 `DragFeedbackHud` 的结构化视觉状态。
    ///
    /// - `Idle` / `Pending` 或 `DirectManipulation` / `WorkspaceTopology` 返回 `None`
    ///   （遵循 ADR-0067：工作区标签拖拽严禁叠加 HUD，直接操纵控件保持零干扰）；
    /// - 返回的进度值始终严格落在 `0.0..=1.0`。
    #[must_use]
    pub fn visual_state(&self, now_ms: u64) -> Option<DragGuardVisualState> {
        if !self.is_dragging() {
            return None;
        }
        if matches!(
            self.profile,
            DragGuardProfile::DirectManipulation | DragGuardProfile::WorkspaceTopology
        ) {
            return None;
        }

        if self.uses_origin_cancel() && self.is_in_origin_cancel_zone() {
            return Some(DragGuardVisualState::OriginCancel);
        }

        if self.phase == DragGuardPhase::Arming {
            let required_ms = self.required_intent_ms();
            let elapsed = now_ms.saturating_sub(self.drag_started_at_ms);
            let time_progress = if required_ms == 0 {
                1.0
            } else {
                (elapsed as f32 / required_ms as f32).clamp(0.0, 1.0)
            };
            let progress = match self.profile {
                DragGuardProfile::DataPayload => {
                    let dist_progress = (self.current_distance_dp() as f32
                        / self.config.min_intent_distance_dp as f32)
                        .clamp(0.0, 1.0);
                    time_progress.min(dist_progress)
                }
                _ => time_progress,
            };
            return Some(DragGuardVisualState::Arming { progress });
        }

        if let Some(hovered) = self.hovered_target {
            if hovered.required_dwell_ms > 0 {
                let dwell_elapsed = now_ms.saturating_sub(hovered.entered_at_ms);
                if dwell_elapsed < hovered.required_dwell_ms {
                    let progress =
                        (dwell_elapsed as f32 / hovered.required_dwell_ms as f32).clamp(0.0, 1.0);
                    return Some(DragGuardVisualState::DwellConfirming {
                        progress,
                        destructive: hovered.effective_safety == DropSafetyClass::Destructive,
                    });
                }
            }
        }

        Some(DragGuardVisualState::Armed)
    }

    /// 返回当前悬停目标所需的停留确认总时长（ms）；无悬停目标时返回 `None`。
    #[must_use]
    pub const fn current_required_dwell_ms(&self) -> Option<u64> {
        match self.hovered_target {
            Some(h) => Some(h.required_dwell_ms),
            None => None,
        }
    }

    /// 显式取消当前拖拽会话（如 `Esc`、右键取消、`CaptureLost`、看门狗信号），保留连拖记忆窗口。
    pub fn cancel(&mut self) -> DragGuardCancelReason {
        self.clear_active_session_fields();
        DragGuardCancelReason::ExplicitCancel
    }

    /// 原子取消当前守卫会话与进程级 [`DragSessionArbitrator`]，杜绝双侧状态粘滞。
    pub fn cancel_with_arbitrator(
        &mut self,
        arbitrator: &mut DragSessionArbitrator,
    ) -> ActiveDragKind {
        self.clear_active_session_fields();
        arbitrator.force_cancel()
    }

    /// 清空全部状态（含连拖历史时间戳）。
    pub fn reset_all(&mut self) {
        self.clear_active_session_fields();
        self.last_commit_at_ms = None;
    }

    /// 在 `Arming` 阶段检查是否已同时满足意图时长与有效位移条件，满足则晋升 `Armed`。
    fn maybe_promote_to_armed(&mut self, now_ms: u64) {
        if self.phase != DragGuardPhase::Arming {
            return;
        }
        if !self.config.enabled {
            self.phase = DragGuardPhase::Armed;
            return;
        }
        let elapsed = now_ms.saturating_sub(self.drag_started_at_ms);
        let ready = match self.profile {
            DragGuardProfile::DataPayload => {
                elapsed >= self.config.min_intent_ms
                    && self.current_distance_dp() >= self.config.min_intent_distance_dp
            }
            DragGuardProfile::LayoutReorder => elapsed >= self.config.reorder_min_intent_ms,
            DragGuardProfile::DirectManipulation
            | DragGuardProfile::WorkspaceTopology
            | DragGuardProfile::ExternalInbound
            | DragGuardProfile::InteractiveMenu => true,
        };
        if ready {
            self.phase = DragGuardPhase::Armed;
        }
    }

    /// 计算当前档案对应的意图武装最小时长（ms）。
    #[must_use]
    const fn required_intent_ms(&self) -> u64 {
        if !self.config.enabled {
            return 0;
        }
        match self.profile {
            DragGuardProfile::DataPayload => self.config.min_intent_ms,
            DragGuardProfile::LayoutReorder => self.config.reorder_min_intent_ms,
            DragGuardProfile::DirectManipulation
            | DragGuardProfile::WorkspaceTopology
            | DragGuardProfile::ExternalInbound
            | DragGuardProfile::InteractiveMenu => 0,
        }
    }

    /// 按当前档案、有效安全分级与连拖记忆窗口计算所需目标停留确认时长（ms）。
    #[must_use]
    const fn required_dwell_ms_for(&self, effective_safety: DropSafetyClass, now_ms: u64) -> u64 {
        if !self.config.enabled {
            return 0;
        }
        let in_chain = self.in_fast_chain_window(now_ms);
        match self.profile {
            DragGuardProfile::DirectManipulation
            | DragGuardProfile::WorkspaceTopology
            | DragGuardProfile::LayoutReorder
            | DragGuardProfile::InteractiveMenu => 0,
            DragGuardProfile::DataPayload => match effective_safety {
                DropSafetyClass::Destructive => {
                    if in_chain {
                        self.config.destructive_chain_hold_ms
                    } else {
                        self.config.destructive_hold_ms
                    }
                }
                DropSafetyClass::Mutating => {
                    if in_chain {
                        self.config.mutating_chain_dwell_ms
                    } else {
                        self.config.mutating_dwell_ms
                    }
                }
                DropSafetyClass::Reversible => {
                    if in_chain {
                        self.config.reversible_chain_dwell_ms
                    } else {
                        self.config.reversible_dwell_ms
                    }
                }
                DropSafetyClass::InteractiveMenu => 0,
            },
            DragGuardProfile::ExternalInbound => match effective_safety {
                DropSafetyClass::Destructive => {
                    if in_chain {
                        self.config.destructive_chain_hold_ms
                    } else {
                        self.config.destructive_hold_ms
                    }
                }
                DropSafetyClass::Mutating => {
                    if in_chain {
                        self.config.external_reversible_dwell_ms
                    } else {
                        self.config.external_mutating_dwell_ms
                    }
                }
                DropSafetyClass::Reversible => self.config.external_reversible_dwell_ms,
                DropSafetyClass::InteractiveMenu => 0,
            },
        }
    }

    /// 当前档案是否启用原点取消区。
    #[must_use]
    const fn uses_origin_cancel(&self) -> bool {
        self.config.enabled
            && matches!(
                self.profile,
                DragGuardProfile::DataPayload | DragGuardProfile::LayoutReorder
            )
    }

    /// 当前档案是否启用自落拦截。
    #[must_use]
    const fn uses_self_drop_guard(&self) -> bool {
        matches!(
            self.profile,
            DragGuardProfile::DataPayload
                | DragGuardProfile::LayoutReorder
                | DragGuardProfile::ExternalInbound
        )
    }

    /// 判断当前指针是否处于原点取消区内（仅对已 `Armed` 或曾越出取消半径后折返的场景生效）。
    #[must_use]
    fn is_in_origin_cancel_zone(&self) -> bool {
        let within_radius = self.current_distance_dp() <= self.config.origin_cancel_radius_dp;
        within_radius
            && (self.phase == DragGuardPhase::Armed
                || self.max_distance_dp > self.config.origin_cancel_radius_dp)
    }

    /// 复位单次活跃会话状态（保留 `last_commit_at_ms` 与 `session_generation`）。
    fn clear_active_session_fields(&mut self) {
        self.phase = DragGuardPhase::Idle;
        self.origin = [0.0, 0.0];
        self.current = [0.0, 0.0];
        self.max_distance_dp = 0.0;
        self.pressed_at_ms = 0;
        self.drag_started_at_ms = 0;
        self.click_count = 1;
        self.source_item_id = None;
        self.source_container_id = None;
        self.hovered_target = None;
        self.outbound_window_exited = false;
    }
}

// ============================================================================
// 确定性单调时钟全边界单元测试矩阵
// ============================================================================

#[cfg(test)]
mod tests {
    use crate::drag::{
        ActiveDragKind, DragSessionArbitrator, DropEffect, DropResponse, DropSafetyClass,
    };
    use crate::drag_guard::{
        DragGuardCancelReason, DragGuardConfig, DragGuardPhase, DragGuardPreset, DragGuardProfile,
        DragGuardSession, DragGuardVisualState, DropCommitVerdict, DropTargetId,
        MIN_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS, MIN_GUARD_DESTRUCTIVE_HOLD_MS,
        MIN_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP, MIN_GUARD_DRAG_START_DP,
        MIN_GUARD_INTENT_DISTANCE_DP, MIN_GUARD_INTENT_MS, MIN_GUARD_ORIGIN_CANCEL_RADIUS_DP,
        MIN_GUARD_TARGET_DWELL_MS,
    };
    use crate::id::WindowId;

    fn accept(effect: DropEffect, safety: DropSafetyClass) -> DropResponse {
        DropResponse::Accept {
            effect,
            target_label: "Target".to_owned(),
            highlight_rect: None,
            safety,
        }
    }

    #[test]
    fn quick_flick_release_is_blocked_before_intent_arming_threshold() {
        let mut guard = DragGuardSession::new();
        let target = DropTargetId::new(100);
        let resp = accept(DropEffect::Move, DropSafetyClass::Mutating);

        // 1. 位移未越 8.0dp 起拖阈值直接松手 -> NotDragging（保留单击语义）。
        assert_eq!(
            guard.begin_pointer_down(
                DragGuardProfile::DataPayload,
                [0.0, 0.0],
                1_000,
                1,
                None,
                None,
            ),
            DragGuardPhase::Pending
        );
        assert_eq!(
            guard.on_pointer_move([7.9, 0.0], 1_050),
            DragGuardPhase::Pending
        );
        assert_eq!(
            guard.evaluate_release([7.9, 0.0], Some(target), &resp, 1_060),
            DropCommitVerdict::Cancel(DragGuardCancelReason::NotDragging)
        );

        // 2. 越过 8.0dp 立即进入 Arming（允许跟手预览），但 279ms 即使位移 40dp 松手仍被拦截。
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            2_000,
            1,
            None,
            None,
        );
        assert_eq!(
            guard.on_pointer_move([8.0, 0.0], 2_010),
            DragGuardPhase::Arming
        );
        assert_eq!(
            guard.on_pointer_move([40.0, 0.0], 2_100),
            DragGuardPhase::Arming
        );
        guard.update_hover(Some(target), &resp, 2_100);
        assert_eq!(
            guard.evaluate_release([40.0, 0.0], Some(target), &resp, 2_289),
            DropCommitVerdict::Cancel(DragGuardCancelReason::AccidentalQuickRelease)
        );

        // 3. 时长满 280ms 但位移仅 15.9dp（< 16.0dp）仍保持 Arming，松手拦截。
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            3_000,
            1,
            None,
            None,
        );
        assert_eq!(
            guard.on_pointer_move([15.9, 0.0], 3_010),
            DragGuardPhase::Arming
        );
        assert_eq!(guard.tick(3_400), DragGuardPhase::Arming);
        assert_eq!(
            guard.evaluate_release([15.9, 0.0], Some(target), &resp, 3_400),
            DropCommitVerdict::Cancel(DragGuardCancelReason::AccidentalQuickRelease)
        );
    }

    #[test]
    fn intent_arming_promotes_at_280ms_and_16dp_and_projects_visual_state() {
        let mut guard = DragGuardSession::new();
        let target = DropTargetId::new(200);
        let resp = accept(DropEffect::Move, DropSafetyClass::Mutating);

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            1_000,
            1,
            None,
            None,
        );
        assert_eq!(guard.visual_state(1_000), None);

        // 过 8.0dp 即进入 Arming，显示进度。
        assert_eq!(
            guard.on_pointer_move([8.0, 0.0], 1_010),
            DragGuardPhase::Arming
        );
        assert_eq!(
            guard.visual_state(1_150),
            Some(DragGuardVisualState::Arming { progress: 0.5 })
        );

        // 位移达 16.0dp 但时长差 1ms（279ms）仍为 Arming。
        assert_eq!(
            guard.on_pointer_move([16.0, 0.0], 1_289),
            DragGuardPhase::Arming
        );
        // 精确 280ms + 16.0dp -> 晋升 Armed。
        assert_eq!(guard.tick(1_290), DragGuardPhase::Armed);
        assert_eq!(guard.visual_state(1_290), Some(DragGuardVisualState::Armed));

        // 悬停 Mutating 目标未满 220ms -> DwellConfirming，满 220ms -> Armed 并签发凭证。
        guard.update_hover(Some(target), &resp, 1_290);
        assert_eq!(
            guard.visual_state(1_400),
            Some(DragGuardVisualState::DwellConfirming {
                progress: 0.5,
                destructive: false,
            })
        );
        assert_eq!(guard.visual_state(1_510), Some(DragGuardVisualState::Armed));
        let verdict = guard.evaluate_release([24.0, 0.0], Some(target), &resp, 1_510);
        let grant = verdict.into_grant().expect("must issue DropCommitGrant");
        assert_eq!(grant.target_id(), target);
        assert_eq!(grant.effect(), DropEffect::Move);
        assert_eq!(grant.declared_safety(), DropSafetyClass::Mutating);
        assert_eq!(grant.effective_safety(), DropSafetyClass::Mutating);
        assert_eq!(grant.issued_at_ms(), 1_510);
    }

    #[test]
    fn target_switch_resets_dwell_and_blocks_last_frame_edge_graze() {
        let mut guard = DragGuardSession::new();
        let folder_a = DropTargetId::new(1);
        let trash = DropTargetId::new(99);
        let resp_a = accept(DropEffect::Move, DropSafetyClass::Mutating);
        let resp_trash = accept(DropEffect::Move, DropSafetyClass::Destructive);

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            1_000,
            1,
            None,
            None,
        );
        guard.on_pointer_move([30.0, 0.0], 1_010);
        assert_eq!(guard.tick(1_290), DragGuardPhase::Armed);

        // 在 folder_a 停留满 220ms 已就绪。
        guard.update_hover(Some(folder_a), &resp_a, 1_290);
        assert_eq!(guard.visual_state(1_510), Some(DragGuardVisualState::Armed));

        // 末帧 16ms 擦过回收站并松手 -> 切换目标重置计时，拦截！
        guard.update_hover(Some(trash), &resp_trash, 1_510);
        assert_eq!(
            guard.visual_state(1_526),
            Some(DragGuardVisualState::DwellConfirming {
                progress: 16.0 / 500.0,
                destructive: true,
            })
        );
        assert_eq!(
            guard.evaluate_release([80.0, 0.0], Some(trash), &resp_trash, 1_526),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet)
        );
    }

    #[test]
    fn safety_classes_chain_window_and_copy_downgrade_behave_accurately() {
        let mut guard = DragGuardSession::new();
        let target = DropTargetId::new(10);

        // 1. Destructive 首次需 500ms（499ms 拦截，500ms 放行）。
        let destructive = accept(DropEffect::Move, DropSafetyClass::Destructive);
        guard.begin_pointer_down(DragGuardProfile::DataPayload, [0.0, 0.0], 0, 1, None, None);
        guard.on_pointer_move([20.0, 0.0], 10);
        guard.tick(290);
        guard.update_hover(Some(target), &destructive, 290);
        assert_eq!(
            guard.evaluate_release([20.0, 0.0], Some(target), &destructive, 789),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet)
        );

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            1_000,
            1,
            None,
            None,
        );
        guard.on_pointer_move([20.0, 0.0], 1_010);
        guard.tick(1_290);
        guard.update_hover(Some(target), &destructive, 1_290);
        assert!(
            guard
                .evaluate_release([20.0, 0.0], Some(target), &destructive, 1_790)
                .is_commit()
        );

        // 2. 3500ms 连拖窗口内：Destructive 缩短至 200ms（199ms 拦截，200ms 放行）。
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            2_000,
            1,
            None,
            None,
        );
        guard.on_pointer_move([20.0, 0.0], 2_010);
        guard.tick(2_290);
        guard.update_hover(Some(target), &destructive, 2_290);
        assert_eq!(
            guard.evaluate_release([20.0, 0.0], Some(target), &destructive, 2_489),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet)
        );

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            2_500,
            1,
            None,
            None,
        );
        guard.on_pointer_move([20.0, 0.0], 2_510);
        guard.tick(2_790);
        guard.update_hover(Some(target), &destructive, 2_790);
        assert!(
            guard
                .evaluate_release([20.0, 0.0], Some(target), &destructive, 2_990)
                .is_commit()
        );

        // 3. 连拖窗口内 Mutating(Move) 为 140ms，Mutating(Copy) 自动降档为 Reversible 40ms。
        let mutating_move = accept(DropEffect::Move, DropSafetyClass::Mutating);
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            3_100,
            1,
            None,
            None,
        );
        guard.on_pointer_move([20.0, 0.0], 3_110);
        guard.tick(3_390);
        guard.update_hover(Some(target), &mutating_move, 3_390);
        assert_eq!(
            guard.evaluate_release([20.0, 0.0], Some(target), &mutating_move, 3_529),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet)
        );

        let mutating_copy = accept(DropEffect::Copy, DropSafetyClass::Mutating);
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            3_500,
            1,
            None,
            None,
        );
        guard.on_pointer_move([20.0, 0.0], 3_510);
        guard.tick(3_790);
        guard.update_hover(Some(target), &mutating_copy, 3_790);
        let grant = guard
            .evaluate_release([20.0, 0.0], Some(target), &mutating_copy, 3_830)
            .into_grant()
            .expect("Copy downgrade must satisfy 40ms chain dwell");
        assert_eq!(grant.declared_safety(), DropSafetyClass::Mutating);
        assert_eq!(grant.effective_safety(), DropSafetyClass::Reversible);

        // 4. 超过 3500ms 连拖窗口后，Mutating(Copy) 恢复首次 Reversible 60ms；Destructive(Copy) 不降档仍需 500ms。
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            9_000,
            1,
            None,
            None,
        );
        guard.on_pointer_move([20.0, 0.0], 9_010);
        guard.tick(9_290);
        guard.update_hover(Some(target), &mutating_copy, 9_290);
        assert_eq!(
            guard.evaluate_release([20.0, 0.0], Some(target), &mutating_copy, 9_349),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet)
        );

        let destructive_copy = accept(DropEffect::Copy, DropSafetyClass::Destructive);
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            10_000,
            1,
            None,
            None,
        );
        guard.on_pointer_move([20.0, 0.0], 10_010);
        guard.tick(10_290);
        guard.update_hover(Some(target), &destructive_copy, 10_290);
        assert_eq!(guard.current_required_dwell_ms(), Some(500));
        assert_eq!(
            guard.evaluate_release([20.0, 0.0], Some(target), &destructive_copy, 10_789),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet)
        );

        // 5. InteractiveMenu 目标在 Armed 后 0ms 放行。
        let menu_resp = accept(DropEffect::Move, DropSafetyClass::InteractiveMenu);
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            12_000,
            1,
            None,
            None,
        );
        guard.on_pointer_move([20.0, 0.0], 12_010);
        guard.tick(12_290);
        assert!(
            guard
                .evaluate_release([20.0, 0.0], Some(target), &menu_resp, 12_290)
                .is_commit()
        );
    }

    #[test]
    fn origin_cancel_zone_and_self_drop_guard_cancel_cleanly() {
        let mut guard = DragGuardSession::new();
        let src_item = DropTargetId::new(11);
        let src_container = DropTargetId::new(12);
        let other = DropTargetId::new(13);
        let resp = accept(DropEffect::Move, DropSafetyClass::Reversible);

        // 1. 已 Armed 后拖回原点 <= 14.0dp 半径内松手 -> ReturnedToOrigin。
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [100.0, 100.0],
            1_000,
            1,
            Some(src_item),
            Some(src_container),
        );
        guard.on_pointer_move([140.0, 100.0], 1_010);
        assert_eq!(guard.tick(1_290), DragGuardPhase::Armed);
        guard.update_hover(Some(other), &resp, 1_290);
        guard.on_pointer_move([114.0, 100.0], 1_360);
        assert_eq!(
            guard.visual_state(1_360),
            Some(DragGuardVisualState::OriginCancel)
        );
        assert_eq!(
            guard.evaluate_release([114.0, 100.0], Some(other), &resp, 1_360),
            DropCommitVerdict::Cancel(DragGuardCancelReason::ReturnedToOrigin)
        );

        // 2. 落点与源条目同源 -> SelfDrop。
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [100.0, 100.0],
            2_000,
            1,
            Some(src_item),
            Some(src_container),
        );
        guard.on_pointer_move([140.0, 100.0], 2_010);
        guard.tick(2_290);
        guard.update_hover(Some(src_item), &resp, 2_290);
        assert_eq!(
            guard.evaluate_release([140.0, 100.0], Some(src_item), &resp, 2_410),
            DropCommitVerdict::Cancel(DragGuardCancelReason::SelfDrop)
        );

        // 3. 落点与源容器同源 -> SelfDrop。
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [100.0, 100.0],
            3_000,
            1,
            Some(src_item),
            Some(src_container),
        );
        guard.on_pointer_move([140.0, 100.0], 3_010);
        guard.tick(3_290);
        guard.update_hover(Some(src_container), &resp, 3_290);
        assert_eq!(
            guard.evaluate_release([140.0, 100.0], Some(src_container), &resp, 3_410),
            DropCommitVerdict::Cancel(DragGuardCancelReason::SelfDrop)
        );
    }

    #[test]
    fn double_click_guard_unlocks_early_at_18dp_or_after_280ms() {
        let mut guard = DragGuardSession::new();

        // 1. 双击窗口内 10.0dp（>= 8.0dp 但 < 18.0dp）仍保持 Pending；移动至 18.0dp 立即提前解锁。
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            1_000,
            2,
            None,
            None,
        );
        assert_eq!(
            guard.on_pointer_move([10.0, 0.0], 1_100),
            DragGuardPhase::Pending
        );
        assert_eq!(
            guard.on_pointer_move([18.0, 0.0], 1_120),
            DragGuardPhase::Arming
        );
        guard.cancel();

        // 2. 双击窗口内 10.0dp 等满 280ms 后正常解锁。
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            2_000,
            2,
            None,
            None,
        );
        assert_eq!(
            guard.on_pointer_move([10.0, 0.0], 2_279),
            DragGuardPhase::Pending
        );
        assert_eq!(
            guard.on_pointer_move([10.0, 0.0], 2_280),
            DragGuardPhase::Arming
        );
    }

    #[test]
    fn cross_window_continuity_outbound_handoff_and_atomic_arbitrator_cancel() {
        let mut guard = DragGuardSession::new();
        let mut arb = DragSessionArbitrator::new();
        let data_drag = ActiveDragKind::DataDrag {
            source_window: Some(WindowId::new(1)),
            is_external: false,
        };
        assert_eq!(arb.try_begin(data_drag), Ok(()));

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [0.0, 0.0],
            1_000,
            1,
            None,
            None,
        );
        // Pending 阶段绝不允许拉起系统外拖。
        assert!(!guard.can_start_outbound_external_drag(false));
        assert!(!guard.can_start_outbound_external_drag(true));

        // Arming 阶段仅在显式越出本窗后允许拉起系统外拖。
        assert_eq!(
            guard.on_pointer_move([20.0, 0.0], 1_010),
            DragGuardPhase::Arming
        );
        assert!(!guard.can_start_outbound_external_drag(false));
        assert!(guard.can_start_outbound_external_drag(true));

        // 进入 Armed 后，跨本进程窗与折返原窗绝不回退 Arming。
        assert_eq!(guard.tick(1_290), DragGuardPhase::Armed);
        guard.notify_window_transition(false);
        assert_eq!(guard.phase(), DragGuardPhase::Armed);
        assert!(guard.can_start_outbound_external_drag(false));
        guard.notify_window_transition(true);
        assert_eq!(guard.phase(), DragGuardPhase::Armed);

        // 原子取消同时清零守卫与进程仲裁器。
        assert_eq!(guard.cancel_with_arbitrator(&mut arb), data_drag);
        assert_eq!(guard.phase(), DragGuardPhase::Idle);
        assert_eq!(arb.active(), ActiveDragKind::None);
    }

    #[test]
    fn all_six_profiles_enforce_orthogonal_guard_policies() {
        let mut guard = DragGuardSession::new();
        let target = DropTargetId::new(50);

        // 1. DirectManipulation: 0ms 豁免，无 HUD 视觉态。
        assert_eq!(
            guard.begin_pointer_down(
                DragGuardProfile::DirectManipulation,
                [0.0, 0.0],
                100,
                1,
                None,
                None,
            ),
            DragGuardPhase::Armed
        );
        assert_eq!(guard.visual_state(100), None);
        assert!(
            guard
                .evaluate_release(
                    [1.0, 0.0],
                    Some(target),
                    &accept(DropEffect::Move, DropSafetyClass::Mutating),
                    100,
                )
                .is_commit()
        );

        // 2. WorkspaceTopology: 0ms 豁免且严禁叠加 HUD。
        assert_eq!(
            guard.begin_pointer_down(
                DragGuardProfile::WorkspaceTopology,
                [0.0, 0.0],
                200,
                1,
                None,
                None,
            ),
            DragGuardPhase::Armed
        );
        assert_eq!(guard.visual_state(200), None);
        guard.cancel();

        // 3. LayoutReorder: 6.0dp 起拖 + 120ms 意图时长 + 原点取消 + 免目标停留。
        guard.begin_pointer_down(
            DragGuardProfile::LayoutReorder,
            [0.0, 0.0],
            1_000,
            1,
            None,
            None,
        );
        assert_eq!(
            guard.on_pointer_move([5.9, 0.0], 1_010),
            DragGuardPhase::Pending
        );
        assert_eq!(
            guard.on_pointer_move([6.0, 0.0], 1_020),
            DragGuardPhase::Arming
        );
        assert_eq!(guard.tick(1_139), DragGuardPhase::Arming);
        assert_eq!(guard.tick(1_140), DragGuardPhase::Armed);
        assert!(
            guard
                .evaluate_release(
                    [20.0, 0.0],
                    Some(target),
                    &accept(DropEffect::Move, DropSafetyClass::Mutating),
                    1_140,
                )
                .is_commit()
        );

        // 4. ExternalInbound: 初始即 Armed，强制保留目标切换防抖（Mutating 80ms，Destructive 500ms）。
        guard.reset_all();
        assert_eq!(
            guard.begin_external_inbound([0.0, 0.0], 5_000),
            DragGuardPhase::Armed
        );
        let ext_mut = accept(DropEffect::Move, DropSafetyClass::Mutating);
        guard.update_hover(Some(target), &ext_mut, 5_000);
        assert_eq!(
            guard.evaluate_release([10.0, 0.0], Some(target), &ext_mut, 5_079),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet)
        );
        guard.begin_external_inbound([0.0, 0.0], 6_000);
        let ext_dest = accept(DropEffect::Move, DropSafetyClass::Destructive);
        guard.update_hover(Some(target), &ext_dest, 6_000);
        assert_eq!(
            guard.evaluate_release([10.0, 0.0], Some(target), &ext_dest, 6_499),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet)
        );
        guard.begin_external_inbound([0.0, 0.0], 7_000);
        guard.update_hover(Some(target), &ext_dest, 7_000);
        assert!(
            guard
                .evaluate_release([10.0, 0.0], Some(target), &ext_dest, 7_500)
                .is_commit()
        );

        // 5. InteractiveMenu: 仅保留 8.0dp 起拖防抖，越阈值即 Armed 且 0ms 停留放行。
        guard.begin_pointer_down(
            DragGuardProfile::InteractiveMenu,
            [0.0, 0.0],
            8_000,
            1,
            None,
            None,
        );
        assert_eq!(
            guard.on_pointer_move([7.9, 0.0], 8_010),
            DragGuardPhase::Pending
        );
        assert_eq!(
            guard.on_pointer_move([8.0, 0.0], 8_012),
            DragGuardPhase::Armed
        );
        assert!(
            guard
                .evaluate_release(
                    [8.0, 0.0],
                    Some(target),
                    &accept(DropEffect::Move, DropSafetyClass::Destructive),
                    8_012,
                )
                .is_commit()
        );
    }

    #[test]
    fn config_clamps_security_floors_on_builders_and_serde_deserialization() {
        // 1. Builder 传入 0 / 负数 / NaN 均必须强制钳制至安全下限。
        let clamped = DragGuardConfig::from_preset(DragGuardPreset::Relaxed)
            .with_drag_start_dp(0.0)
            .with_reorder_drag_start_dp(-10.0)
            .with_double_click_guard(0, f64::NAN)
            .with_intent_guard(0, 1.0)
            .with_origin_cancel_radius_dp(0.0)
            .with_destructive_hold_ms(10, 0)
            .with_mutating_dwell_ms(0, 0)
            .with_reversible_dwell_ms(0, 0);

        assert_eq!(clamped.drag_start_dp(), MIN_GUARD_DRAG_START_DP);
        assert_eq!(clamped.reorder_drag_start_dp(), MIN_GUARD_DRAG_START_DP);
        assert!(clamped.double_click_early_unlock_dp() >= MIN_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP);
        assert_eq!(clamped.min_intent_ms(), MIN_GUARD_INTENT_MS);
        assert_eq!(
            clamped.min_intent_distance_dp(),
            MIN_GUARD_INTENT_DISTANCE_DP
        );
        assert_eq!(
            clamped.origin_cancel_radius_dp(),
            MIN_GUARD_ORIGIN_CANCEL_RADIUS_DP
        );
        assert_eq!(clamped.destructive_hold_ms(), MIN_GUARD_DESTRUCTIVE_HOLD_MS);
        assert_eq!(
            clamped.destructive_chain_hold_ms(),
            MIN_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS
        );
        assert_eq!(clamped.mutating_dwell_ms(), MIN_GUARD_TARGET_DWELL_MS);
        assert_eq!(clamped.mutating_chain_dwell_ms(), MIN_GUARD_TARGET_DWELL_MS);
        assert_eq!(clamped.reversible_dwell_ms(), MIN_GUARD_TARGET_DWELL_MS);
        assert_eq!(
            clamped.reversible_chain_dwell_ms(),
            MIN_GUARD_TARGET_DWELL_MS
        );

        // 2. 反序列化被篡改为全 0 的 JSON 同样强制钳制至安全下限。
        let tampered_json = r#"{
            "drag_start_dp": 0.0,
            "reorder_drag_start_dp": 0.0,
            "double_click_guard_ms": 0,
            "double_click_early_unlock_dp": 0.0,
            "min_intent_ms": 0,
            "reorder_min_intent_ms": 0,
            "min_intent_distance_dp": 0.0,
            "origin_cancel_radius_dp": 0.0,
            "chain_window_ms": 0,
            "destructive_hold_ms": 0,
            "destructive_chain_hold_ms": 0,
            "mutating_dwell_ms": 0,
            "mutating_chain_dwell_ms": 0,
            "reversible_dwell_ms": 0,
            "reversible_chain_dwell_ms": 0,
            "external_mutating_dwell_ms": 0,
            "external_reversible_dwell_ms": 0
        }"#;
        let deserialized: DragGuardConfig =
            serde_json::from_str(tampered_json).expect("must deserialize tampered config");
        assert_eq!(deserialized.drag_start_dp(), MIN_GUARD_DRAG_START_DP);
        assert_eq!(deserialized.min_intent_ms(), MIN_GUARD_INTENT_MS);
        assert_eq!(deserialized.reorder_min_intent_ms(), MIN_GUARD_INTENT_MS);
        assert_eq!(
            deserialized.destructive_hold_ms(),
            MIN_GUARD_DESTRUCTIVE_HOLD_MS
        );
        assert_eq!(deserialized.mutating_dwell_ms(), MIN_GUARD_TARGET_DWELL_MS);
        assert_eq!(
            deserialized.reversible_dwell_ms(),
            MIN_GUARD_TARGET_DWELL_MS
        );

        // 3. 三档预设精确参数、序列化往返保持一致，且 Relaxed < Standard < Strict 严格单调。
        let strict = DragGuardConfig::from_preset(DragGuardPreset::Strict);
        let standard = DragGuardConfig::from_preset(DragGuardPreset::Standard);
        let relaxed = DragGuardConfig::from_preset(DragGuardPreset::Relaxed);
        assert!(strict.enabled());
        assert!(standard.enabled());
        assert!(relaxed.enabled());
        assert_eq!(relaxed.min_intent_ms(), 140);
        assert_eq!(relaxed.mutating_dwell_ms(), 80);
        assert_eq!(relaxed.mutating_chain_dwell_ms(), 50);
        assert_eq!(standard.min_intent_ms(), 280);
        assert_eq!(standard.mutating_dwell_ms(), 220);
        assert_eq!(standard.mutating_chain_dwell_ms(), 140);
        assert_eq!(strict.min_intent_ms(), 360);
        assert_eq!(strict.mutating_dwell_ms(), 300);
        assert_eq!(strict.mutating_chain_dwell_ms(), 180);
        assert!(strict.min_intent_ms() > standard.min_intent_ms());
        assert!(standard.min_intent_ms() > relaxed.min_intent_ms());
        assert!(strict.mutating_dwell_ms() > standard.mutating_dwell_ms());
        assert!(standard.mutating_dwell_ms() > relaxed.mutating_dwell_ms());
        assert!(strict.mutating_chain_dwell_ms() > standard.mutating_chain_dwell_ms());
        assert!(standard.mutating_chain_dwell_ms() > relaxed.mutating_chain_dwell_ms());
        let roundtrip: DragGuardConfig =
            serde_json::from_str(&serde_json::to_string(&standard).expect("serialize"))
                .expect("deserialize");
        assert_eq!(roundtrip, standard);
    }

    #[test]
    fn disabled_config_skips_timing_and_distance_gates_but_preserves_safety_invariants() {
        let mut guard = DragGuardSession::with_config(DragGuardConfig::disabled());
        let src_item = DropTargetId::new(11);
        let src_container = DropTargetId::new(12);
        let other = DropTargetId::new(13);
        let accept_destructive = accept(DropEffect::Move, DropSafetyClass::Destructive);

        // 1. 起拖直接 Armed，跳过位移阈值、意图时长、停留确认与原点取消区，仍签发 DropCommitGrant。
        assert_eq!(
            guard.begin_pointer_down(
                DragGuardProfile::DataPayload,
                [100.0, 100.0],
                1_000,
                1,
                Some(src_item),
                Some(src_container),
            ),
            DragGuardPhase::Armed
        );
        assert_eq!(guard.visual_state(1_000), Some(DragGuardVisualState::Armed));
        guard.update_hover(Some(other), &accept_destructive, 1_000);
        assert_eq!(guard.current_required_dwell_ms(), Some(0));
        let grant = guard
            .evaluate_release([101.0, 100.0], Some(other), &accept_destructive, 1_001)
            .into_grant()
            .expect("disabled guard must still issue DropCommitGrant");
        assert_eq!(grant.target_id(), other);
        assert_eq!(grant.effective_safety(), DropSafetyClass::Destructive);

        // 2. 自落（源条目与源容器）仍强制拦截 SelfDrop。
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [100.0, 100.0],
            2_000,
            1,
            Some(src_item),
            Some(src_container),
        );
        assert_eq!(
            guard.evaluate_release([120.0, 100.0], Some(src_item), &accept_destructive, 2_001),
            DropCommitVerdict::Cancel(DragGuardCancelReason::SelfDrop)
        );

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [100.0, 100.0],
            3_000,
            1,
            Some(src_item),
            Some(src_container),
        );
        assert_eq!(
            guard.evaluate_release(
                [120.0, 100.0],
                Some(src_container),
                &accept_destructive,
                3_001
            ),
            DropCommitVerdict::Cancel(DragGuardCancelReason::SelfDrop)
        );

        // 3. 目标拒绝/缺失目标标识仍强制拦截 TargetRejected。
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [100.0, 100.0],
            4_000,
            1,
            Some(src_item),
            Some(src_container),
        );
        assert_eq!(
            guard.evaluate_release([120.0, 100.0], None, &accept_destructive, 4_001),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetRejected)
        );

        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [100.0, 100.0],
            5_000,
            1,
            Some(src_item),
            Some(src_container),
        );
        assert_eq!(
            guard.evaluate_release(
                [120.0, 100.0],
                Some(other),
                &DropResponse::Reject {
                    reason: "unsupported".to_owned()
                },
                5_001
            ),
            DropCommitVerdict::Cancel(DragGuardCancelReason::TargetRejected)
        );

        // 4. 显式取消语义依然生效。
        guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [100.0, 100.0],
            6_000,
            1,
            Some(src_item),
            Some(src_container),
        );
        assert_eq!(guard.cancel(), DragGuardCancelReason::ExplicitCancel);
        assert_eq!(guard.phase(), DragGuardPhase::Idle);
        assert_eq!(
            guard.evaluate_release([120.0, 100.0], Some(other), &accept_destructive, 6_001),
            DropCommitVerdict::Cancel(DragGuardCancelReason::NotDragging)
        );

        // 5. 会话中途关闭开关可立即晋升 Pending/Arming 至 Armed。
        let mut mid = DragGuardSession::new();
        assert_eq!(
            mid.begin_pointer_down(
                DragGuardProfile::DataPayload,
                [0.0, 0.0],
                7_000,
                1,
                None,
                None,
            ),
            DragGuardPhase::Pending
        );
        mid.set_config(DragGuardConfig::disabled());
        assert_eq!(mid.phase(), DragGuardPhase::Armed);
        assert!(
            mid.evaluate_release([1.0, 0.0], Some(other), &accept_destructive, 7_001)
                .is_commit()
        );
    }

    #[test]
    fn enabled_roundtrip_preserves_preset_and_custom_tuning_losslessly() {
        let custom = DragGuardConfig::from_preset(DragGuardPreset::Strict)
            .with_drag_start_dp(12.5)
            .with_intent_guard(420, 26.0)
            .with_mutating_dwell_ms(340, 210);
        let disabled = custom.with_enabled(false);
        assert!(!disabled.enabled());
        assert_eq!(disabled.drag_start_dp(), 12.5);
        assert_eq!(disabled.min_intent_ms(), 420);
        assert_eq!(disabled.mutating_dwell_ms(), 340);
        assert_eq!(disabled.mutating_chain_dwell_ms(), 210);

        let reenabled = disabled.with_enabled(true);
        assert_eq!(reenabled, custom);
        assert!(reenabled.enabled());
    }

    #[test]
    fn legacy_json_without_enabled_defaults_to_true_and_clamps_invalid_values() {
        let legacy_json = r#"{
            "drag_start_dp": 2.0,
            "min_intent_ms": 50,
            "mutating_dwell_ms": 10
        }"#;
        let parsed: DragGuardConfig =
            serde_json::from_str(legacy_json).expect("must deserialize legacy json");
        assert!(parsed.enabled());
        assert_eq!(parsed.drag_start_dp(), MIN_GUARD_DRAG_START_DP);
        assert_eq!(parsed.min_intent_ms(), MIN_GUARD_INTENT_MS);
        assert_eq!(parsed.mutating_dwell_ms(), MIN_GUARD_TARGET_DWELL_MS);

        let explicit_false_json = r#"{
            "enabled": false,
            "drag_start_dp": 0.0,
            "min_intent_ms": 0,
            "mutating_dwell_ms": 0
        }"#;
        let parsed_disabled: DragGuardConfig =
            serde_json::from_str(explicit_false_json).expect("must deserialize disabled json");
        assert!(!parsed_disabled.enabled());
        assert_eq!(parsed_disabled.drag_start_dp(), MIN_GUARD_DRAG_START_DP);
        assert_eq!(parsed_disabled.min_intent_ms(), MIN_GUARD_INTENT_MS);
        assert_eq!(
            parsed_disabled.mutating_dwell_ms(),
            MIN_GUARD_TARGET_DWELL_MS
        );

        let inf_nan = DragGuardConfig::default()
            .with_drag_start_dp(f64::INFINITY)
            .with_origin_cancel_radius_dp(f64::NEG_INFINITY)
            .with_double_click_guard(100, f64::NAN);
        assert!(inf_nan.drag_start_dp().is_finite());
        assert!(inf_nan.origin_cancel_radius_dp().is_finite());
        assert!(inf_nan.double_click_early_unlock_dp().is_finite());
        assert!(inf_nan.drag_start_dp() >= MIN_GUARD_DRAG_START_DP);
        assert!(inf_nan.origin_cancel_radius_dp() >= MIN_GUARD_ORIGIN_CANCEL_RADIUS_DP);
        assert!(inf_nan.double_click_early_unlock_dp() >= MIN_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP);
    }
}
