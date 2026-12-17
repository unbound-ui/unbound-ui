//! 标准对话框与自动折行多行文本（`ViewBuilder` 扩展）。
//!
//! 本模块提供三项面向应用层的标准构建能力：
//!
//! * **自动折行多行文本**：[`ViewBuilder::text_wrapped`]、[`ViewBuilder::text_wrapped_muted`]
//!   与 [`ViewBuilder::text_wrapped_with`]，按父容器可用宽度自动折行，正确处理中英文混排、
//!   显式换行与超长无空格字符串（如文件路径或连续错误码），绝不穿出父容器右边界；
//! * **标准确认弹窗**：[`StandardAlertDialog`] 与 [`ViewBuilder::alert_dialog`]，
//!   基于 [`AlertDialogDesc`] / [`ConfirmTone`] / [`AlertFocus`] 提供标题、严重级别图标、
//!   可滚动折行正文、2~3 个操作按钮、可选底部勾选槽位、全屏遮罩、`Esc` 控制与高危安全默认焦点；
//! * **标准通用模态框**：[`StandardModal`] 与 [`ViewBuilder::modal`]，
//!   基于 [`ModalDesc`] 与 [`ModalSizePreset`] 提供全屏遮罩、居中视口钳制（`vp - 32px`）、
//!   可选标题栏与关闭按钮、内容区闭包以及 `Esc` / 遮罩点击控制。

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode, SemanticIntent};
use unbound_abi::{
    Align, Dim, DimUnit, Edges, Justify, NodeCursorIcon, NodeFlags, RawNodeDesc, ZBand,
};
use unbound_icons::FluentIcon;
use unbound_input::{DefaultActionPolicy, EscapePolicy, FocusCause};
use unbound_math::{Rect, Vec2};
use unbound_text::TextStyle;
use unbound_theme::{OverlayElevationTier, Token};
use unbound_widgets::SurfaceRole;
use unbound_widgets::alert_dialog::{
    DIALOG_BORDER_WIDTH, DIALOG_ICON, DIALOG_PADDING, DIALOG_RADIUS, alert_cancel_node,
    alert_confirm_node,
};
use unbound_widgets::button::{ButtonDesc, ButtonTokens, ButtonVariant};
use unbound_widgets::checkbox::{CheckState, CheckboxDesc};
use unbound_widgets::modal::{MODAL_ACTION_GAP, MODAL_BORDER_WIDTH, MODAL_RADIUS};
use unbound_widgets::overlay::{OverlayEntry, OverlayPaddingPreset};
use unbound_widgets::primitive::{glyphs as emit_glyphs, surface};
use unbound_widgets::shell::IconButtonDesc;
use unbound_widgets::{
    AlignX, AlignY, ControlState, TextCtx, UiWidget, WidgetInputEvent, WidgetOutput,
    WidgetReduceCtx, WidgetReduceOutcome,
};
use unbound_world::NodeId;

pub use unbound_widgets::alert_dialog::{AlertDialogDesc, AlertFocus, ConfirmTone};
pub use unbound_widgets::modal::{ModalDesc, ModalSizePreset};

use crate::i18n::Locale;
use crate::prompt_decisions::{
    PromptDescriptor, PromptSuppressionScope, window_close_dialog_copy,
    window_close_prompt_descriptor,
};
use crate::resizable_popup::{
    DEFAULT_RESIZE_CORNER_SIZE_DP, DEFAULT_RESIZE_EDGE_THICKNESS_DP, ResizableSpec,
    ResizeBehaviorMode, ResizeEdges, ResizeHandle, ResolvedResizeBounds, compute_handle_rects,
};
use crate::{ViewBuilder, mix_key};

/// 标准确认弹窗默认目标宽度（逻辑像素）。
pub const DEFAULT_ALERT_DIALOG_WIDTH: f32 = 440.0;
/// 视口安全留白（左右/上下合计 32px，即单边 16px）。
pub const DIALOG_VIEWPORT_INSET: f32 = 32.0;

// ============================================================================
// 自动折行多行文本（WrappedTextDesc & wrap_text_lines）
// ============================================================================

/// 按物理光栅化缩放比生成用于 `TextEngine` 塑形/折行的样式副本。
fn scaled_text_style(style: &TextStyle, scale: f32) -> TextStyle {
    let mut scaled = style.clone();
    scaled.font_size = style.font_size.max(1.0) * scale;
    if scaled.line_height > 0.0 {
        scaled.line_height *= scale;
    }
    scaled.letter_spacing *= scale;
    scaled
}

/// 在给定 `TextCtx` 下测量单行文本的逻辑像素宽度（保留字号、字重、字体族与字距）。
fn measure_styled_width(text_ctx: &mut TextCtx<'_>, text: &str, style: &TextStyle) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let scale = text_ctx.effective_raster_scale();
    let scaled = scaled_text_style(style, scale);
    let shape_w = text_ctx.engine.shape(text, &scaled).width;
    let laid_out_w = text_ctx
        .engine
        .shape_laid_out(text, &scaled)
        .map_or(0.0, |shaped| shaped.width);
    shape_w.max(laid_out_w) / scale
}

/// 计算单行文本的有效行高（逻辑像素）。
#[must_use]
fn effective_line_height(style: &TextStyle) -> f32 {
    let base = style.font_size.max(1.0);
    if style.line_height > 0.0 {
        style.line_height.max(base)
    } else {
        (base * 1.35).ceil()
    }
}

/// 对超出 `max_width` 的单个无空格超长片段执行 UTF-8 字符边界二分硬断行。
///
/// 保证每个产出子行的逻辑宽度都不超过 `max_width`（当 `max_width` 小于单个字形宽度时
/// 至少前进 1 个 `char`，避免死循环）。
fn hard_break_segment(
    text_ctx: &mut TextCtx<'_>,
    segment: &str,
    style: &TextStyle,
    max_width: f32,
    out: &mut Vec<String>,
) {
    let mut rest = segment;
    while !rest.is_empty() {
        if measure_styled_width(text_ctx, rest, style) <= max_width {
            out.push(rest.to_owned());
            break;
        }
        // 收集所有合法字符结束字节偏移（不含 0，末尾为 rest.len()）。
        let mut boundaries: Vec<usize> = rest
            .char_indices()
            .skip(1)
            .map(|(byte_idx, _)| byte_idx)
            .collect();
        boundaries.push(rest.len());

        // 二分查找能容纳于 `max_width` 内的最长前缀；至少保留 1 个字符。
        let mut low = 0usize;
        let mut high = boundaries.len();
        let mut best = 1usize;
        while low < high {
            let mid = low + (high - low) / 2;
            let count = mid + 1;
            let end_byte = boundaries[mid];
            let candidate = rest.get(..end_byte).unwrap_or(rest);
            if measure_styled_width(text_ctx, candidate, style) <= max_width {
                best = count;
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        let cut_byte = boundaries[best - 1];
        out.push(rest.get(..cut_byte).unwrap_or(rest).to_owned());
        rest = rest.get(cut_byte..).unwrap_or("");
    }
}

/// 将 `text` 按 `max_width`（逻辑像素）自动折行为多行字符串列表。
///
/// 规则：
/// 1. 严格保留显式 `\n` 换行及空行；
/// 2. 优先使用 [`unbound_text::TextEngine::wrap`] 执行中英文混排与词边界自然折行；
/// 3. 对自然折行后仍宽于 `max_width` 的行（如超长文件路径、URL 或连续数字报错串），
///    自动退回 UTF-8 字符边界硬断行，确保绝不穿出父容器右边界。
#[must_use]
pub fn wrap_text_lines(
    text_ctx: &mut TextCtx<'_>,
    text: &str,
    style: &TextStyle,
    max_width: f32,
) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let limit = if max_width.is_finite() && max_width > 1.0 {
        max_width
    } else {
        1.0
    };
    let scale = text_ctx.effective_raster_scale();
    let scaled = scaled_text_style(style, scale);
    let physical_limit = (limit * scale).max(1.0);
    let mut result = Vec::new();

    for paragraph in text.split('\n') {
        let paragraph = paragraph.strip_suffix('\r').unwrap_or(paragraph);
        if paragraph.is_empty() {
            result.push(String::new());
            continue;
        }
        let wrapped = text_ctx.engine.wrap(paragraph, &scaled, physical_limit);
        if wrapped.lines.is_empty() {
            hard_break_segment(text_ctx, paragraph, style, limit, &mut result);
            continue;
        }
        for line in &wrapped.lines {
            let start = (line.start as usize).min(paragraph.len());
            let end = (line.end as usize).min(paragraph.len()).max(start);
            let slice = paragraph
                .get(start..end)
                .unwrap_or("")
                .trim_end_matches(['\r', '\n']);
            if slice.is_empty() {
                result.push(String::new());
                continue;
            }
            if measure_styled_width(text_ctx, slice, style) <= limit {
                result.push(slice.to_owned());
            } else {
                hard_break_segment(text_ctx, slice, style, limit, &mut result);
            }
        }
    }

    result
}

/// 按父容器最大宽度自动折行的多行文本控件描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct WrappedTextDesc {
    /// 原始文本内容。
    pub text: String,
    /// 文本排版样式（字号、字重、行高、字体族等）。
    pub style: TextStyle,
    /// 文本前景色语义令牌。
    pub color: Token,
    /// 布局测量阶段使用的最大折行宽度提示（逻辑像素）；实际发射始终以最终布局矩形宽度为准。
    pub max_width_hint: f32,
    /// 局部绘制顺序键。
    pub z: u16,
}

impl WrappedTextDesc {
    /// 创建自动折行多行文本描述符。
    #[must_use]
    pub fn new(
        text: impl Into<String>,
        style: TextStyle,
        color: Token,
        max_width_hint: f32,
    ) -> Self {
        Self {
            text: text.into(),
            style,
            color,
            max_width_hint: max_width_hint.max(1.0),
            z: 705,
        }
    }
}

impl UiWidget for WrappedTextDesc {
    type State = ();

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let line_h = effective_line_height(&self.style);
        if self.text.is_empty() {
            return Vec2::new(0.0, line_h);
        }
        let max_w = self.max_width_hint.max(1.0);
        let lines = wrap_text_lines(text_ctx, &self.text, &self.style, max_w);
        let line_count = lines.len().max(1);
        let measured_w = lines
            .iter()
            .map(|line| measure_styled_width(text_ctx, line, &self.style))
            .fold(0.0_f32, f32::max)
            .min(max_w);
        Vec2::new(measured_w.ceil(), (line_count as f32 * line_h).ceil())
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        if self.text.is_empty() || rect.width() <= 0.0 || rect.height() <= 0.0 {
            return WidgetOutput::default();
        }
        let wrap_w = rect.width().max(1.0);
        let line_h = effective_line_height(&self.style);
        let lines = wrap_text_lines(text_ctx, &self.text, &self.style, wrap_w);
        let mut primitives = Vec::new();
        let mut payloads = Vec::new();
        for (idx, line) in lines.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            let line_r = Rect::new(
                rect.origin.x,
                rect.origin.y + idx as f32 * line_h,
                wrap_w,
                line_h,
            );
            let quads = text_ctx.shape_line_styled(
                line,
                line_r,
                self.style.font_size.max(1.0),
                self.style.weight,
                self.style.family.as_deref(),
                AlignX::Left,
                AlignY::Middle,
            );
            emit_glyphs(&quads, self.color, self.z, &mut primitives, &mut payloads);
        }
        WidgetOutput {
            primitives,
            payloads,
            a11y: Some(A11yNode::static_text(self.text.clone(), rect)),
            ..Default::default()
        }
    }
}

// ============================================================================
// 内部辅助控件：禁用态透传包装器 & 严重级别矢量图标徽章
// ============================================================================

/// 将禁用状态透传给内部 [`UiWidget`] 的轻量包装器。
#[derive(Clone, Debug)]
struct DisabledAwareWidget<W> {
    inner: W,
    disabled: bool,
}

impl<W: UiWidget> UiWidget for DisabledAwareWidget<W> {
    type State = W::State;

    fn initial_state(&self) -> Self::State {
        self.inner.initial_state()
    }

    fn sync_state(&self, state: &mut Self::State) {
        self.inner.sync_state(state);
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.inner.intrinsic_size(text_ctx)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if self.disabled {
            return WidgetReduceOutcome::ignored();
        }
        self.inner.reduce(state, rect, event, ctx)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let effective = ControlState {
            disabled: control.disabled || self.disabled,
            ..control
        };
        self.inner
            .emit_laid_out(node, rect, effective, state, text_ctx)
    }
}

/// 确认弹窗严重级别圆形图标徽章（Info 显示 `i`，Warning / Destructive 显示 `!`）。
#[derive(Clone, Copy, Debug, PartialEq)]
struct AlertSeverityBadge {
    severity: AlertDialogSeverity,
    size: f32,
    z: u16,
}

impl UiWidget for AlertSeverityBadge {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let s = self.size.max(16.0);
        Vec2::new(s, s)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let accent = self.severity.accent_token();
        let fg = match self.severity {
            AlertDialogSeverity::Destructive => Token::ON_ERROR,
            AlertDialogSeverity::Info | AlertDialogSeverity::Warning => Token::ON_PRIMARY,
        };
        let cx = rect.origin.x + rect.width() * 0.5;
        let bar_w = 2.0_f32;
        let mut primitives = Vec::with_capacity(3);
        primitives.push(surface(rect, rect.width() * 0.5, accent, self.z));

        match self.severity {
            AlertDialogSeverity::Info => {
                // `i`：上方圆点 + 下方竖条。
                primitives.push(surface(
                    Rect::new(cx - bar_w * 0.5, rect.origin.y + 5.0, bar_w, 2.0),
                    1.0,
                    fg,
                    self.z.saturating_add(1),
                ));
                primitives.push(surface(
                    Rect::new(cx - bar_w * 0.5, rect.origin.y + 9.0, bar_w, 8.0),
                    1.0,
                    fg,
                    self.z.saturating_add(1),
                ));
            }
            AlertDialogSeverity::Warning | AlertDialogSeverity::Destructive => {
                // `!`：上方竖条 + 下方圆点（与 `emit_alert_dialog` 保持一致）。
                primitives.push(surface(
                    Rect::new(cx - bar_w * 0.5, rect.origin.y + 5.0, bar_w, 8.0),
                    1.0,
                    fg,
                    self.z.saturating_add(1),
                ));
                primitives.push(surface(
                    Rect::new(cx - bar_w * 0.5, rect.max().y - 7.0, bar_w, 2.0),
                    1.0,
                    fg,
                    self.z.saturating_add(1),
                ));
            }
        }

        WidgetOutput {
            primitives,
            ..Default::default()
        }
    }
}

