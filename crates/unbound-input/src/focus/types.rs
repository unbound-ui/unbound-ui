//! 焦点架构核心值类型与拓扑声明结构体。
//!
//! 本模块仅定义纯数据与值语义类型，不依赖任何控件、布局或渲染层，
//! 确保 `unbound-input` 始终位于依赖图最底层。

use std::fmt;
use std::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, BitXor, BitXorAssign, Sub, SubAssign};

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

/// FNV-1a 64-bit 偏移基准值。
const FNV1A_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a 64-bit 素数乘子。
const FNV1A_PRIME: u64 = 0x0000_0100_0000_01b3;
/// 作用域派生域分离标签。
const DOMAIN_SCOPE_ID: u64 = 0x5343_4f50_455f_4944;
/// 焦点节点派生域分离标签。
const DOMAIN_FOCUS_ID: u64 = 0x464f_4355_535f_4944;
/// 容器条目派生域分离标签。
const DOMAIN_ITEM_ID: u64 = 0x4954_454d_5f49_4400;

/// 将 `u64` 按小端字节序混入 FNV-1a 状态。
const fn fnv1a_mix_u64(mut hash: u64, value: u64) -> u64 {
    let bytes = value.to_le_bytes();
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(FNV1A_PRIME);
        i += 1;
    }
    hash
}

/// SplitMix64 终混合函数，强化雪崩效应并避免结构化碰撞。
const fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// 带域分离与非零保证的确定性 64-bit 子键派生内核。
const fn derive_key_raw(domain: u64, parent: u64, salt: u64) -> u64 {
    let h = fnv1a_mix_u64(FNV1A_OFFSET_BASIS, domain);
    let h = fnv1a_mix_u64(h, parent);
    let h = fnv1a_mix_u64(h, salt);
    let mixed = splitmix64(h);
    if mixed == 0 { 1 } else { mixed }
}

/// 从父级 [`FocusId`] 与盐值确定性派生非零子 [`ScopeId`]（避免与 [`ScopeId::ROOT`] 冲突）。
#[must_use]
pub const fn derive_scope_id(parent: FocusId, salt: u64) -> ScopeId {
    ScopeId::from_raw(derive_key_raw(DOMAIN_SCOPE_ID, parent.raw(), salt))
}

/// 从父级 [`FocusId`] 与盐值确定性派生非零子 [`FocusId`]。
#[must_use]
pub const fn derive_focus_id(parent: FocusId, salt: u64) -> FocusId {
    FocusId::new(derive_key_raw(DOMAIN_FOCUS_ID, parent.raw(), salt))
}

/// 从容器 [`FocusId`] 与条目键确定性派生非零条目 [`FocusId`]。
#[must_use]
pub const fn derive_item_id(container: FocusId, item_key: u64) -> FocusId {
    FocusId::new(derive_key_raw(DOMAIN_ITEM_ID, container.raw(), item_key))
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

/// 焦点节点的标准键盘激活策略。
///
/// 供框架键盘分发层在 Step 3 控件与冒泡均未消费按键时执行统一激活：
/// - `Button`：`Enter` 非重复 `KeyDown` 立即激活；`Space` 按压态于同节点 `KeyUp` 合成 `Click`；
/// - `Toggle`：仅 `Space` 按压松手切换，放行 `Enter` 给弹窗或表单默认动作；
/// - `Link`：仅 `Enter` 非重复 `KeyDown` 激活，放行 `Space` 给滚动或浮层；
/// - `Custom` / `None`：框架永不合成 `Click`。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ActivationPolicy {
    /// 无框架自动激活行为（默认）。
    #[default]
    None,
    /// 按钮类激活（`Enter` KeyDown / `Space` 按压松手）。
    Button,
    /// 开关/复选类激活（仅 `Space` 按压松手，放行 `Enter`）。
    Toggle,
    /// 链接类激活（仅 `Enter` KeyDown，放行 `Space`）。
    Link,
    /// 由控件自行处理键盘激活，框架永不合成 `Click`。
    Custom,
}

