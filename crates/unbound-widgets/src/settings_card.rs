
use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_icons::{AnimatedIconPreset, AnimatedIconSource, FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{CursorKind, HitRegion, KeyName};
use unbound_math::color::linear_to_srgb;
use unbound_math::{Color, Rect, Vec2};
use unbound_text::{GlyphQuad, SpanColor};
use unbound_theme::Token;
use unbound_theme::typography::geometry as theme_geo;

use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome};
use crate::primitive::{glyphs as emit_glyphs, surface, surface_colored};
use unbound_anim::{EnterDelayToken, IconMotionOverride};
use crate::shell::{WidgetIcon, icon_motion_action, push_widget_icon_command};
use crate::surface_chrome::{SurfaceChrome, SurfaceOverride};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, IconDrawCommand, PointerPhase, WidgetOutput};

pub const SETTINGS_CARD_RADIUS: f32 = unbound_theme::CornerRole::Card.base_radius();
pub const SETTINGS_CARD_PADDING_X: f32 = theme_geo::SETTINGS_ROW_ICON_INSET;
pub const SETTINGS_CARD_PADDING_Y: f32 = 12.0;
pub const SETTINGS_CARD_MIN_HEIGHT: f32 = theme_geo::SETTINGS_CARD_MIN_HEIGHT;
pub const SETTINGS_CARD_TOGGLE_MIN_HEIGHT: f32 = theme_geo::SETTINGS_CARD_TOGGLE_MIN_HEIGHT;
pub const SETTINGS_CARD_COMPACT_HEIGHT: f32 = 56.0;
pub const SETTINGS_CARD_DEFAULT_WIDTH: f32 = 360.0;
pub const SETTINGS_CARD_ICON_SLOT_WIDTH: f32 = theme_geo::SETTINGS_ROW_ICON_SLOT_WIDTH;
pub const SETTINGS_CARD_ICON_SLOT_HEIGHT: f32 = theme_geo::SETTINGS_ROW_ICON_SLOT_HEIGHT;
pub const SETTINGS_CARD_ICON_SIZE: f32 = theme_geo::SETTINGS_ROW_ICON_SIZE;
pub const SETTINGS_CARD_ICON_GAP: f32 = theme_geo::SETTINGS_ROW_ICON_GAP;
pub const SETTINGS_CARD_TEXT_INSET: f32 = theme_geo::SETTINGS_ROW_TEXT_INSET;
pub const SETTINGS_CARD_ICONLESS_TEXT_INSET: f32 = theme_geo::SETTINGS_ICONLESS_TEXT_INSET;
pub const SETTINGS_CARD_STATUS_BADGE_SIZE: f32 = 12.0;
pub const SETTINGS_CARD_CHEVRON_BUTTON_SIZE: f32 = theme_geo::SETTINGS_TRAILING_CHEVRON_BUTTON_SIZE;
pub const SETTINGS_CARD_CHEVRON_SIZE: f32 = 14.0;
pub const SETTINGS_CARD_ACTION_GAP: f32 = theme_geo::SETTINGS_TRAILING_CHEVRON_GAP;
pub const SETTINGS_CARD_TRAILING_INSET: f32 = theme_geo::SETTINGS_TRAILING_INSET;
pub const SETTINGS_CARD_TRAILING_EXPANDER_INSET: f32 = theme_geo::SETTINGS_TRAILING_EXPANDER_INSET;
pub const SETTINGS_CARD_HEADER_FONT_SIZE: f32 = 14.0;
pub const SETTINGS_CARD_DESCRIPTION_FONT_SIZE: f32 = 12.0;

pub const SETTINGS_STATUS_BADGE_OK_RGB: [u8; 3] = [0x12, 0x8B, 0x44];
pub const SETTINGS_STATUS_BADGE_WARNING_RGB: [u8; 3] = [0xFD, 0xC2, 0x14];
pub const SETTINGS_STATUS_BADGE_ERROR_RGB: [u8; 3] = [0xD8, 0x24, 0x29];

#[derive(Clone, Debug, Default, PartialEq)]
pub enum SettingsIconSlot {
    Standard(WidgetIcon),
    Animated(AnimatedIconSource),
    StatusBadge {
        base: WidgetIcon,
        badge_color: Color,
        badge_icon: Option<WidgetIcon>,
        badge_ink: Color,
    },
    #[default]
    ExplicitlyIconless,
}

pub type SettingsCardIconPolicy = SettingsIconSlot;

impl SettingsIconSlot {
    #[must_use]
    pub fn standard(icon: impl Into<WidgetIcon>) -> Self {
        let widget_icon = icon.into();
        if matches!(widget_icon, WidgetIcon::None) {
            Self::ExplicitlyIconless
        } else {
            Self::Standard(widget_icon)
        }
    }

    #[must_use]
    pub const fn fluent(icon: FluentIcon) -> Self {
        Self::Standard(WidgetIcon::fluent(icon))
    }

    #[must_use]
    pub const fn animated(source: AnimatedIconSource) -> Self {
        Self::Animated(source)
    }

    #[must_use]
    pub const fn spinner() -> Self {
        Self::Animated(AnimatedIconSource {
            preset: AnimatedIconPreset::Spinner,
            progress: 0.0,
            reduced_motion: false,
        })
    }