/// 危险确认按钮的语义颜色令牌（错误红底 + 高对比前景色）。
#[must_use]
fn destructive_button_tokens() -> ButtonTokens {
    ButtonTokens {
        fill: Token::ERROR,
        fill_hover: Token::ERROR,
        fill_pressed: Token::ERROR,
        fill_disabled: Token::DISABLED,
        border: Token::ERROR,
        label: Token::ON_ERROR,
        label_disabled: Token::ON_DISABLED,
        focus_ring: Token::FOCUS_RING,
    }
}

/// 单浮层单 `Primary` 主 CTA 运行时解析器：仅保留首个 `Primary`，第 2 个起自动降级为 `Secondary` 并输出 debug 诊断日志。
fn resolve_single_primary_variant(
    overlay_key: u64,
    action_key: u64,
    requested: ButtonVariant,
    primary_seen: &mut bool,
) -> ButtonVariant {
    if matches!(requested, ButtonVariant::Primary) {
        if *primary_seen {
            tracing::debug!(
                overlay_key,
                action_key,
                "demoted extra Primary CTA to Secondary to enforce single-primary-CTA contract"
            );
            return ButtonVariant::Secondary;
        }
        *primary_seen = true;
    }
    requested
}

// ============================================================================
// 标准确认弹窗（StandardAlertDialog）
// ============================================================================

/// 标准确认弹窗的严重级别与语义图标。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AlertDialogSeverity {
    /// 中性信息确认（主色调图标）。
    #[default]
    Info,
    /// 警示确认（警告色调图标）。
    Warning,
    /// 高危不可逆操作（错误红色图标，且初始焦点严禁落在危险确认按钮上）。
    Destructive,
}

impl AlertDialogSeverity {
    /// 图标背景与强调色令牌。
    #[must_use]
    pub const fn accent_token(self) -> Token {
        match self {
            Self::Info => Token::PRIMARY,
            Self::Warning => Token::WARNING,
            Self::Destructive => Token::ERROR,
        }
    }

    /// 对应的 [`ConfirmTone`]。
    #[must_use]
    pub const fn confirm_tone(self) -> ConfirmTone {
        match self {
            Self::Destructive => ConfirmTone::Destructive,
            Self::Info | Self::Warning => ConfirmTone::Primary,
        }
    }

    /// 从 [`ConfirmTone`] 映射严重级别。
    #[must_use]
    pub const fn from_confirm_tone(tone: ConfirmTone) -> Self {
        match tone {
            ConfirmTone::Primary => Self::Info,
            ConfirmTone::Destructive => Self::Destructive,
        }
    }

    /// 是否属于高危破坏性操作。
    #[must_use]
    pub const fn is_destructive(self) -> bool {
        matches!(self, Self::Destructive)
    }
}

/// 标准确认弹窗的单个底部操作按钮。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertDialogAction {
    /// 按钮控件键（在 `reduce` 中通过 `AppEvent::Click { node, .. }` 识别）。
    pub key: u64,
    /// 按钮标签文本。
    pub label: String,
    /// 是否禁用该按钮。
    pub disabled: bool,
    /// 可选显式按钮语义变体（`None` 时按槽位默认：`cancel`/`secondary` 为 `Secondary`，`confirm` 为 `Primary`）。
    pub variant: Option<ButtonVariant>,
}

impl AlertDialogAction {
    /// 创建启用状态的操作按钮。
    #[must_use]
    pub fn new(key: u64, label: impl Into<String>) -> Self {
        Self {
            key,
            label: label.into(),
            disabled: false,
            variant: None,
        }
    }

    /// 设置按钮禁用状态。
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 显式设置按钮语义变体（同一弹窗内第 2 个起 `Primary` 将在运行时自动降级为 `Secondary`）。
    #[must_use]
    pub const fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = Some(variant);
        self
    }
}

/// 标准确认弹窗的可选底部勾选槽位（例如“不再提示”或“同时清理关联文件”）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertDialogCheckbox {
    /// 复选框控件键。
    pub key: u64,
    /// 复选框标签文本。
    pub label: String,
    /// 当前是否勾选。
    pub checked: bool,
    /// 是否禁用。
    pub disabled: bool,
}

impl AlertDialogCheckbox {
    /// 创建底部复选框配置。
    #[must_use]
    pub fn new(key: u64, label: impl Into<String>, checked: bool) -> Self {
        Self {
            key,
            label: label.into(),
            checked,
            disabled: false,
        }
    }

    /// 设置复选框禁用状态。
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// 标准三按钮关闭主窗口确认弹窗的交互控件键集合。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowCloseDialogKeys {
    /// 弹窗根浮层键。
    pub dialog: u64,
    /// 取消按钮键（保持主窗口打开）。
    pub cancel: u64,
    /// 最小化到托盘按钮键（次级安全操作）。
    pub minimize_to_tray: u64,
    /// 退出应用按钮键（主确认操作）。
    pub exit: u64,
    /// 可选“记住我的选择”复选框键。
    pub remember_checkbox: Option<u64>,
}

impl WindowCloseDialogKeys {
    /// 基于弹窗根键 `dialog` 确定性派生三按钮与可选勾选槽位控件键。
    #[must_use]
    pub const fn derived(dialog: u64, with_remember_checkbox: bool) -> Self {
        Self {
            dialog,
            cancel: alert_cancel_node(dialog),
            minimize_to_tray: mix_key(dialog, 0x5743_4C53_5F54_5241),
            exit: alert_confirm_node(dialog),
            remember_checkbox: if with_remember_checkbox {
                Some(mix_key(dialog, 0x5743_4C53_5F52_454D))
            } else {
                None
            },
        }
    }
}

/// 声明式标准确认弹窗配置（基于 [`AlertDialogDesc`] / [`ConfirmTone`] / [`AlertFocus`]）。
#[derive(Clone, Debug, PartialEq)]
pub struct StandardAlertDialog {
    /// 弹窗根浮层键（接入 `OverlayManager` 退栈与 `AppEvent::OverlayDismissed`）。
    pub key: u64,
    /// 可选自定义遮罩层命中键（未指定时由 `key` 确定性派生）。
    pub scrim_key: Option<u64>,
    /// 可选自定义卡片容器键（未指定时由 `key` 确定性派生）。
    pub card_key: Option<u64>,
    /// 主标题。
    pub title: String,
    /// 正文内容（自动折行，窄视口或长文本时支持垂直滚动）。
    pub message: String,
    /// 严重级别与图标风格（Info / Warning / Destructive）。
    pub severity: AlertDialogSeverity,
    /// 确认操作色调（与 `severity` 协同，`Destructive` 时强制安全默认焦点）。
    pub tone: ConfirmTone,
    /// 取消 / 安全操作按钮。
    pub cancel: AlertDialogAction,
    /// 可选第三安全操作按钮（如“预览变更”或次级安全确认）。
    pub secondary: Option<AlertDialogAction>,
    /// 主确认操作按钮。
    pub confirm: AlertDialogAction,
    /// 可选底部勾选槽位。
    pub checkbox: Option<AlertDialogCheckbox>,
    /// 可选弹窗抑制作用域护栏（当为 `NeverSuppress` 时强制不渲染底部复选框且不进入焦点陷阱）。
    pub suppression_scope: Option<PromptSuppressionScope>,
    /// 是否允许按 `Esc` 关闭（默认 `true`）。
    pub escape_dismissible: bool,
    /// 是否允许点击遮罩层关闭（默认 `false`）。
    pub scrim_dismissible: bool,
    /// 目标卡片宽度（逻辑像素，默认 `440.0`，自动受 `viewport.x - 32.0` 钳制）。
    pub max_width: f32,
    /// 显式初始焦点偏好（高危 `Destructive` 时强制纠偏为 [`AlertFocus::Cancel`]）。
    pub initial_focus: Option<AlertFocus>,
    /// 显式覆盖弹窗安全默认动作策略（高危 `Destructive` 默认 `CancelSafe`，严禁设为 `Confirm`）。
    pub default_action: Option<DefaultActionPolicy>,
    /// 显式覆盖弹窗 `Escape` 策略（未设置时由 `escape_dismissible` 映射为 `Dismiss` 或 `StrongModal`）。
    pub escape_policy: Option<EscapePolicy>,
    /// 是否在头部显示严重级别彩色圆标（默认 `true`；设为 `false` 时呈现极简 Win11 `ContentDialog` 形态）。
    pub show_severity_badge: bool,
}

