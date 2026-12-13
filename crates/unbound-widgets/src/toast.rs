//! 角落通知堆栈。
//!
//! Toast 与警告横幅相反：它是瞬态的、悬浮于页面之上且必须自动消失。
//! 因此堆栈持有两个无状态横幅不需要的时钟：
//!
//!
//! * 每个条目的**倒计时**——当指针停留在堆栈任意位置时暂停（阅读消息绝不应变成与计时器赛跑）；
//!
//! * 每个条目的**弹簧**——用于滑入与淡入淡出动画。
//!
//!
//! 控件保持纯函数特性：[`ToastStack::tick`] 推进时钟并返回过期的 ID，
//! [`emit_toast`] 则仅根据弹簧当前报告的值进行绘制。

use unbound_a11y::A11yNode;
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion, PORTAL_LAYER};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::alert::Severity;
use crate::copy_button::{
    NOTICE_COPY_BUTTON_SIZE, emit_compact_copy_button, format_copyable_notice_text,
};
use crate::primitive::{instance, surface};
use crate::shell::{WidgetIcon, push_widget_icon_command_with_opacity};
use crate::{ControlState, WidgetOutput};

use accesskit::{Live, Role};

/// Toast 在屏幕上停留的默认时长。
pub const TOAST_DURATION_MS: f32 = 4000.0;
/// 新 Toast 向上滑入的起始距离。
pub const TOAST_SLIDE_IN: f32 = 16.0;
/// 关闭按钮正方形尺寸。
pub const TOAST_CLOSE_SIZE: f32 = 24.0;
/// 操作按钮尺寸（高 32 对齐 WinUI 标准 `Button` 高度）。
pub const TOAST_ACTION_SIZE: (f32, f32) = (76.0, 32.0);
/// Toast 圆角半径。对齐 WinUI `ControlCornerRadius = 4`（InfoBar 的 CornerRadius）。
pub const TOAST_RADIUS: f32 = 4.0;
/// Toast 自定义图标光学尺寸。对齐 WinUI `InfoBarIconFontSize = 16`。
pub const TOAST_ICON_SIZE: f32 = 16.0;
const TOAST_SHADOW: f32 = 18.0;

/// 临界阻尼标量弹簧。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ToastSpring {
    /// 标量的临界阻尼弹簧。
    pub value: f32,
    /// 当前值。
    pub velocity: f32,
    /// 当前速度。
    pub target: f32,
}

impl ToastSpring {
    /// 弹簧趋向的静止目标值。
    #[must_use]
    pub fn new(value: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
        }
    }

    /// 在 `value` 处静止的弹簧。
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

    /// 推进弹簧步进；返回数值是否发生了移动。
    #[must_use]
    pub fn settled(&self) -> bool {
        (self.target - self.value).abs() < 0.001 && self.velocity.abs() < 0.01
    }
}

/// 弹簧是否已静止在目标值上。
#[derive(Clone, Debug, PartialEq)]
pub struct ToastEntry {
    /// 堆栈中的单条通知。
    pub id: u64,
    /// 稳定标识。
    pub title: String,
    /// 标题。
    pub message: String,
    /// 正文文本。
    pub severity: Severity,
    /// 严重级别分类。
    pub icon: WidgetIcon,
    /// 可选自定义统一图标；非 [`WidgetIcon::None`] 时在内容左侧渲染自定义图标并替代默认严重级别几何符号。
    pub duration_ms: f32,
    /// 总生命周期；`0.0` 表示常驻不自动消失。
    pub remaining_ms: f32,
    /// 剩余生命周期。
    pub action_label: Option<String>,
    /// 可选的操作按钮标签。
    pub copyable: bool,
    /// 是否默认显示内置一键复制按钮（默认开启）。
    pub copied: bool,
    /// 内置复制按钮是否处于 1500ms 勾选反馈态。
    pub y_spring: ToastSpring,
    /// 滑入偏移量。
    pub opacity_spring: ToastSpring,
}

