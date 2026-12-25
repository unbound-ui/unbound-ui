//! 确定性多层级样式级联与令牌归一化引擎。
//!
//! 本模块提供纯 CPU、无头、零哈希随机化的四层级样式覆盖与继承解析：
//! `Base -> Theme -> Variant -> Override`。
//!
//! 核心不变量：
//! - 内部存储全部使用 [`BTreeMap`]，解析结果与层/键插入顺序严格无关；
//! - 各层级独立保留原始输入，移除高层覆写后可无损回退至下层真值；
//! - 所有浮点令牌（透明度、间距、圆角、字号）与颜色通道在解析期强制清洗，
//!   对 `NaN`、`±Inf`、负值与极大值实现零 panic 防穿透保护。

use std::collections::BTreeMap;

use unbound_math::color::Color;

use crate::{CornerRole, Palette, ThemeLut, Token, sanitize_token_color, typography};

/// 字号令牌允许的最小逻辑像素值。
pub const MIN_FONT_SIZE_PX: f32 = 1.0;

/// 字号令牌允许的最大逻辑像素值。
pub const MAX_FONT_SIZE_PX: f32 = 512.0;

/// 间距令牌允许的最大逻辑像素值。
pub const MAX_SPACING_PX: f32 = 4096.0;

/// 圆角半径令牌允许的最大逻辑像素值（与 [`CornerRole::Pill`] 基准一致）。
pub const MAX_RADIUS_PX: f32 = 9999.0;

/// 四层级样式级联优先级枚举（按从低到高严格排序）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StyleLayer {
    /// 基础默认层（最低优先级）。
    Base = 0,
    /// 主题预设层（覆盖 `Base`）。
    Theme = 1,
    /// 变体修饰层（覆盖 `Theme`）。
    Variant = 2,
    /// 局部显式覆写层（最高优先级）。
    Override = 3,
}

impl StyleLayer {
    /// 按确定性合并顺序（从低到高）排列的全部四个层级。
    pub const ALL: [Self; 4] = [Self::Base, Self::Theme, Self::Variant, Self::Override];

    /// 返回层级稳定英文标识符。
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Theme => "theme",
            Self::Variant => "variant",
            Self::Override => "override",
        }
    }
}

/// 将 `-0.0` 规范化为 `+0.0`，确保跨平台逐比特一致。
#[inline]
const fn canonical_zero(v: f32) -> f32 {
    if v == 0.0 { 0.0 } else { v }
}

/// 归一化透明度令牌至 `[0.0, 1.0]`；非有限值（`NaN` / `±Inf`）返回 `None` 以触发安全回退。
#[must_use]
pub fn sanitize_opacity_token(value: f32) -> Option<f32> {
    if value.is_finite() {
        Some(canonical_zero(value.clamp(0.0, 1.0)))
    } else {
        None
    }
}

/// 归一化间距令牌至 `[0.0, MAX_SPACING_PX]`；非有限值返回 `None` 以触发安全回退。
#[must_use]
pub fn sanitize_spacing_token(value: f32) -> Option<f32> {
    if value.is_finite() {
        Some(canonical_zero(value.clamp(0.0, MAX_SPACING_PX)))
    } else {
        None
    }
}

/// 归一化圆角半径令牌至 `[0.0, MAX_RADIUS_PX]`；非有限值返回 `None` 以触发安全回退。
#[must_use]
pub fn sanitize_radius_token(value: f32) -> Option<f32> {
    if value.is_finite() {
        Some(canonical_zero(value.clamp(0.0, MAX_RADIUS_PX)))
    } else {
        None
    }
}

/// 归一化字号令牌至 `[MIN_FONT_SIZE_PX, MAX_FONT_SIZE_PX]`；非有限或非正值返回 `None` 以触发安全回退。
#[must_use]
pub fn sanitize_font_size_token(value: f32) -> Option<f32> {
    if value.is_finite() && value > 0.0 {
        Some(value.clamp(MIN_FONT_SIZE_PX, MAX_FONT_SIZE_PX))
    } else {
        None
    }
}

