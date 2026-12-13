//! 行内提示横幅（Alert）。
//!
//! Alert 是页面内的*常驻*消息：与 Toast 不同，它不会自动超时消失；
//! 与 Dialog 不同，它不会打断用户操作。其严重级别同时通过三个通道传达——
//! 左侧强调条、图标与无障碍标签——即使在单色主题或色盲场景下也能清晰传达语义。
//! 横幅本身不持有状态。关闭控件作为单一命中区域上报；点击后的处理由 reducer 决定。
//!

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::copy_button::{
    NOTICE_COPY_BUTTON_SIZE, emit_compact_copy_button, format_copyable_notice_text,
};
use crate::primitive::{instance, surface};
use crate::shell::{WidgetIcon, push_widget_icon_command};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, WidgetOutput};

/// 左侧强调条宽度。WinUI InfoBar 以 4px 状态条表达严重级别。
pub const ALERT_ACCENT_WIDTH: f32 = 4.0;
/// 横幅内边距。对齐 WinUI `InfoBarContentRootPadding = 16,0,0,0` 与
/// `InfoBarIconMargin = 0,16,14,16` 的上下 16；`InfoBarMinHeight = 48`。
pub const ALERT_PADDING: f32 = 16.0;
/// 严重级别图标直径。对齐 WinUI `InfoBarIconFontSize = 16`。
pub const ALERT_ICON_SIZE: f32 = 16.0;
/// 关闭按钮正方形边长。对齐 WinUI `InfoBarCloseButtonSize = 38`。
pub const ALERT_CLOSE_SIZE: f32 = 38.0;
/// 关闭按钮距横幅上/右边缘的距离（WinUI InfoBar 关闭按钮的 5px 外边距）。
const ALERT_CLOSE_MARGIN: f32 = 5.0;
/// 关闭叉号描边内缩量；38px 按钮内缩 11 后恰为 `InfoBarCloseButtonGlyphSize = 16`。
const ALERT_CLOSE_INSET: f32 = 11.0;
/// 横幅圆角半径。对齐 WinUI `ControlCornerRadius = 4`。
pub const ALERT_RADIUS: f32 = 4.0;

/// 返回指定提示横幅节点对应的内置复制按钮子命中节点键。
#[must_use]
pub const fn alert_copy_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA1E7
}

/// 提示横幅的语义类别。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Severity {
    /// 中性信息。
    #[default]
    Info,
    /// 操作已完成。
    Success,
    /// 需要关注但尚未出错。
    Warning,
    /// 发生错误或失败。
    Error,
}

impl Severity {
    /// 低饱和度横幅填充色。
    #[must_use]
    pub fn fill(self) -> Token {
        match self {
            Self::Info => Token::PRIMARY_SOFT,
            Self::Success => Token::SUCCESS_SOFT,
            Self::Warning => Token::WARNING_SOFT,
            Self::Error => Token::ERROR_SOFT,
        }
    }

    /// 强调条与图标使用的饱和强调色。
    #[must_use]
    pub fn accent(self) -> Token {
        match self {
            Self::Info => Token::PRIMARY,
            Self::Success => Token::SUCCESS,
            Self::Warning => Token::WARNING,
            Self::Error => Token::ERROR,
        }
    }

    /// 屏幕阅读器随标题一同播报的文本标签。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Info => "Info",
            Self::Success => "Success",
            Self::Warning => "Warning",
            Self::Error => "Error",
        }
    }
}

/// 行内提示横幅描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct AlertDesc {
    /// 横幅矩形区域。
    pub rect: Rect,
    /// 严重级别类别。
    pub severity: Severity,
    /// 主标题。
    pub title: String,
    /// 可选正文文案。
    pub message: String,
    /// 可选自定义统一图标；非 [`WidgetIcon::None`] 时替代默认按严重级别绘制的几何图标。
    pub icon: WidgetIcon,
    /// 是否显示关闭控件。
    pub dismissible: bool,
    /// 是否默认显示内置一键复制按钮（默认开启）。
    pub copyable: bool,
    /// 内置复制按钮当前是否处于 1500ms 已复制勾选反馈态。
    pub copied: bool,
    /// 圆角半径。
    pub radius: f32,
    /// 绘制顺序键。
    pub z: u16,
}

