//! 角落通知堆栈（Fluent 2 亚克力浮卡、变高堆叠与队列动效内核）。
//!
//! Toast 与警告横幅相反：它是瞬态的、悬浮于顶层视口角落且必须自动消失。
//! 因此堆栈持有两个无状态横幅不需要的时钟：
//!
//! * 每个条目的**倒计时**——当指针停留在堆栈任意位置或存在活跃文本选区时暂停（阅读与划词绝不应变成与计时器赛跑）；
//! * 每个条目的**弹簧**——用于入场滑入、退场淡出轻滑出以及变高队列重排动画。
//!
//! 控件保持纯函数特性：[`ToastStack::tick`] 推进时钟并在退场弹簧收敛后回报已移除 ID，
//! [`emit_toast`] 仅依据条目当前状态直接向 [`WidgetOutput::overlays`] 发射顶层 [`OverlaySurface::toast`] 浮卡。

use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{CursorKind, HitRegion, PORTAL_LAYER};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::alert::Severity;
use crate::copy_button::{
    NOTICE_COPY_BUTTON_SIZE, emit_compact_copy_button, format_copyable_notice_text,
};
use crate::icon_renderer::IconDrawCommand;
use crate::primitive::surface;
use crate::shell::{WidgetIcon, push_widget_icon_command_with_opacity};
use crate::{ControlState, OverlaySurface, PointerPhase, SurfaceChrome, WidgetOutput};

use accesskit::{Live, Role};

/// Toast 在屏幕上停留的默认时长（毫秒）。
pub const TOAST_DURATION_MS: f32 = 4000.0;
/// 新 Toast 向上滑入的起始偏移量（逻辑像素）。
pub const TOAST_SLIDE_IN: f32 = 16.0;
/// Toast 退场时的轻滑出目标偏移量（逻辑像素）。
pub const TOAST_SLIDE_OUT: f32 = 12.0;
/// 关闭按钮正方形尺寸（逻辑像素）。
pub const TOAST_CLOSE_SIZE: f32 = 24.0;
/// 关闭按钮内部矢量图标尺寸（逻辑像素）。
pub const TOAST_CLOSE_ICON_SIZE: f32 = 12.0;
/// 操作按钮尺寸（高 32 对齐 WinUI 标准 `Button` 高度）。
pub const TOAST_ACTION_SIZE: (f32, f32) = (76.0, 32.0);
/// Toast 外圆角半径（对齐 Fluent 2 `OverlayCornerRadius = 8`）。
pub const TOAST_RADIUS: f32 = 8.0;
/// Toast 内部子按钮圆角半径（对齐 WinUI `ControlCornerRadius = 4`）。
pub const TOAST_CONTROL_RADIUS: f32 = 4.0;
/// Toast 左侧语义/自定义图标光学尺寸（对齐 WinUI `InfoBarIconFontSize = 16`）。
pub const TOAST_ICON_SIZE: f32 = 16.0;
/// 单行紧凑态标准高度（逻辑像素，落在 `44–48px` 区间）。
pub const TOAST_COMPACT_HEIGHT: f32 = 48.0;
/// 双行/多行标准态最小高度（逻辑像素）。
pub const TOAST_MIN_MULTI_HEIGHT: f32 = 68.0;
/// 队列默认最大可见活跃条目数。
pub const TOAST_DEFAULT_MAX_VISIBLE: usize = 5;

const TOAST_SHADOW: f32 = 18.0;
const TOAST_PAD_X: f32 = 16.0;
const TOAST_PAD_Y: f32 = 12.0;
const TOAST_ICON_GAP: f32 = 10.0;
const TOAST_TITLE_SIZE: f32 = 13.5;
const TOAST_BODY_SIZE: f32 = 12.0;
const TOAST_TITLE_LINE_HEIGHT: f32 = 18.0;
const TOAST_BODY_LINE_HEIGHT: f32 = 16.0;
const TOAST_TITLE_BODY_GAP: f32 = 2.0;

/// Toast 卡片与内部子按钮的独立交互态集合。
///
/// 避免将卡片本体的悬停态串扰至关闭、复制或操作按钮。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToastControlStates {
    /// Toast 卡片整体交互态（决定禁用透明度与全局可用性）。
    pub card: ControlState,
    /// 右侧关闭按钮独立交互态。
    pub close: ControlState,
    /// 右侧紧凑复制按钮独立交互态。
    pub copy: ControlState,
    /// 尾部操作按钮独立交互态。
    pub action: ControlState,
}

impl ToastControlStates {
    /// 仅设置卡片本体交互态，各子按钮保持空闲态（仅继承禁用位，不继承悬停/按下态）。
    #[must_use]
    pub const fn card_only(card: ControlState) -> Self {
        let child = ControlState {
            phase: PointerPhase::Idle,
            focused: false,
            focus_visible: false,
            disabled: card.disabled,
            selected: false,
        };
        Self {
            card,
            close: child,
            copy: child,
            action: child,
        }
    }

    /// 设置关闭按钮独立交互态。
    #[must_use]
    pub const fn with_close(mut self, close: ControlState) -> Self {
        self.close = close;
        self
    }

    /// 设置内置复制按钮独立交互态。
    #[must_use]
    pub const fn with_copy(mut self, copy: ControlState) -> Self {
        self.copy = copy;
        self
    }

    /// 设置操作按钮独立交互态。
    #[must_use]
    pub const fn with_action(mut self, action: ControlState) -> Self {
        self.action = action;
        self
    }
}

impl From<ControlState> for ToastControlStates {
    fn from(card: ControlState) -> Self {
        Self::card_only(card)
    }
}

/// Toast 条目生命周期阶段。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToastLifecycle {
    /// 正在展示并正常推进倒计时。
    #[default]
    Active,
    /// 正在执行退场淡出与轻滑出动画；弹簧收敛后才移出队列并回报 `expired`。
    Dismissing,
}

/// Toast 堆栈在视口中的角落锚点。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToastAnchor {
    /// 左上角，自顶向下堆叠。
    TopStart,
    /// 右上角，自顶向下堆叠。
    TopEnd,
    /// 左下角，自底向上堆叠。
    BottomStart,
    /// 右下角，自底向上堆叠（默认）。
    #[default]
    BottomEnd,
}

/// 临界阻尼标量弹簧。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ToastSpring {
    /// 当前值。
    pub value: f32,
    /// 当前速度。
    pub velocity: f32,
    /// 弹簧趋向的静止目标值。
    pub target: f32,
}

impl ToastSpring {
    /// 创建在 `value` 处静止的弹簧。
    #[must_use]
    pub fn new(value: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
        }
    }

    /// 推进弹簧步进；返回数值是否发生了移动。
    pub fn step(&mut self, dt: f32) -> bool {
        if dt <= 0.0 {
            return false;
        }
        let dt = dt.min(0.05);
        let before = self.value;
        let force = (self.target - self.value) * 260.0;
        self.velocity = (self.velocity + force * dt) * (-26.0 * dt).exp();
        self.value += self.velocity * dt;
        if (self.target - self.value).abs() < 0.001 && self.velocity.abs() < 0.01 {
            self.value = self.target;
            self.velocity = 0.0;
        }
        (self.value - before).abs() > f32::EPSILON
    }

    /// 弹簧是否已静止在目标值上。
    #[must_use]
    pub fn settled(&self) -> bool {
        (self.target - self.value).abs() < 0.001 && self.velocity.abs() < 0.01
    }
}

