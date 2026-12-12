//! Floating 3D viewport toolbar widget (`Viewport3DToolbar`).
//!
//! Provides a compact Fluent 2 floating pill with 7 high-frequency 3D viewport actions:
//! - Cycle shading mode (`SolidLit` -> `SolidWithWireframe` -> `Faceted` -> `Normals` -> `Wireframe` -> `PointCloud`)
//! - Toggle projection (`Perspective` / `Orthographic`)
//! - Toggle ground grid
//! - Toggle AABB wireframe
//! - Toggle turntable rotation
//! - Reset camera
//! - Focus scene bounds
//!
//! Can be attached declaratively to `Viewport3DDesc` or emitted standalone via
//! [`emit_viewport_3d_toolbar`] / [`emit_viewport_3d_toolbar_with_shaper`].

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_gpu::{MeshShadingMode, ProjectionMode};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs_with_opacity, instance, outlined};
use crate::switch::CONTROL_LAYER;
use crate::viewport_3d::{
    VIEWPORT_3D_DEFAULT_Z, Viewport3DEvent, Viewport3DHudAnchor, anchor_hud_rect,
};
use crate::{ControlState, WidgetOutput};

/// Default inset margin from the host viewport edges in logical pixels.
pub const VIEWPORT_3D_TOOLBAR_DEFAULT_MARGIN: f32 = 12.0;

/// Default draw-order key for the floating toolbar (above the 3D surface).
pub const VIEWPORT_3D_TOOLBAR_DEFAULT_Z: u16 = VIEWPORT_3D_DEFAULT_Z + 10;

/// Sub-node offset for the toolbar pill container background hit region.
pub const VIEWPORT_3D_TOOLBAR_BG_SUB_OFFSET: u64 = 100;

const PILL_RADIUS: f32 = 8.0;
const BUTTON_RADIUS: f32 = 5.0;
const PILL_PADDING: f32 = 4.0;
const BUTTON_HEIGHT: f32 = 24.0;
const BUTTON_GAP: f32 = 4.0;
const PILL_HEIGHT: f32 = BUTTON_HEIGHT + PILL_PADDING * 2.0;

/// Interactive actions exposed by [`Viewport3DToolbarDesc`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Viewport3DToolbarAction {
    /// Cycle through [`MeshShadingMode`] variants.
    CycleShading,
    /// Toggle between [`ProjectionMode::Perspective`] and [`ProjectionMode::Orthographic`].
    ToggleProjection,
    /// Toggle ground reference grid visibility.
    ToggleGrid,
    /// Toggle AABB wireframe visibility.
    ToggleAabb,
    /// Toggle automatic turntable rotation.
    ToggleTurntable,
    /// Reset the camera to its default pose.
    ResetCamera,
    /// Focus the camera on the active scene bounds.
    FocusBounds,
}

impl Viewport3DToolbarAction {
    /// All 7 toolbar actions in left-to-right display order.
    pub const ALL: [Self; 7] = [
        Self::CycleShading,
        Self::ToggleProjection,
        Self::ToggleGrid,
        Self::ToggleAabb,
        Self::ToggleTurntable,
        Self::ResetCamera,
        Self::FocusBounds,
    ];

    /// Deterministic sub-node offset (`101..=107`) added to the toolbar base node id.
    ///
    /// Keeps sub-hit IDs disjoint from [`crate::GizmoAxis`] (`1..=6`) and
    /// [`crate::Viewport3DStatsOverlayDesc`] (`201`) when hosted on `Viewport3D`.
    #[must_use]
    pub const fn sub_id_offset(self) -> u64 {
        match self {
            Self::CycleShading => 101,
            Self::ToggleProjection => 102,
            Self::ToggleGrid => 103,
            Self::ToggleAabb => 104,
            Self::ToggleTurntable => 105,
            Self::ResetCamera => 106,
            Self::FocusBounds => 107,
        }
    }

    /// Computes the deterministic sub-hit node id for this action under `base`.
    #[must_use]
    pub const fn hit_node(self, base: u64) -> u64 {
        base.wrapping_add(self.sub_id_offset())
    }

    /// Resolves a sub-hit node id back to a [`Viewport3DToolbarAction`] for `base`.
    #[must_use]
    pub const fn from_hit_node(base: u64, hit_node: u64) -> Option<Self> {
        match hit_node.wrapping_sub(base) {
            101 => Some(Self::CycleShading),
            102 => Some(Self::ToggleProjection),
            103 => Some(Self::ToggleGrid),
            104 => Some(Self::ToggleAabb),
            105 => Some(Self::ToggleTurntable),
            106 => Some(Self::ResetCamera),
            107 => Some(Self::FocusBounds),
            _ => None,
        }
    }