    #[must_use]
    pub fn status_badge(base: impl Into<WidgetIcon>, badge_color: Color) -> Self {
        Self::StatusBadge {
            base: base.into(),
            badge_color,
            badge_icon: None,
            badge_ink: Color::WHITE,
        }
    }

    #[must_use]
    pub fn status_badge_with_icon(
        base: impl Into<WidgetIcon>,
        badge_color: Color,
        badge_icon: impl Into<WidgetIcon>,
        badge_ink: Color,
    ) -> Self {
        let glyph = badge_icon.into();
        Self::StatusBadge {
            base: base.into(),
            badge_color,
            badge_icon: if matches!(glyph, WidgetIcon::None) {
                None
            } else {
                Some(glyph)
            },
            badge_ink,
        }
    }

    #[must_use]
    pub fn status_ok(base: impl Into<WidgetIcon>) -> Self {
        let [r, g, b] = SETTINGS_STATUS_BADGE_OK_RGB;
        Self::status_badge_with_icon(
            base,
            Color::from_srgb8(r, g, b, 0xFF),
            WidgetIcon::fluent(FluentIcon::Check),
            Color::WHITE,
        )
    }

    #[must_use]
    pub fn status_warning(base: impl Into<WidgetIcon>) -> Self {
        let [r, g, b] = SETTINGS_STATUS_BADGE_WARNING_RGB;
        Self::status_badge_with_icon(
            base,
            Color::from_srgb8(r, g, b, 0xFF),
            WidgetIcon::fluent(FluentIcon::Warning),
            Color::from_srgb8(0x1A, 0x1A, 0x1A, 0xFF),
        )
    }

    #[must_use]
    pub fn status_error(base: impl Into<WidgetIcon>) -> Self {
        let [r, g, b] = SETTINGS_STATUS_BADGE_ERROR_RGB;
        Self::status_badge_with_icon(
            base,
            Color::from_srgb8(r, g, b, 0xFF),
            WidgetIcon::fluent(FluentIcon::Close),
            Color::WHITE,
        )
    }

    #[must_use]
    pub const fn iconless() -> Self {
        Self::ExplicitlyIconless
    }

    #[must_use]
    pub fn has_icon(&self) -> bool {
        match self {
            Self::Standard(icon) => !matches!(icon, WidgetIcon::None),
            Self::Animated(_) => true,
            Self::StatusBadge { base, .. } => !matches!(base, WidgetIcon::None),
            Self::ExplicitlyIconless => false,
        }
    }

    #[must_use]
    pub fn text_inset_x(&self) -> f32 {
        if self.has_icon() {
            SETTINGS_CARD_TEXT_INSET
        } else {
            SETTINGS_CARD_ICONLESS_TEXT_INSET
        }
    }
}

impl From<FluentIcon> for SettingsIconSlot {
    fn from(icon: FluentIcon) -> Self {
        Self::fluent(icon)
    }
}

impl From<WidgetIcon> for SettingsIconSlot {
    fn from(icon: WidgetIcon) -> Self {
        Self::standard(icon)
    }
}

#[inline]
fn linear_color_to_srgb8(color: Color) -> [u8; 4] {
    let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [
        to_u8(linear_to_srgb(color.r)),
        to_u8(linear_to_srgb(color.g)),
        to_u8(linear_to_srgb(color.b)),
        to_u8(color.a),
    ]
}

