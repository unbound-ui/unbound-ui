
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CommandId, CursorKind, HitRegion, InputChord, ShortcutDisplaySpec};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::{SurfaceOverride, SurfaceStyle, Token};

use crate::avoidance::{
    AvoidanceItem, AvoidanceLayerId, AvoidanceLayoutConfig, LayeredAvoidanceSolver,
};
use crate::overlay::{BackdropRequest, OverlayKind, Placement};
use crate::primitive::surface;
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome};
use crate::switch::CONTROL_LAYER;
use crate::tooltip::TooltipDesc;
use crate::{ControlState, OverlaySurface, WidgetOutput};

pub const TOOLBAR_HEIGHT: f32 = 36.0;
pub const TOOL_BUTTON: f32 = 28.0;
pub const TOOL_GAP: f32 = 4.0;
pub const ZOOM_WIDTH: f32 = 72.0;
pub const TOOLBAR_BLUR: f32 = 16.0;
pub const ZOOM_RANGE: (f32, f32) = (0.05, 64.0);

const TOOLBAR_RADIUS: f32 = 8.0;
const BUTTON_RADIUS: f32 = 4.0;
const SEPARATOR_MARGIN: f32 = 10.0;
const ACTIVE_INDICATOR_HEIGHT: f32 = 2.0;
const ACTIVE_INDICATOR_INSET_X: f32 = 6.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CanvasTool {
    #[default]
    Select,
    Hand,
    Frame,
    Pen,
    Connect,
    Text,
}

