//! 角落可堆叠通知卡片（`Growl`）。
//!
//! # 历史双轨组件（已弃用，推荐迁移至 `Toast` / `ToastHost`）
//!
//! 本模块为早期与 `Toast` 双轨并行的角落通知卡片，未接入 `OverlaySurface::toast` 与
//! `SurfaceChrome::overlay` 统一材质通道，仅保留用于历史展台与既有提示家族兼容测试。
//! 新代码请统一使用 `Toast` / `ToastHost` 托管通知通道。

use accesskit::{Live, Role};
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::copy_button::{
    NOTICE_COPY_BUTTON_SIZE, emit_compact_copy_button, format_copyable_notice_text,
};
use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 通知卡片外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const CARD_RADIUS: f32 = 8.0;
/// 严重度色条与关闭按钮圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const INNER_RADIUS: f32 = 4.0;
/// 左侧严重度色条宽度（逻辑像素）。
const SEVERITY_BAR_WIDTH: f32 = 4.0;
/// 关闭按钮槽位尺寸（逻辑像素）。
const CLOSE_SIZE: f32 = 20.0;
/// 标题字号（逻辑像素）。
const TITLE_FONT_SIZE: f32 = 13.0;
/// 正文字号（逻辑像素）。
const BODY_FONT_SIZE: f32 = 12.0;
/// 前置语义图标直径（逻辑像素）。
const GROWL_ICON_SIZE: f32 = 16.0;

/// 返回指定 Growl 通知卡片对应的关闭按钮子命中节点键。
#[must_use]
pub const fn growl_close_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x6001
}

/// 返回指定 Growl 通知卡片对应的内置复制按钮子命中节点键。
#[must_use]
pub const fn growl_copy_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x6002
}

/// 通知卡片严重度语义级别。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GrowlSeverity {
    /// 常规信息提示。
    #[default]
    Info,
    /// 成功完成反馈。
    Success,
    /// 警告提醒。
    Warning,
    /// 错误告警。
    Error,
}

impl GrowlSeverity {
    /// 映射到对应的主题强调色令牌。
    #[must_use]
    pub const fn accent_token(self) -> Token {
        match self {
            Self::Info => Token::PRIMARY,
            Self::Success => Token::SUCCESS,
            Self::Warning => Token::WARNING,
            Self::Error => Token::ERROR,
        }
    }
}

/// 角落可堆叠通知卡片描述符（历史双轨组件，已弃用；新代码请改用 `Toast` / `ToastHost`）。
#[derive(Clone, Debug, PartialEq)]
pub struct GrowlDesc {
    /// 卡片外框矩形。
    pub rect: Rect,
    /// 通知严重度级别。
    pub severity: GrowlSeverity,
    /// 通知主标题。
    pub title: String,
    /// 通知正文内容。
    pub message: String,
    /// 无障碍名称。
    pub label: String,
    /// 是否默认显示内置一键复制按钮（默认开启）。
    pub copyable: bool,
    /// 内置复制按钮是否处于 1500ms 勾选反馈态。
    pub copied: bool,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl GrowlDesc {
    /// 创建角落通知卡片描述符。
    #[must_use]
    pub fn new(
        rect: Rect,
        severity: GrowlSeverity,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            rect,
            severity,
            title: title.into(),
            message: message.into(),
            label: "Growl".to_owned(),
            copyable: true,
            copied: false,
            z: 710.0,
        }
    }

