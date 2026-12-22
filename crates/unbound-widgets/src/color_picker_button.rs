//! 颜色选择下拉按钮（`ColorPickerButton`）。
//!
//! 对齐 Windows Community Toolkit 8.2 `ColorPickerButton`：
//! 以标准按钮外框承载左侧颜色色块与右侧下拉指示箭头，并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{PrimFlags, pack_rgba8};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 按钮与色块圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const BUTTON_RADIUS: f32 = 4.0;
/// 按钮内边距（逻辑像素）。
const BUTTON_PADDING: f32 = 6.0;
/// 左侧色块宽度（逻辑像素）。
const SWATCH_WIDTH: f32 = 34.0;
/// 下拉箭头区域宽度（逻辑像素）。
const CHEVRON_AREA_WIDTH: f32 = 20.0;
/// 辅助文本字号（逻辑像素）。
const LABEL_FONT_SIZE: f32 = 12.0;

/// 颜色选择下拉按钮的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ColorPickerButtonDesc {
    /// 按钮外框矩形。
    pub rect: Rect,
    /// 当前选中颜色的十六进制表示（如 `"#0078D4"`）。
    pub selected_color_hex: String,
    /// 可选无障碍与附加标签。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl ColorPickerButtonDesc {
    /// 创建指定外框与初始颜色值的颜色选择按钮描述符。
    #[must_use]
    pub fn new(rect: Rect, selected_color_hex: impl Into<String>) -> Self {
        Self {
            rect,
            selected_color_hex: selected_color_hex.into(),
            label: String::new(),
            z: 710.0,
        }
    }

    /// 设置附加展示文本。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 与 WinUI 3 WCT `ColorPickerButton` 对齐的默认样例描述符（默认 `"#0078D4"`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "#0078D4")
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 精确解析十六进制颜色字符串为 sRGB RGBA8（支持 `#RGB`、`RGB`、`#RRGGBB`、`RRGGBB`、`#RRGGBBAA`、`RRGGBBAA`）。
fn parse_hex_rgba8(text: &str) -> Option<[u8; 4]> {
    let digits = text.trim().trim_start_matches('#');
    let nibble = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    };
    let bytes = digits.as_bytes();
    let pair = |i: usize| -> Option<u8> {
        let hi = nibble(*bytes.get(i)?)?;
        let lo = nibble(*bytes.get(i + 1)?)?;
        Some((hi << 4) | lo)
    };
    match bytes.len() {
        3 => {
            let r = nibble(bytes[0])?;
            let g = nibble(bytes[1])?;
            let b = nibble(bytes[2])?;
            Some([r * 17, g * 17, b * 17, 255])
        }
        6 => Some([pair(0)?, pair(2)?, pair(4)?, 255]),
        8 => Some([pair(0)?, pair(2)?, pair(4)?, pair(6)?]),
        _ => None,
    }
}

