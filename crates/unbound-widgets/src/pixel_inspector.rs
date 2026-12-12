//! 悬停像素探针（`PixelInspector`）：显示光标下像素坐标与采样 RGBA/HEX 色值。
//!
//! 严格遵循 `unbound-widgets` 恒定图元数量契约：在隐藏、无采样或悬停态之间切换时
//! 仅调整图元不透明度与填充色载荷，不增减基础图元槽位。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{
    BlendMode, GpuPayload, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement, pack_rgba8,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs_with_opacity, instance, outlined, surface};
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 外框圆角半径。
const PANEL_RADIUS: f32 = 6.0;
/// 色块圆角半径。
const SWATCH_RADIUS: f32 = 3.0;
/// 内边距（逻辑像素）。
const PANEL_PADDING: f32 = 6.0;
/// 色块边长（逻辑像素）。
const SWATCH_SIZE: f32 = 16.0;
/// 读数字号（逻辑像素）。
const READOUT_FONT_SIZE: f32 = 11.0;

/// 单次悬停像素采样结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PixelSample {
    /// 图像/画布整数像素 X 坐标。
    pub x: i32,
    /// 图像/画布整数像素 Y 坐标。
    pub y: i32,
    /// 采样得到的 sRGB RGBA8 色值。
    pub rgba: [u8; 4],
}

impl PixelSample {
    /// 构造像素采样结果。
    #[must_use]
    pub const fn new(x: i32, y: i32, rgba: [u8; 4]) -> Self {
        Self { x, y, rgba }
    }

    /// 格式化为 `#RRGGBB` 十六进制色值文本。
    #[must_use]
    pub fn hex_rgb(&self) -> String {
        format!(
            "#{:02X}{:02X}{:02X}",
            self.rgba[0], self.rgba[1], self.rgba[2]
        )
    }

    /// 格式化为 `#RRGGBBAA` 十六进制色值文本。
    #[must_use]
    pub fn hex_rgba(&self) -> String {
        format!(
            "#{:02X}{:02X}{:02X}{:02X}",
            self.rgba[0], self.rgba[1], self.rgba[2], self.rgba[3]
        )
    }

    /// 格式化坐标标签（如 `"120, 45"`）。
    #[must_use]
    pub fn coord_label(&self) -> String {
        format!("{}, {}", self.x, self.y)
    }
}

/// 悬停像素探针描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct PixelInspectorDesc {
    /// 探针 HUD 外框矩形。
    pub rect: Rect,
    /// 当前悬停采样的像素数据；为 `None` 时探针隐藏。
    pub sample: Option<PixelSample>,
    /// 当前视口缩放倍率（用于附带展示当前倍率提示）。
    pub zoom: f32,
    /// 是否可见。
    pub visible: bool,
    /// 无障碍标签。
    pub label: String,
    /// 绘制顺序键。
    pub z: u16,
}

impl PixelInspectorDesc {
    /// 创建悬停像素探针描述符。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            sample: None,
            zoom: 1.0,
            visible: true,
            label: "Pixel Inspector".to_owned(),
            z: 920,
        }
    }

    /// 设置当前采样像素。
    #[must_use]
    pub const fn with_sample(mut self, sample: Option<PixelSample>) -> Self {
        self.sample = sample;
        self
    }

    /// 设置当前视口缩放倍率。
    #[must_use]
    pub const fn with_zoom(mut self, zoom: f32) -> Self {
        self.zoom = zoom;
        self
    }

    /// 设置是否可见。
    #[must_use]
    pub const fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// 设置绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 计算色块预览矩形。
    #[must_use]
    pub fn swatch_rect(&self) -> Rect {
        let size = SWATCH_SIZE.min((self.rect.height() - PANEL_PADDING * 2.0).max(4.0));
        let y = self.rect.origin.y + (self.rect.height() - size) * 0.5;
        Rect::new(self.rect.origin.x + PANEL_PADDING, y, size, size)
    }

    /// 格式化坐标与色值读数文本（如 `"120, 45  #FF8040  A:255"`）。
    #[must_use]
    pub fn formatted_readout(&self) -> String {
        match self.sample {
            Some(s) => format!(
                "{}  {}  A:{}",
                s.coord_label(),
                s.hex_rgb(),
                s.rgba[3]
            ),
            None => String::new(),
        }
    }
}