    #[must_use]
    const fn default_button_width(self) -> f32 {
        match self {
            Self::CycleShading => 58.0,
            Self::ToggleProjection => 48.0,
            Self::ToggleGrid => 42.0,
            Self::ToggleAabb => 44.0,
            Self::ToggleTurntable => 44.0,
            Self::ResetCamera => 46.0,
            Self::FocusBounds => 46.0,
        }
    }
}

/// Cycles `current` to the next [`MeshShadingMode`] in toolbar order.
#[must_use]
pub const fn cycle_shading_mode(current: MeshShadingMode) -> MeshShadingMode {
    match current {
        MeshShadingMode::SolidLit => MeshShadingMode::SolidWithWireframe,
        MeshShadingMode::SolidWithWireframe => MeshShadingMode::Faceted,
        MeshShadingMode::Faceted => MeshShadingMode::Normals,
        MeshShadingMode::Normals => MeshShadingMode::Wireframe,
        MeshShadingMode::Wireframe => MeshShadingMode::PointCloud,
        MeshShadingMode::PointCloud => MeshShadingMode::SolidLit,
    }
}

/// Maps a [`Viewport3DToolbarAction`] and current shading mode to a [`Viewport3DEvent`].
#[must_use]
pub const fn toolbar_action_to_event(
    action: Viewport3DToolbarAction,
    current_shading: MeshShadingMode,
) -> Viewport3DEvent {
    match action {
        Viewport3DToolbarAction::CycleShading => {
            Viewport3DEvent::SetShadingMode(cycle_shading_mode(current_shading))
        }
        Viewport3DToolbarAction::ToggleProjection => Viewport3DEvent::ToggleProjection,
        Viewport3DToolbarAction::ToggleGrid => Viewport3DEvent::ToggleGrid,
        Viewport3DToolbarAction::ToggleAabb => Viewport3DEvent::ToggleAabb,
        Viewport3DToolbarAction::ToggleTurntable => Viewport3DEvent::ToggleTurntable,
        Viewport3DToolbarAction::ResetCamera => Viewport3DEvent::ResetCamera,
        Viewport3DToolbarAction::FocusBounds => Viewport3DEvent::FocusBounds,
    }
}

/// Customizable display labels for [`Viewport3DToolbarDesc`] (English defaults).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Viewport3DToolbarLabels<'a> {
    /// Label when `shading_mode` is `SolidLit`.
    pub shading_solid_lit: &'a str,
    /// Label when `shading_mode` is `SolidWithWireframe`.
    pub shading_solid_wireframe: &'a str,
    /// Label when `shading_mode` is `Faceted`.
    pub shading_faceted: &'a str,
    /// Label when `shading_mode` is `Normals`.
    pub shading_normals: &'a str,
    /// Label when `shading_mode` is `Wireframe`.
    pub shading_wireframe: &'a str,
    /// Label when `shading_mode` is `PointCloud`.
    pub shading_point_cloud: &'a str,
    /// Label when `projection` is `Perspective`.
    pub projection_perspective: &'a str,
    /// Label when `projection` is `Orthographic`.
    pub projection_orthographic: &'a str,
    /// Ground grid toggle label.
    pub grid: &'a str,
    /// AABB wireframe toggle label.
    pub aabb: &'a str,
    /// Turntable toggle label.
    pub turntable: &'a str,
    /// Reset camera button label.
    pub reset_camera: &'a str,
    /// Focus bounds button label.
    pub focus_bounds: &'a str,
}

impl Default for Viewport3DToolbarLabels<'static> {
    fn default() -> Self {
        Self {
            shading_solid_lit: "Lit",
            shading_solid_wireframe: "Lit+Wire",
            shading_faceted: "Faceted",
            shading_normals: "Normals",
            shading_wireframe: "Wire",
            shading_point_cloud: "Points",
            projection_perspective: "Persp",
            projection_orthographic: "Ortho",
            grid: "Grid",
            aabb: "AABB",
            turntable: "Spin",
            reset_camera: "Reset",
            focus_bounds: "Focus",
        }
    }
}

impl<'a> Viewport3DToolbarLabels<'a> {
    #[must_use]
    const fn shading_label(&self, mode: MeshShadingMode) -> &'a str {
        match mode {
            MeshShadingMode::SolidLit => self.shading_solid_lit,
            MeshShadingMode::SolidWithWireframe => self.shading_solid_wireframe,
            MeshShadingMode::Faceted => self.shading_faceted,
            MeshShadingMode::Normals => self.shading_normals,
            MeshShadingMode::Wireframe => self.shading_wireframe,
            MeshShadingMode::PointCloud => self.shading_point_cloud,
        }
    }

    #[must_use]
    const fn projection_label(&self, mode: ProjectionMode) -> &'a str {
        match mode {
            ProjectionMode::Perspective => self.projection_perspective,
            ProjectionMode::Orthographic => self.projection_orthographic,
        }
    }
}

