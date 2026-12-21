//! 一键复制按钮（`CopyButton`）与只读可选中复制输入框（`ReadOnlyInput`）。
//!
//! 覆盖路径、哈希、命令行、诊断信息等高频只读复制场景：
//! - [`CopyButtonState`] / [`CopyButtonDesc`] / [`emit_copy_button`]：点击后触发复制并进入
//!   默认 1500ms 的瞬态成功反馈（切换勾选图标与 `"Copied"` 提示，到期自动复原）。
//! - [`ReadOnlyInputState`] / [`ReadOnlyInputDesc`] / [`emit_read_only_input`]：明确区分
//!   `read_only` 与 `disabled`，只读态依然支持聚焦、全选/区间选中与一键复制，支持等宽字体变体、
//!   尾部内嵌复制按钮插槽以及配合 [`crate::elided_text::ElideMode`] 的长文本省略展示。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_anim::{IconMotionSlot, IconMotionTier, SemanticIconMotion};
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::elided_text::{ElideMode, ElideResult, elide_text_with_measure};
use crate::ergonomics::{
    AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetIntent, WidgetReduceCtx,
    WidgetReduceOutcome, WidgetTickOutcome,
};
use crate::icon_renderer::{IconDrawCommand, IconMotionBinding};
use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::selectable_text::ReadOnlyTextSelection;
use crate::switch::CONTROL_LAYER;
use crate::text_input::{TEXT_INPUT_RADIUS, TextEditState};
use crate::tooltip::TooltipDesc;
use crate::{ControlState, PointerPhase, WidgetOutput};
use unbound_input::KeyName;
use crate::text_input::TextInputEvent;

/// 复制成功瞬态反馈的默认持续时长（毫秒）。
pub const COPY_FEEDBACK_DURATION_MS: u32 = 1500;

/// 提示家族内置紧凑复制按钮正方形边长（逻辑像素）。
pub const NOTICE_COPY_BUTTON_SIZE: f32 = 24.0;

/// 卡片右侧为复制按钮预留的固定沟槽宽度（逻辑像素）。
///
/// 契约：宿主必须把文本列的右界收在 `卡右缘 − 48`（同时有关闭按钮时 `− 76`），
/// 让复制按钮始终落在这条沟槽内，从物理上保证「复制图标绝不压字」。
pub const COPY_BUTTON_GUTTER_WIDTH: f32 = 40.0;

/// 复制按钮视觉正方形边长（逻辑像素）。
pub const COPY_BUTTON_VISUAL_SIZE: f32 = 24.0;

/// 复制按钮图标光学尺寸（逻辑像素）。
pub const COPY_BUTTON_ICON_SIZE: f32 = 16.0;

/// 复制按钮最小命中区边长（逻辑像素，满足 `≥ 32dp` 触屏热区）。
pub const COPY_BUTTON_HIT_SIZE: f32 = 32.0;

/// 图标与可读文字之间的间距（逻辑像素）。
pub const COPY_BUTTON_LABEL_GAP: f32 = 6.0;

/// 无关闭按钮时文本列右界相对卡右缘的内缩（逻辑像素）。
pub const COPY_BUTTON_TEXT_INSET: f32 = 48.0;

/// 同时存在复制与关闭按钮时文本列右界相对卡右缘的内缩（逻辑像素）。
pub const COPY_BUTTON_TEXT_INSET_WITH_CLOSE: f32 = 76.0;

/// 未指定显式宽度时只读输入框的稳定默认宽度（`220px`，ADR-0142 Zero Layout Shift 契约）。
pub const READ_ONLY_INPUT_DEFAULT_WIDTH: f32 = 220.0;

/// 卡片级强调态：按钮平时常显低对比，卡片悬停或聚焦时升为高对比。
///
/// 明确不做「纯悬停才出现」——触屏、键盘与远程桌面都必须能发现复制入口。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum CopyButtonEmphasis {
    /// 常态：`TEXT_SECONDARY` 常显。
    #[default]
    Rest,
    /// 宿主卡片悬停：图标升为 `TEXT_PRIMARY`。
    HostHover,
    /// 宿主卡片或按钮键盘聚焦：图标升为 `TEXT_PRIMARY`。
    HostFocus,
}

/// 返回卡片右侧固定复制沟槽矩形（宽 `40`，与卡片同高）。
///
/// 宿主应把该矩形整体从文本排版宽度中扣除，而不是让文本与按钮竞争同一段宽度。
#[must_use]
pub fn copy_gutter_rect(card_rect: Rect) -> Rect {
    let width = COPY_BUTTON_GUTTER_WIDTH.min(card_rect.width().max(0.0));
    Rect::new(
        card_rect.max().x - width,
        card_rect.origin.y,
        width,
        card_rect.height(),
    )
}

/// 返回卡片文本列矩形（右界已扣除复制沟槽；同时有关闭按钮时再扣一个按钮位）。
#[must_use]
pub fn copy_text_column_rect(card_rect: Rect, with_close: bool) -> Rect {
    let inset = if with_close {
        COPY_BUTTON_TEXT_INSET_WITH_CLOSE
    } else {
        COPY_BUTTON_TEXT_INSET
    };
    Rect::new(
        card_rect.origin.x,
        card_rect.origin.y,
        (card_rect.width() - inset).max(0.0),
        card_rect.height(),
    )
}

/// 返回复制按钮视觉矩形（`24×24`，与卡片首行标题基线对齐）。
///
/// `first_line_top` 是卡片首行标题的顶边相对卡片顶边的偏移，默认按 `12px` 卡片内边距对齐。
#[must_use]
pub fn copy_visual_rect(card_rect: Rect, with_close: bool, first_line_top: f32) -> Rect {
    let close_reserve = if with_close {
        COPY_BUTTON_VISUAL_SIZE + 4.0
    } else {
        0.0
    };
    let x = card_rect.max().x - 8.0 - close_reserve - COPY_BUTTON_VISUAL_SIZE;
    Rect::new(
        x.max(card_rect.origin.x),
        card_rect.origin.y + first_line_top,
        COPY_BUTTON_VISUAL_SIZE,
        COPY_BUTTON_VISUAL_SIZE,
    )
}

/// 把视觉矩形外扩为 `≥ 32×32` 的命中区（触屏可达），并夹在卡片内。
#[must_use]
pub fn copy_hit_rect(visual_rect: Rect) -> Rect {
    let width = COPY_BUTTON_HIT_SIZE.max(visual_rect.width());
    let height = COPY_BUTTON_HIT_SIZE.max(visual_rect.height());
    Rect::new(
        visual_rect.origin.x + (visual_rect.width() - width) * 0.5,
        visual_rect.origin.y + (visual_rect.height() - height) * 0.5,
        width,
        height,
    )
}

/// 按提示家族统一规范拼接可复制全文：
/// 同时存在非空标题与正文时以换行符拼接（`title + "\n" + message`），否则返回非空单段。
#[must_use]
pub fn format_copyable_notice_text(title: &str, message: &str) -> String {
    match (title.is_empty(), message.is_empty()) {
        (false, false) => format!("{title}\n{message}"),
        (false, true) => title.to_owned(),
        (true, false) => message.to_owned(),
        (true, true) => String::new(),
    }
}

/// 提示家族通用内置复制按钮与划词选区状态机（复用 [`CopyButtonState`] 的 1500ms 勾选反馈与 [`ReadOnlyTextSelection`]）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoticeCopyState {
    copy_button: CopyButtonState,
    pending_clipboard_copy: Option<String>,
    selection: ReadOnlyTextSelection,
    /// 提示家族正文的内部滚动偏移；`None` 表示尚未被内部滚轮接管，沿用描述符自带偏移。
    body_scroll_y: Option<f32>,
}