impl StandardAlertDialog {
    /// 创建带键、标题与正文的标准确认弹窗。
    #[must_use]
    pub fn new(key: u64, title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            key,
            scrim_key: None,
            card_key: None,
            title: title.into(),
            message: message.into(),
            severity: AlertDialogSeverity::Info,
            tone: ConfirmTone::Primary,
            cancel: AlertDialogAction::new(alert_cancel_node(key), "Cancel"),
            secondary: None,
            confirm: AlertDialogAction::new(alert_confirm_node(key), "Confirm"),
            checkbox: None,
            suppression_scope: None,
            escape_dismissible: true,
            scrim_dismissible: false,
            max_width: DEFAULT_ALERT_DIALOG_WIDTH,
            initial_focus: None,
            default_action: None,
            escape_policy: None,
            show_severity_badge: true,
        }
    }

    /// 从底层 [`AlertDialogDesc`] 桥接构造标准声明式确认弹窗。
    #[must_use]
    pub fn from_desc(key: u64, desc: &AlertDialogDesc) -> Self {
        let mut out = Self::new(key, desc.title.clone(), desc.message.clone())
            .tone(desc.tone)
            .cancel_action(alert_cancel_node(key), desc.cancel_label.clone())
            .confirm_action(alert_confirm_node(key), desc.confirm_label.clone());
        if desc.rect.width() > 0.0 && desc.rect.width().is_finite() {
            out.max_width = desc.rect.width();
        }
        out
    }

    /// 设置严重级别并同步 [`ConfirmTone`]。
    #[must_use]
    pub fn severity(mut self, severity: AlertDialogSeverity) -> Self {
        self.severity = severity;
        self.tone = severity.confirm_tone();
        self
    }

    /// 设置 [`ConfirmTone`]；当为 [`ConfirmTone::Destructive`] 时同步提升严重级别为 `Destructive`。
    #[must_use]
    pub fn tone(mut self, tone: ConfirmTone) -> Self {
        self.tone = tone;
        if matches!(tone, ConfirmTone::Destructive) {
            self.severity = AlertDialogSeverity::Destructive;
        } else if matches!(self.severity, AlertDialogSeverity::Destructive) {
            self.severity = AlertDialogSeverity::Info;
        }
        self
    }

    /// 设为信息确认弹窗。
    #[must_use]
    pub fn info(self) -> Self {
        self.severity(AlertDialogSeverity::Info)
    }

    /// 设为警告确认弹窗。
    #[must_use]
    pub fn warning(self) -> Self {
        self.severity(AlertDialogSeverity::Warning)
    }

    /// 设为高危破坏性确认弹窗（初始焦点强制落在取消/安全按钮上）。
    #[must_use]
    pub fn destructive(self) -> Self {
        self.severity(AlertDialogSeverity::Destructive)
    }

    /// 设置是否在头部显示严重级别彩色圆标（默认 `true`；设为 `false` 时隐藏头部圆标）。
    #[must_use]
    pub const fn show_severity_badge(mut self, show: bool) -> Self {
        self.show_severity_badge = show;
        self
    }

    /// 设置取消/安全操作按钮键与标签。
    #[must_use]
    pub fn cancel_action(mut self, key: u64, label: impl Into<String>) -> Self {
        self.cancel = AlertDialogAction::new(key, label);
        self
    }

    /// 设置主确认操作按钮键与标签。
    #[must_use]
    pub fn confirm_action(mut self, key: u64, label: impl Into<String>) -> Self {
        self.confirm = AlertDialogAction::new(key, label);
        self
    }

    /// 设置可选的第三安全操作按钮（如“预览”或次级确认）。
    #[must_use]
    pub fn secondary_action(mut self, key: u64, label: impl Into<String>) -> Self {
        self.secondary = Some(AlertDialogAction::new(key, label));
        self
    }

    /// 使用完整 [`AlertDialogAction`] 替换取消与确认操作。
    #[must_use]
    pub fn with_actions(mut self, cancel: AlertDialogAction, confirm: AlertDialogAction) -> Self {
        self.cancel = cancel;
        self.confirm = confirm;
        self
    }

    /// 使用完整 [`AlertDialogAction`] 设置可选第三安全操作。
    #[must_use]
    pub fn with_secondary_action(mut self, action: AlertDialogAction) -> Self {
        self.secondary = Some(action);
        self
    }

    /// 附加可选底部勾选槽位。
    ///
    /// 若已声明 [`PromptSuppressionScope::NeverSuppress`]，本方法会强制忽略该复选框以守住安全护栏。
    #[must_use]
    pub fn with_checkbox(mut self, checkbox: AlertDialogCheckbox) -> Self {
        if matches!(
            self.suppression_scope,
            Some(PromptSuppressionScope::NeverSuppress)
        ) {
            self.checkbox = None;
        } else {
            self.checkbox = Some(checkbox);
        }
        self
    }

    /// 快捷附加可选底部勾选槽位。
    #[must_use]
    pub fn checkbox(self, key: u64, label: impl Into<String>, checked: bool) -> Self {
        self.with_checkbox(AlertDialogCheckbox::new(key, label, checked))
    }

    /// 绑定弹窗抑制作用域护栏；当作用域为 [`PromptSuppressionScope::NeverSuppress`] 时强制清除底部勾选槽位。
    #[must_use]
    pub fn suppression_scope(mut self, scope: PromptSuppressionScope) -> Self {
        self.suppression_scope = Some(scope);
        if scope.is_never_suppress() {
            self.checkbox = None;
        }
        self
    }

    /// 绑定 [`PromptDescriptor`] 元数据的抑制作用域护栏。
    #[must_use]
    pub fn with_prompt_descriptor(self, descriptor: &PromptDescriptor) -> Self {
        self.suppression_scope(descriptor.scope)
    }

    /// 按 [`PromptSuppressionScope`] 条件挂载“不再提示”底部勾选槽位。
    ///
    /// * `Persistent` / `SessionOnly`：正常挂载底部勾选框；
    /// * `NeverSuppress`：强制隐藏勾选框且不进入键盘焦点陷阱。
    #[must_use]
    pub fn with_suppression_checkbox(
        mut self,
        scope: PromptSuppressionScope,
        key: u64,
        label: impl Into<String>,
        checked: bool,
    ) -> Self {
        self.suppression_scope = Some(scope);
        if scope.allows_suppression() {
            self.checkbox = Some(AlertDialogCheckbox::new(key, label, checked));
        } else {
            self.checkbox = None;
        }
        self
    }

    /// 按 [`PromptDescriptor`] 条件挂载“不再提示”底部勾选槽位（`NeverSuppress` 强制不渲染）。
    #[must_use]
    pub fn with_descriptor_checkbox(
        self,
        descriptor: &PromptDescriptor,
        key: u64,
        label: impl Into<String>,
        checked: bool,
    ) -> Self {
        self.with_suppression_checkbox(descriptor.scope, key, label, checked)
    }

    /// 返回经过 `NeverSuppress` 护栏过滤后的有效底部勾选槽位。
    #[must_use]
    pub fn effective_checkbox(&self) -> Option<&AlertDialogCheckbox> {
        if matches!(
            self.suppression_scope,
            Some(PromptSuppressionScope::NeverSuppress)
        ) {
            None
        } else {
            self.checkbox.as_ref()
        }
    }

    /// 构造标准三按钮关闭主窗口确认弹窗（取消 / 最小化到托盘 / 退出应用，含可选“记住我的选择”勾选槽位）。
    ///
    /// 默认采用安全契约：初始焦点落在安全操作 [`AlertFocus::Cancel`]、允许 `Esc` 取消，
    /// 并绑定内置 `PROMPT_ID_WINDOW_CLOSE` 描述符的作用域（`Persistent`）。
    #[must_use]
    pub fn window_close_confirm(
        keys: WindowCloseDialogKeys,
        locale: Locale,
        remember_checked: bool,
    ) -> Self {
        let copy = window_close_dialog_copy(locale);
        let desc = window_close_prompt_descriptor();
        let mut dialog = Self::new(keys.dialog, copy.title, copy.message)
            .info()
            .cancel_action(keys.cancel, copy.cancel)
            .secondary_action(keys.minimize_to_tray, copy.minimize_to_tray)
            .confirm_action(keys.exit, copy.exit)
            .initial_focus(AlertFocus::Cancel)
            .escape_dismissible(true)
            .scrim_dismissible(false)
            .with_prompt_descriptor(&desc);
        if let Some(cb_key) = keys.remember_checkbox {
            dialog = dialog.with_descriptor_checkbox(
                &desc,
                cb_key,
                copy.remember_choice,
                remember_checked,
            );
        }
        dialog
    }

    /// 控制是否允许按 `Esc` 关闭。
    #[must_use]
    pub fn escape_dismissible(mut self, enabled: bool) -> Self {
        self.escape_dismissible = enabled;
        self
    }

    /// 控制是否允许点击遮罩层关闭。
    #[must_use]
    pub fn scrim_dismissible(mut self, enabled: bool) -> Self {
        self.scrim_dismissible = enabled;
        self
    }

    /// 设置自定义遮罩层命中键。
    #[must_use]
    pub fn scrim_key(mut self, key: u64) -> Self {
        self.scrim_key = Some(key);
        self
    }

    /// 设置自定义卡片容器键。
    #[must_use]
    pub fn card_key(mut self, key: u64) -> Self {
        self.card_key = Some(key);
        self
    }

    /// 设置弹窗目标最大宽度（逻辑像素）。
    #[must_use]
    pub fn max_width(mut self, width: f32) -> Self {
        self.max_width = width;
        self
    }

    /// 设置非高危场景下的初始焦点偏好。
    ///
    /// 注意：当弹窗为 `Destructive` 时，[`Self::resolved_initial_focus`] 仍强制返回 [`AlertFocus::Cancel`]。
    #[must_use]
    pub fn initial_focus(mut self, focus: AlertFocus) -> Self {
        self.initial_focus = Some(focus);
        self
    }

    /// 显式设置弹窗安全默认动作策略。
    #[must_use]
    pub fn default_action(mut self, policy: DefaultActionPolicy) -> Self {
        self.default_action = Some(policy);
        self
    }

    /// 显式设置弹窗 `Escape` 处理策略（设为 `StrongModal` 时同步禁用 `escape_dismissible`）。
    #[must_use]
    pub fn escape_policy(mut self, policy: EscapePolicy) -> Self {
        self.escape_policy = Some(policy);
        self.escape_dismissible = matches!(policy, EscapePolicy::Dismiss);
        self
    }

    /// 解析最终生效的安全默认动作策略：
    /// - 高危 `Destructive` 弹窗严禁 `Confirm`，默认 `CancelSafe(cancel.key)`（仅允许显式降为 `None`）；
    /// - 普通确认弹窗默认 `Confirm(confirm.key)`。
    #[must_use]
    pub const fn resolved_default_action(&self) -> DefaultActionPolicy {
        if self.is_destructive() {
            match self.default_action {
                Some(DefaultActionPolicy::None) => DefaultActionPolicy::None,
                Some(DefaultActionPolicy::CancelSafe(target)) => {
                    DefaultActionPolicy::CancelSafe(target)
                }
                _ => DefaultActionPolicy::CancelSafe(self.cancel.key),
            }
        } else {
            match self.default_action {
                Some(policy) => policy,
                None => DefaultActionPolicy::Confirm(self.confirm.key),
            }
        }
    }

    /// 解析最终生效的 `Escape` 策略。
    #[must_use]
    pub const fn resolved_escape_policy(&self) -> EscapePolicy {
        match self.escape_policy {
            Some(policy) => policy,
            None if self.escape_dismissible => EscapePolicy::Dismiss,
            None => EscapePolicy::StrongModal,
        }
    }

    /// 判断当前弹窗是否处于高危破坏性语义。
    #[must_use]
    pub const fn is_destructive(&self) -> bool {
        self.severity.is_destructive() || matches!(self.tone, ConfirmTone::Destructive)
    }

    /// 解析遮罩层键。
    #[must_use]
    pub const fn resolved_scrim_key(&self) -> u64 {
        match self.scrim_key {
            Some(k) => k,
            None => mix_key(self.key, 0x414C_5254_5F53_4352),
        }
    }

    /// 解析卡片容器键。
    #[must_use]
    pub const fn resolved_card_key(&self) -> u64 {
        match self.card_key {
            Some(k) => k,
            None => mix_key(self.key, 0x414C_5254_5F43_4152),
        }
    }

    /// 解析安全初始焦点角色。
    ///
    /// 高危 `Destructive` 操作严禁将初始焦点落在危险确认按钮上，始终返回 [`AlertFocus::Cancel`]。
    #[must_use]
    pub const fn resolved_initial_focus(&self) -> AlertFocus {
        if self.is_destructive() {
            AlertFocus::Cancel
        } else if let Some(explicit) = self.initial_focus {
            explicit
        } else {
            AlertFocus::Confirm
        }
    }

    /// 解析弹窗打开时应获得初始键盘焦点的安全控件键。
    ///
    /// 高危 `Destructive` 时绝不返回 `confirm.key`：优先返回 `cancel.key`（若未禁用），
    /// 否则回退到可选的第三安全操作 `secondary.key`（若存在且未禁用）。
    #[must_use]
    pub fn resolved_initial_focus_key(&self) -> Option<u64> {
        if self.is_destructive() {
            if !self.cancel.disabled {
                return Some(self.cancel.key);
            }
            if let Some(sec) = &self.secondary {
                if !sec.disabled {
                    return Some(sec.key);
                }
            }
            return None;
        }
        match self.resolved_initial_focus() {
            AlertFocus::Confirm => {
                if !self.confirm.disabled {
                    Some(self.confirm.key)
                } else if !self.cancel.disabled {
                    Some(self.cancel.key)
                } else {
                    self.secondary
                        .as_ref()
                        .filter(|a| !a.disabled)
                        .map(|a| a.key)
                }
            }
            AlertFocus::Cancel => {
                if !self.cancel.disabled {
                    Some(self.cancel.key)
                } else if let Some(sec) = &self.secondary {
                    if !sec.disabled {
                        Some(sec.key)
                    } else if !self.confirm.disabled {
                        Some(self.confirm.key)
                    } else {
                        None
                    }
                } else if !self.confirm.disabled {
                    Some(self.confirm.key)
                } else {
                    None
                }
            }
        }
    }

    /// 收集弹窗内所有启用状态的可聚焦控件键（供模态焦点陷阱使用）。
    #[must_use]
    pub fn focus_scope(&self) -> Vec<u64> {
        let mut scope = Vec::with_capacity(4);
        if let Some(cb) = self.effective_checkbox() {
            if !cb.disabled {
                scope.push(cb.key);
            }
        }
        if let Some(sec) = &self.secondary {
            if !sec.disabled {
                scope.push(sec.key);
            }
        }
        if !self.cancel.disabled {
            scope.push(self.cancel.key);
        }
        if !self.confirm.disabled {
            scope.push(self.confirm.key);
        }
        scope
    }

    /// 在给定视口尺寸下计算居中且钳制于 `viewport - 32px` 安全区的最大卡片边界矩形。
    ///
    /// 确认弹窗运行时按内容自适应高度，此处返回的高度为视口安全区允许的最大高度上限。
    #[must_use]
    pub fn resolve_card_rect(&self, viewport: Vec2) -> Rect {
        let vp_w = viewport.x.max(0.0);
        let vp_h = viewport.y.max(0.0);
        let max_w = (vp_w - DIALOG_VIEWPORT_INSET).max(200.0).min(vp_w.max(0.0));
        let max_h = (vp_h - DIALOG_VIEWPORT_INSET).max(160.0).min(vp_h.max(0.0));
        let w = self.max_width.max(240.0).min(max_w);
        let h = max_h;
        Rect::new((vp_w - w) * 0.5, (vp_h - h) * 0.5, w, h)
    }

    /// 依据标题、正文与可选勾选框估算首帧紧凑卡片矩形（避免首帧回退为整屏安全区高度）。
    #[must_use]
    pub fn estimate_first_frame_rect(&self, viewport: Vec2) -> Rect {
        let bounds = self.resolve_card_rect(viewport);
        let content_w = (bounds.width() - DIALOG_PADDING * 2.0).max(80.0);
        let title_cpl = ((content_w - DIALOG_ICON - 12.0).max(60.0) / 10.0)
            .floor()
            .max(1.0) as usize;
        let title_lines = self.title.chars().count().max(1).div_ceil(title_cpl);
        let header_h = (title_lines as f32 * 24.0).max(DIALOG_ICON);
        let msg_cpl = (content_w / 8.0).floor().max(1.0) as usize;
        let msg_lines: usize = self
            .message
            .split('\n')
            .map(|line| line.chars().count().max(1).div_ceil(msg_cpl))
            .sum::<usize>()
            .max(1);
        let msg_h = msg_lines as f32 * 20.0;
        let checkbox_h = if self.effective_checkbox().is_some() {
            28.0 + 14.0
        } else {
            0.0
        };
        let estimated_h =
            DIALOG_PADDING * 2.0 + header_h + 14.0 + msg_h + checkbox_h + 14.0 + 1.0 + 14.0 + 36.0;
        let min_h = 140.0_f32.min(bounds.height());
        let h = estimated_h.clamp(min_h, bounds.height());
        Rect::new(
            bounds.origin.x,
            (viewport.y.max(0.0) - h) * 0.5,
            bounds.width(),
            h,
        )
    }
}

// ============================================================================
// 标准通用模态框（StandardModal）
// ============================================================================

/// 锚定模态框相对锚点矩形的默认垂直间距（逻辑像素）。
const MODAL_ANCHOR_GAP: f32 = 8.0;

/// 标准通用模态框在视口内的定位模型。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ModalPlacement {
    /// 视口居中（默认，向后兼容）。
    #[default]
    Center,
    /// 贴靠视口右侧（垂直居中或安全区贴边）。
    DockedRight {
        /// 距视口右边缘的安全间距（逻辑像素，如 `16.0` 或 `0.0`）。
        margin: f32,
    },
    /// 贴靠视口左侧（垂直居中）。
    DockedLeft {
        /// 距视口左边缘的安全间距（逻辑像素）。
        margin: f32,
    },
    /// 贴靠视口底部居中。
    DockedBottom {
        /// 距视口底边缘的安全间距（逻辑像素）。
        margin: f32,
    },
    /// 锚定到给定视口矩形（自动防越界钳制在视口安全区内）。
    Anchored(Rect),
}

/// 标准模态框底部沉降操作托盘中的单个结构化操作按钮（方案 A · WinUI 3 双区模态标准）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModalAction {
    /// 按钮控件键（在 `reduce` 中通过 `AppEvent::Click { node, .. }` 识别）。
    pub key: u64,
    /// 按钮标签文本。
    pub label: String,
    /// 按钮语义变体（默认 [`ButtonVariant::Secondary`]；单个模态框内第 2 个起 `Primary` 自动降级为 `Secondary`）。
    pub variant: ButtonVariant,
    /// 是否禁用该按钮。
    pub disabled: bool,
    /// 是否为高危破坏性操作（`true` 且最终生效为 `Primary` 时应用错误红语义令牌）。
    pub destructive: bool,
}

impl ModalAction {
    /// 创建默认次级（[`ButtonVariant::Secondary`]）操作按钮。
    #[must_use]
    pub fn new(key: u64, label: impl Into<String>) -> Self {
        Self {
            key,
            label: label.into(),
            variant: ButtonVariant::Secondary,
            disabled: false,
            destructive: false,
        }
    }

    /// 创建主确认（[`ButtonVariant::Primary`]）操作按钮。
    #[must_use]
    pub fn primary(key: u64, label: impl Into<String>) -> Self {
        Self::new(key, label).variant(ButtonVariant::Primary)
    }

    /// 创建次级（[`ButtonVariant::Secondary`]）操作按钮。
    #[must_use]
    pub fn secondary(key: u64, label: impl Into<String>) -> Self {
        Self::new(key, label).variant(ButtonVariant::Secondary)
    }

    /// 创建低强调（[`ButtonVariant::Subtle`]）操作按钮。
    #[must_use]
    pub fn subtle(key: u64, label: impl Into<String>) -> Self {
        Self::new(key, label).variant(ButtonVariant::Subtle)
    }

    /// 创建高危破坏性主确认操作按钮。
    #[must_use]
    pub fn destructive(key: u64, label: impl Into<String>) -> Self {
        Self::primary(key, label).with_destructive(true)
    }

    /// 设置按钮语义变体。
    #[must_use]
    pub const fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// 设置按钮禁用状态。
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 设置是否为高危破坏性操作。
    #[must_use]
    pub const fn with_destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
        self
    }
}

/// 标准模态框自定义底部操作托盘闭包类型别名。
type ModalFooterBuilder<'f> = Box<dyn for<'v> FnOnce(&mut ViewBuilder<'v>) + 'f>;

/// 携带自定义底部操作托盘闭包的 [`StandardModal`] 包装类型（由 [`StandardModal::footer`] 构造）。
pub struct StandardModalWithFooter<'f> {
    modal: StandardModal,
    footer: ModalFooterBuilder<'f>,
}

/// [`ViewBuilder::modal`] 接受的统一模态配置规格（支持直接传入 [`StandardModal`] 或 [`StandardModalWithFooter`]）。
pub struct StandardModalSpec<'f> {
    modal: StandardModal,
    footer: Option<ModalFooterBuilder<'f>>,
}

impl From<StandardModal> for StandardModalSpec<'_> {
    fn from(modal: StandardModal) -> Self {
        Self {
            modal,
            footer: None,
        }
    }
}

