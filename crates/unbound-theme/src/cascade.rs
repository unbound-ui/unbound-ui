use std::collections::BTreeMap;

use unbound_math::color::Color;

use crate::{CornerRole, Palette, ThemeLut, Token, sanitize_token_color, typography};

pub const MIN_FONT_SIZE_PX: f32 = 1.0;

pub const MAX_FONT_SIZE_PX: f32 = 512.0;

pub const MAX_SPACING_PX: f32 = 4096.0;

pub const MAX_RADIUS_PX: f32 = 9999.0;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StyleLayer {
    Base = 0,
    Theme = 1,
    Variant = 2,
    Override = 3,
}

impl StyleLayer {
    pub const ALL: [Self; 4] = [Self::Base, Self::Theme, Self::Variant, Self::Override];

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

#[inline]
const fn canonical_zero(v: f32) -> f32 {
    if v == 0.0 { 0.0 } else { v }
}

#[must_use]
pub fn sanitize_opacity_token(value: f32) -> Option<f32> {
    if value.is_finite() {
        Some(canonical_zero(value.clamp(0.0, 1.0)))
    } else {
        None
    }
}

#[must_use]
pub fn sanitize_spacing_token(value: f32) -> Option<f32> {
    if value.is_finite() {
        Some(canonical_zero(value.clamp(0.0, MAX_SPACING_PX)))
    } else {
        None
    }
}

#[must_use]
pub fn sanitize_radius_token(value: f32) -> Option<f32> {
    if value.is_finite() {
        Some(canonical_zero(value.clamp(0.0, MAX_RADIUS_PX)))
    } else {
        None
    }
}

#[must_use]
pub fn sanitize_font_size_token(value: f32) -> Option<f32> {
    if value.is_finite() && value > 0.0 {
        Some(value.clamp(MIN_FONT_SIZE_PX, MAX_FONT_SIZE_PX))
    } else {
        None
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StyleTokenLayer {
    pub colors: BTreeMap<Token, Color>,
    pub opacity: Option<f32>,
    pub spacing: Option<f32>,
    pub corner_radius: Option<f32>,
    pub font_size: Option<f32>,
}

impl StyleTokenLayer {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_color(mut self, token: Token, color: Color) -> Self {
        if token == Token::NONE {
            self.colors.insert(Token::NONE, Color::TRANSPARENT);
        } else {
            self.colors.insert(token, sanitize_token_color(color));
        }
        self
    }

    #[must_use]
    pub const fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = Some(opacity);
        self
    }

    #[must_use]
    pub const fn with_spacing(mut self, spacing: f32) -> Self {
        self.spacing = Some(spacing);
        self
    }

    #[must_use]
    pub const fn with_corner_radius(mut self, corner_radius: f32) -> Self {
        self.corner_radius = Some(corner_radius);
        self
    }

    #[must_use]
    pub const fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = Some(font_size);
        self
    }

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

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedStyleTokens {
    pub palette: Palette,
    pub opacity: f32,
    pub spacing: f32,
    pub corner_radius: f32,
    pub font_size: f32,
}

impl ResolvedStyleTokens {
    #[must_use]
    pub fn to_lut(&self) -> ThemeLut {
        ThemeLut::from_palette(&self.palette)
    }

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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StyleCascade {
    layers: BTreeMap<StyleLayer, StyleTokenLayer>,
}

impl StyleCascade {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_layer(&mut self, layer: StyleLayer, tokens: StyleTokenLayer) {
        self.layers.insert(layer, tokens);
    }

    #[must_use]
    pub fn with_layer(mut self, layer: StyleLayer, tokens: StyleTokenLayer) -> Self {
        self.set_layer(layer, tokens);
        self
    }

    pub fn clear_layer(&mut self, layer: StyleLayer) -> Option<StyleTokenLayer> {
        self.layers.remove(&layer)
    }

    #[must_use]
    pub fn layer(&self, layer: StyleLayer) -> Option<&StyleTokenLayer> {
        self.layers.get(&layer)
    }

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
