
use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_gpu::data::{GpuClipNode, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement};
use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_input::{CursorKind, HitRegion, KeyName};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::ergonomics::{
    AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetIntent, WidgetReduceCtx,
    WidgetReduceOutcome,
};
use crate::primitive::{glyphs as emit_glyphs, instance, surface};
use crate::surface_chrome::{SurfaceChrome, SurfaceOverride};
use unbound_theme::typography::geometry as theme_geo;
use crate::settings_card::{
    SETTINGS_CARD_ACTION_GAP, SETTINGS_CARD_CHEVRON_BUTTON_SIZE, SETTINGS_CARD_CHEVRON_SIZE,
    SETTINGS_CARD_DEFAULT_WIDTH, SETTINGS_CARD_DESCRIPTION_FONT_SIZE,
    SETTINGS_CARD_HEADER_FONT_SIZE, SETTINGS_CARD_ICON_GAP, SETTINGS_CARD_ICON_SLOT_HEIGHT,
    SETTINGS_CARD_ICON_SLOT_WIDTH, SETTINGS_CARD_PADDING_X, SETTINGS_CARD_PADDING_Y,
    SETTINGS_CARD_RADIUS, SettingsCardIconPolicy, SettingsIconSlot, emit_settings_icon_slot,
};
use unbound_anim::{IconMotionSlot, IconMotionTier, SemanticIconMotion};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};

use crate::{IconDrawCommand, IconMotionBinding};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

pub const SETTINGS_EXPANDER_HEADER_HEIGHT: f32 = theme_geo::SETTINGS_EXPANDER_HEADER_HEIGHT;
pub const SETTINGS_EXPANDER_ITEM_HEIGHT: f32 = theme_geo::SETTINGS_EXPANDER_ITEM_HEIGHT;
pub const SETTINGS_EXPANDER_ITEM_TEXT_INSET_X: f32 = theme_geo::SETTINGS_ROW_TEXT_INSET;
pub const SETTINGS_EXPANDER_ITEM_ACTION_INSET_RIGHT: f32 =
    theme_geo::SETTINGS_TRAILING_EXPANDER_INSET;
pub const EXPANDER_CONTENT_BG_TOKEN: Token = Token::EXPANDER_CONTENT_BG;
pub const SETTINGS_EXPANDER_ANIM_DURATION_S: f32 = 0.18;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsExpanderItem {
    pub header: String,
    pub description: String,
    pub action_label: String,
    pub disabled: bool,
}