impl<'f> From<StandardModalWithFooter<'f>> for StandardModalSpec<'f> {
    fn from(value: StandardModalWithFooter<'f>) -> Self {
        Self {
            modal: value.modal,
            footer: Some(value.footer),
        }
    }
}

/// 声明式标准通用模态框配置（基于 [`ModalDesc`] 与 [`ModalSizePreset`]）。
///
/// 统一封装全屏遮罩、视口定位与安全区钳制（`vp - 32px`）、可选标题栏与关闭按钮、
/// 内容区闭包、双区沉降底部操作托盘以及 `Esc` / 遮罩点击控制，作为 [`ViewBuilder::modal_scrim`] 的标准升级替代品。
#[derive(Clone, Debug, PartialEq)]
pub struct StandardModal {
    /// 模态框根浮层键（接入 `OverlayManager` 退栈与 `AppEvent::OverlayDismissed`）。
    pub key: u64,
    /// 可选自定义遮罩层命中键（`scrim_dismissible == true` 时点击触发 `AppEvent::Click`）。
    pub scrim_key: Option<u64>,
    /// 可选自定义卡片容器键。
    pub card_key: Option<u64>,
    /// 可选自定义关闭按钮键（`show_close_button == true` 时点击触发 `AppEvent::Click`）。
    pub close_key: Option<u64>,
    /// 标准尺寸档位（`Sm` / `Md` / `Lg` / `Xl` / `Full`）。
    pub size: ModalSizePreset,
    /// 可选自定义宽度（高度随内容自适应至 `viewport.y - 32px` 安全区上限）。
    pub custom_width: Option<f32>,
    /// 可选显式固定宽高覆盖（仅供固定画布场景显式选用，仍受 `viewport - 32px` 钳制）。
    pub fixed_size: Option<Vec2>,
    /// 可选标题栏文本。
    pub title: Option<String>,
    /// 无障碍标签（为空时自动回退到 `title`）。
    pub label: String,
    /// 是否显示标题栏关闭按钮（默认 `true`）。
    pub show_close_button: bool,
    /// 是否允许按 `Esc` 关闭（默认 `true`）。
    pub escape_dismissible: bool,
    /// 是否允许点击遮罩层关闭（默认 `true`）。
    pub scrim_dismissible: bool,
    /// 内容区内边距（逻辑像素，默认 `20.0`）。
    pub content_padding: f32,
    /// 可选三档语义内边距预设（非 `None` 时优先于 `content_padding`）。
    pub content_padding_preset: Option<OverlayPaddingPreset>,
    /// 内容区子元素间距（逻辑像素，默认 `12.0`）。
    pub content_gap: f32,
    /// 圆角半径（默认 [`MODAL_RADIUS`] = `8.0`）。
    pub radius: f32,
    /// 背景模糊半径（默认 `0.0`）。
    pub backdrop_blur: f32,
    /// 标题栏高度（默认 `44.0`）。
    pub title_bar_height: f32,
    /// 显式指定的模态焦点陷阱作用域。
    pub focus_scope: Vec<u64>,
    /// 模态卡片在视口内的定位策略（默认 [`ModalPlacement::Center`]）。
    pub placement: ModalPlacement,
    /// 模态框安全默认动作策略（默认 [`DefaultActionPolicy::None`]）。
    pub default_action: Option<DefaultActionPolicy>,
    /// 模态框 `Escape` 处理策略（未设置时由 `escape_dismissible` 推导为 `Dismiss` 或 `StrongModal`）。
    pub escape_policy: Option<EscapePolicy>,
    /// 可选声明式可拖拽调尺寸规格（`None` 时不可拖拽缩放；`StandardAlertDialog` 明确不开放缩放）。
    pub resizable: Option<ResizableSpec>,
    /// 是否处于外部显式拖拽或缩放过渡态（`true` 时触发 ADR-0106 `Translucent` 材质降级）。
    pub is_dragging_or_resizing: bool,
    /// 可选结构化底部操作托盘按钮列表（非空时自动渲染顶部 `1px Token::DIVIDER` + `Token::SURFACE_SUNKEN` 沉降托盘）。
    pub actions: Vec<ModalAction>,
    /// 卡片表面语义角色（普通模态框默认 [`SurfaceRole::Dialog`] 0 模糊实底；左右抽屉为 [`SurfaceRole::Panel`] 亚克力透底）。
    pub surface_role: SurfaceRole,
}

/// 本帧在 [`ViewBuilder::modal`] 中声明、待 `layout_pending` 同帧内容适应测量与局部重排的可缩放标准模态框记录。
#[derive(Clone, Debug)]
pub(crate) struct PendingResizableModal {
    /// 模态浮层根键（已叠加作用域前缀）。
    pub(crate) overlay_key: u64,
    /// 模态卡片世界树节点 ID。
    pub(crate) card_node: NodeId,
    /// 模态卡片定位策略。
    pub(crate) placement: ModalPlacement,
    /// 是否为居中自适应高度模式（保留 `adaptive_scroll_view_with`）。
    pub(crate) uses_adaptive_height: bool,
    /// 默认自适应高度的最小下限（逻辑像素）。
    pub(crate) default_min_adaptive_h: f32,
    /// 未叠加用户期望尺寸时的默认卡片边界（逻辑像素）。
    pub(crate) default_card_bounds: Rect,
    /// 模态卡片内部推入 `pending` 的起止切片范围（用于扫描 `ScrollScopeBegin` 测量未裁切滚动内容）。
    pub(crate) pending_range: (usize, usize),
    /// 缩放增量应用模式（居中为 `SymmetricCenter`，非居中为 `SingleEdge`）。
    pub(crate) mode: ResizeBehaviorMode,
    /// 启用的 8 向缩放热区位掩码。
    pub(crate) resize_edges_mask: u8,
    /// 可缩放规格（含 `UiStateScope`、`PopupMaxSizePolicy` 与双击复位开关）。
    pub(crate) spec: ResizableSpec,
    /// 本帧挂载在模态卡片子树内的 `(手柄方向, 已加作用域手柄节点键, 热区节点 ID)` 列表。
    pub(crate) handles: Vec<(ResizeHandle, u64, NodeId)>,
}

/// 经 `layout_pending` 同帧内容适应重排与热区同步后产出的可缩放标准模态框唯一真值元数据。
#[derive(Clone, Debug)]
pub(crate) struct RegisteredResizableModal {
    /// 模态浮层根键（已叠加作用域前缀）。
    pub(crate) overlay_key: u64,
    /// 缩放增量应用模式（居中为 `SymmetricCenter`，非居中为 `SingleEdge`）。
    pub(crate) mode: ResizeBehaviorMode,
    /// 本帧模态卡片最终有效布局矩形（逻辑像素）。
    pub(crate) card_rect: Rect,
    /// 当帧唯一真值动态缩放边界（用于拖拽起手零跳变与实时钳制）。
    pub(crate) bounds: ResolvedResizeBounds,
    /// 可缩放规格（含 `UiStateScope`、`PopupMaxSizePolicy` 与双击复位开关）。
    pub(crate) spec: ResizableSpec,
    /// 本帧挂载在模态卡片子树内的 `(手柄方向, 已加作用域手柄节点键)` 列表。
    pub(crate) handles: Vec<(ResizeHandle, u64)>,
}

impl StandardModal {
    /// 使用指定根键与 [`ModalSizePreset`] 创建标准通用模态框。
    #[must_use]
    pub fn new(key: u64, size: ModalSizePreset) -> Self {
        Self {
            key,
            scrim_key: None,
            card_key: None,
            close_key: None,
            size,
            custom_width: None,
            fixed_size: None,
            title: None,
            label: String::new(),
            show_close_button: true,
            escape_dismissible: true,
            scrim_dismissible: true,
            content_padding: 20.0,
            content_padding_preset: None,
            content_gap: 12.0,
            radius: MODAL_RADIUS,
            backdrop_blur: 0.0,
            title_bar_height: 44.0,
            focus_scope: Vec::new(),
            placement: ModalPlacement::Center,
            default_action: None,
            escape_policy: None,
            resizable: None,
            is_dragging_or_resizing: false,
            actions: Vec::new(),
            surface_role: SurfaceRole::Dialog,
        }
    }

    /// 从底层 [`ModalDesc`] 桥接构造标准通用模态框。
    #[must_use]
    pub fn from_desc(key: u64, desc: &ModalDesc) -> Self {
        let mut out = Self::new(key, ModalSizePreset::Md).close_button(desc.close_button);
        out.radius = desc.radius;
        out.backdrop_blur = desc.backdrop_blur;
        out.title_bar_height = desc.title_bar_height;
        if !desc.label.is_empty() {
            out.label = desc.label.clone();
            out.title = Some(desc.label.clone());
        }
        if desc.rect.width() > 0.0
            && desc.rect.height() > 0.0
            && desc.rect.width().is_finite()
            && desc.rect.height().is_finite()
        {
            out.fixed_size = Some(Vec2::new(desc.rect.width(), desc.rect.height()));
        }
        out
    }

