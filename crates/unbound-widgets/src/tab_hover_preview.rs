//! 标签悬停预览会话（[`HoverPreviewSession`]）与声明式预览卡片（[`TabHoverPreviewCardDesc`]）（ADR-0133）。
//!
//! 本模块提供框架层通用、零业务耦合的标签悬停预览闭环：
//! 1. **托管悬停会话 [`HoverPreviewSession`]**：
//!    - 冷态悬停默认 `400ms` 延迟弹出（[`TAB_HOVER_PREVIEW_DELAY_MS`]）；
//!    - 同组标签在显示中或关闭后 `300ms` 预热窗口内（[`TAB_HOVER_PREVIEW_WARMUP_MS`]）零延迟切换；
//!    - 跨组严格隔离（不同 `group_id` 必须重新经历完整 `400ms` 延迟）；
//!    - 标签子节点归属防闪烁（例如指针移至关闭按钮 `tab_close_node` / `workspace_tab_close_node` 时仍视为归属同一标签）；
//!    - 指针移入预览卡片自身区域时保活（Interactive Bridge，附带 `180ms` 过渡宽限期 [`TAB_HOVER_PREVIEW_BRIDGE_GRACE_MS`]）；
//!    - 自动联动外部拖拽抑制（`is_hover_preview_suppressed()`）与垂直标签栏展开稳态（`is_expand_steady()`）。
//! 2. **声明式预览卡片 [`TabHoverPreviewCardDesc`] & [`emit_tab_hover_preview_card`]**：
//!    - 严格通过 [`SurfaceChrome::overlay`] 渲染非阻断浮层底板，一致响应四档 `SurfaceStyle` 与高对比降级；
//!    - 遵循 [`OverlayMotionKind`] 与 `reduced_motion` 零延迟瞬切契约（ADR-0123 / ADR-0126）；
//!    - 支持 L1 主帧热快照、L2 静态 SDR 外部纹理零拷贝与 L3 结构化元数据兜底卡自动退化——
//!      纹理缺失、`Pending` 或失效时自动退化为「图标 + 标题 + 摘要」元数据卡，结构性杜绝纯黑占位块；
//!    - 首期落地主窗非阻断内联浮层（[`TabPreviewHostMode::InlineOverlay`]），并预留经 `FloatingHost`
//!      池化原生透明浮窗扩展口（[`TabPreviewHostMode::FloatingHostOverflow`]）。

use accesskit::Role;
use smallvec::SmallVec;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{
    ExternalTextureFilter, GpuPayload, ImageChannelMask, PrimType, SubElement,
};
use unbound_icons::{IconRenderOptions, IconSource};
use unbound_input::{CursorKind, HitLayer, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::ergonomics::{AlignX, AlignY, TextCtx};
use crate::icon_renderer::IconDrawCommand;
use crate::overlay::{
    OverlayEntry, OverlayMotionKind, PlacedPopup, Placement, ResolvedOverlayMotion,
    TOOLTIP_VIEWPORT_MARGIN, place_adaptive_popup,
};
use crate::primitive::{glyphs as emit_glyphs, instance, outlined};
use crate::surface_chrome::{SurfaceChrome, SurfaceOverride};
use crate::{OverlaySurface, WidgetOutput};

/// 冷态悬停标签触发预览卡的默认延迟时长（毫秒）。
pub const TAB_HOVER_PREVIEW_DELAY_MS: f32 = 400.0;

/// 同组标签零延迟切换的预热窗口时长（毫秒）。
pub const TAB_HOVER_PREVIEW_WARMUP_MS: f32 = 300.0;

/// 指针离开标签向预览卡移动的保活桥接宽限期（毫秒）。
pub const TAB_HOVER_PREVIEW_BRIDGE_GRACE_MS: f32 = 180.0;

/// 预览卡片默认宽度（逻辑像素）。
pub const TAB_PREVIEW_CARD_WIDTH: f32 = 360.0;

/// 预览图像槽安全退化最小边长阈值（逻辑像素；低于该阈值时跳过图像槽避免碎条）。
const TAB_PREVIEW_MIN_MEDIA_EXTENT: f32 = 16.0;

/// 预览卡片默认圆角半径（逻辑像素，对齐 WinUI `OverlayCornerRadius = 8`）。
pub const TAB_PREVIEW_CARD_RADIUS: f32 = 8.0;

/// 预览卡片默认内边距（逻辑像素）。
pub const TAB_PREVIEW_CARD_PADDING: f32 = 12.0;

/// 预览卡片默认海拔阴影模糊半径（逻辑像素）。
pub const TAB_PREVIEW_CARD_SHADOW: f32 = 22.0;

/// 预览图像槽圆角半径（逻辑像素）。
const TAB_PREVIEW_MEDIA_RADIUS: f32 = 4.0;

/// 预览卡片头部主标题字号（逻辑像素）。
const TAB_PREVIEW_TITLE_FONT_SIZE: f32 = 13.0;

/// 预览卡片副标题与摘要字号（逻辑像素）。
const TAB_PREVIEW_SUBTITLE_FONT_SIZE: f32 = 11.5;

/// 预览卡片状态徽章字号（逻辑像素）。
const TAB_PREVIEW_BADGE_FONT_SIZE: f32 = 10.5;

/// 预览卡片头部图标光学尺寸（逻辑像素）。
const TAB_PREVIEW_HEADER_ICON_SIZE: f32 = 16.0;

/// L3 元数据兜底卡放大图标容器尺寸（逻辑像素）。
const TAB_PREVIEW_L3_ICON_BOX: f32 = 32.0;

/// L3 元数据兜底卡图标光学尺寸（逻辑像素）。
const TAB_PREVIEW_L3_ICON_SIZE: f32 = 18.0;

/// 标签悬停预览会话时序配置。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct HoverPreviewSessionConfig {
    /// 冷态悬停延迟（默认 `400.0ms`）。
    pub delay_ms: f32,
    /// 同组零延迟切换预热窗口（默认 `300.0ms`）。
    pub warmup_ms: f32,
    /// 指针离开标签向预览卡移动的保活桥接宽限期（默认 `180.0ms`）。
    pub bridge_grace_ms: f32,
}

impl Default for HoverPreviewSessionConfig {
    fn default() -> Self {
        Self {
            delay_ms: TAB_HOVER_PREVIEW_DELAY_MS,
            warmup_ms: TAB_HOVER_PREVIEW_WARMUP_MS,
            bridge_grace_ms: TAB_HOVER_PREVIEW_BRIDGE_GRACE_MS,
        }
    }
}

/// 单个可触发悬停预览的标签目标及其归属子节点集合。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoverPreviewTarget {
    /// 所属标签组标识（用于同组 300ms 零延迟切换与跨组严格隔离）。
    pub group_id: u64,
    /// 稳定标签标识。
    pub tab_id: u64,
    /// 标签主命中锚点节点键。
    pub anchor_node: u64,
    /// 归属该标签的子节点集合（例如关闭按钮、徽章或静音按钮），悬停其上时保持同一标签归属不闪烁。
    pub owned_nodes: SmallVec<[u64; 4]>,
}

impl HoverPreviewTarget {
    /// 构造一个标签悬停目标。
    #[must_use]
    pub fn new(group_id: u64, tab_id: u64, anchor_node: u64) -> Self {
        Self {
            group_id,
            tab_id,
            anchor_node,
            owned_nodes: SmallVec::new(),
        }
    }

    /// 附加一个归属该标签的子节点键（如 `tab_close_node` / `workspace_tab_close_node`）。
    #[must_use]
    pub fn with_owned_node(mut self, child_node: u64) -> Self {
        if child_node != self.anchor_node && !self.owned_nodes.contains(&child_node) {
            self.owned_nodes.push(child_node);
        }
        self
    }

    /// 批量附加多个归属该标签的子节点键。
    #[must_use]
    pub fn with_owned_nodes(mut self, children: impl IntoIterator<Item = u64>) -> Self {
        for child in children {
            if child != self.anchor_node && !self.owned_nodes.contains(&child) {
                self.owned_nodes.push(child);
            }
        }
        self
    }

    /// 判断给定命中节点键是否归属于本标签（主节点或任意已登记子节点）。
    #[must_use]
    pub fn owns_node(&self, node: u64) -> bool {
        self.anchor_node == node || self.owned_nodes.contains(&node)
    }
}

/// 悬停预览会话当前所处阶段。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub enum HoverPreviewPhase {
    /// 隐藏态。
    #[default]
    Hidden,
    /// 等待延迟到期态（冷态 400ms 倒计时）。
    Pending {
        /// 目标标签所属组 ID。
        group_id: u64,
        /// 目标标签稳定 ID。
        tab_id: u64,
        /// 目标标签锚点节点键。
        anchor_node: u64,
        /// 剩余等待时长（毫秒）。
        remaining_ms: f32,
    },
    /// 可见展示态。
    Visible {
        /// 当前展示标签所属组 ID。
        group_id: u64,
        /// 当前展示标签稳定 ID。
        tab_id: u64,
        /// 当前展示标签锚点节点键。
        anchor_node: u64,
        /// 指针离开标签且尚未进入预览卡时的保活桥接剩余时长；指针在标签或卡片内时为 `None`。
        bridge_grace_remaining_ms: Option<f32>,
    },
}