/// 堆栈中的单条通知。
#[derive(Clone, Debug, PartialEq)]
pub struct ToastEntry {
    /// 稳定标识。
    pub id: u64,
    /// 标题。
    pub title: String,
    /// 正文文本（为空时按单行紧凑态渲染）。
    pub message: String,
    /// 严重级别分类。
    pub severity: Severity,
    /// 可选自定义统一图标；非 [`WidgetIcon::None`] 时替换默认严重级别语义图标。
    pub icon: WidgetIcon,
    /// 总生命周期；`0.0` 表示常驻不自动消失。
    pub duration_ms: f32,
    /// 剩余生命周期。
    pub remaining_ms: f32,
    /// 可选的操作按钮标签。
    pub action_label: Option<String>,
    /// 是否显示内置一键复制按钮（默认关闭，需显式开启）。
    pub copyable: bool,
    /// 内置复制按钮是否处于已复制勾选反馈态。
    pub copied: bool,
    /// 当前生命周期阶段（活跃或正在退场）。
    pub lifecycle: ToastLifecycle,
    /// 可选显式去重键；相同键的新通知合并计数并刷新倒计时。
    pub dedup_key: Option<String>,
    /// 去重合并后的累计出现次数（默认为 `1`）。
    pub duplicate_count: u32,
    /// 入场/退场垂直滑移偏移量弹簧。
    pub y_spring: ToastSpring,
    /// 淡入淡出不透明度弹簧。
    pub opacity_spring: ToastSpring,
    /// 队列变高重排时的相对垂直偏移弹簧（自动收敛至 `0.0`）。
    pub layout_y_spring: ToastSpring,
    /// 上一次同步的目标槽位 `y` 坐标，用于计算变高重排增量。
    pub last_slot_y: Option<f32>,
}

impl ToastEntry {
    /// 创建从下方淡入的 Toast（默认 `copyable = false`）。
    #[must_use]
    pub fn new(id: u64, title: impl Into<String>, severity: Severity) -> Self {
        Self {
            id,
            title: title.into(),
            message: String::new(),
            severity,
            icon: WidgetIcon::None,
            duration_ms: TOAST_DURATION_MS,
            remaining_ms: TOAST_DURATION_MS,
            action_label: None,
            copyable: false,
            copied: false,
            lifecycle: ToastLifecycle::Active,
            dedup_key: None,
            duplicate_count: 1,
            y_spring: ToastSpring {
                value: TOAST_SLIDE_IN,
                velocity: 0.0,
                target: 0.0,
            },
            opacity_spring: ToastSpring {
                value: 0.0,
                velocity: 0.0,
                target: 1.0,
            },
            layout_y_spring: ToastSpring::new(0.0),
            last_slot_y: None,
        }
    }

