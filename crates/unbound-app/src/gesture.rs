//! 有状态手势会话协议、语义锚点寻址、拖拽诊断快照与租约纯逻辑模型。
//!
//! 本模块保持零 GPU、零窗口依赖，供 `unbound-app` 运行时与 `unbound-agent` 协议层共享同一套强类型定义。

use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};

use crate::{AppKey, Modifiers};

/// 有状态手势会话的默认租约超时时长（30 秒）。
pub const DEFAULT_GESTURE_LEASE_TIMEOUT_MS: u64 = 30_000;

/// 边缘锚点向控件内部收拢的最大内缩距离（逻辑像素）。
const EDGE_ANCHOR_MAX_INSET_DP: f32 = 8.0;

/// 边缘锚点相对控件边长的默认内缩比例。
const EDGE_ANCHOR_INSET_RATIO: f32 = 0.1;

/// 标签条锚点距控件顶边的最大偏移距离（逻辑像素）。
const TAB_BAR_ANCHOR_MAX_Y_DP: f32 = 18.0;

/// 窗外相对坐标在双轴均为 0 时的兜底向右外移距离（逻辑像素）。
const OUTSIDE_ZERO_FALLBACK_DP: f32 = 32.0;

/// 语义节点上的相对区域锚点。
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum SemanticAnchor {
    /// 节点几何中心。
    #[default]
    Center,
    /// 节点左侧边缘热区。
    LeftEdge,
    /// 节点右侧边缘热区。
    RightEdge,
    /// 节点顶部边缘热区。
    TopEdge,
    /// 节点底部边缘热区。
    BottomEdge,
    /// 窗格顶部标签条区域。
    TabBar,
    /// 分隔条或留白槽中心线。
    Gutter,
}

impl SemanticAnchor {
    /// 返回稳定短名称，用于序列化日志与诊断输出。
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Center => "center",
            Self::LeftEdge => "left-edge",
            Self::RightEdge => "right-edge",
            Self::TopEdge => "top-edge",
            Self::BottomEdge => "bottom-edge",
            Self::TabBar => "tab-bar",
            Self::Gutter => "gutter",
        }
    }

    /// 解析字符串锚点名（兼容 `camelCase`、`kebab-case` 与 `snake_case`）。
    pub fn parse(raw: &str) -> Result<Self, String> {
        let normalized = raw.trim().to_ascii_lowercase().replace(['-', '_'], "");
        match normalized.as_str() {
            "" | "center" => Ok(Self::Center),
            "leftedge" | "left" => Ok(Self::LeftEdge),
            "rightedge" | "right" => Ok(Self::RightEdge),
            "topedge" | "top" => Ok(Self::TopEdge),
            "bottomedge" | "bottom" => Ok(Self::BottomEdge),
            "tabbar" => Ok(Self::TabBar),
            "gutter" => Ok(Self::Gutter),
            _ => Err(format!("unknown semantic anchor `{raw}`")),
        }
    }
}

/// 连续交互与分阶段手势的目标寻址模型。
///
/// 遵循 ADR-0052 寻址边界：优先使用语义节点与相对区域锚点，跨窗撕出时允许使用
/// 窗外相对落点，并保留显式原始窗口坐标仅作调试用途。
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SemanticAnchorTarget {
    /// 语义节点 + 相对区域锚点 + 可选逻辑像素偏移。
    Node {
        /// 目标语义节点 ID。
        node: u64,
        /// 节点上的相对锚点（默认 `Center`）。
        #[serde(default)]
        anchor: SemanticAnchor,
        /// 叠加在锚点上的逻辑像素偏移 `[dx, dy]`。
        #[serde(default)]
        offset_dp: [f32; 2],
        /// 可选目标窗口 ID；`None` 表示当前或主窗口。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<u64>,
    },
    /// 相对指定窗口外框的窗外落点，专用于标签撕出与跨窗拖拽。
    OutsideWindow {
        /// 参考窗口 ID。
        window: u64,
        /// 水平外移量（`< 0` 落于左外侧，`> 0` 落于右外侧，`0` 水平居中）。
        dx: f32,
        /// 垂直外移量（`< 0` 落于上外侧，`> 0` 落于下外侧，`0` 垂直居中）。
        dy: f32,
    },
    /// 显式调试用的原始窗口局部坐标（逻辑像素）。
    RawWindowPoint {
        /// 目标窗口 ID。
        window: u64,
        /// 窗口局部 X 坐标（逻辑像素）。
        x: f32,
        /// 窗口局部 Y 坐标（逻辑像素）。
        y: f32,
    },
}

