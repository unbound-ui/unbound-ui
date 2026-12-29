use unbound_gpu::GpuPrimitiveInstance;
use unbound_icons::FluentIcon;
use unbound_input::{
    ActivationPolicy, DEBUG_LAYER, FocusId, FocusNode, FocusScope, HitRegion, RovingActivation,
    RovingOrientation, RovingPolicy, ScopeId, TabNavigationMode,
};
use unbound_math::Rect;
use unbound_text::SpanColor;
use unbound_theme::Token;
use unbound_widgets::badge::{BadgeDesc, BadgeVariant, emit_badge};
use unbound_widgets::button::{ButtonDesc, ButtonVariant, emit_button_with_tokens};
use unbound_widgets::ergonomics::{AlignX, AlignY, TextCtx};
use unbound_widgets::primitive::{glyphs as emit_glyphs, surface, surface_colored};
use unbound_widgets::scroll::{ScrollPersistence, ScrollState, ScrollableArea};
use unbound_widgets::slider::{Orientation, SliderDesc, SliderTokens, emit_slider};
use unbound_widgets::surface_chrome::{OverlayElevationTier, SurfaceChrome, SurfaceContext};
use unbound_widgets::{ControlState, FocusVisualSpec, PointerPhase, WidgetOutput};

use crate::ExplodedZBand;
use crate::widget_adapter::{
    FocusPayload, ellipsize_text_line, measure_text_line, shape_text_line,
};

pub const EXPLODED_HUD_KEY_BASE: u64 = 0xDEAD_7002_0000_0000;
pub const EXPLODED_HUD_KEY_MASK: u64 = 0xFFFF_FFFF_0000_0000;
pub const EXPLODED_HUD_Z_BASE: u16 = 65_150;
pub const EXPLODED_HUD_Z_MAX: u16 = 65_199;
pub const EXPLODED_HUD_TOP_HEIGHT: f32 = 32.0;
pub const EXPLODED_HUD_BOTTOM_HEIGHT: f32 = 28.0;
pub const EXPLODED_HUD_NARROW_BREAKPOINT: f32 = 720.0;
pub const EXPLODED_Z_SPACING_MIN: f32 = 0.0;
pub const EXPLODED_Z_SPACING_MAX: f32 = 96.0;
pub const EXPLODED_Z_SPACING_STEP: f32 = 1.0;
pub const EXPLODED_Z_SPACING_FINE_STEP: f32 = 0.5;

const HUD_EDGE_INSET: f32 = 8.0;
const HUD_GROUP_GAP: f32 = 4.0;
const HUD_SECTION_GAP: f32 = 8.0;
const HUD_TOP_CTRL_H: f32 = 24.0;
const HUD_BOTTOM_CTRL_H: f32 = 22.0;
const HUD_MENU_WIDTH: f32 = 228.0;
const HUD_MENU_ROW_H: f32 = 26.0;
const HUD_MENU_PAD: f32 = 6.0;

const KEY_TOP_CAPSULE_BG: u64 = 0x0001;
const KEY_BOTTOM_CAPSULE_BG: u64 = 0x0002;
const KEY_Z_SPACING_SLIDER: u64 = 0x0003;
const KEY_TOGGLE_PROJECTION: u64 = 0x0004;
const KEY_PRESET_ISO: u64 = 0x0005;
const KEY_PRESET_TOP: u64 = 0x0006;
const KEY_PRESET_SIDE: u64 = 0x0007;
const KEY_RESET: u64 = 0x0008;
const KEY_CLOSE: u64 = 0x0009;
const KEY_TOGGLE_PICK: u64 = 0x000A;
const KEY_TOGGLE_LOCK_CAMERA: u64 = 0x000B;
const KEY_TOGGLE_GROUPING: u64 = 0x000C;
const KEY_TOGGLE_FREEZE: u64 = 0x000D;
const KEY_TOGGLE_FILTER_MENU: u64 = 0x000E;
const KEY_TOGGLE_OVERFLOW_MENU: u64 = 0x000F;
const KEY_FILTER_MENU_BG: u64 = 0x0010;
const KEY_OVERFLOW_MENU_BG: u64 = 0x0011;
const KEY_TOGGLE_SOLO: u64 = 0x0012;
const KEY_LAYER_MIN_DEC: u64 = 0x0013;
const KEY_LAYER_MIN_INC: u64 = 0x0014;
const KEY_LAYER_MAX_DEC: u64 = 0x0015;
const KEY_LAYER_MAX_INC: u64 = 0x0016;
const KEY_TOGGLE_LAYER_WIREFRAME: u64 = 0x0017;
const KEY_TOGGLE_HIDE_SHADOWS: u64 = 0x0018;
const KEY_TOGGLE_FREEZE_VIEWPORT: u64 = 0x0019;
const KEY_FILTER_MENU_SCROLL: u64 = 0x001A;
const KEY_OVERFLOW_MENU_SCROLL: u64 = 0x001B;
const KEY_TOGGLE_MERGE_BACKGROUNDS: u64 = 0x001C;
const KEY_LAYER_ROW_BASE: u64 = 0x0200;
const KEY_LAYER_ROW_STRIDE: u64 = 2;

pub const EXPLODED_HUD_FOCUS_SCOPE_ID: ScopeId = ScopeId::from_raw(EXPLODED_HUD_KEY_BASE | 0x0100);
pub const EXPLODED_HUD_TOP_SCOPE_ID: ScopeId = ScopeId::from_raw(EXPLODED_HUD_KEY_BASE | 0x0101);
pub const EXPLODED_HUD_BOTTOM_SCOPE_ID: ScopeId = ScopeId::from_raw(EXPLODED_HUD_KEY_BASE | 0x0102);
pub const EXPLODED_HUD_FILTER_MENU_SCOPE_ID: ScopeId =
    ScopeId::from_raw(EXPLODED_HUD_KEY_BASE | 0x0103);
pub const EXPLODED_HUD_OVERFLOW_MENU_SCOPE_ID: ScopeId =
    ScopeId::from_raw(EXPLODED_HUD_KEY_BASE | 0x0104);
pub const EXPLODED_VIEWPORT_FOCUS_ID: FocusId = FocusId::new(EXPLODED_HUD_KEY_BASE | 0x0105);

#[inline]
#[must_use]
pub const fn is_exploded_hud_key(key: u64) -> bool {
    (key & EXPLODED_HUD_KEY_MASK) == EXPLODED_HUD_KEY_BASE
}

