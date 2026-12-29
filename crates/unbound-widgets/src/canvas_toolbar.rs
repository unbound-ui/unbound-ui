
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CommandId, CursorKind, HitRegion, InputChord, ShortcutDisplaySpec};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::{
    CornerContext, FloatingMetrics, FloatingSpacingPreset, SurfaceOverride, SurfaceStyle,
    TabActiveStyle, Token,
};

use crate::avoidance::{
    AvoidanceItem, AvoidanceLayerId, AvoidanceLayoutConfig, LayeredAvoidanceSolver,
};
use crate::overlay::{BackdropRequest, OverlayKind, Placement};
use crate::primitive::{outlined, surface};
use crate::style_patch::{
    StylePatch, WidgetStyleDefaults, WidgetStyleKind, resolve_patch_with_defaults,
};
use crate::surface_chrome::{
    FloatingSurfaceRecipe, FloatingSurfaceSpec, FloatingTintPreset, OverlayElevationTier,
    ResolvedFloatingSurface, SurfaceChrome,
};
use crate::switch::CONTROL_LAYER;
use crate::tooltip::TooltipDesc;
use crate::{ControlState, OverlaySurface, WidgetOutput};

pub const TOOLBAR_HEIGHT: f32 = 46.0;
pub const TOOL_BUTTON: f32 = 32.0;
pub const TOOL_GAP: f32 = 3.0;
pub const ZOOM_WIDTH: f32 = 72.0;
pub const TOOLBAR_BLUR: f32 = 24.0;
pub const ZOOM_RANGE: (f32, f32) = (0.05, 64.0);

const SEPARATOR_MARGIN: f32 = 10.0;

#[must_use]
fn default_floating_metrics() -> FloatingMetrics {
    FloatingMetrics::for_preset(
        FloatingSpacingPreset::Standard,
        CornerContext::default(),
        1.0,
    )
}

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
    pub metrics: FloatingMetrics,
    pub floating_surface: Option<FloatingSurfaceSpec>,
    pub active_style: TabActiveStyle,
    pub style_patch: StylePatch,
    pub z: u16,
}

impl CanvasToolbarDesc {
    #[must_use]
    pub fn new(viewport: Rect) -> Self {
        let metrics = default_floating_metrics();
        Self {
            viewport,
            bottom_margin: metrics.edge_inset,
            backdrop_blur: TOOLBAR_BLUR,
            metrics,
            floating_surface: None,
            active_style: TabActiveStyle::AdaptiveMonochrome,
            style_patch: StylePatch::default(),
            z: 890,
        }
    }

    #[must_use]
    pub const fn with_metrics(mut self, metrics: FloatingMetrics) -> Self {
        self.metrics = metrics;
        self.bottom_margin = metrics.edge_inset;
        self
    }

    #[must_use]
    pub const fn with_floating_surface(mut self, surface: ResolvedFloatingSurface) -> Self {
        self.floating_surface = Some(FloatingSurfaceSpec::Resolved(surface));
        self
    }

    #[must_use]
    pub const fn with_floating_recipe(
        mut self,
        preset: FloatingTintPreset,
        recipe: FloatingSurfaceRecipe,
    ) -> Self {
        self.floating_surface = Some(FloatingSurfaceSpec::Recipe { preset, recipe });
        self.backdrop_blur = recipe.blur_radius;
        self
    }

    #[must_use]
    pub const fn with_floating_spec(mut self, spec: FloatingSurfaceSpec) -> Self {
        self.floating_surface = Some(spec);
        self
    }

    #[must_use]
    pub const fn with_active_style(mut self, active_style: TabActiveStyle) -> Self {
        self.active_style = active_style;
        self
    }