impl SemanticAnchorTarget {
    /// 构造指向节点中心的语义锚点目标。
    #[must_use]
    pub const fn node(node: u64) -> Self {
        Self::Node {
            node,
            anchor: SemanticAnchor::Center,
            offset_dp: [0.0, 0.0],
            window: None,
        }
    }

    /// 构造指向节点指定区域锚点的目标。
    #[must_use]
    pub const fn node_anchor(node: u64, anchor: SemanticAnchor) -> Self {
        Self::Node {
            node,
            anchor,
            offset_dp: [0.0, 0.0],
            window: None,
        }
    }

    /// 构造带逻辑像素偏移的节点锚点目标。
    #[must_use]
    pub const fn node_with_offset(node: u64, anchor: SemanticAnchor, offset_dp: [f32; 2]) -> Self {
        Self::Node {
            node,
            anchor,
            offset_dp,
            window: None,
        }
    }

    /// 构造相对窗口外框的窗外落点目标。
    #[must_use]
    pub const fn outside_window(window: u64, dx: f32, dy: f32) -> Self {
        Self::OutsideWindow { window, dx, dy }
    }

    /// 构造显式调试用原始窗口局部坐标目标。
    #[must_use]
    pub const fn raw_window_point(window: u64, x: f32, y: f32) -> Self {
        Self::RawWindowPoint { window, x, y }
    }
}

/// 纯几何解析：将节点矩形、语义锚点与逻辑像素偏移解析为具体落点坐标。
///
/// 边缘锚点会按控件尺寸自适应向内收拢（最多 8dp，窄控件按边长 10% 缩放），
/// 确保落点始终位于节点有效命中矩形内部。
#[must_use]
pub fn resolve_anchor_point(rect: Rect, anchor: SemanticAnchor, offset: [f32; 2]) -> Vec2 {
    let min = rect.min();
    let max = rect.max();
    let center = rect.center();
    let width = rect.width().max(0.0);
    let height = rect.height().max(0.0);
    let inset_x = (width * EDGE_ANCHOR_INSET_RATIO).min(EDGE_ANCHOR_MAX_INSET_DP);
    let inset_y = (height * EDGE_ANCHOR_INSET_RATIO).min(EDGE_ANCHOR_MAX_INSET_DP);

    let base = match anchor {
        SemanticAnchor::Center | SemanticAnchor::Gutter => center,
        SemanticAnchor::LeftEdge => Vec2::new(min.x + inset_x, center.y),
        SemanticAnchor::RightEdge => Vec2::new(max.x - inset_x, center.y),
        SemanticAnchor::TopEdge => Vec2::new(center.x, min.y + inset_y),
        SemanticAnchor::BottomEdge => Vec2::new(center.x, max.y - inset_y),
        SemanticAnchor::TabBar => {
            let tab_y = min.y + (height * 0.25).min(TAB_BAR_ANCHOR_MAX_Y_DP);
            Vec2::new(center.x, tab_y)
        }
    };

    Vec2::new(base.x + offset[0], base.y + offset[1])
}

/// 纯几何解析：根据参考窗口矩形与外移量计算窗外落点坐标。
///
/// * `dx < 0.0` 时落于窗口左边界外 `|dx|`，`dx > 0.0` 时落于右边界外 `dx`，`dx == 0.0` 时水平居中；
/// * `dy < 0.0` 时落于窗口顶边界外 `|dy|`，`dy > 0.0` 时落于底边界外 `dy`，`dy == 0.0` 时垂直居中；
/// * 若 `dx == 0.0 && dy == 0.0`，则默认向右移出窗口 32dp，保证落点仍处于窗外。
#[must_use]
pub fn resolve_outside_window_point(window_rect: Rect, dx: f32, dy: f32) -> Vec2 {
    let min = window_rect.min();
    let max = window_rect.max();
    let center = window_rect.center();

    if dx == 0.0 && dy == 0.0 {
        return Vec2::new(max.x + OUTSIDE_ZERO_FALLBACK_DP, center.y);
    }

    let x = if dx < 0.0 {
        min.x + dx
    } else if dx > 0.0 {
        max.x + dx
    } else {
        center.x
    };

    let y = if dy < 0.0 {
        min.y + dy
    } else if dy > 0.0 {
        max.y + dy
    } else {
        center.y
    };

    Vec2::new(x, y)
}