impl SettingsExpanderItem {
    #[must_use]
    pub fn new(header: impl Into<String>) -> Self {
        Self {
            header: header.into(),
            description: String::new(),
            action_label: String::new(),
            disabled: false,
        }
    }

    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    #[must_use]
    pub fn with_action_label(mut self, action_label: impl Into<String>) -> Self {
        self.action_label = action_label.into();
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsExpanderState {
    pub expanded: bool,
    pub progress: f32,
    pub reduced_motion: bool,
    pub motion_policy: MotionPolicy,
    linear_progress: f32,
}

impl Default for SettingsExpanderState {
    fn default() -> Self {
        Self {
            expanded: false,
            progress: 0.0,
            reduced_motion: false,
            motion_policy: MotionPolicy::normal(),
            linear_progress: 0.0,
        }
    }
}

impl SettingsExpanderState {
    #[must_use]
    pub fn new(expanded: bool) -> Self {
        let initial = if expanded { 1.0 } else { 0.0 };
        Self {
            expanded,
            progress: initial,
            reduced_motion: false,
            motion_policy: MotionPolicy::normal(),
            linear_progress: initial,
        }
    }

    fn effective_policy(&self) -> MotionPolicy {
        let mut policy = self.motion_policy;
        if self.reduced_motion {
            policy.reduced_motion = true;
        }
        policy
    }

    pub fn set_motion_policy(&mut self, policy: MotionPolicy) {
        self.motion_policy = policy;
        self.reduced_motion = policy.reduced_motion;
        if policy.should_snap_for(MotionCategory::Movement, false) {
            self.snap();
        }
    }

    pub fn set_reduced_motion(&mut self, reduced_motion: bool) {
        self.reduced_motion = reduced_motion;
        self.motion_policy.reduced_motion = reduced_motion;
        if self.effective_policy().should_snap_for(MotionCategory::Movement, false) {
            self.snap();
        }
    }

    pub fn snap(&mut self) {
        let target = if self.expanded { 1.0 } else { 0.0 };
        self.linear_progress = target;
        self.progress = target;
    }

    pub fn toggle(&mut self) {
        self.expanded = !self.expanded;
        if self.effective_policy().should_snap_for(MotionCategory::Movement, false) {
            self.snap();
        }
    }

    pub fn expand(&mut self) {
        self.expanded = true;
        if self.effective_policy().should_snap_for(MotionCategory::Movement, false) {
            self.snap();
        }
    }

    pub fn collapse(&mut self) {
        self.expanded = false;
        if self.effective_policy().should_snap_for(MotionCategory::Movement, false) {
            self.snap();
        }
    }

    pub fn tick(&mut self, dt_s: f32) -> bool {
        self.tick_with_policy(dt_s, self.effective_policy())
    }

    pub fn tick_with_policy(&mut self, dt_s: f32, policy: MotionPolicy) -> bool {
        let target = if self.expanded { 1.0 } else { 0.0 };
        if policy.should_snap_for(MotionCategory::Movement, false) {
            self.linear_progress = target;
            self.progress = target;
            return false;
        }
        if (target - self.linear_progress).abs() <= 0.001 {
            self.linear_progress = target;
            self.progress = target;
            return false;
        }
        let scaled_dt = policy.effective_dt_for(MotionCategory::Movement, dt_s);
        let step = scaled_dt / SETTINGS_EXPANDER_ANIM_DURATION_S;
        if target > self.linear_progress {
            self.linear_progress = (self.linear_progress + step).min(target);
        } else {
            self.linear_progress = (self.linear_progress - step).max(target);
        }
        if (target - self.linear_progress).abs() <= 0.001 {
            self.linear_progress = target;
            self.progress = target;
            false
        } else {
            let t = self.linear_progress.clamp(0.0, 1.0);
            self.progress = t * t * (3.0 - 2.0 * t);
            true
        }
    }

    pub fn handle_key(&mut self, key: KeyName, disabled: bool) -> bool {
        if disabled {
            return false;
        }
        match key {
            KeyName::Named("Enter") | KeyName::Char(' ') => {
                self.toggle();
                true
            }
            KeyName::Named("ArrowRight") if !self.expanded => {
                self.expand();
                true
            }
            KeyName::Named("ArrowLeft") | KeyName::Named("Escape") if self.expanded => {
                self.collapse();
                true
            }
            _ => false,
        }
    }

    pub fn handle_command(&mut self, id: &unbound_input::CommandId, disabled: bool) -> bool {
        if disabled {
            return false;
        }
        let cmd = id.as_str();
        if cmd == unbound_input::commands::builtin_commands::NAV_CONFIRM {
            self.toggle();
            true
        } else if cmd == unbound_input::commands::builtin_commands::NAV_RIGHT && !self.expanded {
            self.expand();
            true
        } else if (cmd == unbound_input::commands::builtin_commands::NAV_LEFT
            || cmd == unbound_input::commands::builtin_commands::NAV_CANCEL)
            && self.expanded
        {
            self.collapse();
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsExpanderDesc {
    pub rect: Rect,
    pub header: String,
    pub description: String,
    pub icon: Option<FluentIcon>,
    pub icon_slot: SettingsIconSlot,
    pub action_label: String,
    pub expanded: bool,
    pub expand_progress: Option<f32>,
    pub items: Vec<SettingsExpanderItem>,
    pub corner_radius: f32,
    pub padding: [f32; 4],
    pub disabled: bool,
    pub z: u16,
    pub surface_override: Option<SurfaceOverride>,
}

impl SettingsExpanderDesc {
    #[must_use]
    pub fn new(rect: Rect, header: impl Into<String>) -> Self {
        Self {
            rect,
            header: header.into(),
            description: String::new(),
            icon: None,
            icon_slot: SettingsIconSlot::ExplicitlyIconless,
            action_label: String::new(),
            expanded: false,
            expand_progress: None,
            items: Vec::new(),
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
        }
    }

    #[must_use]
    pub fn labeled(header: impl Into<String>) -> Self {
        Self::new(
            Rect::new(
                0.0,
                0.0,
                SETTINGS_CARD_DEFAULT_WIDTH,
                SETTINGS_EXPANDER_HEADER_HEIGHT,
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
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }

    #[must_use]
    pub fn with_expand_progress(mut self, progress: f32) -> Self {
        self.expand_progress = Some(progress.clamp(0.0, 1.0));
        self
    }

    #[must_use]
    pub fn effective_progress(&self) -> f32 {
        self.expand_progress
            .unwrap_or(if self.expanded { 1.0 } else { 0.0 })
            .clamp(0.0, 1.0)
    }

    #[must_use]
    pub fn with_items(mut self, items: Vec<SettingsExpanderItem>) -> Self {
        self.items = items;
        self
    }

    #[must_use]
    pub fn with_corner_radius(mut self, radius: f32) -> Self {
        self.corner_radius = radius.max(0.0);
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
    pub fn header_height(&self) -> f32 {
        SETTINGS_EXPANDER_HEADER_HEIGHT
    }

    #[must_use]
    pub fn items_height(&self) -> f32 {
        if self.items.is_empty() {
            0.0
        } else {
            (self.items.len() as f32 * SETTINGS_EXPANDER_ITEM_HEIGHT) * self.effective_progress()
        }
    }

    #[must_use]
    pub fn total_height(&self) -> f32 {
        self.header_height() + self.items_height()
    }

    #[must_use]
    pub fn header_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y,
            self.rect.width(),
            self.header_height(),
        )
    }

    #[must_use]
    pub fn items_container_rect(&self) -> Rect {
        let header = self.header_rect();
        Rect::new(
            header.origin.x,
            header.max().y,
            header.width(),
            self.items_height(),
        )
    }

    #[must_use]
    pub fn item_rect(&self, index: usize) -> Rect {
        let container = self.items_container_rect();
        Rect::new(
            container.origin.x,
            container.origin.y + index as f32 * SETTINGS_EXPANDER_ITEM_HEIGHT,
            container.width(),
            SETTINGS_EXPANDER_ITEM_HEIGHT,
        )
    }

    #[must_use]
    pub fn icon_rect(&self) -> Rect {
        let header = self.header_rect();
        let cy = header.origin.y + header.height() * 0.5;
        Rect::new(
            header.origin.x + self.padding[0],
            cy - SETTINGS_CARD_ICON_SLOT_HEIGHT * 0.5,
            SETTINGS_CARD_ICON_SLOT_WIDTH,
            SETTINGS_CARD_ICON_SLOT_HEIGHT,
        )
    }

    #[must_use]
    pub fn chevron_rect(&self) -> Rect {
        let header = self.header_rect();
        let cy = header.origin.y + header.height() * 0.5;
        Rect::new(
            header.max().x - 9.0 - SETTINGS_CARD_CHEVRON_BUTTON_SIZE,
            cy - SETTINGS_CARD_CHEVRON_BUTTON_SIZE * 0.5,
            SETTINGS_CARD_CHEVRON_BUTTON_SIZE,
            SETTINGS_CARD_CHEVRON_BUTTON_SIZE,
        )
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
    pub fn item_text_left_x(&self) -> f32 {
        self.rect.origin.x + SETTINGS_EXPANDER_ITEM_TEXT_INSET_X
    }
}

#[must_use]
pub fn shape_and_emit_settings_expander(
    node: u64,
    desc: &SettingsExpanderDesc,
    control: ControlState,
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    let disabled = control.disabled || desc.disabled;
    let z = desc.z;
    let header_r = desc.header_rect();

    let (header_bg, header_border) = if disabled {
        (Token::CARD_BG, Token::CARD_BORDER)
    } else {
        match control.phase {
            PointerPhase::Idle => (Token::CARD_BG, Token::CARD_BORDER),
            PointerPhase::Hovered => (Token::CARD_BG_HOVER, Token::CARD_BORDER_HOVER),
            PointerPhase::Pressed => (Token::CARD_BG_PRESSED, Token::CARD_BORDER_HOVER),
        }
    };
    let hover_edge_opacity = 0.0;

    let mut primitives = Vec::with_capacity(24 + desc.items.len() * 12);
    let mut payloads = Vec::with_capacity(64);
    let mut icons = Vec::with_capacity(2);

    let progress = desc.effective_progress();
    let is_open = progress > 0.001 && !desc.items.is_empty();
    let r = desc.corner_radius;
    let outer_r = Rect::new(
        header_r.origin.x,
        header_r.origin.y,
        header_r.width(),
        desc.total_height(),
    );
    let inner_r = (r - 1.0).max(0.0);
    let outer_border = if is_open {
        Token::CARD_BORDER
    } else {
        header_border
    };
    let mut outer_chrome = SurfaceChrome::card(outer_r, z)
        .with_node(node)
        .with_corner_radii([r; 4])
        .with_border_token(outer_border)
        .with_border_width(1.0)
        .with_override_opt(desc.surface_override);
    let header_chrome = if is_open {
        outer_chrome = outer_chrome.with_fill_token(Token::NONE);
        let inner_header_r = Rect::new(
            header_r.origin.x + 1.0,
            header_r.origin.y + 1.0,
            (header_r.width() - 2.0).max(0.0),
            (header_r.height() - 1.0).max(0.0),
        );
        Some(
            SurfaceChrome::card(inner_header_r, z)
                .with_node(node)
                .with_corner_radii([inner_r, inner_r, 0.0, 0.0])
                .with_fill_token(header_bg)
                .with_border_token(Token::NONE)
                .with_border_width(0.0)
                .with_override_opt(desc.surface_override),
        )
    } else {
        if header_bg != Token::CARD_BG {
            outer_chrome = outer_chrome.with_fill_token(header_bg);
        }
        None
    };
    let top_inset = r.min(header_r.width() * 0.5);
    let top_w = (header_r.width() - top_inset * 2.0).max(0.0);
    let mut top_highlight = surface(
        Rect::new(header_r.origin.x + top_inset, header_r.origin.y, top_w, 1.0),
        0.0,
        Token::CARD_BORDER_HOVER_TOP,
        z + 1,
    );
    top_highlight.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, 0.0);
    primitives.push(top_highlight);
    let bottom_inset = if is_open {
        1.0f32.min(header_r.width() * 0.5)
    } else {
        top_inset
    };
    let bottom_w = (header_r.width() - bottom_inset * 2.0).max(0.0);
    let mut bottom_accent = surface(
        Rect::new(
            header_r.origin.x + bottom_inset,
            header_r.max().y - 1.0,
            bottom_w,
            1.0,
        ),
        0.0,
        Token::CARD_BORDER_HOVER_BOTTOM,
        z + 1,
    );
    let bottom_opacity = if is_open {
        hover_edge_opacity
    } else {
        hover_edge_opacity * 0.67
    };
    bottom_accent.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, bottom_opacity);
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

    let chevron_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let chevron_rect = desc.chevron_rect();
    let chevron_slot = if disabled {
        IconMotionSlot::new(IconMotionTier::M0)
    } else {
        IconMotionSlot::new(IconMotionTier::M2)
    };
    let chevron_binding = IconMotionBinding::new(
        1,
        chevron_slot,
        SemanticIconMotion::ExpandRotate.default_spec(),
    )
    .with_spring_profile(SemanticIconMotion::ExpandRotate.spring_profile())
    .with_state_target(if desc.expanded { 1.0 } else { 0.0 });
    icons.push(
        IconDrawCommand::centered(
            IconSource::fluent(FluentIcon::ChevronDown),
            chevron_rect,
            SETTINGS_CARD_CHEVRON_SIZE,
            IconRenderOptions::new(chevron_ink)
                .with_disabled(disabled)
                .with_z(z + 1),
        )
        .with_motion_slot(chevron_binding),
    );

    let text_left = desc.text_left_x();
    let item_text_left = desc.item_text_left_x();
    let mut text_right = desc.chevron_rect().origin.x - SETTINGS_CARD_ACTION_GAP;
    if !desc.action_label.is_empty() {
        text_right -= 96.0;
    }
    let text_w = (text_right - text_left).max(0.0);
    let has_desc = !desc.description.is_empty();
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

    let header_text_r = if has_desc {
        Rect::new(
            text_left + 1.0,
            header_r.origin.y + desc.padding[1] + 6.0,
            text_w,
            20.0,
        )
    } else {
        Rect::new(
            text_left + 1.0,
            header_r.origin.y + desc.padding[1] + 6.0,
            text_w,
            (header_r.height() - desc.padding[1] - desc.padding[3] - 6.0).max(0.0),
        )
    };
    let header_quads = text_ctx.shape_line_ellipsized(
        &desc.header,
        header_text_r,
        SETTINGS_CARD_HEADER_FONT_SIZE,
        400,
        AlignX::Left,
        if has_desc {
            AlignY::Top
        } else {
            AlignY::Middle
        },
    );
    emit_glyphs(
        &header_quads,
        header_ink,
        z + 2,
        &mut primitives,
        &mut payloads,
    );

    if has_desc {
        let desc_text_r = Rect::new(
            text_left + 1.0,
            header_r.origin.y + desc.padding[1] + 25.0,
            text_w,
            18.0,
        );
        let desc_quads = text_ctx.shape_line_ellipsized(
            &desc.description,
            desc_text_r,
            SETTINGS_CARD_DESCRIPTION_FONT_SIZE,
            400,
            AlignX::Left,
            AlignY::Top,
        );
        emit_glyphs(&desc_quads, desc_ink, z + 2, &mut primitives, &mut payloads);
    }

    if !desc.action_label.is_empty() {
        let action_right = desc.chevron_rect().origin.x - SETTINGS_CARD_ACTION_GAP;
        let action_left = (action_right - 110.0).max(text_left);
        let action_r = Rect::new(
            action_left,
            header_r.origin.y + desc.padding[1] + 1.0,
            (action_right - action_left).max(0.0),
            (header_r.height() - desc.padding[1] - desc.padding[3]).max(0.0),
        );
        let action_quads = text_ctx.shape_line_ellipsized(
            &desc.action_label,
            action_r,
            SETTINGS_CARD_HEADER_FONT_SIZE,
            400,
            AlignX::Right,
            AlignY::Middle,
        );
        let action_ink = if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        };
        emit_glyphs(
            &action_quads,
            action_ink,
            z + 2,
            &mut primitives,
            &mut payloads,
        );
    }

    let mut clips = Vec::new();
    let mut items_chrome = None;
    if is_open {
        let items_r = desc.items_container_rect();
        let inner_items_r = Rect::new(
            items_r.origin.x + 1.0,
            items_r.origin.y,
            (items_r.width() - 2.0).max(0.0),
            (items_r.height() - 1.0).max(0.0),
        );
        items_chrome = Some(
            SurfaceChrome::card(inner_items_r, z)
                .with_node(node)
                .with_corner_radii([0.0, 0.0, inner_r, inner_r])
                .with_fill_token(EXPANDER_CONTENT_BG_TOKEN)
                .with_border_token(Token::NONE)
                .with_border_width(0.0)
                .with_override_opt(desc.surface_override),
        );

        primitives.push(settings_expander_divider_line(
            Rect::new(
                header_r.origin.x + 1.0,
                header_r.max().y,
                (header_r.width() - 2.0).max(0.0),
                1.0,
            ),
            z + 1,
        ));

        let items_clip_idx = if progress < 0.999 && items_r.width() > 0.0 && items_r.height() > 0.0 {
            clips.push(GpuClipNode::from_aabb(items_r.to_min_max_array()));
            Some(0u32)
        } else {
            None
        };
        let items_prim_start = primitives.len();

        for (idx, item) in desc.items.iter().enumerate() {
            let item_r = desc.item_rect(idx);
            if idx > 0 {
                primitives.push(settings_expander_divider_line(
                    Rect::new(
                        item_r.origin.x + 1.0,
                        item_r.origin.y,
                        (item_r.width() - 2.0).max(0.0),
                        1.0,
                    ),
                    z + 1,
                ));
            }
            let item_disabled = disabled || item.disabled;
            let item_title_ink = if item_disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            let item_desc_ink = if item_disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_SECONDARY
            };
            let item_has_desc = !item.description.is_empty();
            let item_text_w = (item_r.max().x - desc.padding[2] - item_text_left - 80.0).max(0.0);
            let item_title_r = if item_has_desc {
                Rect::new(item_text_left, item_r.origin.y + 8.0, item_text_w, 18.0)
            } else {
                Rect::new(
                    item_text_left,
                    item_r.origin.y,
                    item_text_w,
                    item_r.height(),
                )
            };
            let title_quads = text_ctx.shape_line_ellipsized(
                &item.header,
                item_title_r,
                SETTINGS_CARD_HEADER_FONT_SIZE,
                400,
                AlignX::Left,
                if item_has_desc {
                    AlignY::Top
                } else {
                    AlignY::Middle
                },
            );
            emit_glyphs(
                &title_quads,
                item_title_ink,
                z + 2,
                &mut primitives,
                &mut payloads,
            );

            if item_has_desc {
                let item_desc_r =
                    Rect::new(item_text_left, item_r.origin.y + 27.0, item_text_w, 16.0);
                let item_desc_quads = text_ctx.shape_line_ellipsized(
                    &item.description,
                    item_desc_r,
                    SETTINGS_CARD_DESCRIPTION_FONT_SIZE,
                    400,
                    AlignX::Left,
                    AlignY::Top,
                );
                emit_glyphs(
                    &item_desc_quads,
                    item_desc_ink,
                    z + 2,
                    &mut primitives,
                    &mut payloads,
                );
            }

            if !item.action_label.is_empty() {
                let item_action_right =
                    item_r.max().x - SETTINGS_EXPANDER_ITEM_ACTION_INSET_RIGHT;
                let item_action_left = (item_action_right - 96.0).max(item_text_left);
                let item_action_r = Rect::new(
                    item_action_left,
                    item_r.origin.y,
                    (item_action_right - item_action_left).max(0.0),
                    item_r.height(),
                );
                let item_action_quads = text_ctx.shape_line_ellipsized(
                    &item.action_label,
                    item_action_r,
                    SETTINGS_CARD_HEADER_FONT_SIZE,
                    400,
                    AlignX::Right,
                    AlignY::Middle,
                );
                let item_action_ink = if item_disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_PRIMARY
                };
                emit_glyphs(
                    &item_action_quads,
                    item_action_ink,
                    z + 2,
                    &mut primitives,
                    &mut payloads,
                );
            }
        }
        if let Some(clip_idx) = items_clip_idx {
            for prim in &mut primitives[items_prim_start..] {
                prim.clip_idx = clip_idx;
            }
        }
    } else {
        let mut hidden = surface(
            Rect::new(header_r.origin.x, header_r.max().y, header_r.width(), 1.0),
            0.0,
            Token::NONE,
            z,
        );
        hidden.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, 0.0);
        primitives.push(hidden);
    }

    let focus_visual = (control.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(header_r, desc.corner_radius));

    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z + 1), header_r)
            .with_cursor(CursorKind::Pointer)
            .with_ancestor_hover(true)
    });

    let mut a11y = A11yNode::new(Role::DisclosureTriangle, desc.header.clone(), header_r)
        .with_description(desc.description.clone())
        .with_value(desc.action_label.clone())
        .disabled(disabled);
    a11y.expanded = Some(desc.expanded);
    a11y.focusable = !disabled;
    if !disabled {
        a11y.actions = A11yActions::from_iter([
            A11yAction::Click,
            A11yAction::Focus,
            if desc.expanded {
                A11yAction::Collapse
            } else {
                A11yAction::Expand
            },
        ]);
    }

    let mut out = WidgetOutput {
        primitives,
        payloads,
        clips,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
    .with_surface(outer_chrome);
    if let Some(chrome) = header_chrome {
        out = out.with_surface(chrome);
    }
    if let Some(chrome) = items_chrome {
        out = out.with_surface(chrome);
    }
    if !disabled {
        let focus_node = unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
            .with_activation(unbound_input::ActivationPolicy::Custom)
            .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST);
        if desc.expanded {
            let scope = unbound_input::FocusScope::new(unbound_input::ScopeId::from_raw(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::MODAL);
            out.with_focus_scope(scope, |o| {
                o.push_focus_node(focus_node);
            });
        } else {
            out.push_focus_node(focus_node);
        }
    }
    out
}

