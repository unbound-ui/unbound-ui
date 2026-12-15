//! 页内通知横幅（`Callout`）：归属常规文档流层的内联提示横幅（**非浮层组件**）。
//!
//! 本组件直接嵌入页面布局流中呈现标题、消息、严重级别、一键复制与关闭操作，
//! 不进入 `OverlayManager` / `OverlaySurface` / `ZBand::Popup` 浮层通道。
//! 若需要锚定弹层、引导气泡或顶层瞬态反馈，请分别选用 `Flyout` / `Popover`、`TeachingTip`
//! 或 `Toast` / `ToastHost`。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::alert::Severity;
use crate::button::BUTTON_LAYER;
use crate::copy_button::{
    NOTICE_COPY_BUTTON_SIZE, NoticeCopyState, emit_compact_copy_button,
    format_copyable_notice_text,
};
use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined, surface};
use crate::{ControlState, WidgetOutput};

/// 页内通知横幅圆角半径（`8.0dp`，普通流层卡片圆角）。
pub const CALLOUT_RADIUS: f32 = 8.0;
/// 页内通知横幅描边宽度（`1px` 微描边）。
pub const CALLOUT_BORDER_WIDTH: f32 = 1.0;
/// 页内通知横幅水平内容内边距（`16.0dp`）。
pub const CALLOUT_PADDING: f32 = 16.0;
/// 页内通知横幅关闭按钮边长（`32.0dp` 紧凑命中区）。
const CALLOUT_CLOSE_SIZE: f32 = 32.0;
/// 关闭叉号半臂长。16px 字形（`TeachingTipAlternateCloseButtonGlyphSize = 16`）在 32px
/// 按钮内取 8px 的叉号外接尺寸。
const CALLOUT_CLOSE_ARM: f32 = 4.0;
/// 左侧前置语义图标直径（逻辑像素）。
pub const CALLOUT_ICON_SIZE: f32 = 16.0;

/// 返回指定提示框节点对应的关闭按钮子命中节点键。
#[must_use]
pub const fn callout_close_node(node: u64) -> u64 {
    node ^ 0xC105E
}

/// 返回指定提示框节点对应的内置复制按钮子命中节点键。
#[must_use]
pub const fn callout_copy_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xCA11
}

/// 页内通知横幅描述符（常规文档流内联横幅，非浮层组件）。
#[derive(Clone, Debug, PartialEq)]
pub struct CalloutDesc {
    pub rect: Rect,
    pub title: String,
    pub message: String,
    pub severity: Severity,
    pub closable: bool,
    /// 是否默认显示内置一键复制按钮（默认开启）。
    pub copyable: bool,
    /// 内置复制按钮是否处于 1500ms 勾选反馈态。
    pub copied: bool,
    pub radius: f32,
}

impl CalloutDesc {
    #[must_use]
    pub fn new(rect: Rect, title: impl Into<String>, severity: Severity) -> Self {
        Self {
            rect,
            title: title.into(),
            message: String::new(),
            severity,
            closable: true,
            copyable: true,
            copied: false,
            radius: CALLOUT_RADIUS,
        }
    }

    #[must_use]
    pub fn title(title: impl Into<String>, severity: Severity) -> Self {
        Self::new(Rect::ZERO, title, severity)
    }

    #[must_use]
    pub fn message(mut self, message: impl Into<String>) -> Self {
        self.message = message.into();
        self
    }

    #[must_use]
    pub fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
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

    /// 返回点击一键复制时应写入剪贴板的整条提示框文本。
    #[must_use]
    pub fn copy_text(&self) -> String {
        format_copyable_notice_text(&self.title, &self.message)
    }