impl ToastEntry {
    /// 淡入淡出不透明度。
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
            copyable: true,
            copied: false,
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
        }
    }

    /// 附加自定义统一图标（非 [`WidgetIcon::None`] 时替代默认严重级别几何符号）。
    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<WidgetIcon>) -> Self {
        self.icon = icon.into();
        self
    }

    /// 创建从下方淡入的 Toast。
    #[must_use]
    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = message.into();
        self
    }

    /// 附加正文文本。
    #[must_use]
    pub fn with_action(mut self, label: impl Into<String>) -> Self {
        self.action_label = Some(label.into());
        self
    }

    /// 附加操作按钮。
    #[must_use]
    pub fn with_duration(mut self, duration_ms: f32) -> Self {
        self.duration_ms = duration_ms.max(0.0);
        self.remaining_ms = self.duration_ms;
        self
    }

    /// 设置显式生命周期。
    #[must_use]
    pub fn persistent(mut self) -> Self {
        self.duration_ms = 0.0;
        self.remaining_ms = 0.0;
        self
    }

    /// 创建永不自动过期的常驻 Toast。
    #[must_use]
    pub fn is_persistent(&self) -> bool {
        self.duration_ms <= 0.0
    }

    /// 该 Toast 是否忽略倒计时。
    #[must_use]
    pub fn progress(&self) -> f32 {
        if self.is_persistent() {
            return 0.0;
        }
        (1.0 - self.remaining_ms / self.duration_ms).clamp(0.0, 1.0)
    }

    /// 生命周期已流逝的比例（`0.0..=1.0`）。
    pub fn tick(&mut self, dt_ms: f32) -> bool {
        if self.is_persistent() || dt_ms <= 0.0 {
            return false;
        }
        self.remaining_ms = (self.remaining_ms - dt_ms).max(0.0);
        self.remaining_ms <= 0.0
    }

    /// 配置是否显示内置一键复制按钮（默认 `true`）。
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

    /// 操作按钮矩形（当 Toast 带有操作标签时）。
    #[must_use]
    pub fn action_rect(&self, rect: Rect) -> Option<Rect> {
        self.action_label.as_ref().map(|_| {
            Rect::new(
                rect.max().x - 8.0 - TOAST_ACTION_SIZE.0,
                rect.max().y - 8.0 - TOAST_ACTION_SIZE.1,
                TOAST_ACTION_SIZE.0,
                TOAST_ACTION_SIZE.1,
            )
        })
    }

    /// 自定义图标正方形区域（位于卡片左侧内边距处，按容器高度垂直居中）。
    #[must_use]
    pub fn icon_rect(&self, rect: Rect) -> Rect {
        Rect::new(
            rect.origin.x + 16.0,
            rect.origin.y + (rect.height() - TOAST_ICON_SIZE) * 0.5,
            TOAST_ICON_SIZE,
            TOAST_ICON_SIZE,
        )
    }

    /// 文本区域矩形（位于强调条/图标右侧且避开尾部操作按钮，上下内边距对称）。
    #[must_use]
    pub fn content_rect(&self, rect: Rect) -> Rect {
        let left = if self.icon != WidgetIcon::None {
            rect.origin.x + 16.0 + TOAST_ICON_SIZE + 10.0
        } else {
            rect.origin.x + 16.0
        };
        let right = match self.copy_rect(rect) {
            Some(copy) => copy.origin.x - 8.0,
            None => self.close_rect(rect).origin.x - 6.0,
        };
        let pad_y = 12.0_f32.min((rect.height() * 0.25).max(0.0));
        Rect::new(
            left,
            rect.origin.y + pad_y,
            (right - left).max(0.0),
            (rect.size.y - pad_y * 2.0).max(0.0),
        )
    }
}

/// 文本区域矩形（位于强调条内侧且避开按钮）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToastTick {
    /// 单次 [`ToastStack::tick`] 的输出结果。
    pub expired: Vec<u64>,
    /// 已过期并被移除的 ID 列表。
    pub animating: bool,
}

/// 是否仍有弹簧处于运动状态。
#[derive(Clone, Debug, Default)]
pub struct ToastStack {
    entries: Vec<ToastEntry>,
    hovered: bool,
    selection_active: bool,
}

impl ToastStack {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 通知堆栈。
    pub fn push(&mut self, entry: ToastEntry) {
        self.entries.push(entry);
    }