fn settings_expander_divider_line(rect: Rect, z: u16) -> GpuPrimitiveInstance {
    let mut prim = instance(
        rect,
        [0.0; 4],
        Token::SETTINGS_CARD_DIVIDER,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Line,
        SubElement::Background,
        z,
    );
    prim.prim_type_and_flags |= u32::from(PrimFlags::NO_AA.bits()) << 16;
    prim
}

#[must_use]
pub fn emit_settings_expander(
    node: u64,
    desc: &SettingsExpanderDesc,
    state: &SettingsExpanderState,
    control: ControlState,
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    let mut placed = desc.clone();
    placed.expanded = state.expanded;
    placed.expand_progress = Some(state.progress);
    shape_and_emit_settings_expander(node, &placed, control, text_ctx)
}

impl UiWidget for SettingsExpanderDesc {
    type State = SettingsExpanderState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction { activation: unbound_input::ActivationPolicy::Button };

    fn intrinsic_size(&self, _text: &mut TextCtx<'_>) -> Vec2 {
        let w = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            SETTINGS_CARD_DEFAULT_WIDTH
        };
        Vec2::new(w, self.total_height())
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
        let header_rect = Rect::new(
            rect.origin.x,
            rect.origin.y,
            rect.width(),
            self.header_height(),
        );
        match event {
            WidgetInputEvent::PointerDown { pos, .. } if header_rect.contains_point(*pos) => {
                state.toggle();
                WidgetReduceOutcome::with_intent(WidgetIntent::Expanded(state.expanded))
            }
            WidgetInputEvent::Command { id, .. } => {
                if state.handle_command(id, false) {
                    WidgetReduceOutcome::with_intent(WidgetIntent::Expanded(state.expanded))
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            WidgetInputEvent::KeyDown(chord) => {
                if ctx.is_key_repeat
                    || chord.ctrl
                    || chord.alt
                    || chord.meta
                    || chord.shift
                {
                    return WidgetReduceOutcome::ignored();
                }
                if chord.key == KeyName::Char(' ') {
                    state.toggle();
                    WidgetReduceOutcome::with_intent(WidgetIntent::Expanded(state.expanded))
                } else {
                    WidgetReduceOutcome::ignored()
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
        text: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut placed = self.clone();
        placed.rect = rect;
        emit_settings_expander(node, &placed, state, control, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SceneCollector, SurfaceContext, SurfaceRole, SurfaceStyle};
    use unbound_text::{GlyphCache, TextEngine};
    use unbound_theme::ThemeKind;

    #[test]
    fn settings_expander_emits_card_surfaces_with_zero_blur_in_acrylic() {
        let desc = SettingsExpanderDesc::new(Rect::new(0.0, 0.0, 360.0, 172.0), "Graphics")
            .expanded(true)
            .with_items(vec![
                SettingsExpanderItem::new("VSync").with_action_label("On"),
                SettingsExpanderItem::new("HDR").with_action_label("Off"),
            ]);
        let mut engine = TextEngine::new();
        let mut cache = GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let out = shape_and_emit_settings_expander(20, &desc, ControlState::default(), &mut text_ctx);
        assert_eq!(out.surfaces.len(), 3);
        assert!(out.surfaces.iter().all(|s| s.role == SurfaceRole::Card));
        assert_eq!(out.surfaces[0].corner_radii, [4.0, 4.0, 4.0, 4.0]);
        let outer_prim = out.surfaces[0].resolve(SurfaceContext::default()).primitives[0];
        let header_prim = out.surfaces[1].resolve(SurfaceContext::default()).primitives[0];
        let body_prim = out.surfaces[2].resolve(SurfaceContext::default()).primitives[0];
        assert_eq!(outer_prim.fill_token_or_uv, u32::from(Token::NONE.raw()));
        assert_eq!(outer_prim.border_token_or_tex, u32::from(Token::CARD_BORDER.raw()));
        assert_ne!(outer_prim.border_width, 0);
        assert_eq!(header_prim.fill_token_or_uv, u32::from(Token::CARD_BG.raw()));
        assert_eq!(header_prim.border_token_or_tex, u32::from(Token::NONE.raw()));
        assert_eq!(header_prim.border_width, 0);
        assert_eq!(
            body_prim.fill_token_or_uv,
            u32::from(Token::EXPANDER_CONTENT_BG.raw())
        );
        assert_eq!(body_prim.border_token_or_tex, u32::from(Token::NONE.raw()));
        assert_eq!(body_prim.border_width, 0);
        let dividers: Vec<_> = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Line)
            .collect();
        assert_eq!(dividers.len(), 2);
        for div in dividers {
            assert_eq!(
                div.fill_token_or_uv,
                u32::from(Token::SETTINGS_CARD_DIVIDER.raw())
            );
            assert_ne!(((div.prim_type_and_flags >> 16) as u16) & PrimFlags::NO_AA.bits(), 0);
            assert_eq!(div.size[1], 1.0);
        }

        let mut collector = SceneCollector::new(0);
        collector.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            corner: unbound_theme::CornerContext::default(),
            supports_backdrop: true,
            resolved_surfaces: None,
        });
        collector.push(20, out);
        assert!(collector.backdrops.is_empty());
        assert_eq!(collector.primitives[0].opacity(), 1.0);

        let locked = desc.with_surface_override(SurfaceOverride::Style(SurfaceStyle::Solid));
        let locked_out =
            shape_and_emit_settings_expander(21, &locked, ControlState::default(), &mut text_ctx);
        let mut locked_col = SceneCollector::new(0);
        locked_col.set_surface_context(SurfaceContext::default().with_supports_backdrop(true));
        locked_col.push(21, locked_out);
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
    fn expander_header_hover_keeps_zero_size_delta_lights_border_and_enables_ancestor_hover() {
        let mut engine = TextEngine::new();
        let mut cache = GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let desc = SettingsExpanderDesc::new(
            Rect::new(0.0, 0.0, 480.0, SETTINGS_EXPANDER_HEADER_HEIGHT),
            "Accent color",
        )
        .with_items(vec![SettingsExpanderItem::new("Windows mode")]);

        let idle = shape_and_emit_settings_expander(10, &desc, ControlState::default(), &mut text_ctx);
        let hovered = shape_and_emit_settings_expander(
            10,
            &desc,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &mut text_ctx,
        );
        let pressed = shape_and_emit_settings_expander(
            10,
            &desc,
            ControlState {
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
            &mut text_ctx,
        );

        let hit = hovered.hit.expect("expander header must emit hit region");
        assert!(hit.receive_ancestor_hover);

        let idle_bg = idle.surfaces[0].resolve(SurfaceContext::default()).primitives[0];
        let hovered_bg = hovered.surfaces[0].resolve(SurfaceContext::default()).primitives[0];
        let pressed_bg = pressed.surfaces[0].resolve(SurfaceContext::default()).primitives[0];

        assert_eq!(idle_bg.size, hovered_bg.size);
        assert_eq!(idle_bg.size, pressed_bg.size);

        assert_eq!(idle_bg.border_token_or_tex, u32::from(Token::CARD_BORDER.raw()));
        assert_eq!(
            hovered_bg.border_token_or_tex,
            u32::from(Token::CARD_BORDER_HOVER.raw())
        );
        assert_eq!(
            pressed_bg.border_token_or_tex,
            u32::from(Token::CARD_BORDER_HOVER.raw())
        );
        assert_eq!(idle.primitives[0].z_and_opacity & 0xFFFF, 0);
        assert_eq!(hovered.primitives[0].z_and_opacity & 0xFFFF, 0);
        assert_eq!(hovered.primitives[1].z_and_opacity & 0xFFFF, 0);
        assert_eq!(pressed.primitives[0].z_and_opacity & 0xFFFF, 0);

        let expected_len = idle.primitives.len();
        for st in all_24_control_states() {
            let out = shape_and_emit_settings_expander(10, &desc, st, &mut text_ctx);
            assert_eq!(out.primitives.len(), expected_len);
        }

        let mut state = SettingsExpanderState::new(false);
        state.set_reduced_motion(true);
        state.toggle();
        assert!(state.expanded);
        assert_eq!(state.progress, 1.0);
        let expanded_idle = emit_settings_expander(10, &desc, &state, ControlState::default(), &mut text_ctx);
        let expanded_hover = emit_settings_expander(
            10,
            &desc,
            &state,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &mut text_ctx,
        );
        assert_eq!(expanded_idle.primitives[0].size, expanded_hover.primitives[0].size);
        assert_eq!(expanded_idle.primitives.len(), expanded_hover.primitives.len());
        let expanded_outer_idle = expanded_idle.surfaces[0].resolve(SurfaceContext::default()).primitives[0];
        let expanded_outer_hover = expanded_hover.surfaces[0].resolve(SurfaceContext::default()).primitives[0];
        let expanded_header_hover = expanded_hover.surfaces[1].resolve(SurfaceContext::default()).primitives[0];
        let expanded_body_hover = expanded_hover.surfaces[2].resolve(SurfaceContext::default()).primitives[0];
        assert_eq!(expanded_outer_idle.size, expanded_outer_hover.size);
        assert_eq!(expanded_outer_idle.fill_token_or_uv, u32::from(Token::NONE.raw()));
        assert_eq!(expanded_outer_hover.fill_token_or_uv, u32::from(Token::NONE.raw()));
        assert_eq!(
            expanded_outer_hover.border_token_or_tex,
            u32::from(Token::CARD_BORDER.raw())
        );
        assert_eq!(
            expanded_header_hover.fill_token_or_uv,
            u32::from(Token::CARD_BG_HOVER.raw())
        );
        assert!(expanded_header_hover.local_pos[1] + expanded_header_hover.size[1] <= desc.header_rect().max().y + 0.01);
        assert_eq!(
            expanded_body_hover.fill_token_or_uv,
            u32::from(Token::EXPANDER_CONTENT_BG.raw())
        );
        assert!(expanded_body_hover.local_pos[1] >= desc.header_rect().max().y - 0.01);

        let expanded_pressed = emit_settings_expander(
            10,
            &desc,
            &state,
            ControlState {
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
            &mut text_ctx,
        );
        let expanded_outer_pressed = expanded_pressed.surfaces[0].resolve(SurfaceContext::default()).primitives[0];
        let expanded_header_pressed = expanded_pressed.surfaces[1].resolve(SurfaceContext::default()).primitives[0];
        let expanded_body_pressed = expanded_pressed.surfaces[2].resolve(SurfaceContext::default()).primitives[0];
        assert_eq!(expanded_outer_pressed.fill_token_or_uv, u32::from(Token::NONE.raw()));
        assert_eq!(
            expanded_outer_pressed.border_token_or_tex,
            u32::from(Token::CARD_BORDER.raw())
        );
        assert_eq!(
            expanded_header_pressed.fill_token_or_uv,
            u32::from(Token::CARD_BG_PRESSED.raw())
        );
        assert_eq!(
            expanded_body_pressed.fill_token_or_uv,
            u32::from(Token::EXPANDER_CONTENT_BG.raw())
        );

        let expanded_expected_len = expanded_idle.primitives.len();
        let expanded_expected_surfaces = expanded_idle.surfaces.len();
        for st in all_24_control_states() {
            let out = emit_settings_expander(10, &desc, &state, st, &mut text_ctx);
            assert_eq!(out.primitives.len(), expanded_expected_len);
            assert_eq!(out.surfaces.len(), expanded_expected_surfaces);
        }
    }

    #[test]
    fn expander_enforces_explicit_icon_slot_59px_child_inset_and_50px_item_height() {
        let iconless = SettingsExpanderDesc::new(
            Rect::new(0.0, 0.0, 1000.0, SETTINGS_EXPANDER_HEADER_HEIGHT),
            "Advanced display",
        )
        .with_icon_policy(SettingsCardIconPolicy::ExplicitlyIconless)
        .expanded(true)
        .with_items(vec![SettingsExpanderItem::new("Refresh rate").with_action_label("120 Hz")]);

        assert!((iconless.header_height() - 68.0).abs() < f32::EPSILON);
        assert!((iconless.text_left_x() - 17.0).abs() < f32::EPSILON);
        assert!((iconless.item_text_left_x() - 59.0).abs() < f32::EPSILON);
        assert!((iconless.items_height() - 50.0).abs() < f32::EPSILON);

        let with_icon = SettingsExpanderDesc::new(
            Rect::new(0.0, 0.0, 1000.0, SETTINGS_EXPANDER_HEADER_HEIGHT),
            "Accent color",
        )
        .with_icon_slot(SettingsIconSlot::fluent(FluentIcon::Settings));
        assert!((with_icon.text_left_x() - 59.0).abs() < f32::EPSILON);
        assert!((with_icon.item_text_left_x() - 59.0).abs() < f32::EPSILON);
    }

    #[test]
    fn settings_expander_chevron_uses_m2_state_morph_and_leading_icon_stays_m0() {
        use unbound_anim::{IconMotionSpec, MotionCategory, MorphTrigger};

        let desc = SettingsExpanderDesc::new(
            Rect::new(0.0, 0.0, 420.0, SETTINGS_EXPANDER_HEADER_HEIGHT),
            "Network",
        )
        .with_icon(FluentIcon::Settings)
        .with_items(vec![SettingsExpanderItem::new("Proxy")]);

        let mut engine = TextEngine::new();
        let mut cache = GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let collapsed = emit_settings_expander(
            1,
            &desc,
            &SettingsExpanderState::new(false),
            ControlState::default(),
            &mut text_ctx,
        );
        let expanded = emit_settings_expander(
            1,
            &desc,
            &SettingsExpanderState::new(true),
            ControlState::default(),
            &mut text_ctx,
        );
        let disabled = emit_settings_expander(
            1,
            &desc,
            &SettingsExpanderState::new(true),
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &mut text_ctx,
        );

        assert_eq!(collapsed.icons.len(), 2);
        assert_eq!(expanded.icons.len(), 2);
        assert!(collapsed.icons[0]
            .motion_slot
            .is_none_or(|b| b.slot.is_silent()));
        assert!(expanded.icons[0]
            .motion_slot
            .is_none_or(|b| b.slot.is_silent()));

        assert_eq!(
            collapsed.icons[1].source,
            IconSource::fluent(FluentIcon::ChevronDown)
        );
        assert_eq!(
            expanded.icons[1].source,
            IconSource::fluent(FluentIcon::ChevronDown)
        );
        let b_collapsed = collapsed.icons[1].motion_slot.expect("chevron binding");
        let b_expanded = expanded.icons[1].motion_slot.expect("chevron binding");
        assert_eq!(b_collapsed.max_tier(), IconMotionTier::M2);
        assert_eq!(
            b_collapsed.spring_profile,
            Some(unbound_anim::IconSpringProfile::SpatialStandard)
        );
        assert_eq!(b_collapsed.state_target, Some(0.0));
        assert_eq!(b_expanded.state_target, Some(1.0));
        assert!(matches!(
            b_collapsed.spec,
            IconMotionSpec::StateMorph {
                category: MotionCategory::Movement,
                trigger: MorphTrigger::StateChange,
                ..
            }
        ));

        let b_disabled = disabled.icons[1].motion_slot.expect("disabled chevron binding");
        assert!(b_disabled.slot.is_silent());
        assert_eq!(b_disabled.max_tier(), IconMotionTier::M0);
    }
}
