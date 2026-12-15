//! 顶部全宽全局状态横幅（Banner，例如热重载或设备丢失提示）。

use accesskit::{Live, Role};
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::alert::Severity;
use crate::copy_button::{
    NOTICE_COPY_BUTTON_SIZE, emit_compact_copy_button, format_copyable_notice_text,
};
use crate::primitive::{curve_stroke, glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 返回指定全局横幅节点对应的内置复制按钮子命中节点键。
#[must_use]
pub const fn banner_copy_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xBA4E
}

/// 顶部全宽 [`Banner`] 描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct BannerDesc {
    /// 边界矩形。
    pub rect: Rect,
    /// 横幅消息。
    pub message: String,
    /// 严重级别色调。
    pub severity: Severity,
    /// 是否默认显示内置一键复制按钮（默认开启）。
    pub copyable: bool,
    /// 内置复制按钮是否处于 1500ms 勾选反馈态。
    pub copied: bool,
    /// 基础 z-index。
    pub z: u16,
}

impl BannerDesc {
    /// 创建横幅描述符。
    #[must_use]
    pub fn new(rect: Rect, message: impl Into<String>, severity: Severity) -> Self {
        Self {
            rect,
            message: message.into(),
            severity,
            copyable: true,
            copied: false,
            z: 700,
        }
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

    /// 返回点击一键复制时应写入剪贴板的整条横幅文本。
    #[must_use]
    pub fn copy_text(&self) -> String {
        format_copyable_notice_text("", &self.message)
    }

    /// 左侧 16×16 圆形语义状态徽章矩形（按容器高度垂直居中）。
    #[must_use]
    pub fn icon_rect(&self) -> Rect {
        let size = 16.0;
        Rect::new(
            self.rect.origin.x + 14.0,
            self.rect.origin.y + (self.rect.height() - size) * 0.5,
            size,
            size,
        )
    }

    /// 右侧关闭按钮矩形（按容器高度垂直居中）。
    #[must_use]
    pub fn close_rect(&self) -> Rect {
        let size = 24.0_f32.min(self.rect.height().max(16.0));
        Rect::new(
            self.rect.max().x - size - 8.0,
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

    /// 位于状态徽章右侧、尾部操作按钮左侧的对称文本区域。
    #[must_use]
    pub fn content_rect(&self) -> Rect {
        let left = self.icon_rect().max().x + 10.0;
        let right = match self.copy_rect() {
            Some(copy) => copy.origin.x - 8.0,
            None => self.close_rect().origin.x - 8.0,
        };
        let pad_y = 8.0_f32.min((self.rect.height() * 0.2).max(0.0));
        Rect::new(
            left,
            self.rect.origin.y + pad_y,
            (right - left).max(0.0),
            (self.rect.height() - pad_y * 2.0).max(0.0),
        )
    }
}

/// 发射 Win11 `InfoBar` 规范横幅（柔和背景 + 1px 微弱描边 + 16×16 圆形状态徽章 + Subtle 关闭按钮 + 焦点环）。
#[must_use]
pub fn emit_banner(
    node: u64,
    desc: &BannerDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(8 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(4 + label_glyphs.len());

    let (fill, accent) = match desc.severity {
        Severity::Info => (Token::INFO_SOFT, Token::INFO),
        Severity::Success => (Token::SUCCESS_SOFT, Token::SUCCESS),
        Severity::Warning => (Token::WARNING_SOFT, Token::WARNING),
        Severity::Error => (Token::ERROR_SOFT, Token::ERROR),
    };
    let hovered = state.phase == PointerPhase::Hovered;
    let pressed = state.phase == PointerPhase::Pressed;
    // 容器圆角与描边对齐 WinUI `InfoBar`：`ControlCornerRadius = 4`，柔和背景 + 1px `CARD_BORDER` 微弱描边。
    primitives.push(outlined(
        desc.rect,
        4.0,
        fill,
        Token::CARD_BORDER,
        1.0,
        0.0,
        desc.z,
    ));

    // 左侧 16×16 圆形语义状态徽章（替代旧版 4px 粗竖条），按容器高度垂直居中。
    let badge_r = desc.icon_rect();
    primitives.push(surface(badge_r, badge_r.width() * 0.5, accent, desc.z + 1));

    // 圆形徽章内部语义符号（固定图元数，跨 24 态保持结构恒定）。
    let bx = badge_r.center().x;
    let by = badge_r.center().y;
    match desc.severity {
        Severity::Info => {
            primitives.push(surface(
                Rect::new(bx - 1.0, by - 4.2, 2.0, 2.0),
                1.0,
                Token::ON_PRIMARY,
                desc.z + 2,
            ));
            curve_stroke(
                [bx, by - 1.0],
                [bx, by + 4.0],
                1.5,
                Token::ON_PRIMARY,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
        }
        Severity::Success => {
            curve_stroke(
                [bx - 3.5, by + 0.2],
                [bx - 1.0, by + 2.8],
                1.5,
                Token::ON_PRIMARY,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
            curve_stroke(
                [bx - 1.0, by + 2.8],
                [bx + 3.8, by - 2.6],
                1.5,
                Token::ON_PRIMARY,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
        }
        Severity::Warning => {
            curve_stroke(
                [bx, by - 4.0],
                [bx, by + 1.0],
                1.5,
                Token::ON_PRIMARY,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
            primitives.push(surface(
                Rect::new(bx - 1.0, by + 2.5, 2.0, 2.0),
                1.0,
                Token::ON_PRIMARY,
                desc.z + 2,
            ));
        }
        Severity::Error => {
            curve_stroke(
                [bx - 3.0, by - 3.0],
                [bx + 3.0, by + 3.0],
                1.5,
                Token::ON_PRIMARY,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
            curve_stroke(
                [bx + 3.0, by - 3.0],
                [bx - 3.0, by + 3.0],
                1.5,
                Token::ON_PRIMARY,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    // 右侧关闭按钮采用透明 Subtle 风格（悬停/按下呈现淡薄纱，去掉实心亮色方块），按容器高度垂直居中。
    let close_r = desc.close_rect();
    let close_fill = if state.disabled {
        Token::NONE
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::NONE
    };
    let close_ink = if state.disabled {
        Token::TEXT_DISABLED
    } else if hovered || pressed {
        Token::TEXT_PRIMARY
    } else {
        Token::TEXT_SECONDARY
    };
    primitives.push(surface(close_r, 4.0, close_fill, desc.z + 1));
    let cx = close_r.center().x;
    let cy = close_r.center().y;
    curve_stroke(
        [cx - 3.5, cy - 3.5],
        [cx + 3.5, cy + 3.5],
        1.25,
        close_ink,
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [cx + 3.5, cy - 3.5],
        [cx - 3.5, cy + 3.5],
        1.25,
        close_ink,
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );

    let mut icons = Vec::new();
    let copy_rect = desc.copy_rect();
    if let Some(copy_r) = copy_rect {
        emit_compact_copy_button(
            copy_r,
            desc.z + 1,
            desc.copied,
            state,
            1.0,
            &mut primitives,
            &mut icons,
        );
    }

    let focus_visual = (state.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, 4.0));

    if !label_glyphs.is_empty() {
        glyphs(
            label_glyphs,
            Token::TEXT_PRIMARY,
            desc.z + 3,
            &mut primitives,
            &mut payloads,
        );
    }

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Pointer)
    });
    let live = match desc.severity {
        Severity::Error | Severity::Warning => Live::Assertive,
        Severity::Info | Severity::Success => Live::Polite,
    };
    let a11y_label = if desc.message.is_empty() {
        desc.severity.label().to_owned()
    } else {
        desc.message.clone()
    };
    let a11y = A11yNode::new(Role::Alert, a11y_label, desc.rect)
        .with_value(desc.severity.label())
        .with_live(live)
        .disabled(state.disabled);

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual,
        ..Default::default()
    };
    if let Some(copy_r) = copy_rect
        && !state.disabled
    {
        let copy_id = banner_copy_node(node);
        let builtin = crate::BuiltinWidgetLabels::current();
        let btn_label = if desc.copied {
            builtin.copied
        } else {
            builtin.copy
        };
        out.with_sub_control(
            copy_id,
            HitRegion::new(copy_id, CONTROL_LAYER, u32::from(desc.z + 2), copy_r)
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::Button, btn_label, copy_r).clickable(),
            true,
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_copy_and_close_are_vertically_centered_and_copyable_defaults_true() {
        let desc = BannerDesc::new(
            Rect::new(0.0, 12.0, 600.0, 48.0),
            "Hot reload complete",
            Severity::Info,
        );
        assert!(desc.copyable);
        assert_eq!(desc.copy_text(), "Hot reload complete");

        let mid_y = desc.rect.origin.y + desc.rect.height() * 0.5;
        let icon = desc.icon_rect();
        let copy = desc.copy_rect().expect("default copyable");
        let close = desc.close_rect();
        let content = desc.content_rect();

        assert!((icon.center().y - mid_y).abs() < 1e-3);
        assert!((copy.center().y - mid_y).abs() < 1e-3);
        assert!((close.center().y - mid_y).abs() < 1e-3);
        assert!(content.max().x <= copy.origin.x);
        assert!(copy.max().x <= close.origin.x);
        let top_pad = content.origin.y - desc.rect.origin.y;
        let bot_pad = desc.rect.max().y - content.max().y;
        assert!((top_pad - bot_pad).abs() < 1e-3);

        use unbound_icons::{FluentIcon, IconSource};

        let out = emit_banner(7, &desc, ControlState::default(), &[]);
        assert_eq!(out.sub_hits.len(), 1);
        assert_eq!(out.sub_hits[0].node, banner_copy_node(7));
        assert_eq!(out.icons.len(), 1);
        assert_eq!(out.icons[0].source, IconSource::fluent(FluentIcon::Copy));

        let mut copied_desc = desc.clone();
        copied_desc.copied = true;
        let copied_out = emit_banner(7, &copied_desc, ControlState::default(), &[]);
        assert_eq!(copied_out.primitives.len(), out.primitives.len());
        assert_eq!(copied_out.icons.len(), 1);
        assert_eq!(
            copied_out.icons[0].source,
            IconSource::fluent(FluentIcon::Check)
        );

        let no_copy = desc.copyable(false);
        assert!(no_copy.copy_rect().is_none());
        let out_no_copy = emit_banner(7, &no_copy, ControlState::default(), &[]);
        assert!(out_no_copy.sub_hits.is_empty());
        assert!(out_no_copy.icons.is_empty());
    }
}