    /// 附加自定义统一图标（非 [`WidgetIcon::None`] 时替代默认严重级别语义图标）。
    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<WidgetIcon>) -> Self {
        self.icon = icon.into();
        self
    }

    /// 附加正文文本。
    #[must_use]
    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = message.into();
        self
    }

    /// 附加操作按钮。
    #[must_use]
    pub fn with_action(mut self, label: impl Into<String>) -> Self {
        self.action_label = Some(label.into());
        self
    }

    /// 设置显式生命周期（毫秒）。
    #[must_use]
    pub fn with_duration(mut self, duration_ms: f32) -> Self {
        self.duration_ms = duration_ms.max(0.0);
        self.remaining_ms = self.duration_ms;
        self
    }

    /// 创建永不自动过期的常驻 Toast。
    #[must_use]
    pub fn persistent(mut self) -> Self {
        self.duration_ms = 0.0;
        self.remaining_ms = 0.0;
        self
    }

    /// 设置显式去重键；同键活跃通知将合并计数并重置倒计时。
    #[must_use]
    pub fn with_dedup_key(mut self, key: impl Into<String>) -> Self {
        self.dedup_key = Some(key.into());
        self
    }

    /// 配置是否显示内置一键复制按钮（默认 `false`）。
    #[must_use]
    pub const fn copyable(mut self, copyable: bool) -> Self {
        self.copyable = copyable;
        self
    }

    /// 设置内置复制按钮是否处于已复制勾选反馈态。
    #[must_use]
    pub const fn with_copied(mut self, copied: bool) -> Self {
        self.copied = copied;
        self
    }

    /// 该 Toast 是否忽略倒计时。
    #[must_use]
    pub fn is_persistent(&self) -> bool {
        self.duration_ms <= 0.0
    }

    /// 该 Toast 是否处于退场动画阶段。
    #[must_use]
    pub const fn is_dismissing(&self) -> bool {
        matches!(self.lifecycle, ToastLifecycle::Dismissing)
    }

    /// 当前不透明度（钳制在 `0.0..=1.0`）。
    #[must_use]
    pub fn opacity(&self) -> f32 {
        self.opacity_spring.value.clamp(0.0, 1.0)
    }

    /// 生命周期已流逝的比例（`0.0..=1.0`）。
    #[must_use]
    pub fn progress(&self) -> f32 {
        if self.is_persistent() {
            return 0.0;
        }
        (1.0 - self.remaining_ms / self.duration_ms).clamp(0.0, 1.0)
    }

    /// 返回用于展示的标题（存在去重合并计数时附带 `(×N)` 徽标）。
    #[must_use]
    pub fn display_title(&self) -> String {
        if self.duplicate_count > 1 {
            format!("{} (×{})", self.title, self.duplicate_count)
        } else {
            self.title.clone()
        }
    }

    /// 返回默认严重级别对应的 Fluent 单色前置语义图标。
    #[must_use]
    pub const fn default_severity_icon(&self) -> FluentIcon {
        match self.severity {
            Severity::Info => FluentIcon::Info,
            Severity::Success => FluentIcon::Check,
            Severity::Warning => FluentIcon::Warning,
            Severity::Error => FluentIcon::Error,
        }
    }

    /// 将当前条目转入退场动画阶段。
    pub fn begin_dismiss(&mut self) {
        self.lifecycle = ToastLifecycle::Dismissing;
        self.opacity_spring.target = 0.0;
        self.y_spring.target = TOAST_SLIDE_OUT;
    }

    /// 推进单条 Toast 的倒计时；返回是否刚刚到期。
    pub fn tick(&mut self, dt_ms: f32) -> bool {
        if self.is_persistent() || self.is_dismissing() || dt_ms <= 0.0 {
            return false;
        }
        self.remaining_ms = (self.remaining_ms - dt_ms).max(0.0);
        self.remaining_ms <= 0.0
    }

    /// 返回点击一键复制时应写入剪贴板的整条通知文本。
    #[must_use]
    pub fn copy_text(&self) -> String {
        format_copyable_notice_text(&self.title, &self.message)
    }

    /// 关闭按钮矩形（按容器高度垂直居中）。
    #[must_use]
    pub fn close_rect(&self, rect: Rect) -> Rect {
        let size = TOAST_CLOSE_SIZE.min(rect.height().max(16.0));
        Rect::new(
            rect.max().x - 8.0 - size,
            rect.origin.y + (rect.height() - size) * 0.5,
            size,
            size,
        )
    }

    /// 启用 `copyable` 时的内置紧凑一键复制按钮矩形（按容器高度垂直居中）。
    #[must_use]
    pub fn copy_rect(&self, rect: Rect) -> Option<Rect> {
        self.copyable.then(|| {
            let size = NOTICE_COPY_BUTTON_SIZE.min(rect.height().max(16.0));
            let close = self.close_rect(rect);
            Rect::new(
                (close.origin.x - 4.0 - size).max(rect.origin.x),
                rect.origin.y + (rect.height() - size) * 0.5,
                size,
                size,
            )
        })
    }

    /// 操作按钮矩形（位于复制/关闭按钮左侧且垂直居中，避免与关闭按钮重叠）。
    #[must_use]
    pub fn action_rect(&self, rect: Rect) -> Option<Rect> {
        self.action_label.as_ref().map(|_| {
            let trailing_left = self
                .copy_rect(rect)
                .map_or_else(|| self.close_rect(rect).origin.x, |c| c.origin.x);
            let h = TOAST_ACTION_SIZE
                .1
                .min((rect.height() - 12.0).max(24.0))
                .min(rect.height().max(16.0));
            let w = TOAST_ACTION_SIZE.0;
            Rect::new(
                (trailing_left - 8.0 - w).max(rect.origin.x + TOAST_PAD_X),
                rect.origin.y + (rect.height() - h) * 0.5,
                w,
                h,
            )
        })
    }

    /// 左侧语义/自定义图标正方形区域（位于左侧内边距处，按容器高度垂直居中）。
    #[must_use]
    pub fn icon_rect(&self, rect: Rect) -> Rect {
        Rect::new(
            rect.origin.x + TOAST_PAD_X,
            rect.origin.y + (rect.height() - TOAST_ICON_SIZE) * 0.5,
            TOAST_ICON_SIZE,
            TOAST_ICON_SIZE,
        )
    }

    /// 文本区域矩形（恒定避开左侧 16px 图标与尾部操作/复制/关闭按钮，上下内边距对称）。
    #[must_use]
    pub fn content_rect(&self, rect: Rect) -> Rect {
        let left = rect.origin.x + TOAST_PAD_X + TOAST_ICON_SIZE + TOAST_ICON_GAP;
        let right = if let Some(action) = self.action_rect(rect) {
            action.origin.x - 8.0
        } else if let Some(copy) = self.copy_rect(rect) {
            copy.origin.x - 8.0
        } else {
            self.close_rect(rect).origin.x - 10.0
        };
        let pad_y = TOAST_PAD_Y.min((rect.height() * 0.25).max(0.0));
        Rect::new(
            left,
            rect.origin.y + pad_y,
            (right - left).max(0.0),
            (rect.size.y - pad_y * 2.0).max(0.0),
        )
    }

    /// 使用外部文本测算回调计算自适应卡片高度（单行紧凑态 `48px`；双行/多行标准态按换行动态撑开）。
    ///
    /// `measure_block(text, font_size, max_width)` 返回该段文本在给定最大行宽下的总高度（逻辑像素）。
    #[must_use]
    pub fn measure_height_with<F>(&self, card_width: f32, mut measure_block: F) -> f32
    where
        F: FnMut(&str, f32, f32) -> f32,
    {
        let probe = Rect::new(0.0, 0.0, card_width.max(120.0), TOAST_COMPACT_HEIGHT);
        let content_width = self.content_rect(probe).size.x.max(40.0);
        let title = self.display_title();
        if self.message.is_empty() {
            let title_h = measure_block(&title, TOAST_TITLE_SIZE, content_width)
                .max(TOAST_TITLE_LINE_HEIGHT);
            if title_h <= TOAST_TITLE_LINE_HEIGHT + 2.0 {
                TOAST_COMPACT_HEIGHT
            } else {
                (title_h + TOAST_PAD_Y * 2.0)
                    .max(TOAST_COMPACT_HEIGHT)
                    .ceil()
            }
        } else {
            let title_h = measure_block(&title, TOAST_TITLE_SIZE, content_width)
                .max(TOAST_TITLE_LINE_HEIGHT);
            let body_h = measure_block(&self.message, TOAST_BODY_SIZE, content_width)
                .max(TOAST_BODY_LINE_HEIGHT);
            let total = TOAST_PAD_Y * 2.0 + title_h + TOAST_TITLE_BODY_GAP + body_h;
            total.max(TOAST_MIN_MULTI_HEIGHT).ceil()
        }
    }

    /// 在无字体整形器上下文时基于字符宽度的自适应高度估算。
    #[must_use]
    pub fn estimated_height(&self, card_width: f32) -> f32 {
        self.measure_height_with(card_width, estimate_wrapped_text_height)
    }
}

fn estimate_wrapped_text_height(text: &str, font_size: f32, max_width: f32) -> f32 {
    let line_height = if font_size >= 13.0 {
        TOAST_TITLE_LINE_HEIGHT
    } else {
        TOAST_BODY_LINE_HEIGHT
    };
    if text.is_empty() {
        return line_height;
    }
    let avg_char_w = (font_size * 0.56).max(1.0);
    let chars_per_line = (max_width / avg_char_w).floor().max(1.0) as usize;
    let mut lines: usize = 0;
    for raw_line in text.split('\n') {
        let char_count = raw_line.chars().count();
        if char_count == 0 {
            lines = lines.saturating_add(1);
        } else {
            lines = lines.saturating_add(char_count.div_ceil(chars_per_line));
        }
    }
    (lines.max(1) as f32) * line_height
}

/// 单次 [`ToastStack::tick`] 的输出结果。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToastTick {
    /// 退场动画已完全收敛并从队列移出的 ID 列表。
    pub expired: Vec<u64>,
    /// 是否仍有弹簧处于运动状态。
    pub animating: bool,
}

/// 通知堆栈纯函数内核（含退场状态机、变高重排、上限淘汰、去重合并与减动效支持）。
#[derive(Clone, Debug)]
pub struct ToastStack {
    entries: Vec<ToastEntry>,
    hovered: bool,
    selection_active: bool,
    max_visible: usize,
    dedup_by_content: bool,
}

impl Default for ToastStack {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            hovered: false,
            selection_active: false,
            max_visible: TOAST_DEFAULT_MAX_VISIBLE,
            dedup_by_content: false,
        }
    }
}

impl ToastStack {
    /// 创建默认通知堆栈（`max_visible = 5`）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 配置队列最大同时可见活跃条目数（至少为 `1`）。
    #[must_use]
    pub const fn with_max_visible(mut self, max_visible: usize) -> Self {
        self.max_visible = if max_visible == 0 { 1 } else { max_visible };
        self
    }

    /// 配置是否对未设置显式 `dedup_key` 的通知按 `(title, message, severity)` 自动去重合并。
    #[must_use]
    pub const fn with_dedup_by_content(mut self, enabled: bool) -> Self {
        self.dedup_by_content = enabled;
        self
    }

