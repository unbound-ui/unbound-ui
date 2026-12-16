//! 符号字体图标（`SymbolIcon`）。
//!
//! 对齐 WinUI 3 `SymbolIcon`：基于 Fluent 符号字体码位（如 Settings `U+E713`）
//! 居中绘制单色主题图标字形；当外部字形塑形回调返回空时，通过统一图标渲染管线发射
//! [`IconDrawCommand`] 交由宿主 [`crate::icon_renderer::IconEmitContext`] 经符号字体塑形
//! 并在无字体时确定性回退至内置 `FluentIcon`，在 24 态下保持恒定图元与图标指令数。

use std::borrow::Cow;

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_icons::{
    FluentIcon, FontIconFamily, FontIconSource, IconRenderOptions, IconSource, Symbol,
    SymbolIconSource,
};
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::icon_renderer::IconDrawCommand;
use crate::primitive::{glyphs as emit_glyphs, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 图标槽位圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const ICON_RADIUS: f32 = 4.0;
/// 默认符号图标字号（逻辑像素）。
const DEFAULT_FONT_SIZE: f32 = 20.0;

/// 符号图标描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct SymbolIconDesc {
    /// 图标外框矩形。
    pub rect: Rect,
    /// 符号字体字形字符串（如 `"\u{E713}"`）。
    pub glyph: String,
    /// 图标字号（逻辑像素）。
    pub font_size: f32,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl SymbolIconDesc {
    /// 从类型化 [`Symbol`] 枚举创建符号图标描述符。
    #[must_use]
    pub fn from_symbol(rect: Rect, symbol: Symbol) -> Self {
        Self::new(rect, symbol.glyph())
    }

    /// 从统一图标源 [`SymbolIconSource`] 创建符号图标描述符。
    #[must_use]
    pub fn from_source(rect: Rect, source: SymbolIconSource) -> Self {
        Self {
            rect,
            glyph: source.symbol.glyph().to_string(),
            font_size: source.font_size.unwrap_or(DEFAULT_FONT_SIZE).max(1.0),
            z: 100.0,
        }
    }

    /// 创建符号图标描述符。
    #[must_use]
    pub fn new(rect: Rect, glyph: impl Into<String>) -> Self {
        Self {
            rect,
            glyph: glyph.into(),
            font_size: DEFAULT_FONT_SIZE,
            z: 100.0,
        }
    }

    /// 设置图标字号（最小钳制为 `1.0`）。
    #[must_use]
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size.max(1.0);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（Settings 图标 `"\u{E713}"`，字号 `20.0`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "\u{E713}").with_font_size(DEFAULT_FONT_SIZE)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 将已知 Segoe Fluent Icons 码位反查为类型化 [`Symbol`]，确保无字体时走精确 `FluentIcon` 回退。
fn symbol_from_glyph(glyph: &str) -> Option<Symbol> {
    match glyph {
        "\u{E713}" => Some(Symbol::Settings),
        "\u{E80F}" => Some(Symbol::Home),
        "\u{E721}" => Some(Symbol::Search),
        "\u{E74E}" => Some(Symbol::Save),
        "\u{E8E5}" => Some(Symbol::OpenFile),
        "\u{E8B7}" => Some(Symbol::Folder),
        "\u{E710}" => Some(Symbol::Add),
        "\u{E74D}" => Some(Symbol::Delete),
        "\u{E70F}" => Some(Symbol::Edit),
        "\u{E8C8}" => Some(Symbol::Copy),
        "\u{E8C6}" => Some(Symbol::Cut),
        "\u{E77F}" => Some(Symbol::Paste),
        "\u{E72C}" => Some(Symbol::Refresh),
        "\u{E72B}" => Some(Symbol::Back),
        "\u{E72A}" => Some(Symbol::Forward),
        "\u{E74A}" => Some(Symbol::Up),
        "\u{E712}" => Some(Symbol::More),
        "\u{E73E}" => Some(Symbol::Checkmark),
        "\u{E711}" => Some(Symbol::Cancel),
        "\u{E71C}" => Some(Symbol::Filter),
        "\u{E8CB}" => Some(Symbol::Sort),
        "\u{E718}" => Some(Symbol::Pin),
        "\u{E77A}" => Some(Symbol::UnPin),
        "\u{E768}" => Some(Symbol::Play),
        "\u{E769}" => Some(Symbol::Pause),
        "\u{E71A}" => Some(Symbol::Stop),
        "\u{E8DD}" => Some(Symbol::Bold),
        "\u{E8DB}" => Some(Symbol::Italic),
        "\u{E8DC}" => Some(Symbol::Underline),
        "\u{E787}" => Some(Symbol::Calendar),
        "\u{E734}" => Some(Symbol::Star),
        "\u{E735}" => Some(Symbol::StarFilled),
        "\u{E71D}" => Some(Symbol::AllApps),
        _ => None,
    }
}

/// 发射符号图标图元（不含字形塑形回调，直接经统一图标渲染管线延迟解析）。
#[must_use]
pub fn emit_symbol_icon(node: u64, desc: &SymbolIconDesc, state: ControlState) -> WidgetOutput {
    emit_symbol_icon_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射符号图标图元，优先使用外部字形塑形回调；若返回空则发射 [`IconDrawCommand`] 交由统一管线回退。
#[must_use]
pub fn emit_symbol_icon_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &SymbolIconDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let bg = if disabled {
        Token::NONE
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::HOVER
    } else {
        Token::NONE
    };
    let fg = if disabled {
        Token::TEXT_DISABLED
    } else if state.selected {
        Token::PRIMARY
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(2);
    let mut payloads = Vec::new();
    let mut icons = Vec::new();

    primitives.push(surface(desc.rect, ICON_RADIUS, bg, base_z));

    let font_size = desc.font_size.max(1.0);
    let origin = Vec2::new(
        desc.rect.origin.x + (desc.rect.width() - font_size).max(0.0) * 0.5,
        desc.rect.origin.y + ((desc.rect.height() - font_size).max(0.0) * 0.5 - 4.0).max(0.0),
    );
    let quads = shape(&desc.glyph, origin, font_size);
    if quads.is_empty() {
        let icon_source = if let Some(sym) = symbol_from_glyph(&desc.glyph) {
            IconSource::Symbol(SymbolIconSource::new(sym).with_font_size(font_size))
        } else {
            IconSource::Font(FontIconSource {
                glyph: Cow::Owned(desc.glyph.clone()),
                family: FontIconFamily::SystemSymbol,
                font_size: Some(font_size),
                overlay_layers: Vec::new(),
                fallback: Some(FluentIcon::Settings),
            })
        };
        let opts = IconRenderOptions::new(fg)
            .with_disabled(disabled)
            .with_z(base_z.saturating_add(1));
        icons.push(IconDrawCommand::centered(
            icon_source,
            desc.rect,
            font_size,
            opts,
        ));
    } else {
        emit_glyphs(
            &quads,
            fg,
            base_z.saturating_add(1),
            &mut primitives,
            &mut payloads,
        );
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, ICON_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        icons,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [ICON_RADIUS; 4],
                    corner_n: 2.0,
                },
            )
        }),
        a11y: Some(A11yNode::new(Role::Image, "SymbolIcon", desc.rect).disabled(disabled)),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_icons::{IconAtlas, IconSource, Symbol, SymbolIconSource};
    use unbound_math::Rect;
    use unbound_theme::Token;

    use crate::icon_renderer::IconEmitContext;
    use crate::symbol_icon::{SymbolIconDesc, emit_symbol_icon};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_emits_symbol_command_and_falls_back_to_fluent_gpu_primitive() {
        let desc = SymbolIconDesc::default_parity(Rect::new(0.0, 0.0, 32.0, 32.0));
        assert_eq!(desc.glyph, "\u{E713}");
        assert_eq!(desc.font_size, 20.0);

        let mut output = emit_symbol_icon(1, &desc, ControlState::default());
        assert_eq!(output.primitives.len(), 1);
        assert_eq!(output.icons.len(), 1);
        let cmd = &output.icons[0];
        assert_eq!(
            cmd.source,
            IconSource::Symbol(SymbolIconSource::new(Symbol::Settings).with_font_size(20.0))
        );
        assert_eq!(cmd.options.size, Some(20.0));
        assert!(!cmd.options.disabled);
        assert_eq!(cmd.options.color, Token::TEXT_PRIMARY);

        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let mut ctx = IconEmitContext::new(&mut atlas, 1.5);
        ctx.resolve_widget_output(&mut output, &mut vec![unbound_gpu::data::GpuTransform::IDENTITY]);
        assert!(output.icons.is_empty());
        assert_eq!(output.primitives.len(), 2);
        assert_eq!(output.payloads.len(), 1);
    }

    #[test]
    fn primitive_and_icon_counts_are_constant_across_24_states() {
        let desc = SymbolIconDesc::default_parity(Rect::new(0.0, 0.0, 32.0, 32.0));
        let mut raw_counts = Vec::with_capacity(24);
        let mut resolved_counts = Vec::with_capacity(24);
        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);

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
                        let mut out = emit_symbol_icon(1, &desc, state);
                        assert_eq!(out.icons.len(), 1);
                        assert_eq!(out.icons[0].options.disabled, disabled);
                        if disabled {
                            assert_eq!(out.icons[0].options.color, Token::TEXT_DISABLED);
                        }
                        raw_counts.push(out.primitives.len());

                        let mut ctx = IconEmitContext::new(&mut atlas, 1.0);
                        ctx.resolve_widget_output(&mut out, &mut vec![unbound_gpu::data::GpuTransform::IDENTITY]);
                        resolved_counts.push(out.primitives.len());
                    }
                }
            }
        }
        assert_eq!(raw_counts.len(), 24);
        assert!(raw_counts.windows(2).all(|w| w[0] == w[1]), "{raw_counts:?}");
        assert!(
            resolved_counts.windows(2).all(|w| w[0] == w[1]),
            "{resolved_counts:?}"
        );
    }
}