impl AlertDesc {
    /// 创建带标题的提示横幅。
    #[must_use]
    pub fn new(rect: Rect, severity: Severity, title: impl Into<String>) -> Self {
        Self {
            rect,
            severity,
            title: title.into(),
            message: String::new(),
            icon: WidgetIcon::None,
            dismissible: false,
            copyable: true,
            copied: false,
            radius: ALERT_RADIUS,
            z: 540,
        }
    }

    /// 附加自定义统一图标（非 [`WidgetIcon::None`] 时替代默认严重级别几何图标）。
    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<WidgetIcon>) -> Self {
        self.icon = icon.into();
        self
    }

    /// 附加正文文案。
    #[must_use]
    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = message.into();
        self
    }

    /// 附加关闭控件。
    #[must_use]
    pub fn dismissible(mut self) -> Self {
        self.dismissible = true;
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

    /// 返回点击一键复制时应写入剪贴板的整条提示文本。
    #[must_use]
    pub fn copy_text(&self) -> String {
        format_copyable_notice_text(&self.title, &self.message)
    }

    /// 左侧强调条矩形。
    #[must_use]
    pub fn accent_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y,
            ALERT_ACCENT_WIDTH.min(self.rect.size.x),
            self.rect.size.y,
        )
    }

    /// 位于强调条内侧、按容器高度垂直居中的图标正方形区域。
    #[must_use]
    pub fn icon_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x + ALERT_ACCENT_WIDTH + ALERT_PADDING,
            self.rect.origin.y + (self.rect.height() - ALERT_ICON_SIZE) * 0.5,
            ALERT_ICON_SIZE,
            ALERT_ICON_SIZE,
        )
    }

    /// 可关闭时的关闭按钮矩形（按容器高度垂直居中）。
    #[must_use]
    pub fn close_rect(&self) -> Option<Rect> {
        self.dismissible.then(|| {
            let size = ALERT_CLOSE_SIZE.min(self.rect.height().max(16.0));
            Rect::new(
                self.rect.max().x - ALERT_CLOSE_MARGIN - size,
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
                None => self.rect.max().x - ALERT_PADDING,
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
        let icon = self.icon_rect();
        let left = icon.max().x + 10.0;
        let right = if let Some(copy) = self.copy_rect() {
            copy.origin.x - 8.0
        } else if let Some(close) = self.close_rect() {
            close.origin.x - 6.0
        } else {
            self.rect.max().x - ALERT_PADDING
        };
        let pad_y = ALERT_PADDING.min((self.rect.height() * 0.25).max(0.0));
        Rect::new(
            left,
            self.rect.origin.y + pad_y,
            (right - left).max(0.0),
            (self.rect.size.y - pad_y * 2.0).max(0.0),
        )
    }
}

/// 发射提示横幅及其关闭命中区域。
#[must_use]
pub fn emit_alert(
    node: u64,
    desc: &AlertDesc,
    alert_glyphs: &[GlyphQuad],
    control: ControlState,
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(8 + alert_glyphs.len());
    let mut payloads = Vec::with_capacity(alert_glyphs.len());
    let accent = desc.severity.accent();

    primitives.push(surface(
        desc.rect,
        desc.radius,
        desc.severity.fill(),
        desc.z,
    ));
    primitives.push(surface(desc.accent_rect(), 2.0, accent, desc.z + 1));

    let mut icons = Vec::new();
    let icon = desc.icon_rect();
    if desc.icon == WidgetIcon::None {
        primitives.push(surface(icon, icon.size.x * 0.5, accent, desc.z + 1));
        severity_mark(
            desc.severity,
            icon,
            Token::ON_PRIMARY,
            desc.z + 2,
            &mut primitives,
            &mut payloads,
        );
    } else {
        push_widget_icon_command(
            &desc.icon,
            icon,
            ALERT_ICON_SIZE,
            if control.disabled {
                Token::TEXT_DISABLED
            } else {
                accent
            },
            control.disabled,
            desc.z + 2,
            &mut icons,
        );
    }

    crate::primitive::glyphs(
        alert_glyphs,
        Token::TEXT_PRIMARY,
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );

    let mut hit = None;
    if let Some(close) = desc.close_rect() {
        let inset = ALERT_CLOSE_INSET;
        stroke(
            (close.origin.x + inset, close.origin.y + inset),
            (close.max().x - inset, close.max().y - inset),
            1.5,
            Token::TEXT_SECONDARY,
            desc.z + 3,
            &mut primitives,
            &mut payloads,
        );
        stroke(
            (close.max().x - inset, close.origin.y + inset),
            (close.origin.x + inset, close.max().y - inset),
            1.5,
            Token::TEXT_SECONDARY,
            desc.z + 3,
            &mut primitives,
            &mut payloads,
        );
        hit = Some(
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), close)
                .with_cursor(CursorKind::Pointer),
        );
    }

    let copy_rect = desc.copy_rect();
    if let Some(copy_r) = copy_rect {
        emit_compact_copy_button(
            copy_r,
            desc.z + 3,
            desc.copied,
            control,
            1.0,
            &mut primitives,
            &mut icons,
        );
    }

    let focus_visual = (control.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, desc.radius));

    let mut a11y = A11yNode::new(
        Role::Alert,
        format!("{}: {}", desc.severity.label(), desc.title),
        desc.rect,
    );
    a11y.description = desc.message.clone();

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: desc.dismissible && !control.disabled,
        focus_visual,
        ..Default::default()
    };
    if let Some(copy_r) = copy_rect
        && !control.disabled
    {
        let copy_id = alert_copy_node(node);
        let btn_label = if desc.copied { "Copied" } else { "Copy" };
        out.with_sub_control(
            copy_id,
            HitRegion::new(copy_id, CONTROL_LAYER, u32::from(desc.z + 3), copy_r)
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::Button, btn_label, copy_r).clickable(),
            true,
        );
    }
    out
}

