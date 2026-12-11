//! 焦点架构核心值类型与拓扑声明结构体。
//!
//! 本模块仅定义纯数据与值语义类型，不依赖任何控件、布局或渲染层，
//! 确保 `unbound-input` 始终位于依赖图最底层。

use std::fmt;

use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

/// 默认跨帧作用域焦点记忆表（LRU）容量上限。
pub const DEFAULT_LAST_FOCUSED_CAPACITY: usize = 256;

/// 强类型焦点节点标识。
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct FocusId(pub u64);

impl FocusId {
    /// 从原始 `u64` 构造 [`FocusId`]。
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// 返回底层 `u64` 原始值。
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// 返回底层 `u64` 原始值（别名）。
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

impl From<u64> for FocusId {
    fn from(raw: u64) -> Self {
        Self(raw)
    }
}

impl From<FocusId> for u64 {
    fn from(id: FocusId) -> Self {
        id.0
    }
}

impl fmt::Display for FocusId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// 强类型焦点作用域标识，包装 [`FocusId`]。
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct ScopeId(pub FocusId);

impl ScopeId {
    /// 窗口隐式根作用域标识。
    pub const ROOT: Self = Self(FocusId(0));

    /// 从 [`FocusId`] 构造 [`ScopeId`]。
    #[must_use]
    pub const fn new(id: FocusId) -> Self {
        Self(id)
    }

    /// 从原始 `u64` 构造 [`ScopeId`]。
    #[must_use]
    pub const fn from_raw(raw: u64) -> Self {
        Self(FocusId(raw))
    }

    /// 转换为底层 [`FocusId`]。
    #[must_use]
    pub const fn as_focus_id(self) -> FocusId {
        self.0
    }

    /// 返回底层 `u64` 原始值。
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0.0
    }
}

impl From<FocusId> for ScopeId {
    fn from(id: FocusId) -> Self {
        Self(id)
    }
}

impl From<ScopeId> for FocusId {
    fn from(id: ScopeId) -> Self {
        id.0
    }
}

impl From<u64> for ScopeId {
    fn from(raw: u64) -> Self {
        Self(FocusId(raw))
    }
}

impl From<ScopeId> for u64 {
    fn from(id: ScopeId) -> Self {
        id.0.0
    }
}

impl fmt::Display for ScopeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.0)
    }
}

/// `FocusScope` 的 `Tab` / `Shift+Tab` 遍历模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TabNavigationMode {
    /// 默认模式：遍历至域首尾边界后顺延出界到父作用域。
    #[default]
    Local,
    /// 域内闭环循环（适用于窗口根作用域与模态焦点陷阱）。
    Cycle,
    /// 整域折叠为单个 `Tab` 停点（通常与 `RovingPolicy` 组合使用）。
    Once,
}

/// 线性漫游（Roving）方向。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RovingOrientation {
    /// 左/右方向键在条目间移动。
    #[default]
    Horizontal,
    /// 上/下方向键在条目间移动。
    Vertical,
    /// 左/右与上/下方向键均按线性顺序移动。
    Both,
}

/// 作用域级方向键漫游（Roving）策略。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RovingPolicy {
    /// 一维线性漫游（选项卡、工具栏、单选组、菜单）。
    Linear {
        /// 响应的方向键轴向。
        orientation: RovingOrientation,
        /// 越过首尾边界时是否循环回绕。
        wrap: bool,
    },
    /// 二维网格漫游（日历、色板、图标网格）。
    Grid {
        /// 每行列数（最小按 1 处理）。
        columns: usize,
        /// 水平越界时是否循环回绕。
        wrap: bool,
    },
    /// 层级树漫游（`Up`/`Down`/`Home`/`End` 步进，`Left`/`Right` 返回 `None` 交由控件处理展开/折叠）。
    Tree {
        /// 垂直越过首尾边界时是否循环回绕。
        wrap: bool,
    },
}

impl RovingPolicy {
    /// 构造线性漫游策略。
    #[must_use]
    pub const fn linear(orientation: RovingOrientation, wrap: bool) -> Self {
        Self::Linear { orientation, wrap }
    }

    /// 构造网格漫游策略。
    #[must_use]
    pub const fn grid(columns: usize, wrap: bool) -> Self {
        Self::Grid { columns, wrap }
    }

    /// 构造树形漫游策略。
    #[must_use]
    pub const fn tree(wrap: bool) -> Self {
        Self::Tree { wrap }
    }
}

/// 漫游方向键输入。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RovingKey {
    /// 左方向键。
    Left,
    /// 右方向键。
    Right,
    /// 上方向键。
    Up,
    /// 下方向键。
    Down,
    /// 跳转首项。
    Home,
    /// 跳转末项。
    End,
}

/// 框架原生托管的 `Tab` 焦点导航键（已移除 `Escape => blur()` 误清焦）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FocusKey {
    /// `Tab`：移动到下一个可聚焦停点。
    Tab,
    /// `Shift+Tab`：移动到上一个可聚焦停点。
    ShiftTab,
}