    /// 设置可选标题栏文本。
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        let title = title.into();
        if self.label.is_empty() {
            self.label = title.clone();
        }
        self.title = Some(title);
        self
    }

    /// 设置无障碍标签。
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 切换标准尺寸档位。
    #[must_use]
    pub fn size(mut self, size: ModalSizePreset) -> Self {
        self.size = size;
        self.custom_width = None;
        self.fixed_size = None;
        self
    }

    /// 设置自定义目标宽度并保持高度随内容自适应（受 `viewport - 32px` 安全区钳制）。
    #[must_use]
    pub fn with_width(mut self, width: f32) -> Self {
        self.custom_width = Some(width);
        self.fixed_size = None;
        self
    }

    /// 显式覆盖为固定宽高（仅供固定画布场景选用，仍受 `viewport - 32px` 钳制）。
    #[must_use]
    pub fn fixed_size(mut self, width: f32, height: f32) -> Self {
        self.fixed_size = Some(Vec2::new(width, height));
        self.custom_width = None;
        self
    }

    /// 判断当前模态框在运行时是否采用内容自适应高度模型。
    ///
    /// - 显式指定 [`Self::fixed_size`]、使用 [`ModalSizePreset::Full`] 或非居中定位
    ///   （如 `DockedLeft` / `DockedRight` 全高拉满）时返回 `false`；
    /// - 居中定位的 `Sm / Md / Lg / Xl` 档位与 [`Self::with_width`] 返回 `true`。
    #[must_use]
    pub const fn uses_adaptive_height(&self) -> bool {
        if self.fixed_size.is_some() {
            return false;
        }
        if !matches!(self.placement, ModalPlacement::Center) {
            return false;
        }
        self.custom_width.is_some() || self.size.is_adaptive_height()
    }

    /// 控制是否显示标题栏关闭按钮。
    #[must_use]
    pub fn close_button(mut self, show: bool) -> Self {
        self.show_close_button = show;
        self
    }

    /// 设置自定义关闭按钮键。
    #[must_use]
    pub fn close_key(mut self, key: u64) -> Self {
        self.close_key = Some(key);
        self
    }

    /// 设置自定义遮罩层命中键。
    #[must_use]
    pub fn scrim_key(mut self, key: u64) -> Self {
        self.scrim_key = Some(key);
        self
    }

    /// 设置自定义卡片容器键。
    #[must_use]
    pub fn card_key(mut self, key: u64) -> Self {
        self.card_key = Some(key);
        self
    }

    /// 控制是否允许按 `Esc` 关闭。
    #[must_use]
    pub fn escape_dismissible(mut self, enabled: bool) -> Self {
        self.escape_dismissible = enabled;
        self
    }

    /// 控制是否允许点击遮罩层关闭。
    #[must_use]
    pub fn scrim_dismissible(mut self, enabled: bool) -> Self {
        self.scrim_dismissible = enabled;
        self
    }

    /// 设置内容区内边距（逻辑像素，同时清除三档语义内边距预设）。
    #[deprecated(
        note = "Use `StandardModal::content_padding_preset(OverlayPaddingPreset)` instead of raw pixel padding."
    )]
    #[must_use]
    pub fn content_padding(mut self, padding: f32) -> Self {
        self.content_padding = padding;
        self.content_padding_preset = None;
        self
    }

    /// 设置三档语义内容区内边距预设（ADR-0126）。
    #[must_use]
    pub const fn content_padding_preset(mut self, preset: OverlayPaddingPreset) -> Self {
        self.content_padding_preset = Some(preset);
        self
    }

    /// 解析最终生效的内容区内边距（优先采用 [`Self::content_padding_preset`]）。
    #[must_use]
    pub fn resolved_content_padding(&self) -> Edges {
        match self.content_padding_preset {
            Some(preset) => preset.to_edges(),
            None => Edges::all(self.content_padding.max(0.0)),
        }
    }

    /// 设置内容区子元素间距（逻辑像素）。
    #[must_use]
    pub fn content_gap(mut self, gap: f32) -> Self {
        self.content_gap = gap;
        self
    }

    /// 设置卡片圆角半径。
    #[deprecated(
        note = "Modal corner radius is fixed to the 8dp Fluent 2 standard; custom radius overrides will be removed in a future release."
    )]
    #[must_use]
    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    /// 设置背景模糊半径。
    #[deprecated(
        note = "Modal and drawer backdrop blur is managed by `SurfaceChrome` and `SurfaceRole`; raw blur overrides will be removed in a future release."
    )]
    #[must_use]
    pub fn backdrop_blur(mut self, blur: f32) -> Self {
        self.backdrop_blur = blur;
        self
    }

    /// 设置结构化底部操作托盘按钮列表（首选入口）。
    ///
    /// 非空时将在正文下方固定渲染顶部 `1px Token::DIVIDER` 分割线与 `Token::SURFACE_SUNKEN`
    /// 沉降底色托盘，并自动保证单个模态框内最多仅保留 1 个 `Primary` 主 CTA。
    #[must_use]
    pub fn actions(mut self, actions: impl Into<Vec<ModalAction>>) -> Self {
        self.actions = actions.into();
        self
    }

    /// 追加单个结构化底部操作按钮。
    #[must_use]
    pub fn action(mut self, action: ModalAction) -> Self {
        self.actions.push(action);
        self
    }

    /// 附加自定义底部操作托盘闭包（作为 `.actions(...)` 的结构化兜底入口）。
    ///
    /// 托盘同样固定带有顶部 `1px Token::DIVIDER` 分割线与 `Token::SURFACE_SUNKEN` 沉降底色；
    /// 若同时配置了 `.actions(...)`，自定义内容将位于托盘左侧、结构化按钮位于右侧。
    #[must_use]
    pub fn footer<'f>(
        self,
        build_footer: impl for<'v> FnOnce(&mut ViewBuilder<'v>) + 'f,
    ) -> StandardModalWithFooter<'f> {
        StandardModalWithFooter {
            modal: self,
            footer: Box::new(build_footer),
        }
    }

    /// 设置模态焦点陷阱内的可聚焦控件键列表。
    #[must_use]
    pub fn focus_scope(mut self, scope: Vec<u64>) -> Self {
        self.focus_scope = scope;
        self
    }

    /// 设置模态卡片在视口内的定位策略。
    #[must_use]
    pub fn placement(mut self, placement: ModalPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// 快捷设为贴靠视口左侧定位（垂直居中）。
    #[must_use]
    pub fn docked_left(mut self, margin: f32) -> Self {
        self.placement = ModalPlacement::DockedLeft { margin };
        self
    }

    /// 快捷设为贴靠视口右侧定位（垂直居中）。
    #[must_use]
    pub fn docked_right(mut self, margin: f32) -> Self {
        self.placement = ModalPlacement::DockedRight { margin };
        self
    }

    /// 构造左侧停靠抽屉的 [`StandardModal`] 语义配置（与 [`Self::drawer_right`] 完全对称）。
    #[must_use]
    pub fn drawer_left(scrim_key: u64, drawer_key: u64, width: f32) -> Self {
        Self::drawer_on_side(
            scrim_key,
            drawer_key,
            width,
            ModalPlacement::DockedLeft { margin: 0.0 },
        )
    }

    /// 构造右侧停靠抽屉的 [`StandardModal`] 语义配置（与 [`Self::drawer_left`] 完全对称）。
    #[must_use]
    pub fn drawer_right(scrim_key: u64, drawer_key: u64, width: f32) -> Self {
        Self::drawer_on_side(
            scrim_key,
            drawer_key,
            width,
            ModalPlacement::DockedRight { margin: 0.0 },
        )
    }

    /// 左右停靠抽屉共享的基础配置构造器，确保双侧在材质、内边距、焦点陷阱、
    /// `EscapePolicy`、`DefaultActionPolicy` 与 `ResizableSpec` 入口上语义完全一致。
    fn drawer_on_side(
        scrim_key: u64,
        drawer_key: u64,
        width: f32,
        placement: ModalPlacement,
    ) -> Self {
        let mut cfg = Self::new(scrim_key, ModalSizePreset::Sm)
            .scrim_key(scrim_key)
            .card_key(drawer_key)
            .with_width(width)
            .placement(placement)
            .close_button(false)
            .scrim_dismissible(true)
            .escape_policy(EscapePolicy::Dismiss)
            .default_action(DefaultActionPolicy::None)
            .content_padding_preset(OverlayPaddingPreset::Comfortable)
            .label("Drawer");
        cfg.surface_role = SurfaceRole::Panel;
        cfg
    }

    /// 快捷设为锚定到指定视口矩形定位（自动防越界钳制）。
    #[must_use]
    pub fn anchored(mut self, anchor: Rect) -> Self {
        self.placement = ModalPlacement::Anchored(anchor);
        self
    }

    /// 解析遮罩层键。
    #[must_use]
    pub const fn resolved_scrim_key(&self) -> u64 {
        match self.scrim_key {
            Some(k) => k,
            None => mix_key(self.key, 0x4D4F_4441_4C5F_5343),
        }
    }

    /// 显式设置模态框安全默认动作策略。
    #[must_use]
    pub fn default_action(mut self, policy: DefaultActionPolicy) -> Self {
        self.default_action = Some(policy);
        self
    }

    /// 显式设置模态框 `Escape` 策略（设为 `StrongModal` 时同步禁用 `escape_dismissible`）。
    #[must_use]
    pub fn escape_policy(mut self, policy: EscapePolicy) -> Self {
        self.escape_policy = Some(policy);
        self.escape_dismissible = matches!(policy, EscapePolicy::Dismiss);
        self
    }

    /// 解析最终生效的安全默认动作策略。
    #[must_use]
    pub const fn resolved_default_action(&self) -> DefaultActionPolicy {
        match self.default_action {
            Some(policy) => policy,
            None => DefaultActionPolicy::None,
        }
    }

    /// 解析最终生效的 `Escape` 策略。
    #[must_use]
    pub const fn resolved_escape_policy(&self) -> EscapePolicy {
        match self.escape_policy {
            Some(policy) => policy,
            None if self.escape_dismissible => EscapePolicy::Dismiss,
            None => EscapePolicy::StrongModal,
        }
    }

    /// 解析卡片容器键。
    #[must_use]
    pub const fn resolved_card_key(&self) -> u64 {
        match self.card_key {
            Some(k) => k,
            None => mix_key(self.key, 0x4D4F_4441_4C5F_4344),
        }
    }

    /// 解析关闭按钮键。
    #[must_use]
    pub const fn resolved_close_key(&self) -> u64 {
        match self.close_key {
            Some(k) => k,
            None => mix_key(self.key, 0x4D4F_4441_4C5F_434C),
        }
    }

    /// 启用可拖拽调尺寸并绑定显式 [`ResizableSpec`]（强制显式声明 [`crate::UiStateScope`]）。
    #[must_use]
    pub fn with_resizable(mut self, spec: ResizableSpec) -> Self {
        self.resizable = Some(spec);
        self
    }

    /// 显式标记模态框是否处于拖拽或缩放过渡态（触发 ADR-0106 `Translucent` 材质降级）。
    #[must_use]
    pub fn dragging_or_resizing(mut self, active: bool) -> Self {
        self.is_dragging_or_resizing = active;
        self
    }

    /// 返回当前 [`ModalPlacement`] 对应的缩放增量应用模式：
    /// - [`ModalPlacement::Center`]：[`ResizeBehaviorMode::SymmetricCenter`]（八向对称保居中）；
    /// - 非居中摆放：[`ResizeBehaviorMode::SingleEdge`]（自由侧单边扩展）。
    #[must_use]
    pub const fn resize_behavior_mode(&self) -> ResizeBehaviorMode {
        match self.placement {
            ModalPlacement::Center => ResizeBehaviorMode::SymmetricCenter,
            ModalPlacement::DockedRight { .. }
            | ModalPlacement::DockedLeft { .. }
            | ModalPlacement::DockedBottom { .. }
            | ModalPlacement::Anchored(_) => ResizeBehaviorMode::SingleEdge,
        }
    }

    /// 按当前 [`ModalPlacement`] 与 [`ResizableSpec::edges`] 解析实际启用的 8 位手柄掩码。
    #[must_use]
    pub const fn resolve_resize_edges_mask(&self) -> u8 {
        let Some(spec) = &self.resizable else {
            return 0;
        };
        match spec.edges {
            ResizeEdges::Mask(bits) => bits,
            ResizeEdges::AutoFromPlacement => match self.placement {
                ModalPlacement::Center => 0xFF,
                ModalPlacement::DockedRight { .. } => {
                    ResizeHandle::Left.bit()
                        | ResizeHandle::Top.bit()
                        | ResizeHandle::Bottom.bit()
                        | ResizeHandle::TopLeft.bit()
                        | ResizeHandle::BottomLeft.bit()
                }
                ModalPlacement::DockedLeft { .. } => {
                    ResizeHandle::Right.bit()
                        | ResizeHandle::Top.bit()
                        | ResizeHandle::Bottom.bit()
                        | ResizeHandle::TopRight.bit()
                        | ResizeHandle::BottomRight.bit()
                }
                ModalPlacement::DockedBottom { .. } => {
                    ResizeHandle::Top.bit()
                        | ResizeHandle::Left.bit()
                        | ResizeHandle::Right.bit()
                        | ResizeHandle::TopLeft.bit()
                        | ResizeHandle::TopRight.bit()
                }
                ModalPlacement::Anchored(_) => 0xFF,
            },
        }
    }

    /// 估算自适应高度模态框首帧卡片矩形（首帧布局完成前避免按整屏安全区高度估算遮罩命中与 A11y 边界）。
    #[must_use]
    pub fn estimate_first_frame_rect(&self, viewport: Vec2) -> Rect {
        let bounds = self.resolve_card_rect(viewport);
        if !self.uses_adaptive_height() {
            return bounds;
        }
        let est_h = (bounds.width() * 0.75)
            .clamp(240.0, 560.0)
            .min(bounds.height());
        let vp_h = viewport.y.max(0.0);
        Rect::new(
            bounds.origin.x,
            ((vp_h - est_h) * 0.5).max(0.0),
            bounds.width(),
            est_h,
        )
    }

    /// 在给定视口尺寸下按 [`ModalPlacement`] 计算钳制于视口安全区内的默认卡片矩形。
    #[must_use]
    pub fn resolve_card_rect(&self, viewport: Vec2) -> Rect {
        self.resolve_card_rect_with_desired_size(viewport, None)
    }

    /// 在给定视口尺寸与可选用户期望尺寸（`desired_size`）下计算当帧有效卡片矩形（`effective_size`）。
    ///
    /// 当存在用户期望尺寸且配置了 [`ResizableSpec`] 时，仅做纯计算钳制（`[min_size, max_size]`
    /// 与 `viewport - 32px`），绝不覆写或污染作用域中保存的 `desired_size`。
    #[must_use]
    pub fn resolve_card_rect_with_desired_size(
        &self,
        viewport: Vec2,
        desired_size: Option<crate::persistence::AxisDesiredSize>,
    ) -> Rect {
        let vp_w = viewport.x.max(0.0);
        let vp_h = viewport.y.max(0.0);
        let vp_rect = Rect::new(0.0, 0.0, vp_w, vp_h);
        let safe_max_w = (vp_w - DIALOG_VIEWPORT_INSET).max(200.0).min(vp_w.max(0.0));
        let safe_max_h = (vp_h - DIALOG_VIEWPORT_INSET).max(160.0).min(vp_h.max(0.0));
        let default_centered = if let Some(fixed) = self.fixed_size {
            let w = fixed.x.max(200.0).min(safe_max_w);
            let h = fixed.y.max(160.0).min(safe_max_h);
            Rect::new((vp_w - w) * 0.5, (vp_h - h) * 0.5, w, h)
        } else if let Some(custom_w) = self.custom_width {
            let w = custom_w.max(200.0).min(safe_max_w);
            let h = safe_max_h;
            Rect::new((vp_w - w) * 0.5, (vp_h - h) * 0.5, w, h)
        } else {
            self.size.resolve_centered_rect(vp_rect)
        };
        let centered = if let (Some(desired), Some(spec)) = (desired_size, &self.resizable) {
            let bounds = crate::resizable_popup::ResolvedResizeBounds::from_viewport(
                spec,
                default_centered.size,
                viewport,
                DIALOG_VIEWPORT_INSET * 0.5,
            );
            let clamped = spec.resolve_effective_size(desired, bounds);
            let w = clamped.width.unwrap_or(default_centered.width());
            let h = clamped.height.unwrap_or(default_centered.height());
            Rect::new((vp_w - w) * 0.5, (vp_h - h) * 0.5, w, h)
        } else {
            default_centered
        };
        let w = centered.width();
        let h = centered.height();

        match self.placement {
            ModalPlacement::Center => centered,
            ModalPlacement::DockedRight { margin } => {
                let safe_margin = if margin.is_finite() {
                    margin.max(0.0)
                } else {
                    0.0
                };
                let x = (vp_w - w - safe_margin).max(0.0);
                let y = ((vp_h - h) * 0.5).max(0.0);
                Rect::new(x, y, w, h)
            }
            ModalPlacement::DockedLeft { margin } => {
                let safe_margin = if margin.is_finite() {
                    margin.max(0.0)
                } else {
                    0.0
                };
                let max_x = (vp_w - w).max(0.0);
                let x = safe_margin.min(max_x);
                let y = ((vp_h - h) * 0.5).max(0.0);
                Rect::new(x, y, w, h)
            }
            ModalPlacement::DockedBottom { margin } => {
                let safe_margin = if margin.is_finite() {
                    margin.max(0.0)
                } else {
                    0.0
                };
                let x = ((vp_w - w) * 0.5).max(0.0);
                let y = (vp_h - h - safe_margin).max(0.0);
                Rect::new(x, y, w, h)
            }
            ModalPlacement::Anchored(anchor) => {
                let inset = DIALOG_VIEWPORT_INSET * 0.5;
                let min_x = inset.min((vp_w - w).max(0.0));
                let max_x = (vp_w - inset - w).max(min_x);
                let anchor_x = if anchor.origin.x.is_finite() {
                    anchor.origin.x
                } else {
                    min_x
                };
                let x = anchor_x.clamp(min_x, max_x);

                let min_y = inset.min((vp_h - h).max(0.0));
                let max_y = (vp_h - inset - h).max(min_y);
                let anchor_top = if anchor.origin.y.is_finite() {
                    anchor.origin.y
                } else {
                    min_y
                };
                let anchor_bottom = {
                    let b = anchor.max().y;
                    if b.is_finite() { b } else { anchor_top }
                };
                let below_y = anchor_bottom + MODAL_ANCHOR_GAP;
                let raw_y = if below_y + h <= vp_h - inset {
                    below_y
                } else {
                    anchor_top - MODAL_ANCHOR_GAP - h
                };
                let y = if raw_y.is_finite() {
                    raw_y.clamp(min_y, max_y)
                } else {
                    min_y
                };
                Rect::new(x, y, w, h)
            }
        }
    }

    /// 生成对应的底层 [`ModalDesc`]。
    #[must_use]
    pub fn to_modal_desc(&self, viewport: Vec2) -> ModalDesc {
        let mut desc = ModalDesc::new(self.resolve_card_rect(viewport));
        let a11y_label = if !self.label.is_empty() {
            self.label.clone()
        } else {
            self.title.clone().unwrap_or_default()
        };
        desc.label = a11y_label;
        desc.radius = self.radius;
        desc.backdrop_blur = self.backdrop_blur;
        desc.close_button = self.show_close_button;
        desc.title_bar_height = self.title_bar_height;
        desc
    }
}

// ============================================================================
// ViewBuilder 扩展方法
// ============================================================================

/// 模态遮罩层登记与装配参数（供 [`ViewBuilder::open_modal_scrim_layer`] 复用）。
struct ModalScrimSpec {
    /// 逻辑浮层根键（未加作用域前缀）。
    overlay_key: u64,
    /// 遮罩层容器键。
    scrim_key: u64,
    /// 卡片区域矩形（写入 `OverlayEntry::modal`）。
    card_rect: Rect,
    /// 已加作用域前缀的模态焦点陷阱控件键列表。
    scoped_focus: Vec<u64>,
    /// 首次打开或当前焦点落于作用域外时应聚焦的控件键（未加作用域前缀）。
    initial_focus_key: Option<u64>,
    /// 是否允许按 `Esc` 退栈关闭。
    escape_dismissible: bool,
    /// `Escape` 处理策略（`Dismiss` 或 `StrongModal`）。
    escape_policy: EscapePolicy,
    /// 安全默认动作策略（未加作用域前缀的按钮键）。
    default_action: DefaultActionPolicy,
    /// 是否允许点击遮罩层触发交互关闭。
    scrim_dismissible: bool,
    /// 是否在遮罩层容器上启用 flex 居中（`Center` 为 `true`，非居中绝对定位为 `false`）。
    center_children: bool,
}