    /// 返回当前最大可见活跃条目上限。
    #[must_use]
    pub const fn max_visible(&self) -> usize {
        self.max_visible
    }

    /// 追加一条 Toast；若命中去重规则则合并计数并刷新倒计时，若超出 `max_visible` 则淘汰最旧非持久条目。
    pub fn push(&mut self, entry: ToastEntry) {
        if let Some(existing) = self.find_dedup_match_mut(&entry) {
            existing.duplicate_count = existing.duplicate_count.saturating_add(1);
            if !existing.is_persistent() {
                existing.remaining_ms = existing.duration_ms;
            }
            if entry.action_label.is_some() {
                existing.action_label = entry.action_label;
            }
            return;
        }

        self.entries.push(entry);

        let mut active_count = self
            .entries
            .iter()
            .filter(|item| !item.is_dismissing())
            .count();
        while active_count > self.max_visible {
            if let Some(victim) = self
                .entries
                .iter_mut()
                .find(|item| !item.is_dismissing() && !item.is_persistent())
            {
                victim.begin_dismiss();
                active_count -= 1;
            } else {
                break;
            }
        }
    }

    fn find_dedup_match_mut(&mut self, incoming: &ToastEntry) -> Option<&mut ToastEntry> {
        if let Some(ref key) = incoming.dedup_key {
            return self
                .entries
                .iter_mut()
                .find(|e| !e.is_dismissing() && e.dedup_key.as_deref() == Some(key.as_str()));
        }
        if self.dedup_by_content {
            return self.entries.iter_mut().find(|e| {
                !e.is_dismissing()
                    && e.dedup_key.is_none()
                    && e.title == incoming.title
                    && e.message == incoming.message
                    && e.severity == incoming.severity
            });
        }
        None
    }

    /// 触发指定 ID 的 Toast 优雅退场（转入 `Dismissing` 阶段，待退场弹簧收敛后移出）。
    pub fn dismiss(&mut self, id: u64) -> bool {
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|e| e.id == id && !e.is_dismissing())
        {
            entry.begin_dismiss();
            true
        } else {
            false
        }
    }

    /// 按 ID 立即移除一条 Toast（跳过退场动画）。
    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.id != id);
        before != self.entries.len()
    }

    /// 清空所有 Toast。
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// 返回当前堆栈总条目数（含正在退场的条目）。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 返回当前活跃（非退场）条目数。
    #[must_use]
    pub fn active_len(&self) -> usize {
        self.entries.iter().filter(|e| !e.is_dismissing()).count()
    }

    /// 堆栈是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 按最旧优先顺序遍历条目。
    #[must_use]
    pub fn entries(&self) -> &[ToastEntry] {
        &self.entries
    }

    /// 按 ID 查找条目。
    #[must_use]
    pub fn entry(&self, id: u64) -> Option<&ToastEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    /// 倒计时是否处于暂停状态（指针悬停或存在活跃非空文本选区时暂停自动过期）。
    #[must_use]
    pub fn paused(&self) -> bool {
        self.hovered || self.selection_active
    }

    /// 当前指针是否悬停在堆栈上。
    #[must_use]
    pub const fn hovered(&self) -> bool {
        self.hovered
    }

    /// 当前是否存在活跃非空文本选区。
    #[must_use]
    pub const fn selection_active(&self) -> bool {
        self.selection_active
    }

    /// 更新指针悬停状态；返回标志位是否变化。
    pub fn set_hovered(&mut self, hovered: bool) -> bool {
        let changed = self.hovered != hovered;
        self.hovered = hovered;
        changed
    }

    /// 更新活跃文本选区状态（存在非空选区时暂停自动过期，清空且离开悬停后恢复）；返回标志位是否变化。
    pub fn set_selection_active(&mut self, active: bool) -> bool {
        let changed = self.selection_active != active;
        self.selection_active = active;
        changed
    }

    /// 同步变高堆叠的新槽位目标坐标，将槽位跳变差值注入 `layout_y_spring` 实现平滑重排。
    pub fn sync_layout_targets(&mut self, slots: &[Rect], reduced_motion: bool) {
        for (entry, slot) in self.entries.iter_mut().zip(slots.iter()) {
            if let Some(prev_y) = entry.last_slot_y {
                let delta = prev_y - slot.origin.y;
                if delta.abs() > f32::EPSILON {
                    if reduced_motion {
                        entry.layout_y_spring.value = 0.0;
                        entry.layout_y_spring.velocity = 0.0;
                    } else {
                        entry.layout_y_spring.value += delta;
                    }
                    entry.layout_y_spring.target = 0.0;
                }
            }
            entry.last_slot_y = Some(slot.origin.y);
        }
    }

    /// 将所有时钟推进 `dt_ms` 毫秒，驱动入场/退场/重排弹簧，并在退场弹簧收敛后移出条目。
    ///
    /// 当 `reduced_motion == true` 时抑制所有位移与重排动画，不透明度直接快切至目标值。
    pub fn tick(&mut self, dt_ms: f32, reduced_motion: bool) -> ToastTick {
        let dt = dt_ms.max(0.0);
        let dt_s = dt / 1000.0;

        if !self.paused() {
            for entry in &mut self.entries {
                if entry.tick(dt) {
                    entry.begin_dismiss();
                }
            }
        }

        let mut animating = false;
        for entry in &mut self.entries {
            if reduced_motion {
                entry.y_spring.value = 0.0;
                entry.y_spring.velocity = 0.0;
                entry.y_spring.target = 0.0;
                entry.layout_y_spring.value = 0.0;
                entry.layout_y_spring.velocity = 0.0;
                entry.layout_y_spring.target = 0.0;
                entry.opacity_spring.value = entry.opacity_spring.target;
                entry.opacity_spring.velocity = 0.0;
            } else {
                if entry.y_spring.step(dt_s) {
                    animating = true;
                }
                if entry.opacity_spring.step(dt_s) {
                    animating = true;
                }
                if entry.layout_y_spring.step(dt_s) {
                    animating = true;
                }
                if !entry.y_spring.settled()
                    || !entry.opacity_spring.settled()
                    || !entry.layout_y_spring.settled()
                {
                    animating = true;
                }
            }
        }

        let mut expired = Vec::new();
        for entry in &self.entries {
            if entry.is_dismissing() {
                let done = if reduced_motion {
                    entry.opacity_spring.value <= 0.01
                } else {
                    entry.opacity_spring.settled()
                        && entry.opacity_spring.value <= 0.01
                        && entry.y_spring.settled()
                };
                if done {
                    expired.push(entry.id);
                }
            }
        }
        if !expired.is_empty() {
            self.entries.retain(|entry| !expired.contains(&entry.id));
        }

        ToastTick { expired, animating }
    }
}

/// 变高 Toast 堆栈的视口布局器（支持四角锚点，默认 `BottomEnd` 自底向上堆叠）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToastLayout {
    /// 堆栈保持在内的视口矩形。
    pub viewport: Rect,
    /// Toast 宽度。
    pub width: f32,
    /// 两条 Toast 之间的垂直间距。
    pub gap: f32,
    /// 距离视口角落的边距。
    pub margin: f32,
    /// 角落锚点方向。
    pub anchor: ToastAnchor,
}