    /// 位于强调条内侧的前置语义图标矩形（按容器高度垂直居中）。
    #[must_use]
    pub fn icon_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x + 14.0,
            self.rect.origin.y + (self.rect.height() - CALLOUT_ICON_SIZE) * 0.5,
            CALLOUT_ICON_SIZE,
            CALLOUT_ICON_SIZE,
        )
    }

    /// 可关闭时的关闭按钮矩形（按容器高度垂直居中）。
    #[must_use]
    pub fn close_rect(&self) -> Option<Rect> {
        self.closable.then(|| {
            let size = CALLOUT_CLOSE_SIZE.min(self.rect.height().max(16.0));
            Rect::new(
                self.rect.origin.x + (self.rect.width() - CALLOUT_PADDING - size).max(0.0),
                self.rect.origin.y + (self.rect.height() - size) * 0.5,
                size,
                size,
            )
        })
    }

    /// 启用 `copyable` 时的内置紧凑一键复制按钮矩形（按容器高度垂直居中）。
    #[must_use]
    pub fn copy_rect(&self) -> Option<Rect> {
        self.copyable.then(|| {
            let size = NOTICE_COPY_BUTTON_SIZE.min(self.rect.height().max(16.0));
            let right_edge = match self.close_rect() {
                Some(close) => close.origin.x - 4.0,
                None => self.rect.max().x - CALLOUT_PADDING,
            };
            Rect::new(
                (right_edge - size).max(self.rect.origin.x),
                self.rect.origin.y + (self.rect.height() - size) * 0.5,
                size,
                size,
            )
        })
    }

    /// 位于图标右侧、尾部操作按钮左侧的对称文本区域。
    #[must_use]
    pub fn content_rect(&self) -> Rect {
        let left = self.icon_rect().max().x + 10.0;
        let right = if let Some(copy) = self.copy_rect() {
            copy.origin.x - 8.0
        } else if let Some(close) = self.close_rect() {
            close.origin.x - 8.0
        } else {
            self.rect.max().x - CALLOUT_PADDING
        };
        let pad_y = 12.0_f32.min((self.rect.height() * 0.25).max(0.0));
        Rect::new(
            left,
            self.rect.origin.y + pad_y,
            (right - left).max(0.0),
            (self.rect.height() - pad_y * 2.0).max(0.0),
        )
    }
}

/// 提示框状态。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CalloutState {
    pub closed: bool,
    copy: NoticeCopyState,
}

impl CalloutState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn dismiss(&mut self) {
        self.closed = true;
    }

    /// 访问内置复制按钮状态机。
    #[must_use]
    pub const fn copy_state(&self) -> &NoticeCopyState {
        &self.copy
    }

    /// 可变访问内置复制与划词选区状态机。
    pub fn copy_state_mut(&mut self) -> &mut NoticeCopyState {
        &mut self.copy
    }

    /// 当前是否存在非空划词选区。
    #[must_use]
    pub const fn has_selection(&self) -> bool {
        self.copy.has_selection()
    }

    /// 返回当前选中的文本切片；若无非空选区则返回 `None`。
    #[must_use]
    pub fn selected_text<'a>(&self, full_text: &'a str) -> Option<&'a str> {
        self.copy.selected_text(full_text)
    }

    /// 选中整条提示框文本。
    pub fn select_all(&mut self, full_text: &str) -> bool {
        self.copy.select_all(full_text)
    }

    /// 清空当前划词选区。
    pub fn clear_selection(&mut self) -> bool {
        self.copy.clear_selection()
    }

    /// 将当前非空选区文本排入剪贴板写入队列；无选区时返回 `None`。
    pub fn queue_copy_selection(&mut self, full_text: &str) -> Option<String> {
        self.copy.queue_copy_selection(full_text)
    }

    /// 当前是否处于 1500ms 已复制勾选反馈期。
    #[must_use]
    pub const fn is_copied(&self) -> bool {
        self.copy.is_copied()
    }

    /// 排队整条提示框文本复制并进入 1500ms 勾选反馈态。
    pub fn queue_copy(&mut self, payload: impl Into<String>) -> String {
        self.copy.queue_copy(payload)
    }

    /// 取出待写入系统剪贴板的挂起复制文本。
    pub fn take_pending_clipboard_copy(&mut self) -> Option<String> {
        self.copy.take_pending_clipboard_copy()
    }

    /// 推进 1500ms 勾选反馈倒计时；回落为常态时返回 `true`。
    pub fn tick(&mut self, dt_ms: u32) -> bool {
        self.copy.tick(dt_ms)
    }
}

/// 发射提示框横幅的图元与命中区域。
#[must_use]
pub fn emit_callout(
    node: u64,
    desc: &CalloutDesc,
    state: &CalloutState,
    control: ControlState,
) -> WidgetOutput {
    emit_callout_with_glyphs(node, desc, state, control, &[])
}