/// 方向键漫游（Roving）移焦时的激活模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RovingActivation {
    /// 跟随焦点自动选中（如 `RadioButtons`）。
    FollowFocus,
    /// 仅移动焦点，需用户显式按 `Enter`/`Space` 激活（默认，如 `Tabs`、`NavigationView`、`Toolbar`）。
    #[default]
    ManualActivate,
}

/// 作用域级按键捕获让渡位标志（Step 3.5）。
///
/// 声明该作用域在 Step 3 聚焦节点未消费按键时，需在 Step 4 框架导航/激活与
/// Step 5 全局快捷键之前拦截并交由作用域宿主处理的按键类别。
#[repr(transparent)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KeyCapturePolicy(u8);

impl KeyCapturePolicy {
    /// 空标志集（默认，不拦截任何框架按键）。
    pub const EMPTY: Self = Self(0);
    /// 捕获 `Tab` / `Shift+Tab` 交由作用域宿主处理（如多行代码编辑器缩进）。
    pub const CAPTURE_TAB: Self = Self(1 << 0);
    /// 捕获方向键交由作用域宿主处理（抑制框架漫游或默认滚动）。
    pub const CAPTURE_ARROWS: Self = Self(1 << 1);
    /// 捕获 `Space` 键交由作用域宿主处理（抑制默认激活或滚动）。
    pub const CAPTURE_SPACE: Self = Self(1 << 2);
    /// 捕获可打印字符用于列表/树型控件的即时键入过滤（受 `TextInputMode::None` 与非 IME 门控）。
    pub const TYPE_TO_FILTER: Self = Self(1 << 3);
    /// 捕获 `Home` / `End` / `PageUp` / `PageDown` 翻页导航键交由作用域宿主处理（抑制 Step 4h 框架滚动容器默认翻页）。
    pub const CAPTURE_PAGE_KEYS: Self = Self(1 << 4);
    /// 全部有效捕获位标志并集。
    pub const ALL: Self = Self(
        Self::CAPTURE_TAB.0
            | Self::CAPTURE_ARROWS.0
            | Self::CAPTURE_SPACE.0
            | Self::TYPE_TO_FILTER.0
            | Self::CAPTURE_PAGE_KEYS.0,
    );

    /// 返回空标志集。
    #[must_use]
    pub const fn empty() -> Self {
        Self::EMPTY
    }

    /// 返回底层 `u8` 位掩码。
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// 从原始位掩码构造并截断未定义高位。
    #[must_use]
    pub const fn from_bits_truncate(bits: u8) -> Self {
        Self(bits & Self::ALL.0)
    }

    /// 判断是否未设置任何捕获标志。
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// 判断当前标志集是否完整包含 `other` 中的所有位。
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// 判断当前标志集与 `other` 是否存在任意公共位。
    #[must_use]
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    /// 返回当前标志集与 `other` 的并集。
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// 返回当前标志集与 `other` 的交集。
    #[must_use]
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// 返回从当前标志集中移除 `other` 后的差集。
    #[must_use]
    pub const fn difference(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// 原地合入 `other` 标志位。
    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    /// 原地移除 `other` 标志位。
    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }
}

impl BitOr for KeyCapturePolicy {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl BitOrAssign for KeyCapturePolicy {
    fn bitor_assign(&mut self, rhs: Self) {
        self.insert(rhs);
    }
}

impl BitAnd for KeyCapturePolicy {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self::Output {
        self.intersection(rhs)
    }
}

impl BitAndAssign for KeyCapturePolicy {
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

impl BitXor for KeyCapturePolicy {
    type Output = Self;

