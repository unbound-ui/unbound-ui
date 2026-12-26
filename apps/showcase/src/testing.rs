use unbound_headless::Report;
use unbound_headless::driver::{ClickReport, TestApp};
use unbound_input::PointerEvent;
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_world::NodeId;

use crate::button::{self, ButtonDesc, ButtonVisualState};
use crate::gallery::{self, Labels};

pub const VIEWPORT: (f32, f32) = (1280.0, 720.0);

pub struct ButtonHarness {
    pub app: TestApp,
    pub labels: Labels,
    pub desc: ButtonDesc,
    pub node: NodeId,
    pub count: u32,
    pub disabled: bool,
    pub glyphs: Vec<GlyphQuad>,
    pub scene: gallery::Gallery,
    baked: ButtonVisualState,
    baked_count: u32,
}

#[must_use]
pub fn same_colour_overlay_scene(viewport: (f32, f32)) -> gallery::Gallery {
    let palette = gallery::palette();
    let mut scene = gallery::Gallery::new();
    scene.camera = unbound_gpu::Camera::ui(viewport, 1.0);
    scene.rect(
        0.0,
        0.0,
        viewport.0,
        viewport.1,
        0.0,
        palette.surface,
        0,
        0.0,
        0.0,
        0,
    );
    scene.rect(
        40.0,
        40.0,
        viewport.0 - 80.0,
        viewport.1 - 80.0,
        28.0,
        palette.surface,
        0,
        0.0,
        0.0,
        1,
    );
    scene
}

impl Default for ButtonHarness {
    fn default() -> Self {
        Self::new()
    }
}

impl ButtonHarness {
    #[must_use]
    pub fn new() -> Self {
        let mut app = TestApp::new(VIEWPORT);
        let desc = ButtonDesc::new(gallery::button_rect(), "Clicked: 0");
        let node = button::insert_button(&mut app.world, desc.rect);
        let mut harness = Self {
            app,
            labels: Labels::new(),
            desc,
            node,
            count: 0,
            disabled: false,
            glyphs: Vec::new(),
            scene: gallery::Gallery::default(),
            baked: ButtonVisualState::default(),
            baked_count: 0,
        };
        harness.rebuild_with(ButtonVisualState::default(), 0);
        harness
    }

    #[must_use]
    pub fn node_key(&self) -> u64 {
        button::node_u64(self.node)
    }

    #[must_use]
    pub fn visual(&self) -> ButtonVisualState {
        let focused = if self.app.focused_key() == Some(self.node_key()) {
            Some(self.node)
        } else {
            None
        };
        button::resolve_state(self.node, &self.app.router, focused, self.disabled)
    }

    #[must_use]
    pub fn screen_center(&self) -> Vec2 {
        self.app.canvas_to_screen(self.desc.rect.center())
    }

    pub fn sync(&mut self) {
        let visual = self.visual();
        if visual != self.baked || self.count != self.baked_count {
            self.rebuild_with(visual, self.count);
        }
    }

    pub fn rebuild_with(&mut self, visual: ButtonVisualState, count: u32) -> &gallery::Gallery {
        let mut desc = ButtonDesc::new(self.desc.rect, format!("Clicked: {count}"));
        desc.radius = self.desc.radius;
        desc.font_size = self.desc.font_size;
        desc.z = self.desc.z;
        desc.variant = self.desc.variant;
        let (scene, glyphs, regions, semantics) = gallery::build_interactive(
            &mut self.labels,
            &gallery::palette(),
            VIEWPORT,
            &desc,
            button::node_u64(self.node),
            visual,
            count,
        );
        self.scene = scene;
        self.glyphs = glyphs;
        self.app.install(regions, semantics);
        self.baked = visual;
        self.baked_count = count;
        self.disabled = visual.disabled;
        &self.scene
    }

    pub fn hover(&mut self) {
        self.hover_at(self.screen_center());
    }

    pub fn hover_at(&mut self, screen: Vec2) {
        self.app.move_to(screen);
        self.sync();
    }

    pub fn press(&mut self) {
        self.app.pointer_down();
        if self.app.router.pointer().pressed() == Some(button::node_u64(self.node)) {
            self.app.set_focus(Some(self.node));
        }
        self.sync();
    }

    pub fn release(&mut self) -> Vec<PointerEvent> {
        let events = self.app.pointer_up();
        if events
            .iter()
            .any(|event| matches!(event, PointerEvent::Click { target, .. } if *target == button::node_u64(self.node)))
        {
            self.count = self.count.wrapping_add(1);
        }
        self.sync();
        events
    }

    pub fn click(&mut self) -> ClickReport {
        let report = self.app.click(self.screen_center());
        if report.pressed == Some(button::node_u64(self.node)) {
            self.app.set_focus(Some(self.node));
        }
        if report.clicked() == Some(button::node_u64(self.node)) {
            self.count = self.count.wrapping_add(1);
        }
        self.sync();
        report
    }

    pub fn activate(&mut self) {
        self.count = self.count.wrapping_add(1);
        self.sync();
    }

    pub fn set_disabled(&mut self, disabled: bool) {
        self.disabled = disabled;
        self.sync();
    }

    #[must_use]
    pub fn generation(&self) -> u64 {
        self.app.generation()
    }

    pub fn focus(&mut self) {
        self.app.set_focus(Some(self.node));
        self.sync();
    }

    pub fn blur(&mut self) {
        self.app.set_focus(None);
        self.sync();
    }

    #[must_use]
    pub fn label(&self) -> &str {
        &self.app.semantics_node(self.node).label
    }

    #[must_use]
    pub fn value(&self) -> &str {
        &self.app.semantics_node(self.node).value
    }

    #[must_use]
    pub fn frame(&self) -> unbound_headless::Frame {
        let mut desc = ButtonDesc::new(self.desc.rect, format!("Clicked: {}", self.baked_count));
        desc.radius = self.desc.radius;
        desc.font_size = self.desc.font_size;
        desc.z = self.desc.z;
        desc.variant = self.desc.variant;
        gallery::button_frame(VIEWPORT, &desc, &self.glyphs)
    }

    pub fn assert_clean(&self) -> Report {
        self.app.assert_clean(&self.frame())
    }

    #[must_use]
    pub fn rect(&self) -> Rect {
        self.desc.rect
    }
}