/// 单帧步进 [`HoverPreviewSession::step`] 的输入快照。
#[derive(Clone, Debug)]
pub struct HoverPreviewStepInput<'a> {
    /// 当前帧指针命中的节点键（`None` 表示未命中任何节点）。
    pub hovered_node: Option<u64>,
    /// 本帧可触发预览的标签目标集合（用于自动解析主节点与关闭按钮等子节点归属）。
    pub targets: &'a [HoverPreviewTarget],
    /// 指针是否正位于预览卡片自身命中区域内（Interactive Bridge 保活）。
    pub pointer_over_card: bool,
    /// 外部抑制标志（应联动 `is_hover_preview_suppressed()`，拖拽期间为 `true`）。
    pub preview_suppressed: bool,
    /// 垂直标签栏是否处于展开稳态（应联动 `is_expand_steady()`；横向标签栏传 `true`）。
    pub vertical_strip_expand_steady: bool,
    /// 距上一帧经过的时长（毫秒）。
    pub dt_ms: f32,
}

impl<'a> HoverPreviewStepInput<'a> {
    /// 构造基础单帧步进输入（默认未抑制、垂直栏稳态）。
    #[must_use]
    pub const fn new(
        hovered_node: Option<u64>,
        targets: &'a [HoverPreviewTarget],
        dt_ms: f32,
    ) -> Self {
        Self {
            hovered_node,
            targets,
            pointer_over_card: false,
            preview_suppressed: false,
            vertical_strip_expand_steady: true,
            dt_ms,
        }
    }

    /// 设置指针是否位于预览卡片区域内（Interactive Bridge）。
    #[must_use]
    pub const fn with_pointer_over_card(mut self, pointer_over_card: bool) -> Self {
        self.pointer_over_card = pointer_over_card;
        self
    }

    /// 联动外部拖拽或交互抑制标志（如 `WorkspaceWindowShell::is_hover_preview_suppressed()`）。
    #[must_use]
    pub const fn with_preview_suppressed(mut self, suppressed: bool) -> Self {
        self.preview_suppressed = suppressed;
        self
    }

    /// 联动垂直标签栏展开稳态标志（如 `VerticalTabStripWidget::is_expand_steady(...)`）。
    #[must_use]
    pub const fn with_vertical_strip_expand_steady(mut self, steady: bool) -> Self {
        self.vertical_strip_expand_steady = steady;
        self
    }
}

/// 单帧步进后的状态变化摘要。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct HoverPreviewTransition {
    /// 可见性是否发生变化（隐藏 ↔ 显示）。
    pub visibility_changed: bool,
    /// 当前展示的 `(group_id, tab_id)` 是否发生变化。
    pub active_tab_changed: bool,
    /// 会话是否仍存在进行中的计时器（延迟、桥接宽限或预热窗口），供低功耗停表决策使用。
    pub needs_tick: bool,
}

impl HoverPreviewTransition {
    /// 是否需要请求界面重绘。
    #[must_use]
    pub const fn needs_repaint(self) -> bool {
        self.visibility_changed || self.active_tab_changed
    }
}

/// 独立托管的标签悬停预览状态机。
///
/// 统一封装 400ms 冷态延迟、300ms 同组零延迟切换、跨组隔离、标签子节点归属防闪烁、
/// 指针移入卡片保活（Interactive Bridge）以及拖拽/垂直栏非稳态自动抑制。
#[derive(Clone, Debug, PartialEq)]
pub struct HoverPreviewSession {
    config: HoverPreviewSessionConfig,
    phase: HoverPreviewPhase,
    now_ms: f32,
    /// 上一次预览卡关闭时所属的组 ID（用于 300ms 同组预热与跨组严格隔离）。
    last_warmup_group: Option<u64>,
    /// 上一次预览卡关闭的时间戳（毫秒）。
    last_hidden_at_ms: Option<f32>,
}

impl Default for HoverPreviewSession {
    fn default() -> Self {
        Self::new()
    }
}

impl HoverPreviewSession {
    /// 使用默认时序参数（400ms 延迟 / 300ms 同组预热 / 180ms 卡片桥接宽限）创建会话。
    #[must_use]
    pub fn new() -> Self {
        Self::with_config(HoverPreviewSessionConfig::default())
    }

    /// 使用自定义时序配置创建会话。
    #[must_use]
    pub fn with_config(config: HoverPreviewSessionConfig) -> Self {
        Self {
            config: HoverPreviewSessionConfig {
                delay_ms: config.delay_ms.max(0.0),
                warmup_ms: config.warmup_ms.max(0.0),
                bridge_grace_ms: config.bridge_grace_ms.max(0.0),
            },
            phase: HoverPreviewPhase::Hidden,
            now_ms: 0.0,
            last_warmup_group: None,
            last_hidden_at_ms: None,
        }
    }

    /// 返回当前生效的时序配置。
    #[must_use]
    pub const fn config(&self) -> HoverPreviewSessionConfig {
        self.config
    }

    /// 返回当前所处阶段。
    #[must_use]
    pub const fn phase(&self) -> HoverPreviewPhase {
        self.phase
    }

    /// 预览卡片当前是否处于可见展示态。
    #[must_use]
    pub const fn is_visible(&self) -> bool {
        matches!(self.phase, HoverPreviewPhase::Visible { .. })
    }

    /// 返回当前正在展示的 `(group_id, tab_id)`；隐藏或待延迟态返回 `None`。
    #[must_use]
    pub const fn active_tab(&self) -> Option<(u64, u64)> {
        match self.phase {
            HoverPreviewPhase::Visible {
                group_id, tab_id, ..
            } => Some((group_id, tab_id)),
            HoverPreviewPhase::Hidden | HoverPreviewPhase::Pending { .. } => None,
        }
    }

    /// 返回当前正在展示的标签锚点节点键；非可见态返回 `None`。
    #[must_use]
    pub const fn active_anchor_node(&self) -> Option<u64> {
        match self.phase {
            HoverPreviewPhase::Visible { anchor_node, .. } => Some(anchor_node),
            HoverPreviewPhase::Hidden | HoverPreviewPhase::Pending { .. } => None,
        }
    }

    /// 是否存在尚未到期的延迟或宽限倒计时，用于控制帧循环在静止时停表零唤醒。
    #[must_use]
    pub const fn needs_timer_tick(&self) -> bool {
        match self.phase {
            HoverPreviewPhase::Pending { .. } => true,
            HoverPreviewPhase::Visible {
                bridge_grace_remaining_ms,
                ..
            } => bridge_grace_remaining_ms.is_some(),
            HoverPreviewPhase::Hidden => false,
        }
    }

    /// 返回下一次状态翻转的预计剩余毫秒数（无进行中倒计时时返回 `None`）。
    #[must_use]
    pub const fn next_deadline_ms(&self) -> Option<f32> {
        match self.phase {
            HoverPreviewPhase::Pending { remaining_ms, .. } => Some(remaining_ms),
            HoverPreviewPhase::Visible {
                bridge_grace_remaining_ms,
                ..
            } => bridge_grace_remaining_ms,
            HoverPreviewPhase::Hidden => None,
        }
    }

    /// 立即收起预览卡，并保留当前组的 300ms 预热窗口（若之前处于可见态）。
    pub fn dismiss(&mut self) {
        if let HoverPreviewPhase::Visible { group_id, .. } = self.phase {
            self.last_warmup_group = Some(group_id);
            self.last_hidden_at_ms = Some(self.now_ms);
        }
        self.phase = HoverPreviewPhase::Hidden;
    }

    /// 立即收起预览卡并清空同组预热窗口（用于拖拽开始、锁屏隐私切换或窗口失焦）。
    pub fn dismiss_and_clear_warmup(&mut self) {
        self.phase = HoverPreviewPhase::Hidden;
        self.last_warmup_group = None;
        self.last_hidden_at_ms = None;
    }

    /// 判断指定标签组当前是否处于同组 300ms 零延迟预热窗口内。
    #[must_use]
    pub fn is_group_warm(&self, group_id: u64) -> bool {
        match (self.last_warmup_group, self.last_hidden_at_ms) {
            (Some(warm_group), Some(hidden_at)) if warm_group == group_id => {
                (self.now_ms - hidden_at) <= self.config.warmup_ms
            }
            _ => false,
        }
    }