impl NoticeCopyState {
    /// 创建默认提示复制与选区状态机。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            copy_button: CopyButtonState::new(),
            pending_clipboard_copy: None,
            selection: ReadOnlyTextSelection::new(),
            body_scroll_y: None,
        }
    }

    /// 当前由状态机持有的正文滚动偏移（`None` 表示沿用描述符自带偏移）。
    #[must_use]
    pub const fn notice_body_scroll_y(&self) -> Option<f32> {
        self.body_scroll_y
    }

    /// 以 `base` 为起点累加滚轮增量并夹紧到 `0.0..=max`。
    ///
    /// 返回 `true` 表示正文确实可内滚（调用方应消费该滚轮事件，禁止穿透到宿主滚动区）。
    pub fn scroll_notice_body_by(&mut self, delta: f32, base: f32, max: f32) -> bool {
        if max <= 0.5 {
            return false;
        }
        let current = self.body_scroll_y.unwrap_or(base).clamp(0.0, max);
        self.body_scroll_y = Some(crate::toast::clamped_body_scroll(current, delta, max));
        true
    }

    /// 访问内部 [`CopyButtonState`] 状态机。
    #[must_use]
    pub const fn copy_button(&self) -> &CopyButtonState {
        &self.copy_button
    }

    /// 访问只读文本划词选区状态机。
    #[must_use]
    pub const fn selection(&self) -> &ReadOnlyTextSelection {
        &self.selection
    }

    /// 可变访问只读文本划词选区状态机。
    pub fn selection_mut(&mut self) -> &mut ReadOnlyTextSelection {
        &mut self.selection
    }

    /// 当前是否存在非空划词选区。
    #[must_use]
    pub const fn has_selection(&self) -> bool {
        self.selection.has_selection()
    }

    /// 返回当前选中的文本切片；若无非空选区则返回 `None`。
    #[must_use]
    pub fn selected_text<'a>(&self, full_text: &'a str) -> Option<&'a str> {
        self.selection.selected_text(full_text)
    }

    /// 选中整条提示文本。
    pub fn select_all(&mut self, full_text: &str) -> bool {
        self.selection.select_all(full_text)
    }

    /// 清空当前划词选区。
    pub fn clear_selection(&mut self) -> bool {
        self.selection.clear()
    }

    /// 将当前非空选区文本排入系统剪贴板写入队列；无选区时返回 `None`。
    pub fn queue_copy_selection(&mut self, full_text: &str) -> Option<String> {
        let selected = self.selection.selected_text(full_text)?.to_owned();
        self.pending_clipboard_copy = Some(selected.clone());
        Some(selected)
    }

    /// 当前是否处于 1500ms 已复制勾选反馈期。
    #[must_use]
    pub const fn is_copied(&self) -> bool {
        self.copy_button.is_copied()
    }

    /// 排队一次整条提示文本复制请求并立即进入 1500ms 勾选反馈态。
    pub fn queue_copy(&mut self, payload: impl Into<String>) -> String {
        let text = payload.into();
        self.pending_clipboard_copy = Some(text.clone());
        self.copy_button.mark_copied();
        text
    }

    /// 取出待写入系统剪贴板的挂起文本（由应用运行时消费）。
    pub fn take_pending_clipboard_copy(&mut self) -> Option<String> {
        self.pending_clipboard_copy.take()
    }

    /// 推进勾选反馈倒计时 `dt_ms` 毫秒；状态从已复制回落为常态时返回 `true`。
    pub fn tick(&mut self, dt_ms: u32) -> bool {
        self.copy_button.tick(dt_ms)
    }

    /// 立即重置为未复制常态并清空挂起队列、文本选区与正文滚动偏移。
    pub fn reset(&mut self) {
        self.copy_button.reset();
        self.pending_clipboard_copy = None;
        let _ = self.selection.clear();
        self.body_scroll_y = None;
    }
}

/// 紧凑复制按钮内部标准单色矢量图标光学尺寸（逻辑像素）。
const COMPACT_COPY_ICON_SIZE: f32 = 14.0;

/// 为提示家族发射紧凑型一键复制按钮（固定 1 个底板图元 + 1 条单色矢量图标指令，24 态与反馈态图元数恒定）。
pub(crate) fn emit_compact_copy_button(
    rect: Rect,
    z: u16,
    copied: bool,
    control: ControlState,
    opacity: f32,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    icons: &mut Vec<IconDrawCommand>,
) {
    let (fill, border, icon_color) = if control.disabled {
        (Token::NONE, Token::NONE, Token::TEXT_DISABLED)
    } else if copied {
        (Token::SUCCESS_SOFT, Token::SUCCESS, Token::SUCCESS)
    } else if control.phase == PointerPhase::Pressed {
        (Token::PRESSED, Token::NONE, Token::TEXT_PRIMARY)
    } else if control.phase == PointerPhase::Hovered {
        (Token::HOVER, Token::NONE, Token::TEXT_PRIMARY)
    } else {
        (Token::NONE, Token::NONE, Token::TEXT_SECONDARY)
    };

    let clamped_opacity = opacity.clamp(0.0, 1.0);
    let mut bg = outlined(rect, COPY_CONTROL_RADIUS, fill, border, 1.0, 0.0, z);
    if clamped_opacity < 1.0 {
        bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(bg.depth_u16(), clamped_opacity);
    }
    primitives.push(bg);

    let icon = if copied {
        FluentIcon::Check
    } else {
        FluentIcon::Copy
    };
    icons.push(
        IconDrawCommand::centered(
            IconSource::fluent(icon),
            rect,
            COMPACT_COPY_ICON_SIZE,
            IconRenderOptions::new(icon_color)
                .with_opacity(clamped_opacity)
                .with_disabled(control.disabled)
                .with_z(z.saturating_add(1)),
        )
        .with_motion_slot(copy_check_motion_binding(0, None, copied, control.disabled)),
    );
}

/// 构造 `Copy -> Check` 的 M3 `StateMorph`（`Movement`）专属动效绑定（禁用态强制归零 M0）。
#[must_use]
const fn copy_check_motion_binding(
    slot_id: u16,
    trigger_node: Option<u64>,
    copied: bool,
    disabled: bool,
) -> IconMotionBinding {
    let slot = if disabled {
        IconMotionSlot::new(IconMotionTier::M0)
    } else {
        IconMotionSlot::new(IconMotionTier::M3)
    };
    let binding =
        IconMotionBinding::new(slot_id, slot, SemanticIconMotion::CopyCheck.default_spec())
            .with_spring_profile(SemanticIconMotion::CopyCheck.spring_profile())
            .with_state_target(if copied { 1.0 } else { 0.0 });
    match trigger_node {
        Some(node_key) => binding.with_trigger_node(node_key),
        None => binding,
    }
}

/// 控件标准圆角半径（对齐 WinUI `ControlCornerRadius = 4`）。
const COPY_CONTROL_RADIUS: f32 = 4.0;

/// 只读输入框尾部内嵌复制按钮的确定性子节点 ID。
#[must_use]
pub const fn read_only_copy_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA201
}

/// 一键复制按钮状态机。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyButtonState {
    /// 是否正处于“已复制”瞬态成功反馈期。
    copied: bool,
    /// 剩余反馈倒计时（毫秒）。
    remaining_ms: u32,
    /// 反馈总时长（毫秒）。
    feedback_duration_ms: u32,
    /// 累计成功触发复制的次数。
    copy_count: u64,
}

impl Default for CopyButtonState {
    fn default() -> Self {
        Self::new()
    }
}

impl CopyButtonState {
    /// 创建默认复制按钮状态（反馈时长 1500ms）。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            copied: false,
            remaining_ms: 0,
            feedback_duration_ms: COPY_FEEDBACK_DURATION_MS,
            copy_count: 0,
        }
    }

    /// 配置复制成功反馈的持续时长（毫秒）。
    #[must_use]
    pub fn with_feedback_duration_ms(mut self, duration_ms: u32) -> Self {
        self.feedback_duration_ms = duration_ms.max(100);
        self
    }

    /// 当前是否处于瞬态已复制状态。
    #[must_use]
    pub const fn is_copied(&self) -> bool {
        self.copied
    }

    /// 当前剩余的反馈倒计时（毫秒）。
    #[must_use]
    pub const fn remaining_ms(&self) -> u32 {
        self.remaining_ms
    }

    /// 累计复制次数。
    #[must_use]
    pub const fn copy_count(&self) -> u64 {
        self.copy_count
    }

    /// 触发复制并调用剪贴板写入回调，进入瞬态成功态。
    pub fn trigger_copy<F>(&mut self, payload: &str, on_copy: F)
    where
        F: FnOnce(&str),
    {
        on_copy(payload);
        self.mark_copied();
    }

    /// 直接标记为已复制并重置倒计时。
    pub fn mark_copied(&mut self) {
        self.copied = true;
        self.remaining_ms = self.feedback_duration_ms;
        self.copy_count += 1;
    }

    /// 推进瞬态倒计时 `dt_ms` 毫秒；若本次推进使状态从已复制复原为常态则返回 `true`。
    pub fn tick(&mut self, dt_ms: u32) -> bool {
        if !self.copied {
            return false;
        }
        self.remaining_ms = self.remaining_ms.saturating_sub(dt_ms);
        if self.remaining_ms == 0 {
            self.copied = false;
            return true;
        }
        false
    }

    /// 立即复原为未复制常态。
    pub fn reset(&mut self) {
        self.copied = false;
        self.remaining_ms = 0;
    }

    /// 返回当前按钮的英文提示文案（`"Copied"` 或 `"Copy"`）。
    #[must_use]
    pub const fn status_label(&self) -> &'static str {
        if self.copied { "Copied" } else { "Copy" }
    }

    /// 按指定 [`crate::Locale`] 返回当前复制状态提示文案。
    #[must_use]
    pub const fn status_label_for_locale(&self, locale: crate::Locale) -> &'static str {
        let labels = crate::BuiltinWidgetLabels::for_locale(locale);
        if self.copied {
            labels.copied
        } else {
            labels.copy
        }
    }
}

