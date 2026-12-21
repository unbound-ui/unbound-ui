//! 数字输入框：滑动调值、点击编辑、回车求值。
//!
//! 两种交互模式共享同一个状态机：
//!
//! * **滑动（Scrub）** — 按住主键水平拖拽可按 `delta_x * step` 改变数值。
//!   `Shift` 将步长乘以 10，`Alt` 将步长除以 10，无需额外控件即可粗调与微调。
//! * **编辑（Edit）** — 无位移点击（或双击）切换为 [`TextEditState`]。
//!   提交时会计算简单算术表达式，例如 `120 + 45 * 2` 会得出 `210` 而非被拒绝。
//!
//! 输出器不负责文本塑形：调用方需排版 [`NumberInputState::display_text`]，
//! 并将字形四边形传回，方式与文本输入框一致。

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_input::{ActivationPolicy, CursorKind, FocusId, FocusNode, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::text_input::{
    TextEditState, TextInputDesc, TextInputEvent, focus_underline, reduce_text_input,
};
use crate::{ControlState, FocusEmit, WidgetOutput};
use unbound_input::KeyName;
use unbound_math::Vec2;
use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetIntent, WidgetReduceCtx, WidgetReduceOutcome};

/// 微调按钮的宽度。对齐 WinUI `NumberBoxSpinButtonStyle` 的 `MinWidth = 32`。
pub const SPIN_WIDTH: f32 = 32.0;
/// 微调按钮的外边距。对齐 WinUI `UpSpinButton Margin = 4`。
const SPIN_MARGIN: f32 = 4.0;
/// 微调列总宽度：左右各 4px 外边距加两个 32px 按钮，
/// 对齐 WinUI `SpinButtonsColumn.Width = 72`。
const SPIN_AREA: f32 = SPIN_MARGIN * 2.0 + SPIN_WIDTH * 2.0;
/// 输入框边框与文本之间的内边距。
pub const NUMBER_PADDING: f32 = 10.0;
/// 输入框的圆角半径。对齐 WinUI `ControlCornerRadius = 4`。
pub const NUMBER_RADIUS: f32 = 4.0;
/// 数字输入框默认固有宽度（ADR-0142 编辑/数值容器型稳定宽）。
pub const NUMBER_INPUT_DEFAULT_WIDTH: f32 = 120.0;

/// 数字输入框的格式化策略与硬性边界。
#[derive(Clone, Debug, PartialEq)]
pub struct NumberInputDesc {
    /// 输入框矩形。
    pub rect: Rect,
    /// 无障碍标签。
    pub label: String,
    /// 允许的最小值。
    pub min: f64,
    /// 允许的最大值。
    pub max: f64,
    /// 滑动/微调步长。
    pub step: f64,
    /// 小数点后保留的位数。
    pub precision: u8,
    /// 单位后缀（`"px"`、`"%"`）。
    pub unit: String,
    /// 前缀（`"$"`、`"≈"`）。
    pub prefix: String,
    /// 是否禁用交互。
    pub disabled: bool,
    /// 绘制顺序键。
    pub z: u16,
}

impl NumberInputDesc {
    /// 创建限制在 `min` 与 `max` 之间、步长为 1 的输入框描述符。
    #[must_use]
    pub fn new(rect: Rect, min: f64, max: f64) -> Self {
        Self {
            rect,
            label: String::new(),
            min,
            max,
            step: 1.0,
            precision: 0,
            unit: String::new(),
            prefix: String::new(),
            disabled: false,
            z: 730,
        }
    }
}

/// 输入框当前所处的模式。
#[derive(Clone, Debug, PartialEq)]
pub enum NumberMode {
    /// 水平拖拽以修改数值。
    Scrub,
    /// 内联文本编辑器接管键盘输入。
    Edit(TextEditState),
}

/// 单个数字输入框的实时状态。
#[derive(Clone, Debug, PartialEq)]
pub struct NumberInputState {
    value: f64,
    mode: NumberMode,
    drag_origin_x: f32,
    drag_origin_value: f64,
    dragging: bool,
}

impl Default for NumberInputState {
    fn default() -> Self {
        Self::new(0.0)
    }
}