    /// 按单帧输入推进悬停预览状态机。
    pub fn step(&mut self, input: HoverPreviewStepInput<'_>) -> HoverPreviewTransition {
        let prev_visible = self.is_visible();
        let prev_active = self.active_tab();

        let dt = if input.dt_ms.is_finite() {
            input.dt_ms.max(0.0)
        } else {
            0.0
        };
        self.now_ms += dt;

        // 1. 拖拽抑制或垂直标签栏尚未到达展开稳态时强制收起并清空预热窗口。
        if input.preview_suppressed || !input.vertical_strip_expand_steady {
            self.dismiss_and_clear_warmup();
            return HoverPreviewTransition {
                visibility_changed: prev_visible != self.is_visible(),
                active_tab_changed: prev_active != self.active_tab(),
                needs_tick: false,
            };
        }

        // 2. 解析当前指针命中的标签归属（含关闭按钮等 owned_nodes，防闪烁）。
        let hovered_target = input
            .hovered_node
            .and_then(|node| input.targets.iter().find(|t| t.owns_node(node)));

        match hovered_target {
            Some(target) => {
                self.step_with_hovered_target(target, dt);
            }
            None => {
                self.step_without_hovered_target(input.pointer_over_card, dt);
            }
        }

        HoverPreviewTransition {
            visibility_changed: prev_visible != self.is_visible(),
            active_tab_changed: prev_active != self.active_tab(),
            needs_tick: self.needs_timer_tick(),
        }
    }

    fn step_with_hovered_target(&mut self, target: &HoverPreviewTarget, dt_ms: f32) {
        match self.phase {
            HoverPreviewPhase::Visible {
                group_id, tab_id, ..
            } => {
                if group_id == target.group_id && tab_id == target.tab_id {
                    // 仍在同一标签或其关闭按钮等子节点上：取消桥接宽限倒计时，稳定保活。
                    self.phase = HoverPreviewPhase::Visible {
                        group_id,
                        tab_id,
                        anchor_node: target.anchor_node,
                        bridge_grace_remaining_ms: None,
                    };
                } else if group_id == target.group_id {
                    // 同组切换到相邻标签：零延迟立即切换。
                    self.phase = HoverPreviewPhase::Visible {
                        group_id: target.group_id,
                        tab_id: target.tab_id,
                        anchor_node: target.anchor_node,
                        bridge_grace_remaining_ms: None,
                    };
                } else {
                    // 跨组切换：严格组隔离，必须隐藏旧组卡片并重新经历 400ms 冷态延迟。
                    self.last_warmup_group = Some(group_id);
                    self.last_hidden_at_ms = Some(self.now_ms);
                    self.enter_pending(target);
                }
            }
            HoverPreviewPhase::Pending {
                group_id,
                tab_id,
                remaining_ms,
                ..
            } => {
                if group_id == target.group_id && tab_id == target.tab_id {
                    let next_remaining = (remaining_ms - dt_ms).max(0.0);
                    if next_remaining <= 0.0 {
                        self.phase = HoverPreviewPhase::Visible {
                            group_id: target.group_id,
                            tab_id: target.tab_id,
                            anchor_node: target.anchor_node,
                            bridge_grace_remaining_ms: None,
                        };
                    } else {
                        self.phase = HoverPreviewPhase::Pending {
                            group_id,
                            tab_id,
                            anchor_node: target.anchor_node,
                            remaining_ms: next_remaining,
                        };
                    }
                } else if self.is_group_warm(target.group_id) {
                    // 新目标所属组处于 300ms 预热窗口内：零延迟直接弹出。
                    self.phase = HoverPreviewPhase::Visible {
                        group_id: target.group_id,
                        tab_id: target.tab_id,
                        anchor_node: target.anchor_node,
                        bridge_grace_remaining_ms: None,
                    };
                } else {
                    self.enter_pending(target);
                }
            }
            HoverPreviewPhase::Hidden => {
                if self.is_group_warm(target.group_id) || self.config.delay_ms <= 0.0 {
                    // 同组 300ms 预热窗口内零延迟弹出。
                    self.phase = HoverPreviewPhase::Visible {
                        group_id: target.group_id,
                        tab_id: target.tab_id,
                        anchor_node: target.anchor_node,
                        bridge_grace_remaining_ms: None,
                    };
                } else {
                    self.enter_pending(target);
                }
            }
        }
    }

    fn step_without_hovered_target(&mut self, pointer_over_card: bool, dt_ms: f32) {
        match self.phase {
            HoverPreviewPhase::Visible {
                group_id,
                tab_id,
                anchor_node,
                bridge_grace_remaining_ms,
            } => {
                if pointer_over_card {
                    // Interactive Bridge：指针已进入预览卡片区域，清除宽限期稳定保活。
                    self.phase = HoverPreviewPhase::Visible {
                        group_id,
                        tab_id,
                        anchor_node,
                        bridge_grace_remaining_ms: None,
                    };
                } else {
                    let remaining = match bridge_grace_remaining_ms {
                        Some(rem) => (rem - dt_ms).max(0.0),
                        None => (self.config.bridge_grace_ms - dt_ms).max(0.0),
                    };
                    if remaining <= 0.0 {
                        // 宽限期结束：收起卡片并开启同组 300ms 预热窗口。
                        self.last_warmup_group = Some(group_id);
                        self.last_hidden_at_ms = Some(self.now_ms);
                        self.phase = HoverPreviewPhase::Hidden;
                    } else {
                        self.phase = HoverPreviewPhase::Visible {
                            group_id,
                            tab_id,
                            anchor_node,
                            bridge_grace_remaining_ms: Some(remaining),
                        };
                    }
                }
            }
            HoverPreviewPhase::Pending { .. } => {
                // 尚未弹出就离开标签，直接归回隐藏态。
                self.phase = HoverPreviewPhase::Hidden;
            }
            HoverPreviewPhase::Hidden => {}
        }
    }

    fn enter_pending(&mut self, target: &HoverPreviewTarget) {
        if self.config.delay_ms <= 0.0 {
            self.phase = HoverPreviewPhase::Visible {
                group_id: target.group_id,
                tab_id: target.tab_id,
                anchor_node: target.anchor_node,
                bridge_grace_remaining_ms: None,
            };
        } else {
            self.phase = HoverPreviewPhase::Pending {
                group_id: target.group_id,
                tab_id: target.tab_id,
                anchor_node: target.anchor_node,
                remaining_ms: self.config.delay_ms,
            };
        }
    }
}

/// 预览卡片当前生效的三层呈现分级（ADR-0133）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TabPreviewTier {
    /// L1：主帧后 ROI GPU Blit 捕获的激活态热快照。
    L1WarmSnapshot,
    /// L2：静态标准 SDR 外部纹理零拷贝直采。
    L2StaticSdr,
    /// L3：结构化元数据兜底卡（图标 + 标题 + 摘要，彻底消除黑块）。
    L3MetadataFallback,
}

/// 预览卡片的媒体内容输入（三层自动退化模型）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum TabPreviewMedia {
    /// L1 主帧后 ROI GPU Blit 热快照。
    WarmSnapshot {
        /// Bindless 外部纹理槽位号。
        slot: u32,
        /// 物理像素尺寸 `[width, height]`（`<= 768×768`）。
        physical_size: [u32; 2],
        /// 是否为硬件 sRGB 纹理并透传 `IMAGE_FLAG_LINEAR_SOURCE`（默认 `true`）。
        linear_source: bool,
        /// 纹理是否因主题/DPI/Resize 处于 Stale 过渡态（非黑过渡）。
        stale: bool,
    },
    /// L2 静态标准 SDR 外部纹理零拷贝槽位。
    StaticSdrTexture {
        /// Bindless 外部纹理槽位号。
        slot: u32,
        /// 物理像素尺寸 `[width, height]`。
        physical_size: [u32; 2],
        /// 是否为硬件 sRGB 纹理并透传 `IMAGE_FLAG_LINEAR_SOURCE`。
        linear_source: bool,
    },
    /// L3 结构化元数据兜底卡（纹理缺失、`Pending`、失效或门控拦截时的默认安全态）。
    #[default]
    MetadataFallback,
}

impl TabPreviewMedia {
    /// 构造 L1 热快照内容（若尺寸非法则自动安全退化至 L3 元数据卡）。
    #[must_use]
    pub const fn warm_snapshot(
        slot: u32,
        physical_size: [u32; 2],
        linear_source: bool,
        stale: bool,
    ) -> Self {
        if slot == 0 || physical_size[0] == 0 || physical_size[1] == 0 {
            Self::MetadataFallback
        } else {
            Self::WarmSnapshot {
                slot,
                physical_size,
                linear_source,
                stale,
            }
        }
    }

    /// 构造 L2 静态 SDR 外部纹理内容（若尺寸非法则自动安全退化至 L3 元数据卡）。
    #[must_use]
    pub const fn static_sdr(slot: u32, physical_size: [u32; 2], linear_source: bool) -> Self {
        if slot == 0 || physical_size[0] == 0 || physical_size[1] == 0 {
            Self::MetadataFallback
        } else {
            Self::StaticSdrTexture {
                slot,
                physical_size,
                linear_source,
            }
        }
    }