/// Descriptor for the floating [`Viewport3DToolbar`] HUD widget.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport3DToolbarDesc<'a> {
    /// Current mesh shading mode.
    pub shading_mode: MeshShadingMode,
    /// Current camera projection mode.
    pub projection: ProjectionMode,
    /// Whether ground grid is active.
    pub show_grid: bool,
    /// Whether AABB wireframe is active.
    pub show_aabb: bool,
    /// Whether automatic turntable rotation is active.
    pub turntable_enabled: bool,
    /// Anchor position inside the host viewport rectangle (default `TopLeft`).
    pub anchor: Viewport3DHudAnchor,
    /// Inset margin from host edges in logical pixels (default `12.0`).
    pub margin: f32,
    /// Base draw-order key (default `VIEWPORT_3D_DEFAULT_Z + 10`).
    pub z: u16,
    /// Currently hovered toolbar action, if any.
    pub hovered_action: Option<Viewport3DToolbarAction>,
    /// Currently pressed toolbar action, if any.
    pub active_action: Option<Viewport3DToolbarAction>,
    /// Whether interactive hit regions are emitted.
    pub interactive: bool,
    /// Customizable English/localized button labels.
    pub labels: Viewport3DToolbarLabels<'a>,
    /// Accessibility label for the toolbar container.
    pub alt: &'a str,
}

impl Default for Viewport3DToolbarDesc<'static> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> Viewport3DToolbarDesc<'a> {
    /// Creates a toolbar descriptor with default state and English labels.
    #[must_use]
    pub fn new() -> Self {
        Self {
            shading_mode: MeshShadingMode::SolidLit,
            projection: ProjectionMode::Perspective,
            show_grid: true,
            show_aabb: false,
            turntable_enabled: false,
            anchor: Viewport3DHudAnchor::TopLeft,
            margin: VIEWPORT_3D_TOOLBAR_DEFAULT_MARGIN,
            z: VIEWPORT_3D_TOOLBAR_DEFAULT_Z,
            hovered_action: None,
            active_action: None,
            interactive: true,
            labels: Viewport3DToolbarLabels::default(),
            alt: "3D Viewport Toolbar",
        }
    }

    /// Sets the displayed shading mode.
    #[must_use]
    pub const fn with_shading_mode(mut self, mode: MeshShadingMode) -> Self {
        self.shading_mode = mode;
        self
    }

    /// Sets the displayed projection mode.
    #[must_use]
    pub const fn with_projection(mut self, projection: ProjectionMode) -> Self {
        self.projection = projection;
        self
    }

    /// Sets the active toggle state for the ground grid button.
    #[must_use]
    pub const fn with_show_grid(mut self, show_grid: bool) -> Self {
        self.show_grid = show_grid;
        self
    }

    /// Sets the active toggle state for the AABB wireframe button.
    #[must_use]
    pub const fn with_show_aabb(mut self, show_aabb: bool) -> Self {
        self.show_aabb = show_aabb;
        self
    }

    /// Sets the active toggle state for the turntable button.
    #[must_use]
    pub const fn with_turntable_enabled(mut self, enabled: bool) -> Self {
        self.turntable_enabled = enabled;
        self
    }

    /// Sets the anchor position inside the host viewport.
    #[must_use]
    pub const fn with_anchor(mut self, anchor: Viewport3DHudAnchor) -> Self {
        self.anchor = anchor;
        self
    }

    /// Sets the inset margin from the host viewport edges.
    #[must_use]
    pub fn with_margin(mut self, margin: f32) -> Self {
        self.margin = if margin.is_finite() && margin >= 0.0 {
            margin
        } else {
            VIEWPORT_3D_TOOLBAR_DEFAULT_MARGIN
        };
        self
    }

    /// Sets the base draw-order key.
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// Sets the hovered action for hover feedback.
    #[must_use]
    pub const fn with_hovered_action(mut self, action: Option<Viewport3DToolbarAction>) -> Self {
        self.hovered_action = action;
        self
    }

    /// Sets the pressed/active action for press feedback.
    #[must_use]
    pub const fn with_active_action(mut self, action: Option<Viewport3DToolbarAction>) -> Self {
        self.active_action = action;
        self
    }