    fn bitxor(self, rhs: Self) -> Self::Output {
        Self(self.0 ^ rhs.0)
    }
}

impl BitXorAssign for KeyCapturePolicy {
    fn bitxor_assign(&mut self, rhs: Self) {
        self.0 ^= rhs.0;
    }
}

impl Sub for KeyCapturePolicy {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self::Output {
        self.difference(rhs)
    }
}

impl SubAssign for KeyCapturePolicy {
    fn sub_assign(&mut self, rhs: Self) {
        self.remove(rhs);
    }
}

/// 弹窗与浮层在聚焦冒泡未消费 `Enter` 时的默认动作策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DefaultActionPolicy {
    /// 回车触发主确认目标节点（适用于普通确认弹窗）。
    Confirm(u64),
    /// 回车触发安全取消目标节点（适用于 `Destructive` 高危确认弹窗）。
    CancelSafe(u64),
    /// 禁用默认回车动作（默认，适用于自定义复杂表单）。
    #[default]
    None,
}

impl DefaultActionPolicy {
    /// 返回默认动作关联的目标节点标识（若存在）。
    #[must_use]
    pub const fn target(self) -> Option<u64> {
        match self {
            Self::Confirm(id) | Self::CancelSafe(id) => Some(id),
            Self::None => None,
        }
    }
}

/// 浮层与模态对话框对 `Escape` 键的退栈策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EscapePolicy {
    /// 允许按 `Escape` 关闭当前浮层（默认）。
    #[default]
    Dismiss,
    /// 强模态：吞没 `Escape`，既不关闭自身也不穿透关闭下层浮层。
    StrongModal,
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
        /// 漫游移焦时的激活模式（默认 [`RovingActivation::ManualActivate`]）。
        activation: RovingActivation,
    },
    /// 二维网格漫游（日历、色板、图标网格）。
    Grid {
        /// 每行列数（最小按 1 处理）。
        columns: usize,
        /// 水平越界时是否循环回绕。
        wrap: bool,
        /// 漫游移焦时的激活模式（默认 [`RovingActivation::ManualActivate`]）。
        activation: RovingActivation,
    },
    /// 层级树漫游（`Up`/`Down`/`Home`/`End` 步进，`Left`/`Right` 返回 `None` 交由控件处理展开/折叠）。
    Tree {
        /// 垂直越过首尾边界时是否循环回绕。
        wrap: bool,
        /// 漫游移焦时的激活模式（默认 [`RovingActivation::ManualActivate`]）。
        activation: RovingActivation,
    },
}

impl RovingPolicy {
    /// 构造线性漫游策略（默认 [`RovingActivation::ManualActivate`]）。
    #[must_use]
    pub const fn linear(orientation: RovingOrientation, wrap: bool) -> Self {
        Self::Linear {
            orientation,
            wrap,
            activation: RovingActivation::ManualActivate,
        }
    }

    /// 构造网格漫游策略（默认 [`RovingActivation::ManualActivate`]）。
    #[must_use]
    pub const fn grid(columns: usize, wrap: bool) -> Self {
        Self::Grid {
            columns,
            wrap,
            activation: RovingActivation::ManualActivate,
        }
    }

    /// 构造树形漫游策略（默认 [`RovingActivation::ManualActivate`]）。
    #[must_use]
    pub const fn tree(wrap: bool) -> Self {
        Self::Tree {
            wrap,
            activation: RovingActivation::ManualActivate,
        }
    }

    /// 设置漫游移焦时的激活模式。
    #[must_use]
    pub const fn with_activation(self, activation: RovingActivation) -> Self {
        match self {
            Self::Linear {
                orientation, wrap, ..
            } => Self::Linear {
                orientation,
                wrap,
                activation,
            },
            Self::Grid { columns, wrap, .. } => Self::Grid {
                columns,
                wrap,
                activation,
            },
            Self::Tree { wrap, .. } => Self::Tree { wrap, activation },
        }
    }

    /// 返回当前漫游策略的激活模式。
    #[must_use]
    pub const fn activation(self) -> RovingActivation {
        match self {
            Self::Linear { activation, .. }
            | Self::Grid { activation, .. }
            | Self::Tree { activation, .. } => activation,
        }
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

/// 方向键 2D 空间导航（XYFocus）策略，默认关闭（opt-in）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DirectionalNavigationMode {
    /// 禁用几何方向键空间导航（默认，保持既有应用零行为回归）。
    #[default]
    Disabled,
    /// 启用基于焦点节点边界矩形的 2D 空间导航。
    Enabled {
        /// 是否允许跨子作用域切换焦点。
        cross_scope: bool,
        /// 是否允许将 `self_focusable` 作用域容器作为候选目标。
        include_self_focusable: bool,
    },
}

impl DirectionalNavigationMode {
    /// 构造默认启用模式（允许跨子作用域，默认不含 `self_focusable` 作用域容器）。
    #[must_use]
    pub const fn enabled() -> Self {
        Self::Enabled {
            cross_scope: true,
            include_self_focusable: false,
        }
    }