    /// 追加一条 Toast。
    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.id != id);
        before != self.entries.len()
    }

    /// 按 ID 移除一条 Toast。
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 清空所有 Toast。
    #[must_use]
    pub fn entries(&self) -> &[ToastEntry] {
        &self.entries
    }

    /// 按最旧优先顺序遍历条目。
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

    /// 将所有时钟推进 `dt_ms` 毫秒，并在未暂停时丢弃过期的 Toast。
    pub fn tick(&mut self, dt_ms: f32) -> ToastTick {
        let dt = dt_ms.max(0.0);
        let dt_s = dt / 1000.0;
        let mut animating = false;
        for entry in &mut self.entries {
            if entry.y_spring.step(dt_s) {
                animating = true;
            }
            if entry.opacity_spring.step(dt_s) {
                animating = true;
            }
            if !entry.y_spring.settled() || !entry.opacity_spring.settled() {
                animating = true;
            }
        }
        let mut expired = Vec::new();
        if !self.paused() {
            for entry in &mut self.entries {
                if entry.tick(dt) {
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

/// 将所有时钟推进 `dt_ms` 毫秒，并丢弃过期的 Toast。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToastLayout {
    /// 等尺寸 Toast 堆栈的布局位置。
    pub viewport: Rect,
    /// 堆栈保持在内的视口矩形。
    pub width: f32,
    /// Toast 宽度。
    pub height: f32,
    /// Toast 高度。
    pub gap: f32,
    /// 两条 Toast 之间的垂直间距。
    pub margin: f32,
}

impl ToastLayout {
    /// 距离视口角落的边距。
    #[must_use]
    pub fn new(viewport: Rect, width: f32, height: f32) -> Self {
        Self {
            viewport,
            width,
            height,
            gap: 8.0,
            margin: 16.0,
        }
    }

    /// 创建右下角堆栈布局。
    /// 第 `index` 个槽位的矩形（索引 `0` 为最新 Toast，最靠近角落）。
    #[must_use]
    pub fn slot(&self, index: usize) -> Rect {
        let x = (self.viewport.max().x - self.margin - self.width).max(self.viewport.origin.x);
        let y = self.viewport.max().y
            - self.margin
            - self.height
            - index as f32 * (self.height + self.gap);
        Rect::new(x, y.max(self.viewport.origin.y), self.width, self.height)
    }

    /// `count` 条 Toast 的总包围盒。
    #[must_use]
    pub fn stack_rect(&self, count: usize) -> Rect {
        if count == 0 {
            return Rect::new(
                self.viewport.max().x - self.margin,
                self.viewport.max().y - self.margin,
                0.0,
                0.0,
            );
        }
        let first = self.slot(0);
        let last = self.slot(count - 1);
        Rect::new(
            first.origin.x,
            last.origin.y,
            first.size.x,
            (first.max().y - last.origin.y).max(0.0),
        )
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
    /// 主体部分：背景、强调条、字形与关闭叉号。
    pub output: WidgetOutput,
    /// 关闭按钮。
    pub close: HitRegion,
    /// 操作按钮（若有）。
    pub action: Option<HitRegion>,
    /// 内置复制按钮（当 `copyable == true` 时存在）。
    pub copy: Option<HitRegion>,
}

/// 输出 Toast 卡片及其命中区域。
#[must_use]
pub fn emit_toast(
    node: u64,
    entry: &ToastEntry,
    rect: Rect,
    toast_glyphs: &[GlyphQuad],
    control: ControlState,
) -> ToastOutput {
    let opacity = entry.opacity_spring.value.clamp(0.0, 1.0);
    let offset_y = entry.y_spring.value;
    let rect = Rect::new(
        rect.origin.x,
        rect.origin.y + offset_y,
        rect.size.x,
        rect.size.y,
    );
    let accent = entry.severity.accent();

    let mut payloads = Vec::with_capacity(2 + toast_glyphs.len());
    let mut primitives_raw = vec![
        instance(
            rect,
            [TOAST_RADIUS; 4],
            Token::NONE,
            Token::NONE,
            0.0,
            TOAST_SHADOW,
            PrimType::Shadow,
            SubElement::Shadow,
            560,
        ),
        surface(rect, TOAST_RADIUS, Token::OVERLAY_BG, 560),
        instance(
            rect,
            [TOAST_RADIUS; 4],
            Token::NONE,
            Token::OUTLINE,
            1.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Border,
            560,
        ),
    ];
    if entry.icon == WidgetIcon::None {
        primitives_raw.push(surface(
            // 左侧状态条 4px，与 InfoBar 的严重级别状态条一致。
            Rect::new(rect.origin.x, rect.origin.y, 4.0, rect.size.y),
            2.0,
            accent,
            561,
        ));
    }

    let close = entry.close_rect(rect);
    let inset = 7.0;
    stroke(
        (close.origin.x + inset, close.origin.y + inset),
        (close.max().x - inset, close.max().y - inset),
        1.5,
        Token::TEXT_SECONDARY,
        562,
        &mut primitives_raw,
        &mut payloads,
    );
    stroke(
        (close.max().x - inset, close.origin.y + inset),
        (close.origin.x + inset, close.max().y - inset),
        1.5,
        Token::TEXT_SECONDARY,
        562,
        &mut primitives_raw,
        &mut payloads,
    );

    let mut glyph_primitives = Vec::with_capacity(toast_glyphs.len());
    if offset_y.abs() <= f32::EPSILON {
        crate::primitive::glyphs(
            toast_glyphs,
            Token::TEXT_PRIMARY,
            562,
            &mut glyph_primitives,
            &mut payloads,
        );
    } else {
        // 滑入动画期间卡片整体按 `offset_y` 垂直平移，外部基于原始 `rect` 排版的字形需同步偏移。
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
            Token::TEXT_PRIMARY,
            562,
            &mut glyph_primitives,
            &mut payloads,
        );
    }

    let copy = entry.copy_rect(rect);
    if let Some(copy_r) = copy {
        emit_compact_copy_button(
            copy_r,
            562,
            entry.copied,
            control,
            1.0,
            &mut primitives_raw,
            &mut payloads,
        );
    }

    let action = entry.action_rect(rect);
    if let Some(action) = action {
        // 操作按钮圆角对齐 WinUI `ControlCornerRadius = 4`。
        primitives_raw.push(surface(action, 4.0, Token::PRIMARY_SOFT, 561));
    }

    let effective_opacity = opacity * if control.disabled { 0.6 } else { 1.0 };
    let mut icons = Vec::new();
    if entry.icon != WidgetIcon::None {
        push_widget_icon_command_with_opacity(
            &entry.icon,
            entry.icon_rect(rect),
            TOAST_ICON_SIZE,
            if control.disabled {
                Token::TEXT_DISABLED
            } else {
                accent
            },
            opacity,
            control.disabled,
            562,
            &mut icons,
        );
    }

    primitives_raw.extend(glyph_primitives);
    for primitive in &mut primitives_raw {
        primitive.z_and_opacity =
            GpuPrimitiveInstance::pack_z_opacity(primitive.depth_u16(), effective_opacity);
    }

    let live = match entry.severity {
        Severity::Error | Severity::Warning => Live::Assertive,
        Severity::Info | Severity::Success => Live::Polite,
    };
    let a11y_label = if entry.title.is_empty() {
        entry.severity.label().to_owned()
    } else {
        entry.title.clone()
    };
    let a11y = A11yNode::new(Role::Alert, a11y_label, rect)
        .with_description(entry.message.clone())
        .with_value(entry.severity.label())
        .with_live(live);

    let close_hit = HitRegion::new(toast_close_node(node), PORTAL_LAYER, 562, close)
        .with_cursor(CursorKind::Pointer);
    let action_hit = action.map(|action| {
        HitRegion::new(toast_action_node(node), PORTAL_LAYER, 562, action)
            .with_cursor(CursorKind::Pointer)
    });
    let copy_hit = copy.map(|copy_r| {
        HitRegion::new(toast_copy_node(node), PORTAL_LAYER, 562, copy_r)
            .with_cursor(CursorKind::Pointer)
    });
    let mut sub_hits = smallvec::SmallVec::new();
    let mut sub_a11y = smallvec::SmallVec::new();
    sub_hits.push(close_hit.clone());
    sub_a11y.push((
        toast_close_node(node),
        A11yNode::new(Role::Button, "Dismiss", close_hit.bounds).clickable(),
    ));
    if let Some(ref action_hit) = action_hit {
        sub_hits.push(action_hit.clone());
        let action_label = entry
            .action_label
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("Action");
        sub_a11y.push((
            toast_action_node(node),
            A11yNode::new(Role::Button, action_label, action_hit.bounds).clickable(),
        ));
    }
    if let Some(ref copy_hit) = copy_hit {
        sub_hits.push(copy_hit.clone());
        let btn_label = if entry.copied { "Copied" } else { "Copy" };
        sub_a11y.push((
            toast_copy_node(node),
            A11yNode::new(Role::Button, btn_label, copy_hit.bounds).clickable(),
        ));
    }

    ToastOutput {
        output: WidgetOutput {
            primitives: primitives_raw,
            payloads,
            icons,
            // 主体命中区域用于在指针停留在堆栈上时暂停倒计时。
            //
            hit: Some(
                HitRegion::new(node, PORTAL_LAYER, 560, rect).with_cursor(CursorKind::Default),
            ),
            sub_hits,
            a11y: Some(a11y),
            sub_a11y,
            focusable: false,
            ..Default::default()
        },
        close: close_hit,
        action: action_hit,
        copy: copy_hit,
    }
}

/// 编码为退化二次曲线的直线描边。
#[allow(clippy::too_many_arguments)]
fn stroke(
    from: (f32, f32),
    to: (f32, f32),
    width: f32,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let pad = (width * 0.5 + 1.5).ceil();
    let origin = Rect::new(
        from.0.min(to.0) - pad,
        from.1.min(to.1) - pad,
        (from.0 - to.0).abs() + pad * 2.0,
        (from.1 - to.1).abs() + pad * 2.0,
    );
    let payload_idx = payloads.len() as u32;
    payloads.push(GpuPayload::curve(
        [from.0 - origin.origin.x, from.1 - origin.origin.y],
        [
            (from.0 + to.0) * 0.5 - origin.origin.x,
            (from.1 + to.1) * 0.5 - origin.origin.y,
        ],
        [to.0 - origin.origin.x, to.1 - origin.origin.y],
        width,
    ));
    let mut primitive = instance(
        origin,
        [0.0; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Curve,
        SubElement::Content,
        z,
    );
    // 每条关闭线描边拥有独立的载荷槽位；索引随实例传递，使两条曲线不会互相覆盖。
    //
    primitive.extra_payload_idx = payload_idx;
    primitives.push(primitive);
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn the_countdown_expires_and_drops_the_toast() {
        let mut stack = ToastStack::new();
        stack.push(entry(7).with_duration(100.0));
        assert!(stack.tick(60.0).expired.is_empty());
        assert_eq!(stack.tick(60.0).expired, vec![7]);
        assert!(stack.is_empty());
    }

    #[test]
    fn hovering_the_stack_pauses_every_countdown() {
        let mut stack = ToastStack::new();
        stack.push(entry(7).with_duration(100.0));
        assert!(stack.set_hovered(true));
        assert!(stack.paused());
        assert!(stack.tick(500.0).expired.is_empty());
        assert_eq!(stack.entry(7).unwrap().remaining_ms, 100.0);
        stack.set_hovered(false);
        assert_eq!(stack.tick(500.0).expired, vec![7]);
    }

    #[test]
    fn a_persistent_toast_never_expires() {
        let mut stack = ToastStack::new();
        stack.push(entry(3).persistent());
        assert!(stack.tick(60_000.0).expired.is_empty());
        assert!(stack.entry(3).unwrap().is_persistent());
    }

    #[test]
    fn the_spring_settles_on_its_target() {
        let mut spring = ToastSpring::new(16.0);
        spring.target = 0.0;
        for _ in 0..240 {
            spring.step(1.0 / 60.0);
        }
        assert!(spring.settled());
        assert_eq!(spring.value, 0.0);
        assert_eq!(spring.velocity, 0.0);
    }

    #[test]
    fn the_slots_stack_upward_inside_the_viewport() {
        let layout = ToastLayout::new(Rect::new(0.0, 0.0, 1280.0, 720.0), 320.0, 64.0);
        let first = layout.slot(0);
        let second = layout.slot(1);
        assert!(second.origin.y < first.origin.y);
        assert_eq!(first.max().x, 1280.0 - 16.0);
        assert_eq!(first.max().y, 720.0 - 16.0);
        let bounds = layout.stack_rect(3);
        assert!(Rect::new(0.0, 0.0, 1280.0, 720.0).contains_rect(&bounds));
    }

    #[test]
    fn the_toast_reports_its_severity_and_buttons() {
        let mut toast = entry(4).with_action("Undo");
        toast.y_spring.value = 0.0;
        let rect = Rect::new(900.0, 600.0, 320.0, 64.0);
        let output = emit_toast(11, &toast, rect, &[], ControlState::default());
        assert_eq!(output.close.bounds, toast.close_rect(rect));
        assert_eq!(
            output.action.unwrap().bounds,
            toast.action_rect(rect).unwrap()
        );
        let a11y = output.output.a11y.expect("toast");
        assert_eq!(a11y.role, Role::Alert);
        assert_eq!(a11y.value, "Success");
        assert!(!output.output.primitives.is_empty());
    }

    #[test]
    fn the_fade_applies_to_every_primitive() {
        let toast = entry(4);
        let rect = Rect::new(0.0, 0.0, 320.0, 64.0);
        let mut faded = toast.clone();
        faded.opacity_spring.value = 0.5;
        let output = emit_toast(11, &faded, rect, &[], ControlState::default());
        for primitive in &output.output.primitives {
            // UNORM16 舍入会将 0.5 推高至约 0.50001。
            assert!(primitive.opacity() <= 0.501);
        }
    }

    #[test]
    fn sub_hits_expose_close_and_action_above_body() {
        let mut toast = entry(4);
        toast.y_spring.value = 0.0;
        let rect = Rect::new(900.0, 600.0, 320.0, 64.0);
        let without_action = emit_toast(11, &toast, rect, &[], ControlState::default());
        let body_hit = without_action.output.hit.as_ref().expect("body hit");
        assert_eq!(body_hit.layer, PORTAL_LAYER);
        assert_eq!(without_action.output.sub_hits.len(), 2);
        let close_sub = &without_action.output.sub_hits[0];
        assert_eq!(close_sub, &without_action.close);
        assert_eq!(close_sub.node, toast_close_node(11));
        assert_eq!(close_sub.layer, PORTAL_LAYER);
        assert!(close_sub.z > body_hit.z);
        assert_eq!(close_sub.bounds.size.x, TOAST_CLOSE_SIZE);
        assert_eq!(close_sub.bounds.size.y, TOAST_CLOSE_SIZE);

        let with_action = emit_toast(
            11,
            &toast.with_action("Undo"),
            rect,
            &[],
            ControlState::default(),
        );
        let action_hit = with_action.action.as_ref().expect("action hit");
        assert_eq!(with_action.output.sub_hits.len(), 3);
        assert_eq!(&with_action.output.sub_hits[0], &with_action.close);
        assert_eq!(&with_action.output.sub_hits[1], action_hit);
        assert_eq!(
            &with_action.output.sub_hits[2],
            with_action.copy.as_ref().expect("copy hit")
        );
        assert_eq!(action_hit.node, toast_action_node(11));
        assert_eq!(action_hit.layer, PORTAL_LAYER);
        assert!(action_hit.z > body_hit.z);
    }

    #[test]
    fn slide_in_offset_moves_card_and_glyphs_together() {
        let mut toast = entry(5);
        toast.y_spring.value = 12.5;
        toast.opacity_spring.value = 1.0;
        let rect = Rect::new(900.0, 600.0, 320.0, 64.0);
        let glyph = GlyphQuad {
            rect: Rect::new(920.0, 616.0, 8.0, 12.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        };
        let output = emit_toast(11, &toast, rect, &[glyph], ControlState::default());
        let expected_card_y = rect.origin.y + 12.5;
        assert_eq!(output.output.primitives[1].local_pos[1], expected_card_y);
        assert_eq!(
            output
                .output
                .hit
                .as_ref()
                .expect("body hit")
                .bounds
                .origin
                .y,
            expected_card_y
        );
        assert_eq!(output.close.bounds.origin.y, expected_card_y + (rect.height() - TOAST_CLOSE_SIZE) * 0.5);
        let glyph_prim = output
            .output
            .primitives
            .iter()
            .find(|p| GpuPrimitiveInstance::unpack_type(p.prim_type_and_flags).0 == PrimType::Glyph)
            .expect("glyph primitive");
        assert_eq!(glyph_prim.local_pos[0], glyph.rect.origin.x);
        assert_eq!(glyph_prim.local_pos[1], glyph.rect.origin.y + 12.5);
    }

    #[test]
    fn custom_widget_icon_replaces_default_severity_bar_and_keeps_24_state_stable_shape() {
        use crate::icon_renderer::IconEmitContext;
        use unbound_icons::{FluentColorIcon, IconAtlas};

        let rect = Rect::new(900.0, 600.0, 320.0, 64.0);
        let mut default_toast = entry(20);
        default_toast.y_spring.value = 0.0;
        default_toast.opacity_spring.value = 1.0;
        let default_out = emit_toast(11, &default_toast, rect, &[], ControlState::default());
        assert!(default_out.output.icons.is_empty());
        // 默认：阴影 + 背景 + 边框 + 左侧 4px 严重级别条 + 2 条关闭线 + 3 个复制按钮图元 = 9。
        assert_eq!(default_out.output.primitives.len(), 9);

        let custom_toast = default_toast.with_icon(FluentColorIcon::TaskCenter);
        assert!(custom_toast.content_rect(rect).origin.x > custom_toast.icon_rect(rect).max().x);

        let mut atlas = IconAtlas::new();
        let mut counts = Vec::new();
        for phase in [
            crate::PointerPhase::Idle,
            crate::PointerPhase::Hovered,
            crate::PointerPhase::Pressed,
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
                        // 显式图标替代默认左侧严重级别条：阴影 + 背景 + 边框 + 2 条关闭线 + 3 个复制按钮图元 = 8。
                        assert_eq!(out.output.primitives.len(), 8);
                        assert_eq!(out.output.icons.len(), 1);
                        assert_eq!(out.output.icons[0].rect, custom_toast.icon_rect(rect));
                        assert_eq!(out.output.icons[0].options.disabled, disabled);
                        IconEmitContext::new(&mut atlas, 1.0)
                            .resolve_widget_output(&mut out.output);
                        counts.push(out.output.primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "Toast custom icon 24-state primitive counts diverged: {counts:?}"
        );
        assert_eq!(counts[0], 9);
    }

    #[test]
    fn icon_copy_and_close_are_vertically_centered_and_copyable_defaults_true() {
        let mut toast = entry(99);
        toast.y_spring.value = 0.0;
        let rect = Rect::new(880.0, 560.0, 340.0, 72.0);
        assert!(toast.copyable);
        assert_eq!(toast.copy_text(), "Saved\nAll changes stored.");

        let mid_y = rect.origin.y + rect.height() * 0.5;
        let icon = toast.icon_rect(rect);
        let copy = toast.copy_rect(rect).expect("default copyable");
        let close = toast.close_rect(rect);
        let content = toast.content_rect(rect);

        assert!((icon.center().y - mid_y).abs() < 1e-3);
        assert!((copy.center().y - mid_y).abs() < 1e-3);
        assert!((close.center().y - mid_y).abs() < 1e-3);
        assert!(content.max().x <= copy.origin.x);
        assert!(copy.max().x <= close.origin.x);
        let top_pad = content.origin.y - rect.origin.y;
        let bot_pad = rect.max().y - content.max().y;
        assert!((top_pad - bot_pad).abs() < 1e-3);

        let no_copy = toast.clone().copyable(false);
        assert!(no_copy.copy_rect(rect).is_none());
        let out = emit_toast(11, &no_copy, rect, &[], ControlState::default());
        assert!(out.copy.is_none());
    }

    #[test]
    fn active_selection_pauses_and_resumes_toast_expiration() {
        let mut stack = ToastStack::new();
        stack.push(ToastEntry::new(7, "Build failed", Severity::Error).with_duration(1000.0));
        assert!(!stack.paused());
        assert!(!stack.selection_active());

        // 存在活跃非空文本选区时暂停自动过期。
        assert!(stack.set_selection_active(true));
        assert!(stack.paused());
        let tick = stack.tick(2500.0);
        assert!(tick.expired.is_empty());
        assert_eq!(stack.entry(7).unwrap().remaining_ms, 1000.0);

        // 同时叠加悬停并退出悬停，只要选区仍在则保持暂停。
        assert!(stack.set_hovered(true));
        assert!(stack.set_hovered(false));
        assert!(stack.paused());
        let tick = stack.tick(2500.0);
        assert!(tick.expired.is_empty());

        // 选区清空且未悬停后恢复正常倒计时并过期移除。
        assert!(stack.set_selection_active(false));
        assert!(!stack.paused());
        let tick = stack.tick(1000.0);
        assert_eq!(tick.expired, vec![7]);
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
        assert!(info_out.output.sub_a11y.iter().any(|(_, n)| n.label == "Dismiss"));
        assert!(info_out.output.sub_a11y.iter().any(|(_, n)| n.label == "Undo"));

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