impl<'a> ViewBuilder<'a> {
    /// 统一封装模态浮层入栈、焦点初始化、`ZBand::Modal` 深度解析与遮罩容器装配。
    fn open_modal_scrim_layer(
        &mut self,
        spec: ModalScrimSpec,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let effective_key = self.scoped_key(spec.overlay_key);
        self.declared_overlays.insert(effective_key);
        if self.overlays.is_dismissed(effective_key) {
            return self.world.root();
        }

        let was_open = self.overlays.stack().contains(effective_key);
        let modal_scope_id = unbound_input::ScopeId::from_raw(effective_key);
        let scoped_default_action = match spec.default_action {
            DefaultActionPolicy::Confirm(target) => {
                DefaultActionPolicy::Confirm(self.scoped_key(target))
            }
            DefaultActionPolicy::CancelSafe(target) => {
                DefaultActionPolicy::CancelSafe(self.scoped_key(target))
            }
            DefaultActionPolicy::None => DefaultActionPolicy::None,
        };
        let entry = OverlayEntry::modal(effective_key, spec.card_rect, modal_scope_id)
            .with_default_action(scoped_default_action)
            .with_escape_policy(spec.escape_policy);
        let _ = self.overlays.open_declared_with_escape_policy(
            entry,
            spec.escape_dismissible,
            spec.escape_policy,
            self.focus,
        );

        if let Some(init_key) = spec.initial_focus_key {
            let current_in_scope = self.focus.focused().is_some_and(|focused| {
                spec.scoped_focus.contains(&focused.raw())
                    || self
                        .focus
                        .is_focus_within(self.collector.focus_tree(), modal_scope_id)
            });
            if !was_open || !current_in_scope {
                let scoped_init = self.scoped_key(init_key);
                self.focus.request_focus(
                    unbound_input::FocusId::new(scoped_init),
                    FocusCause::Programmatic,
                );
            }
        }

        let vp = self.ctx.viewport;
        let modal_z = self.resolve_modal_z_index(effective_key);
        let mut scrim_desc = RawNodeDesc::container()
            .absolute()
            .size(vp.x, vp.y)
            .z_index(i32::from(modal_z))
            .portal_root()
            .fill_token(u32::from(Token::SCRIM.raw()));
        if spec.center_children {
            scrim_desc = scrim_desc.align(Align::Center).justify(Justify::Center);
        }
        if spec.scrim_dismissible {
            scrim_desc = scrim_desc
                .flags(NodeFlags::INTERACTIVE)
                .cursor_icon(NodeCursorIcon::Default);
        }

        let scoped_scrim_key = self.scoped_key(spec.scrim_key);
        if scoped_scrim_key != effective_key {
            self.collector
                .hit_owners
                .push((scoped_scrim_key, effective_key));
        }
        let scope = unbound_input::FocusScope::new(modal_scope_id)
            .with_navigation(unbound_input::TabNavigationMode::Cycle);
        self.focus_scope(scope, |vb| {
            if spec.scrim_dismissible {
                let scrim_intent = SemanticIntent::new(Role::Button, "Dismiss dialog")
                    .with_actions(A11yActions::single(A11yAction::Click));
                vb.container_semantic(spec.scrim_key, scrim_desc, scrim_intent, build);
            } else {
                vb.container(spec.scrim_key, scrim_desc, build);
            }
        });
        self.node_keys
            .get(&self.scoped_key(spec.scrim_key))
            .copied()
            .unwrap_or_else(|| self.world.root())
    }

    /// 在模态遮罩层内为已创建的模态卡片或抽屉容器插入统一的 [`unbound_widgets::SurfaceChrome`] 底板
    /// （`card_z = overlay.z_base + 10`）。
    ///
    /// - 模态对话框与确认弹窗使用 [`SurfaceRole::Dialog`]（0 模糊高对比实底）；
    /// - 左右停靠抽屉使用 [`SurfaceRole::Panel`]（亚克力透底）；
    /// - 阴影统一归口至 [`OverlayElevationTier::Modal`]（`40.0dp`）。
    ///
    /// 确保 `scrim_z (z_base) < card_surface_z (z_base + 10) < card_hit_z (z_base + 11) < child_z`。
    #[expect(clippy::too_many_arguments)]
    pub(crate) fn insert_modal_card_surface_chrome(
        &mut self,
        surface_insert_idx: usize,
        card_node: NodeId,
        effective_card_key: u64,
        role: SurfaceRole,
        radius: f32,
        elevation: OverlayElevationTier,
        border_width: f32,
        surface_override: Option<unbound_widgets::SurfaceOverride>,
    ) -> u16 {
        let card_z = self.z_base.saturating_add(10);
        let chrome = unbound_widgets::SurfaceChrome::new(role, Rect::ZERO, card_z)
            .with_node(effective_card_key)
            .with_radius(radius)
            .with_elevation(elevation)
            .with_border_width(border_width)
            .with_override_opt(surface_override);
        // 若容器自身在 `surface_insert_idx` 处前置推入了同键 `InteractiveHit`，
        // 将 `SurfaceChrome` 紧跟其后（仍位于 `ClipScopeBegin` 与子控件之前）插入，
        // 避免零图元的 `InteractiveHit` 覆写 `node_spans[effective_card_key]` 为空区间。
        let mut insert_at = surface_insert_idx.min(self.pending.len());
        while insert_at < self.pending.len()
            && self.pending[insert_at].key == effective_card_key
            && matches!(
                self.pending[insert_at].spec,
                crate::WidgetSpec::InteractiveHit { .. }
            )
        {
            insert_at += 1;
        }
        self.pending.insert(
            insert_at,
            crate::PendingWidget {
                key: effective_card_key,
                node: card_node,
                spec: crate::WidgetSpec::SurfaceChrome(chrome),
                z_base: card_z,
            },
        );
        card_z
    }

    /// 沿父链推导当前节点可用的最大折行宽度（逻辑像素）。
    ///
    /// 结合显式祖先像素/百分比宽度、累计水平内边距/边框以及上一帧已求解布局矩形，
    /// 确保首帧与后续帧均能按父容器宽度正确折行且绝不超出右边界。
    fn resolve_wrapped_max_width(&self, key: u64) -> f32 {
        let mut pad_x = 0.0_f32;
        let mut scale_x = 1.0_f32;
        let mut ancestor_limit: Option<f32> = None;
        let mut cur = self.parent;
        let mut hops = 0usize;

        while hops < 64 {
            let Some(node) = self.world.get(cur) else {
                break;
            };
            pad_x += node.desc.padding.left.max(0.0)
                + node.desc.padding.right.max(0.0)
                + node.desc.border_width.max(0.0) * 2.0;

            let unit = DimUnit::from_u8(node.desc.width.unit);
            if unit == DimUnit::Px
                && node.desc.width.value.is_finite()
                && node.desc.width.value > 0.0
            {
                let inner = (node.desc.width.value * scale_x - pad_x).max(1.0);
                ancestor_limit = Some(ancestor_limit.map_or(inner, |prev| prev.min(inner)));
                break;
            }
            if unit == DimUnit::Percent
                && node.desc.width.value.is_finite()
                && node.desc.width.value > 0.0
            {
                scale_x *= (node.desc.width.value / 100.0).clamp(0.0, 1.0);
            }

            let max_unit = DimUnit::from_u8(node.desc.max_width.unit);
            if max_unit == DimUnit::Px
                && node.desc.max_width.value.is_finite()
                && node.desc.max_width.value > 0.0
            {
                let inner = (node.desc.max_width.value * scale_x - pad_x).max(1.0);
                ancestor_limit = Some(ancestor_limit.map_or(inner, |prev| prev.min(inner)));
            }

            if node.parent == cur {
                break;
            }
            cur = node.parent;
            hops += 1;
        }

        let fallback =
            ancestor_limit.unwrap_or_else(|| (self.ctx.viewport.x * scale_x - pad_x).max(1.0));
        let prev_w = self
            .widget_rect(key)
            .map(|r| r.width())
            .filter(|w| w.is_finite() && *w > 1.0);

        match (prev_w, ancestor_limit) {
            (Some(pw), Some(al)) => pw.min(al).max(1.0),
            (Some(pw), None) => pw.max(1.0),
            (None, _) => fallback.max(1.0),
        }
    }

    /// 放置按父容器最大宽度自动折行的多行文本（自定义样式与语义颜色令牌）。
    ///
    /// 正确处理中英文混排、显式换行以及超长无空格字符串（如长文件路径或连续数字报错），
    /// 绝不穿出父容器右边界；不影响现有单行 [`Self::text_primary`] / [`Self::text_muted`] 语义。
    pub fn text_wrapped_with(
        &mut self,
        key: u64,
        text: impl Into<String>,
        style: TextStyle,
        color: Token,
    ) -> NodeId {
        let text = text.into();
        let max_width_hint = self.resolve_wrapped_max_width(key);
        let mut desc = RawNodeDesc::container()
            .key(key)
            .width(Dim::percent(100.0))
            .flags(NodeFlags::WRAP);
        desc.min_width = Dim::px(0.0);
        desc.flex_shrink = 0.0;
        let widget = WrappedTextDesc::new(text.clone(), style, color, max_width_hint);
        let node = self.add_with_layout(key, desc, widget);
        self.world.set_text(node, text);
        node
    }

    /// 放置主前景色（`Token::TEXT_PRIMARY`）自动折行多行文本。
    pub fn text_wrapped(
        &mut self,
        key: u64,
        text: impl Into<String>,
        size: f32,
        weight: u16,
    ) -> NodeId {
        let mut style = TextStyle::sized(size);
        style.weight = weight;
        self.text_wrapped_with(key, text, style, Token::TEXT_PRIMARY)
    }

    /// 放置次级柔和色（`Token::TEXT_SECONDARY`）自动折行多行文本。
    pub fn text_wrapped_muted(&mut self, key: u64, text: impl Into<String>, size: f32) -> NodeId {
        let style = TextStyle::sized(size);
        self.text_wrapped_with(key, text, style, Token::TEXT_SECONDARY)
    }

    /// 声明标准确认弹窗（全屏遮罩、严重级别图标、可滚动折行正文、2~3 操作按钮、可选勾选槽位、
    /// `Esc` 控制与高危安全默认焦点）。
    pub fn alert_dialog(&mut self, mut dialog: StandardAlertDialog) -> NodeId {
        let builtin = unbound_widgets::BuiltinWidgetLabels::for_locale(self.ctx.locale);
        if dialog.cancel.label == "Cancel" {
            dialog.cancel.label = builtin.cancel.to_owned();
        }
        if dialog.confirm.label == "Confirm" {
            dialog.confirm.label = builtin.confirm.to_owned();
        }
        let card_bounds = dialog.resolve_card_rect(self.ctx.viewport);
        let raw_scope = dialog.focus_scope();
        let scoped_focus: Vec<u64> = raw_scope.iter().map(|&k| self.scoped_key(k)).collect();
        let card_key = dialog.resolved_card_key();
        let effective_card_rect = self
            .widget_rect(card_key)
            .filter(|r| {
                r.width() > 0.0
                    && r.height() > 0.0
                    && r.max().x <= self.ctx.viewport.x + 0.5
                    && r.max().y <= self.ctx.viewport.y + 0.5
            })
            .unwrap_or_else(|| dialog.estimate_first_frame_rect(self.ctx.viewport));
        let is_destructive = dialog.is_destructive();
        // 高危 `Destructive` 操作严禁将初始焦点落在危险确认按钮上（由 `resolved_initial_focus_key` 强制纠偏）。
        let spec = ModalScrimSpec {
            overlay_key: dialog.key,
            scrim_key: dialog.resolved_scrim_key(),
            card_rect: effective_card_rect,
            scoped_focus,
            initial_focus_key: dialog.resolved_initial_focus_key(),
            escape_dismissible: dialog.escape_dismissible,
            escape_policy: dialog.resolved_escape_policy(),
            default_action: dialog.resolved_default_action(),
            scrim_dismissible: dialog.scrim_dismissible,
            center_children: true,
        };

        self.open_modal_scrim_layer(spec, |overlay| {
            let mut card_desc = RawNodeDesc::container()
                .column()
                .width(Dim::px(card_bounds.width()))
                .height(Dim::AUTO)
                .padding(Edges::ZERO)
                .gap(0.0)
                .radius(DIALOG_RADIUS)
                .flags(NodeFlags::CLIP | NodeFlags::INTERACTIVE)
                .stop_pointer_bubble()
                .cursor_icon(NodeCursorIcon::Default);
            card_desc.min_height = Dim::px(140.0_f32.min(card_bounds.height()));
            card_desc.max_height = Dim::px(card_bounds.height());
            let surface_insert_idx = overlay.pending.len();
            let effective_card_key = overlay.scoped_key(card_key);

            let card_node = overlay.container(card_key, card_desc, |card| {
                // 上半区：标题、正文与可选勾选槽位（保留标准 DIALOG_PADDING 内边距）。
                let mut content_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .padding(Edges::all(DIALOG_PADDING))
                    .gap(14.0)
                    .flags(NodeFlags::CLIP);
                content_desc.flex_shrink = 1.0;
                content_desc.min_height = Dim::px(0.0);
                card.container(mix_key(dialog.key, 9), content_desc, |content| {
                    // 头部：可选严重级别图标 + 自动折行标题。
                    let mut header_desc = RawNodeDesc::container()
                        .row()
                        .width(Dim::percent(100.0))
                        .align(Align::Center)
                        .gap(12.0);
                    header_desc.flex_shrink = 0.0;
                    content.container(mix_key(dialog.key, 1), header_desc, |hdr| {
                        if dialog.show_severity_badge {
                            hdr.add(
                                mix_key(dialog.key, 2),
                                AlertSeverityBadge {
                                    severity: dialog.severity,
                                    size: DIALOG_ICON,
                                    z: 706,
                                },
                            );
                        }
                        hdr.col_grow(mix_key(dialog.key, 3), 0.0, |title_col| {
                            title_col.text_wrapped(
                                mix_key(dialog.key, 4),
                                dialog.title.as_str(),
                                17.0,
                                600,
                            );
                        });
                    });

                    // 正文：自动折行 + 按需垂直滚动（遵循 ADR-0062 显式声明瞬态滚动策略）。
                    let body_scroll_desc =
                        RawNodeDesc::container().column().width(Dim::percent(100.0));
                    content.adaptive_scroll_view_with(
                        mix_key(dialog.key, 5),
                        body_scroll_desc,
                        unbound_widgets::ScrollPersistence::Ephemeral,
                        |body| {
                            body.text_wrapped_muted(
                                mix_key(dialog.key, 6),
                                dialog.message.as_str(),
                                14.0,
                            );
                        },
                    );

                    // 可选底部勾选槽位（受 `NeverSuppress` 安全护栏保护）。
                    if let Some(cb) = dialog.effective_checkbox() {
                        let cb_desc = CheckboxDesc::new(Rect::ZERO, cb.label.as_str()).with_state(
                            if cb.checked {
                                CheckState::Checked
                            } else {
                                CheckState::Unchecked
                            },
                        );
                        if cb.disabled {
                            content.add(
                                cb.key,
                                DisabledAwareWidget {
                                    inner: cb_desc,
                                    disabled: true,
                                },
                            );
                        } else {
                            content.checkbox(cb.key, cb_desc);
                        }
                    }
                });

                // 底部分隔线（1px Token::DIVIDER）。
                let mut div_desc = RawNodeDesc::container()
                    .width(Dim::percent(100.0))
                    .height(Dim::px(1.0))
                    .fill_token(u32::from(Token::DIVIDER.raw()));
                div_desc.flex_shrink = 0.0;
                card.container(mix_key(dialog.key, 7), div_desc, |_| {});

                // 底部沉降操作托盘（Token::SURFACE_SUNKEN 沉降底色，右对齐，支持 2~3 个操作；
                // 开启自动换行，避免窄视口或长本地化文案下按钮横向挤压或裁切；
                // 运行时强制单浮层最多 1 个 Primary 主 CTA，第 2 个起自动降级为 Secondary）。
                let mut footer_desc = RawNodeDesc::container()
                    .row()
                    .width(Dim::percent(100.0))
                    .padding(Edges::ltrb(DIALOG_PADDING, 14.0, DIALOG_PADDING, 14.0))
                    .align(Align::Center)
                    .justify(Justify::FlexEnd)
                    .gap(MODAL_ACTION_GAP)
                    .fill_token(u32::from(Token::SURFACE_SUNKEN.raw()))
                    .flags(NodeFlags::WRAP);
                footer_desc.min_width = Dim::px(0.0);
                footer_desc.flex_shrink = 0.0;
                card.container(mix_key(dialog.key, 8), footer_desc, |footer| {
                    let mut primary_seen = false;
                    if let Some(sec) = &dialog.secondary {
                        let sec_variant = resolve_single_primary_variant(
                            dialog.key,
                            sec.key,
                            sec.variant.unwrap_or(ButtonVariant::Secondary),
                            &mut primary_seen,
                        );
                        let sec_desc = ButtonDesc::label(sec.label.as_str()).variant(sec_variant);
                        if sec.disabled {
                            footer.add(
                                sec.key,
                                DisabledAwareWidget {
                                    inner: sec_desc,
                                    disabled: true,
                                },
                            );
                        } else {
                            footer.button(sec.key, sec_desc);
                        }
                    }

                    let cancel_variant = resolve_single_primary_variant(
                        dialog.key,
                        dialog.cancel.key,
                        dialog.cancel.variant.unwrap_or(ButtonVariant::Secondary),
                        &mut primary_seen,
                    );
                    let cancel_desc =
                        ButtonDesc::label(dialog.cancel.label.as_str()).variant(cancel_variant);
                    if dialog.cancel.disabled {
                        footer.add(
                            dialog.cancel.key,
                            DisabledAwareWidget {
                                inner: cancel_desc,
                                disabled: true,
                            },
                        );
                    } else {
                        footer.button(dialog.cancel.key, cancel_desc);
                    }

                    let confirm_variant = resolve_single_primary_variant(
                        dialog.key,
                        dialog.confirm.key,
                        dialog.confirm.variant.unwrap_or(ButtonVariant::Primary),
                        &mut primary_seen,
                    );
                    let mut confirm_desc =
                        ButtonDesc::label(dialog.confirm.label.as_str()).variant(confirm_variant);
                    if is_destructive && matches!(confirm_variant, ButtonVariant::Primary) {
                        confirm_desc = confirm_desc.with_tokens(destructive_button_tokens());
                    }
                    if dialog.confirm.disabled {
                        footer.add(
                            dialog.confirm.key,
                            DisabledAwareWidget {
                                inner: confirm_desc,
                                disabled: true,
                            },
                        );
                    } else {
                        footer.button(dialog.confirm.key, confirm_desc);
                    }
                });
            });

            overlay.insert_modal_card_surface_chrome(
                surface_insert_idx,
                card_node,
                effective_card_key,
                SurfaceRole::Dialog,
                DIALOG_RADIUS,
                OverlayElevationTier::Modal,
                DIALOG_BORDER_WIDTH,
                None,
            );

            // 为卡片补充 AlertDialog 无障碍语义标注。
            let scoped_card = overlay.scoped_key(card_key);
            let mut a11y =
                A11yNode::new(Role::AlertDialog, dialog.title.clone(), effective_card_rect);
            a11y.description = dialog.message.clone();
            overlay.push(
                mix_key(scoped_card, 0x4131_3159),
                WidgetOutput {
                    a11y: Some(a11y),
                    ..Default::default()
                },
            );
            let _ = card_node;
        })
    }