/// 图标圆圈内部的小型严重级别标记。
fn severity_mark(
    severity: Severity,
    icon: Rect,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let x = icon.origin.x;
    let y = icon.origin.y;
    let w = icon.size.x;
    let h = icon.size.y;
    match severity {
        Severity::Success => {
            stroke(
                (x + w * 0.26, y + h * 0.53),
                (x + w * 0.44, y + h * 0.71),
                2.0,
                color,
                z,
                primitives,
                payloads,
            );
            stroke(
                (x + w * 0.44, y + h * 0.71),
                (x + w * 0.75, y + h * 0.31),
                2.0,
                color,
                z,
                primitives,
                payloads,
            );
        }
        Severity::Error => {
            stroke(
                (x + w * 0.32, y + h * 0.32),
                (x + w * 0.68, y + h * 0.68),
                2.0,
                color,
                z,
                primitives,
                payloads,
            );
            stroke(
                (x + w * 0.68, y + h * 0.32),
                (x + w * 0.32, y + h * 0.68),
                2.0,
                color,
                z,
                primitives,
                payloads,
            );
        }
        Severity::Info | Severity::Warning => {
            primitives.push(surface(
                Rect::new(x + w * 0.5 - 1.0, y + h * 0.26, 2.0, h * 0.28),
                1.0,
                color,
                z,
            ));
            primitives.push(surface(
                Rect::new(x + w * 0.5 - 1.0, y + h * 0.62, 2.0, 2.0),
                1.0,
                color,
                z,
            ));
        }
    }
}