impl NumberInputState {
    /// 创建持有初始值 `value` 的状态。
    #[must_use]
    pub fn new(value: f64) -> Self {
        Self {
            value,
            mode: NumberMode::Scrub,
            drag_origin_x: 0.0,
            drag_origin_value: value,
            dragging: false,
        }
    }

    /// 当前数值。
    #[must_use]
    pub fn value(&self) -> f64 {
        self.value
    }

    /// 当前模式。
    #[must_use]
    pub fn mode(&self) -> &NumberMode {
        &self.mode
    }

    /// 内联编辑器是否处于打开状态。
    #[must_use]
    pub fn is_editing(&self) -> bool {
        matches!(self.mode, NumberMode::Edit(_))
    }

    /// 打开时的内联编辑器引用。
    #[must_use]
    pub fn edit(&self) -> Option<&TextEditState> {
        match &self.mode {
            NumberMode::Edit(edit) => Some(edit),
            NumberMode::Scrub => None,
        }
    }

    /// 设置数值，夹紧至 `[min, max]` 并按 `precision` 四舍五入。
    pub fn set_value(&mut self, value: f64, desc: &NumberInputDesc) -> bool {
        if !value.is_finite() {
            return false;
        }
        let snapped = round_to(value.clamp(desc.min, desc.max), desc.precision);
        let changed = (snapped - self.value).abs() > f64::EPSILON;
        self.value = snapped;
        changed
    }

    /// 按整数倍步长增减（用于微调按钮与方向键）。
    pub fn step_by(&mut self, steps: i32, desc: &NumberInputDesc) -> bool {
        self.set_value(self.value + desc.step * f64::from(steps), desc)
    }

    /// 在 `x` 处开始滑动手势。
    pub fn begin_drag(&mut self, x: f32) {
        self.drag_origin_x = x;
        self.drag_origin_value = self.value;
        self.dragging = true;
    }

    /// 继续滑动手势。
    ///
    /// 新值始终基于手势起点计算，因此来回拖拽不会累积舍入误差。
    pub fn drag_to(&mut self, x: f32, shift: bool, alt: bool, desc: &NumberInputDesc) -> bool {
        if !self.dragging {
            return false;
        }
        let modifier = if shift {
            10.0
        } else if alt {
            0.1
        } else {
            1.0
        };
        let value =
            self.drag_origin_value + f64::from(x - self.drag_origin_x) * desc.step * modifier;
        self.set_value(value, desc)
    }

    /// 结束滑动手势。
    pub fn end_drag(&mut self) {
        self.dragging = false;
    }

    /// 是否正在进行滑动手势。
    #[must_use]
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// 打开内联编辑器，并预填当前数值。
    pub fn begin_edit(&mut self, desc: &NumberInputDesc) {
        self.mode = NumberMode::Edit(TextEditState::with_text(self.format_value(desc)));
    }

    /// 将文本输入事件路由至内联编辑器。
    pub fn edit_event(
        &mut self,
        desc: &NumberInputDesc,
        event: &TextInputEvent,
    ) -> crate::text_input::TextInputOutcome {
        let editor_desc = edit_desc(desc);
        match &mut self.mode {
            NumberMode::Edit(edit) => reduce_text_input(&editor_desc, edit, event),
            NumberMode::Scrub => Default::default(),
        }
    }

    /// 提交内联编辑器。
    ///
    /// 若表达式无法求值，编辑器保持打开且原值不变，避免误输入破坏原有数值。
    pub fn commit_edit(&mut self, desc: &NumberInputDesc) -> Option<f64> {
        let NumberMode::Edit(edit) = &self.mode else {
            return None;
        };
        let parsed = evaluate_expression(edit.text())?;
        self.set_value(parsed, desc);
        self.mode = NumberMode::Scrub;
        Some(self.value)
    }

    /// 放弃编辑并关闭内联编辑器。
    pub fn cancel_edit(&mut self) {
        self.mode = NumberMode::Scrub;
    }

    /// 调用方应塑形显示的文本。
    #[must_use]
    pub fn display_text(&self, desc: &NumberInputDesc) -> String {
        match &self.mode {
            NumberMode::Edit(edit) => edit.text().to_owned(),
            NumberMode::Scrub => self.format_value(desc),
        }
    }