    /// 解析当前媒体输入对应的有效呈现层级；无效槽位或零尺寸一律安全退化为 [`TabPreviewTier::L3MetadataFallback`]。
    #[must_use]
    pub const fn effective_tier(self) -> TabPreviewTier {
        match self {
            Self::WarmSnapshot {
                slot,
                physical_size,
                ..
            } if slot > 0 && physical_size[0] > 0 && physical_size[1] > 0 => {
                TabPreviewTier::L1WarmSnapshot
            }
            Self::StaticSdrTexture {
                slot,
                physical_size,
                ..
            } if slot > 0 && physical_size[0] > 0 && physical_size[1] > 0 => {
                TabPreviewTier::L2StaticSdr
            }
            _ => TabPreviewTier::L3MetadataFallback,
        }
    }

    /// 提取可渲染的图像纹理参数 `(slot, physical_size, linear_source)`；若应退化为 L3 则返回 `None`。
    #[must_use]
    pub const fn ready_texture(self) -> Option<(u32, [u32; 2], bool)> {
        match self {
            Self::WarmSnapshot {
                slot,
                physical_size,
                linear_source,
                ..
            }
            | Self::StaticSdrTexture {
                slot,
                physical_size,
                linear_source,
            } if slot > 0 && physical_size[0] > 0 && physical_size[1] > 0 => {
                Some((slot, physical_size, linear_source))
            }
            _ => None,
        }
    }
}

/// 预览卡片的宿主承载模式（预留 `FloatingHost` 原生溢出浮窗扩展口）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TabPreviewHostMode {
    /// 首期默认：主窗非阻断内联浮层（经 [`place_adaptive_popup`] 约束在主窗安全区内）。
    #[default]
    InlineOverlay,
    /// 预留扩展口：当预览卡溢出小窗口边界时，交由 `FloatingHost` 池化原生透明浮窗承接（对应 `GhostPurpose::PreviewPopup`）。
    FloatingHostOverflow,
}

/// 声明式标签悬停预览卡片描述符（[`TabHoverPreviewCardDesc`]）。
#[derive(Clone, Debug, PartialEq)]
pub struct TabHoverPreviewCardDesc {
    /// 目标标签锚点矩形。
    pub anchor: Rect,
    /// 宿主窗口视口矩形。
    pub viewport: Rect,
    /// 首选停靠方向（横向标签栏默认 `BottomStart`，垂直标签栏推荐 `RightStart`）。
    pub placement: Placement,
    /// 卡片宽度（逻辑像素，默认 `360.0`）。
    pub width: f32,
    /// 标签主标题。
    pub title: String,
    /// 可选副标题、路径或实时摘要文案。
    pub subtitle: Option<String>,
    /// 可选状态徽章文案（如 `"Live"` / `"Active"` / `"Metadata"`）。
    pub badge: Option<String>,
    /// 可选标签图标（统一 [`IconSource`]）。
    pub icon: Option<IconSource>,
    /// L1/L2/L3 媒体内容（缺失、无效或 `Pending` 时自动退化为 L3 结构化元数据卡）。
    pub media: TabPreviewMedia,
    /// 卡片圆角半径（逻辑像素，默认 `8.0`）。
    pub radius: f32,
    /// 海拔阴影模糊半径（逻辑像素，默认 `22.0`）。
    pub elevation_shadow: f32,
    /// 可选局部表面材质覆写（未设置时严格响应全局四档 `SurfaceStyle`）。
    pub surface_override: Option<SurfaceOverride>,
    /// 入退场语义动效类型（默认 [`OverlayMotionKind::Fade`]）。
    pub motion: OverlayMotionKind,
    /// 系统减弱动效偏好（为 `true` 时强制 `0ms` 瞬切且禁用空间位移）。
    pub reduced_motion: bool,
    /// 宿主承载模式（首期默认 [`TabPreviewHostMode::InlineOverlay`]，预留 `FloatingHostOverflow` 扩展口）。
    pub host_mode: TabPreviewHostMode,
}

impl TabHoverPreviewCardDesc {
    /// 创建默认标签悬停预览卡片描述符（默认 `BottomStart`、L3 元数据兜底态、`Fade` 动效与主窗内联浮层）。
    #[must_use]
    pub fn new(anchor: Rect, viewport: Rect, title: impl Into<String>) -> Self {
        Self {
            anchor,
            viewport,
            placement: Placement::BottomStart,
            width: TAB_PREVIEW_CARD_WIDTH,
            title: title.into(),
            subtitle: None,
            badge: None,
            icon: None,
            media: TabPreviewMedia::MetadataFallback,
            radius: TAB_PREVIEW_CARD_RADIUS,
            elevation_shadow: TAB_PREVIEW_CARD_SHADOW,
            surface_override: None,
            motion: OverlayMotionKind::Fade,
            reduced_motion: false,
            host_mode: TabPreviewHostMode::InlineOverlay,
        }
    }

    /// 设置首选停靠方向。
    #[must_use]
    pub const fn with_placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    /// 设置卡片宽度（逻辑像素，自动保底 `>= 180.0`）。
    #[must_use]
    pub fn with_width(mut self, width: f32) -> Self {
        self.width = width.max(180.0);
        self
    }