/// 一键复制按钮描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct CopyButtonDesc {
    /// 按钮边界矩形。
    pub rect: Rect,
    /// 当前是否处于已复制反馈态。
    pub copied: bool,
    /// 常态无障碍与提示文案（默认 `"Copy"`）。
    pub label: String,
    /// 成功态无障碍与提示文案（默认 `"Copied"`）。
    pub copied_label: String,
    /// 是否在图标右侧排布可读文字（决定 [`UiWidget::intrinsic_size`] 的自然宽度）。
    pub show_label: bool,
    /// 卡片级强调态（决定常态对比度，不改变按钮是否出现）。
    pub emphasis: CopyButtonEmphasis,
    /// 绘制 z-index。
    pub z: u16,
}

impl CopyButtonDesc {
    /// 创建复制按钮描述符。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            copied: false,
            label: "Copy".to_owned(),
            copied_label: "Copied".to_owned(),
            show_label: false,
            emphasis: CopyButtonEmphasis::Rest,
            z: 20,
        }
    }

    /// 从状态机同步构造描述符。
    #[must_use]
    pub fn from_state(rect: Rect, state: &CopyButtonState) -> Self {
        Self::new(rect).with_copied(state.is_copied())
    }

    /// 设置已复制反馈态。
    #[must_use]
    pub const fn with_copied(mut self, copied: bool) -> Self {
        self.copied = copied;
        self
    }

    /// 设置常态与成功态标签。
    #[must_use]
    pub fn with_labels(
        mut self,
        label: impl Into<String>,
        copied_label: impl Into<String>,
    ) -> Self {
        self.label = label.into();
        self.copied_label = copied_label.into();
        self
    }

    /// 按指定 [`crate::Locale`] 注入内置复制按钮常态与成功态文案。
    #[must_use]
    pub fn with_locale(self, locale: crate::Locale) -> Self {
        let labels = crate::BuiltinWidgetLabels::for_locale(locale);
        self.with_labels(labels.copy, labels.copied)
    }

    /// 判断当前复制按钮是否已显式覆盖默认文案。
    #[must_use]
    pub fn has_custom_labels(&self) -> bool {
        self.label != "Copy" || self.copied_label != "Copied"
    }

    /// 设置按钮的无障碍名称并提供可读文字（由控件内部自行塑形）。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self.show_label = true;
        self
    }

    /// 控制是否显示可读文字（默认仅图标）。
    #[must_use]
    pub const fn with_visible_label(mut self, show_label: bool) -> Self {
        self.show_label = show_label;
        self
    }

    /// 设置卡片级强调态。
    #[must_use]
    pub const fn with_emphasis(mut self, emphasis: CopyButtonEmphasis) -> Self {
        self.emphasis = emphasis;
        self
    }

    /// 返回图标光学尺寸（逻辑像素）。
    #[must_use]
    pub fn icon_size(&self) -> f32 {
        if self.show_label && !self.label.is_empty() {
            COPY_BUTTON_ICON_SIZE
        } else {
            COPY_BUTTON_VISUAL_SIZE * (2.0 / 3.0)
        }
    }

    /// 返回文字排版矩形（仅在 [`Self::show_label`] 为真时有意义）。
    #[must_use]
    pub fn label_rect(&self) -> Rect {
        let left = self.rect.origin.x + 8.0 + self.icon_size() + COPY_BUTTON_LABEL_GAP;
        Rect::new(
            left,
            self.rect.origin.y,
            (self.rect.max().x - 8.0 - left).max(0.0),
            self.rect.height(),
        )
    }

    /// 该按钮当前是否应升为高对比（卡片悬停/聚焦或按钮自身交互态）。
    #[must_use]
    pub fn is_emphasized(&self, state: ControlState) -> bool {
        self.emphasis != CopyButtonEmphasis::Rest
            || state.focused
            || state.phase != PointerPhase::Idle
    }
}

/// 发射一键复制按钮（24 态恒定图元数：背景 + 2 条图标线段 + 焦点环 = 4 个固定图元）。
#[must_use]
pub fn emit_copy_button(
    node: u64,
    desc: &CopyButtonDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let r = desc.rect;
    let z = desc.z;
    let mut primitives = Vec::with_capacity(2 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());
    let mut icons = Vec::with_capacity(1);

    let (fill, border, icon_color) = if state.disabled {
        (
            Token::CONTROL_DISABLED_BG,
            Token::CONTROL_DISABLED_BORDER,
            Token::TEXT_DISABLED,
        )
    } else if desc.copied {
        (Token::SUCCESS_SOFT, Token::SUCCESS, Token::SUCCESS)
    } else if state.phase == PointerPhase::Pressed {
        (
            Token::CONTROL_PRESSED,
            Token::CONTROL_STROKE,
            Token::TEXT_PRIMARY,
        )
    } else if state.phase == PointerPhase::Hovered {
        (
            Token::CONTROL_HOVER,
            Token::INPUT_BORDER_HOVER,
            Token::TEXT_PRIMARY,
        )
    } else {
        (
            // 常态常显；卡片悬停/聚焦仅抬升对比并给 `CONTROL_HOVER` 底，绝不隐藏。
            if desc.is_emphasized(state) {
                Token::CONTROL_HOVER
            } else {
                Token::CONTROL_FILL
            },
            Token::CONTROL_STROKE,
            if desc.is_emphasized(state) {
                Token::TEXT_PRIMARY
            } else {
                Token::TEXT_SECONDARY
            },
        )
    };

    primitives.push(outlined(r, COPY_CONTROL_RADIUS, fill, border, 1.0, 0.0, z));

    // 统一图标管线：`Copy -> Check` 绑定 M3 CheckmarkDraw StateMorph（24 态与反馈态图元数恒定）。
    let icon_rect = if label_glyphs.is_empty() {
        r
    } else {
        Rect::new(
            r.origin.x + 8.0,
            r.origin.y + (r.height() - COPY_BUTTON_ICON_SIZE) * 0.5,
            COPY_BUTTON_ICON_SIZE,
            COPY_BUTTON_ICON_SIZE,
        )
    };
    let icon = if desc.copied {
        FluentIcon::Check
    } else {
        FluentIcon::Copy
    };
    icons.push(
        IconDrawCommand::centered(
            IconSource::fluent(icon),
            icon_rect,
            COPY_BUTTON_ICON_SIZE,
            IconRenderOptions::new(icon_color)
                .with_disabled(state.disabled)
                .with_z(z + 1),
        )
        .with_motion_slot(copy_check_motion_binding(
            0,
            None,
            desc.copied,
            state.disabled,
        )),
    );

    let hit_rect = copy_hit_rect(r);
    let focus_visual = (state.focus_visible && !state.disabled)
        .then(|| crate::FocusVisualSpec::standard(hit_rect, COPY_CONTROL_RADIUS));

    if !label_glyphs.is_empty() {
        emit_glyphs(
            label_glyphs,
            icon_color,
            z + 3,
            &mut primitives,
            &mut payloads,
        );
    }

    let active_label = if desc.copied {
        desc.copied_label.clone()
    } else {
        desc.label.clone()
    };
    let a11y = A11yNode::new(Role::Button, active_label, hit_rect)
        .clickable()
        .disabled(state.disabled);
    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), hit_rect)
            .with_shape(Shape::Rounded {
                radii: [COPY_CONTROL_RADIUS; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });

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
    if !state.disabled {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_activation(unbound_input::ActivationPolicy::Button),
        );
    }
    out
}