    /// `prefix + number + unit`。
    #[must_use]
    pub fn format_value(&self, desc: &NumberInputDesc) -> String {
        format!(
            "{}{}{}",
            desc.prefix,
            format_number(self.value, desc.precision),
            desc.unit
        )
    }
}

fn edit_desc(desc: &NumberInputDesc) -> TextInputDesc {
    let mut editor = TextInputDesc::new(desc.rect);
    editor.label = desc.label.clone();
    editor.disabled = desc.disabled;
    editor.max_bytes = 64;
    editor
}

/// 四舍五入到小数点后 `precision` 位。
#[must_use]
pub fn round_to(value: f64, precision: u8) -> f64 {
    let factor = 10f64.powi(i32::from(precision.min(12)));
    (value * factor).round() / factor
}

/// 固定小数位格式化，去除超出 `precision` 的末尾零。
#[must_use]
pub fn format_number(value: f64, precision: u8) -> String {
    let mut text = format!(
        "{value:.precision$}",
        precision = usize::from(precision.min(12))
    );
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    if text == "-0" {
        text = "0".into();
    }
    text
}

/// 支持括号与一元负号的 `+ - * /` 求值。
///
/// 解析器故意保持极简：仅接受数字框中常见的算术表达式，其余返回 `None`，且永不 panic。
#[must_use]
pub fn evaluate_expression(input: &str) -> Option<f64> {
    let mut parser = Parser {
        bytes: input.as_bytes(),
        index: 0,
    };
    let value = parser.expression()?;
    parser.skip_space();
    if parser.index == parser.bytes.len() && value.is_finite() {
        Some(value)
    } else {
        None
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    index: usize,
}

impl Parser<'_> {
    fn skip_space(&mut self) {
        while self
            .bytes
            .get(self.index)
            .is_some_and(u8::is_ascii_whitespace)
        {
            self.index += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_space();
        self.bytes.get(self.index).copied()
    }

    fn expression(&mut self) -> Option<f64> {
        let mut value = self.term()?;
        loop {
            match self.peek() {
                Some(b'+') => {
                    self.index += 1;
                    value += self.term()?;
                }
                Some(b'-') => {
                    self.index += 1;
                    value -= self.term()?;
                }
                _ => return Some(value),
            }
        }
    }

    fn term(&mut self) -> Option<f64> {
        let mut value = self.factor()?;
        loop {
            match self.peek() {
                Some(b'*') => {
                    self.index += 1;
                    value *= self.factor()?;
                }
                Some(b'/') => {
                    self.index += 1;
                    let divisor = self.factor()?;
                    if divisor == 0.0 {
                        return None;
                    }
                    value /= divisor;
                }
                _ => return Some(value),
            }
        }
    }

    fn factor(&mut self) -> Option<f64> {
        match self.peek()? {
            b'-' => {
                self.index += 1;
                Some(-self.factor()?)
            }
            b'+' => {
                self.index += 1;
                self.factor()
            }
            b'(' => {
                self.index += 1;
                let value = self.expression()?;
                if self.peek()? != b')' {
                    return None;
                }
                self.index += 1;
                Some(value)
            }
            b'0'..=b'9' | b'.' => self.number(),
            _ => None,
        }
    }

    fn number(&mut self) -> Option<f64> {
        self.skip_space();
        let start = self.index;
        while self
            .bytes
            .get(self.index)
            .is_some_and(|byte| byte.is_ascii_digit() || *byte == b'.')
        {
            self.index += 1;
        }
        if start == self.index {
            return None;
        }
        std::str::from_utf8(&self.bytes[start..self.index])
            .ok()?
            .parse()
            .ok()
    }
}

/// 微调按钮并排位于输入框右端：此处返回左侧的“加”按钮矩形。
///
/// WinUI 的 `UpSpinButton` 在左、`DownSpinButton` 在右，两者各占 32px 宽、
/// 上下各留 4px（`Margin = 4` / `0,4,4,4`）。
#[must_use]
pub fn spin_up_rect(rect: Rect) -> Rect {
    Rect::new(
        rect.max().x - SPIN_MARGIN - SPIN_WIDTH * 2.0,
        rect.origin.y + SPIN_MARGIN,
        SPIN_WIDTH,
        (rect.size.y - SPIN_MARGIN * 2.0).max(0.0),
    )
}

/// 右侧的“减”按钮矩形，与 [`spin_up_rect`] 等高并紧邻。
#[must_use]
pub fn spin_down_rect(rect: Rect) -> Rect {
    let up = spin_up_rect(rect);
    Rect::new(up.max().x, up.origin.y, up.size.x, up.size.y)
}

/// 可用于显示格式化数字的文本矩形。
#[must_use]
pub fn number_text_rect(rect: Rect) -> Rect {
    Rect::new(
        rect.origin.x + NUMBER_PADDING,
        rect.origin.y,
        (rect.size.x - NUMBER_PADDING - SPIN_AREA).max(0.0),
        rect.size.y,
    )
}

/// 输出输入框外观、微调按钮与语义节点。
///
/// `glyphs` 必须已定位在 [`number_text_rect`] 内；输出器仅决定颜色。
#[must_use]
pub fn emit_number_input(
    node: u64,
    desc: &NumberInputDesc,
    state: &NumberInputState,
    control: ControlState,
    glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let rect = desc.rect;
    let mut primitives = Vec::with_capacity(12 + glyphs.len());
    let mut payloads = Vec::with_capacity(glyphs.len());

    // 填充槽位对齐 WinUI TextBox：静息 `ControlFillColorDefault`、
    // 悬停 `ControlFillColorSecondary`、禁用 `ControlFillColorDisabled`。
    let fill = if control.disabled {
        Token::CONTROL_DISABLED_BG
    } else if control.phase == crate::PointerPhase::Hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    // 填充与 1px 描边（`TextControlBorderThemeThickness = 1`）合并为单个背景图元，
    // 复用 `uber.frag` 互斥分环公式消除半透明描边叠亮。
    let border = if control.disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };
    primitives.push(outlined(
        rect,
        NUMBER_RADIUS,
        fill,
        border,
        1.0,
        0.0,
        desc.z,
    ));

    // 聚焦/编辑态底部 2px 强调条（`TextControlBorderThemeThicknessFocused = 1,1,1,2`）。
    primitives.push(focus_underline(
        rect,
        NUMBER_RADIUS,
        desc.z,
        if (control.focused || state.is_editing()) && !control.disabled {
            1.0
        } else {
            0.0
        },
    ));

    let ink = if control.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    emit_glyphs(glyphs, ink, desc.z, &mut primitives, &mut payloads);

    // 微调列：两枚并排的 32px 按钮（WinUI `SpinButtonsColumn.Width = 72`）。
    // 无论是否悬停都绘制按钮，仅填充令牌变化，从而保持图元数量恒定。
    let up = spin_up_rect(rect);
    let down = spin_down_rect(rect);
    let spin_fill = |hot: bool| {
        if control.disabled {
            Token::CONTROL_DISABLED_BG
        } else if hot {
            Token::CONTROL_HOVER
        } else {
            Token::CONTROL_FILL
        }
    };
    let hot_up = control.phase == crate::PointerPhase::Hovered && control.selected;
    let hot_down = control.phase == crate::PointerPhase::Hovered && !control.selected;
    // 按钮描边 `ControlStrokeColorDefault`（`NumberBoxSpinButtonBorderThickness = 0,1,1,1`）。
    let spin_border = if control.disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };
    primitives.push(outlined(
        up,
        NUMBER_RADIUS,
        spin_fill(hot_up),
        spin_border,
        1.0,
        0.0,
        desc.z,
    ));
    primitives.push(outlined(
        down,
        NUMBER_RADIUS,
        spin_fill(hot_down),
        spin_border,
        1.0,
        0.0,
        desc.z,
    ));
    let mark = if control.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };
    let ucx = up.center().x;
    let ucy = up.center().y;
    curve_stroke(
        [ucx - 3.0, ucy + 1.5],
        [ucx, ucy - 1.5],
        1.5,
        mark,
        desc.z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [ucx, ucy - 1.5],
        [ucx + 3.0, ucy + 1.5],
        1.5,
        mark,
        desc.z,
        &mut primitives,
        &mut payloads,
    );
    let dcx = down.center().x;
    let dcy = down.center().y;
    curve_stroke(
        [dcx - 3.0, dcy - 1.5],
        [dcx, dcy + 1.5],
        1.5,
        mark,
        desc.z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [dcx, dcy + 1.5],
        [dcx + 3.0, dcy - 1.5],
        1.5,
        mark,
        desc.z,
        &mut primitives,
        &mut payloads,
    );


    let hit = (!control.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), rect)
            .with_shape(Shape::Rounded {
                radii: [NUMBER_RADIUS; 4],
                corner_n: 2.0,
            })
            .with_cursor(if state.is_editing() {
                CursorKind::Text
            } else {
                CursorKind::ResizeEastWest
            })
    });
    let a11y_label = if desc.label.is_empty() {
        "Number".to_owned()
    } else {
        desc.label.clone()
    };
    let mut a11y = A11yNode::new(Role::SpinButton, a11y_label, rect)
        .clickable()
        .disabled(control.disabled)
        .with_value(state.format_value(desc))
        .with_numeric_value(state.value())
        .with_numeric_range(
            desc.min,
            desc.max,
            (desc.step > 0.0).then_some(desc.step),
        );
    a11y.actions.insert(A11yAction::Increment);
    a11y.actions.insert(A11yAction::Decrement);
    a11y.actions.insert(A11yAction::SetValue);

    // 仅在显式进入文本编辑态时声明 Active，滑动步进态保持 None 以隔离输入法与全局快捷键。
    let text_input_mode = if !control.disabled && state.is_editing() {
        unbound_input::TextInputMode::active_with_cursor_area(
            true,
            [rect.origin.x, rect.origin.y, rect.size.x, rect.size.y],
        )
    } else {
        unbound_input::TextInputMode::None
    };

    WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !control.disabled,
        focus_emits: (!control.disabled)
            .then(|| {
                FocusEmit::Node(
                    FocusNode::new(FocusId::new(node))
                        .with_enabled(true)
                        .with_text_input(text_input_mode)
                        .with_activation(ActivationPolicy::Custom)
                        .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
                )
            })
            .into_iter()
            .collect(),
        text_input_mode,
        ..Default::default()
    }
}