impl ToastLayout {
    /// 创建右下角默认变高堆栈布局。
    #[must_use]
    pub fn new(viewport: Rect, width: f32) -> Self {
        Self {
            viewport,
            width,
            gap: 8.0,
            margin: 16.0,
            anchor: ToastAnchor::BottomEnd,
        }
    }

    /// 配置视口角落锚点。
    #[must_use]
    pub const fn with_anchor(mut self, anchor: ToastAnchor) -> Self {
        self.anchor = anchor;
        self
    }

    /// 配置相邻 Toast 垂直间距。
    #[must_use]
    pub const fn with_gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// 配置距离视口边缘的外边距。
    #[must_use]
    pub const fn with_margin(mut self, margin: f32) -> Self {
        self.margin = margin;
        self
    }

    /// 按每条卡片各自高度切片累计槽位矩形（索引 `0` 最靠近锚点角落）。
    #[must_use]
    pub fn slots_for_heights(&self, heights: &[f32]) -> Vec<Rect> {
        let x = match self.anchor {
            ToastAnchor::TopStart | ToastAnchor::BottomStart => {
                (self.viewport.origin.x + self.margin).min(self.viewport.max().x)
            }
            ToastAnchor::TopEnd | ToastAnchor::BottomEnd => {
                (self.viewport.max().x - self.margin - self.width).max(self.viewport.origin.x)
            }
        };
        let mut rects = Vec::with_capacity(heights.len());
        match self.anchor {
            ToastAnchor::BottomStart | ToastAnchor::BottomEnd => {
                let mut cursor_y = self.viewport.max().y - self.margin;
                for &raw_h in heights {
                    let h = raw_h.max(1.0);
                    let y = (cursor_y - h).max(self.viewport.origin.y);
                    rects.push(Rect::new(x, y, self.width, h));
                    cursor_y -= h + self.gap;
                }
            }
            ToastAnchor::TopStart | ToastAnchor::TopEnd => {
                let mut cursor_y = self.viewport.origin.y + self.margin;
                for &raw_h in heights {
                    let h = raw_h.max(1.0);
                    let max_y = (self.viewport.max().y - h).max(self.viewport.origin.y);
                    let y = cursor_y.min(max_y);
                    rects.push(Rect::new(x, y, self.width, h));
                    cursor_y += h + self.gap;
                }
            }
        }
        rects
    }

    /// 按条目自适应估算高度计算堆栈槽位矩形。
    #[must_use]
    pub fn slots_for_entries(&self, entries: &[ToastEntry]) -> Vec<Rect> {
        let heights: Vec<f32> = entries
            .iter()
            .map(|entry| entry.estimated_height(self.width))
            .collect();
        self.slots_for_heights(&heights)
    }

    /// 给定高度列表对应的堆栈总包围盒。
    #[must_use]
    pub fn stack_rect_for_heights(&self, heights: &[f32]) -> Rect {
        let slots = self.slots_for_heights(heights);
        let Some(first) = slots.first().copied() else {
            let x = match self.anchor {
                ToastAnchor::TopStart | ToastAnchor::BottomStart => {
                    self.viewport.origin.x + self.margin
                }
                ToastAnchor::TopEnd | ToastAnchor::BottomEnd => {
                    self.viewport.max().x - self.margin
                }
            };
            let y = match self.anchor {
                ToastAnchor::TopStart | ToastAnchor::TopEnd => self.viewport.origin.y + self.margin,
                ToastAnchor::BottomStart | ToastAnchor::BottomEnd => {
                    self.viewport.max().y - self.margin
                }
            };
            return Rect::new(x, y, 0.0, 0.0);
        };
        let mut min_y = first.origin.y;
        let mut max_y = first.max().y;
        for slot in &slots[1..] {
            min_y = min_y.min(slot.origin.y);
            max_y = max_y.max(slot.max().y);
        }
        Rect::new(first.origin.x, min_y, first.size.x, (max_y - min_y).max(0.0))
    }
}

/// 返回指定 Toast 节点对应的关闭按钮子命中节点键。
#[must_use]
pub const fn toast_close_node(node: u64) -> u64 {
    node ^ (1 << 62)
}

/// 返回指定 Toast 节点对应的操作按钮子命中节点键。
#[must_use]
pub const fn toast_action_node(node: u64) -> u64 {
    node ^ (1 << 61)
}

/// 返回指定 Toast 节点对应的内置复制按钮子命中节点键。
#[must_use]
pub const fn toast_copy_node(node: u64) -> u64 {
    node ^ (1 << 60)
}

/// 单条 Toast 的输出结果。
#[derive(Clone, Debug)]
pub struct ToastOutput {
    /// 主体部分：经 `overlays` 通道发射的 `OverlaySurface::toast`（含亚克力底板、图标、字形与子控件命中）。
    pub output: WidgetOutput,
    /// 关闭按钮命中区域。
    pub close: HitRegion,
    /// 操作按钮命中区域（若有）。
    pub action: Option<HitRegion>,
    /// 内置复制按钮命中区域（当 `copyable == true` 时存在）。
    pub copy: Option<HitRegion>,
}