    /// 返回是否启用了 2D 空间导航。
    #[must_use]
    pub const fn is_enabled(self) -> bool {
        matches!(self, Self::Enabled { .. })
    }
}

/// XYFocus 几何空间导航方向（仅含四向方向键）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FocusDirection {
    /// 向上查找候选节点。
    Up,
    /// 向下查找候选节点。
    Down,
    /// 向左查找候选节点。
    Left,
    /// 向右查找候选节点。
    Right,
}

impl FocusDirection {
    /// 将 [`RovingKey`] 映射为四向空间导航方向（`Home` / `End` 返回 `None`）。
    #[must_use]
    pub const fn from_roving_key(key: RovingKey) -> Option<Self> {
        match key {
            RovingKey::Up => Some(Self::Up),
            RovingKey::Down => Some(Self::Down),
            RovingKey::Left => Some(Self::Left),
            RovingKey::Right => Some(Self::Right),
            RovingKey::Home | RovingKey::End => None,
        }
    }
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

/// 输入来源类型（键鼠 / 手柄 / 触控），供 UI 焦点环显示策略与提示图标切换使用。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InputSourceKind {
    /// 键盘输入（默认显示焦点环并展示键盘按键提示）。
    #[default]
    Keyboard,
    /// 鼠标或触控板指针输入（默认隐藏焦点环并展示键鼠提示）。
    Mouse,
    /// 游戏手柄输入（显示焦点环并切换手柄按键提示图标）。
    Gamepad,
    /// 触控屏直接点击输入（默认隐藏焦点环）。
    Touch,
}

impl InputSourceKind {
    /// 在 [`FocusVisualPolicy::Auto`] 策略下，该输入来源是否应显露焦点环。
    #[must_use]
    pub const fn shows_focus_ring(self) -> bool {
        matches!(self, Self::Keyboard | Self::Gamepad)
    }

    /// 是否为游戏手柄来源。
    #[must_use]
    pub const fn is_gamepad(self) -> bool {
        matches!(self, Self::Gamepad)
    }

    /// 是否为指针/触控类直接指向来源。
    #[must_use]
    pub const fn is_pointer(self) -> bool {
        matches!(self, Self::Mouse | Self::Touch)
    }

    /// 映射为对应的 [`FocusCause`]。
    #[must_use]
    pub const fn to_focus_cause(self) -> FocusCause {
        match self {
            Self::Keyboard => FocusCause::Keyboard,
            Self::Gamepad => FocusCause::Gamepad,
            Self::Mouse | Self::Touch => FocusCause::Pointer,
        }
    }
}

/// 焦点变更原因（6 态，含手柄纯语义导航）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FocusCause {
    /// 键盘导航触发（`Tab` / `F6` / 漫游方向键等），显露焦点环。
    Keyboard,
    /// 游戏手柄导航触发（十字键 / 左摇杆 / 肩键等），显露焦点环并标记手柄来源。
    Gamepad,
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

/// 为 `SmallVec<[ScopeId; 4]>` 提供零额外 crate feature 依赖的 `serde` 序列编解码适配。
mod smallvec_scope_ids {
    use serde::ser::SerializeSeq;
    use serde::{Deserialize, Deserializer, Serializer};
    use smallvec::SmallVec;

    use super::ScopeId;

    pub fn serialize<S>(scopes: &SmallVec<[ScopeId; 4]>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut seq = serializer.serialize_seq(Some(scopes.len()))?;
        for scope in scopes {
            seq.serialize_element(scope)?;
        }
        seq.end()
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<SmallVec<[ScopeId; 4]>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let items = Vec::<ScopeId>::deserialize(deserializer)?;
        Ok(SmallVec::from_vec(items))
    }
}