    #[must_use]
    pub const fn with_style_patch(mut self, patch: StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    #[must_use]
    pub fn width(&self) -> f32 {
        let tools = CanvasTool::ALL.len() as f32;
        let pad_x = self.metrics.bar_pad;
        let btn = self.metrics.ctrl_h;
        let gap = self.metrics.btn_gap;
        let separator = self.metrics.cluster_gap * 2.0 + 1.0;
        pad_x * 2.0 + tools * btn + (tools - 1.0) * gap + separator + ZOOM_WIDTH
    }

    #[must_use]
    pub fn rect(&self) -> Rect {
        let clamped_w = self.width().min(self.viewport.width().max(0.0));
        let bar_h = self.metrics.bar_h;
        Rect::new(
            self.viewport.center().x - clamped_w * 0.5,
            self.viewport.max().y - self.bottom_margin - bar_h,
            clamped_w,
            bar_h,
        )
    }

    #[must_use]
    pub fn tool_rect(&self, tool: CanvasTool) -> Rect {
        let index = CanvasTool::ALL
            .iter()
            .position(|item| *item == tool)
            .unwrap_or_default() as f32;
        let rect = self.rect();
        let btn = self.metrics.ctrl_h;
        let gap = self.metrics.btn_gap;
        Rect::new(
            rect.origin.x + self.metrics.bar_pad + index * (btn + gap),
            rect.origin.y + (self.metrics.bar_h - btn) * 0.5,
            btn,
            btn,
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
        let rect = self.rect();
        let btn = self.metrics.ctrl_h;
        Rect::new(
            rect.max().x - self.metrics.bar_pad - ZOOM_WIDTH,
            rect.origin.y + (self.metrics.bar_h - btn) * 0.5,
            ZOOM_WIDTH,
            btn,
        )
    }

    #[must_use]
    pub fn fit_rect(&self) -> Rect {
        let zoom = self.zoom_rect();
        Rect::new(zoom.origin.x, zoom.origin.y, self.metrics.ctrl_h, zoom.size.y)
    }

    #[must_use]
    pub fn separator_rect(&self) -> Rect {
        let last = self.tool_rect(CanvasTool::ALL[CanvasTool::ALL.len() - 1]);
        let rect = self.rect();
        Rect::new(
            last.max().x + self.metrics.cluster_gap,
            rect.origin.y + SEPARATOR_MARGIN,
            1.0,
            (self.metrics.bar_h - SEPARATOR_MARGIN * 2.0).max(0.0),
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

    fn build_surface_chrome(&self, node: u64, rect: Rect, z: u16, radius: f32) -> SurfaceChrome {
        let mut chrome = SurfaceChrome::overlay(rect, z)
            .with_node(node)
            .with_radius(radius)
            .with_elevation(OverlayElevationTier::Island)
            .with_floating_spec(self.floating_surface);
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
    emit_canvas_toolbar_with_defaults(
        node,
        desc,
        state,
        glyphs,
        control,
        &WidgetStyleDefaults::default(),
    )
}

#[must_use]
pub fn emit_canvas_toolbar_with_defaults(
    node: u64,
    desc: &CanvasToolbarDesc,
    state: &CanvasToolbarState,
    glyphs: &[GlyphQuad],
    control: ControlState,
    defaults: &WidgetStyleDefaults,
) -> CanvasToolbarOutput {
    let resolved_patch = resolve_patch_with_defaults(
        desc.style_patch,
        Some(defaults),
        WidgetStyleKind::CanvasToolbar,
    );
    let bar_radius = resolved_patch
        .radius
        .unwrap_or(desc.metrics.bar_outer_radius);
    let btn_radius = desc.metrics.cluster_radius;
    let pad_x = desc.metrics.bar_pad;
    let rect = desc.rect();
    let mut chrome = desc.build_surface_chrome(node, rect, desc.z, bar_radius);
    if let Some(border_width) = resolved_patch.border_width {
        chrome = chrome.with_border_width(border_width);
    }
    let mut primitives: Vec<GpuPrimitiveInstance> = Vec::with_capacity(CanvasTool::ALL.len() + 2);

    let zoom_r = desc.zoom_rect();
    let zoom_fits =
        zoom_r.origin.x >= rect.origin.x + pad_x && zoom_r.max().x <= rect.max().x - pad_x;
    let tool_right_limit = if zoom_fits {
        zoom_r.origin.x - desc.metrics.cluster_gap * 2.0 - 1.0
    } else {
        rect.max().x - pad_x
    };

    let active_tokens = desc.active_style.tokens();
    let mut tools = Vec::with_capacity(CanvasTool::ALL.len());
    let hovered = control.phase == crate::PointerPhase::Hovered;
    for tool in CanvasTool::ALL {
        let button = desc.tool_rect(tool);
        if button.origin.x < rect.origin.x || button.max().x > tool_right_limit {
            break;
        }
        let active = tool == state.active;
        let slot = if active {
            let border_w = if active_tokens.border_token == Token::NONE {
                0.0
            } else {
                1.0
            };
            outlined(
                button,
                btn_radius,
                active_tokens.fill_token,
                active_tokens.border_token,
                border_w,
                0.0,
                desc.z + 1,
            )
        } else {
            let mut wash = surface(button, btn_radius, Token::HOVER, desc.z + 1);
            wash.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
                wash.depth_u16(),
                if hovered { 1.0 } else { 0.0 },
            );
            wash
        };
        primitives.push(slot);
        tools.push((
            tool,
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), button)
                .with_cursor(CursorKind::Pointer),
        ));
    }

    if zoom_fits {
        let sep_r = Rect::new(
            zoom_r.origin.x - desc.metrics.cluster_gap - 1.0,
            rect.origin.y + SEPARATOR_MARGIN,
            1.0,
            (desc.metrics.bar_h - SEPARATOR_MARGIN * 2.0).max(0.0),
        );
        if !tools.is_empty() && sep_r.origin.x >= rect.origin.x + pad_x {
            primitives.push(surface(sep_r, 0.0, Token::OUTLINE, desc.z + 1));
        }
        primitives.push(surface(
            zoom_r,
            btn_radius,
            Token::CONTROL_FILL,
            desc.z + 1,
        ));
    }

    let mut payloads = Vec::new();
    let active_rect = desc.tool_rect(state.active);
    let active_visible = active_rect.origin.x >= rect.origin.x
        && active_rect.max().x <= tool_right_limit;
    let mut active_glyphs = Vec::new();
    let mut regular_glyphs = Vec::new();
    for glyph in glyphs
        .iter()
        .copied()
        .filter(|q| q.rect.origin.x >= rect.origin.x && q.rect.max().x <= rect.max().x)
    {
        if active_visible && active_rect.contains_point(glyph.rect.center()) {
            active_glyphs.push(glyph);
        } else {
            regular_glyphs.push(glyph);
        }
    }
    crate::primitive::glyphs(
        &regular_glyphs,
        Token::TEXT_PRIMARY,
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );
    crate::primitive::glyphs(
        &active_glyphs,
        active_tokens.text_token,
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
        let d = desc();
        let rect = d.rect();
        assert!((rect.center().x - 640.0).abs() < 0.001);
        assert_eq!(rect.max().y, 720.0 - d.metrics.edge_inset);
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
        assert_eq!(zoom.max().x, desc.rect().max().x - desc.metrics.bar_pad);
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
    fn canvas_toolbar_consumes_floating_metrics_and_active_style_without_bottom_bar() {
        use crate::SceneCollector;
        use crate::surface_chrome::SurfaceContext;
        use unbound_theme::{FloatingTintPreset, ThemeKind};

        let metrics = default_floating_metrics();
        assert_eq!(TOOLBAR_HEIGHT, metrics.bar_h);
        assert_eq!(TOOL_BUTTON, metrics.ctrl_h);
        assert_eq!(TOOL_GAP, metrics.btn_gap);

        let desc = desc();
        assert_eq!(desc.rect().height(), metrics.bar_h);
        assert_eq!(
            desc.separator_rect().height(),
            metrics.bar_h - SEPARATOR_MARGIN * 2.0
        );

        let mut state = CanvasToolbarState::new(1.0);
        state.set_tool(CanvasTool::Pen);
        let emitted = emit_canvas_toolbar(6, &desc, &state, &[], ControlState::default());

        assert_eq!(
            emitted.output.surfaces[0].elevation_shadow,
            OverlayElevationTier::Island.shadow_radius()
        );

        let pen_rect = desc.tool_rect(CanvasTool::Pen);
        assert_eq!(pen_rect.width(), metrics.ctrl_h);
        assert_eq!(pen_rect.height(), metrics.ctrl_h);

        let pen_bg = emitted
            .output
            .primitives
            .iter()
            .find(|p| {
                (p.local_pos[0] - pen_rect.origin.x).abs() < 0.01
                    && (p.local_pos[1] - pen_rect.origin.y).abs() < 0.01
                    && (p.size[0] - metrics.ctrl_h).abs() < 0.01
                    && (p.size[1] - metrics.ctrl_h).abs() < 0.01
            })
            .expect("active tool background slot");
        assert_eq!(
            pen_bg.fill_token_or_uv,
            u32::from(Token::TAB_ACTIVE_FILL_ADAPTIVE.raw())
        );
        assert!(
            !emitted.output.primitives.iter().any(|p| {
                p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
                    && (p.size[1] - 2.0).abs() < 0.01
                    && p.opacity() > 0.01
            }),
            "toolbar must not draw hardcoded 2px bottom primary bar"
        );

        let recipe = FloatingTintPreset::Obsidian.recipe(ThemeKind::Dark);
        let glass_desc = desc.with_floating_recipe(FloatingTintPreset::Obsidian, recipe);
        let glass_out = emit_canvas_toolbar(6, &glass_desc, &state, &[], ControlState::default());
        let mut collector = SceneCollector::default();
        collector.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            supports_backdrop: true,
            ..SurfaceContext::default()
        });
        collector.push(6, glass_out.output);
        assert_eq!(collector.backdrops.len(), 1);
        assert!((collector.backdrops[0].blur - recipe.blur_radius).abs() < 1e-4);
        assert!(
            (collector.backdrops[0]
                .saturation
                .expect("floating backdrop saturation")
                - recipe.saturation)
                .abs()
                < 1e-4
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

    #[test]
    fn canvas_toolbar_preserves_recipe_border_width_and_uses_active_style_glyph_tokens() {
        use crate::SceneCollector;
        use crate::surface_chrome::SurfaceContext;
        use unbound_gpu::data::PrimType;
        use unbound_theme::{FloatingTintPreset, ThemeKind};

        let mut recipe = FloatingTintPreset::Obsidian.recipe(ThemeKind::Dark);
        recipe.border_width = 2.0;
        let base_desc = desc().with_floating_recipe(FloatingTintPreset::Obsidian, recipe);
        let mut state = CanvasToolbarState::new(1.0);
        state.set_tool(CanvasTool::Pen);

        let pen_rect = base_desc.tool_rect(CanvasTool::Pen);
        let select_rect = base_desc.tool_rect(CanvasTool::Select);
        let zoom_rect = base_desc.zoom_rect();
        let make_glyph = |r: Rect| GlyphQuad {
            rect: Rect::new(r.center().x - 4.0, r.center().y - 4.0, 8.0, 8.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        };
        let test_glyphs = [
            make_glyph(select_rect),
            make_glyph(pen_rect),
            make_glyph(zoom_rect),
        ];

        for style in TabActiveStyle::ALL {
            let styled_desc = base_desc.with_active_style(style);
            let emitted =
                emit_canvas_toolbar(6, &styled_desc, &state, &test_glyphs, ControlState::default());

            assert_eq!(emitted.output.surfaces[0].border_width_override, None);

            let mut collector = SceneCollector::default();
            collector.set_surface_context(SurfaceContext {
                theme: ThemeKind::Dark,
                style: SurfaceStyle::Acrylic,
                system_transparency_enabled: true,
                supports_backdrop: true,
                ..SurfaceContext::default()
            });
            collector.push(6, emitted.output);

            let surface_bg = collector
                .primitives
                .iter()
                .find(|p| {
                    p.prim_type() == PrimType::RoundedRect
                        && (p.size[0] - styled_desc.rect().width()).abs() < 0.1
                        && (p.size[1] - styled_desc.rect().height()).abs() < 0.1
                })
                .expect("canvas toolbar surface background");
            assert!((surface_bg.border_width() - 2.0).abs() < 0.05);

            let glyph_prims: Vec<_> = collector
                .primitives
                .iter()
                .filter(|p| p.prim_type() == PrimType::Glyph)
                .collect();
            assert_eq!(glyph_prims.len(), 3);
            assert!(
                glyph_prims
                    .iter()
                    .all(|p| p.fill_token_or_uv != u32::from(Token::HUD_TEXT.raw()))
            );

            let active_glyph = glyph_prims
                .iter()
                .find(|p| (p.local_pos[0] - (pen_rect.center().x - 4.0)).abs() < 0.1)
                .expect("active tool glyph");
            assert_eq!(
                active_glyph.fill_token_or_uv,
                u32::from(style.tokens().text_token.raw())
            );

            for inactive_rect in [select_rect, zoom_rect] {
                let inactive_glyph = glyph_prims
                    .iter()
                    .find(|p| (p.local_pos[0] - (inactive_rect.center().x - 4.0)).abs() < 0.1)
                    .expect("inactive glyph");
                assert_eq!(
                    inactive_glyph.fill_token_or_uv,
                    u32::from(Token::TEXT_PRIMARY.raw())
                );
            }
        }
    }
}