impl CanvasTool {
    pub const ALL: [Self; 6] = [
        Self::Select,
        Self::Hand,
        Self::Frame,
        Self::Pen,
        Self::Connect,
        Self::Text,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::Hand => "Hand",
            Self::Frame => "Frame",
            Self::Pen => "Pen",
            Self::Connect => "Connect",
            Self::Text => "Text",
        }
    }

    #[must_use]
    pub const fn shortcut(self) -> &'static str {
        match self {
            Self::Select => "V",
            Self::Hand => "H",
            Self::Frame => "F",
            Self::Pen => "P",
            Self::Connect => "C",
            Self::Text => "T",
        }
    }

    #[must_use]
    pub fn command_id(self) -> CommandId {
        let id = match self {
            Self::Select => "canvas.tool.select",
            Self::Hand => "canvas.tool.hand",
            Self::Frame => "canvas.tool.frame",
            Self::Pen => "canvas.tool.pen",
            Self::Connect => "canvas.tool.connect",
            Self::Text => "canvas.tool.text",
        };
        CommandId::new(id)
    }

    #[must_use]
    pub fn shortcut_spec(self) -> ShortcutDisplaySpec {
        let ch = match self {
            Self::Select => 'v',
            Self::Hand => 'h',
            Self::Frame => 'f',
            Self::Pen => 'p',
            Self::Connect => 'c',
            Self::Text => 't',
        };
        ShortcutDisplaySpec::from_chord(InputChord::character(ch))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasToolTooltipMeta {
    pub tool: CanvasTool,
    pub anchor: Rect,
    pub command_id: CommandId,
    pub label: &'static str,
    pub shortcut: ShortcutDisplaySpec,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasToolbarDesc {
    pub viewport: Rect,
    pub bottom_margin: f32,
    pub backdrop_blur: f32,
    pub z: u16,
}

impl CanvasToolbarDesc {
    #[must_use]
    pub fn new(viewport: Rect) -> Self {
        Self {
            viewport,
            bottom_margin: 20.0,
            backdrop_blur: TOOLBAR_BLUR,
            z: 890,
        }
    }

    #[must_use]
    pub fn width(&self) -> f32 {
        let tools = CanvasTool::ALL.len() as f32;
        let separator = TOOL_GAP * 2.0 + 1.0;
        8.0 * 2.0 + tools * TOOL_BUTTON + (tools - 1.0) * TOOL_GAP + separator + ZOOM_WIDTH
    }

    #[must_use]
    pub fn rect(&self) -> Rect {
        let clamped_w = self.width().min(self.viewport.width().max(0.0));
        Rect::new(
            self.viewport.center().x - clamped_w * 0.5,
            self.viewport.max().y - self.bottom_margin - TOOLBAR_HEIGHT,
            clamped_w,
            TOOLBAR_HEIGHT,
        )
    }

    #[must_use]
    pub fn tool_rect(&self, tool: CanvasTool) -> Rect {
        let index = CanvasTool::ALL
            .iter()
            .position(|item| *item == tool)
            .unwrap_or_default() as f32;
        Rect::new(
            self.rect().origin.x + 8.0 + index * (TOOL_BUTTON + TOOL_GAP),
            self.rect().origin.y + (TOOLBAR_HEIGHT - TOOL_BUTTON) * 0.5,
            TOOL_BUTTON,
            TOOL_BUTTON,
        )
    }

    #[must_use]
    pub fn tool_tooltip_meta(&self, tool: CanvasTool) -> CanvasToolTooltipMeta {
        CanvasToolTooltipMeta {
            tool,
            anchor: self.tool_rect(tool),
            command_id: tool.command_id(),
            label: tool.label(),
            shortcut: tool.shortcut_spec(),
        }
    }

    #[must_use]
    pub fn tool_tooltip_desc(&self, tool: CanvasTool) -> TooltipDesc {
        TooltipDesc::labeled(self.tool_rect(tool), self.viewport, tool.label())
            .with_placement(Placement::Top)
            .with_shortcut(tool.shortcut_spec())
    }

    #[must_use]
    pub fn all_tool_tooltip_metas(&self) -> [CanvasToolTooltipMeta; 6] {
        [
            self.tool_tooltip_meta(CanvasTool::Select),
            self.tool_tooltip_meta(CanvasTool::Hand),
            self.tool_tooltip_meta(CanvasTool::Frame),
            self.tool_tooltip_meta(CanvasTool::Pen),
            self.tool_tooltip_meta(CanvasTool::Connect),
            self.tool_tooltip_meta(CanvasTool::Text),
        ]
    }

    #[must_use]
    pub fn zoom_rect(&self) -> Rect {
        Rect::new(
            self.rect().max().x - 8.0 - ZOOM_WIDTH,
            self.rect().origin.y + (TOOLBAR_HEIGHT - TOOL_BUTTON) * 0.5,
            ZOOM_WIDTH,
            TOOL_BUTTON,
        )
    }

    #[must_use]
    pub fn fit_rect(&self) -> Rect {
        let zoom = self.zoom_rect();
        Rect::new(zoom.origin.x, zoom.origin.y, TOOL_BUTTON, zoom.size.y)
    }

    #[must_use]
    pub fn separator_rect(&self) -> Rect {
        let last = self.tool_rect(CanvasTool::ALL[CanvasTool::ALL.len() - 1]);
        Rect::new(
            last.max().x + TOOL_GAP,
            self.rect().origin.y + SEPARATOR_MARGIN,
            1.0,
            (TOOLBAR_HEIGHT - SEPARATOR_MARGIN * 2.0).max(0.0),
        )
    }

    #[must_use]
    pub fn avoidance_item(&self, node: u64, priority: i32) -> AvoidanceItem {
        AvoidanceItem::movable(node, AvoidanceLayerId::CHROME, priority, self.rect())
    }

    #[must_use]
    pub fn resolved_rect_avoiding(&self, node: u64, exclusions: &[Rect]) -> Rect {
        let desired = self.rect();
        if desired.width() <= 0.0 || desired.height() <= 0.0 || exclusions.is_empty() {
            return desired;
        }
        let config = AvoidanceLayoutConfig::new(self.viewport)
            .with_safe_insets(8.0, 8.0, 8.0, 8.0)
            .with_exclusion_rects(exclusions.iter().copied());
        let item = self.avoidance_item(node, 0);
        let solution = LayeredAvoidanceSolver::solve(&config, &[item]);
        solution.rect_of(node).unwrap_or(desired)
    }

    fn build_surface_chrome(&self, node: u64, rect: Rect, z: u16) -> SurfaceChrome {
        let mut chrome = SurfaceChrome::overlay(rect, z)
            .with_node(node)
            .with_radius(TOOLBAR_RADIUS)
            .with_elevation(OverlayElevationTier::Island)
            .with_border_width(1.0);
        if self.backdrop_blur <= 0.0 {
            chrome = chrome.with_override(SurfaceOverride::Style(SurfaceStyle::Solid));
        }
        chrome
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CanvasToolbarState {
    pub active: CanvasTool,
    pub zoom: f32,
}

impl CanvasToolbarState {
    #[must_use]
    pub fn new(zoom: f32) -> Self {
        Self {
            active: CanvasTool::Select,
            zoom: zoom.clamp(ZOOM_RANGE.0, ZOOM_RANGE.1),
        }
    }

    pub fn set_tool(&mut self, tool: CanvasTool) {
        self.active = tool;
    }

    pub fn zoom_by(&mut self, factor: f32) -> f32 {
        self.zoom = (self.zoom * factor).clamp(ZOOM_RANGE.0, ZOOM_RANGE.1);
        self.zoom
    }

    #[must_use]
    pub fn zoom_label(&self) -> String {
        format!("{:.0}%", self.zoom * 100.0)
    }
}

#[derive(Clone, Debug)]
pub struct CanvasToolbarOutput {
    pub output: WidgetOutput,
    pub tools: Vec<(CanvasTool, HitRegion)>,
    pub zoom: HitRegion,
    pub fit: HitRegion,
    pub backdrop: Option<BackdropRequest>,
    pub rect: Rect,
}

#[must_use]
pub fn emit_canvas_toolbar(
    node: u64,
    desc: &CanvasToolbarDesc,
    state: &CanvasToolbarState,
    glyphs: &[GlyphQuad],
    control: ControlState,
) -> CanvasToolbarOutput {
    let rect = desc.rect();
    let chrome = desc.build_surface_chrome(node, rect, desc.z);
    let mut primitives: Vec<GpuPrimitiveInstance> = Vec::with_capacity(CanvasTool::ALL.len() + 2);

    let zoom_r = desc.zoom_rect();
    let zoom_fits = zoom_r.origin.x >= rect.origin.x + 8.0 && zoom_r.max().x <= rect.max().x - 8.0;
    let tool_right_limit = if zoom_fits {
        zoom_r.origin.x - TOOL_GAP * 2.0 - 1.0
    } else {
        rect.max().x - 8.0
    };

    let mut tools = Vec::with_capacity(CanvasTool::ALL.len());
    let hovered = control.phase == crate::PointerPhase::Hovered;
    for tool in CanvasTool::ALL {
        let button = desc.tool_rect(tool);
        if button.origin.x < rect.origin.x || button.max().x > tool_right_limit {
            break;
        }
        let active = tool == state.active;
        let slot = if active {
            surface(button, BUTTON_RADIUS, Token::PRIMARY_SOFT, desc.z + 1)
        } else {
            let mut wash = surface(button, BUTTON_RADIUS, Token::HOVER, desc.z + 1);
            wash.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
                wash.depth_u16(),
                if hovered { 1.0 } else { 0.0 },
            );
            wash
        };
        primitives.push(slot);

        let bar_w = (button.width() - ACTIVE_INDICATOR_INSET_X * 2.0).max(4.0);
        let bar_rect = Rect::new(
            button.origin.x + (button.width() - bar_w) * 0.5,
            button.max().y - ACTIVE_INDICATOR_HEIGHT,
            bar_w,
            ACTIVE_INDICATOR_HEIGHT,
        );
        let mut indicator = surface(
            bar_rect,
            ACTIVE_INDICATOR_HEIGHT * 0.5,
            Token::PRIMARY,
            desc.z + 2,
        );
        indicator.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
            indicator.depth_u16(),
            if active { 1.0 } else { 0.0 },
        );
        primitives.push(indicator);
        tools.push((
            tool,
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), button)
                .with_cursor(CursorKind::Pointer),
        ));
    }

    if zoom_fits {
        let sep_r = Rect::new(
            zoom_r.origin.x - TOOL_GAP - 1.0,
            rect.origin.y + SEPARATOR_MARGIN,
            1.0,
            (TOOLBAR_HEIGHT - SEPARATOR_MARGIN * 2.0).max(0.0),
        );
        if !tools.is_empty() && sep_r.origin.x >= rect.origin.x + 8.0 {
            primitives.push(surface(sep_r, 0.0, Token::OUTLINE, desc.z + 1));
        }
        primitives.push(surface(
            zoom_r,
            BUTTON_RADIUS,
            Token::CONTROL_FILL,
            desc.z + 1,
        ));
    }

    let mut payloads = Vec::new();
    let visible_glyphs: Vec<GlyphQuad> = glyphs
        .iter()
        .copied()
        .filter(|q| q.rect.origin.x >= rect.origin.x && q.rect.max().x <= rect.max().x)
        .collect();
    crate::primitive::glyphs(
        &visible_glyphs,
        Token::HUD_TEXT,
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );

    let mut a11y = A11yNode::new(Role::Toolbar, "Canvas tools", rect).disabled(control.disabled);
    a11y.value = format!("{} · {}", state.active.label(), state.zoom_label());

    let sub_hits = if control.disabled {
        Vec::new()
    } else {
        tools.iter().map(|(_, hit)| hit.clone()).collect()
    };

    CanvasToolbarOutput {
        output: WidgetOutput {
            primitives,
            payloads,
            hit: (!control.disabled).then(|| {
                HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), rect)
                    .with_cursor(CursorKind::Pointer)
                    .with_block_ancestor_hover(true)
            }),
            sub_hits: sub_hits.into(),
            a11y: Some(a11y),
            focusable: false,
            ..Default::default()
        }
        .with_surface(chrome),
        tools,
        zoom: HitRegion::new(node ^ 1, CONTROL_LAYER, u32::from(desc.z), desc.zoom_rect())
            .with_cursor(CursorKind::Pointer),
        fit: HitRegion::new(node ^ 2, CONTROL_LAYER, u32::from(desc.z), desc.fit_rect())
            .with_cursor(CursorKind::Pointer),
        backdrop: None,
        rect,
    }
}