/// 零堆分配（常规嵌套深度 <= 4）焦点变更事件。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusChanged {
    /// 变更前的聚焦节点。
    pub from: Option<FocusId>,
    /// 变更后的聚焦节点。
    pub to: Option<FocusId>,
    /// 触发本次变更的原因。
    pub cause: FocusCause,
    /// 焦点离开的作用域链（由内向外）。
    #[serde(with = "smallvec_scope_ids")]
    pub left_scopes: SmallVec<[ScopeId; 4]>,
    /// 焦点进入的作用域链（由外向内）。
    #[serde(with = "smallvec_scope_ids")]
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

/// 作用域级焦点陷阱声明（用于 Modal / Popup 嵌套压栈与初始焦点捕获）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FocusTrap {
    /// 受约束的浮层或模态容器作用域标识。
    pub scope: ScopeId,
    /// 陷阱级别（模态截断或轻关闭）。
    pub level: FocusTrapLevel,
    /// 压栈时优先聚焦的初始目标节点（为空或失效时按作用域记忆或首个可聚焦节点回退）。
    pub initial_focus: Option<FocusId>,
}

impl FocusTrap {
    /// 构造模态作用域焦点陷阱。
    #[must_use]
    pub const fn modal(scope: ScopeId) -> Self {
        Self {
            scope,
            level: FocusTrapLevel::Modal,
            initial_focus: None,
        }
    }

    /// 构造轻关闭浮层（Menu / Popup）作用域焦点陷阱。
    #[must_use]
    pub const fn light_dismiss(scope: ScopeId) -> Self {
        Self {
            scope,
            level: FocusTrapLevel::LightDismiss,
            initial_focus: None,
        }
    }

    /// 指定压栈时优先捕获的初始焦点节点。
    #[must_use]
    pub const fn with_initial_focus(mut self, target: FocusId) -> Self {
        self.initial_focus = Some(target);
        self
    }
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

/// 焦点记忆恢复路径与落点分类。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReturnFocusOutcome {
    /// 精确恢复至压栈前聚焦的原目标节点。
    Exact(FocusId),
    /// 原目标节点已销毁，按确定性回退链恢复至最近有效祖先作用域内的可用焦点。
    NearestAncestor {
        /// 命中的最近有效祖先作用域。
        scope: ScopeId,
        /// 恢复聚焦的目标节点。
        target: FocusId,
    },
    /// 原目标与捕获祖先链均失效，回退至当前有效根（外层模态或根作用域）的默认焦点。
    DefaultFallback(FocusId),
    /// 跳过焦点恢复（例如轻关闭点击了外部其他可聚焦控件）。
    Skipped,
    /// 当前有效范围内无任何可用焦点，已合法清焦。
    Cleared,
}

/// 退栈焦点记忆恢复执行报告（携带恢复路径分类与可选 [`FocusChanged`] 事件）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReturnFocus {
    /// 已退栈的浮层作用域标识。
    pub overlay_scope: ScopeId,
    /// 恢复路径与落点分类。
    pub outcome: ReturnFocusOutcome,
    /// 若逻辑焦点发生变化，携带完整 [`FocusChanged`] 事件。
    pub changed: Option<FocusChanged>,
}