    /// 设置副标题或内容摘要。
    #[must_use]
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        let s = subtitle.into();
        self.subtitle = if s.is_empty() { None } else { Some(s) };
        self
    }

    /// 设置状态徽章文案。
    #[must_use]
    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        let s = badge.into();
        self.badge = if s.is_empty() { None } else { Some(s) };
        self
    }

    /// 设置标签图标源。
    #[must_use]
    pub fn with_icon(mut self, icon: IconSource) -> Self {
        self.icon = Some(icon);
        self
    }

    /// 设置媒体内容（L1 热快照、L2 静态 SDR 零拷贝或 L3 元数据兜底）。
    #[must_use]
    pub const fn with_media(mut self, media: TabPreviewMedia) -> Self {
        self.media = media;
        self
    }

    /// 设置局部表面材质覆写（ADR-0085）。
    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    /// 设置入退场语义动效类型。
    #[must_use]
    pub const fn with_motion(mut self, motion: OverlayMotionKind) -> Self {
        self.motion = motion;
        self
    }

    /// 设置减弱动效偏好（`true` 时强制 `0ms` 瞬切）。
    #[must_use]
    pub const fn with_reduced_motion(mut self, reduced_motion: bool) -> Self {
        self.reduced_motion = reduced_motion;
        self
    }

    /// 设置宿主承载模式（首期默认内联浮层，预留 `FloatingHost` 扩展口）。
    #[must_use]
    pub const fn with_host_mode(mut self, host_mode: TabPreviewHostMode) -> Self {
        self.host_mode = host_mode;
        self
    }

    /// 按 `reduced_motion` 偏好解析当前生效的浮层动效契约。
    #[must_use]
    pub const fn resolved_motion(&self) -> ResolvedOverlayMotion {
        self.motion.resolve(self.reduced_motion)
    }

    /// 构造该标签悬停预览卡片对应的单一真源 [`OverlayEntry`]（`OverlayKind::HoverPreview`）。
    ///
    /// 同时被 [`emit_tab_hover_preview_card`] 内部复用，供宿主直接传入 `ViewBuilder::overlay_layer`，
    /// 消除手工构造 `OverlayEntry::floating_chrome` 引发的浮层通道漂移。
    #[must_use]
    pub fn overlay_entry(&self, overlay_node: u64, anchor_node: u64) -> OverlayEntry {
        OverlayEntry::hover_preview(overlay_node, anchor_node, self.layout().outer_rect)
    }

    /// 计算当前卡片的布局几何（含真实比例自适应高度、视口防溢出定位与 L1/L2/L3 呈现层级）。
    #[must_use]
    pub fn layout(&self) -> TabHoverPreviewCardLayout {
        let effective_tier = self.media.effective_tier();
        let ready_media = self.media.ready_texture();
        let has_media = ready_media.is_some();
        let pad = TAB_PREVIEW_CARD_PADDING;
        let width = self.width.max(180.0);
        let header_h = if has_media {
            if self.subtitle.is_some() { 36.0 } else { 22.0 }
        } else if self.subtitle.is_some() {
            42.0
        } else {
            32.0
        };
        let media_gap = if has_media { 8.0 } else { 0.0 };
        let safe_vp_w = (self.viewport.size.x - TOOLTIP_VIEWPORT_MARGIN * 2.0).max(0.0);
        let effective_w = if safe_vp_w > 0.0 {
            width.min(safe_vp_w)
        } else {
            width
        };
        let natural_inner_w = (effective_w - pad * 2.0).max(0.0);
        let natural_mh = match ready_media {
            Some((_, [phys_w, phys_h], _)) if phys_w > 0 && phys_h > 0 => {
                natural_inner_w * (phys_h as f32 / phys_w as f32)
            }
            _ => 0.0,
        };
        let natural_h = pad * 2.0 + header_h + media_gap + natural_mh;
        let natural_size = Vec2::new(effective_w, natural_h);
        let min_size = Vec2::new(effective_w.min(180.0), natural_h.min(64.0));

        let placed: PlacedPopup = place_adaptive_popup(
            self.anchor,
            natural_size,
            min_size,
            self.viewport,
            self.placement,
            TOOLTIP_VIEWPORT_MARGIN,
        );
        let outer = placed.rect;
        let inner_w = (outer.size.x - pad * 2.0).max(0.0);
        let header_rect = Rect::new(
            outer.origin.x + pad,
            outer.origin.y + pad,
            inner_w,
            header_h.min((outer.size.y - pad * 2.0).max(0.0)),
        );

        let (icon_rect, text_left) = if self.icon.is_some() {
            if has_media {
                let ir = Rect::new(
                    header_rect.origin.x,
                    header_rect.origin.y + ((20.0 - TAB_PREVIEW_HEADER_ICON_SIZE) * 0.5).max(0.0),
                    TAB_PREVIEW_HEADER_ICON_SIZE,
                    TAB_PREVIEW_HEADER_ICON_SIZE,
                );
                (
                    Some(ir),
                    header_rect.origin.x + TAB_PREVIEW_HEADER_ICON_SIZE + 8.0,
                )
            } else {
                let box_sz = TAB_PREVIEW_L3_ICON_BOX.min(header_rect.size.y);
                let ir = Rect::new(
                    header_rect.origin.x,
                    header_rect.origin.y + ((header_rect.size.y - box_sz) * 0.5).max(0.0),
                    box_sz,
                    box_sz,
                );
                (Some(ir), header_rect.origin.x + box_sz + 10.0)
            }
        } else {
            (None, header_rect.origin.x)
        };

        let badge_width = self
            .badge
            .as_ref()
            .map(|b| (b.chars().count() as f32 * 6.5 + 12.0).clamp(32.0, 76.0))
            .unwrap_or(0.0);
        let badge_rect = if badge_width > 0.0 && inner_w > badge_width + 64.0 {
            Some(Rect::new(
                header_rect.max().x - badge_width,
                header_rect.origin.y + 1.0,
                badge_width,
                18.0,
            ))
        } else {
            None
        };

        let title_right = badge_rect
            .map(|br| br.origin.x - 6.0)
            .unwrap_or(header_rect.max().x);
        let title_w = (title_right - text_left).max(0.0);
        let title_h = 20.0f32.min(header_rect.size.y);
        let title_rect = Rect::new(text_left, header_rect.origin.y, title_w, title_h);

        let subtitle_rect = if self.subtitle.is_some() && header_rect.size.y > title_h + 2.0 {
            let sub_y = header_rect.origin.y + title_h + 2.0;
            let sub_h = (header_rect.max().y - sub_y).max(0.0);
            let sub_w = (header_rect.max().x - text_left).max(0.0);
            Some(Rect::new(text_left, sub_y, sub_w, sub_h))
        } else {
            None
        };

        let media_rect = match ready_media {
            Some((_, [phys_w, phys_h], _)) if phys_w > 0 && phys_h > 0 => {
                let my = header_rect.max().y + media_gap;
                let avail_mh = (outer.max().y - pad - my).max(0.0);
                let aspect = phys_w as f32 / phys_h as f32;
                let slot_natural_mh = inner_w / aspect;
                let (fitted_w, fitted_h) = if avail_mh >= slot_natural_mh {
                    (inner_w, slot_natural_mh)
                } else {
                    let fw = (avail_mh * aspect).min(inner_w);
                    let fh = (fw / aspect).min(avail_mh);
                    (fw, fh)
                };
                if avail_mh >= TAB_PREVIEW_MIN_MEDIA_EXTENT
                    && fitted_w >= TAB_PREVIEW_MIN_MEDIA_EXTENT
                    && fitted_h >= TAB_PREVIEW_MIN_MEDIA_EXTENT
                {
                    let mx = outer.origin.x + pad + (inner_w - fitted_w) * 0.5;
                    Some(Rect::new(mx, my, fitted_w, fitted_h))
                } else {
                    None
                }
            }
            _ => None,
        };

        TabHoverPreviewCardLayout {
            outer_rect: outer,
            header_rect,
            icon_rect,
            badge_rect,
            title_rect,
            subtitle_rect,
            media_rect,
            chosen_placement: placed.chosen_placement,
            resolved_motion: self.resolved_motion(),
            effective_tier,
            host_mode: self.host_mode,
        }
    }
}

/// 声明式标签悬停预览卡片的完整几何与分级布局结果。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TabHoverPreviewCardLayout {
    /// 卡片外框矩形（已自适应翻转并钳制在视口安全区内）。
    pub outer_rect: Rect,
    /// 顶部标题与摘要区域矩形。
    pub header_rect: Rect,
    /// 可选图标区域矩形。
    pub icon_rect: Option<Rect>,
    /// 可选状态徽章区域矩形。
    pub badge_rect: Option<Rect>,
    /// 主标题文本区域矩形。
    pub title_rect: Rect,
    /// 可选副标题/摘要文本区域矩形。
    pub subtitle_rect: Option<Rect>,
    /// L1/L2 预览图像槽矩形；L3 元数据兜底态为 `None`。
    pub media_rect: Option<Rect>,
    /// 最终落定的停靠方向。
    pub chosen_placement: Placement,
    /// 结合 `reduced_motion` 解析后的浮层动效契约。
    pub resolved_motion: ResolvedOverlayMotion,
    /// 实际生效的三层呈现分级（L1 / L2 / L3）。
    pub effective_tier: TabPreviewTier,
    /// 宿主承载模式（预留 `FloatingHostOverflow` 扩展口）。
    pub host_mode: TabPreviewHostMode,
}