impl UiWidget for CopyButtonDesc {
    type State = CopyButtonState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction { activation: unbound_input::ActivationPolicy::Button };

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let label_width = if self.show_label && !self.label.is_empty() {
            text_ctx.measure_line(&self.label, 12.0, 400).x
        } else {
            0.0
        };
        let natural_width = if label_width > 0.0 {
            8.0 + COPY_BUTTON_ICON_SIZE + COPY_BUTTON_LABEL_GAP + label_width + 8.0
        } else {
            COPY_BUTTON_VISUAL_SIZE
        };
        Vec2::new(
            self.rect.width().max(natural_width),
            self.rect.height().max(COPY_BUTTON_VISUAL_SIZE),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        match event {
            // CopyButtonDesc 不持有待复制文本，需由宿主响应 AppEvent::Click 写入剪贴板，
            // 因此保持观测态 consumed()，不强吸收后续 Click。
            WidgetInputEvent::PointerDown { .. } => WidgetReduceOutcome::consumed(),
            WidgetInputEvent::PointerUp { .. } => {
                state.mark_copied();
                WidgetReduceOutcome::with_intent(WidgetIntent::Activate { sub_key: None })
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn tick(
        &self,
        state: &mut Self::State,
        dt: f32,
        _policy: unbound_anim::MotionPolicy,
    ) -> WidgetTickOutcome {
        if !state.is_copied() {
            return WidgetTickOutcome::IDLE;
        }
        // 运行时挂载探测阶段可能传入 dt == 0.0，此时不推进倒计时但如实声明保活。
        if !dt.is_finite() || dt <= 0.0 {
            return WidgetTickOutcome {
                repaint: false,
                relayout: false,
                keep_animating: true,
            };
        }
        let dt_ms = ((dt * 1000.0).round().max(1.0)).min(u32::MAX as f32) as u32;
        if state.tick(dt_ms) {
            WidgetTickOutcome::repaint_once()
        } else {
            WidgetTickOutcome {
                repaint: false,
                relayout: false,
                keep_animating: true,
            }
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        desc.copied = self.copied || state.is_copied();
        let label_glyphs = if desc.show_label && !desc.label.is_empty() {
            text_ctx.shape_line_ellipsized(
                &desc.label,
                desc.label_rect(),
                12.0,
                400,
                AlignX::Left,
                AlignY::Middle,
            )
        } else {
            Vec::new()
        };
        emit_copy_button(node, &desc, control, &label_glyphs)
    }
}

/// 只读可选中复制输入框状态机（支持选区复制与内嵌复制按钮反馈，禁止内容写入）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadOnlyInputState {
    edit: TextEditState,
    copy_button: CopyButtonState,
    dragging: bool,
    pending_clipboard_copy: Option<String>,
}

impl ReadOnlyInputState {
    /// 创建带只读文本内容的状态机。
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self {
            edit: TextEditState::with_text(value),
            copy_button: CopyButtonState::new(),
            dragging: false,
            pending_clipboard_copy: None,
        }
    }

    /// 同步外部只读数据源；仅在文本实际变更时覆盖缓冲区，避免破坏现有选区。
    pub fn sync_external_value(&mut self, value: &str) {
        if self.edit.text() != value {
            self.edit.set_text(value);
        }
    }

    /// 访问内部文本编辑状态（仅用于只读光标与选区查询）。
    #[must_use]
    pub const fn edit(&self) -> &TextEditState {
        &self.edit
    }

    /// 可变访问内部文本编辑状态（仅限光标移动与选区调整）。
    pub fn edit_mut(&mut self) -> &mut TextEditState {
        &mut self.edit
    }

    /// 是否处于指针拖选状态。
    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// 设置指针拖选状态。
    pub fn set_dragging(&mut self, dragging: bool) {
        self.dragging = dragging;
    }

    /// 排队一次复制请求（优先选区，无选区则全文），同时触发 1500ms 勾选态反馈。
    pub fn queue_copy_selection_or_all(&mut self) -> String {
        let payload = self
            .edit
            .selected_text()
            .unwrap_or_else(|| self.edit.text())
            .to_owned();
        self.pending_clipboard_copy = Some(payload.clone());
        self.copy_button.mark_copied();
        payload
    }

    /// 取出待写入系统剪贴板的待复制文本（由运行时消费）。
    pub fn take_pending_clipboard_copy(&mut self) -> Option<String> {
        self.pending_clipboard_copy.take()
    }

    /// 返回当前只读文本值。
    #[must_use]
    pub fn value(&self) -> &str {
        self.edit.text()
    }

    /// 更新只读展示值（来自外部数据源，非用户输入）。
    pub fn set_value(&mut self, value: impl Into<String>) {
        self.edit.set_text(value);
    }

    /// 全选只读文本以便复制。
    pub fn select_all(&mut self) {
        self.edit.select_all();
    }

    /// 设置光标/选区字节位置（支持拖拽或 Shift+方向键选择）。
    pub fn set_selection(&mut self, start: usize, end: usize) {
        self.edit.set_cursor(start, false);
        self.edit.set_cursor(end, true);
    }

    /// 返回当前选中的文本片段（若无选区则返回 `None`）。
    #[must_use]
    pub fn selected_text(&self) -> Option<&str> {
        self.edit.selected_text()
    }

    /// 复制当前选区（若无选区则复制全文）并触发内嵌复制按钮的瞬态反馈。
    pub fn copy_selection_or_all<F>(&mut self, on_copy: F) -> String
    where
        F: FnOnce(&str),
    {
        let payload = self
            .edit
            .selected_text()
            .unwrap_or_else(|| self.edit.text())
            .to_owned();
        self.copy_button.trigger_copy(&payload, on_copy);
        payload
    }

    /// 访问内嵌复制按钮状态。
    #[must_use]
    pub const fn copy_button(&self) -> &CopyButtonState {
        &self.copy_button
    }

    /// 推进复制反馈倒计时。
    pub fn tick(&mut self, dt_ms: u32) -> bool {
        self.copy_button.tick(dt_ms)
    }
}

/// 只读可选中复制输入框描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ReadOnlyInputDesc {
    /// 控件边界矩形。
    pub rect: Rect,
    /// 只读文本内容。
    pub value: String,
    /// 无障碍标签。
    pub label: String,
    /// 是否使用等宽字体样式变体（如哈希、路径、命令行）。
    pub monospace: bool,
    /// 是否在尾部内嵌一键复制按钮插槽。
    pub show_copy_button: bool,
    /// 内嵌复制按钮是否处于已复制反馈态。
    pub copied: bool,
    /// 可选的省略模式（与 [`crate::elided_text`] 配合处理超长路径/哈希）。
    pub elide_mode: Option<ElideMode>,
    /// 绘制 z-index。
    pub z: u16,
}

impl ReadOnlyInputDesc {
    /// 创建无初始矩形的只读复制输入框描述符（适用于 `ViewBuilder` 声明式自动布局）。
    #[must_use]
    pub fn value_only(value: impl Into<String>) -> Self {
        Self::new(Rect::ZERO, value)
    }

    /// 创建默认带内嵌复制按钮的只读输入框描述符。
    #[must_use]
    pub fn new(rect: Rect, value: impl Into<String>) -> Self {
        Self {
            rect,
            value: value.into(),
            label: "Read-only Value".to_owned(),
            monospace: false,
            show_copy_button: true,
            copied: false,
            elide_mode: None,
            z: 20,
        }
    }

    /// 从状态机同步构造描述符。
    #[must_use]
    pub fn from_state(rect: Rect, state: &ReadOnlyInputState) -> Self {
        Self::new(rect, state.value()).with_copied(state.copy_button().is_copied())
    }

    /// 设置无障碍标签。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 启用等宽字体变体。
    #[must_use]
    pub const fn with_monospace(mut self, monospace: bool) -> Self {
        self.monospace = monospace;
        self
    }

    /// 设置是否显示尾部复制按钮。
    #[must_use]
    pub const fn with_copy_button(mut self, show: bool) -> Self {
        self.show_copy_button = show;
        self
    }

    /// 设置已复制反馈态。
    #[must_use]
    pub const fn with_copied(mut self, copied: bool) -> Self {
        self.copied = copied;
        self
    }

    /// 配置长文本省略模式。
    #[must_use]
    pub const fn with_elide_mode(mut self, mode: Option<ElideMode>) -> Self {
        self.elide_mode = mode;
        self
    }

    /// 结合 `elide_mode` 与可用文本宽度计算显示文本（复用 `elided_text` 省略引擎）。
    #[must_use]
    pub fn resolved_display_text<F>(&self, measure: F) -> ElideResult
    where
        F: FnMut(&str) -> f32,
    {
        match self.elide_mode {
            Some(mode) => {
                elide_text_with_measure(&self.value, self.text_rect().width(), mode, measure)
            }
            None => ElideResult {
                display: self.value.clone(),
                was_elided: false,
            },
        }
    }

    /// 当长文本实际发生省略时生成条件溢出 Tooltip。
    #[must_use]
    pub fn overflow_tooltip(&self, viewport: Rect, was_elided: bool) -> Option<TooltipDesc> {
        if !was_elided || self.value.is_empty() {
            return None;
        }
        Some(TooltipDesc::labeled(
            self.rect,
            viewport,
            self.value.clone(),
        ))
    }

    /// 返回尾部内嵌复制按钮矩形。
    #[must_use]
    pub fn copy_button_rect(&self) -> Rect {
        let size = (self.rect.height() - 6.0).clamp(20.0, 28.0);
        Rect::new(
            self.rect.max().x - size - 3.0,
            self.rect.origin.y + (self.rect.height() - size) * 0.5,
            size,
            size,
        )
    }