/// 发射颜色选择按钮图元（不含文本字形塑形）。
#[must_use]
pub fn emit_color_picker_button(
    node: u64,
    desc: &ColorPickerButtonDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_color_picker_button_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射颜色选择按钮图元，并通过外部字形塑形回调绘制可选附加文本。
#[must_use]
pub fn emit_color_picker_button_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ColorPickerButtonDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CONTROL_STROKE
    };
    let swatch_fill = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else {
        Token::PRIMARY
    };
    let swatch_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE_SUBTLE
    };
    let chevron_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(5);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        BUTTON_RADIUS,
        bg,
        border,
        1.0,
        0.0,
        base_z,
    ));

    let inner_h = (desc.rect.height() - BUTTON_PADDING * 2.0).max(0.0);
    let max_swatch_w = (desc.rect.width() - BUTTON_PADDING * 2.0 - CHEVRON_AREA_WIDTH).max(0.0);
    let swatch_w = SWATCH_WIDTH.min(max_swatch_w);
    let swatch_rect = Rect::new(
        desc.rect.origin.x + BUTTON_PADDING,
        desc.rect.origin.y + BUTTON_PADDING,
        swatch_w,
        inner_h,
    );
    let layer_z = base_z.saturating_add(1);
    let glyph_z = base_z.saturating_add(2);

    let mut swatch_prim = outlined(
        swatch_rect,
        BUTTON_RADIUS,
        swatch_fill,
        swatch_border,
        1.0,
        0.0,
        layer_z,
    );
    // 非禁用态优先按 selected_color_hex 填充真实颜色；解析失败回退 Token::PRIMARY。
    if !disabled {
        if let Some(rgba) = parse_hex_rgba8(&desc.selected_color_hex) {
            swatch_prim.fill_token_or_uv = pack_rgba8(rgba);
            swatch_prim.prim_type_and_flags |= u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;
        }
    }
    primitives.push(swatch_prim);

    if !desc.label.is_empty() {
        let label_origin = Vec2::new(
            swatch_rect.origin.x + swatch_w + 6.0,
            desc.rect.origin.y + (desc.rect.height() - LABEL_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(&desc.label, label_origin, LABEL_FONT_SIZE);
        emit_glyphs(&quads, text_color, glyph_z, &mut primitives, &mut payloads);
    }

    // 右侧向下展开箭头（两条退化二次贝塞尔直线段）。
    let chevron_cx = (desc.rect.origin.x + desc.rect.width() - CHEVRON_AREA_WIDTH * 0.5 - 2.0)
        .max(swatch_rect.origin.x + swatch_w);
    let chevron_cy = desc.rect.origin.y + desc.rect.height() * 0.5;
    curve_stroke(
        [chevron_cx - 3.5, chevron_cy - 1.5],
        [chevron_cx, chevron_cy + 2.0],
        1.25,
        chevron_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [chevron_cx, chevron_cy + 2.0],
        [chevron_cx + 3.5, chevron_cy - 1.5],
        1.25,
        chevron_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, BUTTON_RADIUS));

    let a11y_name = if desc.label.is_empty() {
        desc.selected_color_hex.clone()
    } else {
        desc.label.clone()
    };

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [BUTTON_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(
            A11yNode::new(Role::Button, a11y_name, desc.rect)
                .clickable()
                .disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_gpu::data::{PrimFlags, pack_rgba8};
    use unbound_math::Rect;
    use unbound_theme::Token;

    use crate::color_picker_button::{emit_color_picker_button, ColorPickerButtonDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_winui_accent_hex() {
        let desc = ColorPickerButtonDesc::default_parity(Rect::new(0.0, 0.0, 72.0, 32.0));
        assert_eq!(desc.selected_color_hex, "#0078D4");
        let output = emit_color_picker_button(1, &desc, ControlState::default());
        assert_eq!(output.primitives.len(), 4);
        assert_eq!(output.payloads.len(), 2);
        let swatch = &output.primitives[1];
        let direct_flag = u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;
        assert_ne!(swatch.prim_type_and_flags & direct_flag, 0);
        assert_eq!(swatch.fill_token_or_uv, pack_rgba8([0x00, 0x78, 0xD4, 0xFF]));
    }

    #[test]
    fn valid_hex_formats_fill_swatch_with_direct_rgba() {
        let rect = Rect::new(0.0, 0.0, 72.0, 32.0);
        let direct_flag = u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;
        for (hex, expected) in [
            ("#ff3366", [0xFF, 0x33, 0x66, 0xFF]),
            ("1880c8", [0x18, 0x80, 0xC8, 0xFF]),
            ("#1880c880", [0x18, 0x80, 0xC8, 0x80]),
            ("#f0a", [0xFF, 0x00, 0xAA, 0xFF]),
            ("0aF", [0x00, 0xAA, 0xFF, 0xFF]),
        ] {
            let desc = ColorPickerButtonDesc::new(rect, hex);
            let output = emit_color_picker_button(1, &desc, ControlState::default());
            let swatch = &output.primitives[1];
            assert_ne!(swatch.prim_type_and_flags & direct_flag, 0, "hex={hex}");
            assert_eq!(swatch.fill_token_or_uv, pack_rgba8(expected), "hex={hex}");
        }
    }

    #[test]
    fn invalid_or_empty_hex_falls_back_to_primary_token() {
        let rect = Rect::new(0.0, 0.0, 72.0, 32.0);
        let direct_flag = u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;
        for hex in ["", "#", "#12", "#gggggg", "not-a-color", "#12345"] {
            let desc = ColorPickerButtonDesc::new(rect, hex);
            let output = emit_color_picker_button(1, &desc, ControlState::default());
            let swatch = &output.primitives[1];
            assert_eq!(swatch.prim_type_and_flags & direct_flag, 0, "hex={hex}");
            assert_eq!(
                swatch.fill_token_or_uv,
                u32::from(Token::PRIMARY.raw()),
                "hex={hex}"
            );
        }
    }

    #[test]
    fn disabled_state_keeps_disabled_thumb_token() {
        let desc = ColorPickerButtonDesc::new(Rect::new(0.0, 0.0, 72.0, 32.0), "#FF0000");
        let direct_flag = u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;
        let state = ControlState {
            disabled: true,
            ..ControlState::default()
        };
        let output = emit_color_picker_button(1, &desc, state);
        let swatch = &output.primitives[1];
        assert_eq!(swatch.prim_type_and_flags & direct_flag, 0);
        assert_eq!(
            swatch.fill_token_or_uv,
            u32::from(Token::CONTROL_DISABLED_THUMB.raw())
        );
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = ColorPickerButtonDesc::default_parity(Rect::new(0.0, 0.0, 72.0, 32.0));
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
                        counts.push(emit_color_picker_button(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