/// 单层稀疏样式令牌覆盖表（基于 [`BTreeMap`]，严格确定性）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StyleTokenLayer {
    /// 语义颜色令牌覆盖表（按键升序存储）。
    pub colors: BTreeMap<Token, Color>,
    /// 可选整体不透明度覆盖 `[0.0, 1.0]`。
    pub opacity: Option<f32>,
    /// 可选基础间距覆盖（逻辑像素 `[0.0, MAX_SPACING_PX]`）。
    pub spacing: Option<f32>,
    /// 可选圆角半径覆盖（逻辑像素 `[0.0, MAX_RADIUS_PX]`）。
    pub corner_radius: Option<f32>,
    /// 可选字号覆盖（逻辑像素 `[MIN_FONT_SIZE_PX, MAX_FONT_SIZE_PX]`）。
    pub font_size: Option<f32>,
}

impl StyleTokenLayer {
    /// 创建空样式层。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 写入指定语义令牌颜色（`Token::NONE` 恒为透明，其余经 [`sanitize_token_color`] 清洗）。
    #[must_use]
    pub fn with_color(mut self, token: Token, color: Color) -> Self {
        if token == Token::NONE {
            self.colors.insert(Token::NONE, Color::TRANSPARENT);
        } else {
            self.colors.insert(token, sanitize_token_color(color));
        }
        self
    }

    /// 写入透明度令牌覆写。
    #[must_use]
    pub const fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = Some(opacity);
        self
    }

    /// 写入间距令牌覆写。
    #[must_use]
    pub const fn with_spacing(mut self, spacing: f32) -> Self {
        self.spacing = Some(spacing);
        self
    }

    /// 写入圆角半径令牌覆写。
    #[must_use]
    pub const fn with_corner_radius(mut self, corner_radius: f32) -> Self {
        self.corner_radius = Some(corner_radius);
        self
    }

    /// 写入字号令牌覆写。
    #[must_use]
    pub const fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = Some(font_size);
        self
    }

    /// 将当前层覆盖在 `fallback` 层之上，返回归一化后的确定性合并结果。
    ///
    /// - 颜色表按 [`Token`] 键合并，当前层同名令牌优先；
    /// - 浮点令牌经边界清洗后合并，若当前层值为非有限或非法值则安全回退到 `fallback`。
    #[must_use]
    pub fn merge_over(&self, fallback: &Self) -> Self {
        let mut colors = BTreeMap::new();
        for (&token, &color) in &fallback.colors {
            if token == Token::NONE {
                colors.insert(Token::NONE, Color::TRANSPARENT);
            } else {
                colors.insert(token, sanitize_token_color(color));
            }
        }
        for (&token, &color) in &self.colors {
            if token == Token::NONE {
                colors.insert(Token::NONE, Color::TRANSPARENT);
            } else {
                colors.insert(token, sanitize_token_color(color));
            }
        }

        let opacity = self
            .opacity
            .and_then(sanitize_opacity_token)
            .or_else(|| fallback.opacity.and_then(sanitize_opacity_token));
        let spacing = self
            .spacing
            .and_then(sanitize_spacing_token)
            .or_else(|| fallback.spacing.and_then(sanitize_spacing_token));
        let corner_radius = self
            .corner_radius
            .and_then(sanitize_radius_token)
            .or_else(|| fallback.corner_radius.and_then(sanitize_radius_token));
        let font_size = self
            .font_size
            .and_then(sanitize_font_size_token)
            .or_else(|| fallback.font_size.and_then(sanitize_font_size_token));

        Self {
            colors,
            opacity,
            spacing,
            corner_radius,
            font_size,
        }
    }
}