    /// 返回文本内容可用区域矩形（已扣除内边距与右侧复制按钮槽位）。
    #[must_use]
    pub fn text_rect(&self) -> Rect {
        let right_pad = if self.show_copy_button {
            self.copy_button_rect().width() + 10.0
        } else {
            10.0
        };
        Rect::new(
            self.rect.origin.x + 10.0,
            self.rect.origin.y + 4.0,
            (self.rect.width() - 10.0 - right_pad).max(16.0),
            (self.rect.height() - 8.0).max(14.0),
        )
    }
}

/// 发射只读可选中复制输入框（24 态恒定图元数：背景 + 内嵌复制按钮底板 + 底部聚焦线 + 焦点环 = 4 个固定图元）。
#[must_use]
pub fn emit_read_only_input(
    node: u64,
    desc: &ReadOnlyInputDesc,
    state: ControlState,
    text_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let r = desc.rect;
    let z = desc.z;
    let mut primitives = Vec::with_capacity(6 + text_glyphs.len());
    let mut payloads = Vec::with_capacity(2 + text_glyphs.len());

    // 只读态与禁用态明确区分：只读态使用沉降/代码底板但保持可聚焦与清晰文本对比度。
    let (bg_fill, border) = if state.disabled {
        (Token::CONTROL_DISABLED_BG, Token::CONTROL_DISABLED_BORDER)
    } else {
        let fill = if desc.monospace {
            Token::CODE_BG
        } else {
            Token::SURFACE_SUNKEN
        };
        let bdr = if state.focused {
            Token::PRIMARY
        } else if state.phase == PointerPhase::Hovered {
            Token::INPUT_BORDER_HOVER
        } else {
            Token::CONTROL_STROKE
        };
        (fill, bdr)
    };
    primitives.push(outlined(r, TEXT_INPUT_RADIUS, bg_fill, border, 1.0, 0.0, z));

    // 尾部内嵌复制按钮底板（隐藏时透明以维持 24 态恒定图元数）。
    let copy_r = desc.copy_button_rect();
    let copy_fill = if state.disabled {
        Token::CONTROL_DISABLED_BG
    } else if desc.copied {
        Token::SUCCESS_SOFT
    } else if state.phase == PointerPhase::Pressed {
        Token::CONTROL_PRESSED
    } else if state.phase == PointerPhase::Hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let copy_border = if desc.copied {
        Token::SUCCESS
    } else {
        Token::CONTROL_STROKE
    };
    let mut copy_prim = outlined(
        copy_r,
        COPY_CONTROL_RADIUS,
        copy_fill,
        copy_border,
        1.0,
        0.0,
        z + 1,
    );
    let copy_alpha = if desc.show_copy_button { 1.0 } else { 0.0 };
    copy_prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, copy_alpha);
    primitives.push(copy_prim);

    // 内嵌复制按钮图标：只读表单附带的 CopyButton 在未禁用且可见时保持 M3 可动，隐藏时透明占位守住 Stable Shape。
    let copy_icon_tok = if state.disabled {
        Token::TEXT_DISABLED
    } else if desc.copied {
        Token::SUCCESS
    } else {
        Token::TEXT_PRIMARY
    };
    let copy_icon = if desc.copied {
        FluentIcon::Check
    } else {
        FluentIcon::Copy
    };
    let copy_id = read_only_copy_node(node);
    let icons = vec![
        IconDrawCommand::centered(
            IconSource::fluent(copy_icon),
            copy_r,
            COMPACT_COPY_ICON_SIZE,
            IconRenderOptions::new(copy_icon_tok)
                .with_opacity(copy_alpha)
                .with_disabled(state.disabled)
                .with_z(z + 2),
        )
        .with_motion_slot(copy_check_motion_binding(
            0,
            Some(copy_id),
            desc.copied,
            state.disabled || !desc.show_copy_button,
        )),
    ];

    // 聚焦底部强调线（2px PRIMARY，未聚焦时透明保持固定形状）。
    let mut underline = surface(
        Rect::new(
            r.origin.x + 1.0,
            r.max().y - 2.0,
            (r.width() - 2.0).max(0.0),
            2.0,
        ),
        0.0,
        Token::PRIMARY,
        z + 1,
    );
    underline.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
        z + 1,
        if state.focused && !state.disabled {
            1.0
        } else {
            0.0
        },
    );
    primitives.push(underline);

    let focus_visual = (state.focus_visible && !state.disabled)
        .then(|| crate::FocusVisualSpec::standard(r, TEXT_INPUT_RADIUS));

    if !text_glyphs.is_empty() {
        let text_tok = if state.disabled {
            Token::TEXT_DISABLED
        } else if desc.monospace {
            Token::CODE_TEXT
        } else {
            Token::TEXT_PRIMARY
        };
        emit_glyphs(text_glyphs, text_tok, z + 3, &mut primitives, &mut payloads);
    }

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), r)
            .with_shape(Shape::Rounded {
                radii: [TEXT_INPUT_RADIUS; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Text)
    });

    // 明确设置 `read_only(true)` 且在未禁用时保持 `focusable = true`。
    let a11y = A11yNode::new(Role::TextInput, desc.label.clone(), r)
        .with_value(desc.value.clone())
        .read_only(true)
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
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::TEXT_INPUT),
        );
    }

    if desc.show_copy_button && !state.disabled {
        let builtin = crate::BuiltinWidgetLabels::current();
        let btn_label = if desc.copied {
            builtin.copied
        } else {
            builtin.copy
        };
        out.with_sub_control(
            copy_id,
            HitRegion::new(copy_id, CONTROL_LAYER, u32::from(z) + 1, copy_r)
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::Button, btn_label, copy_r).clickable(),
            true,
        );
    }

    out
}

