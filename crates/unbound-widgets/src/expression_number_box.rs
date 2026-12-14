//! 支持内联四则表达式求值的增强数值输入框（`ExpressionNumberBox`）。
//!
//! 对齐 WinUIEx `ExpressionNumberBox`：内置纯函数四则表达式求值器
//! [`eval_simple_expression`]，搭配上下步进按钮，在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 输入框与步进按钮圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const INPUT_RADIUS: f32 = 4.0;
/// 底部强调线圆角半径。
const BAR_RADIUS: f32 = 0.0;
/// 单个步进按钮宽度（逻辑像素）。
const STEPPER_WIDTH: f32 = 28.0;
/// 输入框文本字号（逻辑像素）。
const INPUT_FONT_SIZE: f32 = 14.0;
/// 步进箭头描边线宽（逻辑像素）。
const CHEVRON_STROKE: f32 = 1.25;

/// 递归下降四则表达式解析器。
struct ExprParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> ExprParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.bytes.get(self.pos).copied()
    }

    fn parse_add_sub(&mut self) -> Option<f64> {
        let mut lhs = self.parse_mul_div()?;
        while let Some(op) = self.peek() {
            if op != b'+' && op != b'-' {
                break;
            }
            self.pos += 1;
            let rhs = self.parse_mul_div()?;
            lhs = if op == b'+' { lhs + rhs } else { lhs - rhs };
        }
        Some(lhs)
    }

    fn parse_mul_div(&mut self) -> Option<f64> {
        let mut lhs = self.parse_unary()?;
        while let Some(op) = self.peek() {
            if op != b'*' && op != b'/' {
                break;
            }
            self.pos += 1;
            let rhs = self.parse_unary()?;
            if op == b'/' {
                if rhs == 0.0 {
                    return None;
                }
                lhs /= rhs;
            } else {
                lhs *= rhs;
            }
        }
        Some(lhs)
    }

    fn parse_unary(&mut self) -> Option<f64> {
        match self.peek()? {
            b'+' => {
                self.pos += 1;
                self.parse_unary()
            }
            b'-' => {
                self.pos += 1;
                self.parse_unary().map(|v| -v)
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Option<f64> {
        if self.peek()? == b'(' {
            self.pos += 1;
            let value = self.parse_add_sub()?;
            if self.peek()? != b')' {
                return None;
            }
            self.pos += 1;
            return Some(value);
        }
        self.parse_number()
    }

    fn parse_number(&mut self) -> Option<f64> {
        self.skip_ws();
        let start = self.pos;
        let mut saw_dot = false;
        let mut saw_digit = false;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b.is_ascii_digit() {
                saw_digit = true;
                self.pos += 1;
            } else if b == b'.' && !saw_dot {
                saw_dot = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        if !saw_digit {
            return None;
        }
        let slice = std::str::from_utf8(&self.bytes[start..self.pos]).ok()?;
        slice.parse::<f64>().ok()
    }
}

/// 纯函数求值简单四则算术表达式（支持 `+`、`-`、`*`、`/`、括号与一元符号）。
///
/// 语法非法、除零或结果非有限值时返回 `None`。
#[must_use]
pub fn eval_simple_expression(expr: &str) -> Option<f64> {
    let mut parser = ExprParser::new(expr);
    let result = parser.parse_add_sub()?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() || !result.is_finite() {
        return None;
    }
    Some(result)
}

/// 表达式数值输入框描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ExpressionNumberBoxDesc {
    /// 输入框外框矩形。
    pub rect: Rect,
    /// 当前输入的算术表达式文本。
    pub expression: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl ExpressionNumberBoxDesc {
    /// 创建表达式数值输入框描述符。
    #[must_use]
    pub fn new(rect: Rect, expression: impl Into<String>) -> Self {
        Self {
            rect,
            expression: expression.into(),
            z: 100.0,
        }
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 计算当前表达式的求值结果。
    #[must_use]
    pub fn evaluated(&self) -> Option<f64> {
        eval_simple_expression(&self.expression)
    }

    /// 构造标准对等展示示例（适配 `200x36`，表达式 `"120 + 48"`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "120 + 48")
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射表达式数值输入框图元（不含文本字形塑形）。
#[must_use]
pub fn emit_expression_number_box(
    node: u64,
    desc: &ExpressionNumberBoxDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_expression_number_box_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射表达式数值输入框图元，并通过外部字形塑形回调绘制表达式文本。
#[must_use]
pub fn emit_expression_number_box_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ExpressionNumberBoxDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let input_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::INPUT_BG
    };
    let input_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected || state.focused {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CONTROL_STROKE
    };
    let bottom_bar = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.focused || state.selected {
        Token::PRIMARY
    } else {
        Token::CONTROL_STROKE_STRONG
    };
    let step_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let step_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };
    let ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let step_w = STEPPER_WIDTH.min((desc.rect.width() * 0.22).max(0.0));
    let btn_h = (desc.rect.height() - 6.0).max(0.0);
    let btn_y = desc.rect.origin.y + 3.0;
    let down_x = desc.rect.origin.x + (desc.rect.width() - step_w - 3.0).max(0.0);
    let up_x = (down_x - step_w - 2.0).max(desc.rect.origin.x);
    let up_rect = Rect::new(up_x, btn_y, step_w, btn_h);
    let down_rect = Rect::new(down_x, btn_y, step_w, btn_h);
    let bar_h = if state.focused && !disabled { 2.0 } else { 1.0 };
    let bar_rect = Rect::new(
        desc.rect.origin.x + 2.0,
        desc.rect.origin.y + (desc.rect.height() - bar_h).max(0.0),
        (desc.rect.width() - 4.0).max(0.0),
        bar_h,
    );

    let mut primitives = Vec::with_capacity(9);
    let mut payloads = Vec::with_capacity(4);

    primitives.push(outlined(
        desc.rect,
        INPUT_RADIUS,
        input_bg,
        input_border,
        1.0,
        0.0,
        base_z,
    ));
    primitives.push(surface(
        bar_rect,
        BAR_RADIUS,
        bottom_bar,
        base_z.saturating_add(1),
    ));

    let btn_z = base_z.saturating_add(1);
    primitives.push(outlined(
        up_rect,
        INPUT_RADIUS,
        step_bg,
        step_border,
        1.0,
        0.0,
        btn_z,
    ));
    primitives.push(outlined(
        down_rect,
        INPUT_RADIUS,
        step_bg,
        step_border,
        1.0,
        0.0,
        btn_z,
    ));

    let icon_z = base_z.saturating_add(2);
    let ucx = up_rect.origin.x + up_rect.width() * 0.5;
    let ucy = up_rect.origin.y + up_rect.height() * 0.5;
    curve_stroke(
        [ucx - 3.0, ucy + 1.5],
        [ucx, ucy - 2.0],
        CHEVRON_STROKE,
        ink,
        icon_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [ucx, ucy - 2.0],
        [ucx + 3.0, ucy + 1.5],
        CHEVRON_STROKE,
        ink,
        icon_z,
        &mut primitives,
        &mut payloads,
    );

    let dcx = down_rect.origin.x + down_rect.width() * 0.5;
    let dcy = down_rect.origin.y + down_rect.height() * 0.5;
    curve_stroke(
        [dcx - 3.0, dcy - 1.5],
        [dcx, dcy + 2.0],
        CHEVRON_STROKE,
        ink,
        icon_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [dcx, dcy + 2.0],
        [dcx + 3.0, dcy - 1.5],
        CHEVRON_STROKE,
        ink,
        icon_z,
        &mut primitives,
        &mut payloads,
    );

    let text_origin = Vec2::new(
        desc.rect.origin.x + 10.0,
        desc.rect.origin.y + (desc.rect.height() - INPUT_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(&desc.expression, text_origin, INPUT_FONT_SIZE);
    emit_glyphs(
        &quads,
        ink,
        base_z.saturating_add(3),
        &mut primitives,
        &mut payloads,
    );


    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [INPUT_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Text)
        }),
        a11y: Some({
            let mut node = A11yNode::new(Role::SpinButton, "Expression", desc.rect)
                .clickable()
                .disabled(disabled)
                .with_value(desc.expression.clone());
            node.actions.insert(A11yAction::Increment);
            node.actions.insert(A11yAction::Decrement);
            node.actions.insert(A11yAction::SetValue);
            if let Some(val) = eval_simple_expression(&desc.expression) {
                node = node.with_numeric_value(val);
            }
            node
        }),
        focusable: !disabled,
        text_input_mode: if !disabled {
            unbound_input::TextInputMode::active_with_cursor_area(
                true,
                [
                    desc.rect.origin.x,
                    desc.rect.origin.y,
                    desc.rect.size.x,
                    desc.rect.size.y,
                ],
            )
        } else {
            unbound_input::TextInputMode::None
        },
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::expression_number_box::{
        ExpressionNumberBoxDesc, emit_expression_number_box, eval_simple_expression,
    };
    use crate::{ControlState, PointerPhase};

    #[test]
    fn eval_simple_expression_handles_arithmetic_and_errors() {
        assert_eq!(eval_simple_expression("120 + 48"), Some(168.0));
        assert_eq!(eval_simple_expression("10 + 2 * 5"), Some(20.0));
        assert_eq!(eval_simple_expression("(10 + 2) * 5"), Some(60.0));
        assert_eq!(eval_simple_expression("10 / 0"), None);
        assert_eq!(eval_simple_expression("12 +"), None);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = ExpressionNumberBoxDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 36.0));
        assert_eq!(desc.evaluated(), Some(168.0));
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
                        counts.push(emit_expression_number_box(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