    /// 声明携带自定义底部沉降操作托盘的标准通用模态框（等价于 `self.modal(modal.footer(build_footer), build_body)`）。
    pub fn modal_with_footer(
        &mut self,
        modal: StandardModal,
        build_body: impl FnOnce(&mut Self),
        build_footer: impl for<'v> FnOnce(&mut ViewBuilder<'v>),
    ) -> NodeId {
        self.modal(modal.footer(build_footer), build_body)
    }

    /// 声明标准通用模态框（基于 [`ModalDesc`] 与 [`ModalSizePreset`]）。
    ///
    /// 统一提供全屏遮罩、视口定位与安全区钳制（`vp - 32px`）、可选标题栏与关闭按钮、
    /// 内容区闭包、可选双区沉降底部操作托盘（`.actions(...)` / `.footer(...)`）以及 `Esc` / 遮罩点击控制；
    /// 保留 [`Self::modal_scrim`] 兼容老代码。
    pub fn modal<'f>(
        &mut self,
        modal: impl Into<StandardModalSpec<'f>>,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let StandardModalSpec {
            modal,
            footer: custom_footer,
        } = modal.into();
        let effective_key = self.scoped_key(modal.key);
        // 构建期始终按默认自适应结构构建首趟布局，不再因存在 `desired_override` 提前写死根节点尺寸
        // 或丢失 `adaptive_scroll_view_with`；可缩放模态框的期望尺寸在 `layout_pending` 同帧完成局部重排。
        let card_bounds = modal.resolve_card_rect(self.ctx.viewport);
        let card_key = modal.resolved_card_key();
        let close_key = modal.resolved_close_key();
        let is_centered = matches!(modal.placement, ModalPlacement::Center);
        let adaptive_height = modal.uses_adaptive_height();
        let default_min_adaptive_h = modal
            .resizable
            .as_ref()
            .map_or(120.0_f32, |s| s.min_size.y.max(120.0));
        let effective_card_rect = if adaptive_height {
            self.widget_rect(card_key)
                .filter(|r| {
                    r.width() > 0.0
                        && r.height() > 0.0
                        && r.max().x <= self.ctx.viewport.x + 0.5
                        && r.max().y <= self.ctx.viewport.y + 0.5
                })
                .unwrap_or_else(|| modal.estimate_first_frame_rect(self.ctx.viewport))
        } else {
            card_bounds
        };
        let resize_edges_mask = modal.resolve_resize_edges_mask();
        let resize_mode = modal.resize_behavior_mode();

        let mut scoped_focus: Vec<u64> = modal
            .focus_scope
            .iter()
            .map(|&k| self.scoped_key(k))
            .collect();
        if modal.show_close_button {
            let scoped_close = self.scoped_key(close_key);
            if !scoped_focus.contains(&scoped_close) {
                scoped_focus.push(scoped_close);
            }
        }
        for action in &modal.actions {
            if !action.disabled {
                let scoped_action = self.scoped_key(action.key);
                if !scoped_focus.contains(&scoped_action) {
                    scoped_focus.push(scoped_action);
                }
            }
        }

        let show_header = modal.title.is_some() || modal.show_close_button;
        let a11y_label = if !modal.label.is_empty() {
            modal.label.clone()
        } else {
            modal.title.clone().unwrap_or_default()
        };

        let spec = ModalScrimSpec {
            overlay_key: modal.key,
            scrim_key: modal.resolved_scrim_key(),
            card_rect: effective_card_rect,
            scoped_focus,
            initial_focus_key: None,
            escape_dismissible: modal.escape_dismissible,
            escape_policy: modal.resolved_escape_policy(),
            default_action: modal.resolved_default_action(),
            scrim_dismissible: modal.scrim_dismissible,
            center_children: is_centered,
        };

        self.open_modal_scrim_layer(spec, |overlay| {
            let mut card_desc = RawNodeDesc::container()
                .column()
                .padding(Edges::ZERO)
                .gap(0.0)
                .radius(modal.radius)
                .flags(NodeFlags::CLIP | NodeFlags::INTERACTIVE)
                .stop_pointer_bubble()
                .cursor_icon(NodeCursorIcon::Default);
            if is_centered {
                if adaptive_height {
                    card_desc = card_desc
                        .width(Dim::px(card_bounds.width()))
                        .height(Dim::AUTO);
                    card_desc.min_height =
                        Dim::px(default_min_adaptive_h.min(card_bounds.height()));
                    card_desc.max_height = Dim::px(card_bounds.height());
                } else {
                    card_desc = card_desc
                        .width(Dim::px(card_bounds.width()))
                        .height(Dim::px(card_bounds.height()));
                }
            } else {
                // 非居中定位直接按 `card_bounds` 绝对落点，保证与 `OverlayEntry::modal` 坐标完全一致。
                card_desc = card_desc.absolute().bounds(
                    card_bounds.origin.x,
                    card_bounds.origin.y,
                    card_bounds.width(),
                    card_bounds.height(),
                );
            }
            let surface_insert_idx = overlay.pending.len();
            let effective_card_key = overlay.scoped_key(card_key);

            let card_label = if a11y_label.is_empty() {
                "Dialog".to_owned()
            } else {
                a11y_label.clone()
            };
            let card_intent = SemanticIntent::new(Role::Dialog, card_label).with_modal(true);
            let card_pending_start = overlay.pending.len();
            let mut pending_handles: Vec<(ResizeHandle, u64, NodeId)> = Vec::new();
            let card_node = overlay.container_semantic(card_key, card_desc, card_intent, |card| {
                if show_header {
                    let mut header_desc = RawNodeDesc::container()
                        .row()
                        .width(Dim::percent(100.0))
                        .padding(Edges::ltrb(20.0, 8.0, 12.0, 8.0))
                        .align(Align::Center)
                        .justify(Justify::SpaceBetween)
                        .gap(12.0);
                    header_desc.min_height = Dim::px(modal.title_bar_height.max(36.0));
                    header_desc.flex_shrink = 0.0;

                    card.container(mix_key(modal.key, 1), header_desc, |hdr| {
                        if let Some(title) = &modal.title {
                            hdr.col_grow(mix_key(modal.key, 2), 0.0, |title_col| {
                                title_col.text_wrapped(
                                    mix_key(modal.key, 3),
                                    title.as_str(),
                                    16.0,
                                    600,
                                );
                            });
                        } else {
                            hdr.spacer(mix_key(modal.key, 4));
                        }
                        if modal.show_close_button {
                            let close_label =
                                unbound_widgets::BuiltinWidgetLabels::for_locale(hdr.ctx.locale)
                                    .close;
                            let mut close_btn = IconButtonDesc::new(FluentIcon::Close, close_label)
                                .size(28.0)
                                .radius(4.0);
                            // 关闭按钮采用透明幽灵底，避免在实底或亚克力头部留下实底补丁。
                            close_btn.background = Token::NONE;
                            hdr.icon_button(close_key, close_btn);
                        }
                    });

                    let mut div_desc = RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::px(1.0))
                        .fill_token(u32::from(Token::DIVIDER.raw()));
                    div_desc.flex_shrink = 0.0;
                    card.container(mix_key(modal.key, 5), div_desc, |_| {});
                }

                let cta_scope_saved = card
                    .overlay_primary_cta_scope
                    .replace((effective_key, false));
                let mut body_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .padding(modal.resolved_content_padding())
                    .gap(modal.content_gap.max(0.0))
                    .flags(NodeFlags::CLIP);
                if adaptive_height {
                    // 自适应高度模态框正文接入按需纵向滚动容器（遵循 ADR-0062 显式声明瞬态策略）。
                    card.adaptive_scroll_view_with(
                        mix_key(modal.key, 6),
                        body_desc,
                        unbound_widgets::ScrollPersistence::Ephemeral,
                        build,
                    );
                } else {
                    body_desc.flex_grow = 1.0;
                    body_desc.flex_shrink = 1.0;
                    body_desc.flex_basis = Dim::px(0.0);
                    body_desc.min_width = Dim::px(0.0);
                    body_desc.min_height = Dim::px(0.0);
                    card.container(mix_key(modal.key, 6), body_desc, build);
                }

                // 可选 WinUI 3 双区底部沉降操作托盘（顶部 1px Token::DIVIDER + Token::SURFACE_SUNKEN 沉降底色）。
                let has_actions = !modal.actions.is_empty();
                let has_custom_footer = custom_footer.is_some();
                if has_actions || has_custom_footer {
                    let mut footer_div_desc = RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::px(1.0))
                        .fill_token(u32::from(Token::DIVIDER.raw()));
                    footer_div_desc.flex_shrink = 0.0;
                    card.container(mix_key(modal.key, 7), footer_div_desc, |_| {});

                    let mut tray_desc = RawNodeDesc::container()
                        .row()
                        .width(Dim::percent(100.0))
                        .padding(Edges::ltrb(20.0, 12.0, 20.0, 12.0))
                        .align(Align::Center)
                        .justify(if has_actions && has_custom_footer {
                            Justify::SpaceBetween
                        } else {
                            Justify::FlexEnd
                        })
                        .gap(MODAL_ACTION_GAP)
                        .fill_token(u32::from(Token::SURFACE_SUNKEN.raw()))
                        .flags(NodeFlags::WRAP);
                    tray_desc.min_width = Dim::px(0.0);
                    tray_desc.flex_shrink = 0.0;

                    let modal_key = modal.key;
                    let actions = modal.actions.clone();
                    card.container(mix_key(modal.key, 8), tray_desc, |tray| {
                        let emit_actions = |row: &mut ViewBuilder<'_>| {
                            let mut primary_seen = row
                                .overlay_primary_cta_scope
                                .as_ref()
                                .is_some_and(|(_, seen)| *seen);
                            for action in &actions {
                                let resolved_variant = resolve_single_primary_variant(
                                    modal_key,
                                    action.key,
                                    action.variant,
                                    &mut primary_seen,
                                );
                                let mut btn_desc = ButtonDesc::label(action.label.as_str())
                                    .variant(resolved_variant);
                                if action.destructive
                                    && matches!(resolved_variant, ButtonVariant::Primary)
                                {
                                    btn_desc = btn_desc.with_tokens(destructive_button_tokens());
                                }
                                if action.disabled {
                                    if let Some((_, seen)) = row.overlay_primary_cta_scope.as_mut()
                                    {
                                        *seen = primary_seen;
                                    }
                                    row.add(
                                        action.key,
                                        DisabledAwareWidget {
                                            inner: btn_desc,
                                            disabled: true,
                                        },
                                    );
                                } else {
                                    row.button(action.key, btn_desc);
                                }
                            }
                        };

                        match (custom_footer, has_actions) {
                            (Some(build_footer), true) => {
                                let mut left_desc = RawNodeDesc::container()
                                    .row()
                                    .align(Align::Center)
                                    .gap(MODAL_ACTION_GAP)
                                    .flags(NodeFlags::WRAP);
                                left_desc.flex_shrink = 1.0;
                                left_desc.min_width = Dim::px(0.0);
                                tray.container(mix_key(modal_key, 9), left_desc, build_footer);

                                let mut right_desc = RawNodeDesc::container()
                                    .row()
                                    .align(Align::Center)
                                    .justify(Justify::FlexEnd)
                                    .gap(MODAL_ACTION_GAP)
                                    .flags(NodeFlags::WRAP);
                                right_desc.flex_shrink = 0.0;
                                right_desc.min_width = Dim::px(0.0);
                                tray.container(mix_key(modal_key, 10), right_desc, emit_actions);
                            }
                            (Some(build_footer), false) => {
                                build_footer(tray);
                            }
                            (None, true) => {
                                emit_actions(tray);
                            }
                            (None, false) => {}
                        }
                    });
                }
                card.overlay_primary_cta_scope = cta_scope_saved;

                if resize_edges_mask != 0 {
                    let local_card_rect = Rect::new(
                        0.0,
                        0.0,
                        effective_card_rect.width(),
                        effective_card_rect.height(),
                    );
                    let handle_rects = compute_handle_rects(
                        local_card_rect,
                        resize_edges_mask,
                        DEFAULT_RESIZE_EDGE_THICKNESS_DP,
                        DEFAULT_RESIZE_CORNER_SIZE_DP,
                    );
                    for (handle, local_rect) in handle_rects {
                        let raw_handle_key = handle.handle_node_key(modal.key);
                        let scoped_handle_key = card.scoped_key(raw_handle_key);
                        // 模态卡片内缩放热区位于 sub-portal 顶部（由 `ZBand::FLOW_MAX` 派生），
                        // 叠加于卡片内部常规控件之上且严格留在当前 `ZBand::Modal` 分区内。
                        let handle_z = i32::from(ZBand::FLOW_MAX);
                        let handle_desc = RawNodeDesc::container()
                            .absolute()
                            .bounds(
                                local_rect.origin.x,
                                local_rect.origin.y,
                                local_rect.width(),
                                local_rect.height(),
                            )
                            .z_index(handle_z)
                            .flags(NodeFlags::INTERACTIVE)
                            .cursor_icon(handle.node_cursor());
                        let handle_node = card.container(raw_handle_key, handle_desc, |_| {});
                        card.collector
                            .hit_owners
                            .push((scoped_handle_key, effective_key));
                        pending_handles.push((handle, scoped_handle_key, handle_node));
                    }
                }
            });
            let card_pending_end = overlay.pending.len();
            if resize_edges_mask != 0
                && let Some(resize_spec) = modal.resizable.clone()
            {
                overlay
                    .widget_state
                    .borrow_mut()
                    .use_state_or_init::<()>(effective_key, || ());
                overlay
                    .pending_resizable_modals
                    .push(PendingResizableModal {
                        overlay_key: effective_key,
                        card_node,
                        placement: modal.placement,
                        uses_adaptive_height: adaptive_height,
                        default_min_adaptive_h,
                        default_card_bounds: card_bounds,
                        pending_range: (card_pending_start, card_pending_end),
                        mode: resize_mode,
                        resize_edges_mask,
                        spec: resize_spec,
                        handles: pending_handles,
                    });
            }

            let is_dragging_or_resizing = modal.is_dragging_or_resizing
                || overlay
                    .popup_resize_session
                    .is_dragging_popup(effective_key);
            let surface_override = is_dragging_or_resizing.then_some(
                unbound_widgets::SurfaceOverride::Style(unbound_widgets::SurfaceStyle::Translucent),
            );
            overlay.insert_modal_card_surface_chrome(
                surface_insert_idx,
                card_node,
                effective_card_key,
                modal.surface_role,
                modal.radius,
                OverlayElevationTier::Modal,
                MODAL_BORDER_WIDTH,
                surface_override,
            );

            // 补充标准 Dialog 无障碍语义节点。
            let scoped_card = overlay.scoped_key(card_key);
            overlay.push(
                mix_key(scoped_card, 0x4131_315A),
                WidgetOutput {
                    a11y: Some(A11yNode::new(Role::Dialog, a11y_label, effective_card_rect)),
                    ..Default::default()
                },
            );
        })
    }
}