impl UiWidget for ReadOnlyInputDesc {
    type State = crate::copy_button::ReadOnlyInputState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::TextInput { ime_allowed: false };

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn initial_state(&self) -> Self::State {
        crate::copy_button::ReadOnlyInputState::new(self.value.clone())
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let width = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            crate::copy_button::READ_ONLY_INPUT_DEFAULT_WIDTH
        };
        Vec2::new(
            width,
            self.rect
                .height()
                .max(unbound_theme::typography::geometry::INPUT_HEIGHT),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            state.sync_external_value(&self.value);
            let mut desc = self.clone();
            desc.rect = rect;
            let font_size = crate::text_input::TEXT_INPUT_FONT_SIZE;
            let byte_index_at = |x: f32, text: &str| -> usize {
                let text_start_x = desc.text_rect().origin.x;
                let approx_char_w = (font_size * 0.56).max(6.0);
                let rel_x = (x - text_start_x).max(0.0);
                let target_chars = (rel_x / approx_char_w).round() as usize;
                text.char_indices()
                    .nth(target_chars)
                    .map_or(text.len(), |(idx, _)| idx)
            };
            match event {
                WidgetInputEvent::PointerDown {
                    pos,
                    click_count,
                    shift,
                    ..
                } => {
                    if desc.show_copy_button && desc.copy_button_rect().contains_point(*pos) {
                        let _ = state.queue_copy_selection_or_all();
                        state.set_dragging(false);
                        return WidgetReduceOutcome::absorbed();
                    }
                    if !rect.contains_point(*pos) {
                        return WidgetReduceOutcome::ignored();
                    }
                    if *click_count >= 2 {
                        state.select_all();
                        state.set_dragging(false);
                    } else {
                        let idx = byte_index_at(pos.x, state.value());
                        state.edit_mut().set_cursor(idx, *shift);
                        state.set_dragging(true);
                    }
                    true
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    if !state.is_dragging() {
                        return WidgetReduceOutcome::ignored();
                    }
                    let idx = byte_index_at(pos.x, state.value());
                    state.edit_mut().set_cursor(idx, true);
                    true
                }
                WidgetInputEvent::PointerUp { .. } | WidgetInputEvent::PointerCancel => {
                    if state.is_dragging() {
                        state.set_dragging(false);
                        return WidgetReduceOutcome::consumed();
                    }
                    false
                }
                WidgetInputEvent::Command { id, .. } => match id.as_str() {
                    unbound_input::commands::builtin_commands::TEXT_SELECT_ALL => {
                        state.select_all();
                        true
                    }
                    unbound_input::commands::builtin_commands::TEXT_COPY => {
                        let copied = state.queue_copy_selection_or_all();
                        if !copied.is_empty() {
                            return WidgetReduceOutcome::with_intent(WidgetIntent::ClipboardCopy(
                                copied,
                            ));
                        }
                        true
                    }
                    _ => false,
                },
                // shortcut-gate: allow: L0 只读文本选择光标移动
                WidgetInputEvent::KeyDown(chord) => match chord.key {
                    KeyName::Named("ArrowLeft") => {
                        let ev = if chord.ctrl {
                            TextInputEvent::MoveWordLeft {
                                extend: chord.shift,
                            }
                        } else {
                            TextInputEvent::MoveLeft {
                                extend: chord.shift,
                            }
                        };
                        let ti_desc = crate::text_input::TextInputDesc::new(rect).read_only(true);
                        let _ =
                            crate::text_input::reduce_text_input(&ti_desc, state.edit_mut(), &ev);
                        true
                    }
                    KeyName::Named("ArrowRight") => {
                        let ev = if chord.ctrl {
                            TextInputEvent::MoveWordRight {
                                extend: chord.shift,
                            }
                        } else {
                            TextInputEvent::MoveRight {
                                extend: chord.shift,
                            }
                        };
                        let ti_desc = crate::text_input::TextInputDesc::new(rect).read_only(true);
                        let _ =
                            crate::text_input::reduce_text_input(&ti_desc, state.edit_mut(), &ev);
                        true
                    }
                    KeyName::Named("Home") => {
                        let ev = TextInputEvent::Home {
                            extend: chord.shift,
                        };
                        let ti_desc = crate::text_input::TextInputDesc::new(rect).read_only(true);
                        let _ =
                            crate::text_input::reduce_text_input(&ti_desc, state.edit_mut(), &ev);
                        true
                    }
                    KeyName::Named("End") => {
                        let ev = TextInputEvent::End {
                            extend: chord.shift,
                        };
                        let ti_desc = crate::text_input::TextInputDesc::new(rect).read_only(true);
                        let _ =
                            crate::text_input::reduce_text_input(&ti_desc, state.edit_mut(), &ev);
                        true
                    }
                    _ => false,
                },
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn tick(
        &self,
        state: &mut Self::State,
        dt: f32,
        _policy: unbound_anim::MotionPolicy,
    ) -> WidgetTickOutcome {
        if !state.copy_button().is_copied() {
            return WidgetTickOutcome::IDLE;
        }
        // 运行时挂载探测阶段可能传入 dt == 0.0，此时不推进倒计时但如实声明保活。
        if !dt.is_finite() || dt <= 0.0 {
            return WidgetTickOutcome {
                repaint: false,
                relayout: false,
                keep_animating: true,
            };
        }
        let dt_ms = ((dt * 1000.0).round().max(1.0)).min(u32::MAX as f32) as u32;
        if state.tick(dt_ms) {
            WidgetTickOutcome::repaint_once()
        } else {
            WidgetTickOutcome {
                repaint: false,
                relayout: false,
                keep_animating: true,
            }
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        desc.copied = self.copied || state.copy_button().is_copied();
        let font_size = crate::text_input::TEXT_INPUT_FONT_SIZE;
        let resolved = desc.resolved_display_text(|s| text_ctx.measure_line(s, font_size, 400).x);
        let text_r = desc.text_rect();
        let glyphs = text_ctx.shape_line(
            &resolved.display,
            text_r,
            font_size,
            400,
            AlignX::Left,
            AlignY::Middle,
        );
        let mut out = crate::copy_button::emit_read_only_input(node, &desc, control, &glyphs);
        if !control.disabled
            && let Some((sel_start, sel_end)) = state.edit().selection()
        {
            let full_len = state.value().len().max(1);
            let display_text = &resolved.display;
            let (sel_x0, sel_x1) = if sel_start == 0 && sel_end >= state.value().len() {
                let w = text_ctx
                    .measure_line(display_text, font_size, 400)
                    .x
                    .min(text_r.width());
                (text_r.origin.x, text_r.origin.x + w)
            } else {
                let start_ratio = (sel_start as f32) / (full_len as f32);
                let end_ratio = (sel_end as f32) / (full_len as f32);
                let total_w = text_ctx
                    .measure_line(display_text, font_size, 400)
                    .x
                    .min(text_r.width());
                (
                    text_r.origin.x + total_w * start_ratio,
                    text_r.origin.x + total_w * end_ratio,
                )
            };
            let sel_w = (sel_x1 - sel_x0).max(2.0).min(text_r.width());
            let sel_rect = Rect::new(
                sel_x0,
                text_r.origin.y + 4.0,
                sel_w,
                (text_r.height() - 8.0).max(8.0),
            );
            out.primitives.push(crate::primitive::surface(
                sel_rect,
                2.0,
                unbound_theme::Token::PRIMARY_SOFT,
                desc.z + 2,
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_headless::{FrameBuilder, Harness, NodeKind};

    #[test]
    fn copy_button_transient_feedback_and_reset() {
        let mut st = CopyButtonState::new();
        assert!(!st.is_copied());
        assert_eq!(st.status_label(), "Copy");

        let mut clipboard = String::new();
        st.trigger_copy("sha256:abcdef", |text| clipboard = text.to_owned());
        assert_eq!(clipboard, "sha256:abcdef");
        assert!(st.is_copied());
        assert_eq!(st.status_label(), "Copied");
        assert_eq!(st.copy_count(), 1);

        assert!(!st.tick(1000));
        assert!(st.is_copied());
        assert!(st.tick(500));
        assert!(!st.is_copied());
        assert_eq!(st.status_label(), "Copy");
    }

    #[test]
    fn format_copyable_notice_text_joins_title_and_message_cleanly() {
        assert_eq!(
            format_copyable_notice_text("Warning", "Disk almost full"),
            "Warning\nDisk almost full"
        );
        assert_eq!(format_copyable_notice_text("Only title", ""), "Only title");
        assert_eq!(
            format_copyable_notice_text("", "Only message"),
            "Only message"
        );
        assert_eq!(format_copyable_notice_text("", ""), "");
    }

    #[test]
    fn notice_copy_state_queues_payload_and_resets_after_1500ms() {
        let mut st = NoticeCopyState::new();
        assert!(!st.is_copied());
        assert_eq!(st.take_pending_clipboard_copy(), None);

        let queued = st.queue_copy("Title\nBody");
        assert_eq!(queued, "Title\nBody");
        assert!(st.is_copied());
        assert_eq!(
            st.take_pending_clipboard_copy().as_deref(),
            Some("Title\nBody")
        );
        assert_eq!(st.take_pending_clipboard_copy(), None);

        assert!(!st.tick(1499));
        assert!(st.is_copied());
        assert!(st.tick(1));
        assert!(!st.is_copied());
    }

    #[test]
    fn read_only_input_selection_copy_and_a11y_distinction() {
        let mut st = ReadOnlyInputState::new("vulkan-capture --frame=42");
        st.set_selection(0, 14);
        assert_eq!(st.selected_text(), Some("vulkan-capture"));

        let mut copied = String::new();
        let res = st.copy_selection_or_all(|s| copied = s.to_owned());
        assert_eq!(res, "vulkan-capture");
        assert_eq!(copied, "vulkan-capture");
        assert!(st.copy_button().is_copied());

        let rect = Rect::new(24.0, 24.0, 320.0, 32.0);
        let desc = ReadOnlyInputDesc::from_state(rect, &st).with_monospace(true);
        let out = emit_read_only_input(10, &desc, ControlState::default(), &[]);
        // 只读态仍可聚焦，与禁用态严格区分。
        assert!(out.focusable);
        let a11y = out.a11y.as_ref().expect("ReadOnlyInput must emit A11yNode");
        assert!(a11y.read_only);
        assert!(!a11y.disabled);
        assert!(a11y.to_accesskit(&[]).is_read_only());

        // 无头几何健康检查。
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let mut frame = FrameBuilder::new(viewport);
        frame.open(NodeKind::Container, viewport, "Root");
        frame.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect,
            "ReadOnlyInput",
        );
        frame.close();
        frame.close();
        assert!(Harness::assert_clean(&frame.build()).is_clean());
    }

    #[test]
    fn copy_button_and_read_only_input_stable_shape() {
        let btn_desc = CopyButtonDesc::new(Rect::new(10.0, 10.0, 80.0, 32.0));
        let btn_base = emit_copy_button(1, &btn_desc, ControlState::default(), &[])
            .primitives
            .len();
        let btn_copied = emit_copy_button(
            1,
            &btn_desc.clone().with_copied(true),
            ControlState::default(),
            &[],
        )
        .primitives
        .len();
        assert_eq!(btn_base, btn_copied);

        let ro_desc = ReadOnlyInputDesc::new(Rect::new(10.0, 50.0, 280.0, 32.0), "0xdeadbeef");
        let ro_base = emit_read_only_input(2, &ro_desc, ControlState::default(), &[])
            .primitives
            .len();

        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let st = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        assert_eq!(
                            emit_copy_button(1, &btn_desc, st, &[]).primitives.len(),
                            btn_base
                        );
                        assert_eq!(
                            emit_read_only_input(2, &ro_desc, st, &[]).primitives.len(),
                            ro_base
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn compact_copy_button_emits_standard_fluent_icons_with_stable_shape() {
        use crate::icon_renderer::IconEmitContext;
        use unbound_gpu::data::PrimType;
        use unbound_icons::IconAtlas;

        let rect = Rect::new(20.0, 16.0, NOTICE_COPY_BUTTON_SIZE, NOTICE_COPY_BUTTON_SIZE);
        let mut atlas = IconAtlas::new();
        let mut resolved_counts = Vec::new();

        for copied in [false, true] {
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
                            let mut primitives = Vec::new();
                            let mut icons = Vec::new();
                            emit_compact_copy_button(
                                rect,
                                10,
                                copied,
                                control,
                                0.5,
                                &mut primitives,
                                &mut icons,
                            );

                            assert_eq!(primitives.len(), 1);
                            assert_ne!(primitives[0].prim_type(), PrimType::Curve);
                            assert!(primitives[0].opacity() <= 0.501);
                            assert_eq!(icons.len(), 1);
                            let expected_icon = if copied {
                                FluentIcon::Check
                            } else {
                                FluentIcon::Copy
                            };
                            assert_eq!(icons[0].source, IconSource::fluent(expected_icon));
                            assert_eq!(icons[0].rect, rect);
                            assert_eq!(icons[0].options.size, Some(COMPACT_COPY_ICON_SIZE));
                            assert_eq!(icons[0].options.disabled, disabled);
                            assert!((icons[0].options.opacity - 0.5).abs() < 1e-6);

                            let mut out = WidgetOutput {
                                primitives,
                                icons,
                                ..Default::default()
                            };
                            IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
                                &mut out,
                                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
                            );
                            assert_eq!(out.primitives.len(), 2);
                            assert_eq!(out.primitives[1].prim_type(), PrimType::Glyph);
                            resolved_counts.push(out.primitives.len());
                        }
                    }
                }
            }
        }
        assert_eq!(resolved_counts.len(), 48);
        assert!(resolved_counts.windows(2).all(|w| w[0] == w[1]));
    }

    #[test]
    fn card_gutter_contract_keeps_the_text_column_out_of_the_copy_slot() {
        let card = Rect::new(100.0, 40.0, 360.0, 96.0);
        let gutter = copy_gutter_rect(card);
        assert_eq!(gutter.width(), COPY_BUTTON_GUTTER_WIDTH);
        assert_eq!(gutter.max().x, card.max().x);

        let with_copy = copy_text_column_rect(card, false);
        assert_eq!(with_copy.max().x, card.max().x - COPY_BUTTON_TEXT_INSET);
        assert!(
            with_copy.max().x <= gutter.origin.x,
            "text column must stop before the gutter"
        );

        let with_close = copy_text_column_rect(card, true);
        assert_eq!(
            with_close.max().x,
            card.max().x - COPY_BUTTON_TEXT_INSET_WITH_CLOSE
        );

        let visual = copy_visual_rect(card, false, 12.0);
        assert_eq!(visual.size.x, COPY_BUTTON_VISUAL_SIZE);
        assert!(gutter.contains_point(visual.origin));
        let hit = copy_hit_rect(visual);
        assert!(hit.width() >= COPY_BUTTON_HIT_SIZE);
        assert!(hit.height() >= COPY_BUTTON_HIT_SIZE);
    }

    #[test]
    fn labelled_copy_button_reports_icon_gap_text_as_intrinsic_width() {
        let desc = CopyButtonDesc::new(Rect::new(0.0, 0.0, 24.0, 24.0)).with_label("Copy");
        assert!(desc.show_label);
        let label_rect = desc.label_rect();
        assert!(label_rect.origin.x >= 8.0 + COPY_BUTTON_ICON_SIZE + COPY_BUTTON_LABEL_GAP);
        assert_eq!(desc.label, "Copy");
        assert!(!desc.copied);
    }

    #[test]
    fn card_emphasis_raises_icon_contrast_without_adding_primitives() {
        let rect = Rect::new(0.0, 0.0, 24.0, 24.0);
        let rest = CopyButtonDesc::new(rect);
        let emphasized = CopyButtonDesc::new(rect).with_emphasis(CopyButtonEmphasis::HostHover);
        let rest_out = emit_copy_button(1, &rest, ControlState::default(), &[]);
        let emph_out = emit_copy_button(2, &emphasized, ControlState::default(), &[]);
        assert_eq!(rest_out.primitives.len(), emph_out.primitives.len());
        // 卡片强调态同时抬升底板与图标对比度。
        assert_ne!(
            rest_out.primitives[0].fill_token_or_uv,
            emph_out.primitives[0].fill_token_or_uv
        );
        assert_eq!(rest_out.icons.len(), 1);
        assert_eq!(emph_out.icons.len(), 1);
        assert_ne!(
            rest_out.icons[0].options.color,
            emph_out.icons[0].options.color
        );
        // 按钮在两种卡片态下都可见，绝不靠纯悬停才出现。
        assert!(rest_out.hit.is_some());
        assert!(emph_out.hit.is_some());
    }

    #[test]
    fn copy_button_binds_m3_checkmark_draw_and_read_only_stays_animated() {
        use std::time::Instant;
        use unbound_anim::{
            IconMotionEvent, IconMotionState, IconSpringProfile, MotionCategory, MotionPolicy,
        };
        use unbound_icons::{AnimatedIconPreset, IconMotionRig};

        // 1. Copy 不绑定 CheckmarkDraw（悬停回退默认 Bounce），仅点击切换为 Check 后触发 Tier C CheckmarkDraw Rig
        assert_eq!(FluentIcon::Copy.motion_rig(), None);
        assert_eq!(
            FluentIcon::Check.motion_rig(),
            Some(IconMotionRig::Analytic(AnimatedIconPreset::CheckmarkDraw))
        );

        // 2. 独立 CopyButton：正常态 M3 Movement StateMorph，禁用态强制 M0 静默
        let rect = Rect::new(0.0, 0.0, 32.0, 32.0);
        let normal = emit_copy_button(1, &CopyButtonDesc::new(rect), ControlState::default(), &[]);
        let copied = emit_copy_button(
            1,
            &CopyButtonDesc::new(rect).with_copied(true),
            ControlState::default(),
            &[],
        );
        let disabled = emit_copy_button(
            1,
            &CopyButtonDesc::new(rect),
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &[],
        );

        let b_normal = normal.icons[0].motion_slot.expect("copy binding");
        let b_copied = copied.icons[0].motion_slot.expect("copied binding");
        let b_disabled = disabled.icons[0].motion_slot.expect("disabled binding");
        assert_eq!(b_normal.max_tier(), IconMotionTier::M3);
        assert_eq!(
            b_normal.spring_profile,
            Some(IconSpringProfile::SpatialExpressive)
        );
        assert_eq!(b_normal.state_target, Some(0.0));
        assert_eq!(b_copied.state_target, Some(1.0));
        assert!(b_disabled.slot.is_silent());

        // 3. 只读表单附带的 CopyButton：read_only=true 时保持 M3 可动，disabled=true 时强制 M0 抑制
        let ro_desc = ReadOnlyInputDesc::new(Rect::new(0.0, 0.0, 280.0, 32.0), "token-123");
        let ro_active = emit_read_only_input(20, &ro_desc, ControlState::default(), &[]);
        let ro_disabled = emit_read_only_input(
            20,
            &ro_desc,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &[],
        );
        let ro_b = ro_active.icons[0].motion_slot.expect("read_only copy slot");
        assert_eq!(ro_b.trigger_node, Some(read_only_copy_node(20)));
        assert_eq!(ro_b.max_tier(), IconMotionTier::M3);
        assert!(
            ro_disabled.icons[0]
                .motion_slot
                .expect("disabled ro slot")
                .slot
                .is_silent()
        );

        // 4. reduced_motion 下 Copy -> Check StateMorph 直接瞬切终态 1.0
        let mut morph = IconMotionState::new(b_normal.spec);
        let outcome = morph.handle_event(
            IconMotionEvent::StateChange { target: 1.0 },
            Instant::now(),
            MotionPolicy::reduced(),
            MotionCategory::Movement,
        );
        assert!(!outcome.is_animating);
        assert!((outcome.progress - 1.0).abs() < 1e-6);
    }

    #[test]
    fn copy_button_uses_control_hover_and_control_pressed_tokens() {
        let desc = CopyButtonDesc::new(Rect::new(0.0, 0.0, 96.0, 32.0));
        let hovered = emit_copy_button(
            1,
            &desc,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
        );
        let pressed = emit_copy_button(
            1,
            &desc,
            ControlState {
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
            &[],
        );
        assert_eq!(
            hovered.primitives[0].fill_token_or_uv,
            u32::from(Token::CONTROL_HOVER.raw())
        );
        assert_eq!(
            pressed.primitives[0].fill_token_or_uv,
            u32::from(Token::CONTROL_PRESSED.raw())
        );
    }

    #[test]
    fn copy_button_widget_reduce_marks_copied_and_tick_resets_after_1500ms() {
        use unbound_anim::MotionPolicy;
        use unbound_input::PointerButton;

        let rect = Rect::new(0.0, 0.0, 32.0, 32.0);
        let desc = CopyButtonDesc::new(rect);
        let mut state = CopyButtonState::new();
        let ctx = WidgetReduceCtx {
            host_key: 42,
            ..WidgetReduceCtx::default()
        };

        // 静止常态下 tick 返回 IDLE。
        assert_eq!(
            desc.tick(&mut state, 0.016, MotionPolicy::normal()),
            WidgetTickOutcome::IDLE
        );

        // PointerUp 触发复制并立即标记已复制。
        let down = desc.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDown {
                pos: Vec2::new(16.0, 16.0),
                button: PointerButton::Left,
                click_count: 1,
                shift: false,
            },
            &ctx,
        );
        assert_eq!(down, WidgetReduceOutcome::consumed());
        assert!(!down.absorbs_gesture());
        assert!(!state.is_copied());

        let up = desc.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerUp {
                pos: Vec2::new(16.0, 16.0),
                button: PointerButton::Left,
            },
            &ctx,
        );
        assert_eq!(
            up,
            WidgetReduceOutcome::with_intent(WidgetIntent::Activate { sub_key: None })
        );
        assert!(state.is_copied());
        assert_eq!(state.remaining_ms(), COPY_FEEDBACK_DURATION_MS);

        // 挂载探测阶段 dt == 0.0 不消耗倒计时，但必须保活。
        let probe = desc.tick(&mut state, 0.0, MotionPolicy::normal());
        assert!(probe.keep_animating);
        assert!(!probe.repaint);
        assert_eq!(state.remaining_ms(), COPY_FEEDBACK_DURATION_MS);

        // 推进 1.0 秒仍在反馈期，继续保活。
        let mid = desc.tick(&mut state, 1.0, MotionPolicy::normal());
        assert!(mid.keep_animating);
        assert!(!mid.repaint);
        assert!(state.is_copied());
        assert_eq!(state.remaining_ms(), 500);

        // 再推进 0.5 秒满 1500ms，触发重绘并复原常态。
        let done = desc.tick(&mut state, 0.5, MotionPolicy::normal());
        assert_eq!(done, WidgetTickOutcome::repaint_once());
        assert!(!state.is_copied());
        assert_eq!(state.remaining_ms(), 0);
    }

    #[test]
    fn copy_button_emit_laid_out_preserves_external_copied_flag() {
        let rect = Rect::new(0.0, 0.0, 32.0, 32.0);
        let desc = CopyButtonDesc::new(rect).with_copied(true);
        let state = CopyButtonState::new();
        assert!(!state.is_copied());

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let out = desc.emit_laid_out(77, rect, ControlState::default(), &state, &mut text_ctx);
        assert_eq!(out.icons.len(), 1);
        assert_eq!(out.icons[0].source, IconSource::fluent(FluentIcon::Check));
        assert_eq!(
            out.primitives[0].fill_token_or_uv,
            u32::from(Token::SUCCESS_SOFT.raw())
        );
    }

    /// 通用限时瞬态反馈 `UiWidget` 契约校验原语：
    /// 1. 初始态为空闲，`tick()` 返回 `WidgetTickOutcome::IDLE`；
    /// 2. 触发主交互事件后立即进入活跃反馈态；
    /// 3. `dt == 0.0` 探测与未超时的 `tick()` 均维持活跃态并声明 `keep_animating == true`；
    /// 4. `tick()` 跨过超时时长后自动回落至空闲态，请求一次重绘并停止动画保活；
    /// 5. 后续 `tick()` 恢复 `WidgetTickOutcome::IDLE`。
    fn assert_timed_feedback_ui_widget_contract<W: UiWidget>(
        label: &str,
        widget: &W,
        rect: Rect,
        trigger_events: &[WidgetInputEvent],
        is_feedback_active: impl Fn(&W::State) -> bool,
        timeout_secs: f32,
    ) {
        let mut state = widget.initial_state();
        assert!(
            !is_feedback_active(&state),
            "[{label}] initial feedback state must be idle"
        );
        let idle_tick = widget.tick(&mut state, 1.0 / 60.0, unbound_anim::MotionPolicy::normal());
        assert_eq!(
            idle_tick,
            WidgetTickOutcome::IDLE,
            "[{label}] idle widget must return WidgetTickOutcome::IDLE on tick"
        );

        let ctx = WidgetReduceCtx::default();
        for event in trigger_events {
            let _ = widget.reduce(&mut state, rect, event, &ctx);
        }
        assert!(
            is_feedback_active(&state),
            "[{label}] primary interaction must activate timed feedback state"
        );

        let probe_tick = widget.tick(&mut state, 0.0, unbound_anim::MotionPolicy::normal());
        assert!(
            probe_tick.keep_animating && !probe_tick.repaint,
            "[{label}] zero-dt probe while active must keep_animating without repaint, got {probe_tick:?}"
        );
        assert!(
            is_feedback_active(&state),
            "[{label}] zero-dt probe must not expire active feedback"
        );

        let mid_tick = widget.tick(
            &mut state,
            timeout_secs * 0.4,
            unbound_anim::MotionPolicy::normal(),
        );
        assert!(
            mid_tick.keep_animating,
            "[{label}] mid-duration tick must keep_animating, got {mid_tick:?}"
        );
        assert!(
            is_feedback_active(&state),
            "[{label}] feedback must remain active before timeout elapses"
        );

        let expire_tick = widget.tick(
            &mut state,
            timeout_secs + 0.1,
            unbound_anim::MotionPolicy::normal(),
        );
        assert!(
            !is_feedback_active(&state),
            "[{label}] ticking past timeout must reset feedback back to idle"
        );
        assert!(
            expire_tick.repaint && !expire_tick.keep_animating,
            "[{label}] expiration tick must repaint once and stop animating, got {expire_tick:?}"
        );

        let post_idle_tick =
            widget.tick(&mut state, 1.0 / 60.0, unbound_anim::MotionPolicy::normal());
        assert_eq!(
            post_idle_tick,
            WidgetTickOutcome::IDLE,
            "[{label}] post-expiration tick must settle to WidgetTickOutcome::IDLE"
        );
    }

    #[test]
    fn timed_feedback_ui_widgets_activate_and_reset_via_tick_contract() {
        let timeout_secs = (COPY_FEEDBACK_DURATION_MS as f32) / 1000.0;

        // 1. CopyButtonDesc（主点击触发复制反馈）
        let copy_rect = Rect::new(0.0, 0.0, 96.0, 32.0);
        let copy_center = Vec2::new(48.0, 16.0);
        let copy_desc = CopyButtonDesc::new(copy_rect).with_label("Copy");
        assert_timed_feedback_ui_widget_contract(
            "CopyButtonDesc(click)",
            &copy_desc,
            copy_rect,
            &[
                WidgetInputEvent::PointerDown {
                    pos: copy_center,
                    button: unbound_input::PointerButton::Left,
                    click_count: 1,
                    shift: false,
                },
                WidgetInputEvent::PointerUp {
                    pos: copy_center,
                    button: unbound_input::PointerButton::Left,
                },
            ],
            CopyButtonState::is_copied,
            timeout_secs,
        );

        // 2. ReadOnlyInputDesc（点击内嵌复制按钮触发复制反馈）
        let ro_rect = Rect::new(0.0, 0.0, 260.0, 32.0);
        let ro_desc = ReadOnlyInputDesc::new(ro_rect, "https://example.invalid/token");
        let ro_btn = ro_desc.copy_button_rect();
        let ro_btn_center = Vec2::new(
            ro_btn.origin.x + ro_btn.width() * 0.5,
            ro_btn.origin.y + ro_btn.height() * 0.5,
        );
        assert_timed_feedback_ui_widget_contract(
            "ReadOnlyInputDesc(copy_button_click)",
            &ro_desc,
            ro_rect,
            &[WidgetInputEvent::PointerDown {
                pos: ro_btn_center,
                button: unbound_input::PointerButton::Left,
                click_count: 1,
                shift: false,
            }],
            |state| state.copy_button().is_copied(),
            timeout_secs,
        );

        // 3. ReadOnlyInputDesc（TEXT_COPY 语义命令触发复制反馈）
        assert_timed_feedback_ui_widget_contract(
            "ReadOnlyInputDesc(TEXT_COPY)",
            &ro_desc,
            ro_rect,
            &[WidgetInputEvent::Command {
                id: unbound_input::CommandId(
                    unbound_input::commands::builtin_commands::TEXT_COPY.to_owned(),
                ),
                phase: unbound_input::TriggerPhase::Press,
            }],
            |state| state.copy_button().is_copied(),
            timeout_secs,
        );
    }
}