pub(crate) fn emit_settings_icon_slot(
    slot: &SettingsIconSlot,
    icon_rect: Rect,
    ink: Token,
    disabled: bool,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    icons: &mut Vec<IconDrawCommand>,
) {
    let min_side = icon_rect.width().min(icon_rect.height());
    let (optical_size, badge_size) = if min_side > 28.0 {
        ((min_side * 0.75).round(), (min_side * 0.35).clamp(14.0, 34.0))
    } else if (min_side - 24.0).abs() <= 0.5 && (icon_rect.width() - icon_rect.height()).abs() <= 0.5 {
        (24.0, SETTINGS_CARD_STATUS_BADGE_SIZE)
    } else {
        (
            min_side.clamp(12.0, SETTINGS_CARD_ICON_SIZE),
            SETTINGS_CARD_STATUS_BADGE_SIZE,
        )
    };
    match slot {
        SettingsIconSlot::Standard(icon) => {
            push_widget_icon_command(icon, icon_rect, optical_size, ink, disabled, z, icons);
        }
        SettingsIconSlot::Animated(anim) => {
            push_widget_icon_command(
                &WidgetIcon::Source(IconSource::Animated(*anim)),
                icon_rect,
                optical_size,
                ink,
                disabled,
                z,
                icons,
            );
        }
        SettingsIconSlot::StatusBadge {
            base,
            badge_color,
            badge_icon,
            badge_ink,
        } => {
            push_widget_icon_command(base, icon_rect, optical_size, ink, disabled, z, icons);
            let badge_rect = if min_side > 28.0 {
                Rect::new(
                    icon_rect.max().x - badge_size,
                    icon_rect.max().y - badge_size,
                    badge_size,
                    badge_size,
                )
            } else {
                Rect::new(
                    icon_rect.max().x - badge_size * 0.75,
                    icon_rect.max().y - badge_size * 0.75,
                    badge_size,
                    badge_size,
                )
            };
            primitives.push(surface_colored(
                badge_rect,
                badge_size * 0.5,
                SpanColor::Rgba(linear_color_to_srgb8(*badge_color)),
                z + 1,
            ));
            if let Some(WidgetIcon::Source(glyph_src)) = badge_icon {
                let glyph_size = (badge_size * 0.54).round().max(6.0);
                let opts = IconRenderOptions::new(ink)
                    .with_size(glyph_size)
                    .with_disabled(disabled)
                    .with_z(z + 2);
                icons.push(
                    IconDrawCommand::centered(glyph_src.clone(), badge_rect, glyph_size, opts)
                        .with_direct_color(*badge_ink),
                );
            }
        }
        SettingsIconSlot::ExplicitlyIconless => {}
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsIconSlotWidget {
    pub slot: SettingsIconSlot,
    pub ink: Token,
    pub z: u16,
    pub slot_size: Option<Vec2>,
}

impl SettingsIconSlotWidget {
    #[must_use]
    pub fn new(slot: SettingsIconSlot) -> Self {
        Self {
            slot,
            ink: Token::TEXT_PRIMARY,
            z: 702,
            slot_size: None,
        }
    }

    #[must_use]
    pub const fn with_ink(mut self, ink: Token) -> Self {
        self.ink = ink;
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub const fn with_slot_size(mut self, size: Vec2) -> Self {
        self.slot_size = Some(size);
        self
    }
}

impl UiWidget for SettingsIconSlotWidget {
    type State = crate::AnimatedIconState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text: &mut TextCtx<'_>) -> Vec2 {
        self.slot_size.unwrap_or_else(|| {
            Vec2::new(
                SETTINGS_CARD_ICON_SLOT_WIDTH,
                SETTINGS_CARD_ICON_SLOT_HEIGHT,
            )
        })
    }

    fn tick(
        &self,
        state: &mut Self::State,
        dt: f32,
        policy: unbound_anim::MotionPolicy,
    ) -> crate::ergonomics::WidgetTickOutcome {
        if let SettingsIconSlot::Animated(src) = self.slot
            && src.preset.is_continuous()
            && !src.reduced_motion
        {
            return state.tick(dt, policy);
        }
        crate::ergonomics::WidgetTickOutcome::IDLE
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        matches!(
            self.slot,
            SettingsIconSlot::Animated(src) if src.preset.is_continuous() && !src.reduced_motion
        )
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        _text: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut primitives = Vec::with_capacity(2);
        let mut icons = Vec::with_capacity(1);
        let ink = if control.disabled {
            Token::TEXT_DISABLED
        } else {
            self.ink
        };
        let resolved_slot = match &self.slot {
            SettingsIconSlot::Animated(src) if src.preset.is_continuous() && !src.reduced_motion => {
                let mut updated = *src;
                updated.progress = (updated.progress + state.phase()).rem_euclid(1.0);
                SettingsIconSlot::Animated(updated)
            }
            other => other.clone(),
        };
        emit_settings_icon_slot(
            &resolved_slot,
            rect,
            ink,
            control.disabled,
            self.z,
            &mut primitives,
            &mut icons,
        );
        WidgetOutput {
            primitives,
            icons,
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettingsCardState {
    pub click_count: u64,
}

impl SettingsCardState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn activate(&mut self) -> u64 {
        self.click_count = self.click_count.wrapping_add(1);
        self.click_count
    }

    pub fn handle_key(&mut self, key: KeyName, is_click_enabled: bool, disabled: bool) -> bool {
        if disabled || !is_click_enabled {
            return false;
        }
        match key {
            KeyName::Named("Enter") | KeyName::Char(' ') => {
                self.activate();
                true
            }
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsCardDesc {
    pub rect: Rect,
    pub header: String,
    pub description: String,
    pub icon: Option<FluentIcon>,
    pub icon_slot: SettingsIconSlot,
    pub action_label: String,
    pub trailing_width: f32,
    pub is_click_enabled: bool,
    pub is_action_icon_visible: bool,
    pub corner_radius: f32,
    pub padding: [f32; 4],
    pub disabled: bool,
    pub z: u16,
    pub surface_override: Option<SurfaceOverride>,
    pub style_patch: crate::style_patch::StylePatch,
}

impl SettingsCardDesc {
    #[must_use]
    pub fn new(rect: Rect, header: impl Into<String>) -> Self {
        Self {
            rect,
            header: header.into(),
            description: String::new(),
            icon: None,
            icon_slot: SettingsIconSlot::ExplicitlyIconless,
            action_label: String::new(),
            trailing_width: 0.0,
            is_click_enabled: false,
            is_action_icon_visible: true,
            corner_radius: SETTINGS_CARD_RADIUS,
            padding: [
                SETTINGS_CARD_PADDING_X,
                SETTINGS_CARD_PADDING_Y,
                SETTINGS_CARD_PADDING_X,
                SETTINGS_CARD_PADDING_Y,
            ],
            disabled: false,
            z: 700,
            surface_override: None,
            style_patch: crate::style_patch::StylePatch::EMPTY,
        }
    }

    #[must_use]
    pub const fn with_style_patch(mut self, patch: crate::style_patch::StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    #[must_use]
    pub fn labeled(header: impl Into<String>) -> Self {
        Self::new(
            Rect::new(
                0.0,
                0.0,
                SETTINGS_CARD_DEFAULT_WIDTH,
                SETTINGS_CARD_MIN_HEIGHT,
            ),
            header,
        )
    }

    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    #[must_use]
    pub fn with_icon(mut self, icon: FluentIcon) -> Self {
        self.icon = Some(icon);
        self.icon_slot = SettingsIconSlot::fluent(icon);
        self
    }

    #[must_use]
    pub fn with_icon_slot(mut self, slot: SettingsIconSlot) -> Self {
        self.icon = None;
        self.icon_slot = slot;
        self
    }

    #[must_use]
    pub fn with_icon_policy(self, policy: SettingsCardIconPolicy) -> Self {
        self.with_icon_slot(policy)
    }

    #[must_use]
    pub fn effective_icon_slot(&self) -> SettingsIconSlot {
        if self.icon_slot.has_icon() {
            self.icon_slot.clone()
        } else if let Some(icon) = self.icon {
            SettingsIconSlot::fluent(icon)
        } else {
            SettingsIconSlot::ExplicitlyIconless
        }
    }

    #[must_use]
    pub fn with_action_label(mut self, action_label: impl Into<String>) -> Self {
        self.action_label = action_label.into();
        self
    }

    #[must_use]
    pub fn with_trailing_width(mut self, width: f32) -> Self {
        self.trailing_width = width.max(0.0);
        self
    }

    #[must_use]
    pub fn trailing_right_x(&self) -> f32 {
        let show_chevron = self.is_click_enabled && self.is_action_icon_visible;
        if show_chevron {
            self.rect.max().x - SETTINGS_CARD_TRAILING_EXPANDER_INSET
        } else {
            self.rect.max().x - self.padding[2]
        }
    }

    #[must_use]
    pub fn trailing_rect(&self) -> Rect {
        let right = self.trailing_right_x();
        let max_w = (right - self.text_left_x()).max(0.0);
        let w = self.trailing_width.min(max_w);
        let top = self.rect.origin.y + self.padding[1];
        let h = (self.rect.height() - self.padding[1] - self.padding[3]).max(0.0);
        Rect::new(right - w, top, w, h)
    }

    #[must_use]
    pub fn click_enabled(mut self, enabled: bool) -> Self {
        self.is_click_enabled = enabled;
        self
    }

    #[must_use]
    pub fn action_icon_visible(mut self, visible: bool) -> Self {
        self.is_action_icon_visible = visible;
        self
    }

    #[must_use]
    pub fn with_corner_radius(mut self, radius: f32) -> Self {
        self.corner_radius = radius.max(0.0);
        self
    }

    #[must_use]
    pub fn with_padding(mut self, padding: [f32; 4]) -> Self {
        self.padding = padding;
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    #[must_use]
    pub fn intrinsic_height(&self) -> f32 {
        if self.description.is_empty() {
            SETTINGS_CARD_COMPACT_HEIGHT
        } else {
            SETTINGS_CARD_MIN_HEIGHT
        }
    }

    #[must_use]
    pub fn icon_rect(&self) -> Rect {
        let left = self.rect.origin.x + self.padding[0];
        let cy = self.rect.origin.y + self.rect.height() * 0.5;
        Rect::new(
            left,
            cy - SETTINGS_CARD_ICON_SLOT_HEIGHT * 0.5,
            SETTINGS_CARD_ICON_SLOT_WIDTH,
            SETTINGS_CARD_ICON_SLOT_HEIGHT,
        )
    }

    #[must_use]
    pub fn chevron_rect(&self) -> Rect {
        let right = self.rect.max().x - 9.0;
        let cy = self.rect.origin.y + self.rect.height() * 0.5;
        Rect::new(
            right - SETTINGS_CARD_CHEVRON_BUTTON_SIZE,
            cy - SETTINGS_CARD_CHEVRON_BUTTON_SIZE * 0.5,
            SETTINGS_CARD_CHEVRON_BUTTON_SIZE,
            SETTINGS_CARD_CHEVRON_BUTTON_SIZE,
        )
    }

    #[must_use]
    pub fn content_slot_rect(&self) -> Rect {
        let slot_right = self.trailing_right_x();
        let slot_w = (slot_right - self.text_area_rect().max().x).clamp(0.0, 160.0);
        let top = self.rect.origin.y + self.padding[1];
        let h = (self.rect.height() - self.padding[1] - self.padding[3]).max(0.0);
        Rect::new(slot_right - slot_w, top, slot_w, h)
    }

    #[must_use]
    pub fn text_left_x(&self) -> f32 {
        let base = self.rect.origin.x + self.padding[0];
        if self.effective_icon_slot().has_icon() {
            base + SETTINGS_CARD_ICON_SLOT_WIDTH + SETTINGS_CARD_ICON_GAP
        } else {
            base
        }
    }

    #[must_use]
    pub fn text_area_rect(&self) -> Rect {
        let left = self.text_left_x();
        let mut right = self.trailing_right_x();
        if self.trailing_width > 0.0 {
            right -= self.trailing_width + 12.0;
        } else if !self.action_label.is_empty() {
            right -= 96.0;
        }
        let top = self.rect.origin.y + self.padding[1];
        let h = (self.rect.height() - self.padding[1] - self.padding[3]).max(0.0);
        Rect::new(left, top, (right - left).max(0.0), h)
    }
}

#[must_use]
pub fn emit_settings_card(
    node: u64,
    desc: &SettingsCardDesc,
    control: ControlState,
    header_glyphs: &[GlyphQuad],
    description_glyphs: &[GlyphQuad],
    action_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    emit_settings_card_with_defaults(
        node,
        desc,
        control,
        header_glyphs,
        description_glyphs,
        action_glyphs,
        None,
    )
}

#[must_use]
pub fn emit_settings_card_with_defaults(
    node: u64,
    desc: &SettingsCardDesc,
    control: ControlState,
    header_glyphs: &[GlyphQuad],
    description_glyphs: &[GlyphQuad],
    action_glyphs: &[GlyphQuad],
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    let disabled = control.disabled || desc.disabled;
    let rect = desc.rect;
    let z = desc.z;
    let patch = crate::style_patch::resolve_patch_with_defaults(
        desc.style_patch,
        style_defaults,
        crate::style_patch::WidgetStyleKind::Card,
    );

    let (bg_token, border_token) = if desc.is_click_enabled && !disabled {
        match control.phase {
            PointerPhase::Idle => (
                patch.bg.unwrap_or(Token::CARD_BG),
                patch.border.unwrap_or(Token::CARD_BORDER),
            ),
            PointerPhase::Hovered => (
                patch.bg_hover.unwrap_or(Token::CARD_BG_HOVER),
                patch.border_hover.unwrap_or(Token::CARD_BORDER_HOVER),
            ),
            PointerPhase::Pressed => (
                patch.bg_pressed.unwrap_or(Token::CARD_BG_PRESSED),
                patch.border_hover.unwrap_or(Token::CARD_BORDER_HOVER),
            ),
        }
    } else {
        (
            patch.bg.unwrap_or(Token::CARD_BG),
            patch.border.unwrap_or(Token::CARD_BORDER),
        )
    };
    let hover_edge_opacity = 0.0;

    let mut primitives = Vec::with_capacity(
        16 + header_glyphs.len() + description_glyphs.len() + action_glyphs.len(),
    );
    let mut payloads =
        Vec::with_capacity(header_glyphs.len() + description_glyphs.len() + action_glyphs.len() + 8);
    let mut icons = Vec::with_capacity(2);

    let effective_radius = patch.radius.unwrap_or(desc.corner_radius);
    let mut chrome = SurfaceChrome::card(rect, z)
        .with_node(node)
        .with_radius(effective_radius)
        .with_override_opt(desc.surface_override);
    if let Some(border_width) = patch.border_width {
        chrome = chrome.with_border_width(border_width);
    }
    if bg_token != Token::CARD_BG {
        chrome = chrome.with_fill_token(bg_token);
    }
    if border_token != Token::CARD_BORDER {
        chrome = chrome.with_border_token(border_token);
    }
    let edge_inset = effective_radius.min(rect.width() * 0.5);
    let edge_w = (rect.width() - edge_inset * 2.0).max(0.0);
    let mut top_highlight = surface(
        Rect::new(rect.origin.x + edge_inset, rect.origin.y, edge_w, 1.0),
        0.0,
        Token::CARD_BORDER_HOVER_TOP,
        z + 1,
    );
    top_highlight.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, 0.0);
    primitives.push(top_highlight);
    let mut bottom_accent = surface(
        Rect::new(
            rect.origin.x + edge_inset,
            rect.max().y - 1.0,
            edge_w,
            1.0,
        ),
        0.0,
        Token::CARD_BORDER_HOVER_BOTTOM,
        z + 1,
    );
    bottom_accent.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, hover_edge_opacity);
    primitives.push(bottom_accent);

    let icon_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let effective_slot = desc.effective_icon_slot();
    if effective_slot.has_icon() {
        emit_settings_icon_slot(
            &effective_slot,
            desc.icon_rect(),
            icon_ink,
            disabled,
            z + 1,
            &mut primitives,
            &mut icons,
        );
    }

    if desc.is_click_enabled && desc.is_action_icon_visible {
        let chevron_ink = if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_SECONDARY
        };
        let chevron_rect = desc.chevron_rect();
        let chevron_src = IconSource::fluent(FluentIcon::ChevronRight);
        icons.push(
            IconDrawCommand::centered(
                chevron_src.clone(),
                chevron_rect,
                SETTINGS_CARD_CHEVRON_SIZE,
                IconRenderOptions::new(chevron_ink)
                    .with_disabled(disabled)
                    .with_z(z + 1),
            )
            .with_motion_slot(icon_motion_action(
                1,
                &chevron_src,
                None,
                EnterDelayToken::Micro,
                disabled,
                false,
                IconMotionOverride::Default,
            )),
        );
    }

    let header_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let desc_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };
    if !header_glyphs.is_empty() {
        emit_glyphs(
            header_glyphs,
            header_ink,
            z + 2,
            &mut primitives,
            &mut payloads,
        );
    }
    if !description_glyphs.is_empty() {
        emit_glyphs(
            description_glyphs,
            desc_ink,
            z + 2,
            &mut primitives,
            &mut payloads,
        );
    }
    if !action_glyphs.is_empty() {
        let action_ink = if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        };
        emit_glyphs(
            action_glyphs,
            action_ink,
            z + 2,
            &mut primitives,
            &mut payloads,
        );
    }

    let focus_visual = (control.focus_visible && !disabled && desc.is_click_enabled)
        .then(|| crate::FocusVisualSpec::standard(rect, desc.corner_radius));

    let hit = (!disabled && desc.is_click_enabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z + 1), rect)
            .with_cursor(CursorKind::Pointer)
            .with_ancestor_hover(true)
    });

    let role = if desc.is_click_enabled {
        Role::Button
    } else {
        Role::Group
    };
    let mut a11y = A11yNode::new(role, desc.header.clone(), rect)
        .with_description(desc.description.clone())
        .with_value(desc.action_label.clone())
        .disabled(disabled);
    a11y.focusable = desc.is_click_enabled && !disabled;
    if desc.is_click_enabled && !disabled {
        a11y.actions = A11yActions::from_iter([A11yAction::Click, A11yAction::Focus]);
    }

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: desc.is_click_enabled && !disabled,
        focus_visual,
        ..Default::default()
    }
    .with_surface(chrome);
    if desc.is_click_enabled && !disabled {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_activation(unbound_input::ActivationPolicy::Button)
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }
    out
}