/// 手势会话可序列化的鼠标按键类型。
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum GesturePointerButton {
    /// 鼠标左键。
    #[default]
    Left,
    /// 鼠标右键。
    Right,
    /// 鼠标中键。
    Middle,
}

impl GesturePointerButton {
    /// 转换为框架输入层 [`PointerButton`]。
    #[must_use]
    pub const fn to_pointer_button(self) -> PointerButton {
        match self {
            Self::Left => PointerButton::Left,
            Self::Right => PointerButton::Right,
            Self::Middle => PointerButton::Middle,
        }
    }
}

impl From<PointerButton> for GesturePointerButton {
    fn from(button: PointerButton) -> Self {
        match button {
            PointerButton::Right => Self::Right,
            PointerButton::Middle => Self::Middle,
            PointerButton::Left | PointerButton::Back | PointerButton::Forward => Self::Left,
        }
    }
}

/// 移动动作默认分段步数。
const fn default_move_steps() -> usize {
    4
}

/// 按键动作默认按下标志。
const fn default_key_pressed() -> bool {
    true
}

/// 分阶段有状态手势动作。
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum StagedGestureAction {
    /// 开启手势会话并在目标位置按下指针。
    Begin {
        /// 起始锚点目标。
        target: SemanticAnchorTarget,
        /// 鼠标按键（默认左键）。
        #[serde(default)]
        button: GesturePointerButton,
    },
    /// 在保持按住状态下分段移动指针至新目标。
    Move {
        /// 移动目标。
        target: SemanticAnchorTarget,
        /// 插值分段步数（默认 4 步，确保平滑跨过拖拽阈值）。
        #[serde(default = "default_move_steps")]
        steps: usize,
    },
    /// 在当前位置保持悬停并按确定性时钟推进 `ms` 毫秒。
    Hover {
        /// 悬停时长（毫秒）。
        ms: u64,
    },
    /// 切换手势期间的键盘修饰键状态。
    Modifier {
        /// 是否按下 Alt。
        #[serde(default)]
        alt: bool,
        /// 是否按下 Ctrl。
        #[serde(default)]
        ctrl: bool,
        /// 是否按下 Shift。
        #[serde(default)]
        shift: bool,
        /// 是否按下 Meta / Win / Command。
        #[serde(default)]
        meta: bool,
    },
    /// 在手势活跃期间发送按键事件。
    Key {
        /// 按键名称（如 `"Escape"`、`"Tab"`、`"Enter"` 或单字符）。
        key: String,
        /// `true` 表示按下，`false` 表示抬起（默认 `true`）。
        #[serde(default = "default_key_pressed")]
        pressed: bool,
    },
    /// 在当前指针位置派发滚轮增量（如切换嵌套工作台层级）。
    Wheel {
        /// 水平滚轮增量。
        #[serde(default)]
        dx: f32,
        /// 垂直滚轮增量。
        #[serde(default)]
        dy: f32,
    },
    /// 采样当前手势与拖拽诊断快照，绝不结束会话也不触发 `settle`。
    Status,
    /// 在当前位置释放指针并提交手势，结束会话。
    Commit,
    /// 取消当前手势并执行安全回滚，结束会话。
    Cancel,
}

impl StagedGestureAction {
    /// 返回动作短名称，用于日志与诊断输出。
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Begin { .. } => "begin",
            Self::Move { .. } => "move",
            Self::Hover { .. } => "hover",
            Self::Modifier { .. } => "modifier",
            Self::Key { .. } => "key",
            Self::Wheel { .. } => "wheel",
            Self::Status => "status",
            Self::Commit => "commit",
            Self::Cancel => "cancel",
        }
    }
}

/// 修饰键快照（纯值可序列化）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DragModifiersSnapshot {
    /// Alt 键状态。
    pub alt: bool,
    /// Ctrl 键状态。
    pub ctrl: bool,
    /// Shift 键状态。
    pub shift: bool,
    /// Meta / Win / Command 键状态。
    pub meta: bool,
}

impl DragModifiersSnapshot {
    /// 转换为运行时 [`Modifiers`]。
    #[must_use]
    pub const fn to_modifiers(self) -> Modifiers {
        Modifiers {
            shift: self.shift,
            ctrl: self.ctrl,
            alt: self.alt,
            meta: self.meta,
        }
    }
}