/// 经四层级级联解析并归一化后的最终样式令牌快照。
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedStyleTokens {
    /// 合并全部层级颜色覆写后的确定性调色板。
    pub palette: Palette,
    /// 归一化后的不透明度 `[0.0, 1.0]`。
    pub opacity: f32,
    /// 归一化后的基础间距 `[0.0, MAX_SPACING_PX]`。
    pub spacing: f32,
    /// 归一化后的圆角半径 `[0.0, MAX_RADIUS_PX]`。
    pub corner_radius: f32,
    /// 归一化后的字号 `[MIN_FONT_SIZE_PX, MAX_FONT_SIZE_PX]`。
    pub font_size: f32,
}

impl ResolvedStyleTokens {
    /// 将解析后的调色板打包为 4 KiB RGBA16F [`ThemeLut`]。
    #[must_use]
    pub fn to_lut(&self) -> ThemeLut {
        ThemeLut::from_palette(&self.palette)
    }

    /// 输出完整确定性小端序字节指纹（4 KiB LUT 字节 + 4 个规范化标量令牌 IEEE-754 位模式），
    /// 用于无头双跑逐比特一致性断言。
    #[must_use]
    pub fn fingerprint_bytes(&self) -> Vec<u8> {
        let lut = self.to_lut();
        let mut out = Vec::with_capacity(lut.bytes().len() + 16);
        out.extend_from_slice(lut.bytes());
        out.extend_from_slice(&canonical_zero(self.opacity).to_bits().to_le_bytes());
        out.extend_from_slice(&canonical_zero(self.spacing).to_bits().to_le_bytes());
        out.extend_from_slice(&canonical_zero(self.corner_radius).to_bits().to_le_bytes());
        out.extend_from_slice(&canonical_zero(self.font_size).to_bits().to_le_bytes());
        out
    }
}

/// 多层级确定性样式级联解析器（`Base -> Theme -> Variant -> Override`）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StyleCascade {
    layers: BTreeMap<StyleLayer, StyleTokenLayer>,
}

impl StyleCascade {
    /// 创建空级联解析器。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 设置指定层级的样式令牌（覆盖同层旧值，不影响其他层级）。
    pub fn set_layer(&mut self, layer: StyleLayer, tokens: StyleTokenLayer) {
        self.layers.insert(layer, tokens);
    }

    /// 链式设置指定层级的样式令牌。
    #[must_use]
    pub fn with_layer(mut self, layer: StyleLayer, tokens: StyleTokenLayer) -> Self {
        self.set_layer(layer, tokens);
        self
    }

    /// 移除指定层级的覆写并返回被移除的层，使解析结果无损回退至下层。
    pub fn clear_layer(&mut self, layer: StyleLayer) -> Option<StyleTokenLayer> {
        self.layers.remove(&layer)
    }

    /// 读取指定层级的原始令牌配置。
    #[must_use]
    pub fn layer(&self, layer: StyleLayer) -> Option<&StyleTokenLayer> {
        self.layers.get(&layer)
    }

    /// 按固定优先级顺序 `Base -> Theme -> Variant -> Override` 合并全部已注册层级，
    /// 返回与插入顺序完全无关的归一化 [`ResolvedStyleTokens`]。
    #[must_use]
    pub fn resolve(&self, base_palette: &Palette) -> ResolvedStyleTokens {
        let mut merged = StyleTokenLayer::default();
        for layer_key in StyleLayer::ALL {
            if let Some(layer) = self.layers.get(&layer_key) {
                merged = layer.merge_over(&merged);
            }
        }

        let mut palette = base_palette.clone();
        for (&token, &color) in &merged.colors {
            palette.set_color(token, color);
        }

        ResolvedStyleTokens {
            palette,
            opacity: merged.opacity.unwrap_or(1.0),
            spacing: merged.spacing.unwrap_or(typography::geometry::CARD_GAP),
            corner_radius: merged
                .corner_radius
                .unwrap_or_else(|| CornerRole::Control.base_radius()),
            font_size: merged.font_size.unwrap_or(typography::font_size::BODY),
        }
    }
}