/// 焦点节点的文本输入与 IME 激活模式。
///
/// 将“文本编辑保护（`Active` 即拦截单键快捷键）”与“平台 IME 启停（仅 `ime_allowed == true`）”解耦，
/// 满足密码框、快捷键录制器等需要文本保护但禁用 IME 的场景。
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum TextInputMode {
    /// 非文本编辑态（默认）。
    #[default]
    None,
    /// 处于文本编辑态。
    Active {
        /// 是否允许激活平台 IME 组合输入。
        ime_allowed: bool,
        /// 可选光标矩形 `[x, y, width, height]`，供平台 IME 候选窗定位。
        cursor_area: Option<[f32; 4]>,
    },
}

impl TextInputMode {
    /// 构造不带光标矩形的激活态。
    #[must_use]
    pub const fn active(ime_allowed: bool) -> Self {
        Self::Active {
            ime_allowed,
            cursor_area: None,
        }
    }

    /// 构造带光标矩形的激活态。
    #[must_use]
    pub const fn active_with_cursor_area(ime_allowed: bool, cursor_area: [f32; 4]) -> Self {
        Self::Active {
            ime_allowed,
            cursor_area: Some(cursor_area),
        }
    }

    /// 是否处于文本编辑保护态。
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Active { .. })
    }

    /// 是否允许激活平台 IME。
    #[must_use]
    pub const fn is_ime_allowed(self) -> bool {
        matches!(
            self,
            Self::Active {
                ime_allowed: true,
                ..
            }
        )
    }

    /// 返回可选的光标定位矩形 `[x, y, width, height]`。
    #[must_use]
    pub const fn cursor_area(self) -> Option<[f32; 4]> {
        match self {
            Self::None => None,
            Self::Active { cursor_area, .. } => cursor_area,
        }
    }
}

/// 焦点变更原因（5 态，已移除旧 `TextEntry`）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FocusCause {
    /// 键盘导航触发（`Tab` / `F6` / 漫游方向键等），显露焦点环。
    Keyboard,
    /// 指针点击触发，默认不显露焦点环。
    Pointer,
    /// 程序代码显式请求聚焦，默认不显露焦点环。
    Programmatic,
    /// 浮层关闭后从恢复栈还原焦点，按关闭前的视觉态决定是否显露焦点环。
    Restoration {
        /// 是否继承浮层打开前的 `visual_active` 状态。
        inherit_visible: bool,
    },
    /// 当前焦点失效后由 4 级确定性回退链自动迁移，继承迁移前的 `visual_active`。
    Fallback,
}

/// 焦点环视觉显示策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FocusVisualPolicy {
    /// 默认策略：键盘导航显示、指针点击隐藏、恢复与回退继承前态。
    #[default]
    Auto,
    /// 只要窗口活跃且节点聚焦即显示焦点环。
    Always,
    /// 始终隐藏焦点环。
    Never,
}

/// 查询单个节点时的逻辑焦点与焦点环视觉态快照。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FocusVisualState {
    /// 该节点当前是否拥有逻辑焦点。
    pub focused: bool,
    /// 本帧是否应对该节点绘制焦点环。
    pub show_focus_ring: bool,
}

/// 零堆分配（常规嵌套深度 <= 4）焦点变更事件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusChanged {
    /// 变更前的聚焦节点。
    pub from: Option<FocusId>,
    /// 变更后的聚焦节点。
    pub to: Option<FocusId>,
    /// 触发本次变更的原因。
    pub cause: FocusCause,
    /// 焦点离开的作用域链（由内向外）。
    pub left_scopes: SmallVec<[ScopeId; 4]>,
    /// 焦点进入的作用域链（由外向内）。
    pub entered_scopes: SmallVec<[ScopeId; 4]>,
}

/// 焦点陷阱级别。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FocusTrapLevel {
    /// 模态陷阱：严格截断 `Tab`、`F6`、4 级回退与外部指针/程序化聚焦。
    Modal,
    /// 轻关闭浮层（Menu / Popover）：记录浮层栈并在窗口失活时自动清理。
    LightDismiss,
}

/// 作用域焦点陷阱栈条目。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FocusTrapEntry {
    /// 受约束或登记的浮层作用域标识。
    pub scope: ScopeId,
    /// 陷阱级别。
    pub level: FocusTrapLevel,
}

/// 浮层关闭后的焦点恢复栈条目。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReturnFocusEntry {
    /// 对应的浮层作用域标识。
    pub overlay_scope: ScopeId,
    /// 浮层打开前聚焦的目标节点。
    pub target: Option<FocusId>,
    /// 当 `target` 失效时的起始回退作用域。
    pub fallback_scope: Option<ScopeId>,
    /// 浮层打开前的 `visual_active` 状态。
    pub prior_visual_active: bool,
}