#[must_use]
pub fn build_canvas_toolbar_overlay(
    node: u64,
    desc: &CanvasToolbarDesc,
    state: &CanvasToolbarState,
    glyphs: &[GlyphQuad],
    control: ControlState,
) -> CanvasToolbarOutput {
    build_canvas_toolbar_overlay_avoiding(node, desc, state, glyphs, control, &[])
}

#[must_use]
pub fn build_canvas_toolbar_overlay_avoiding(
    node: u64,
    desc: &CanvasToolbarDesc,
    state: &CanvasToolbarState,
    glyphs: &[GlyphQuad],
    control: ControlState,
    exclusions: &[Rect],
) -> CanvasToolbarOutput {
    let base_rect = desc.rect();
    let avoided_rect = desc.resolved_rect_avoiding(node, exclusions);
    let delta = avoided_rect.origin - base_rect.origin;

    let mut positioned = *desc;
    positioned.z = 0;
    positioned.viewport = Rect::new(
        desc.viewport.origin.x + delta.x,
        desc.viewport.origin.y + delta.y,
        desc.viewport.size.x,
        desc.viewport.size.y,
    );

    let shifted_glyphs: Vec<GlyphQuad> = if delta.x == 0.0 && delta.y == 0.0 {
        glyphs.to_vec()
    } else {
        glyphs
            .iter()
            .copied()
            .map(|mut q| {
                q.rect.origin += delta;
                q
            })
            .collect()
    };

    let mut emitted = emit_canvas_toolbar(node, &positioned, state, &shifted_glyphs, control);
    let chrome = emitted.output.surfaces.pop();
    let mut overlay = OverlaySurface::from_widget_output(
        node,
        OverlayKind::FloatingChrome,
        emitted.rect,
        emitted.output,
    );
    if let Some(chrome) = chrome {
        for prim in &mut overlay.primitives {
            let shifted = prim.depth_u16().saturating_add(1);
            prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(shifted, prim.opacity());
        }
        for cmd in &mut overlay.icons {
            cmd.options.z = cmd.options.z.saturating_add(1);
        }
        overlay = overlay.with_surface_chrome(chrome.with_node(node));
    }
    let mut out = WidgetOutput::default();
    out.overlays.push(overlay);
    emitted.output = out;
    emitted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> CanvasToolbarDesc {
        CanvasToolbarDesc::new(Rect::new(0.0, 0.0, 1280.0, 720.0))
    }

    #[test]
    fn the_bar_is_centred_above_the_bottom_edge() {
        let rect = desc().rect();
        assert!((rect.center().x - 640.0).abs() < 0.001);
        assert_eq!(rect.max().y, 720.0 - 20.0);
        assert_eq!(rect.size.y, TOOLBAR_HEIGHT);
    }

    #[test]
    fn tool_buttons_do_not_overlap_and_stay_inside() {
        let desc = desc();
        let mut previous: Option<Rect> = None;
        for tool in CanvasTool::ALL {
            let rect = desc.tool_rect(tool);
            assert!(desc.rect().contains_rect(&rect));
            if let Some(previous) = previous {
                assert!(rect.origin.x >= previous.max().x);
            }
            previous = Some(rect);
        }
    }

    #[test]
    fn the_zoom_readout_is_left_of_the_right_edge() {
        let desc = desc();
        let zoom = desc.zoom_rect();
        assert_eq!(zoom.max().x, desc.rect().max().x - 8.0);
        assert!(desc.separator_rect().origin.x < zoom.origin.x);
        assert!(desc.fit_rect().origin.x >= zoom.origin.x);
    }

    #[test]
    fn tools_and_shortcuts_are_unique() {
        let mut labels: Vec<&str> = CanvasTool::ALL.iter().map(|tool| tool.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), CanvasTool::ALL.len());
        let mut keys: Vec<&str> = CanvasTool::ALL.iter().map(|tool| tool.shortcut()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), CanvasTool::ALL.len());
    }

    #[test]
    fn zoom_is_clamped_and_labelled() {
        let mut state = CanvasToolbarState::new(1.0);
        assert_eq!(state.zoom_by(2.0), 2.0);
        assert_eq!(state.zoom_label(), "200%");
        state.zoom_by(1000.0);
        assert_eq!(state.zoom, ZOOM_RANGE.1);
        state.zoom_by(0.0001);
        assert_eq!(state.zoom, ZOOM_RANGE.0);
    }

    #[test]
    fn the_emitter_reports_every_button_and_the_blur() {
        use crate::surface_chrome::{SurfaceContext, SurfaceRole};
        use crate::SceneCollector;
        use unbound_theme::ThemeKind;

        let desc = desc();
        let state = CanvasToolbarState::new(1.0);
        let output = emit_canvas_toolbar(6, &desc, &state, &[], ControlState::default());
        assert_eq!(output.tools.len(), CanvasTool::ALL.len());
        assert_eq!(output.rect, desc.rect());
        assert!(
            output.backdrop.is_none(),
            "backdrop must be resolved via SurfaceChrome::overlay instead of standalone BackdropRequest"
        );
        assert_eq!(output.output.surfaces.len(), 1);
        assert_eq!(output.output.surfaces[0].role, SurfaceRole::Overlay);
        let a11y = output.output.a11y.clone().expect("toolbar");
        assert_eq!(a11y.role, Role::Toolbar);
        assert!(a11y.value.contains("Select"));

        let mut collector = SceneCollector::default();
        collector.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            supports_backdrop: true,
            ..SurfaceContext::default()
        });
        collector.push(6, output.output);
        assert_eq!(collector.backdrops.len(), 1);
    }

    #[test]
    fn switching_tools_updates_the_state() {
        let mut state = CanvasToolbarState::new(1.0);
        state.set_tool(CanvasTool::Pen);
        assert_eq!(state.active, CanvasTool::Pen);
    }

    #[test]
    fn canvas_toolbar_background_blocks_ancestor_hover_to_stage() {
        use unbound_input::{PointerConfig, Router};

        let desc = desc();
        let state = CanvasToolbarState::new(1.0);
        let emitted = emit_canvas_toolbar(6, &desc, &state, &[], ControlState::default());
        let bar_hit = emitted.output.hit.clone().expect("canvas toolbar hit");
        assert!(bar_hit.block_ancestor_hover);

        let stage_hit =
            HitRegion::new(9001, CONTROL_LAYER, 1, desc.viewport).with_ancestor_hover(true);
        let mut collector = crate::SceneCollector::default();
        collector.push(
            9001,
            WidgetOutput {
                hit: Some(stage_hit),
                ..WidgetOutput::default()
            },
        );
        collector.push(6, emitted.output);

        let mut router = Router::new(PointerConfig::default());
        router.set_regions(collector.regions);
        let _ = router.pointer_move(desc.rect().center());
        assert_eq!(router.hover(), Some(6));
        assert!(!router.is_hovered(9001));
    }

    #[test]
    fn canvas_toolbar_overlay_uses_floating_chrome_surface_chrome_and_avoidance() {
        use crate::surface_chrome::{SurfaceContext, SurfaceRole};
        use crate::SceneCollector;
        use unbound_theme::ThemeKind;

        let desc = desc();
        let state = CanvasToolbarState::new(1.0);
        let emitted = build_canvas_toolbar_overlay(6, &desc, &state, &[], ControlState::default());
        assert!(emitted.backdrop.is_none());
        assert_eq!(emitted.output.overlays.len(), 1);
        let ov = &emitted.output.overlays[0];
        assert_eq!(ov.kind, OverlayKind::FloatingChrome);
        assert!(ov.backdrop.is_none());
        let chrome = ov
            .surface_chrome
            .expect("CanvasToolbar overlay must carry SurfaceChrome::overlay");
        assert_eq!(chrome.role, SurfaceRole::Overlay);

        let mut acrylic = SceneCollector::default();
        acrylic.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            supports_backdrop: true,
            ..SurfaceContext::default()
        });
        acrylic.push(
            6,
            build_canvas_toolbar_overlay(6, &desc, &state, &[], ControlState::default()).output,
        );
        assert_eq!(acrylic.backdrops.len(), 1);
        assert!(acrylic.primitives[0].opacity() < 1.0);

        let mut flat = SceneCollector::default();
        flat.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Flat,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        flat.push(
            6,
            build_canvas_toolbar_overlay(6, &desc, &state, &[], ControlState::default()).output,
        );
        assert!(flat.backdrops.is_empty());
        assert_eq!(flat.primitives[0].opacity(), 1.0);
        assert_eq!(flat.primitives[0].shadow_blur, 0);

        let mut hc = SceneCollector::default();
        hc.set_surface_context(SurfaceContext {
            theme: ThemeKind::HighContrast,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        hc.push(
            6,
            build_canvas_toolbar_overlay(6, &desc, &state, &[], ControlState::default()).output,
        );
        assert!(hc.backdrops.is_empty());
        assert_eq!(hc.primitives[0].opacity(), 1.0);

        let blocker = desc.rect();
        let avoided = build_canvas_toolbar_overlay_avoiding(
            6,
            &desc,
            &state,
            &[],
            ControlState::default(),
            &[blocker],
        );
        assert_eq!(avoided.output.overlays.len(), 1);
        assert!(
            !avoided.rect.intersects(&blocker),
            "avoided toolbar {:?} must not overlap blocker {:?}",
            avoided.rect,
            blocker
        );
    }

    #[test]
    fn canvas_toolbar_compact_36dp_geometry_and_soft_bottom_accent_selection() {
        assert_eq!(TOOLBAR_HEIGHT, 36.0);
        assert_eq!(TOOL_BUTTON, 28.0);

        let desc = desc();
        assert_eq!(desc.rect().height(), 36.0);
        assert_eq!(desc.separator_rect().height(), 16.0);

        let mut state = CanvasToolbarState::new(1.0);
        state.set_tool(CanvasTool::Pen);
        let emitted = emit_canvas_toolbar(6, &desc, &state, &[], ControlState::default());

        assert_eq!(
            emitted.output.surfaces[0].elevation_shadow,
            OverlayElevationTier::Island.shadow_radius()
        );

        let pen_rect = desc.tool_rect(CanvasTool::Pen);
        assert_eq!(pen_rect.width(), 28.0);
        assert_eq!(pen_rect.height(), 28.0);

        let pen_bg = emitted
            .output
            .primitives
            .iter()
            .find(|p| {
                (p.local_pos[0] - pen_rect.origin.x).abs() < 0.01
                    && (p.local_pos[1] - pen_rect.origin.y).abs() < 0.01
                    && (p.size[0] - 28.0).abs() < 0.01
                    && (p.size[1] - 28.0).abs() < 0.01
            })
            .expect("active tool background slot");
        assert_eq!(pen_bg.fill_token_or_uv, u32::from(Token::PRIMARY_SOFT.raw()));
        assert_ne!(pen_bg.fill_token_or_uv, u32::from(Token::PRIMARY.raw()));

        let active_bar = emitted
            .output
            .primitives
            .iter()
            .find(|p| {
                p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
                    && (p.size[1] - 2.0).abs() < 0.01
                    && p.opacity() > 0.99
            })
            .expect("active tool 2px bottom Accent indicator bar");
        assert!(
            (active_bar.local_pos[1] + active_bar.size[1] - pen_rect.max().y).abs() < 0.01,
            "indicator bar must align with bottom of active tool button"
        );

        let mut other_state = CanvasToolbarState::new(1.0);
        other_state.set_tool(CanvasTool::Select);
        let other_emitted =
            emit_canvas_toolbar(6, &desc, &other_state, &[], ControlState::default());
        assert_eq!(
            emitted.output.primitives.len(),
            other_emitted.output.primitives.len()
        );
    }
}