/// 输出 Toast Fluent 2 亚克力浮卡及其子控件命中区域（经顶层 `OverlaySurface::toast` 发射）。
#[must_use]
pub fn emit_toast(
    node: u64,
    entry: &ToastEntry,
    rect: Rect,
    toast_glyphs: &[GlyphQuad],
    controls: impl Into<ToastControlStates>,
) -> ToastOutput {
    let controls = controls.into();
    let opacity = entry.opacity();
    let effective_opacity = opacity * if controls.card.disabled { 0.6 } else { 1.0 };
    let offset_y = entry.y_spring.value + entry.layout_y_spring.value;
    let rect = Rect::new(
        rect.origin.x,
        rect.origin.y + offset_y,
        rect.size.x,
        rect.size.y,
    );
    let accent = entry.severity.accent();

    let mut overlay = OverlaySurface::toast(node, rect)
        .with_clip_to_bounds(false)
        .with_surface_chrome(
            SurfaceChrome::overlay(rect, 0)
                .with_node(node)
                .with_radius(TOAST_RADIUS)
                .with_shadow(TOAST_SHADOW)
                .with_opacity(effective_opacity),
        );

    // 1. 左侧 16px 语义前置图标（或用户自定义统一图标替代）。
    let leading_icon_color = if controls.card.disabled {
        Token::TEXT_DISABLED
    } else {
        accent
    };
    let icon_rect = entry.icon_rect(rect);
    if entry.icon != WidgetIcon::None {
        push_widget_icon_command_with_opacity(
            &entry.icon,
            icon_rect,
            TOAST_ICON_SIZE,
            leading_icon_color,
            opacity,
            controls.card.disabled,
            2,
            &mut overlay.icons,
        );
    } else {
        overlay.icons.push(IconDrawCommand::centered(
            IconSource::fluent(entry.default_severity_icon()),
            icon_rect,
            TOAST_ICON_SIZE,
            IconRenderOptions::new(leading_icon_color)
                .with_opacity(opacity)
                .with_disabled(controls.card.disabled)
                .with_z(2),
        ));
    }

    // 2. 右侧关闭按钮（24×24、4px 圆角 Subtle 底板 + FluentIcon::Close 12px 矢量图标）。
    let close = entry.close_rect(rect);
    let (close_fill, close_icon_color) = if controls.close.disabled {
        (Token::NONE, Token::TEXT_DISABLED)
    } else if controls.close.phase == PointerPhase::Pressed {
        (Token::PRESSED, Token::TEXT_PRIMARY)
    } else if controls.close.phase == PointerPhase::Hovered {
        (Token::CONTROL_HOVER, Token::TEXT_PRIMARY)
    } else {
        (Token::NONE, Token::TEXT_SECONDARY)
    };
    overlay
        .primitives
        .push(surface(close, TOAST_CONTROL_RADIUS, close_fill, 1));
    overlay.icons.push(IconDrawCommand::centered(
        IconSource::fluent(FluentIcon::Close),
        close,
        TOAST_CLOSE_ICON_SIZE,
        IconRenderOptions::new(close_icon_color)
            .with_opacity(opacity)
            .with_disabled(controls.close.disabled)
            .with_z(2),
    ));

    // 3. 可选紧凑一键复制按钮（使用独立 controls.copy）。
    let copy = entry.copy_rect(rect);
    if let Some(copy_r) = copy {
        emit_compact_copy_button(
            copy_r,
            1,
            entry.copied,
            controls.copy,
            opacity,
            &mut overlay.primitives,
            &mut overlay.icons,
        );
    }

    // 4. 可选操作按钮（使用独立 controls.action）。
    let action = entry.action_rect(rect);
    if let Some(action_r) = action {
        let action_fill = if controls.action.disabled {
            Token::NONE
        } else if controls.action.phase == PointerPhase::Pressed {
            Token::PRIMARY_PRESSED
        } else if controls.action.phase == PointerPhase::Hovered {
            Token::PRIMARY_HOVER
        } else {
            Token::PRIMARY_SOFT
        };
        overlay
            .primitives
            .push(surface(action_r, TOAST_CONTROL_RADIUS, action_fill, 1));
    }

    // 5. 正文与标题字形（随入场/退场/重排偏移同步平移）。
    let text_color = if controls.card.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    if offset_y.abs() <= f32::EPSILON {
        crate::primitive::glyphs(
            toast_glyphs,
            text_color,
            2,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );
    } else {
        let shifted_glyphs: Vec<GlyphQuad> = toast_glyphs
            .iter()
            .copied()
            .map(|mut quad| {
                quad.rect.origin.y += offset_y;
                quad
            })
            .collect();
        crate::primitive::glyphs(
            &shifted_glyphs,
            text_color,
            2,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );
    }

    // 统一将卡片不透明度写入浮层内全部图元。
    for primitive in &mut overlay.primitives {
        primitive.z_and_opacity =
            GpuPrimitiveInstance::pack_z_opacity(primitive.depth_u16(), effective_opacity);
    }

    // 6. 顶层浮层命中与无障碍树。
    let live = match entry.severity {
        Severity::Error | Severity::Warning => Live::Assertive,
        Severity::Info | Severity::Success => Live::Polite,
    };
    let a11y_label = {
        let title = entry.display_title();
        if title.is_empty() {
            entry.severity.label().to_owned()
        } else {
            title
        }
    };
    let a11y = A11yNode::new(Role::Alert, a11y_label, rect)
        .with_description(entry.message.clone())
        .with_value(entry.severity.label())
        .with_live(live);

    let body_hit = HitRegion::new(node, PORTAL_LAYER, 1, rect).with_cursor(CursorKind::Default);
    let close_hit = HitRegion::new(toast_close_node(node), PORTAL_LAYER, 2, close)
        .with_cursor(CursorKind::Pointer);
    let action_hit = action.map(|action_r| {
        HitRegion::new(toast_action_node(node), PORTAL_LAYER, 2, action_r)
            .with_cursor(CursorKind::Pointer)
    });
    let copy_hit = copy.map(|copy_r| {
        HitRegion::new(toast_copy_node(node), PORTAL_LAYER, 2, copy_r)
            .with_cursor(CursorKind::Pointer)
    });

    overlay.hits.push(body_hit);
    overlay.with_sub_control(
        toast_close_node(node),
        close_hit.clone(),
        A11yNode::new(Role::Button, "Close", close).clickable(),
        false,
    );
    if let (Some(action_h), Some(label)) = (&action_hit, &entry.action_label) {
        let action_label = if label.is_empty() {
            "Action".to_owned()
        } else {
            label.clone()
        };
        overlay.with_sub_control(
            toast_action_node(node),
            action_h.clone(),
            A11yNode::new(Role::Button, action_label, action_h.bounds).clickable(),
            false,
        );
    }
    if let Some(ref copy_h) = copy_hit {
        let btn_label = if entry.copied { "Copied" } else { "Copy" };
        overlay.with_sub_control(
            toast_copy_node(node),
            copy_h.clone(),
            A11yNode::new(Role::Button, btn_label, copy_h.bounds).clickable(),
            false,
        );
    }

    ToastOutput {
        output: WidgetOutput {
            overlays: smallvec::smallvec![overlay],
            a11y: Some(a11y),
            focusable: false,
            ..Default::default()
        },
        close: close_hit,
        action: action_hit,
        copy: copy_hit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::OverlayKind;
    use unbound_gpu::data::PrimType;

    fn entry(id: u64) -> ToastEntry {
        ToastEntry::new(id, "Saved", Severity::Success).with_message("All changes stored.")
    }

    #[test]
    fn pushing_and_removing_keeps_insertion_order() {
        let mut stack = ToastStack::new();
        stack.push(entry(1));
        stack.push(entry(2));
        assert_eq!(
            stack
                .entries()
                .iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert!(stack.remove(1));
        assert!(!stack.remove(1));
        assert_eq!(stack.len(), 1);
    }

    #[test]
    fn countdown_transitions_to_dismissing_and_drops_after_exit_spring_settles() {
        let mut stack = ToastStack::new();
        let mut t = entry(7).with_duration(100.0);
        t.y_spring.value = 0.0;
        t.opacity_spring.value = 1.0;
        stack.push(t);

        // 尚未到期。
        let first = stack.tick(60.0, false);
        assert!(first.expired.is_empty());
        assert!(!stack.entry(7).unwrap().is_dismissing());

        // 到期后进入 Dismissing 而非立即蒸发。
        let trigger = stack.tick(60.0, false);
        assert!(trigger.expired.is_empty());
        assert!(trigger.animating);
        let dismissing = stack.entry(7).expect("toast stays during exit fade");
        assert!(dismissing.is_dismissing());
        assert_eq!(dismissing.opacity_spring.target, 0.0);
        assert_eq!(dismissing.y_spring.target, TOAST_SLIDE_OUT);

        // 推进至退场弹簧完全收敛后移出并回报 expired。
        let mut dropped = Vec::new();
        for _ in 0..120 {
            dropped.extend(stack.tick(16.0, false).expired);
            if !dropped.is_empty() {
                break;
            }
        }
        assert_eq!(dropped, vec![7]);
        assert!(stack.is_empty());
    }

    #[test]
    fn reduced_motion_suppresses_displacement_and_snaps_exit_immediately() {
        let mut stack = ToastStack::new();
        stack.push(entry(9).with_duration(100.0));

        let tick1 = stack.tick(16.0, true);
        assert!(!tick1.animating);
        let item = stack.entry(9).unwrap();
        assert_eq!(item.y_spring.value, 0.0);
        assert_eq!(item.opacity_spring.value, 1.0);

        let tick2 = stack.tick(100.0, true);
        assert_eq!(tick2.expired, vec![9]);
        assert!(stack.is_empty());
    }

    #[test]
    fn hovering_the_stack_pauses_every_countdown() {
        let mut stack = ToastStack::new();
        stack.push(entry(7).with_duration(100.0));
        assert!(stack.set_hovered(true));
        assert!(stack.paused());
        assert!(stack.tick(500.0, true).expired.is_empty());
        assert_eq!(stack.entry(7).unwrap().remaining_ms, 100.0);
        stack.set_hovered(false);
        assert_eq!(stack.tick(500.0, true).expired, vec![7]);
    }

    #[test]
    fn a_persistent_toast_never_expires() {
        let mut stack = ToastStack::new();
        stack.push(entry(3).persistent());
        assert!(stack.tick(60_000.0, true).expired.is_empty());
        assert!(stack.entry(3).unwrap().is_persistent());
    }

    #[test]
    fn max_visible_evicts_oldest_non_persistent_into_dismissing() {
        let mut stack = ToastStack::new().with_max_visible(2);
        stack.push(entry(1).persistent());
        stack.push(entry(2));
        stack.push(entry(3));
        // 超出上限 2：保留常驻条目 1，淘汰最旧非持久条目 2 进入 Dismissing。
        assert!(!stack.entry(1).unwrap().is_dismissing());
        assert!(stack.entry(2).unwrap().is_dismissing());
        assert!(!stack.entry(3).unwrap().is_dismissing());
        assert_eq!(stack.active_len(), 2);
    }

    #[test]
    fn dedup_merges_count_and_refreshes_countdown() {
        let mut stack = ToastStack::new().with_dedup_by_content(true);
        stack.push(entry(1).with_duration(1000.0));
        let _ = stack.tick(600.0, true);
        assert_eq!(stack.entry(1).unwrap().remaining_ms, 400.0);

        // 内容重复合并：数量不变，计数增至 2，倒计时重置，标题带 (×2)。
        stack.push(entry(2).with_duration(1000.0));
        assert_eq!(stack.len(), 1);
        let merged = stack.entry(1).unwrap();
        assert_eq!(merged.duplicate_count, 2);
        assert_eq!(merged.remaining_ms, 1000.0);
        assert_eq!(merged.display_title(), "Saved (×2)");

        // 显式 dedup_key 优先匹配。
        let mut keyed = ToastStack::new();
        keyed.push(
            ToastEntry::new(10, "Syncing", Severity::Info)
                .with_dedup_key("sync")
                .with_duration(1000.0),
        );
        keyed.push(
            ToastEntry::new(11, "Syncing again", Severity::Info)
                .with_dedup_key("sync")
                .with_duration(1000.0),
        );
        assert_eq!(keyed.len(), 1);
        assert_eq!(keyed.entry(10).unwrap().duplicate_count, 2);
    }

    #[test]
    fn variable_height_reflow_injects_delta_into_layout_y_spring() {
        let mut stack = ToastStack::new();
        stack.push(entry(1));
        stack.push(entry(2));
        let layout = ToastLayout::new(Rect::new(0.0, 0.0, 1280.0, 720.0), 320.0);
        let initial_slots = layout.slots_for_heights(&[48.0, 72.0]);
        stack.sync_layout_targets(&initial_slots, false);
        assert_eq!(stack.entries()[1].layout_y_spring.value, 0.0);

        // 第一条变高后第二条向上平移，差值应注入 layout_y_spring。
        let expanded_slots = layout.slots_for_heights(&[96.0, 72.0]);
        stack.sync_layout_targets(&expanded_slots, false);
        assert!(stack.entries()[1].layout_y_spring.value > 40.0);

        for _ in 0..180 {
            let _ = stack.tick(16.0, false);
        }
        assert!(stack.entries()[1].layout_y_spring.settled());
        assert_eq!(stack.entries()[1].layout_y_spring.value, 0.0);
    }

    #[test]
    fn variable_height_layout_supports_all_four_anchors() {
        let vp = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let heights = [48.0, 84.0];

        let be = ToastLayout::new(vp, 320.0).with_anchor(ToastAnchor::BottomEnd);
        let be_slots = be.slots_for_heights(&heights);
        assert_eq!(be_slots[0].height(), 48.0);
        assert_eq!(be_slots[1].height(), 84.0);
        assert_eq!(be_slots[0].max().x, 1280.0 - 16.0);
        assert_eq!(be_slots[0].max().y, 720.0 - 16.0);
        assert_eq!(be_slots[1].max().y, be_slots[0].origin.y - 8.0);
        assert!(vp.contains_rect(&be.stack_rect_for_heights(&heights)));

        let ts = ToastLayout::new(vp, 320.0).with_anchor(ToastAnchor::TopStart);
        let ts_slots = ts.slots_for_heights(&heights);
        assert_eq!(ts_slots[0].origin.x, 16.0);
        assert_eq!(ts_slots[0].origin.y, 16.0);
        assert_eq!(ts_slots[1].origin.y, ts_slots[0].max().y + 8.0);
    }

    #[test]
    fn adaptive_height_distinguishes_compact_single_line_and_multiline() {
        let compact = ToastEntry::new(1, "Saved", Severity::Success);
        let compact_h = compact.estimated_height(320.0);
        assert!((44.0..=48.0).contains(&compact_h));

        let standard = ToastEntry::new(2, "Export complete", Severity::Success)
            .with_message("All 14 layout files written cleanly.");
        let standard_h = standard.estimated_height(320.0);
        assert!(standard_h >= TOAST_MIN_MULTI_HEIGHT);

        let wrapped = ToastEntry::new(3, "Long warning", Severity::Warning).with_message(
            "This is a much longer multi-line notification description that wraps across multiple lines inside a 320px toast card.",
        );
        assert!(wrapped.estimated_height(320.0) > standard_h);
    }

    #[test]
    fn emit_toast_uses_topmost_overlay_surface_with_fluent2_acrylic_chrome_and_8px_radius() {
        let mut toast = entry(4).with_action("Undo");
        toast.y_spring.value = 0.0;
        toast.opacity_spring.value = 0.75;
        let rect = Rect::new(900.0, 600.0, 340.0, 68.0);
        let output = emit_toast(11, &toast, rect, &[], ControlState::default());

        assert!(output.output.primitives.is_empty());
        assert!(output.output.icons.is_empty());
        assert_eq!(output.output.overlays.len(), 1);
        let ov = &output.output.overlays[0];
        assert_eq!(ov.kind, OverlayKind::Toast);
        assert!(!ov.clip_to_bounds);
        let chrome = ov.surface_chrome.expect("SurfaceChrome::overlay required");
        assert_eq!(chrome.corner_radii, [TOAST_RADIUS; 4]);
        assert!((chrome.opacity - 0.75).abs() < 1e-4);

        // 默认左侧语义图标 + 右侧关闭矢量图标 = 2 条图标指令。
        assert_eq!(ov.icons.len(), 2);
        assert_eq!(ov.icons[0].source, IconSource::fluent(FluentIcon::Check));
        assert_eq!(ov.icons[1].source, IconSource::fluent(FluentIcon::Close));

        // 动作按钮与关闭按钮不重叠。
        let action_r = output.action.as_ref().unwrap().bounds;
        assert!(action_r.max().x <= output.close.bounds.origin.x);
    }

    #[test]
    fn independent_control_states_isolate_card_hover_from_sub_buttons() {
        let mut toast = entry(12).copyable(true);
        toast.y_spring.value = 0.0;
        toast.opacity_spring.value = 1.0;
        let rect = Rect::new(900.0, 600.0, 340.0, 68.0);

        let hovered = ControlState {
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        };
        // 仅悬停卡片本体时，关闭与复制按钮底板应保持 Token::NONE（不串扰高亮）。
        let card_hovered = emit_toast(12, &toast, rect, &[], ToastControlStates::card_only(hovered));
        let ov_card = &card_hovered.output.overlays[0];
        assert_eq!(
            ov_card.primitives[0].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(
            ov_card.primitives[1].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );

        // 仅悬停关闭按钮时，关闭按钮高亮 CONTROL_HOVER，复制按钮保持 NONE。
        let close_hovered = emit_toast(
            12,
            &toast,
            rect,
            &[],
            ToastControlStates::default().with_close(hovered),
        );
        let ov_close = &close_hovered.output.overlays[0];
        assert_eq!(
            ov_close.primitives[0].fill_token_or_uv,
            u32::from(Token::CONTROL_HOVER.raw())
        );
        assert_eq!(
            ov_close.primitives[1].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
    }

    #[test]
    fn slide_in_offset_moves_overlay_and_glyphs_together() {
        let mut toast = entry(5);
        toast.y_spring.value = 12.5;
        toast.opacity_spring.value = 1.0;
        let rect = Rect::new(900.0, 600.0, 320.0, 68.0);
        let glyph = GlyphQuad {
            rect: Rect::new(950.0, 616.0, 8.0, 12.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        };
        let output = emit_toast(11, &toast, rect, &[glyph], ControlState::default());
        let expected_card_y = rect.origin.y + 12.5;
        let ov = &output.output.overlays[0];
        assert_eq!(ov.bounds.origin.y, expected_card_y);
        assert_eq!(
            output.close.bounds.origin.y,
            expected_card_y + (rect.height() - TOAST_CLOSE_SIZE) * 0.5
        );
        let glyph_prim = ov
            .primitives
            .iter()
            .find(|p| GpuPrimitiveInstance::unpack_type(p.prim_type_and_flags).0 == PrimType::Glyph)
            .expect("glyph primitive");
        assert_eq!(glyph_prim.local_pos[0], glyph.rect.origin.x);
        assert_eq!(glyph_prim.local_pos[1], glyph.rect.origin.y + 12.5);
    }

    #[test]
    fn copyable_defaults_false_and_custom_icon_keeps_24_state_stable_shape() {
        use crate::icon_renderer::IconEmitContext;
        use unbound_icons::{FluentColorIcon, IconAtlas};

        let rect = Rect::new(900.0, 600.0, 340.0, 68.0);
        let mut default_toast = entry(20);
        assert!(!default_toast.copyable);
        default_toast.y_spring.value = 0.0;
        default_toast.opacity_spring.value = 1.0;
        let default_out = emit_toast(11, &default_toast, rect, &[], ControlState::default());
        assert!(default_out.copy.is_none());
        let default_ov = &default_out.output.overlays[0];
        assert_eq!(default_ov.icons.len(), 2);
        assert_eq!(default_ov.primitives.len(), 1); // 仅关闭按钮底板，底板/边框/阴影归 SurfaceChrome

        let copyable_toast = default_toast.clone().copyable(true);
        let copyable_out = emit_toast(11, &copyable_toast, rect, &[], ControlState::default());
        let copyable_ov = &copyable_out.output.overlays[0];
        assert_eq!(copyable_ov.icons.len(), 3);
        assert_eq!(copyable_ov.icons[2].source, IconSource::fluent(FluentIcon::Copy));

        let custom_toast = copyable_toast.with_icon(FluentColorIcon::TaskCenter);
        let mut atlas = IconAtlas::new();
        let mut counts = Vec::new();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let control = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let mut out = emit_toast(11, &custom_toast, rect, &[], control);
                        assert_eq!(out.output.overlays[0].icons.len(), 3);
                        assert_eq!(out.output.overlays[0].icons[0].options.disabled, disabled);
                        IconEmitContext::new(&mut atlas, 1.0)
                            .resolve_widget_output(&mut out.output);
                        counts.push(out.output.overlays[0].primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "Toast 24-state overlay primitive counts diverged: {counts:?}"
        );
    }

    #[test]
    fn active_selection_pauses_and_resumes_toast_expiration() {
        let mut stack = ToastStack::new();
        stack.push(ToastEntry::new(7, "Build failed", Severity::Error).with_duration(1000.0));
        assert!(!stack.paused());
        assert!(!stack.selection_active());

        assert!(stack.set_selection_active(true));
        assert!(stack.paused());
        assert!(stack.tick(2500.0, true).expired.is_empty());
        assert_eq!(stack.entry(7).unwrap().remaining_ms, 1000.0);

        assert!(stack.set_hovered(true));
        assert!(stack.set_hovered(false));
        assert!(stack.paused());
        assert!(stack.tick(2500.0, true).expired.is_empty());

        assert!(stack.set_selection_active(false));
        assert!(!stack.paused());
        assert_eq!(stack.tick(1000.0, true).expired, vec![7]);
        assert!(stack.is_empty());
    }

    #[test]
    fn toast_maps_severity_to_live_region_and_clickable_actions() {
        let mut info = ToastEntry::new(1, "Saved", Severity::Info);
        info.opacity_spring.value = 1.0;
        info.action_label = Some("Undo".to_owned());
        let info_out = emit_toast(
            10,
            &info,
            Rect::new(0.0, 0.0, 320.0, 64.0),
            &[],
            ControlState::default(),
        );
        let info_a11y = info_out.output.a11y.expect("toast a11y");
        assert_eq!(info_a11y.live, Some(Live::Polite));
        let overlay_a11y = &info_out.output.overlays[0].a11y;
        assert!(overlay_a11y.iter().any(|(_, n)| n.label == "Close"));
        assert!(overlay_a11y.iter().any(|(_, n)| n.label == "Undo"));

        let mut err = ToastEntry::new(2, "Failed", Severity::Error);
        err.opacity_spring.value = 1.0;
        let err_out = emit_toast(
            20,
            &err,
            Rect::new(0.0, 0.0, 320.0, 64.0),
            &[],
            ControlState::default(),
        );
        assert_eq!(err_out.output.a11y.expect("err a11y").live, Some(Live::Assertive));
    }
}