impl From<Modifiers> for DragModifiersSnapshot {
    fn from(m: Modifiers) -> Self {
        Self {
            alt: m.alt,
            ctrl: m.ctrl,
            shift: m.shift,
            meta: m.meta,
        }
    }
}

/// 停靠预测候选快照。
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DockCandidateSnapshot {
    /// 命中的目标窗口 ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_window: Option<u64>,
    /// 命中的目标节点或窗格 ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_node: Option<u64>,
    /// 停靠热区名称（如 `"left"`, `"right"`, `"center"`, `"tabBar"`）。
    pub zone: String,
    /// 预测预览矩形 `[left, top, right, bottom]`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_bounds: Option<[f32; 4]>,
}

/// 落点协商结果快照。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DropNegotiationSnapshot {
    /// 协商结论（如 `"accept"`, `"reject"`, `"ignore"`）。
    pub decision: String,
    /// 生效的拖放效果（如 `"move"`, `"copy"`, `"link"`, `"none"`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
    /// 拒绝或提示原因说明。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// 拖拽诊断快照中的单个窗口摘要。
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DragWindowSummary {
    /// 窗口唯一 ID。
    pub id: u64,
    /// 窗口标题。
    pub title: String,
    /// 窗口用途（如 `"main"`, `"secondary"`, `"tearOutPreview"`, `"dragProxy"`）。
    pub purpose: String,
    /// 窗口在屏幕/虚拟桌面中的矩形 `[left, top, right, bottom]`。
    pub bounds: [f32; 4],
    /// 窗口 Z 序（越大越靠前）。
    pub z_order: u32,
    /// 是否可见。
    pub visible: bool,
    /// 是否聚焦。
    pub focused: bool,
}

/// 拖拽与手势会话进行中的只读结构化诊断快照。
///
/// 供 L2/L3 断言与 `<app> ctl drag status` 消费，无需借助 OCR 或访问私有内部状态。
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DragDiagnosticsSnapshot {
    /// 当前活跃手势会话 ID；无活跃会话时为 `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// 当前激活的拖拽通道类型（如 `"pointer"`, `"tab"`, `"window"`, `"splitter"`, `"payload"`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_drag_kind: Option<String>,
    /// 当前指针在屏幕/虚拟桌面坐标系中的位置 `[x, y]`。
    pub pointer_screen: [f32; 2],
    /// 当前指针命中的窗口 ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_window: Option<u64>,
    /// 当前指针在命中窗口内的局部逻辑坐标 `[x, y]`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_local: Option<[f32; 2]>,
    /// 当前指针位置是否被外部第三方窗口遮挡。
    pub occluded_by_external: bool,
    /// 当前生效的键盘修饰键状态。
    pub modifiers: DragModifiersSnapshot,
    /// 嵌套工作台拖拽层级面包屑路径。
    #[serde(default)]
    pub nesting_breadcrumb: Vec<String>,
    /// 当前停靠预测候选。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dock_candidate: Option<DockCandidateSnapshot>,
    /// 当前落点协商结果。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop_negotiation: Option<DropNegotiationSnapshot>,
    /// 当前拖拽反馈胶囊（`DragFeedbackHud`）展示文案。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hud_text: Option<String>,
    /// 当前拖拽反馈胶囊位置 `[x, y]`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hud_position: Option<[f32; 2]>,
    /// 当前已知窗口及其 Z 序摘要列表。
    #[serde(default)]
    pub windows: Vec<DragWindowSummary>,
}

/// 手势会话被取消或自动回滚的原因。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GestureCancelReason {
    /// 调用方显式执行 `Cancel`。
    ExplicitCancel,
    /// 租约超时自动回滚（防止脚本异常断连锁死界面）。
    LeaseExpired,
    /// 新手势会话重入时安全回滚残留的孤儿会话。
    OrphanReentry,
    /// 真机检测到物理鼠标按下，立即抢占取消。
    HumanPointerPreempt,
    /// 真机检测到物理 `Esc` 按键，立即抢占取消。
    HumanEscapePreempt,
}

/// 手势租约超时判定结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum GestureLeaseVerdict {
    /// 租约仍然有效。
    Active {
        /// 距超时的剩余毫秒数。
        remaining_ms: u64,
    },
    /// 租约已过期，应立即触发安全回滚。
    Expired {
        /// 超出租约阈值的毫秒数。
        overdue_ms: u64,
    },
}