/// 发射声明式标签悬停预览卡片。
///
/// 关键不变量：
/// - 底板严格通过 [`SurfaceChrome::overlay`] 发射，自动响应四档 `SurfaceStyle` 并通过浮层材质卫生门禁；
/// - 浮层通道使用 [`OverlaySurface::hover_preview`]（`OverlayKind::HoverPreview`，落入 `LayerTier::GlobalIsland`
///   `60_000..=61_999`，严格高于窗口级覆盖层且低于 `Tooltip` `62_000+`，不抢焦点、不阻断滚轮、不消费 `Esc`），
///   并保留命中热区以支持指针移入预览卡保活（Interactive Bridge）；
/// - L1/L2 有效纹理通过 `PrimType::Image` 绑定 Bindless 外部槽并按需置位 `IMAGE_FLAG_LINEAR_SOURCE`；
/// - 纹理缺失、`Pending` 或失效时自动退化为 L3 结构化元数据卡，**绝不发射纯黑占位矩形**。
#[must_use]
pub fn emit_tab_hover_preview_card(
    node: u64,
    anchor_node: u64,
    desc: &TabHoverPreviewCardDesc,
    text_ctx: &mut TextCtx<'_>,
) -> (WidgetOutput, OverlayEntry, TabHoverPreviewCardLayout) {
    let layout = desc.layout();
    let rect = layout.outer_rect;

    // 严格通过 `SurfaceChrome::overlay` 渲染非阻断浮层底板（ADR-0126）。
    let chrome = SurfaceChrome::overlay(rect, 0)
        .with_node(node)
        .with_radius(desc.radius)
        .with_shadow(desc.elevation_shadow)
        .with_override_opt(desc.surface_override);

    let mut overlay = OverlaySurface::hover_preview(node, rect)
        .with_clip_to_bounds(false)
        .with_surface_chrome(chrome);

    // 1. 渲染头部图标（L3 兜底态附带柔和 `Token::CONTROL_FILL` 圆角图标底板以提升结构清晰度）。
    if let (Some(icon_source), Some(icon_rect)) = (&desc.icon, layout.icon_rect) {
        let is_l3 = layout.effective_tier == TabPreviewTier::L3MetadataFallback;
        if is_l3 {
            overlay.primitives.push(outlined(
                icon_rect,
                6.0,
                Token::CONTROL_FILL,
                Token::CONTROL_STROKE,
                1.0,
                0.0,
                1,
            ));
        }
        let optical = if is_l3 {
            TAB_PREVIEW_L3_ICON_SIZE
        } else {
            TAB_PREVIEW_HEADER_ICON_SIZE
        };
        let mut icon_opts = IconRenderOptions::new(Token::TEXT_PRIMARY);
        icon_opts.z = 2;
        icon_opts.reduced_motion = desc.reduced_motion;
        overlay.icons.push(IconDrawCommand::centered(
            icon_source.clone(),
            icon_rect,
            optical,
            icon_opts,
        ));
    }

    // 2. 渲染主标题（自动省略号防溢出）。
    if !desc.title.is_empty() && layout.title_rect.size.x > 1.0 {
        let title_quads = text_ctx.shape_line_ellipsized(
            &desc.title,
            layout.title_rect,
            TAB_PREVIEW_TITLE_FONT_SIZE,
            600,
            AlignX::Left,
            AlignY::Middle,
        );
        emit_glyphs(
            &title_quads,
            Token::TEXT_PRIMARY,
            2,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );
    }

    // 3. 渲染可选状态徽章。
    if let (Some(badge_text), Some(badge_rect)) = (&desc.badge, layout.badge_rect) {
        overlay.primitives.push(outlined(
            badge_rect,
            4.0,
            Token::CONTROL_FILL,
            Token::CONTROL_STROKE,
            1.0,
            0.0,
            1,
        ));
        let badge_inner = Rect::new(
            badge_rect.origin.x + 4.0,
            badge_rect.origin.y,
            (badge_rect.size.x - 8.0).max(0.0),
            badge_rect.size.y,
        );
        let badge_quads = text_ctx.shape_line_ellipsized(
            badge_text,
            badge_inner,
            TAB_PREVIEW_BADGE_FONT_SIZE,
            500,
            AlignX::Center,
            AlignY::Middle,
        );
        emit_glyphs(
            &badge_quads,
            Token::TEXT_SECONDARY,
            2,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );
    }

    // 4. 渲染副标题 / 状态摘要。
    if let (Some(sub_text), Some(sub_rect)) = (&desc.subtitle, layout.subtitle_rect) {
        if sub_rect.size.x > 1.0 && sub_rect.size.y > 1.0 {
            let sub_quads = text_ctx.shape_line_ellipsized(
                sub_text,
                sub_rect,
                TAB_PREVIEW_SUBTITLE_FONT_SIZE,
                400,
                AlignX::Left,
                AlignY::Middle,
            );
            emit_glyphs(
                &sub_quads,
                Token::TEXT_SECONDARY,
                2,
                &mut overlay.primitives,
                &mut overlay.payloads,
            );
        }
    }

    // 5. L1 / L2 有效纹理槽渲染（L3 兜底态完全跳过图像槽，绝不绘制黑块）。
    if let (Some((slot, _phys, linear_source)), Some(media_rect)) =
        (desc.media.ready_texture(), layout.media_rect)
    {
        let mut img_prim = instance(
            media_rect,
            [TAB_PREVIEW_MEDIA_RADIUS; 4],
            Token::NONE,
            Token::NONE,
            0.0,
            0.0,
            PrimType::Image,
            SubElement::Content,
            2,
        );
        img_prim.border_token_or_tex = slot;
        let payload_idx = overlay.payloads.len() as u32;
        img_prim.extra_payload_idx = payload_idx;
        let payload = GpuPayload::image_sampled(
            [0.0, 0.0],
            [1.0, 1.0],
            ImageChannelMask::Rgba,
            true,
            ExternalTextureFilter::Bilinear,
            false,
        )
        .with_image_linear_source(linear_source);
        overlay.payloads.push(payload);
        overlay.primitives.push(img_prim);
    }

    // 非阻断浮层命中热区：仅用于 Interactive Bridge 指针悬停保活，不抢焦点。
    overlay
        .hits
        .push(HitRegion::new(node, HitLayer::TopMost, 0, rect).with_cursor(CursorKind::Default));
    let a11y_label = if desc.title.is_empty() {
        "Tab preview".to_string()
    } else {
        format!("Tab preview: {}", desc.title)
    };
    overlay
        .a11y
        .push((node, A11yNode::new(Role::Group, a11y_label, rect)));

    let mut out = WidgetOutput::default();
    out.overlays.push(overlay);
    let entry = desc.overlay_entry(node, anchor_node);
    (out, entry, layout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_icons::FluentIcon;

    fn sample_targets() -> Vec<HoverPreviewTarget> {
        vec![
            HoverPreviewTarget::new(1, 10, 1001).with_owned_node(2001),
            HoverPreviewTarget::new(1, 11, 1002).with_owned_node(2002),
            HoverPreviewTarget::new(2, 20, 1003).with_owned_node(2003),
        ]
    }

    #[test]
    fn delay_400ms_and_same_group_300ms_zero_latency_switch() {
        let targets = sample_targets();
        let mut session = HoverPreviewSession::new();

        // 指针刚落入标签进入 Pending，随后悬停 200ms 仍处于 Pending。
        let _ = session.step(HoverPreviewStepInput::new(Some(1001), &targets, 0.0));
        let t1 = session.step(HoverPreviewStepInput::new(Some(1001), &targets, 200.0));
        assert!(!session.is_visible());
        assert!(!t1.visibility_changed);
        assert!(t1.needs_tick);

        // 再过 200ms（累计 400ms）进入 Visible。
        let t2 = session.step(HoverPreviewStepInput::new(Some(1001), &targets, 200.0));
        assert!(session.is_visible());
        assert!(t2.visibility_changed);
        assert_eq!(session.active_tab(), Some((1, 10)));

        // 同组直接滑向相邻标签：零延迟立即切换。
        let t3 = session.step(HoverPreviewStepInput::new(Some(1002), &targets, 16.0));
        assert!(session.is_visible());
        assert!(t3.active_tab_changed);
        assert_eq!(session.active_tab(), Some((1, 11)));

        // 离开标签超过桥接宽限期（180ms）后隐藏，但在 300ms 预热窗口内回到同组标签零延迟再显示。
        session.step(HoverPreviewStepInput::new(None, &targets, 200.0));
        assert!(!session.is_visible());
        assert!(session.is_group_warm(1));

        session.step(HoverPreviewStepInput::new(None, &targets, 250.0));
        assert!(session.is_group_warm(1));

        let t4 = session.step(HoverPreviewStepInput::new(Some(1001), &targets, 16.0));
        assert!(session.is_visible());
        assert!(t4.visibility_changed);
        assert_eq!(session.active_tab(), Some((1, 10)));
    }

    #[test]
    fn cross_group_isolation_requires_full_400ms_delay() {
        let targets = sample_targets();
        let mut session = HoverPreviewSession::new();

        // 先让组 1 显示。
        session.step(HoverPreviewStepInput::new(Some(1001), &targets, 0.0));
        session.step(HoverPreviewStepInput::new(Some(1001), &targets, 400.0));
        assert_eq!(session.active_tab(), Some((1, 10)));

        // 立即移入组 2：必须严守组隔离，隐藏组 1 并重新开始 400ms 延迟。
        let t_switch = session.step(HoverPreviewStepInput::new(Some(1003), &targets, 16.0));
        assert!(!session.is_visible());
        assert!(t_switch.visibility_changed);
        assert!(matches!(
            session.phase(),
            HoverPreviewPhase::Pending {
                group_id: 2,
                tab_id: 20,
                ..
            }
        ));

        session.step(HoverPreviewStepInput::new(Some(1003), &targets, 399.0));
        assert!(!session.is_visible());
        session.step(HoverPreviewStepInput::new(Some(1003), &targets, 1.0));
        assert_eq!(session.active_tab(), Some((2, 20)));
    }

    #[test]
    fn owned_child_node_like_close_button_does_not_flicker() {
        let targets = sample_targets();
        let mut session = HoverPreviewSession::new();

        // 在主节点停留 250ms 后移至关闭按钮子节点 2001，延迟累计不重置且不闪烁。
        session.step(HoverPreviewStepInput::new(Some(1001), &targets, 0.0));
        session.step(HoverPreviewStepInput::new(Some(1001), &targets, 250.0));
        session.step(HoverPreviewStepInput::new(Some(2001), &targets, 150.0));
        assert!(session.is_visible());
        assert_eq!(session.active_tab(), Some((1, 10)));

        // 显示态下在标签主体与关闭按钮之间往返移动，卡片始终稳定可见。
        let t = session.step(HoverPreviewStepInput::new(Some(2001), &targets, 50.0));
        assert!(session.is_visible());
        assert!(!t.visibility_changed);
        assert!(!t.active_tab_changed);
    }

    #[test]
    fn pointer_over_card_interactive_bridge_keeps_alive() {
        let targets = sample_targets();
        let mut session = HoverPreviewSession::new();

        session.step(HoverPreviewStepInput::new(Some(1001), &targets, 0.0));
        session.step(HoverPreviewStepInput::new(Some(1001), &targets, 400.0));
        assert!(session.is_visible());

        // 离开标签 100ms（仍在 180ms 宽限期内）保持可见。
        session.step(HoverPreviewStepInput::new(None, &targets, 100.0));
        assert!(session.is_visible());

        // 指针移入预览卡区域，停留 1000ms 依然稳定保活且停表。
        let t_bridge = session
            .step(HoverPreviewStepInput::new(None, &targets, 1000.0).with_pointer_over_card(true));
        assert!(session.is_visible());
        assert!(!t_bridge.needs_tick);

        // 离开预览卡超过宽限期后关闭。
        session.step(HoverPreviewStepInput::new(None, &targets, 200.0));
        assert!(!session.is_visible());
    }

    #[test]
    fn suppressed_and_vertical_strip_unsteady_immediately_hide_and_clear_warmup() {
        let targets = sample_targets();
        let mut session = HoverPreviewSession::new();

        session.step(HoverPreviewStepInput::new(Some(1001), &targets, 0.0));
        session.step(HoverPreviewStepInput::new(Some(1001), &targets, 400.0));
        assert!(session.is_visible());

        // 拖拽抑制生效立即隐藏且清空预热。
        session.step(
            HoverPreviewStepInput::new(Some(1001), &targets, 16.0).with_preview_suppressed(true),
        );
        assert!(!session.is_visible());
        assert!(!session.is_group_warm(1));

        // 垂直栏展开动画未稳态时禁止弹出。
        session.step(
            HoverPreviewStepInput::new(Some(1001), &targets, 500.0)
                .with_vertical_strip_expand_steady(false),
        );
        assert!(!session.is_visible());
    }

    #[test]
    fn card_l1_l2_l3_degradation_and_reduced_motion_contract() {
        let anchor = Rect::new(40.0, 20.0, 120.0, 32.0);
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);

        // 零尺寸或 slot=0 自动安全退化至 L3 元数据卡（绝不渲染黑块）。
        let degenerate = TabPreviewMedia::warm_snapshot(0, [256, 160], true, false);
        assert_eq!(degenerate, TabPreviewMedia::MetadataFallback);
        assert_eq!(
            degenerate.effective_tier(),
            TabPreviewTier::L3MetadataFallback
        );

        let desc_l3 = TabHoverPreviewCardDesc::new(anchor, viewport, "Workspace Overview")
            .with_subtitle("Inactive tab · metadata summary")
            .with_icon(IconSource::fluent(FluentIcon::Documents))
            .with_reduced_motion(true);
        let layout_l3 = desc_l3.layout();
        assert_eq!(layout_l3.effective_tier, TabPreviewTier::L3MetadataFallback);
        assert!(layout_l3.media_rect.is_none());
        assert_eq!(
            layout_l3.resolved_motion.effective_kind,
            OverlayMotionKind::None
        );
        assert_eq!(layout_l3.resolved_motion.enter_duration_ms, 0);
        assert_eq!(layout_l3.resolved_motion.exit_duration_ms, 0);
        assert!(!layout_l3.resolved_motion.allow_spatial_motion);

        // L1 热快照生效时分配图像槽。
        let desc_l1 = TabHoverPreviewCardDesc::new(anchor, viewport, "Live Canvas")
            .with_media(TabPreviewMedia::warm_snapshot(7, [480, 270], true, false))
            .with_host_mode(TabPreviewHostMode::FloatingHostOverflow);
        let layout_l1 = desc_l1.layout();
        assert_eq!(layout_l1.effective_tier, TabPreviewTier::L1WarmSnapshot);
        assert!(layout_l1.media_rect.is_some());
        assert_eq!(
            layout_l1.host_mode,
            TabPreviewHostMode::FloatingHostOverflow
        );
    }

    #[test]
    fn overlay_entry_and_emit_share_hover_preview_single_source_of_truth() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: false,
        };
        let anchor = Rect::new(48.0, 12.0, 150.0, 32.0);
        let viewport = Rect::new(0.0, 0.0, 800.0, 500.0);
        let desc = TabHoverPreviewCardDesc::new(anchor, viewport, "Preview Tab");

        let direct_entry = desc.overlay_entry(7701, 1001);
        let (out, emitted_entry, layout) = emit_tab_hover_preview_card(7701, 1001, &desc, &mut ctx);

        assert_eq!(direct_entry.kind, crate::overlay::OverlayKind::HoverPreview);
        assert_eq!(direct_entry, emitted_entry);
        assert_eq!(emitted_entry.bounds, layout.outer_rect);
        assert_eq!(emitted_entry.geometry_anchor, Some(1001));
        assert_eq!(emitted_entry.lifecycle_anchor, Some(1001));
        assert_eq!(emitted_entry.focus_scope, None);
        assert_eq!(out.overlays.len(), 1);
        assert_eq!(
            out.overlays[0].kind,
            crate::overlay::OverlayKind::HoverPreview
        );
        assert!(
            out.overlays[0].hits.iter().any(|h| h.node == 7701),
            "TabHoverPreviewCard must preserve HitRegion for Interactive Bridge"
        );
    }
    #[test]
    fn default_card_width_is_360_and_l1_l2_preserve_aspect_without_fixed_height_cap() {
        let anchor = Rect::new(40.0, 20.0, 140.0, 32.0);
        let viewport = Rect::new(0.0, 0.0, 1440.0, 960.0);
        let expected_inner_w = TAB_PREVIEW_CARD_WIDTH - TAB_PREVIEW_CARD_PADDING * 2.0;
        assert!((TAB_PREVIEW_CARD_WIDTH - 360.0).abs() < 1e-3);
        assert!((expected_inner_w - 336.0).abs() < 1e-3);

        // 覆盖横图（16:9）、方图（1:1）、竖图（2:3）与超宽带鱼屏（32:9）。
        let cases: &[(&str, TabPreviewMedia, [u32; 2])] = &[
            (
                "landscape_16_9",
                TabPreviewMedia::warm_snapshot(11, [768, 432], true, false),
                [768, 432],
            ),
            (
                "square_1_1",
                TabPreviewMedia::static_sdr(12, [600, 600], false),
                [600, 600],
            ),
            (
                "portrait_2_3",
                TabPreviewMedia::warm_snapshot(13, [512, 768], true, false),
                [512, 768],
            ),
            (
                "ultrawide_32_9",
                TabPreviewMedia::static_sdr(14, [768, 216], false),
                [768, 216],
            ),
        ];

        for &(label, media, [pw, ph]) in cases {
            let desc = TabHoverPreviewCardDesc::new(anchor, viewport, label).with_media(media);
            let layout = desc.layout();
            assert!(
                (layout.outer_rect.size.x - 360.0).abs() < 1e-3,
                "{label}: outer width should stay at default 360.0, got {}",
                layout.outer_rect.size.x
            );
            let mr = layout
                .media_rect
                .unwrap_or_else(|| panic!("{label}: expected Some(media_rect)"));
            let expected_aspect = pw as f32 / ph as f32;
            let actual_aspect = mr.size.x / mr.size.y;
            assert!(
                (actual_aspect - expected_aspect).abs() < 1e-3,
                "{label}: aspect mismatch expected={expected_aspect} actual={actual_aspect}"
            );
            assert!(
                (mr.size.x - expected_inner_w).abs() < 1e-3,
                "{label}: unconstrained slot should fill inner_w={expected_inner_w}, got {}",
                mr.size.x
            );
            assert!(
                layout.outer_rect.origin.x >= viewport.origin.x + TOOLTIP_VIEWPORT_MARGIN - 1e-3
                    && layout.outer_rect.origin.y
                        >= viewport.origin.y + TOOLTIP_VIEWPORT_MARGIN - 1e-3
                    && layout.outer_rect.max().x
                        <= viewport.max().x - TOOLTIP_VIEWPORT_MARGIN + 1e-3
                    && layout.outer_rect.max().y
                        <= viewport.max().y - TOOLTIP_VIEWPORT_MARGIN + 1e-3,
                "{label}: outer_rect {:?} escaped viewport safe area",
                layout.outer_rect
            );
        }

        // 竖图自然展开高度必须显著高于旧固定 126dp 上限。
        let portrait_layout = TabHoverPreviewCardDesc::new(anchor, viewport, "Portrait")
            .with_media(TabPreviewMedia::warm_snapshot(13, [512, 768], true, false))
            .layout();
        let portrait_mr = portrait_layout.media_rect.expect("portrait media_rect");
        assert!(
            portrait_mr.size.y > 500.0,
            "portrait media should expand naturally beyond old 126dp cap, got {}",
            portrait_mr.size.y
        );
    }

    #[test]
    fn short_viewport_and_tall_split_screen_contain_fit_and_center_horizontally() {
        let anchor = Rect::new(40.0, 12.0, 140.0, 32.0);
        let cases: &[(&str, Rect, [u32; 2])] = &[
            (
                "short_window_landscape",
                Rect::new(0.0, 0.0, 1280.0, 220.0),
                [768, 432],
            ),
            (
                "tall_split_screen_in_720p",
                Rect::new(0.0, 0.0, 1280.0, 560.0),
                [256, 768],
            ),
        ];

        for &(label, viewport, [pw, ph]) in cases {
            let desc = TabHoverPreviewCardDesc::new(anchor, viewport, label)
                .with_subtitle("Constrained viewport check")
                .with_media(TabPreviewMedia::warm_snapshot(21, [pw, ph], true, false));
            let layout = desc.layout();
            let outer = layout.outer_rect;
            assert!(
                (outer.size.x - TAB_PREVIEW_CARD_WIDTH).abs() < 1e-3,
                "{label}: card outer width must remain stable at 360.0, got {}",
                outer.size.x
            );
            assert!(
                outer.origin.y >= viewport.origin.y + TOOLTIP_VIEWPORT_MARGIN - 1e-3
                    && outer.max().y <= viewport.max().y - TOOLTIP_VIEWPORT_MARGIN + 1e-3,
                "{label}: card height must stay clamped within viewport safe margin: {outer:?}"
            );

            let mr = layout
                .media_rect
                .unwrap_or_else(|| panic!("{label}: expected contain-fitted media_rect"));
            let expected_aspect = pw as f32 / ph as f32;
            let actual_aspect = mr.size.x / mr.size.y;
            assert!(
                (actual_aspect - expected_aspect).abs() < 1e-3,
                "{label}: contain fit must preserve aspect ratio: expected={expected_aspect} actual={actual_aspect}"
            );
            assert!(
                mr.size.x < (outer.size.x - TAB_PREVIEW_CARD_PADDING * 2.0),
                "{label}: height-constrained contain fit should shrink width below inner_w"
            );
            let left_margin = mr.origin.x - (outer.origin.x + TAB_PREVIEW_CARD_PADDING);
            let right_margin = (outer.max().x - TAB_PREVIEW_CARD_PADDING) - mr.max().x;
            assert!(
                (left_margin - right_margin).abs() < 1e-2,
                "{label}: contain-fitted media must be horizontally centered (left={left_margin}, right={right_margin})"
            );
            assert!(
                mr.max().y <= outer.max().y - TAB_PREVIEW_CARD_PADDING + 1e-3,
                "{label}: media_rect must not overflow card bottom padding"
            );
        }
    }

    #[test]
    fn tiny_slot_and_zero_dimension_textures_safely_skip_media_rect() {
        // 1. 极矮视口导致 avail_mh < 16.0：安全跳过图像槽。
        let anchor = Rect::new(40.0, 8.0, 120.0, 24.0);
        let ultra_short_vp = Rect::new(0.0, 0.0, 1280.0, 96.0);
        let short_layout = TabHoverPreviewCardDesc::new(anchor, ultra_short_vp, "Ultra Short")
            .with_subtitle("Tiny media slot")
            .with_media(TabPreviewMedia::warm_snapshot(31, [768, 432], true, false))
            .layout();
        assert!(
            short_layout.media_rect.is_none(),
            "avail_mh < 16.0 must safely skip media_rect"
        );

        // 2. 极端细长竖条导致 fitted_w < 16.0：安全跳过图像槽。
        let narrow_strip_vp = Rect::new(0.0, 0.0, 1280.0, 260.0);
        let strip_layout = TabHoverPreviewCardDesc::new(anchor, narrow_strip_vp, "Extreme Strip")
            .with_media(TabPreviewMedia::warm_snapshot(32, [10, 768], true, false))
            .layout();
        assert!(
            strip_layout.media_rect.is_none(),
            "fitted_w < 16.0 must safely skip media_rect"
        );

        // 3. 直接构造零维异常纹理（绕过构造方法）：不除零且安全退化。
        let normal_vp = Rect::new(0.0, 0.0, 1280.0, 720.0);
        for zero_media in [
            TabPreviewMedia::WarmSnapshot {
                slot: 33,
                physical_size: [0, 432],
                linear_source: true,
                stale: false,
            },
            TabPreviewMedia::StaticSdrTexture {
                slot: 34,
                physical_size: [768, 0],
                linear_source: false,
            },
        ] {
            let layout = TabHoverPreviewCardDesc::new(anchor, normal_vp, "Zero Dim")
                .with_media(zero_media)
                .layout();
            assert_eq!(layout.effective_tier, TabPreviewTier::L3MetadataFallback);
            assert!(layout.media_rect.is_none());
        }
    }

    #[test]
    fn emit_tab_hover_preview_card_omits_media_stroke_and_keeps_radius_and_overlay_chrome() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: false,
        };
        let anchor = Rect::new(48.0, 12.0, 150.0, 32.0);
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);

        for (node, media) in [
            (
                8801,
                TabPreviewMedia::warm_snapshot(41, [768, 432], true, false),
            ),
            (8802, TabPreviewMedia::static_sdr(42, [512, 768], false)),
        ] {
            let desc = TabHoverPreviewCardDesc::new(anchor, viewport, "No Inner Stroke")
                .with_subtitle("Borderless preview media")
                .with_media(media);
            let (out, _entry, layout) = emit_tab_hover_preview_card(node, 1001, &desc, &mut ctx);
            let mr = layout.media_rect.expect("expected media_rect");
            let ov = out.overlays.first().expect("expected overlay");
            assert!(
                ov.surface_chrome.is_some(),
                "outer SurfaceChrome::overlay must remain intact"
            );

            let img_prim = ov
                .primitives
                .iter()
                .find(|p| p.prim_type() == PrimType::Image)
                .expect("expected PrimType::Image primitive");
            assert!(
                img_prim.corner_radii.iter().all(|&r| r > 0),
                "PrimType::Image must preserve non-zero 4.0dp inner corner radius"
            );
            assert!(
                !ov.primitives.iter().any(|p| {
                    p.prim_type() != PrimType::Image
                        && (p.local_pos[0] - mr.origin.x).abs() < 0.5
                        && (p.local_pos[1] - mr.origin.y).abs() < 0.5
                        && (p.size[0] - mr.size.x).abs() < 0.5
                        && (p.size[1] - mr.size.y).abs() < 0.5
                }),
                "media_rect must not carry an inner 1px stroke primitive"
            );
        }

        // L3 兜底态保持无图像槽且复用统一 360dp 宽度。
        let desc_l3 = TabHoverPreviewCardDesc::new(anchor, viewport, "Fallback Tab")
            .with_subtitle("Metadata fallback")
            .with_icon(IconSource::fluent(FluentIcon::Documents));
        let (out_l3, _entry_l3, layout_l3) =
            emit_tab_hover_preview_card(8803, 1001, &desc_l3, &mut ctx);
        assert!(layout_l3.media_rect.is_none());
        assert!((layout_l3.outer_rect.size.x - TAB_PREVIEW_CARD_WIDTH).abs() < 1e-3);
        assert!(
            !out_l3.overlays[0]
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::Image)
        );
    }

    #[test]
    fn narrow_tall_viewport_clamps_effective_width_without_bottom_dead_space() {
        let anchor = Rect::new(16.0, 12.0, 120.0, 32.0);
        let narrow_tall_vp = Rect::new(0.0, 0.0, 260.0, 800.0);
        let expected_w = narrow_tall_vp.size.x - TOOLTIP_VIEWPORT_MARGIN * 2.0;

        for (label, [pw, ph]) in [
            ("square_narrow", [600, 600]),
            ("landscape_narrow", [768, 432]),
        ] {
            let desc = TabHoverPreviewCardDesc::new(anchor, narrow_tall_vp, label)
                .with_subtitle("Narrow viewport")
                .with_media(TabPreviewMedia::warm_snapshot(51, [pw, ph], true, false));
            let layout = desc.layout();
            let outer = layout.outer_rect;
            assert!(
                (outer.size.x - expected_w).abs() < 1e-2,
                "{label}: outer width should match safe viewport width {expected_w}, got {}",
                outer.size.x
            );
            let mr = layout
                .media_rect
                .unwrap_or_else(|| panic!("{label}: expected media_rect"));
            let expected_aspect = pw as f32 / ph as f32;
            let actual_aspect = mr.size.x / mr.size.y;
            assert!(
                (actual_aspect - expected_aspect).abs() < 1e-3,
                "{label}: aspect ratio mismatch expected={expected_aspect} actual={actual_aspect}"
            );
            let bottom_slack = (outer.max().y - TAB_PREVIEW_CARD_PADDING) - mr.max().y;
            assert!(
                bottom_slack.abs() < 1e-2,
                "{label}: narrow-tall viewport should not leave excess bottom dead space (slack={bottom_slack})"
            );
        }

        // 极端细扁横条导致 fitted_h < 16.0 时安全跳过图像槽。
        let flat_strip =
            TabHoverPreviewCardDesc::new(anchor, Rect::new(0.0, 0.0, 1280.0, 720.0), "Flat Strip")
                .with_media(TabPreviewMedia::warm_snapshot(52, [768, 10], true, false))
                .layout();
        assert!(
            flat_strip.media_rect.is_none(),
            "fitted_h < 16.0 must safely skip media_rect"
        );
    }
}