/// 发射悬停像素探针图元（不含文本字形塑形）。
#[must_use]
pub fn emit_pixel_inspector(
    node: u64,
    desc: &PixelInspectorDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_pixel_inspector_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射悬停像素探针图元，并通过外部字形塑形回调绘制坐标与色值文本。
#[must_use]
pub fn emit_pixel_inspector_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    _node: u64,
    desc: &PixelInspectorDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let is_shown = desc.visible && desc.sample.is_some() && !state.disabled;
    let opacity = if is_shown { 1.0 } else { 0.0 };
    let z = desc.z;

    let mut shadow = instance(
        desc.rect,
        [PANEL_RADIUS; 4],
        Token::NONE,
        Token::NONE,
        0.0,
        10.0,
        PrimType::Shadow,
        SubElement::Shadow,
        z,
    );
    shadow.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity);

    let mut bg = surface(desc.rect, PANEL_RADIUS, Token::HUD_BG, z);
    bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity);

    let border_token = if state.disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        match state.phase {
            PointerPhase::Hovered => Token::OUTLINE_STRONG,
            PointerPhase::Pressed => Token::ACCENT,
            PointerPhase::Idle => Token::OUTLINE,
        }
    };
    let mut border = outlined(
        desc.rect,
        PANEL_RADIUS,
        Token::NONE,
        border_token,
        1.0,
        0.0,
        z,
    );
    border.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity);

    let swatch_rect = desc.swatch_rect();
    let sample_rgba = desc.sample.map_or([0, 0, 0, 0], |s| s.rgba);
    let mut swatch = instance(
        swatch_rect,
        [SWATCH_RADIUS; 4],
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Content,
        z + 1,
    );
    swatch.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        BlendMode::Normal,
        PrimFlags::with_sub(SubElement::Content, PrimFlags::DIRECT_RGBA_FILL).bits(),
    );
    swatch.fill_token_or_uv = pack_rgba8(sample_rgba);
    swatch.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, opacity);

    let mut swatch_border = outlined(
        swatch_rect,
        SWATCH_RADIUS,
        Token::NONE,
        Token::OUTLINE,
        1.0,
        0.0,
        z + 1,
    );
    swatch_border.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, opacity);

    let mut primitives = vec![shadow, bg, border, swatch, swatch_border];
    let mut payloads: Vec<GpuPayload> = Vec::new();

    if is_shown {
        let readout = desc.formatted_readout();
        let text_origin = Vec2::new(
            swatch_rect.origin.x + swatch_rect.width() + PANEL_PADDING,
            desc.rect.origin.y + (desc.rect.height() - READOUT_FONT_SIZE) * 0.5,
        );
        let quads = shape(&readout, text_origin, READOUT_FONT_SIZE);
        glyphs_with_opacity(
            &quads,
            Token::TEXT_PRIMARY,
            opacity,
            z + 1,
            &mut primitives,
            &mut payloads,
        );
    }

    let mut a11y = A11yNode::new(Role::Group, desc.label.clone(), desc.rect);
    if !desc.formatted_readout().is_empty() {
        a11y.description = desc.formatted_readout();
    }

    WidgetOutput {
        primitives,
        payloads,
        a11y: Some(a11y),
        focusable: false,
        ..WidgetOutput::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_sample_formats_coordinates_and_hex() {
        let sample = PixelSample::new(128, 256, [0x1A, 0x7F, 0xFF, 0xC8]);
        assert_eq!(sample.coord_label(), "128, 256");
        assert_eq!(sample.hex_rgb(), "#1A7FFF");
        assert_eq!(sample.hex_rgba(), "#1A7FFFC8");

        let desc = PixelInspectorDesc::new(Rect::new(10.0, 10.0, 180.0, 28.0))
            .with_sample(Some(sample))
            .with_zoom(12.0);
        assert_eq!(desc.formatted_readout(), "128, 256  #1A7FFF  A:200");
    }

    #[test]
    fn inspector_keeps_constant_primitive_count_without_shaper() {
        let sample = PixelSample::new(10, 20, [255, 0, 128, 255]);
        let visible_desc =
            PixelInspectorDesc::new(Rect::new(0.0, 0.0, 180.0, 28.0)).with_sample(Some(sample));
        let hidden_desc =
            PixelInspectorDesc::new(Rect::new(0.0, 0.0, 180.0, 28.0)).with_visible(false);

        let out_visible = emit_pixel_inspector(1, &visible_desc, ControlState::default());
        let out_hidden = emit_pixel_inspector(
            1,
            &hidden_desc,
            ControlState {
                phase: PointerPhase::Hovered,
                focused: true,
                focus_visible: true,
                disabled: false,
                selected: false,
            },
        );
        assert_eq!(out_visible.primitives.len(), 5);
        assert_eq!(out_hidden.primitives.len(), 5);
    }
}