#[must_use]
pub fn shape_and_emit_settings_card(
    node: u64,
    desc: &SettingsCardDesc,
    control: ControlState,
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    let text_area = desc.text_area_rect();
    let has_desc = !desc.description.is_empty();

    let header_rect = if has_desc {
        Rect::new(
            text_area.origin.x,
            text_area.origin.y + 4.0,
            text_area.width(),
            20.0,
        )
    } else {
        text_area
    };
    let header_quads = text_ctx.shape_line_ellipsized(
        &desc.header,
        header_rect,
        SETTINGS_CARD_HEADER_FONT_SIZE,
        400,
        AlignX::Left,
        if has_desc {
            AlignY::Top
        } else {
            AlignY::Middle
        },
    );

    let description_quads = if has_desc {
        let desc_rect = Rect::new(
            text_area.origin.x,
            text_area.origin.y + 24.0,
            text_area.width(),
            (text_area.height() - 24.0).max(16.0),
        );
        text_ctx.shape_line_ellipsized(
            &desc.description,
            desc_rect,
            SETTINGS_CARD_DESCRIPTION_FONT_SIZE,
            400,
            AlignX::Left,
            AlignY::Top,
        )
    } else {
        Vec::new()
    };

    let action_quads = if !desc.action_label.is_empty() {
        let action_right = desc.trailing_right_x();
        let action_left = (action_right - 120.0).max(text_area.origin.x);
        let action_rect = Rect::new(
            action_left,
            desc.rect.origin.y + desc.padding[1] + 1.0,
            (action_right - action_left).max(0.0),
            (desc.rect.height() - desc.padding[1] - desc.padding[3]).max(0.0),
        );
        text_ctx.shape_line_ellipsized(
            &desc.action_label,
            action_rect,
            SETTINGS_CARD_HEADER_FONT_SIZE,
            400,
            AlignX::Right,
            AlignY::Middle,
        )
    } else {
        Vec::new()
    };

    emit_settings_card(
        node,
        desc,
        control,
        &header_quads,
        &description_quads,
        &action_quads,
    )
}