    /// Enables or disables interactive hit regions.
    #[must_use]
    pub const fn with_interactive(mut self, interactive: bool) -> Self {
        self.interactive = interactive;
        self
    }

    /// Sets custom display labels (for i18n customization).
    #[must_use]
    pub const fn with_labels(mut self, labels: Viewport3DToolbarLabels<'a>) -> Self {
        self.labels = labels;
        self
    }

    /// Sets the accessibility label.
    #[must_use]
    pub const fn with_alt(mut self, alt: &'a str) -> Self {
        self.alt = alt;
        self
    }

    /// Computes the full floating pill bounding rectangle inside `host_rect`.
    #[must_use]
    pub fn toolbar_rect(&self, host_rect: Rect) -> Rect {
        let margin = if self.margin.is_finite() && self.margin >= 0.0 {
            self.margin
        } else {
            VIEWPORT_3D_TOOLBAR_DEFAULT_MARGIN
        };
        let total_btn_w: f32 = Viewport3DToolbarAction::ALL
            .iter()
            .map(|a| a.default_button_width())
            .sum();
        let natural_w = PILL_PADDING * 2.0
            + total_btn_w
            + BUTTON_GAP * (Viewport3DToolbarAction::ALL.len() as f32 - 1.0);
        let max_w = (host_rect.width() - margin * 2.0).max(120.0);
        let pill_w = natural_w.min(max_w);
        anchor_hud_rect(
            host_rect,
            Vec2::new(pill_w, PILL_HEIGHT),
            self.anchor,
            margin,
        )
    }

    /// Computes the 7 button rectangles in [`Viewport3DToolbarAction::ALL`] order.
    #[must_use]
    pub fn button_rects(&self, host_rect: Rect) -> [Rect; 7] {
        let pill = self.toolbar_rect(host_rect);
        let inner_w = (pill.width() - PILL_PADDING * 2.0).max(1.0);
        let gaps_w = BUTTON_GAP * (Viewport3DToolbarAction::ALL.len() as f32 - 1.0);
        let natural_btn_w: f32 = Viewport3DToolbarAction::ALL
            .iter()
            .map(|a| a.default_button_width())
            .sum();
        let scale = ((inner_w - gaps_w) / natural_btn_w.max(1.0)).clamp(0.25, 1.0);

        let mut rects = [Rect::ZERO; 7];
        let mut cursor_x = pill.origin.x + PILL_PADDING;
        let btn_y = pill.origin.y + PILL_PADDING;
        for (idx, action) in Viewport3DToolbarAction::ALL.iter().enumerate() {
            let w = (action.default_button_width() * scale).max(12.0);
            rects[idx] = Rect::new(cursor_x, btn_y, w, BUTTON_HEIGHT);
            cursor_x += w + BUTTON_GAP;
        }
        rects
    }

    #[must_use]
    const fn action_selected(&self, action: Viewport3DToolbarAction) -> bool {
        match action {
            Viewport3DToolbarAction::CycleShading => {
                !matches!(self.shading_mode, MeshShadingMode::SolidLit)
            }
            Viewport3DToolbarAction::ToggleProjection => {
                matches!(self.projection, ProjectionMode::Orthographic)
            }
            Viewport3DToolbarAction::ToggleGrid => self.show_grid,
            Viewport3DToolbarAction::ToggleAabb => self.show_aabb,
            Viewport3DToolbarAction::ToggleTurntable => self.turntable_enabled,
            Viewport3DToolbarAction::ResetCamera | Viewport3DToolbarAction::FocusBounds => false,
        }
    }

    #[must_use]
    const fn action_label(&self, action: Viewport3DToolbarAction) -> &'a str {
        match action {
            Viewport3DToolbarAction::CycleShading => self.labels.shading_label(self.shading_mode),
            Viewport3DToolbarAction::ToggleProjection => {
                self.labels.projection_label(self.projection)
            }
            Viewport3DToolbarAction::ToggleGrid => self.labels.grid,
            Viewport3DToolbarAction::ToggleAabb => self.labels.aabb,
            Viewport3DToolbarAction::ToggleTurntable => self.labels.turntable,
            Viewport3DToolbarAction::ResetCamera => self.labels.reset_camera,
            Viewport3DToolbarAction::FocusBounds => self.labels.focus_bounds,
        }
    }
}

/// Emits primitives and hit regions for [`Viewport3DToolbarDesc`] without text glyph shaping.
#[must_use]
pub fn emit_viewport_3d_toolbar(
    node: u64,
    host_rect: Rect,
    desc: &Viewport3DToolbarDesc<'_>,
    state: ControlState,
) -> WidgetOutput {
    emit_viewport_3d_toolbar_with_shaper(node, host_rect, desc, state, |_, _, _| Vec::new())
}