#[inline]
#[must_use]
pub const fn is_exploded_hud_focus_id(id: FocusId) -> bool {
    is_exploded_hud_key(id.raw())
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ExplodedHudControl {
    TopCapsuleBg,
    BottomCapsuleBg,
    ZSpacingSlider,
    ToggleProjection,
    PresetIso,
    PresetTop,
    PresetSide,
    Reset,
    Close,
    TogglePick,
    ToggleLockCamera,
    ToggleGrouping,
    ToggleFreeze,
    ToggleFilterMenu,
    ToggleOverflowMenu,
    FilterMenuBg,
    OverflowMenuBg,
    ToggleSolo,
    LayerMinDec,
    LayerMinInc,
    LayerMaxDec,
    LayerMaxInc,
    ToggleLayerWireframe,
    ToggleHideShadows,
    ToggleFreezeViewport,
    FilterMenuScroll,
    OverflowMenuScroll,
    ToggleMergeBackgrounds,
    ToggleLayerVisibility(u16),
    SoloLayer(u16),
}

impl ExplodedHudControl {
    #[inline]
    #[must_use]
    pub const fn key(self) -> u64 {
        let suffix = match self {
            Self::TopCapsuleBg => KEY_TOP_CAPSULE_BG,
            Self::BottomCapsuleBg => KEY_BOTTOM_CAPSULE_BG,
            Self::ZSpacingSlider => KEY_Z_SPACING_SLIDER,
            Self::ToggleProjection => KEY_TOGGLE_PROJECTION,
            Self::PresetIso => KEY_PRESET_ISO,
            Self::PresetTop => KEY_PRESET_TOP,
            Self::PresetSide => KEY_PRESET_SIDE,
            Self::Reset => KEY_RESET,
            Self::Close => KEY_CLOSE,
            Self::TogglePick => KEY_TOGGLE_PICK,
            Self::ToggleLockCamera => KEY_TOGGLE_LOCK_CAMERA,
            Self::ToggleGrouping => KEY_TOGGLE_GROUPING,
            Self::ToggleFreeze => KEY_TOGGLE_FREEZE,
            Self::ToggleFilterMenu => KEY_TOGGLE_FILTER_MENU,
            Self::ToggleOverflowMenu => KEY_TOGGLE_OVERFLOW_MENU,
            Self::FilterMenuBg => KEY_FILTER_MENU_BG,
            Self::OverflowMenuBg => KEY_OVERFLOW_MENU_BG,
            Self::ToggleSolo => KEY_TOGGLE_SOLO,
            Self::LayerMinDec => KEY_LAYER_MIN_DEC,
            Self::LayerMinInc => KEY_LAYER_MIN_INC,
            Self::LayerMaxDec => KEY_LAYER_MAX_DEC,
            Self::LayerMaxInc => KEY_LAYER_MAX_INC,
            Self::ToggleLayerWireframe => KEY_TOGGLE_LAYER_WIREFRAME,
            Self::ToggleHideShadows => KEY_TOGGLE_HIDE_SHADOWS,
            Self::ToggleFreezeViewport => KEY_TOGGLE_FREEZE_VIEWPORT,
            Self::FilterMenuScroll => KEY_FILTER_MENU_SCROLL,
            Self::OverflowMenuScroll => KEY_OVERFLOW_MENU_SCROLL,
            Self::ToggleMergeBackgrounds => KEY_TOGGLE_MERGE_BACKGROUNDS,
            Self::ToggleLayerVisibility(layer) => {
                KEY_LAYER_ROW_BASE | ((layer as u64) * KEY_LAYER_ROW_STRIDE)
            }
            Self::SoloLayer(layer) => {
                KEY_LAYER_ROW_BASE | ((layer as u64) * KEY_LAYER_ROW_STRIDE + 1)
            }
        };
        EXPLODED_HUD_KEY_BASE | suffix
    }

    #[inline]
    #[must_use]
    pub const fn is_interactive(self) -> bool {
        !matches!(
            self,
            Self::TopCapsuleBg
                | Self::BottomCapsuleBg
                | Self::FilterMenuBg
                | Self::OverflowMenuBg
                | Self::FilterMenuScroll
                | Self::OverflowMenuScroll
        )
    }

    #[inline]
    #[must_use]
    pub const fn activation_policy(self) -> ActivationPolicy {
        match self {
            Self::TopCapsuleBg
            | Self::BottomCapsuleBg
            | Self::FilterMenuBg
            | Self::OverflowMenuBg
            | Self::FilterMenuScroll
            | Self::OverflowMenuScroll => ActivationPolicy::None,
            Self::ZSpacingSlider => ActivationPolicy::Custom,
            Self::ToggleProjection
            | Self::TogglePick
            | Self::ToggleLockCamera
            | Self::ToggleGrouping
            | Self::ToggleFreeze
            | Self::ToggleSolo
            | Self::ToggleLayerWireframe
            | Self::ToggleHideShadows
            | Self::ToggleFreezeViewport
            | Self::ToggleMergeBackgrounds
            | Self::ToggleLayerVisibility(_) => ActivationPolicy::Toggle,
            Self::PresetIso
            | Self::PresetTop
            | Self::PresetSide
            | Self::Reset
            | Self::Close
            | Self::ToggleFilterMenu
            | Self::ToggleOverflowMenu
            | Self::LayerMinDec
            | Self::LayerMinInc
            | Self::LayerMaxDec
            | Self::LayerMaxInc
            | Self::SoloLayer(_) => ActivationPolicy::Button,
        }
    }
}

#[must_use]
pub const fn decode_exploded_hud_key(key: u64) -> Option<ExplodedHudControl> {
    if !is_exploded_hud_key(key) {
        return None;
    }
    let suffix = key & 0xFFFF_FFFF;
    if suffix >= KEY_LAYER_ROW_BASE {
        let row = suffix - KEY_LAYER_ROW_BASE;
        let layer = row / KEY_LAYER_ROW_STRIDE;
        if layer > u16::MAX as u64 {
            return None;
        }
        return if row % KEY_LAYER_ROW_STRIDE == 1 {
            Some(ExplodedHudControl::SoloLayer(layer as u16))
        } else {
            Some(ExplodedHudControl::ToggleLayerVisibility(layer as u16))
        };
    }
    match suffix {
        KEY_TOP_CAPSULE_BG => Some(ExplodedHudControl::TopCapsuleBg),
        KEY_BOTTOM_CAPSULE_BG => Some(ExplodedHudControl::BottomCapsuleBg),
        KEY_Z_SPACING_SLIDER => Some(ExplodedHudControl::ZSpacingSlider),
        KEY_TOGGLE_PROJECTION => Some(ExplodedHudControl::ToggleProjection),
        KEY_PRESET_ISO => Some(ExplodedHudControl::PresetIso),
        KEY_PRESET_TOP => Some(ExplodedHudControl::PresetTop),
        KEY_PRESET_SIDE => Some(ExplodedHudControl::PresetSide),
        KEY_RESET => Some(ExplodedHudControl::Reset),
        KEY_CLOSE => Some(ExplodedHudControl::Close),
        KEY_TOGGLE_PICK => Some(ExplodedHudControl::TogglePick),
        KEY_TOGGLE_LOCK_CAMERA => Some(ExplodedHudControl::ToggleLockCamera),
        KEY_TOGGLE_GROUPING => Some(ExplodedHudControl::ToggleGrouping),
        KEY_TOGGLE_FREEZE => Some(ExplodedHudControl::ToggleFreeze),
        KEY_TOGGLE_FILTER_MENU => Some(ExplodedHudControl::ToggleFilterMenu),
        KEY_TOGGLE_OVERFLOW_MENU => Some(ExplodedHudControl::ToggleOverflowMenu),
        KEY_FILTER_MENU_BG => Some(ExplodedHudControl::FilterMenuBg),
        KEY_OVERFLOW_MENU_BG => Some(ExplodedHudControl::OverflowMenuBg),
        KEY_TOGGLE_SOLO => Some(ExplodedHudControl::ToggleSolo),
        KEY_LAYER_MIN_DEC => Some(ExplodedHudControl::LayerMinDec),
        KEY_LAYER_MIN_INC => Some(ExplodedHudControl::LayerMinInc),
        KEY_LAYER_MAX_DEC => Some(ExplodedHudControl::LayerMaxDec),
        KEY_LAYER_MAX_INC => Some(ExplodedHudControl::LayerMaxInc),
        KEY_TOGGLE_LAYER_WIREFRAME => Some(ExplodedHudControl::ToggleLayerWireframe),
        KEY_TOGGLE_HIDE_SHADOWS => Some(ExplodedHudControl::ToggleHideShadows),
        KEY_TOGGLE_FREEZE_VIEWPORT => Some(ExplodedHudControl::ToggleFreezeViewport),
        KEY_FILTER_MENU_SCROLL => Some(ExplodedHudControl::FilterMenuScroll),
        KEY_OVERFLOW_MENU_SCROLL => Some(ExplodedHudControl::OverflowMenuScroll),
        KEY_TOGGLE_MERGE_BACKGROUNDS => Some(ExplodedHudControl::ToggleMergeBackgrounds),
        _ => None,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExplodedHudLayerRow {
    pub layer: u16,
    pub label: String,
    pub z_band: ExplodedZBand,
    pub tree_depth: u16,
    pub primitive_count: u32,
    pub hidden: bool,
    pub background_only: bool,
    pub redundant_background: bool,
    pub color_rgba: [u8; 4],
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ExplodedProjectionMode {
    #[default]
    Perspective,
    Orthographic,
}

impl ExplodedProjectionMode {
    #[inline]
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Perspective => "Persp",
            Self::Orthographic => "Ortho",
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ExplodedCameraPreset {
    #[default]
    Iso,
    Top,
    Side,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ExplodedGroupingMode {
    #[default]
    TreeDepth,
    ZBandOnly,
}

impl ExplodedGroupingMode {
    #[inline]
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::TreeDepth => "Tree",
            Self::ZBandOnly => "ZBand",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ExplodedHudState {
    pub layer_count: u16,
    pub z_spacing: f32,
    pub projection: ExplodedProjectionMode,
    pub active_preset: Option<ExplodedCameraPreset>,
    pub pick_mode: bool,
    pub lock_camera: bool,
    pub grouping: ExplodedGroupingMode,
    pub frozen: bool,
    pub solo_layer: Option<u16>,
    pub visible_layer_min: u16,
    pub visible_layer_max: u16,
    pub layer_wireframe: bool,
    pub hide_shadows: bool,
    pub freeze_custom_viewports: bool,
    pub filter_menu_open: bool,
    pub merge_backgrounds: bool,
    pub layers: Vec<ExplodedHudLayerRow>,
    pub hidden_layer_count: u16,
    pub overflow_menu_open: bool,
    pub hovered_key: Option<u64>,
    pub pressed_key: Option<u64>,
    pub focused_key: Option<u64>,
    pub focus_visible: bool,
    pub filter_menu_scroll: ScrollState,
    pub overflow_menu_scroll: ScrollState,
}

impl ExplodedHudState {
    pub const FILTER_MENU_SCROLL_PERSISTENCE: ScrollPersistence = ScrollPersistence::Ephemeral;
    pub const OVERFLOW_MENU_SCROLL_PERSISTENCE: ScrollPersistence = ScrollPersistence::Ephemeral;
}

impl Default for ExplodedHudState {
    fn default() -> Self {
        Self {
            layer_count: 1,
            z_spacing: 24.0,
            projection: ExplodedProjectionMode::Perspective,
            active_preset: Some(ExplodedCameraPreset::Iso),
            pick_mode: false,
            lock_camera: false,
            grouping: ExplodedGroupingMode::TreeDepth,
            frozen: false,
            solo_layer: None,
            visible_layer_min: 0,
            visible_layer_max: u16::MAX,
            layer_wireframe: false,
            hide_shadows: false,
            freeze_custom_viewports: false,
            filter_menu_open: false,
            merge_backgrounds: true,
            layers: Vec::new(),
            hidden_layer_count: 0,
            overflow_menu_open: false,
            hovered_key: None,
            pressed_key: None,
            focused_key: None,
            focus_visible: false,
            filter_menu_scroll: ScrollState::default(),
            overflow_menu_scroll: ScrollState::default(),
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct ExplodedHudLayout {
    pub top_capsule_rect: Rect,
    pub bottom_capsule_rect: Rect,
    pub z_slider_track_rect: Rect,
    pub filter_menu_rect: Option<Rect>,
    pub overflow_menu_rect: Option<Rect>,
    pub is_narrow: bool,
    pub show_hint: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ExplodedHudOutput {
    pub output: WidgetOutput,
    pub layout: ExplodedHudLayout,
    pub focus_payload: FocusPayload,
}

#[must_use]
pub fn exploded_filter_menu_controls(state: &ExplodedHudState) -> Vec<ExplodedHudControl> {
    let mut items = Vec::with_capacity(9 + state.layers.len() * 2);
    items.extend_from_slice(&[
        ExplodedHudControl::ToggleSolo,
        ExplodedHudControl::LayerMinDec,
        ExplodedHudControl::LayerMinInc,
        ExplodedHudControl::LayerMaxDec,
        ExplodedHudControl::LayerMaxInc,
        ExplodedHudControl::ToggleLayerWireframe,
        ExplodedHudControl::ToggleHideShadows,
        ExplodedHudControl::ToggleFreezeViewport,
        ExplodedHudControl::ToggleMergeBackgrounds,
    ]);
    for row in &state.layers {
        items.push(ExplodedHudControl::ToggleLayerVisibility(row.layer));
        items.push(ExplodedHudControl::SoloLayer(row.layer));
    }
    items
}

#[must_use]
pub const fn exploded_overflow_menu_controls() -> [ExplodedHudControl; 6] {
    [
        ExplodedHudControl::ToggleProjection,
        ExplodedHudControl::PresetIso,
        ExplodedHudControl::PresetTop,
        ExplodedHudControl::PresetSide,
        ExplodedHudControl::ToggleGrouping,
        ExplodedHudControl::ToggleFreeze,
    ]
}

#[must_use]
pub fn z_spacing_from_slider_x(track_rect: Rect, pointer_x: f32, fine_step: bool) -> f32 {
    if track_rect.size.x <= 1e-3 || !pointer_x.is_finite() {
        return EXPLODED_Z_SPACING_MIN;
    }
    let t = ((pointer_x - track_rect.origin.x) / track_rect.size.x).clamp(0.0, 1.0);
    let raw = EXPLODED_Z_SPACING_MIN + t * (EXPLODED_Z_SPACING_MAX - EXPLODED_Z_SPACING_MIN);
    let step = if fine_step {
        EXPLODED_Z_SPACING_FINE_STEP
    } else {
        EXPLODED_Z_SPACING_STEP
    };
    let snapped = (raw / step).round() * step;
    snapped.clamp(EXPLODED_Z_SPACING_MIN, EXPLODED_Z_SPACING_MAX)
}

#[must_use]
pub fn emit_exploded_hud(host_content_vp: Rect, state: &ExplodedHudState) -> ExplodedHudOutput {
    emit_exploded_hud_inner(
        host_content_vp,
        state,
        None,
        SurfaceContext::default().with_supports_backdrop(false),
    )
}

#[must_use]
pub fn emit_exploded_hud_with_surface_context(
    host_content_vp: Rect,
    state: &ExplodedHudState,
    surface_ctx: SurfaceContext,
) -> ExplodedHudOutput {
    emit_exploded_hud_inner(
        host_content_vp,
        state,
        None,
        surface_ctx.with_supports_backdrop(false),
    )
}

#[must_use]
pub fn emit_exploded_hud_with_text_ctx(
    host_content_vp: Rect,
    state: &ExplodedHudState,
    text_ctx: &mut TextCtx<'_>,
    surface_ctx: SurfaceContext,
) -> ExplodedHudOutput {
    emit_exploded_hud_inner(
        host_content_vp,
        state,
        Some(text_ctx),
        surface_ctx.with_supports_backdrop(false),
    )
}

fn emit_hud_overlay_surface(
    out: &mut WidgetOutput,
    node: u64,
    rect: Rect,
    radius: f32,
    tier: OverlayElevationTier,
    z: u16,
    surface_ctx: SurfaceContext,
) {
    let resolved = SurfaceChrome::overlay(rect, z)
        .with_node(node)
        .with_radius(radius)
        .with_elevation(tier)
        .resolve(surface_ctx.with_supports_backdrop(false));
    debug_assert!(resolved.backdrop.is_none());
    out.primitives.extend(resolved.primitives);
}

#[inline]
const fn map_hud_z(z_base: u16, raw_z: u16, raw_min_z: u16) -> u16 {
    let base = if z_base < EXPLODED_HUD_Z_BASE {
        EXPLODED_HUD_Z_BASE
    } else if z_base > EXPLODED_HUD_Z_MAX {
        EXPLODED_HUD_Z_MAX
    } else {
        z_base
    };
    let mapped = base.saturating_add(raw_z.saturating_sub(raw_min_z));
    if mapped > EXPLODED_HUD_Z_MAX {
        EXPLODED_HUD_Z_MAX
    } else {
        mapped
    }
}

fn merge_hud_child(
    target: &mut WidgetOutput,
    focus_payload: &mut FocusPayload,
    mut child: WidgetOutput,
    z_base: u16,
    clip_rect: Option<Rect>,
) {
    let primary_focus_id = child
        .hit
        .as_ref()
        .map(|h| FocusId::new(h.node))
        .or_else(|| {
            child.focus_emits.iter().find_map(|emit| match *emit {
                unbound_widgets::FocusEmit::Node(node) => Some(node.id),
                _ => None,
            })
        })
        .or_else(|| child.sub_hits.first().map(|h| FocusId::new(h.node)));
    focus_payload
        .focus_emits
        .extend(child.focus_emits.drain(..));
    if let Some(spec) = child.focus_visual.take()
        && let Some(fid) = primary_focus_id
    {
        focus_payload.push_visual(fid, spec, clip_rect);
    }

    let raw_min_z = child
        .primitives
        .iter()
        .map(GpuPrimitiveInstance::depth_u16)
        .chain(child.icons.iter().map(|cmd| cmd.options.z))
        .chain(
            child
                .hit
                .iter()
                .chain(child.sub_hits.iter())
                .map(|h| u16::try_from(h.z).unwrap_or(u16::MAX)),
        )
        .min()
        .unwrap_or(0);

    let payload_offset = u32::try_from(target.payloads.len()).unwrap_or(u32::MAX);
    target.payloads.extend(child.payloads);

    for mut prim in child.primitives {
        if payload_offset != 0 && WidgetOutput::primitive_uses_payload(&prim) {
            prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_offset);
        }
        let mapped_z = map_hud_z(z_base, prim.depth_u16(), raw_min_z);
        prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(mapped_z, prim.opacity());
        target.primitives.push(prim);
    }

    for mut icon_cmd in child.icons {
        icon_cmd.options.z = map_hud_z(z_base, icon_cmd.options.z, raw_min_z);
        target.icons.push(icon_cmd);
    }

    if let Some(mut hit) = child.hit {
        hit.layer = DEBUG_LAYER;
        let hz = u16::try_from(hit.z).unwrap_or(u16::MAX);
        hit.z = u32::from(map_hud_z(z_base, hz, raw_min_z));
        target.sub_hits.push(hit);
    }
    for mut hit in child.sub_hits {
        hit.layer = DEBUG_LAYER;
        let hz = u16::try_from(hit.z).unwrap_or(u16::MAX);
        hit.z = u32::from(map_hud_z(z_base, hz, raw_min_z));
        target.sub_hits.push(hit);
    }
    for mut area in child.scroll_areas {
        area.layer = DEBUG_LAYER;
        area.persistence = ScrollPersistence::Ephemeral;
        target.scroll_areas.push(area);
    }
}

fn control_state_for(state: &ExplodedHudState, control: ExplodedHudControl) -> ControlState {
    let key = control.key();
    let phase = if state.pressed_key == Some(key) {
        PointerPhase::Pressed
    } else if state.hovered_key == Some(key) {
        PointerPhase::Hovered
    } else {
        PointerPhase::Idle
    };
    let focused = state.focused_key == Some(key);
    ControlState {
        phase,
        focused,
        focus_visible: focused && state.focus_visible,
        ..ControlState::default()
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_hud_pill_button(
    out: &mut WidgetOutput,
    focus_payload: &mut FocusPayload,
    text_ctx: &mut Option<&mut TextCtx<'_>>,
    control: ExplodedHudControl,
    rect: Rect,
    label: &str,
    icon: Option<FluentIcon>,
    active: bool,
    state: &ExplodedHudState,
    z_base: u16,
    clip_rect: Option<Rect>,
) {
    let mut desc = ButtonDesc::new(rect, label)
        .with_radius(6.0)
        .with_font_size(11.0);
    if let Some(ic) = icon {
        desc = desc.with_shell_icon(ic).with_icon_size(12.0);
    }
    let mut tokens = if active {
        ButtonVariant::Primary.tokens()
    } else {
        ButtonVariant::Subtle.tokens()
    };
    if active {
        tokens.fill = Token::PRIMARY_SOFT;
        tokens.fill_hover = Token::PRIMARY;
        tokens.fill_pressed = Token::PRIMARY_PRESSED;
        tokens.border = Token::PRIMARY;
        tokens.label = Token::TEXT_PRIMARY;
    } else {
        tokens.label = Token::TEXT_PRIMARY;
    }
    let mut glyphs = if label.is_empty() {
        Vec::new()
    } else {
        shape_text_line(
            text_ctx.as_deref_mut(),
            label,
            rect,
            11.0,
            if active { 600 } else { 500 },
            AlignX::Center,
            AlignY::Middle,
        )
    };
    let mut child = emit_button_with_tokens(
        control.key(),
        &desc,
        control_state_for(state, control),
        tokens,
        &mut glyphs,
    );
    let fid = FocusId::new(control.key());
    let activation = control.activation_policy();
    let mut updated_node = false;
    for emit in &mut child.focus_emits {
        if let unbound_widgets::FocusEmit::Node(node) = emit
            && node.id == fid
        {
            node.activation = activation;
            updated_node = true;
        }
    }
    if !updated_node && control.is_interactive() {
        child.push_focus_node(FocusNode::new(fid).with_activation(activation));
    }
    merge_hud_child(out, focus_payload, child, z_base, clip_rect);
    if control.is_interactive() {
        focus_payload.push_visual(fid, FocusVisualSpec::standard(rect, 6.0), clip_rect);
    }
}

fn emit_hud_divider(out: &mut WidgetOutput, x: f32, y: f32, height: f32, z: u16) {
    out.primitives.push(surface(
        Rect::new(x, y, 1.0, height.max(1.0)),
        0.0,
        Token::DIVIDER,
        z,
    ));
}

fn emit_exploded_hud_inner(
    host_content_vp: Rect,
    state: &ExplodedHudState,
    mut text_ctx: Option<&mut TextCtx<'_>>,
    surface_ctx: SurfaceContext,
) -> ExplodedHudOutput {
    let mut out = WidgetOutput::default();
    let mut layout = ExplodedHudLayout::default();
    let mut focus_payload = FocusPayload::new();

    if host_content_vp.size.x < 120.0 || host_content_vp.size.y < 80.0 {
        return ExplodedHudOutput {
            output: out,
            layout,
            focus_payload,
        };
    }

    focus_payload.begin_scope(FocusScope::new(EXPLODED_HUD_FOCUS_SCOPE_ID).with_landmark(true));

    let is_narrow = host_content_vp.size.x < EXPLODED_HUD_NARROW_BREAKPOINT;
    layout.is_narrow = is_narrow;
    let max_capsule_w = (host_content_vp.size.x - HUD_EDGE_INSET * 2.0).max(100.0);

    let mode_badge_text = format!("3D · {}L", state.layer_count.max(1));
    let mode_badge_w = (measure_text_line(text_ctx.as_deref_mut(), &mode_badge_text, 11.0, 600).x
        + 14.0)
        .clamp(54.0, 88.0);
    let frozen_badge_w = if state.frozen { 58.0 } else { 0.0 };
    let z_readout_text = format!(
        "{:.1}px",
        state
            .z_spacing
            .clamp(EXPLODED_Z_SPACING_MIN, EXPLODED_Z_SPACING_MAX)
    );
    let z_readout_w = 40.0;
    let slider_w = if is_narrow { 76.0 } else { 112.0 };
    let proj_w = 48.0;
    let iso_w = 34.0;
    let top_w = 36.0;
    let side_w = 38.0;
    let reset_w = 46.0;
    let close_w = HUD_TOP_CTRL_H;

    let mut top_content_w = HUD_SECTION_GAP * 2.0
        + mode_badge_w
        + if state.frozen {
            HUD_GROUP_GAP + frozen_badge_w
        } else {
            0.0
        }
        + HUD_SECTION_GAP
        + 1.0
        + HUD_SECTION_GAP
        + slider_w
        + HUD_GROUP_GAP
        + z_readout_w
        + HUD_SECTION_GAP
        + 1.0
        + HUD_SECTION_GAP
        + reset_w
        + HUD_GROUP_GAP
        + close_w;

    if !is_narrow {
        top_content_w += proj_w
            + HUD_SECTION_GAP
            + 1.0
            + HUD_SECTION_GAP
            + iso_w
            + HUD_GROUP_GAP
            + top_w
            + HUD_GROUP_GAP
            + side_w
            + HUD_SECTION_GAP
            + 1.0
            + HUD_SECTION_GAP;
    }

    let top_w_final = top_content_w.min(max_capsule_w);
    let top_x = host_content_vp.origin.x + (host_content_vp.size.x - top_w_final) * 0.5;
    let top_y = host_content_vp.origin.y + HUD_EDGE_INSET;
    let top_rect = Rect::new(top_x, top_y, top_w_final, EXPLODED_HUD_TOP_HEIGHT);
    layout.top_capsule_rect = top_rect;

    emit_hud_overlay_surface(
        &mut out,
        ExplodedHudControl::TopCapsuleBg.key(),
        top_rect,
        16.0,
        OverlayElevationTier::Island,
        EXPLODED_HUD_Z_BASE,
        surface_ctx,
    );
    out.sub_hits.push(HitRegion::new(
        ExplodedHudControl::TopCapsuleBg.key(),
        DEBUG_LAYER,
        u32::from(EXPLODED_HUD_Z_BASE),
        top_rect,
    ));

    let ctrl_y = top_rect.origin.y + (EXPLODED_HUD_TOP_HEIGHT - HUD_TOP_CTRL_H) * 0.5;
    let div_y = top_rect.origin.y + 7.0;
    let div_h = EXPLODED_HUD_TOP_HEIGHT - 14.0;
    let mut cx = top_rect.origin.x + HUD_SECTION_GAP;
    let top_right_limit = top_rect.max().x - HUD_SECTION_GAP;

    let mode_rect = Rect::new(cx, ctrl_y + 2.0, mode_badge_w, 20.0);
    let mode_glyphs = shape_text_line(
        text_ctx.as_deref_mut(),
        &mode_badge_text,
        mode_rect,
        10.5,
        600,
        AlignX::Center,
        AlignY::Middle,
    );
    let mode_badge = emit_badge(
        &BadgeDesc::new(mode_rect, &mode_badge_text).variant(BadgeVariant::Primary),
        &mode_glyphs,
    );
    merge_hud_child(
        &mut out,
        &mut focus_payload,
        mode_badge,
        EXPLODED_HUD_Z_BASE + 2,
        None,
    );
    cx += mode_badge_w;

    if state.frozen {
        cx += HUD_GROUP_GAP;
        let frozen_rect = Rect::new(cx, ctrl_y + 2.0, frozen_badge_w, 20.0);
        let frozen_glyphs = shape_text_line(
            text_ctx.as_deref_mut(),
            "FROZEN",
            frozen_rect,
            10.0,
            700,
            AlignX::Center,
            AlignY::Middle,
        );
        let frozen_badge = emit_badge(
            &BadgeDesc::new(frozen_rect, "FROZEN").variant(BadgeVariant::Warning),
            &frozen_glyphs,
        );
        merge_hud_child(
            &mut out,
            &mut focus_payload,
            frozen_badge,
            EXPLODED_HUD_Z_BASE + 2,
            None,
        );
        cx += frozen_badge_w;
    }

    cx += HUD_SECTION_GAP;
    emit_hud_divider(&mut out, cx, div_y, div_h, EXPLODED_HUD_Z_BASE + 1);
    cx += 1.0 + HUD_SECTION_GAP;

    focus_payload.begin_scope(
        FocusScope::new(EXPLODED_HUD_TOP_SCOPE_ID)
            .with_navigation(TabNavigationMode::Once)
            .with_roving(RovingPolicy::Linear {
                orientation: RovingOrientation::Horizontal,
                wrap: true,
                activation: RovingActivation::ManualActivate,
            }),
    );

    let slider_rect = Rect::new(cx, ctrl_y, slider_w, HUD_TOP_CTRL_H);
    let slider_desc = SliderDesc {
        rect: slider_rect,
        label: "Z Spacing".to_owned(),
        accessible_name: None,
        value: state
            .z_spacing
            .clamp(EXPLODED_Z_SPACING_MIN, EXPLODED_Z_SPACING_MAX),
        min: EXPLODED_Z_SPACING_MIN,
        max: EXPLODED_Z_SPACING_MAX,
        step: EXPLODED_Z_SPACING_STEP,
        track_height: 4.0,
        thumb_size: 14.0,
        orientation: Orientation::Horizontal,
        range_start: None,
        show_ticks: false,
        show_value_tooltip: false,
        snap_points: Vec::new(),
        snap_tolerance: 0.0,
        z: EXPLODED_HUD_Z_BASE + 2,
        style_patch: unbound_widgets::StylePatch::EMPTY,
    };
    layout.z_slider_track_rect = slider_desc.track_rect();
    let slider_out = emit_slider(
        ExplodedHudControl::ZSpacingSlider.key(),
        &slider_desc,
        control_state_for(state, ExplodedHudControl::ZSpacingSlider),
        &[],
        SliderTokens::standard(),
    );
    let mut slider_out = slider_out;
    let slider_fid = FocusId::new(ExplodedHudControl::ZSpacingSlider.key());
    for emit in &mut slider_out.focus_emits {
        if let unbound_widgets::FocusEmit::Node(node) = emit
            && node.id == slider_fid
        {
            node.activation = ActivationPolicy::Custom;
        }
    }
    merge_hud_child(
        &mut out,
        &mut focus_payload,
        slider_out,
        EXPLODED_HUD_Z_BASE + 2,
        None,
    );
    focus_payload.push_visual(slider_fid, FocusVisualSpec::slider(slider_rect, 4.0), None);
    cx += slider_w + HUD_GROUP_GAP;

    let readout_rect = Rect::new(cx, ctrl_y, z_readout_w, HUD_TOP_CTRL_H);
    let readout_glyphs = shape_text_line(
        text_ctx.as_deref_mut(),
        &z_readout_text,
        readout_rect,
        10.5,
        500,
        AlignX::Right,
        AlignY::Middle,
    );
    emit_glyphs(
        &readout_glyphs,
        Token::TEXT_SECONDARY,
        EXPLODED_HUD_Z_BASE + 4,
        &mut out.primitives,
        &mut out.payloads,
    );
    cx += z_readout_w + HUD_SECTION_GAP;

    if !is_narrow {
        emit_hud_divider(&mut out, cx, div_y, div_h, EXPLODED_HUD_Z_BASE + 1);
        cx += 1.0 + HUD_SECTION_GAP;

        emit_hud_pill_button(
            &mut out,
            &mut focus_payload,
            &mut text_ctx,
            ExplodedHudControl::ToggleProjection,
            Rect::new(cx, ctrl_y, proj_w, HUD_TOP_CTRL_H),
            state.projection.label(),
            None,
            state.projection == ExplodedProjectionMode::Orthographic,
            state,
            EXPLODED_HUD_Z_BASE + 2,
            None,
        );
        cx += proj_w + HUD_SECTION_GAP;
        emit_hud_divider(&mut out, cx, div_y, div_h, EXPLODED_HUD_Z_BASE + 1);
        cx += 1.0 + HUD_SECTION_GAP;

        emit_hud_pill_button(
            &mut out,
            &mut focus_payload,
            &mut text_ctx,
            ExplodedHudControl::PresetIso,
            Rect::new(cx, ctrl_y, iso_w, HUD_TOP_CTRL_H),
            "Iso",
            None,
            state.active_preset == Some(ExplodedCameraPreset::Iso),
            state,
            EXPLODED_HUD_Z_BASE + 2,
            None,
        );
        cx += iso_w + HUD_GROUP_GAP;

        emit_hud_pill_button(
            &mut out,
            &mut focus_payload,
            &mut text_ctx,
            ExplodedHudControl::PresetTop,
            Rect::new(cx, ctrl_y, top_w, HUD_TOP_CTRL_H),
            "Top",
            None,
            state.active_preset == Some(ExplodedCameraPreset::Top),
            state,
            EXPLODED_HUD_Z_BASE + 2,
            None,
        );
        cx += top_w + HUD_GROUP_GAP;

        emit_hud_pill_button(
            &mut out,
            &mut focus_payload,
            &mut text_ctx,
            ExplodedHudControl::PresetSide,
            Rect::new(cx, ctrl_y, side_w, HUD_TOP_CTRL_H),
            "Side",
            None,
            state.active_preset == Some(ExplodedCameraPreset::Side),
            state,
            EXPLODED_HUD_Z_BASE + 2,
            None,
        );
        cx += side_w + HUD_SECTION_GAP;
    }

    let close_x = (top_right_limit - close_w).max(cx);
    let reset_x = (close_x - HUD_GROUP_GAP - reset_w).max(cx);
    if reset_x > cx + 2.0 {
        emit_hud_divider(
            &mut out,
            reset_x - HUD_SECTION_GAP,
            div_y,
            div_h,
            EXPLODED_HUD_Z_BASE + 1,
        );
    }
    emit_hud_pill_button(
        &mut out,
        &mut focus_payload,
        &mut text_ctx,
        ExplodedHudControl::Reset,
        Rect::new(reset_x, ctrl_y, reset_w, HUD_TOP_CTRL_H),
        "Reset",
        None,
        false,
        state,
        EXPLODED_HUD_Z_BASE + 2,
        None,
    );
    emit_hud_pill_button(
        &mut out,
        &mut focus_payload,
        &mut text_ctx,
        ExplodedHudControl::Close,
        Rect::new(close_x, ctrl_y, close_w, HUD_TOP_CTRL_H),
        "",
        Some(FluentIcon::Close),
        false,
        state,
        EXPLODED_HUD_Z_BASE + 2,
        None,
    );
    focus_payload.end_scope();

    let pick_w = 46.0;
    let lock_w = 46.0;
    let group_w = 52.0;
    let freeze_w = 54.0;
    let filter_w = 60.0;
    let more_w = 48.0;
    let hint_text = "RMB Orbit · MMB Pan · Ctrl+Wheel Zoom";
    let hint_w = (measure_text_line(text_ctx.as_deref_mut(), hint_text, 10.5, 400).x + 8.0)
        .clamp(160.0, 260.0);

    let base_bottom_w = if is_narrow {
        HUD_SECTION_GAP * 2.0
            + pick_w
            + HUD_GROUP_GAP
            + lock_w
            + HUD_GROUP_GAP
            + filter_w
            + HUD_GROUP_GAP
            + more_w
    } else {
        HUD_SECTION_GAP * 2.0
            + pick_w
            + HUD_GROUP_GAP
            + lock_w
            + HUD_GROUP_GAP
            + group_w
            + HUD_GROUP_GAP
            + freeze_w
            + HUD_GROUP_GAP
            + filter_w
    };

    let show_hint = !is_narrow
        && (base_bottom_w + HUD_SECTION_GAP + 1.0 + HUD_SECTION_GAP + hint_w <= max_capsule_w);
    layout.show_hint = show_hint;
    let bottom_w = if show_hint {
        base_bottom_w + HUD_SECTION_GAP + 1.0 + HUD_SECTION_GAP + hint_w
    } else {
        base_bottom_w.min(max_capsule_w)
    };
    let bottom_x = host_content_vp.origin.x + (host_content_vp.size.x - bottom_w) * 0.5;
    let bottom_y = (host_content_vp.max().y - HUD_EDGE_INSET - EXPLODED_HUD_BOTTOM_HEIGHT)
        .max(top_rect.max().y + 4.0);
    let bottom_rect = Rect::new(bottom_x, bottom_y, bottom_w, EXPLODED_HUD_BOTTOM_HEIGHT);
    layout.bottom_capsule_rect = bottom_rect;

    emit_hud_overlay_surface(
        &mut out,
        ExplodedHudControl::BottomCapsuleBg.key(),
        bottom_rect,
        14.0,
        OverlayElevationTier::Island,
        EXPLODED_HUD_Z_BASE + 10,
        surface_ctx,
    );
    out.sub_hits.push(HitRegion::new(
        ExplodedHudControl::BottomCapsuleBg.key(),
        DEBUG_LAYER,
        u32::from(EXPLODED_HUD_Z_BASE + 10),
        bottom_rect,
    ));

    let b_ctrl_y = bottom_rect.origin.y + (EXPLODED_HUD_BOTTOM_HEIGHT - HUD_BOTTOM_CTRL_H) * 0.5;
    let mut bx = bottom_rect.origin.x + HUD_SECTION_GAP;

    focus_payload.begin_scope(
        FocusScope::new(EXPLODED_HUD_BOTTOM_SCOPE_ID)
            .with_navigation(TabNavigationMode::Once)
            .with_roving(RovingPolicy::Linear {
                orientation: RovingOrientation::Horizontal,
                wrap: true,
                activation: RovingActivation::ManualActivate,
            }),
    );

    emit_hud_pill_button(
        &mut out,
        &mut focus_payload,
        &mut text_ctx,
        ExplodedHudControl::TogglePick,
        Rect::new(bx, b_ctrl_y, pick_w, HUD_BOTTOM_CTRL_H),
        "Pick",
        None,
        state.pick_mode,
        state,
        EXPLODED_HUD_Z_BASE + 12,
        None,
    );
    bx += pick_w + HUD_GROUP_GAP;

    emit_hud_pill_button(
        &mut out,
        &mut focus_payload,
        &mut text_ctx,
        ExplodedHudControl::ToggleLockCamera,
        Rect::new(bx, b_ctrl_y, lock_w, HUD_BOTTOM_CTRL_H),
        "Lock",
        None,
        state.lock_camera,
        state,
        EXPLODED_HUD_Z_BASE + 12,
        None,
    );
    bx += lock_w + HUD_GROUP_GAP;

    if !is_narrow {
        emit_hud_pill_button(
            &mut out,
            &mut focus_payload,
            &mut text_ctx,
            ExplodedHudControl::ToggleGrouping,
            Rect::new(bx, b_ctrl_y, group_w, HUD_BOTTOM_CTRL_H),
            state.grouping.label(),
            None,
            state.grouping == ExplodedGroupingMode::ZBandOnly,
            state,
            EXPLODED_HUD_Z_BASE + 12,
            None,
        );
        bx += group_w + HUD_GROUP_GAP;

        emit_hud_pill_button(
            &mut out,
            &mut focus_payload,
            &mut text_ctx,
            ExplodedHudControl::ToggleFreeze,
            Rect::new(bx, b_ctrl_y, freeze_w, HUD_BOTTOM_CTRL_H),
            "Freeze",
            None,
            state.frozen,
            state,
            EXPLODED_HUD_Z_BASE + 12,
            None,
        );
        bx += freeze_w + HUD_GROUP_GAP;
    }

    let filter_btn_rect = Rect::new(bx, b_ctrl_y, filter_w, HUD_BOTTOM_CTRL_H);
    let filter_active = state.filter_menu_open
        || state.solo_layer.is_some()
        || state.layer_wireframe
        || state.hide_shadows
        || state.freeze_custom_viewports;
    emit_hud_pill_button(
        &mut out,
        &mut focus_payload,
        &mut text_ctx,
        ExplodedHudControl::ToggleFilterMenu,
        filter_btn_rect,
        "Layers",
        None,
        filter_active,
        state,
        EXPLODED_HUD_Z_BASE + 12,
        None,
    );
    bx += filter_w + HUD_GROUP_GAP;

    let mut overflow_btn_rect = Rect::ZERO;
    if is_narrow {
        overflow_btn_rect = Rect::new(bx, b_ctrl_y, more_w, HUD_BOTTOM_CTRL_H);
        emit_hud_pill_button(
            &mut out,
            &mut focus_payload,
            &mut text_ctx,
            ExplodedHudControl::ToggleOverflowMenu,
            overflow_btn_rect,
            "More",
            None,
            state.overflow_menu_open,
            state,
            EXPLODED_HUD_Z_BASE + 12,
            None,
        );
    } else if show_hint {
        bx += HUD_SECTION_GAP - HUD_GROUP_GAP;
        emit_hud_divider(
            &mut out,
            bx,
            bottom_rect.origin.y + 6.0,
            EXPLODED_HUD_BOTTOM_HEIGHT - 12.0,
            EXPLODED_HUD_Z_BASE + 11,
        );
        bx += 1.0 + HUD_SECTION_GAP;
        let hint_rect = Rect::new(bx, b_ctrl_y, hint_w, HUD_BOTTOM_CTRL_H);
        let hint_glyphs = shape_text_line(
            text_ctx.as_deref_mut(),
            hint_text,
            hint_rect,
            10.5,
            400,
            AlignX::Left,
            AlignY::Middle,
        );
        emit_glyphs(
            &hint_glyphs,
            Token::TEXT_SECONDARY,
            EXPLODED_HUD_Z_BASE + 14,
            &mut out.primitives,
            &mut out.payloads,
        );
    }

    focus_payload.end_scope();

    focus_payload.push_node(
        FocusNode::new(EXPLODED_VIEWPORT_FOCUS_ID).with_activation(ActivationPolicy::Custom),
    );
    let vp_inset = 3.0_f32;
    let viewport_focus_rect = Rect::new(
        host_content_vp.origin.x + vp_inset,
        host_content_vp.origin.y + vp_inset,
        (host_content_vp.size.x - vp_inset * 2.0).max(0.0),
        (host_content_vp.size.y - vp_inset * 2.0).max(0.0),
    );
    focus_payload.push_visual(
        EXPLODED_VIEWPORT_FOCUS_ID,
        FocusVisualSpec::new(viewport_focus_rect, 0.0),
        None,
    );

    if state.filter_menu_open {
        let menu_rect = emit_filter_popup_menu(
            &mut out,
            &mut focus_payload,
            &mut text_ctx,
            host_content_vp,
            filter_btn_rect,
            state,
            surface_ctx,
        );
        layout.filter_menu_rect = Some(menu_rect);
    }

    if is_narrow && state.overflow_menu_open {
        let menu_rect = emit_overflow_popup_menu(
            &mut out,
            &mut focus_payload,
            &mut text_ctx,
            host_content_vp,
            overflow_btn_rect,
            state,
            surface_ctx,
        );
        layout.overflow_menu_rect = Some(menu_rect);
    }

    focus_payload.end_scope();

    ExplodedHudOutput {
        output: out,
        layout,
        focus_payload,
    }
}

fn emit_filter_popup_menu(
    out: &mut WidgetOutput,
    focus_payload: &mut FocusPayload,
    text_ctx: &mut Option<&mut TextCtx<'_>>,
    host_content_vp: Rect,
    anchor_btn: Rect,
    state: &ExplodedHudState,
    surface_ctx: SurfaceContext,
) -> Rect {
    let header_h = 20.0;
    let fixed_rows = 6usize;
    let layer_rows = state.layers.len();
    let content_h = (fixed_rows as f32) * HUD_MENU_ROW_H
        + header_h
        + (layer_rows as f32) * HUD_MENU_ROW_H
        + HUD_MENU_PAD * 2.0;
    let max_h =
        (host_content_vp.size.y - EXPLODED_HUD_TOP_HEIGHT - EXPLODED_HUD_BOTTOM_HEIGHT - 28.0)
            .max(HUD_MENU_ROW_H * 2.0);
    let menu_h = content_h.min(max_h);
    let menu_w = HUD_MENU_WIDTH.min((host_content_vp.size.x - 16.0).max(160.0));
    let menu_x = anchor_btn.origin.x.clamp(
        host_content_vp.origin.x + HUD_EDGE_INSET,
        (host_content_vp.max().x - menu_w - HUD_EDGE_INSET)
            .max(host_content_vp.origin.x + HUD_EDGE_INSET),
    );
    let menu_y =
        (anchor_btn.origin.y - menu_h - 6.0).max(host_content_vp.origin.y + HUD_EDGE_INSET);
    let menu_rect = Rect::new(menu_x, menu_y, menu_w, menu_h);

    let z_menu = EXPLODED_HUD_Z_BASE + 20;
    emit_hud_overlay_surface(
        out,
        ExplodedHudControl::FilterMenuBg.key(),
        menu_rect,
        8.0,
        OverlayElevationTier::Menu,
        z_menu,
        surface_ctx,
    );
    out.sub_hits.push(HitRegion::new(
        ExplodedHudControl::FilterMenuBg.key(),
        DEBUG_LAYER,
        u32::from(z_menu),
        menu_rect,
    ));

    let mut filter_scroll = ScrollableArea::vertical(
        ExplodedHudControl::FilterMenuScroll.key(),
        menu_rect,
        content_h,
        ExplodedHudState::FILTER_MENU_SCROLL_PERSISTENCE,
    );
    filter_scroll.layer = DEBUG_LAYER;
    filter_scroll.z = z_menu + 1;
    out.scroll_areas.push(filter_scroll);

    let inner_x = menu_rect.origin.x + HUD_MENU_PAD;
    let inner_w = (menu_rect.size.x - HUD_MENU_PAD * 2.0).max(40.0);
    let mut ry = menu_rect.origin.y + HUD_MENU_PAD - state.filter_menu_scroll.offset().y;

    focus_payload.begin_scope(
        FocusScope::new(EXPLODED_HUD_FILTER_MENU_SCOPE_ID).with_roving(RovingPolicy::Linear {
            orientation: RovingOrientation::Vertical,
            wrap: true,
            activation: RovingActivation::ManualActivate,
        }),
    );

    let solo_label = match state.solo_layer {
        Some(layer) => format!("Solo Layer (L{layer})"),
        None => "Solo Selected Layer".to_owned(),
    };
    emit_hud_pill_button(
        out,
        focus_payload,
        text_ctx,
        ExplodedHudControl::ToggleSolo,
        Rect::new(inner_x, ry, inner_w, HUD_MENU_ROW_H - 2.0),
        &solo_label,
        None,
        state.solo_layer.is_some(),
        state,
        z_menu + 2,
        Some(menu_rect),
    );
    ry += HUD_MENU_ROW_H;

    let step_w = 22.0;
    let max_display = state
        .visible_layer_max
        .min(state.layer_count.saturating_sub(1));
    let range_text = format!("L{}..L{}", state.visible_layer_min, max_display);
    let label_w = (inner_w - step_w * 4.0 - HUD_GROUP_GAP * 4.0).max(44.0);
    let mut rx = inner_x;
    emit_hud_pill_button(
        out,
        focus_payload,
        text_ctx,
        ExplodedHudControl::LayerMinDec,
        Rect::new(rx, ry, step_w, HUD_MENU_ROW_H - 2.0),
        "-",
        None,
        false,
        state,
        z_menu + 2,
        Some(menu_rect),
    );
    rx += step_w + HUD_GROUP_GAP;
    emit_hud_pill_button(
        out,
        focus_payload,
        text_ctx,
        ExplodedHudControl::LayerMinInc,
        Rect::new(rx, ry, step_w, HUD_MENU_ROW_H - 2.0),
        "+",
        None,
        false,
        state,
        z_menu + 2,
        Some(menu_rect),
    );
    rx += step_w + HUD_GROUP_GAP;

    let range_rect = Rect::new(rx, ry, label_w, HUD_MENU_ROW_H - 2.0);
    let range_glyphs = shape_text_line(
        text_ctx.as_deref_mut(),
        &range_text,
        range_rect,
        10.5,
        600,
        AlignX::Center,
        AlignY::Middle,
    );
    emit_glyphs(
        &range_glyphs,
        Token::TEXT_PRIMARY,
        z_menu + 4,
        &mut out.primitives,
        &mut out.payloads,
    );
    rx += label_w + HUD_GROUP_GAP;

    emit_hud_pill_button(
        out,
        focus_payload,
        text_ctx,
        ExplodedHudControl::LayerMaxDec,
        Rect::new(rx, ry, step_w, HUD_MENU_ROW_H - 2.0),
        "-",
        None,
        false,
        state,
        z_menu + 2,
        Some(menu_rect),
    );
    rx += step_w + HUD_GROUP_GAP;
    emit_hud_pill_button(
        out,
        focus_payload,
        text_ctx,
        ExplodedHudControl::LayerMaxInc,
        Rect::new(rx, ry, step_w, HUD_MENU_ROW_H - 2.0),
        "+",
        None,
        false,
        state,
        z_menu + 2,
        Some(menu_rect),
    );
    ry += HUD_MENU_ROW_H;

    emit_hud_pill_button(
        out,
        focus_payload,
        text_ctx,
        ExplodedHudControl::ToggleLayerWireframe,
        Rect::new(inner_x, ry, inner_w, HUD_MENU_ROW_H - 2.0),
        "Layer Wireframe",
        None,
        state.layer_wireframe,
        state,
        z_menu + 2,
        Some(menu_rect),
    );
    ry += HUD_MENU_ROW_H;

    emit_hud_pill_button(
        out,
        focus_payload,
        text_ctx,
        ExplodedHudControl::ToggleHideShadows,
        Rect::new(inner_x, ry, inner_w, HUD_MENU_ROW_H - 2.0),
        "Hide Shadows",
        None,
        state.hide_shadows,
        state,
        z_menu + 2,
        Some(menu_rect),
    );
    ry += HUD_MENU_ROW_H;

    emit_hud_pill_button(
        out,
        focus_payload,
        text_ctx,
        ExplodedHudControl::ToggleFreezeViewport,
        Rect::new(inner_x, ry, inner_w, HUD_MENU_ROW_H - 2.0),
        "Freeze Viewport",
        None,
        state.freeze_custom_viewports,
        state,
        z_menu + 2,
        Some(menu_rect),
    );
    ry += HUD_MENU_ROW_H;

    emit_hud_pill_button(
        out,
        focus_payload,
        text_ctx,
        ExplodedHudControl::ToggleMergeBackgrounds,
        Rect::new(inner_x, ry, inner_w, HUD_MENU_ROW_H - 2.0),
        "Merge Same BG",
        None,
        state.merge_backgrounds,
        state,
        z_menu + 2,
        Some(menu_rect),
    );
    ry += HUD_MENU_ROW_H;

    let visible_top = menu_rect.origin.y;
    let visible_bottom = menu_rect.max().y;
    let header_text = format!(
        "LAYER TREE · {}L · {} hidden",
        state.layer_count.max(1),
        state.hidden_layer_count
    );
    if ry + header_h >= visible_top && ry <= visible_bottom {
        let header_glyphs = shape_text_line(
            text_ctx.as_deref_mut(),
            &header_text,
            Rect::new(inner_x, ry, inner_w, header_h),
            10.0,
            600,
            AlignX::Left,
            AlignY::Middle,
        );
        emit_glyphs(
            &header_glyphs,
            Token::TEXT_SECONDARY,
            z_menu + 4,
            &mut out.primitives,
            &mut out.payloads,
        );
    }
    ry += header_h;

    for row in &state.layers {
        let row_rect = Rect::new(inner_x, ry, inner_w, HUD_MENU_ROW_H - 2.0);
        if row_rect.max().y < visible_top || row_rect.origin.y > visible_bottom {
            ry += HUD_MENU_ROW_H;
            continue;
        }
        let eye_w = 24.0;
        let solo_w = 34.0;
        let swatch_w = 12.0;
        let eye_rect = Rect::new(row_rect.origin.x, row_rect.origin.y, eye_w, row_rect.size.y);
        emit_hud_pill_button(
            out,
            focus_payload,
            text_ctx,
            ExplodedHudControl::ToggleLayerVisibility(row.layer),
            eye_rect,
            "",
            Some(if row.hidden {
                FluentIcon::EyeOff
            } else {
                FluentIcon::Eye
            }),
            !row.hidden,
            state,
            z_menu + 3,
            Some(menu_rect),
        );
        let swatch_x = eye_rect.max().x + HUD_GROUP_GAP;
        let swatch_rect = Rect::new(
            swatch_x,
            row_rect.origin.y + (row_rect.size.y - swatch_w) * 0.5,
            swatch_w,
            swatch_w,
        );
        out.primitives.push(surface_colored(
            swatch_rect,
            3.0,
            SpanColor::Rgba(row.color_rgba),
            z_menu + 3,
        ));
        let solo_rect = Rect::new(
            row_rect.max().x - solo_w,
            row_rect.origin.y,
            solo_w,
            row_rect.size.y,
        );
        let label_rect = Rect::new(
            swatch_rect.max().x + HUD_GROUP_GAP,
            row_rect.origin.y,
            (solo_rect.origin.x - swatch_rect.max().x - HUD_GROUP_GAP * 2.0).max(24.0),
            row_rect.size.y,
        );
        let label = ellipsize_text_line(
            text_ctx.as_deref_mut(),
            &row.label,
            10.5,
            500,
            label_rect.size.x,
        );
        let label_glyphs = shape_text_line(
            text_ctx.as_deref_mut(),
            &label,
            label_rect,
            10.5,
            500,
            AlignX::Left,
            AlignY::Middle,
        );
        emit_glyphs(
            &label_glyphs,
            if row.hidden {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            },
            z_menu + 4,
            &mut out.primitives,
            &mut out.payloads,
        );
        emit_hud_pill_button(
            out,
            focus_payload,
            text_ctx,
            ExplodedHudControl::SoloLayer(row.layer),
            solo_rect,
            "S",
            None,
            state.solo_layer == Some(row.layer),
            state,
            z_menu + 3,
            Some(menu_rect),
        );
        ry += HUD_MENU_ROW_H;
    }

    focus_payload.end_scope();
    menu_rect
}

fn emit_overflow_popup_menu(
    out: &mut WidgetOutput,
    focus_payload: &mut FocusPayload,
    text_ctx: &mut Option<&mut TextCtx<'_>>,
    host_content_vp: Rect,
    anchor_btn: Rect,
    state: &ExplodedHudState,
    surface_ctx: SurfaceContext,
) -> Rect {
    let row_count = 6usize;
    let content_h = (row_count as f32) * HUD_MENU_ROW_H + HUD_MENU_PAD * 2.0;
    let max_h =
        (host_content_vp.size.y - EXPLODED_HUD_TOP_HEIGHT - EXPLODED_HUD_BOTTOM_HEIGHT - 28.0)
            .max(HUD_MENU_ROW_H * 2.0);
    let menu_h = content_h.min(max_h);
    let menu_w = 184.0_f32.min((host_content_vp.size.x - 16.0).max(140.0));
    let menu_x = anchor_btn.origin.x.clamp(
        host_content_vp.origin.x + HUD_EDGE_INSET,
        (host_content_vp.max().x - menu_w - HUD_EDGE_INSET)
            .max(host_content_vp.origin.x + HUD_EDGE_INSET),
    );
    let menu_y =
        (anchor_btn.origin.y - menu_h - 6.0).max(host_content_vp.origin.y + HUD_EDGE_INSET);
    let menu_rect = Rect::new(menu_x, menu_y, menu_w, menu_h);

    let z_menu = EXPLODED_HUD_Z_BASE + 35;
    emit_hud_overlay_surface(
        out,
        ExplodedHudControl::OverflowMenuBg.key(),
        menu_rect,
        8.0,
        OverlayElevationTier::Menu,
        z_menu,
        surface_ctx,
    );
    out.sub_hits.push(HitRegion::new(
        ExplodedHudControl::OverflowMenuBg.key(),
        DEBUG_LAYER,
        u32::from(z_menu),
        menu_rect,
    ));

    let mut overflow_scroll = ScrollableArea::vertical(
        ExplodedHudControl::OverflowMenuScroll.key(),
        menu_rect,
        content_h,
        ExplodedHudState::OVERFLOW_MENU_SCROLL_PERSISTENCE,
    );
    overflow_scroll.layer = DEBUG_LAYER;
    overflow_scroll.z = z_menu + 1;
    out.scroll_areas.push(overflow_scroll);

    let inner_x = menu_rect.origin.x + HUD_MENU_PAD;
    let inner_w = (menu_rect.size.x - HUD_MENU_PAD * 2.0).max(40.0);
    let mut ry = menu_rect.origin.y + HUD_MENU_PAD - state.overflow_menu_scroll.offset().y;

    let items: [(ExplodedHudControl, &str, bool); 6] = [
        (
            ExplodedHudControl::ToggleProjection,
            state.projection.label(),
            state.projection == ExplodedProjectionMode::Orthographic,
        ),
        (
            ExplodedHudControl::PresetIso,
            "Preset: Iso",
            state.active_preset == Some(ExplodedCameraPreset::Iso),
        ),
        (
            ExplodedHudControl::PresetTop,
            "Preset: Top",
            state.active_preset == Some(ExplodedCameraPreset::Top),
        ),
        (
            ExplodedHudControl::PresetSide,
            "Preset: Side",
            state.active_preset == Some(ExplodedCameraPreset::Side),
        ),
        (
            ExplodedHudControl::ToggleGrouping,
            state.grouping.label(),
            state.grouping == ExplodedGroupingMode::ZBandOnly,
        ),
        (
            ExplodedHudControl::ToggleFreeze,
            "Freeze Frame",
            state.frozen,
        ),
    ];

    focus_payload.begin_scope(
        FocusScope::new(EXPLODED_HUD_OVERFLOW_MENU_SCOPE_ID).with_roving(RovingPolicy::Linear {
            orientation: RovingOrientation::Vertical,
            wrap: true,
            activation: RovingActivation::ManualActivate,
        }),
    );

    for (ctrl, label, active) in items {
        emit_hud_pill_button(
            out,
            focus_payload,
            text_ctx,
            ctrl,
            Rect::new(inner_x, ry, inner_w, HUD_MENU_ROW_H - 2.0),
            label,
            None,
            active,
            state,
            z_menu + 2,
            Some(menu_rect),
        );
        ry += HUD_MENU_ROW_H;
    }

    focus_payload.end_scope();
    menu_rect
}

#[cfg(test)]
mod focus_payload_tests {
    use super::{
        EXPLODED_VIEWPORT_FOCUS_ID, ExplodedHudControl, ExplodedHudLayerRow, ExplodedHudState,
        ExplodedZBand, emit_exploded_hud,
    };
    use unbound_input::{FocusId, FocusTree};
    use unbound_math::Rect;

    #[test]
    fn exploded_hud_emits_focus_payload_with_roving_and_menus() {
        let mut state = ExplodedHudState {
            filter_menu_open: true,
            layers: vec![
                ExplodedHudLayerRow {
                    layer: 0,
                    label: "L0 · Root · 4p".to_string(),
                    z_band: ExplodedZBand::Flow,
                    tree_depth: 0,
                    primitive_count: 4,
                    hidden: false,
                    background_only: true,
                    redundant_background: false,
                    color_rgba: [0x33, 0x66, 0x99, 0xFF],
                },
                ExplodedHudLayerRow {
                    layer: 1,
                    label: "L1 · Card · 6p".to_string(),
                    z_band: ExplodedZBand::Popup,
                    tree_depth: 1,
                    primitive_count: 6,
                    hidden: false,
                    background_only: false,
                    redundant_background: false,
                    color_rgba: [0xCC, 0x88, 0x44, 0xFF],
                },
            ],
            ..ExplodedHudState::default()
        };
        let vp = Rect::new(0.0, 0.0, 1280.0, 800.0);
        let out = emit_exploded_hud(vp, &state);
        assert!(
            !out.focus_payload.is_empty(),
            "exploded HUD must emit headless FocusPayload"
        );

        let mut tree = FocusTree::new();
        out.focus_payload.replay_into(&mut tree);
        assert!(tree.is_focusable(EXPLODED_VIEWPORT_FOCUS_ID));
        assert!(tree.is_focusable(FocusId::new(ExplodedHudControl::ToggleProjection.key())));
        assert!(tree.is_focusable(FocusId::new(ExplodedHudControl::ToggleFilterMenu.key())));
        assert!(tree.is_focusable(FocusId::new(ExplodedHudControl::ZSpacingSlider.key())));
        assert!(tree.is_focusable(FocusId::new(ExplodedHudControl::ToggleLayerWireframe.key())));
        assert!(
            out.focus_payload
                .find_visual(FocusId::new(ExplodedHudControl::ToggleProjection.key()))
                .is_some()
        );

        state.filter_menu_open = false;
        state.overflow_menu_open = true;
        let narrow_vp = Rect::new(0.0, 0.0, 640.0, 800.0);
        let out_ov = emit_exploded_hud(narrow_vp, &state);
        let mut tree_ov = FocusTree::new();
        out_ov.focus_payload.replay_into(&mut tree_ov);
        assert!(tree_ov.is_focusable(FocusId::new(ExplodedHudControl::ToggleProjection.key())));
        assert!(tree_ov.is_focusable(FocusId::new(ExplodedHudControl::ToggleFreeze.key())));
    }
}