/// 以退化二次贝塞尔曲线编码的直线描边。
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
    primitive.extra_payload_idx = payload_idx;
    primitives.push(primitive);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> AlertDesc {
        AlertDesc::new(
            Rect::new(0.0, 0.0, 400.0, 64.0),
            Severity::Warning,
            "Low disk space",
        )
    }

    #[test]
    fn every_severity_has_a_distinct_fill_and_accent() {
        let severities = [
            Severity::Info,
            Severity::Success,
            Severity::Warning,
            Severity::Error,
        ];
        let fills: Vec<Token> = severities.iter().map(|severity| severity.fill()).collect();
        let accents: Vec<Token> = severities
            .iter()
            .map(|severity| severity.accent())
            .collect();
        for (index, fill) in fills.iter().enumerate() {
            assert!(!fills[..index].contains(fill));
        }
        for (index, accent) in accents.iter().enumerate() {
            assert!(!accents[..index].contains(accent));
        }
    }

    #[test]
    fn the_accent_bar_hugs_the_left_edge() {
        let alert = desc();
        let accent = alert.accent_rect();
        assert_eq!(accent.origin.x, alert.rect.origin.x);
        assert_eq!(accent.size.x, ALERT_ACCENT_WIDTH);
        assert_eq!(accent.size.y, alert.rect.size.y);
    }

    #[test]
    fn the_close_button_only_exists_when_dismissible() {
        let alert = desc();
        assert!(alert.close_rect().is_none());
        let alert = alert.dismissible();
        let close = alert.close_rect().expect("close");
        assert!(alert.rect.contains_rect(&close));
        assert_eq!(close.size.x, ALERT_CLOSE_SIZE);
    }

    #[test]
    fn the_content_stops_before_the_close_button() {
        let alert = desc().dismissible();
        let content = alert.content_rect();
        let close = alert.close_rect().expect("close");
        assert!(content.max().x <= close.origin.x);
        assert!(content.origin.x > alert.icon_rect().max().x);
    }

    #[test]
    fn the_banner_announces_its_severity_and_title() {
        let alert = desc().with_message("Delete the cache to continue.");
        let output = emit_alert(9, &alert, &[], ControlState::default());
        let a11y = output.a11y.expect("alert");
        assert_eq!(a11y.role, Role::Alert);
        assert!(a11y.label.contains("Warning"));
        assert!(a11y.label.contains("Low disk space"));
        assert_eq!(a11y.description, "Delete the cache to continue.");
        assert!(output.hit.is_none());
        assert!(!output.focusable);
    }

    #[test]
    fn a_dismissible_banner_routes_the_click_to_the_close_button() {
        let alert = desc().dismissible();
        let output = emit_alert(9, &alert, &[], ControlState::default());
        let hit = output.hit.expect("close hit");
        assert_eq!(hit.node, 9);
        assert_eq!(hit.cursor, Some(CursorKind::Pointer));
        assert_eq!(hit.bounds, alert.close_rect().unwrap());
        assert!(output.focusable);
    }

    #[test]
    fn the_icon_mark_stays_inside_the_icon_circle() {
        for severity in [
            Severity::Info,
            Severity::Success,
            Severity::Warning,
            Severity::Error,
        ] {
            let alert = AlertDesc::new(Rect::new(0.0, 0.0, 400.0, 64.0), severity, "x");
            let output = emit_alert(1, &alert, &[], ControlState::default());
            let icon = alert.icon_rect();
            // 背景、强调条与图标圆圈占用索引 0..=2；随后 2 个图元为严重级别内部标记。
            let marks = &output.primitives[3..5];
            for primitive in marks {
                let bounds = Rect::new(
                    primitive.local_pos[0],
                    primitive.local_pos[1],
                    primitive.size[0],
                    primitive.size[1],
                );
                assert!(
                    icon.inflate(0.5).contains_rect(&bounds),
                    "mark {bounds:?} escaped icon {icon:?}"
                );
            }
        }
    }

    #[test]
    fn stable_shape_across_states() {
        let desc = desc().dismissible();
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
                        let output = emit_alert(9, &desc, &[], control);
                        counts.push(output.primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }

    #[test]
    fn custom_widget_icon_replaces_default_severity_geometry_and_keeps_24_state_stable_shape() {
        use crate::icon_renderer::IconEmitContext;
        use unbound_icons::{DuotonePreset, IconAtlas};

        use unbound_icons::{FluentIcon, IconSource};

        let default_alert = desc();
        let default_out = emit_alert(9, &default_alert, &[], ControlState::default());
        // 默认可复制：仅通过图标通道发射紧凑复制按钮的 FluentIcon::Copy，不发射自定义左侧图标。
        assert_eq!(default_out.icons.len(), 1);
        assert_eq!(
            default_out.icons[0].source,
            IconSource::fluent(FluentIcon::Copy)
        );
        // 默认：背景 + 强调条 + 圆形底 + 2 个严重级别标记 + 1 个复制按钮底板 = 6（焦点框由声明式 FocusVisualSpec 承担）。
        assert_eq!(default_out.primitives.len(), 6);

        let mut copied_alert = desc();
        copied_alert.copied = true;
        let copied_out = emit_alert(9, &copied_alert, &[], ControlState::default());
        assert_eq!(copied_out.primitives.len(), default_out.primitives.len());
        assert_eq!(copied_out.icons.len(), 1);
        assert_eq!(
            copied_out.icons[0].source,
            IconSource::fluent(FluentIcon::Check)
        );

        let custom_alert = desc().with_icon(DuotonePreset::Info);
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
                        let mut out = emit_alert(9, &custom_alert, &[], control);
                        // 显式覆写图标时跳过默认圆形底与 2 个严重级别几何标记：背景 + 强调条 + 1 个复制按钮底板 = 3。
                        assert_eq!(out.primitives.len(), 3);
                        assert_eq!(out.icons.len(), 2);
                        assert_eq!(out.icons[0].rect, custom_alert.icon_rect());
                        assert_eq!(out.icons[0].options.disabled, disabled);
                        assert_eq!(out.icons[1].source, IconSource::fluent(FluentIcon::Copy));
                        assert_eq!(out.icons[1].options.disabled, disabled);
                        IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(&mut out);
                        counts.push(out.primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "Alert custom icon 24-state primitive counts diverged: {counts:?}"
        );
        assert!(counts[0] > 3);
    }

    #[test]
    fn icon_copy_and_close_are_vertically_centered_and_copyable_defaults_true() {
        let alert = AlertDesc::new(
            Rect::new(10.0, 20.0, 420.0, 72.0),
            Severity::Error,
            "Sync failed",
        )
        .with_message("Connection timed out")
        .dismissible();
        assert!(alert.copyable);
        assert_eq!(alert.copy_text(), "Sync failed\nConnection timed out");

        let mid_y = alert.rect.origin.y + alert.rect.height() * 0.5;
        let icon = alert.icon_rect();
        let copy = alert.copy_rect().expect("default copyable");
        let close = alert.close_rect().expect("dismissible");
        let content = alert.content_rect();

        assert!((icon.center().y - mid_y).abs() < 1e-3);
        assert!((copy.center().y - mid_y).abs() < 1e-3);
        assert!((close.center().y - mid_y).abs() < 1e-3);
        assert!(content.max().x <= copy.origin.x);
        assert!(copy.max().x <= close.origin.x);
        // 上下内边距严格对称。
        let top_pad = content.origin.y - alert.rect.origin.y;
        let bot_pad = alert.rect.max().y - content.max().y;
        assert!((top_pad - bot_pad).abs() < 1e-3);

        let no_copy = alert.clone().copyable(false);
        assert!(no_copy.copy_rect().is_none());
        let out = emit_alert(9, &no_copy, &[], ControlState::default());
        assert!(out.sub_hits.is_empty());
    }
}