impl NumberInputDesc {
    /// 创建无 Rect 的数字输入框描述符。
    #[must_use]
    pub fn number(min: f64, max: f64) -> Self {
        Self::new(Rect::ZERO, min, max)
    }

    /// 设置微调步长。
    #[must_use]
    pub fn with_step(mut self, step: f64) -> Self {
        self.step = step;
        self
    }

    /// 设置小数精度。
    #[must_use]
    pub fn with_precision(mut self, precision: u8) -> Self {
        self.precision = precision;
        self
    }

    /// 设置单位后缀。
    #[must_use]
    pub fn with_unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = unit.into();
        self
    }
}

impl UiWidget for NumberInputDesc {
    type State = crate::number_input::NumberInputState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::TextInput { ime_allowed: false };

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn initial_state(&self) -> Self::State {
        crate::number_input::NumberInputState::new(self.min.max(0.0).min(self.max))
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let width = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            crate::number_input::NUMBER_INPUT_DEFAULT_WIDTH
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
        if self.disabled {
            return WidgetReduceOutcome::ignored();
        }
        let mut desc = self.clone();
        desc.rect = rect;
        match event {
            WidgetInputEvent::PointerDown { pos, .. } => {
                if crate::number_input::spin_up_rect(rect).contains_point(*pos) {
                    return if state.step_by(1, &desc) {
                        WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                            state.value() as f32
                        ))
                    } else {
                        WidgetReduceOutcome::consumed()
                    };
                }
                if crate::number_input::spin_down_rect(rect).contains_point(*pos) {
                    return if state.step_by(-1, &desc) {
                        WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                            state.value() as f32
                        ))
                    } else {
                        WidgetReduceOutcome::consumed()
                    };
                }
                state.begin_drag(pos.x);
                WidgetReduceOutcome::consumed()
            }
            WidgetInputEvent::PointerDrag { pos } => {
                if state.drag_to(pos.x, false, false, &desc) {
                    WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                        state.value() as f32
                    ))
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            WidgetInputEvent::PointerUp { .. } | WidgetInputEvent::PointerCancel => {
                if state.is_dragging() {
                    state.end_drag();
                    WidgetReduceOutcome::consumed()
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            WidgetInputEvent::TextInput(text)
            | WidgetInputEvent::ImeCommit(text)
            | WidgetInputEvent::Paste(text)
                if state.is_editing() =>
            {
                let _ = state.edit_event(
                    &desc,
                    &crate::text_input::TextInputEvent::Insert(text.clone()),
                );
                WidgetReduceOutcome::consumed()
            }
            WidgetInputEvent::Command { id, .. } if !state.is_editing() => {
                use unbound_input::commands::builtin_commands as bc;
                match id.as_str() {
                    bc::NAV_UP => {
                        let _ = state.step_by(1, &desc);
                        WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                            state.value() as f32
                        ))
                    }
                    bc::NAV_DOWN => {
                        let _ = state.step_by(-1, &desc);
                        WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                            state.value() as f32
                        ))
                    }
                    bc::NAV_PAGE_UP => {
                        let _ = state.step_by(10, &desc);
                        WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                            state.value() as f32
                        ))
                    }
                    bc::NAV_PAGE_DOWN => {
                        let _ = state.step_by(-10, &desc);
                        WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                            state.value() as f32
                        ))
                    }
                    bc::NAV_HOME => {
                        let _ = state.set_value(desc.min, &desc);
                        WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                            state.value() as f32
                        ))
                    }
                    bc::NAV_END => {
                        let _ = state.set_value(desc.max, &desc);
                        WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                            state.value() as f32
                        ))
                    }
                    bc::NAV_CONFIRM => {
                        state.begin_edit(&desc);
                        WidgetReduceOutcome::consumed()
                    }
                    _ => WidgetReduceOutcome::ignored(),
                }
            }
            // shortcut-gate: allow: L0 数字输入框文本编辑态按键
            WidgetInputEvent::KeyDown(chord) if state.is_editing() => {
                if chord.ctrl || chord.alt || chord.meta {
                    return WidgetReduceOutcome::ignored();
                }
                // shortcut-gate: allow: L0 数值文本编辑态本地字符光标与提交逃生
                match chord.key {
                    KeyName::Named("Enter") => {
                        if let Some(committed) = state.commit_edit(&desc) {
                            WidgetReduceOutcome::with_intent(WidgetIntent::ValueChanged(
                                committed as f32,
                            ))
                        } else {
                            WidgetReduceOutcome::consumed()
                        }
                    }
                    KeyName::Named("Escape") => {
                        state.cancel_edit();
                        WidgetReduceOutcome::consumed()
                    }
                    KeyName::Named("Backspace") => {
                        let _ =
                            state.edit_event(&desc, &crate::text_input::TextInputEvent::Backspace);
                        WidgetReduceOutcome::consumed()
                    }
                    KeyName::Named("Delete") => {
                        let _ = state.edit_event(&desc, &crate::text_input::TextInputEvent::Delete);
                        WidgetReduceOutcome::consumed()
                    }
                    KeyName::Named("ArrowLeft") => {
                        let _ = state.edit_event(
                            &desc,
                            &crate::text_input::TextInputEvent::MoveLeft {
                                extend: chord.shift,
                            },
                        );
                        WidgetReduceOutcome::consumed()
                    }
                    KeyName::Named("ArrowRight") => {
                        let _ = state.edit_event(
                            &desc,
                            &crate::text_input::TextInputEvent::MoveRight {
                                extend: chord.shift,
                            },
                        );
                        WidgetReduceOutcome::consumed()
                    }
                    KeyName::Named("Home") => {
                        let _ = state.edit_event(
                            &desc,
                            &crate::text_input::TextInputEvent::Home {
                                extend: chord.shift,
                            },
                        );
                        WidgetReduceOutcome::consumed()
                    }
                    KeyName::Named("End") => {
                        let _ = state.edit_event(
                            &desc,
                            &crate::text_input::TextInputEvent::End {
                                extend: chord.shift,
                            },
                        );
                        WidgetReduceOutcome::consumed()
                    }
                    _ => WidgetReduceOutcome::ignored(),
                }
            }
            _ => WidgetReduceOutcome::ignored(),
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
        let text_r = crate::number_input::number_text_rect(rect);
        let display = state.display_text(&desc);
        let mut glyphs =
            text_ctx.shape_line(&display, text_r, 13.0, 500, AlignX::Left, AlignY::Middle);
        crate::number_input::emit_number_input(node, &desc, state, control, &mut glyphs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> NumberInputDesc {
        let mut desc = NumberInputDesc::new(Rect::new(10.0, 10.0, 180.0, 34.0), 0.0, 100.0);
        desc.step = 2.0;
        desc.precision = 1;
        desc
    }

    #[test]
    fn values_are_clamped_and_rounded() {
        let desc = desc();
        let mut state = NumberInputState::new(10.0);
        assert!(state.set_value(500.0, &desc));
        assert_eq!(state.value(), 100.0);
        assert!(state.set_value(-5.0, &desc));
        assert_eq!(state.value(), 0.0);
        state.set_value(1.234, &desc);
        assert!((state.value() - 1.2).abs() < 1e-9);
        assert!(!state.set_value(f64::NAN, &desc));
    }

    #[test]
    fn scrubbing_uses_the_step_and_modifier_scale() {
        let desc = desc();
        let mut state = NumberInputState::new(10.0);
        state.begin_drag(100.0);
        assert!(state.drag_to(110.0, false, false, &desc));
        assert!((state.value() - 30.0).abs() < 1e-9, "10 px * step 2");

        state.begin_drag(100.0);
        state.drag_to(110.0, true, false, &desc);
        assert!(
            (state.value() - 100.0).abs() < 1e-9,
            "Shift x10 clamps at max"
        );

        state.set_value(10.0, &desc);
        state.begin_drag(100.0);
        state.drag_to(110.0, false, true, &desc);
        assert!((state.value() - 12.0).abs() < 1e-9, "Alt x0.1");
    }

    #[test]
    fn a_scrub_is_derived_from_its_origin() {
        let desc = desc();
        let mut state = NumberInputState::new(50.0);
        state.begin_drag(0.0);
        state.drag_to(5.0, false, false, &desc);
        state.drag_to(10.0, false, false, &desc);
        assert!((state.value() - 70.0).abs() < 1e-9);
        state.drag_to(0.0, false, false, &desc);
        assert!((state.value() - 50.0).abs() < 1e-9);
        state.end_drag();
        assert!(!state.is_dragging());
    }

    #[test]
    fn the_editor_is_prefilled_with_the_formatted_value() {
        let desc = desc();
        let mut state = NumberInputState::new(12.5);
        state.begin_edit(&desc);
        assert!(state.is_editing());
        assert_eq!(state.edit().map(TextEditState::text), Some("12.5"));
    }

    #[test]
    fn committing_evaluates_arithmetic() {
        let desc = desc();
        let mut state = NumberInputState::new(0.0);
        state.begin_edit(&desc);
        state.edit_event(&desc, &TextInputEvent::SelectAll);
        state.edit_event(&desc, &TextInputEvent::Insert("20 + 30 * 2".into()));
        assert_eq!(state.commit_edit(&desc), Some(80.0));
        assert!(!state.is_editing());
    }

    #[test]
    fn a_bad_expression_keeps_the_editor_and_the_value() {
        let desc = desc();
        let mut state = NumberInputState::new(7.0);
        state.begin_edit(&desc);
        state.edit_event(&desc, &TextInputEvent::SelectAll);
        state.edit_event(&desc, &TextInputEvent::Insert("1 + ".into()));
        assert_eq!(state.commit_edit(&desc), None);
        assert!(state.is_editing());
        assert_eq!(state.value(), 7.0);
    }

    #[test]
    fn expressions_respect_precedence_parens_and_unary_minus() {
        assert_eq!(evaluate_expression("120 + 45 * 2"), Some(210.0));
        assert_eq!(evaluate_expression("(1 + 2) * 3"), Some(9.0));
        assert_eq!(evaluate_expression("-(2 - 5)"), Some(3.0));
        assert_eq!(evaluate_expression("8 / 2 / 2"), Some(2.0));
        assert_eq!(evaluate_expression("1 / 0"), None);
        assert_eq!(evaluate_expression("1 +"), None);
        assert_eq!(evaluate_expression("abc"), None);
    }

    #[test]
    fn formatting_drops_trailing_zeros_but_keeps_precision() {
        assert_eq!(format_number(12.0, 0), "12");
        assert_eq!(format_number(12.50, 2), "12.5");
        assert_eq!(format_number(-0.0, 0), "0");
        assert_eq!(format_number(1.234, 2), "1.23");
    }

    #[test]
    fn the_spinner_buttons_tile_the_right_edge() {
        let rect = Rect::new(0.0, 0.0, 100.0, 40.0);
        let up = spin_up_rect(rect);
        let down = spin_down_rect(rect);
        assert_eq!(up.size.x, SPIN_WIDTH);
        // WinUI 的加/减按钮并排，等高且紧邻。
        assert!((up.origin.y - down.origin.y).abs() < 1e-6);
        assert!((up.max().x - down.origin.x).abs() < 1e-6);
        assert!((up.size.y - (rect.size.y - SPIN_MARGIN * 2.0)).abs() < 1e-6);
        assert!((down.max().x - (rect.max().x - SPIN_MARGIN)).abs() < 1e-6);
        assert!(number_text_rect(rect).max().x <= up.origin.x);
    }

    #[test]
    fn the_field_reports_a_spin_button_with_increment_actions() {
        let state = NumberInputState::new(3.0);
        let mut widget = crate::WidgetHarness::new(
            NumberField {
                node: 9,
                desc: desc(),
                state,
            },
            Vec::new(),
        );
        widget.focus();
        let a11y = widget.output.a11y.as_ref().expect("reachable");
        assert_eq!(a11y.role, Role::SpinButton);
        assert!(a11y.actions.contains(A11yAction::Increment));
        assert!(a11y.actions.contains(A11yAction::Decrement));
        assert_eq!(
            widget.output.hit.as_ref().map(|hit| hit.cursor),
            Some(Some(CursorKind::ResizeEastWest))
        );
    }

    struct NumberField {
        node: u64,
        desc: NumberInputDesc,
        state: NumberInputState,
    }

    impl crate::WidgetDesc for NumberField {
        fn rect(&self) -> Rect {
            self.desc.rect
        }

        fn key(&self) -> u64 {
            self.node
        }

        fn disabled(&self) -> bool {
            self.desc.disabled
        }

        fn emit(&self, state: ControlState, glyphs: &mut [GlyphQuad]) -> WidgetOutput {
            emit_number_input(self.node, &self.desc, &self.state, state, glyphs)
        }
    }

    #[test]
    fn single_primitive_background_carries_fill_and_border_and_keeps_24_state_stable_shape() {
        let d = desc();
        let state = NumberInputState::new(42.0);
        let out = emit_number_input(9, &d, &state, ControlState::default(), &mut []);
        // 0=bg+border, 1=focus_underline, 2=up_btn, 3=down_btn, 4..8=4 条箭头线段。
        assert_eq!(out.primitives.len(), 8);
        let bg = &out.primitives[0];
        assert_eq!(bg.local_pos, [d.rect.origin.x, d.rect.origin.y]);
        assert_eq!(bg.size, [d.rect.size.x, d.rect.size.y]);
        assert_eq!(bg.radii(), [NUMBER_RADIUS; 4]);
        assert_eq!(bg.fill_token_or_uv, u32::from(Token::CONTROL_FILL.raw()));
        assert_eq!(
            bg.border_token_or_tex,
            u32::from(Token::CONTROL_STROKE.raw())
        );
        assert_eq!(bg.border_width(), 1.0);

        let mut counts = Vec::new();
        for phase in [
            crate::PointerPhase::Idle,
            crate::PointerPhase::Hovered,
            crate::PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let ctrl = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        counts.push(emit_number_input(9, &d, &state, ctrl, &mut []).primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "NumberInput 24-state primitive counts diverged: {counts:?}"
        );
    }
}