/// 发射带文本字形的提示框横幅图元与命中区域。
#[must_use]
pub fn emit_callout_with_glyphs(
    node: u64,
    desc: &CalloutDesc,
    state: &CalloutState,
    control: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut out = WidgetOutput::default();
    let rect = if state.closed { Rect::ZERO } else { desc.rect };
    let z = 700u16;

    // 背景取 WinUI `TeachingTipBackgroundBrush`（`SolidBackgroundFillColorTertiary`）对应的
    // 既有表面令牌，描边统一为 `SurfaceStrokeColorDefault` 的 1px 薄纱；
    // 严重级别只由左侧状态条表达（`InfoBar` 的严重级别色）。
    let (bg_token, border_token, stripe_token) = if control.disabled {
        (
            Token::CONTROL_DISABLED_BG,
            Token::CONTROL_DISABLED_BORDER,
            Token::DISABLED,
        )
    } else {
        let accent = match desc.severity {
            Severity::Info => Token::PRIMARY,
            Severity::Success => Token::SUCCESS,
            Severity::Warning => Token::WARNING,
            Severity::Error => Token::ERROR,
        };
        (Token::OVERLAY_BG, Token::CARD_BORDER, accent)
    };

    // 1. 背景表面
    out.primitives.push(surface(rect, desc.radius, bg_token, z));

    // 2. 左侧严重级别强调条
    let stripe_rect = Rect::new(rect.origin.x, rect.origin.y, 4.0, rect.height());
    out.primitives
        .push(surface(stripe_rect, 2.0, stripe_token, z + 1));

    // 3. 边框轮廓
    out.primitives.push(outlined(
        rect,
        desc.radius,
        Token::NONE,
        border_token,
        CALLOUT_BORDER_WIDTH,
        0.0,
        z + 2,
    ));

    // 4. 焦点环
    let interactive = !control.disabled && !state.closed;
    if control.focus_visible && interactive {
        out.focus_visual = Some(crate::FocusVisualSpec::standard(rect, desc.radius));
    }

    // 5. 左侧前置语义圆形图标（按容器高度垂直居中）
    if !state.closed {
        let icon_r = desc.icon_rect();
        out.primitives
            .push(surface(icon_r, icon_r.width() * 0.5, stripe_token, z + 2));
        let bx = icon_r.center().x;
        let by = icon_r.center().y;
        let mark_color = if control.disabled {
            Token::TEXT_DISABLED
        } else {
            Token::ON_PRIMARY
        };
        match desc.severity {
            Severity::Info => {
                out.primitives.push(surface(
                    Rect::new(bx - 1.0, by - 4.2, 2.0, 2.0),
                    1.0,
                    mark_color,
                    z + 3,
                ));
                curve_stroke(
                    [bx, by - 1.0],
                    [bx, by + 4.0],
                    1.5,
                    mark_color,
                    z + 3,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
            Severity::Success => {
                curve_stroke(
                    [bx - 3.5, by + 0.2],
                    [bx - 1.0, by + 2.8],
                    1.5,
                    mark_color,
                    z + 3,
                    &mut out.primitives,
                    &mut out.payloads,
                );
                curve_stroke(
                    [bx - 1.0, by + 2.8],
                    [bx + 3.8, by - 2.6],
                    1.5,
                    mark_color,
                    z + 3,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
            Severity::Warning => {
                curve_stroke(
                    [bx, by - 4.0],
                    [bx, by + 1.0],
                    1.5,
                    mark_color,
                    z + 3,
                    &mut out.primitives,
                    &mut out.payloads,
                );
                out.primitives.push(surface(
                    Rect::new(bx - 1.0, by + 2.5, 2.0, 2.0),
                    1.0,
                    mark_color,
                    z + 3,
                ));
            }
            Severity::Error => {
                curve_stroke(
                    [bx - 3.0, by - 3.0],
                    [bx + 3.0, by + 3.0],
                    1.5,
                    mark_color,
                    z + 3,
                    &mut out.primitives,
                    &mut out.payloads,
                );
                curve_stroke(
                    [bx + 3.0, by - 3.0],
                    [bx - 3.0, by + 3.0],
                    1.5,
                    mark_color,
                    z + 3,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
        }
    }

    // 6. 尾部复制按钮与关闭按钮（均按容器高度垂直居中）
    let close_node = callout_close_node(node);
    let close_rect = desc.close_rect();
    let copy_rect = desc.copy_rect();

    if let Some(copy_r) = copy_rect
        && !state.closed
    {
        emit_compact_copy_button(
            copy_r,
            z + 3,
            desc.copied || state.is_copied(),
            control,
            1.0,
            &mut out.primitives,
            &mut out.icons,
        );
    }

    if let Some(close_r) = close_rect
        && !state.closed
    {
        let cx = close_r.center().x;
        let cy = close_r.center().y;
        curve_stroke(
            [cx - CALLOUT_CLOSE_ARM, cy - CALLOUT_CLOSE_ARM],
            [cx + CALLOUT_CLOSE_ARM, cy + CALLOUT_CLOSE_ARM],
            1.5,
            Token::TEXT_SECONDARY,
            z + 3,
            &mut out.primitives,
            &mut out.payloads,
        );
        curve_stroke(
            [cx + CALLOUT_CLOSE_ARM, cy - CALLOUT_CLOSE_ARM],
            [cx - CALLOUT_CLOSE_ARM, cy + CALLOUT_CLOSE_ARM],
            1.5,
            Token::TEXT_SECONDARY,
            z + 3,
            &mut out.primitives,
            &mut out.payloads,
        );
    }
    if !label_glyphs.is_empty() && !state.closed {
        emit_glyphs(
            label_glyphs,
            Token::TEXT_PRIMARY,
            z + 3,
            &mut out.primitives,
            &mut out.payloads,
        );
    }

    if let Some(copy_r) = copy_rect
        && interactive
    {
        let copy_id = callout_copy_node(node);
        let builtin = crate::BuiltinWidgetLabels::current();
        let btn_label = if desc.copied || state.is_copied() {
            builtin.copied
        } else {
            builtin.copy
        };
        out.with_sub_control(
            copy_id,
            HitRegion::new(copy_id, BUTTON_LAYER, u32::from(z + 3), copy_r)
                .with_shape(Shape::Rounded { radii: [4.0; 4], corner_n: 2.0 })
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::Button, btn_label, copy_r).clickable(),
            true,
        );
    }

    if let Some(close_r) = close_rect
        && interactive
    {
        out.sub_hits.push(
            HitRegion::new(close_node, BUTTON_LAYER, u32::from(z + 3), close_r)
                .with_shape(Shape::Rounded { radii: [4.0; 4], corner_n: 2.0 })
                .with_cursor(CursorKind::Pointer),
        );
        out.sub_a11y.push((
            close_node,
            A11yNode::new(Role::Button, crate::BuiltinWidgetLabels::current().dismiss, close_r)
                .clickable(),
        ));
    }

    out.hit = interactive.then(|| {
        HitRegion::new(node, BUTTON_LAYER, u32::from(z), rect)
            .with_shape(Shape::Rounded {
                radii: [desc.radius; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });

    out.a11y =
        Some(A11yNode::new(Role::Alert, desc.title.clone(), rect).disabled(control.disabled));
    out.focusable = interactive;
    out
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::PointerPhase;

    #[test]
    fn icon_copy_and_close_are_vertically_centered_and_copyable_defaults_true() {
        let desc = CalloutDesc::new(
            Rect::new(16.0, 24.0, 420.0, 72.0),
            "Heads up",
            Severity::Warning,
        )
        .message("Restart to apply settings.");
        assert!(desc.copyable);
        assert_eq!(desc.copy_text(), "Heads up\nRestart to apply settings.");

        let mid_y = desc.rect.origin.y + desc.rect.height() * 0.5;
        let icon = desc.icon_rect();
        let copy = desc.copy_rect().expect("default copyable");
        let close = desc.close_rect().expect("closable");
        let content = desc.content_rect();

        assert!((icon.center().y - mid_y).abs() < 1e-3);
        assert!((copy.center().y - mid_y).abs() < 1e-3);
        assert!((close.center().y - mid_y).abs() < 1e-3);
        assert!(content.origin.x > icon.max().x);
        assert!(content.max().x <= copy.origin.x);
        assert!(copy.max().x <= close.origin.x);
        let top_pad = content.origin.y - desc.rect.origin.y;
        let bot_pad = desc.rect.max().y - content.max().y;
        assert!((top_pad - bot_pad).abs() < 1e-3);

        use unbound_icons::{FluentIcon, IconSource};

        let mut st = CalloutState::new();
        let out = emit_callout(3, &desc, &st, ControlState::default());
        assert!(out.sub_hits.iter().any(|h| h.node == callout_copy_node(3)));
        assert_eq!(out.icons.len(), 1);
        assert_eq!(out.icons[0].source, IconSource::fluent(FluentIcon::Copy));

        let queued = st.queue_copy(desc.copy_text());
        assert_eq!(queued, "Heads up\nRestart to apply settings.");
        assert!(st.is_copied());
        let copied_out = emit_callout(3, &desc, &st, ControlState::default());
        assert_eq!(copied_out.primitives.len(), out.primitives.len());
        assert_eq!(copied_out.icons.len(), 1);
        assert_eq!(
            copied_out.icons[0].source,
            IconSource::fluent(FluentIcon::Check)
        );
        assert!(st.tick(1500));
        assert!(!st.is_copied());

        let no_copy = desc.copyable(false);
        assert!(no_copy.copy_rect().is_none());
        let out_no_copy = emit_callout(3, &no_copy, &st, ControlState::default());
        assert!(!out_no_copy.sub_hits.iter().any(|h| h.node == callout_copy_node(3)));
        assert!(out_no_copy.icons.is_empty());
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = CalloutDesc::new(Rect::new(0.0, 0.0, 360.0, 64.0), "Tip", Severity::Info);
        let st = CalloutState::new();
        let mut counts = Vec::with_capacity(24);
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
                        counts.push(emit_callout(1, &desc, &st, control).primitives.len());
                    }
                }
            }
        }
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