/// `F6` / `Shift+F6` 地标区域导航的处理结果。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
    /// 地标在 `F6` / `Shift+F6` 环切中的显式稳定排序权重（默认 `0` 保持声明顺序）。
    #[serde(default)]
    pub landmark_order: i32,
    /// 作用域自身是否可直接获得焦点（适用于复合控件外层容器）。
    pub self_focusable: bool,
    /// 可选方向键漫游策略。
    pub roving: Option<RovingPolicy>,
    /// 可选方向键 2D 空间导航（XYFocus）策略（默认禁用 opt-in）。
    #[serde(default)]
    pub directional_navigation: DirectionalNavigationMode,
    /// Step 3.5 作用域按键捕获让渡策略（默认空集）。
    pub key_capture: KeyCapturePolicy,
    /// 是否作为局部输入直通域（在桌面宿主窗口内对命中/聚焦该子树的事件局部套用裸表面放行规则）。
    #[serde(default)]
    pub input_passthrough: bool,
    /// 可选作用域级快捷键语义上下文（例如 `"TabView"`、`"ReorderableItem"`），
    /// 聚焦在其子树内时自动沿祖先链拼入活跃快捷键上下文栈（ADR-0119）。
    #[serde(default, skip_deserializing)]
    pub shortcut_context: Option<&'static str>,
    /// 是否启用；为 `false` 时整棵子树不可聚焦。
    pub enabled: bool,
}

impl FocusScope {
    /// 以默认配置创建作用域（`Local`、非地标、排序权重 `0`、不可自聚焦、无漫游、禁用 XYFocus、无按键捕获、非直通、已启用）。
    #[must_use]
    pub const fn new(id: ScopeId) -> Self {
        Self {
            id,
            navigation: TabNavigationMode::Local,
            is_landmark: false,
            landmark_order: 0,
            self_focusable: false,
            roving: None,
            directional_navigation: DirectionalNavigationMode::Disabled,
            key_capture: KeyCapturePolicy::EMPTY,
            shortcut_context: None,
            input_passthrough: false,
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

    /// 设置地标在 `F6` / `Shift+F6` 环切中的显式排序权重（升序稳定排序，`0` 保持原声明顺序）。
    #[must_use]
    pub const fn with_landmark_order(mut self, order: i32) -> Self {
        self.landmark_order = order;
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

    /// 设置方向键 2D 空间导航（XYFocus）策略。
    #[must_use]
    pub const fn with_directional_navigation(mut self, mode: DirectionalNavigationMode) -> Self {
        self.directional_navigation = mode;
        self
    }

    /// 设置 Step 3.5 作用域按键捕获让渡策略。
    #[must_use]
    pub const fn with_key_capture(mut self, key_capture: KeyCapturePolicy) -> Self {
        self.key_capture = key_capture;
        self
    }

    /// 设置作用域级快捷键语义上下文（ADR-0119）。
    #[must_use]
    pub const fn with_shortcut_context(mut self, shortcut_context: &'static str) -> Self {
        self.shortcut_context = Some(shortcut_context);
        self
    }

    /// 设置是否为局部输入直通焦点域。
    #[must_use]
    pub const fn with_input_passthrough(mut self, input_passthrough: bool) -> Self {
        self.input_passthrough = input_passthrough;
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
    /// 节点的标准键盘激活策略（默认 [`ActivationPolicy::None`]）。
    pub activation: ActivationPolicy,
    /// 是否作为局部输入直通节点（在桌面宿主窗口内聚焦或命中该节点时局部套用裸表面放行规则）。
    #[serde(default)]
    pub input_passthrough: bool,
    /// 可选组件级快捷键语义上下文（例如 `"TextInput"`、`"TreeView"`、`"MediaTransport"`），
    /// 聚焦时自动作为最内层帧拼入活跃快捷键上下文栈（ADR-0119）。
    #[serde(default, skip_deserializing)]
    pub shortcut_context: Option<&'static str>,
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
            activation: ActivationPolicy::None,
            shortcut_context: None,
            input_passthrough: false,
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

    /// 设置节点的标准键盘激活策略。
    #[must_use]
    pub const fn with_activation(mut self, activation: ActivationPolicy) -> Self {
        self.activation = activation;
        self
    }

    /// 设置组件级快捷键语义上下文（ADR-0119）。
    #[must_use]
    pub const fn with_shortcut_context(mut self, shortcut_context: &'static str) -> Self {
        self.shortcut_context = Some(shortcut_context);
        self
    }

    /// 设置是否为局部输入直通节点。
    #[must_use]
    pub const fn with_input_passthrough(mut self, input_passthrough: bool) -> Self {
        self.input_passthrough = input_passthrough;
        self
    }
}