// ============================================================================
// 托管浮层宿主入口：ToastHost / CommandPalette / Tour（ADR-0126）
// ============================================================================

/// 返回 [`ViewBuilder::toast_host`] 中单条通知的确定性节点键。
#[must_use]
pub const fn toast_host_item_key(host_key: u64, toast_id: u64) -> u64 {
    mix_key(host_key, toast_id)
}

/// 返回 [`ViewBuilder::command_palette`] 内部命令面板主体的确定性节点键。
#[must_use]
pub const fn command_palette_input_key(overlay_key: u64) -> u64 {
    mix_key(overlay_key, 0x434D_4450)
}

/// 返回 [`ViewBuilder::tour`] 内部聚光灯引导主体的确定性节点键。
#[must_use]
pub const fn tour_widget_key(overlay_key: u64) -> u64 {
    mix_key(overlay_key, 0x544F_5552)
}

/// 声明式 [`ViewBuilder::toast_host`] 托管通知堆栈宿主配置。
///
/// 统一封装 `ZBand::TopMost` 通道、四角停靠布局（[`unbound_widgets::ToastAnchor`]）、
/// `SurfaceChrome::overlay` 通知卡渲染以及视口级 [`crate::avoidance_session::AvoidanceSession`]
/// 排除区注册，避免常驻浮岛或弹层与通知堆栈重叠。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToastHostDesc {
    /// 单条 Toast 卡片宽度（逻辑像素，默认 [`unbound_widgets::TOAST_WIDTH`] = `360.0`）。
    pub width: f32,
    /// 相邻 Toast 之间的垂直间距（逻辑像素，默认 `8.0`）。
    pub gap: f32,
    /// 距离视口边缘的安全边距（逻辑像素，默认 `16.0`）。
    pub margin: f32,
    /// 堆栈停靠的视口角落（默认 [`unbound_widgets::ToastAnchor::BottomEnd`]）。
    pub anchor: unbound_widgets::ToastAnchor,
    /// 是否将活跃堆栈包围盒自动注册为本帧视口级避让排除区（默认 `true`）。
    pub register_avoidance: bool,
    /// 避让排除区附加安全间距（`None` 时采用全局默认避让间距）。
    pub avoidance_gap: Option<f32>,
}

impl Default for ToastHostDesc {
    fn default() -> Self {
        Self::new()
    }
}

impl ToastHostDesc {
    /// 创建默认右下角停靠且自动注册避让排除区的通知宿主配置。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            width: unbound_widgets::TOAST_WIDTH,
            gap: 8.0,
            margin: 16.0,
            anchor: unbound_widgets::ToastAnchor::BottomEnd,
            register_avoidance: true,
            avoidance_gap: None,
        }
    }

    /// 设置单条 Toast 卡片宽度（逻辑像素）。
    #[must_use]
    pub const fn with_width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// 设置相邻 Toast 之间的垂直间距（逻辑像素）。
    #[must_use]
    pub const fn with_gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// 设置距离视口边缘的安全边距（逻辑像素）。
    #[must_use]
    pub const fn with_margin(mut self, margin: f32) -> Self {
        self.margin = margin;
        self
    }

    /// 设置堆栈停靠的视口角落锚点。
    #[must_use]
    pub const fn with_anchor(mut self, anchor: unbound_widgets::ToastAnchor) -> Self {
        self.anchor = anchor;
        self
    }

    /// 控制是否将活跃堆栈包围盒自动注册为视口级避让排除区。
    #[must_use]
    pub const fn with_avoidance(mut self, enabled: bool) -> Self {
        self.register_avoidance = enabled;
        self
    }

    /// 设置避让排除区的附加安全间距（逻辑像素）。
    #[must_use]
    pub const fn with_avoidance_gap(mut self, gap: f32) -> Self {
        self.avoidance_gap = Some(gap);
        self
    }

    /// 依据当前视口矩形构造 [`unbound_widgets::ToastLayout`]。
    #[must_use]
    pub fn layout_for(&self, viewport: Rect) -> unbound_widgets::ToastLayout {
        unbound_widgets::ToastLayout::new(viewport, self.width.max(120.0))
            .with_anchor(self.anchor)
            .with_gap(self.gap.max(0.0))
            .with_margin(self.margin.max(0.0))
    }
}

impl ViewBuilder<'_> {
    /// 声明式 Toast 托管宿主入口：将 [`unbound_widgets::ToastStack`] 中的可见通知统一挂载至
    /// `ZBand::TopMost` 通道（[`unbound_widgets::overlay::OverlayKind::Toast`]），经由
    /// `SurfaceChrome::overlay` 渲染，并自动向视口级避让会话注册堆栈包围盒排除区。
    ///
    /// 当堆栈无可见条目时返回 `None`，不挂载空浮层且不占用避让区域。
    #[deprecated(
        note = "Use `ViewBuilder::notice_host` (four-channel notification engine) instead of the legacy `toast_host`."
    )]
    #[track_caller]
    pub fn toast_host(
        &mut self,
        key: u64,
        stack: &unbound_widgets::ToastStack,
        desc: ToastHostDesc,
    ) -> Option<NodeId> {
        let motion_policy = self.ctx.motion_policy;
        let snap_move =
            motion_policy.should_snap_for(unbound_anim::MotionCategory::Movement, false);
        let snap_fade =
            motion_policy.should_snap_for(unbound_anim::MotionCategory::SurfaceFade, false);
        let snap_exit = !motion_policy.enabled || (snap_move && snap_fade);
        // 统一消费 `ToastStack::render_entries()` 锁定退场原位槽位，并注入宿主锚点以对齐滑移方向。
        let owned_entries: Vec<unbound_widgets::ToastEntry> = stack
            .render_entries()
            .into_iter()
            .filter(|entry| !(snap_exit && entry.is_dismissing()))
            .cloned()
            .map(|entry| entry.with_anchor(desc.anchor))
            .collect();
        if owned_entries.is_empty() {
            return None;
        }
        let any_dismissing = owned_entries
            .iter()
            .any(unbound_widgets::ToastEntry::is_dismissing);
        if any_dismissing && !snap_exit {
            self.request_animation_demand(crate::AnimationDemand::Continuous);
        }

        let viewport = self.viewport_rect();
        let layout = desc.layout_for(viewport);
        let slots = layout.slots_for_entries_clamped(&owned_entries);
        if slots.is_empty() {
            return None;
        }

        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for slot in &slots {
            min_x = min_x.min(slot.origin.x);
            min_y = min_y.min(slot.origin.y);
            max_x = max_x.max(slot.max().x);
            max_y = max_y.max(slot.max().y);
        }
        let stack_rect = Rect::new(
            min_x,
            min_y,
            (max_x - min_x).max(1.0),
            (max_y - min_y).max(1.0),
        );

        if desc.register_avoidance {
            let mut zone = unbound_widgets::avoidance::ExclusionZone::new(stack_rect);
            if let Some(gap) = desc.avoidance_gap {
                zone = zone.with_gap(gap);
            }
            self.register_avoidance_exclusion_zone(zone);
        }

        let effective_key = self.scoped_key(key);
        let entry = OverlayEntry::toast(effective_key, stack_rect);
        let node = self.overlay_layer(key, entry, |ov| {
            for (toast_entry, slot) in owned_entries.into_iter().zip(slots) {
                let rel_x = (slot.origin.x - stack_rect.origin.x).max(0.0);
                let rel_y = (slot.origin.y - stack_rect.origin.y).max(0.0);
                let item_layout = RawNodeDesc::container().absolute().bounds(
                    rel_x,
                    rel_y,
                    slot.width().max(1.0),
                    slot.height().max(1.0),
                );
                let item_key = toast_host_item_key(key, toast_entry.id);
                ov.add_with_layout(item_key, item_layout, toast_entry);
            }
        });
        Some(node)
    }

    /// 声明式聚光灯引导漫游（[`unbound_widgets::TourDesc`]）托管宿主入口：
    /// 自动接入 [`crate::OverlayManager`] 模态焦点陷阱、首次打开入焦、焦点归还与 `Esc` 退栈，
    /// 气泡表面统一经由 `SurfaceChrome::overlay` 渲染并响应全局 `SurfaceStyle` 切换。
    ///
    /// 当 `state.active == false` 或已被 `Esc` 关闭时返回 `None`。
    #[track_caller]
    pub fn tour(
        &mut self,
        key: u64,
        mut desc: unbound_widgets::TourDesc,
        state: &unbound_widgets::TourState,
    ) -> Option<NodeId> {
        if !state.active {
            return None;
        }

        let effective_key = self.scoped_key(key);
        let was_open = self.overlays.stack().contains(effective_key);
        if desc.rect.width() <= 0.0 || desc.rect.height() <= 0.0 {
            desc.rect = self.viewport_rect();
        }
        let scope_id = unbound_input::ScopeId::from_raw(effective_key);
        let entry = OverlayEntry::modal(effective_key, desc.rect, scope_id)
            .with_escape_policy(EscapePolicy::Dismiss);
        let widget_key = tour_widget_key(key);
        let widget_rect = desc.rect;

        let overlay_node = self.overlay_layer(key, entry, |ov| {
            let layout = RawNodeDesc::container().absolute().bounds(
                0.0,
                0.0,
                widget_rect.width().max(1.0),
                widget_rect.height().max(1.0),
            );
            ov.add_with_layout(widget_key, layout, desc);
        });

        if self.overlays.is_dismissed(effective_key) {
            return None;
        }

        let scoped_widget = self.scoped_key(widget_key);
        let initial_focus_target = unbound_widgets::tour::tour_next_node(scoped_widget);
        let focus_inside = self.focus.focused().is_some_and(|focused| {
            focused.raw() == scoped_widget
                || focused.raw() == initial_focus_target
                || self
                    .focus
                    .is_focus_within(self.collector.focus_tree(), scope_id)
        });
        if !was_open || !focus_inside {
            self.focus.request_focus(
                unbound_input::FocusId::new(initial_focus_target),
                FocusCause::Programmatic,
            );
        }

        Some(overlay_node)
    }
}