    /// 设置基础绘制顺序键（已弃用，请改用 `Toast` / `ToastHost` 托管浮层通道）。
    #[deprecated(
        note = "Legacy duplicate notification card; prefer Toast and ToastHost instead."
    )]
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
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

    /// 返回点击一键复制时应写入剪贴板的整条通知文本。
    #[must_use]
    pub fn copy_text(&self) -> String {
        format_copyable_notice_text(&self.title, &self.message)
    }

    /// 位于左侧严重度色条内侧的前置语义图标矩形（按容器高度垂直居中）。
    #[must_use]
    pub fn icon_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x + 14.0,
            self.rect.origin.y + (self.rect.height() - GROWL_ICON_SIZE) * 0.5,
            GROWL_ICON_SIZE,
            GROWL_ICON_SIZE,
        )
    }

    /// 右侧关闭按钮矩形（按容器高度垂直居中）。
    #[must_use]
    pub fn close_rect(&self) -> Rect {
        let size = CLOSE_SIZE.min(self.rect.height().max(16.0));
        Rect::new(
            (self.rect.origin.x + self.rect.width() - size - 8.0).max(self.rect.origin.x),
            self.rect.origin.y + (self.rect.height() - size) * 0.5,
            size,
            size,
        )
    }

    /// 启用 `copyable` 时的内置紧凑一键复制按钮矩形（按容器高度垂直居中）。
    #[must_use]
    pub fn copy_rect(&self) -> Option<Rect> {
        self.copyable.then(|| {
            let size = NOTICE_COPY_BUTTON_SIZE.min(self.rect.height().max(16.0));
            let close = self.close_rect();
            Rect::new(
                (close.origin.x - 4.0 - size).max(self.rect.origin.x),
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
        let right = match self.copy_rect() {
            Some(copy) => copy.origin.x - 8.0,
            None => self.close_rect().origin.x - 8.0,
        };
        let pad_y = 12.0_f32.min((self.rect.height() * 0.25).max(0.0));
        Rect::new(
            left,
            self.rect.origin.y + pad_y,
            (right - left).max(0.0),
            (self.rect.height() - pad_y * 2.0).max(0.0),
        )
    }

    /// 与 DevWinUI `Growl` 对齐的默认样例描述符（`"Build Succeeded"` / `"0 warnings"`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, GrowlSeverity::Success, "Build Succeeded", "0 warnings")
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射角落通知卡片图元（不含文本字形塑形；历史双轨组件，已弃用，新代码请改用 `Toast` / `ToastHost`）。
#[must_use]
pub fn emit_growl(node: u64, desc: &GrowlDesc, state: ControlState) -> WidgetOutput {
    emit_growl_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射角落通知卡片图元，并通过外部字形塑形回调绘制标题与正文（历史双轨组件，已弃用；新代码请改用 `Toast` / `ToastHost`）。
#[must_use]
pub fn emit_growl_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &GrowlDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let card_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::OVERLAY_BG
    };
    let card_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let severity_color = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else {
        desc.severity.accent_token()
    };
    let close_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let title_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let body_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let mut primitives = Vec::with_capacity(6);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        CARD_RADIUS,
        card_bg,
        card_border,
        1.0,
        4.0,
        base_z,
    ));

    let layer_z = base_z.saturating_add(1);
    let glyph_z = base_z.saturating_add(2);

    // 左侧严重度状态色条。
    let bar_rect = Rect::new(
        desc.rect.origin.x + 6.0,
        desc.rect.origin.y + 8.0,
        SEVERITY_BAR_WIDTH,
        (desc.rect.height() - 16.0).max(0.0),
    );
    primitives.push(surface(bar_rect, INNER_RADIUS, severity_color, layer_z));

    // 左侧前置语义圆形图标（按容器高度垂直居中）。
    let icon_rect = desc.icon_rect();
    primitives.push(surface(
        icon_rect,
        icon_rect.width() * 0.5,
        severity_color,
        layer_z,
    ));
    let bx = icon_rect.center().x;
    let by = icon_rect.center().y;
    let icon_mark_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::ON_PRIMARY
    };
    match desc.severity {
        GrowlSeverity::Info => {
            primitives.push(surface(
                Rect::new(bx - 1.0, by - 4.2, 2.0, 2.0),
                1.0,
                icon_mark_color,
                glyph_z,
            ));
            curve_stroke(
                [bx, by - 1.0],
                [bx, by + 4.0],
                1.5,
                icon_mark_color,
                glyph_z,
                &mut primitives,
                &mut payloads,
            );
        }
        GrowlSeverity::Success => {
            curve_stroke(
                [bx - 3.5, by + 0.2],
                [bx - 1.0, by + 2.8],
                1.5,
                icon_mark_color,
                glyph_z,
                &mut primitives,
                &mut payloads,
            );
            curve_stroke(
                [bx - 1.0, by + 2.8],
                [bx + 3.8, by - 2.6],
                1.5,
                icon_mark_color,
                glyph_z,
                &mut primitives,
                &mut payloads,
            );
        }
        GrowlSeverity::Warning => {
            curve_stroke(
                [bx, by - 4.0],
                [bx, by + 1.0],
                1.5,
                icon_mark_color,
                glyph_z,
                &mut primitives,
                &mut payloads,
            );
            primitives.push(surface(
                Rect::new(bx - 1.0, by + 2.5, 2.0, 2.0),
                1.0,
                icon_mark_color,
                glyph_z,
            ));
        }
        GrowlSeverity::Error => {
            curve_stroke(
                [bx - 3.0, by - 3.0],
                [bx + 3.0, by + 3.0],
                1.5,
                icon_mark_color,
                glyph_z,
                &mut primitives,
                &mut payloads,
            );
            curve_stroke(
                [bx + 3.0, by - 3.0],
                [bx - 3.0, by + 3.0],
                1.5,
                icon_mark_color,
                glyph_z,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    // 尾部复制按钮与关闭按钮（均按容器高度垂直居中）。
    let mut icons = Vec::new();
    let copy_rect = desc.copy_rect();
    if let Some(copy_r) = copy_rect {
        emit_compact_copy_button(
            copy_r,
            layer_z,
            desc.copied,
            state,
            1.0,
            &mut primitives,
            &mut icons,
        );
    }

    let close_rect = desc.close_rect();
    primitives.push(outlined(
        close_rect,
        INNER_RADIUS,
        close_bg,
        card_border,
        1.0,
        0.0,
        layer_z,
    ));
    let cx = close_rect.origin.x + close_rect.width() * 0.5;
    let cy = close_rect.origin.y + close_rect.height() * 0.5;
    curve_stroke(
        [cx - 3.5, cy - 3.5],
        [cx + 3.5, cy + 3.5],
        1.25,
        title_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [cx + 3.5, cy - 3.5],
        [cx - 3.5, cy + 3.5],
        1.25,
        title_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let content = desc.content_rect();
    let text_x = content.origin.x;
    let has_title = !desc.title.is_empty();
    let has_message = !desc.message.is_empty();
    let (title_y, body_y) = match (has_title, has_message) {
        (true, true) => {
            // 多行（标题 + 正文）：以整体文本块在容器内上下对称居中。
            let block_h = TITLE_FONT_SIZE + 6.0 + BODY_FONT_SIZE;
            let top = desc.rect.origin.y + (desc.rect.height() - block_h) * 0.5;
            (top, top + TITLE_FONT_SIZE + 6.0)
        }
        (true, false) => (
            desc.rect.origin.y + (desc.rect.height() - TITLE_FONT_SIZE) * 0.5,
            desc.rect.origin.y,
        ),
        (false, true) => (
            desc.rect.origin.y,
            desc.rect.origin.y + (desc.rect.height() - BODY_FONT_SIZE) * 0.5,
        ),
        (false, false) => (content.origin.y, content.origin.y),
    };

    if has_title {
        let title_quads = shape(&desc.title, Vec2::new(text_x, title_y), TITLE_FONT_SIZE);
        emit_glyphs(
            &title_quads,
            title_color,
            glyph_z,
            &mut primitives,
            &mut payloads,
        );
    }

    if has_message {
        let body_quads = shape(&desc.message, Vec2::new(text_x, body_y), BODY_FONT_SIZE);
        emit_glyphs(
            &body_quads,
            body_color,
            glyph_z,
            &mut primitives,
            &mut payloads,
        );
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, CARD_RADIUS));

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [CARD_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some({
            let live = match desc.severity {
                GrowlSeverity::Error | GrowlSeverity::Warning => Live::Assertive,
                GrowlSeverity::Info | GrowlSeverity::Success => Live::Polite,
            };
            let a11y_label = if desc.title.is_empty() {
                "Notification".to_owned()
            } else {
                desc.title.clone()
            };
            A11yNode::new(Role::Status, a11y_label, desc.rect)
                .with_description(desc.message.clone())
                .with_live(live)
                .disabled(disabled)
        }),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    };
    if !disabled {
        if let Some(copy_r) = copy_rect {
            let copy_id = growl_copy_node(node);
            let builtin = crate::BuiltinWidgetLabels::current();
            let btn_label = if desc.copied {
                builtin.copied
            } else {
                builtin.copy
            };
            out.with_sub_control(
                copy_id,
                HitRegion::new(copy_id, CONTROL_LAYER, u32::from(glyph_z), copy_r)
                    .with_cursor(CursorKind::Pointer),
                A11yNode::new(Role::Button, btn_label, copy_r).clickable(),
                true,
            );
        }
        let close_id = growl_close_node(node);
        out.with_sub_control(
            close_id,
            HitRegion::new(close_id, CONTROL_LAYER, u32::from(glyph_z), close_rect)
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(
                Role::Button,
                crate::BuiltinWidgetLabels::current().dismiss,
                close_rect,
            )
            .clickable(),
            true,
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::growl::{emit_growl, GrowlDesc, GrowlSeverity};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_build_succeeded_growl() {
        let desc = GrowlDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 68.0));
        assert_eq!(desc.severity, GrowlSeverity::Success);
        assert_eq!(desc.title, "Build Succeeded");
        assert_eq!(desc.message, "0 warnings");
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = GrowlDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 68.0));
        let mut counts = Vec::with_capacity(24);
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let state = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        counts.push(emit_growl(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }

    #[test]
    fn icon_copy_and_close_are_vertically_centered_and_copyable_defaults_true() {
        let desc = GrowlDesc::default_parity(Rect::new(20.0, 40.0, 280.0, 68.0));
        assert!(desc.copyable);
        assert_eq!(desc.copy_text(), "Build Succeeded\n0 warnings");

        let mid_y = desc.rect.origin.y + desc.rect.height() * 0.5;
        let icon = desc.icon_rect();
        let copy = desc.copy_rect().expect("default copyable");
        let close = desc.close_rect();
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

        let default_out = emit_growl(1, &desc, ControlState::default());
        assert_eq!(default_out.icons.len(), 1);
        assert_eq!(
            default_out.icons[0].source,
            IconSource::fluent(FluentIcon::Copy)
        );
        let mut copied_desc = desc.clone();
        copied_desc.copied = true;
        let copied_out = emit_growl(1, &copied_desc, ControlState::default());
        assert_eq!(copied_out.primitives.len(), default_out.primitives.len());
        assert_eq!(copied_out.icons.len(), 1);
        assert_eq!(
            copied_out.icons[0].source,
            IconSource::fluent(FluentIcon::Check)
        );

        let no_copy = desc.copyable(false);
        assert!(no_copy.copy_rect().is_none());
        let out = emit_growl(1, &no_copy, ControlState::default());
        assert!(!out.sub_hits.iter().any(|h| h.node == crate::growl::growl_copy_node(1)));
        assert!(out.icons.is_empty());
    }
}