/// 有状态手势会话的租约状态与超时纯逻辑判定器。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GestureLeaseState {
    /// 绑定的唯一手势会话 ID。
    pub session_id: String,
    /// 会话建立时的时钟毫秒数。
    pub started_at_ms: u64,
    /// 最近一次合法动作续租时的时钟毫秒数。
    pub last_activity_ms: u64,
    /// 允许的最大空闲超时毫秒数（默认 30,000ms）。
    pub timeout_ms: u64,
}

impl GestureLeaseState {
    /// 创建指定超时阈值的租约状态。
    #[must_use]
    pub fn new(session_id: impl Into<String>, now_ms: u64, timeout_ms: u64) -> Self {
        Self {
            session_id: session_id.into(),
            started_at_ms: now_ms,
            last_activity_ms: now_ms,
            timeout_ms,
        }
    }

    /// 创建使用默认 30 秒超时阈值的租约状态。
    #[must_use]
    pub fn with_default_timeout(session_id: impl Into<String>, now_ms: u64) -> Self {
        Self::new(session_id, now_ms, DEFAULT_GESTURE_LEASE_TIMEOUT_MS)
    }

    /// 刷新最近活跃时间戳以续租（单调不回退）。
    pub fn renew(&mut self, now_ms: u64) {
        self.last_activity_ms = self.last_activity_ms.max(now_ms);
    }

    /// 在给定时间戳 `now_ms` 下执行纯逻辑超时判定。
    #[must_use]
    pub fn evaluate(&self, now_ms: u64) -> GestureLeaseVerdict {
        let elapsed = now_ms.saturating_sub(self.last_activity_ms);
        if elapsed >= self.timeout_ms {
            GestureLeaseVerdict::Expired {
                overdue_ms: elapsed - self.timeout_ms,
            }
        } else {
            GestureLeaseVerdict::Active {
                remaining_ms: self.timeout_ms - elapsed,
            }
        }
    }

    /// 判断租约在 `now_ms` 时刻是否已过期。
    #[must_use]
    pub fn is_expired(&self, now_ms: u64) -> bool {
        matches!(self.evaluate(now_ms), GestureLeaseVerdict::Expired { .. })
    }

    /// 返回租约在 `now_ms` 时刻的剩余有效毫秒数（过期返回 `0`）。
    #[must_use]
    pub fn remaining_ms(&self, now_ms: u64) -> u64 {
        match self.evaluate(now_ms) {
            GestureLeaseVerdict::Active { remaining_ms } => remaining_ms,
            GestureLeaseVerdict::Expired { .. } => 0,
        }
    }
}

/// 将字符串按键名解析为框架 [`AppKey`]。
pub fn parse_gesture_key(raw: &str) -> Result<AppKey, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("empty gesture key name".to_owned());
    }
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "esc" | "escape" => return Ok(AppKey::Escape),
        "tab" => return Ok(AppKey::Tab),
        "enter" | "return" => return Ok(AppKey::Enter),
        "space" => return Ok(AppKey::Space),
        "backspace" => return Ok(AppKey::Backspace),
        "delete" | "del" => return Ok(AppKey::Delete),
        "insert" | "ins" => return Ok(AppKey::Insert),
        "left" | "arrowleft" => return Ok(AppKey::Left),
        "right" | "arrowright" => return Ok(AppKey::Right),
        "up" | "arrowup" => return Ok(AppKey::Up),
        "down" | "arrowdown" => return Ok(AppKey::Down),
        "home" => return Ok(AppKey::Home),
        "end" => return Ok(AppKey::End),
        "pageup" | "pgup" => return Ok(AppKey::PageUp),
        "pagedown" | "pgdn" => return Ok(AppKey::PageDown),
        "contextmenu" => return Ok(AppKey::ContextMenu),
        "capslock" => return Ok(AppKey::CapsLock),
        "copy" => return Ok(AppKey::Copy),
        "cut" => return Ok(AppKey::Cut),
        "paste" => return Ok(AppKey::Paste),
        "undo" => return Ok(AppKey::Undo),
        "redo" => return Ok(AppKey::Redo),
        _ => {}
    }

    if let Some(num) = lower.strip_prefix('f').and_then(|s| s.parse::<u8>().ok()) {
        if (1..=24).contains(&num) {
            return Ok(AppKey::F(num));
        }
    }

    let mut chars = trimmed.chars();
    if let (Some(ch), None) = (chars.next(), chars.next()) {
        return Ok(AppKey::Character(ch));
    }

    Err(format!("unsupported gesture key `{raw}`"))
}