impl UiWidget for SettingsCardDesc {
    type State = SettingsCardState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction { activation: unbound_input::ActivationPolicy::Button };

    fn intrinsic_size(&self, _text: &mut TextCtx<'_>) -> Vec2 {
        let w = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            SETTINGS_CARD_DEFAULT_WIDTH
        };
        Vec2::new(w, self.intrinsic_height())
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if self.disabled || !self.is_click_enabled {
            return WidgetReduceOutcome::ignored();
        }
        if matches!(event, WidgetInputEvent::PointerDown { .. }) {
            state.activate();
            return WidgetReduceOutcome::consumed();
        }
        WidgetReduceOutcome::ignored()
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut placed = self.clone();
        placed.rect = rect;
        shape_and_emit_settings_card(node, &placed, control, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SceneCollector, SurfaceContext, SurfaceRole, SurfaceStyle};
    use unbound_theme::ThemeKind;

    #[test]
    fn settings_card_resolves_card_surface_chrome_across_styles_and_override() {
        let desc = SettingsCardDesc::new(Rect::new(0.0, 0.0, 360.0, 68.0), "Appearance")
            .with_description("Choose global surface material");
        let out = emit_settings_card(10, &desc, ControlState::default(), &[], &[], &[]);
        assert_eq!(out.surfaces.len(), 1);
        assert_eq!(out.surfaces[0].role, SurfaceRole::Card);

        let mut acrylic = SceneCollector::new(0);
        acrylic.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            corner: unbound_theme::CornerContext::default(),
            supports_backdrop: true,
            ..SurfaceContext::default()
        });
        acrylic.push(10, out.clone());
        assert!(acrylic.backdrops.is_empty());
        assert_eq!(acrylic.primitives[0].opacity(), 1.0);
        assert!(
            acrylic
                .primitives
                .iter()
                .all(|p| p.fill_token_or_uv != u32::from(Token::FLYOUT_STROKE.raw()))
        );

        for ctx in [
            SurfaceContext {
                theme: ThemeKind::Dark,
                style: SurfaceStyle::Solid,
                system_transparency_enabled: true,
                corner: unbound_theme::CornerContext::default(),
                supports_backdrop: true,
                ..SurfaceContext::default()
            },
            SurfaceContext {
                theme: ThemeKind::Dark,
                style: SurfaceStyle::Flat,
                system_transparency_enabled: true,
                corner: unbound_theme::CornerContext::default(),
                supports_backdrop: true,
                ..SurfaceContext::default()
            },
            SurfaceContext {
                theme: ThemeKind::HighContrast,
                style: SurfaceStyle::Acrylic,
                system_transparency_enabled: true,
                corner: unbound_theme::CornerContext::default(),
                supports_backdrop: true,
                ..SurfaceContext::default()
            },
        ] {
            let mut collector = SceneCollector::new(0);
            collector.set_surface_context(ctx);
            collector.push(10, out.clone());
            assert!(collector.backdrops.is_empty());
            assert_eq!(collector.primitives[0].opacity(), 1.0);
        }

        let locked = desc.with_surface_override(SurfaceOverride::Style(SurfaceStyle::Solid));
        let locked_out = emit_settings_card(11, &locked, ControlState::default(), &[], &[], &[]);
        let mut locked_col = SceneCollector::new(0);
        locked_col.set_surface_context(SurfaceContext::default().with_supports_backdrop(true));
        locked_col.push(11, locked_out);
        assert!(locked_col.backdrops.is_empty());
        assert_eq!(locked_col.primitives[0].opacity(), 1.0);
    }

    fn all_24_control_states() -> Vec<ControlState> {
        let mut states = Vec::with_capacity(24);
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        states.push(ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        });
                    }
                }
            }
        }
        states
    }

    #[test]
    fn clickable_card_enables_ancestor_hover_and_zero_size_border_highlight() {
        let rect = Rect::new(16.0, 24.0, 480.0, SETTINGS_CARD_MIN_HEIGHT);
        let desc = SettingsCardDesc::new(rect, "Display").click_enabled(true);

        let idle = emit_settings_card(1, &desc, ControlState::default(), &[], &[], &[]);
        let hovered = emit_settings_card(
            1,
            &desc,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
            &[],
            &[],
        );
        let pressed = emit_settings_card(
            1,
            &desc,
            ControlState {
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
            &[],
            &[],
            &[],
        );

        let hit = hovered.hit.expect("clickable card must emit hit region");
        assert!(hit.receive_ancestor_hover);

        let idle_bg = idle.surfaces[0].resolve(SurfaceContext::default()).primitives[0];
        let hovered_bg = hovered.surfaces[0].resolve(SurfaceContext::default()).primitives[0];
        let pressed_bg = pressed.surfaces[0].resolve(SurfaceContext::default()).primitives[0];

        assert_eq!(idle_bg.size, hovered_bg.size);
        assert_eq!(idle_bg.size, pressed_bg.size);

        assert_eq!(
            idle_bg.fill_token_or_uv,
            u32::from(Token::CARD_BG.raw())
        );
        assert_eq!(
            hovered_bg.fill_token_or_uv,
            u32::from(Token::CARD_BG_HOVER.raw())
        );
        assert_eq!(
            pressed_bg.fill_token_or_uv,
            u32::from(Token::CARD_BG_PRESSED.raw())
        );
        let light_pal = unbound_theme::win11::light();
        assert!(
            light_pal.color(Token::CARD_BG_HOVER).r > 0.85,
            "light card hover must resolve to soft white veil, not black Token::HOVER"
        );

        assert_eq!(
            idle_bg.border_token_or_tex,
            u32::from(Token::CARD_BORDER.raw())
        );
        assert_eq!(
            hovered_bg.border_token_or_tex,
            u32::from(Token::CARD_BORDER_HOVER.raw())
        );
        assert_eq!(
            pressed_bg.border_token_or_tex,
            u32::from(Token::CARD_BORDER_HOVER.raw())
        );

        assert_eq!(
            hovered.primitives[0].fill_token_or_uv,
            u32::from(Token::CARD_BORDER_HOVER_TOP.raw())
        );
        assert_eq!(
            hovered.primitives[1].fill_token_or_uv,
            u32::from(Token::CARD_BORDER_HOVER_BOTTOM.raw())
        );
        assert_eq!(idle.primitives[0].z_and_opacity & 0xFFFF, 0);
        assert_eq!(hovered.primitives[0].z_and_opacity & 0xFFFF, 0);
        assert_eq!(hovered.primitives[1].z_and_opacity & 0xFFFF, 0);
        assert_eq!(pressed.primitives[0].z_and_opacity & 0xFFFF, 0);

        let expected_len = idle.primitives.len();
        for st in all_24_control_states() {
            let out = emit_settings_card(1, &desc, st, &[], &[], &[]);
            assert_eq!(out.primitives.len(), expected_len);
        }
    }

    #[test]
    fn static_host_card_never_bubbles_or_highlights() {
        let rect = Rect::new(0.0, 0.0, 480.0, SETTINGS_CARD_MIN_HEIGHT);
        let desc = SettingsCardDesc::new(rect, "Static host").click_enabled(false);
        let hovered = emit_settings_card(
            2,
            &desc,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
            &[],
            &[],
        );
        assert!(hovered.hit.is_none());
        let hovered_bg = hovered.surfaces[0].resolve(SurfaceContext::default()).primitives[0];
        assert_eq!(
            hovered_bg.fill_token_or_uv,
            u32::from(Token::CARD_BG.raw())
        );
        assert_eq!(
            hovered_bg.border_token_or_tex,
            u32::from(Token::CARD_BORDER.raw())
        );
        assert_eq!(hovered.primitives[0].z_and_opacity & 0xFFFF, 0);
        assert!(hovered.focus_visual.is_none());
    }

    #[test]
    fn explicit_icon_slot_enforces_59px_vs_17px_insets_and_status_badge_emission() {
        let rect = Rect::new(0.0, 0.0, 1000.0, SETTINGS_CARD_MIN_HEIGHT);

        let iconless = SettingsCardDesc::new(rect, "Rename this PC")
            .with_icon_policy(SettingsCardIconPolicy::ExplicitlyIconless);
        assert!((iconless.text_left_x() - 17.0).abs() < f32::EPSILON);
        assert!((iconless.trailing_right_x() - (1000.0 - 17.0)).abs() < f32::EPSILON);
        let out_iconless = emit_settings_card(10, &iconless, ControlState::default(), &[], &[], &[]);
        assert!(out_iconless.icons.is_empty());

        let standard = SettingsCardDesc::new(rect, "Display")
            .with_icon_slot(SettingsIconSlot::standard(WidgetIcon::fluent(
                FluentIcon::Settings,
            )))
            .click_enabled(true);
        assert!((standard.icon_rect().origin.x - 17.0).abs() < f32::EPSILON);
        assert!((standard.icon_rect().width() - 24.0).abs() < f32::EPSILON);
        assert!((standard.icon_rect().height() - 20.0).abs() < f32::EPSILON);
        assert!((standard.text_left_x() - 59.0).abs() < f32::EPSILON);
        assert!((standard.trailing_right_x() - (1000.0 - 45.0)).abs() < f32::EPSILON);
        let out_std = emit_settings_card(11, &standard, ControlState::default(), &[], &[], &[]);
        assert_eq!(out_std.icons.len(), 2);

        let badge = SettingsCardDesc::new(rect, "Virus & threat protection")
            .with_icon_slot(SettingsIconSlot::status_ok(WidgetIcon::fluent(
                FluentIcon::Shield,
            )));
        assert!((badge.text_left_x() - 59.0).abs() < f32::EPSILON);
        let out_badge = emit_settings_card(12, &badge, ControlState::default(), &[], &[], &[]);
        assert_eq!(out_badge.icons.len(), 2);
        assert_eq!(out_badge.icons[1].direct_color, Some(Color::WHITE));
        assert_eq!(out_badge.icons[1].options.z, out_badge.icons[0].options.z + 2);
        assert!(
            out_badge
                .primitives
                .iter()
                .any(|p| (p.size[0] - 12.0).abs() < f32::EPSILON
                    && (p.size[1] - 12.0).abs() < f32::EPSILON),
            "StatusBadge must emit a 12×12 semantic status badge primitive"
        );
        let badge_prim_len = out_badge.primitives.len();
        for st in all_24_control_states() {
            assert_eq!(
                emit_settings_card(12, &badge, st, &[], &[], &[]).primitives.len(),
                badge_prim_len
            );
        }
    }

    #[test]
    fn settings_icon_slot_spinner_uses_spinner_preset_and_59px_inset() {
        let slot = SettingsIconSlot::spinner();
        assert!(slot.has_icon());
        assert!((slot.text_inset_x() - SETTINGS_CARD_TEXT_INSET).abs() < f32::EPSILON);
        assert_eq!(
            slot,
            SettingsIconSlot::Animated(AnimatedIconSource {
                preset: AnimatedIconPreset::Spinner,
                progress: 0.0,
                reduced_motion: false,
            })
        );

        let rect = Rect::new(0.0, 0.0, 1000.0, SETTINGS_CARD_MIN_HEIGHT);
        let card = SettingsCardDesc::new(rect, "Indexing workspace").with_icon_slot(slot);
        assert!((card.text_left_x() - 59.0).abs() < f32::EPSILON);
        let out = emit_settings_card(13, &card, ControlState::default(), &[], &[], &[]);
        assert_eq!(out.icons.len(), 1);
        assert_eq!(
            out.icons[0].source,
            IconSource::Animated(AnimatedIconSource {
                preset: AnimatedIconPreset::Spinner,
                progress: 0.0,
                reduced_motion: false,
            })
        );
    }
}