/// Emits primitives and hit regions for [`Viewport3DToolbarDesc`] with a custom text shaper.
#[must_use]
pub fn emit_viewport_3d_toolbar_with_shaper<F>(
    node: u64,
    host_rect: Rect,
    desc: &Viewport3DToolbarDesc<'_>,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    let valid_host = host_rect.origin.x.is_finite()
        && host_rect.origin.y.is_finite()
        && host_rect.size.x.is_finite()
        && host_rect.size.y.is_finite()
        && host_rect.size.x > 4.0
        && host_rect.size.y > 4.0;
    if !valid_host {
        return WidgetOutput::default();
    }

    let opacity = if state.disabled { 0.45 } else { 1.0 };
    let pill_rect = desc.toolbar_rect(host_rect);
    let btn_rects = desc.button_rects(host_rect);
    let base_z = desc.z;
    let btn_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);

    let mut primitives = Vec::with_capacity(16);
    let mut payloads: Vec<GpuPayload> = Vec::new();
    let mut sub_hits = Vec::with_capacity(8);

    // Floating pill backdrop.
    let mut pill = outlined(
        pill_rect,
        PILL_RADIUS,
        Token::SURFACE_RAISED,
        Token::OUTLINE,
        1.0,
        4.0,
        base_z,
    );
    pill.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(base_z, opacity);
    primitives.push(pill);

    let active_interactive = desc.interactive && !state.disabled;

    // Background hit region blocks underlying viewport orbit/pan even on pill padding/gaps.
    let bg_hit = active_interactive.then(|| {
        HitRegion::new(
            node.wrapping_add(VIEWPORT_3D_TOOLBAR_BG_SUB_OFFSET),
            CONTROL_LAYER,
            u32::from(base_z),
            pill_rect,
        )
        .with_shape(Shape::Rounded {
            radii: [PILL_RADIUS; 4],
            corner_n: 2.0,
        })
        .with_cursor(CursorKind::Default)
    });
    if let Some(ref hit) = bg_hit {
        sub_hits.push(hit.clone());
    }

    for (idx, action) in Viewport3DToolbarAction::ALL.iter().enumerate() {
        let btn_rect = btn_rects[idx];
        let selected = desc.action_selected(*action);
        let hovered = desc.hovered_action == Some(*action);
        let active = desc.active_action == Some(*action);
        let (fill, border, text_tok) = if selected {
            (Token::ACCENT, Token::ACCENT, Token::ON_ACCENT)
        } else if active {
            (Token::PRESSED, Token::OUTLINE_STRONG, Token::TEXT_PRIMARY)
        } else if hovered {
            (Token::HOVER, Token::OUTLINE_STRONG, Token::TEXT_PRIMARY)
        } else {
            (Token::SURFACE_SUNKEN, Token::NONE, Token::TEXT_PRIMARY)
        };
        let mut bg = instance(
            btn_rect,
            [BUTTON_RADIUS; 4],
            fill,
            border,
            if border == Token::NONE { 0.0 } else { 1.0 },
            0.0,
            PrimType::RoundedRect,
            SubElement::Background,
            btn_z,
        );
        bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(btn_z, opacity);
        primitives.push(bg);

        let label = desc.action_label(*action);
        let font_size = 11.0;
        let est_w = (label.chars().count() as f32 * 6.0).min(btn_rect.width() - 6.0);
        let text_origin = Vec2::new(
            btn_rect.origin.x + ((btn_rect.width() - est_w) * 0.5).max(3.0),
            btn_rect.origin.y + (btn_rect.height() - font_size * 1.2) * 0.5,
        );
        let quads = shape(label, text_origin, font_size);
        glyphs_with_opacity(
            &quads,
            text_tok,
            opacity,
            text_z,
            &mut primitives,
            &mut payloads,
        );

        if active_interactive {
            sub_hits.push(
                HitRegion::new(
                    action.hit_node(node),
                    CONTROL_LAYER,
                    u32::from(btn_z),
                    btn_rect,
                )
                .with_shape(Shape::Rounded {
                    radii: [BUTTON_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer),
            );
        }
    }

    let mut a11y =
        A11yNode::new(Role::Toolbar, desc.alt.to_owned(), pill_rect).disabled(state.disabled);
    if active_interactive {
        a11y = a11y.clickable();
    }

    WidgetOutput {
        primitives,
        payloads,
        hit: active_interactive.then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), pill_rect)
                .with_shape(Shape::Rounded {
                    radii: [PILL_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Default)
        }),
        sub_hits: sub_hits.into(),
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}