/// `F6` / `Shift+F6` 地标区域导航的处理结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum F6Result {
    /// 成功切换至另一地标区域内的聚焦节点。
    Moved(FocusChanged),
    /// 已被焦点系统消费（例如模态内 Landmark <= 1 防逃逸，或目标已聚焦）。
    Consumed,
    /// 非模态且有效 Landmark <= 1，放行至 Step 5 快捷键引擎。
    PassThrough,
}

/// [`FocusManager`](super::FocusManager) 的构造配置。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FocusConfig {
    /// 焦点环视觉显示策略。
    pub visual_policy: FocusVisualPolicy,
    /// 有界 LRU `last_focused` 记忆表容量上限（最小为 1，默认 256）。
    pub last_focused_capacity: usize,
}

impl Default for FocusConfig {
    fn default() -> Self {
        Self {
            visual_policy: FocusVisualPolicy::Auto,
            last_focused_capacity: DEFAULT_LAST_FOCUSED_CAPACITY,
        }
    }
}

/// 声明式焦点作用域配置。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FocusScope {
    /// 作用域稳定标识。
    pub id: ScopeId,
    /// `Tab` / `Shift+Tab` 遍历模式。
    pub navigation: TabNavigationMode,
    /// 是否作为 `F6` / `Shift+F6` 的地标区域（Landmark）。
    pub is_landmark: bool,
    /// 作用域自身是否可直接获得焦点（适用于复合控件外层容器）。
    pub self_focusable: bool,
    /// 可选方向键漫游策略。
    pub roving: Option<RovingPolicy>,
    /// 是否启用；为 `false` 时整棵子树不可聚焦。
    pub enabled: bool,
}

impl FocusScope {
    /// 以默认配置创建作用域（`Local`、非地标、不可自聚焦、无漫游、已启用）。
    #[must_use]
    pub const fn new(id: ScopeId) -> Self {
        Self {
            id,
            navigation: TabNavigationMode::Local,
            is_landmark: false,
            self_focusable: false,
            roving: None,
            enabled: true,
        }
    }

    /// 设置 `Tab` 遍历模式。
    #[must_use]
    pub const fn with_navigation(mut self, navigation: TabNavigationMode) -> Self {
        self.navigation = navigation;
        self
    }

    /// 设置是否为 `F6` 地标区域。
    #[must_use]
    pub const fn with_landmark(mut self, is_landmark: bool) -> Self {
        self.is_landmark = is_landmark;
        self
    }

    /// 设置作用域自身是否可聚焦。
    #[must_use]
    pub const fn with_self_focusable(mut self, self_focusable: bool) -> Self {
        self.self_focusable = self_focusable;
        self
    }

    /// 设置方向键漫游策略。
    #[must_use]
    pub const fn with_roving(mut self, roving: RovingPolicy) -> Self {
        self.roving = Some(roving);
        self
    }

    /// 设置是否启用。
    #[must_use]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// 声明式焦点叶子节点配置。
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FocusNode {
    /// 节点稳定标识。
    pub id: FocusId,
    /// 作用域内局部稳定排序权重（默认 `0`，全 `0` 走免排序快路径）。
    pub tab_index: i32,
    /// 是否作为 `Tab` / `Shift+Tab` 停点（默认 `true`）。
    pub tab_stop: bool,
    /// 节点是否启用（默认 `true`）。
    pub enabled: bool,
    /// 节点禁用时是否仍允许接收焦点（例如只读可拷贝/可朗读状态，默认 `false`）。
    pub focusable_when_disabled: bool,
    /// 节点聚焦时的文本编辑与 IME 模式（默认 `TextInputMode::None`）。
    pub text_input: TextInputMode,
}

impl FocusNode {
    /// 以默认属性创建焦点节点。
    #[must_use]
    pub const fn new(id: FocusId) -> Self {
        Self {
            id,
            tab_index: 0,
            tab_stop: true,
            enabled: true,
            focusable_when_disabled: false,
            text_input: TextInputMode::None,
        }
    }

    /// 设置作用域内局部 `tab_index`。
    #[must_use]
    pub const fn with_tab_index(mut self, tab_index: i32) -> Self {
        self.tab_index = tab_index;
        self
    }

    /// 设置是否参与 `Tab` 停点遍历。
    #[must_use]
    pub const fn with_tab_stop(mut self, tab_stop: bool) -> Self {
        self.tab_stop = tab_stop;
        self
    }

    /// 设置节点启用状态。
    #[must_use]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// 设置禁用时是否仍允许聚焦。
    #[must_use]
    pub const fn with_focusable_when_disabled(mut self, focusable_when_disabled: bool) -> Self {
        self.focusable_when_disabled = focusable_when_disabled;
        self
    }

    /// 设置文本输入与 IME 模式。
    #[must_use]
    pub const fn with_text_input(mut self, text_input: TextInputMode) -> Self {
        self.text_input = text_input;
        self
    }
}
