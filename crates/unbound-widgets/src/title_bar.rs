use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{HitRegion, KeyName};
use unbound_math::{Rect, Vec2};
use unbound_theme::{ThemeLut, Token};

use crate::primitive::instance;
use crate::{
    ControlState, PointerPhase, TextCtx, UiWidget, WidgetInputEvent, WidgetOutput, WidgetReduceCtx,
    WidgetReduceOutcome,
};

pub const TITLE_BAR_HEIGHT: f32 = 32.0;

pub const TITLE_BAR_FUSED_HEIGHT: f32 = 48.0;

pub const TITLE_BAR_CAPTION_WIDTH: f32 = 46.0;

const TITLE_BAR_CAPTION_RESERVE: f32 = TITLE_BAR_CAPTION_WIDTH * 3.0;

pub const TITLE_BAR_MIN_DRAG_WIDTH: f32 = 48.0;

pub const TITLE_BAR_CHROME_Z: u16 = 100;

pub const TITLE_BAR_CHROME_RULE_Z: u16 = 101;

pub const TITLE_BAR_CAPTION_Z: u16 = 704;

pub const TITLE_BAR_CAPTION_GLYPH_Z: u16 = 706;

pub const TITLE_BAR_DRAG_ID: u64 = 0xFFFF_FF00;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum TitleBarHeight {
    #[default]
    Compact,
    Tall,
    Custom(f32),
}

impl TitleBarHeight {
    #[must_use]
    pub fn px(self) -> f32 {
        match self {
            Self::Compact => TITLE_BAR_HEIGHT,
            Self::Tall => TITLE_BAR_FUSED_HEIGHT,
            Self::Custom(h) => h.max(24.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TitleBarBackdropMode {
    Auto,
    #[default]
    Transparent,
    SolidSurface,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowCaptionLabels {
    pub minimize: &'static str,
    pub maximize: &'static str,
    pub restore: &'static str,
    pub close: &'static str,
}

impl Default for WindowCaptionLabels {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowCaptionLabels {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            minimize: "Minimize window",
            maximize: "Maximize window",
            restore: "Restore window",
            close: "Close window",
        }
    }

    #[must_use]
    pub const fn minimize(mut self, label: &'static str) -> Self {
        self.minimize = label;
        self
    }

    #[must_use]
    pub const fn maximize(mut self, label: &'static str) -> Self {
        self.maximize = label;
        self
    }

    #[must_use]
    pub const fn restore(mut self, label: &'static str) -> Self {
        self.restore = label;
        self
    }

    #[must_use]
    pub const fn close(mut self, label: &'static str) -> Self {
        self.close = label;
        self
    }

    #[must_use]
    pub const fn label_for(&self, kind: WindowCaptionKind) -> &'static str {
        match kind {
            WindowCaptionKind::Minimize => self.minimize,
            WindowCaptionKind::Maximize { maximized: true } => self.restore,
            WindowCaptionKind::Maximize { maximized: false } => self.maximize,
            WindowCaptionKind::Close => self.close,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TitleBarChrome {
    pub focused: bool,
    pub show_bottom_divider: bool,
    pub transparent_background: bool,
    pub solid_background_token: Token,
    pub left_reserved_width: f32,
    pub right_reserved_width: f32,
    pub caption_reserved_width: f32,
    pub drag_hit_id: Option<u64>,
}

impl Default for TitleBarChrome {
    fn default() -> Self {
        Self::new(true)
    }
}

impl TitleBarChrome {
    #[must_use]
    pub const fn new(focused: bool) -> Self {
        Self {
            focused,
            show_bottom_divider: false,
            transparent_background: true,
            solid_background_token: Token::HEADER_BG,
            left_reserved_width: 0.0,
            right_reserved_width: 0.0,
            caption_reserved_width: TITLE_BAR_CAPTION_RESERVE,
            drag_hit_id: None,
        }
    }

    #[must_use]
    pub fn from_desc(desc: &TitleBarDesc, focused: bool) -> Self {
        Self::from_desc_with_backdrop(desc, focused, false)
    }

    #[must_use]
    pub fn from_desc_with_backdrop(
        desc: &TitleBarDesc,
        focused: bool,
        backdrop_active: bool,
    ) -> Self {
        let caption = desc.caption_buttons(focused);
        Self {
            focused,
            show_bottom_divider: desc.show_bottom_divider,
            transparent_background: desc.resolve_transparent(backdrop_active),
            solid_background_token: Token::HEADER_BG,
            left_reserved_width: desc.left_reserved_width.max(0.0),
            right_reserved_width: desc.right_reserved_width.max(0.0),
            caption_reserved_width: caption.total_width(),
            drag_hit_id: Some(desc.id),
        }
    }

    #[must_use]
    pub fn resolve_solid_background_token(lut: &ThemeLut) -> Token {
        if lut.color(Token::HEADER_BG).a <= 0.001 {
            Token::NONE
        } else {
            Token::HEADER_BG
        }
    }

    #[must_use]
    pub fn with_theme_lut(mut self, lut: &ThemeLut) -> Self {
        self.solid_background_token = Self::resolve_solid_background_token(lut);
        self
    }

    #[must_use]
    pub const fn with_drag_hit_id(mut self, id: u64) -> Self {
        self.drag_hit_id = Some(id);
        self
    }

    #[must_use]
    pub const fn show_bottom_divider(mut self, show: bool) -> Self {
        self.show_bottom_divider = show;
        self
    }

    #[must_use]
    pub const fn transparent_background(mut self, transparent: bool) -> Self {
        self.transparent_background = transparent;
        self
    }

    #[must_use]
    pub fn with_reserved_widths(mut self, left: f32, right: f32) -> Self {
        self.left_reserved_width = left.max(0.0);
        self.right_reserved_width = right.max(0.0);
        self
    }

    #[must_use]
    pub fn with_caption_reserved_width(mut self, width: f32) -> Self {
        self.caption_reserved_width = width.max(0.0);
        self
    }

    #[must_use]
    pub fn drag_rect(&self, rect: Rect) -> Rect {
        let total_w = rect.size.x.max(0.0);
        let min_drag = TITLE_BAR_MIN_DRAG_WIDTH.min(total_w);
        let budget = (total_w - min_drag).max(0.0);
        let total_right = self.caption_reserved_width.max(0.0) + self.right_reserved_width.max(0.0);
        let right_reserve = total_right.min(budget);
        let left_reserve = self
            .left_reserved_width
            .max(0.0)
            .min((budget - right_reserve).max(0.0));
        Rect::new(
            rect.origin.x + left_reserve,
            rect.origin.y,
            (total_w - left_reserve - right_reserve).max(0.0),
            rect.size.y,
        )
    }
}

impl UiWidget for TitleBarChrome {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(1.0, 1.0)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut output = WidgetOutput::default();
        let bg_token = if self.transparent_background {
            Token::NONE
        } else {
            self.solid_background_token
        };
        let mut bg_prim = instance(
            rect,
            [0.0; 4],
            bg_token,
            Token::NONE,
            0.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Background,
            TITLE_BAR_CHROME_Z,
        );
        bg_prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
            TITLE_BAR_CHROME_Z,
            if self.transparent_background || bg_token == Token::NONE {
                0.0
            } else {
                1.0
            },
        );
        output.primitives.push(bg_prim);
        let rule = Rect::new(rect.origin.x, rect.max().y - 1.0, rect.size.x, 1.0);
        let mut rule_prim = instance(
            rule,
            [0.0; 4],
            Token::DIVIDER,
            Token::NONE,
            0.0,
            0.0,
            PrimType::Line,
            SubElement::Background,
            TITLE_BAR_CHROME_RULE_Z,
        );
        rule_prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
            TITLE_BAR_CHROME_RULE_Z,
            if self.show_bottom_divider { 1.0 } else { 0.0 },
        );
        output.primitives.push(rule_prim);
        let drag = self.drag_rect(rect);
        let hit_node = self.drag_hit_id.unwrap_or(node);
        output.hit = Some(HitRegion::new(
            hit_node,
            unbound_input::HitLayer::Canvas,
            0,
            drag,
        ));
        output.a11y = Some(A11yNode::new(Role::TitleBar, "Title bar", rect));
        output
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowCaptionKind {
    Minimize,
    Maximize { maximized: bool },
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowCaptionButton {
    pub kind: WindowCaptionKind,
    pub height: f32,
    pub focused: bool,
    pub labels: WindowCaptionLabels,
}

impl WindowCaptionButton {
    #[must_use]
    pub fn new(kind: WindowCaptionKind, height: f32) -> Self {
        Self {
            kind,
            height: height.max(24.0),
            focused: true,
            labels: WindowCaptionLabels::new(),
        }
    }

    #[must_use]
    pub const fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    #[must_use]
    pub const fn labels(mut self, labels: WindowCaptionLabels) -> Self {
        self.labels = labels;
        self
    }
}

impl UiWidget for WindowCaptionButton {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction {
            activation: unbound_input::ActivationPolicy::Button,
        };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(TITLE_BAR_CAPTION_WIDTH, self.height)
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            match event {
                WidgetInputEvent::PointerDown { .. } => true,
                WidgetInputEvent::Command { id, .. }
                    if id.as_str() == unbound_input::commands::builtin_commands::NAV_CONFIRM =>
                {
                    true
                }
                WidgetInputEvent::KeyDown(chord) if !chord.ctrl && !chord.alt && !chord.meta => {
                    matches!(chord.key, KeyName::Named("Space") | KeyName::Char(' '))
                }
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut output = WidgetOutput::default();
        let active = matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed);
        let pressed = matches!(control.phase, PointerPhase::Pressed);
        let destructive = matches!(self.kind, WindowCaptionKind::Close);
        let bg_token = if destructive {
            if pressed {
                Token::CAPTION_CLOSE_PRESSED
            } else {
                Token::CAPTION_CLOSE_HOVER
            }
        } else if pressed {
            Token::PRESSED
        } else {
            Token::HOVER
        };
        let mut bg = instance(
            rect,
            [0.0; 4],
            bg_token,
            Token::NONE,
            0.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Background,
            TITLE_BAR_CAPTION_Z,
        );
        bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
            TITLE_BAR_CAPTION_Z,
            if active { 1.0 } else { 0.0 },
        );
        output.primitives.push(bg);

        let fg = if destructive && active {
            Token::ON_CAPTION_CLOSE
        } else if self.focused || active {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_DISABLED
        };
        let middle = rect.center();
        match self.kind {
            WindowCaptionKind::Minimize => {
                output.primitives.push(instance(
                    Rect::new(middle.x - 5.0, (middle.y - 0.5).round(), 10.0, 1.0),
                    [0.0; 4],
                    fg,
                    Token::NONE,
                    0.0,
                    0.0,
                    PrimType::RoundedRect,
                    SubElement::Content,
                    TITLE_BAR_CAPTION_GLYPH_Z,
                ));
            }
            WindowCaptionKind::Maximize { maximized } => {
                if maximized {
                    output.primitives.push(instance(
                        Rect::new(middle.x - 5.0, middle.y - 3.0, 8.0, 8.0),
                        [0.0; 4],
                        Token::NONE,
                        fg,
                        1.0,
                        0.0,
                        PrimType::RoundedRect,
                        SubElement::Content,
                        TITLE_BAR_CAPTION_GLYPH_Z,
                    ));
                    output.primitives.push(instance(
                        Rect::new(middle.x - 3.0, middle.y - 5.0, 8.0, 1.0),
                        [0.0; 4],
                        fg,
                        Token::NONE,
                        0.0,
                        0.0,
                        PrimType::RoundedRect,
                        SubElement::Content,
                        TITLE_BAR_CAPTION_GLYPH_Z,
                    ));
                    output.primitives.push(instance(
                        Rect::new(middle.x + 4.0, middle.y - 4.0, 1.0, 7.0),
                        [0.0; 4],
                        fg,
                        Token::NONE,
                        0.0,
                        0.0,
                        PrimType::RoundedRect,
                        SubElement::Content,
                        TITLE_BAR_CAPTION_GLYPH_Z,
                    ));
                } else {
                    let square = Rect::new(middle.x - 5.0, middle.y - 5.0, 10.0, 10.0);
                    output.primitives.push(instance(
                        square,
                        [0.0; 4],
                        Token::NONE,
                        fg,
                        1.0,
                        0.0,
                        PrimType::RoundedRect,
                        SubElement::Content,
                        TITLE_BAR_CAPTION_GLYPH_Z,
                    ));
                }
            }
            WindowCaptionKind::Close => {
                let half = 4.5;
                let strokes = [
                    (
                        (middle.x - half, middle.y - half),
                        (middle.x + half, middle.y + half),
                    ),
                    (
                        (middle.x + half, middle.y - half),
                        (middle.x - half, middle.y + half),
                    ),
                ];
                for (from, to) in strokes {
                    let origin = Rect::new(
                        from.0.min(to.0),
                        from.1.min(to.1),
                        (from.0 - to.0).abs().max(1.0),
                        (from.1 - to.1).abs().max(1.0),
                    );
                    let mut prim = instance(
                        origin,
                        [0.0; 4],
                        fg,
                        Token::NONE,
                        0.0,
                        0.0,
                        PrimType::Curve,
                        SubElement::Content,
                        TITLE_BAR_CAPTION_GLYPH_Z,
                    );
                    let payload = GpuPayload::curve(
                        [from.0 - origin.origin.x, from.1 - origin.origin.y],
                        [
                            (from.0 + to.0) * 0.5 - origin.origin.x,
                            (from.1 + to.1) * 0.5 - origin.origin.y,
                        ],
                        [to.0 - origin.origin.x, to.1 - origin.origin.y],
                        1.25,
                    );
                    prim.extra_payload_idx = output.payloads.len() as u32;
                    output.payloads.push(payload);
                    output.primitives.push(prim);
                }
            }
        }
        if control.focus_visible {
            let ring_rect = Rect::new(
                rect.origin.x + 2.0,
                rect.origin.y + 2.0,
                (rect.size.x - 4.0).max(0.0),
                (rect.size.y - 4.0).max(0.0),
            );
            output.focus_visual = Some(crate::FocusVisualSpec::standard(ring_rect, 2.0));
        }
        let label = self.labels.label_for(self.kind);
        output.hit = Some(HitRegion::new(
            node,
            crate::button::BUTTON_LAYER,
            u32::from(TITLE_BAR_CAPTION_Z),
            rect,
        ));
        output.a11y = Some(A11yNode::new(Role::Button, label, rect).clickable());
        output.focusable = true;
        output.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_activation(unbound_input::ActivationPolicy::Button),
        );
        output
    }
}

pub const TITLE_BAR_MINIMIZE_ID: u64 = 0xFFFF_FF01;

pub const TITLE_BAR_MAXIMIZE_ID: u64 = 0xFFFF_FF02;

pub const TITLE_BAR_CLOSE_ID: u64 = 0xFFFF_FF03;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowCaptionButtons {
    pub height: f32,
    pub button_width: f32,
    pub maximized_override: Option<bool>,
    pub focused: bool,
    pub show_minimize: bool,
    pub show_maximize: bool,
    pub show_close: bool,
    pub minimize_id: u64,
    pub maximize_id: u64,
    pub close_id: u64,
    pub labels: WindowCaptionLabels,
}

impl Default for WindowCaptionButtons {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowCaptionButtons {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            height: TITLE_BAR_HEIGHT,
            button_width: TITLE_BAR_CAPTION_WIDTH,
            maximized_override: None,
            focused: true,
            show_minimize: true,
            show_maximize: true,
            show_close: true,
            minimize_id: TITLE_BAR_MINIMIZE_ID,
            maximize_id: TITLE_BAR_MAXIMIZE_ID,
            close_id: TITLE_BAR_CLOSE_ID,
            labels: WindowCaptionLabels::new(),
        }
    }

    #[must_use]
    pub fn height(mut self, height: f32) -> Self {
        self.height = height.max(24.0);
        self
    }

    #[must_use]
    pub fn button_width(mut self, width: f32) -> Self {
        self.button_width = width.max(24.0);
        self
    }

    #[must_use]
    pub const fn maximized(mut self, maximized: bool) -> Self {
        self.maximized_override = Some(maximized);
        self
    }

    #[must_use]
    pub const fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    #[must_use]
    pub const fn show_minimize(mut self, show: bool) -> Self {
        self.show_minimize = show;
        self
    }

    #[must_use]
    pub const fn show_maximize(mut self, show: bool) -> Self {
        self.show_maximize = show;
        self
    }

    #[must_use]
    pub const fn show_close(mut self, show: bool) -> Self {
        self.show_close = show;
        self
    }

    #[must_use]
    pub const fn minimize_id(mut self, id: u64) -> Self {
        self.minimize_id = id;
        self
    }

    #[must_use]
    pub const fn maximize_id(mut self, id: u64) -> Self {
        self.maximize_id = id;
        self
    }

    #[must_use]
    pub const fn close_id(mut self, id: u64) -> Self {
        self.close_id = id;
        self
    }

    #[must_use]
    pub const fn labels(mut self, labels: WindowCaptionLabels) -> Self {
        self.labels = labels;
        self
    }

    #[must_use]
    pub const fn resolve_maximized(&self, window_maximized: bool) -> bool {
        match self.maximized_override {
            Some(value) => value,
            None => window_maximized,
        }
    }

    #[must_use]
    pub const fn visible_count(&self) -> usize {
        (self.show_minimize as usize) + (self.show_maximize as usize) + (self.show_close as usize)
    }

    #[must_use]
    pub fn total_width(&self) -> f32 {
        self.visible_count() as f32 * self.button_width
    }

    #[must_use]
    pub fn intrinsic_size(&self) -> Vec2 {
        Vec2::new(self.total_width(), self.height)
    }

    #[must_use]
    pub fn buttons(&self, window_maximized: bool) -> Vec<(u64, WindowCaptionButton)> {
        let maximized = self.resolve_maximized(window_maximized);
        let mut list = Vec::with_capacity(self.visible_count());
        if self.show_minimize {
            list.push((
                self.minimize_id,
                WindowCaptionButton::new(WindowCaptionKind::Minimize, self.height)
                    .focused(self.focused)
                    .labels(self.labels),
            ));
        }
        if self.show_maximize {
            list.push((
                self.maximize_id,
                WindowCaptionButton::new(WindowCaptionKind::Maximize { maximized }, self.height)
                    .focused(self.focused)
                    .labels(self.labels),
            ));
        }
        if self.show_close {
            list.push((
                self.close_id,
                WindowCaptionButton::new(WindowCaptionKind::Close, self.height)
                    .focused(self.focused)
                    .labels(self.labels),
            ));
        }
        list
    }

    #[must_use]
    pub fn layout(&self, container: Rect) -> WindowCaptionButtonsLayout {
        let total_w = self.total_width();
        let height = if container.size.y > 0.0 {
            container.size.y
        } else {
            self.height
        };
        if total_w <= 0.0 {
            return WindowCaptionButtonsLayout {
                bounds: Rect::new(container.max().x, container.origin.y, 0.0, height),
                minimize_rect: None,
                maximize_rect: None,
                close_rect: None,
            };
        }
        let start_x = (container.max().x - total_w).max(container.origin.x);
        let mut cursor_x = start_x;
        let minimize_rect = self.show_minimize.then(|| {
            let r = Rect::new(cursor_x, container.origin.y, self.button_width, height);
            cursor_x += self.button_width;
            r
        });
        let maximize_rect = self.show_maximize.then(|| {
            let r = Rect::new(cursor_x, container.origin.y, self.button_width, height);
            cursor_x += self.button_width;
            r
        });
        let close_rect = self.show_close.then(|| {
            let r = Rect::new(cursor_x, container.origin.y, self.button_width, height);
            cursor_x += self.button_width;
            r
        });
        WindowCaptionButtonsLayout {
            bounds: Rect::new(start_x, container.origin.y, cursor_x - start_x, height),
            minimize_rect,
            maximize_rect,
            close_rect,
        }
    }

    #[must_use]
    pub fn frame_hit_contract(&self, container: Rect) -> WindowCaptionFrameHitContract {
        self.layout(container).frame_hit_contract()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WindowCaptionButtonsLayout {
    pub bounds: Rect,
    pub minimize_rect: Option<Rect>,
    pub maximize_rect: Option<Rect>,
    pub close_rect: Option<Rect>,
}

impl WindowCaptionButtonsLayout {
    #[must_use]
    pub const fn frame_hit_contract(&self) -> WindowCaptionFrameHitContract {
        WindowCaptionFrameHitContract::from_maximize_rect(self.maximize_rect)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WindowCaptionFrameHitContract {
    pub title_bar_height: f32,
    pub maximize_button_rect: Rect,
    pub minimize_button_rect: Rect,
    pub close_button_rect: Rect,
}

impl WindowCaptionFrameHitContract {
    #[must_use]
    pub const fn from_maximize_rect(maximize_rect: Option<Rect>) -> Self {
        Self {
            title_bar_height: 0.0,
            maximize_button_rect: match maximize_rect {
                Some(rect) => rect,
                None => Rect::ZERO,
            },
            minimize_button_rect: Rect::ZERO,
            close_button_rect: Rect::ZERO,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowCaptionButtonControlStates {
    pub minimize: ControlState,
    pub maximize: ControlState,
    pub close: ControlState,
}

#[derive(Clone, Debug)]
pub struct WindowCaptionButtonEntry {
    pub node: u64,
    pub kind: WindowCaptionKind,
    pub rect: Rect,
    pub output: WidgetOutput,
}

#[derive(Clone, Debug, Default)]
pub struct WindowCaptionButtonsOutput {
    pub layout: WindowCaptionButtonsLayout,
    pub frame_hit_contract: WindowCaptionFrameHitContract,
    pub entries: Vec<WindowCaptionButtonEntry>,
}

#[must_use]
pub fn emit_window_caption_buttons(
    desc: &WindowCaptionButtons,
    container: Rect,
    window_maximized: bool,
    states: WindowCaptionButtonControlStates,
    text_ctx: &mut TextCtx<'_>,
) -> WindowCaptionButtonsOutput {
    let layout = desc.layout(container);
    let frame_hit_contract = layout.frame_hit_contract();
    let maximized = desc.resolve_maximized(window_maximized);
    let mut entries = Vec::with_capacity(desc.visible_count());

    if let Some(rect) = layout.minimize_rect {
        let kind = WindowCaptionKind::Minimize;
        let widget = WindowCaptionButton::new(kind, rect.size.y)
            .focused(desc.focused)
            .labels(desc.labels);
        let output = widget.emit_laid_out(desc.minimize_id, rect, states.minimize, &(), text_ctx);
        entries.push(WindowCaptionButtonEntry {
            node: desc.minimize_id,
            kind,
            rect,
            output,
        });
    }
    if let Some(rect) = layout.maximize_rect {
        let kind = WindowCaptionKind::Maximize { maximized };
        let widget = WindowCaptionButton::new(kind, rect.size.y)
            .focused(desc.focused)
            .labels(desc.labels);
        let output = widget.emit_laid_out(desc.maximize_id, rect, states.maximize, &(), text_ctx);
        entries.push(WindowCaptionButtonEntry {
            node: desc.maximize_id,
            kind,
            rect,
            output,
        });
    }
    if let Some(rect) = layout.close_rect {
        let kind = WindowCaptionKind::Close;
        let widget = WindowCaptionButton::new(kind, rect.size.y)
            .focused(desc.focused)
            .labels(desc.labels);
        let output = widget.emit_laid_out(desc.close_id, rect, states.close, &(), text_ctx);
        entries.push(WindowCaptionButtonEntry {
            node: desc.close_id,
            kind,
            rect,
            output,
        });
    }

    WindowCaptionButtonsOutput {
        layout,
        frame_hit_contract,
        entries,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TitleBarDesc {
    pub id: u64,
    pub title: String,
    pub subtitle: Option<String>,
    pub height: f32,
    pub maximized: Option<bool>,
    pub backdrop_mode: TitleBarBackdropMode,
    pub caption_labels: WindowCaptionLabels,
    pub show_minimize: bool,
    pub show_maximize: bool,
    pub show_close: bool,
    pub minimize_id: u64,
    pub maximize_id: u64,
    pub close_id: u64,
    pub show_title: bool,
    pub show_bottom_divider: bool,
    pub left_reserved_width: f32,
    pub right_reserved_width: f32,
    pub software_drag: bool,
}

impl Default for TitleBarDesc {
    fn default() -> Self {
        Self::new("Unbound UI")
    }
}

impl TitleBarDesc {
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            id: TITLE_BAR_DRAG_ID,
            title: title.into(),
            subtitle: None,
            height: TITLE_BAR_HEIGHT,
            maximized: None,
            backdrop_mode: TitleBarBackdropMode::Transparent,
            caption_labels: WindowCaptionLabels::new(),
            show_minimize: true,
            show_maximize: true,
            show_close: true,
            minimize_id: TITLE_BAR_MINIMIZE_ID,
            maximize_id: TITLE_BAR_MAXIMIZE_ID,
            close_id: TITLE_BAR_CLOSE_ID,
            show_title: true,
            show_bottom_divider: false,
            left_reserved_width: 0.0,
            right_reserved_width: 0.0,
            software_drag: false,
        }
    }

    #[must_use]
    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    #[must_use]
    pub fn height(mut self, height: f32) -> Self {
        self.height = height.max(24.0);
        self
    }

    #[must_use]
    pub fn height_preset(mut self, preset: TitleBarHeight) -> Self {
        self.height = preset.px();
        self
    }

    #[must_use]
    pub fn with_fused_height(mut self, height: f32) -> Self {
        self.height = height.max(24.0);
        self
    }

    #[must_use]
    pub fn backdrop_mode(mut self, mode: TitleBarBackdropMode) -> Self {
        self.backdrop_mode = mode;
        self
    }

    #[must_use]
    pub fn transparent_background(mut self, transparent: bool) -> Self {
        self.backdrop_mode = if transparent {
            TitleBarBackdropMode::Transparent
        } else {
            TitleBarBackdropMode::SolidSurface
        };
        self
    }

    #[must_use]
    pub fn caption_labels(mut self, labels: WindowCaptionLabels) -> Self {
        self.caption_labels = labels;
        self
    }

    #[must_use]
    pub fn with_locale(self, locale: crate::Locale) -> Self {
        self.caption_labels(WindowCaptionLabels::for_locale(locale))
    }

    #[must_use]
    pub fn has_custom_caption_labels(&self) -> bool {
        self.caption_labels != WindowCaptionLabels::new()
    }

    #[must_use]
    pub fn show_bottom_divider(mut self, show: bool) -> Self {
        self.show_bottom_divider = show;
        self
    }

    #[must_use]
    pub fn with_reserved_widths(mut self, left: f32, right: f32) -> Self {
        self.left_reserved_width = left.max(0.0);
        self.right_reserved_width = right.max(0.0);
        self
    }

    #[must_use]
    pub fn id(mut self, id: u64) -> Self {
        self.id = id;
        self
    }

    #[must_use]
    pub fn maximized(mut self, maximized: bool) -> Self {
        self.maximized = Some(maximized);
        self
    }

    #[must_use]
    pub const fn resolve_maximized(&self, ctx_maximized: bool) -> bool {
        match self.maximized {
            Some(value) => value,
            None => ctx_maximized,
        }
    }

    #[must_use]
    pub const fn resolve_transparent(&self, backdrop_active: bool) -> bool {
        match self.backdrop_mode {
            TitleBarBackdropMode::Auto => backdrop_active,
            TitleBarBackdropMode::Transparent => true,
            TitleBarBackdropMode::SolidSurface => false,
        }
    }

    #[must_use]
    pub fn show_minimize(mut self, show: bool) -> Self {
        self.show_minimize = show;
        self
    }

    #[must_use]
    pub fn show_maximize(mut self, show: bool) -> Self {
        self.show_maximize = show;
        self
    }

    #[must_use]
    pub fn show_close(mut self, show: bool) -> Self {
        self.show_close = show;
        self
    }

    #[must_use]
    pub fn minimize_id(mut self, id: u64) -> Self {
        self.minimize_id = id;
        self
    }

    #[must_use]
    pub fn maximize_id(mut self, id: u64) -> Self {
        self.maximize_id = id;
        self
    }

    #[must_use]
    pub fn close_id(mut self, id: u64) -> Self {
        self.close_id = id;
        self
    }

    #[must_use]
    pub fn show_title(mut self, show: bool) -> Self {
        self.show_title = show;
        self
    }

    #[must_use]
    pub fn software_drag(mut self, enabled: bool) -> Self {
        self.software_drag = enabled;
        self
    }

    #[must_use]
    pub fn caption_buttons(&self, focused: bool) -> WindowCaptionButtons {
        let mut buttons = WindowCaptionButtons::new()
            .height(self.height)
            .focused(focused)
            .show_minimize(self.show_minimize)
            .show_maximize(self.show_maximize)
            .show_close(self.show_close)
            .minimize_id(self.minimize_id)
            .maximize_id(self.maximize_id)
            .close_id(self.close_id)
            .labels(self.caption_labels);
        if let Some(maximized) = self.maximized {
            buttons = buttons.maximized(maximized);
        }
        buttons
    }

    #[must_use]
    pub fn with_caption_buttons(mut self, buttons: WindowCaptionButtons) -> Self {
        self.height = buttons.height;
        self.maximized = buttons.maximized_override;
        self.caption_labels = buttons.labels;
        self.show_minimize = buttons.show_minimize;
        self.show_maximize = buttons.show_maximize;
        self.show_close = buttons.show_close;
        self.minimize_id = buttons.minimize_id;
        self.maximize_id = buttons.maximize_id;
        self.close_id = buttons.close_id;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_ctx<'a>(
        engine: &'a mut unbound_text::TextEngine,
        cache: &'a mut unbound_text::GlyphCache,
    ) -> crate::TextCtx<'a> {
        crate::TextCtx {
            engine,
            cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        }
    }

    #[test]
    fn title_bar_desc_defaults_and_builders() {
        let desc = TitleBarDesc::new("My App")
            .height(42.0)
            .maximized(true)
            .show_minimize(false);
        assert_eq!(desc.title, "My App");
        assert_eq!(desc.height, 42.0);
        assert_eq!(desc.maximized, Some(true));
        assert!(desc.resolve_maximized(false));
        assert!(!desc.show_minimize);
        assert!(desc.show_maximize);
        assert!(desc.show_close);
        assert_eq!(desc.id, TITLE_BAR_DRAG_ID);
        assert_eq!(desc.close_id, TITLE_BAR_CLOSE_ID);
        assert!(desc.show_title);
        assert!(!desc.show_bottom_divider);
        assert_eq!(desc.backdrop_mode, TitleBarBackdropMode::Transparent);
        assert_eq!(desc.left_reserved_width, 0.0);
        assert_eq!(desc.right_reserved_width, 0.0);
    }

    #[test]
    fn title_bar_desc_fused_builders_configure_height_divider_and_reserves() {
        let desc = TitleBarDesc::new("Explorer")
            .with_fused_height(TITLE_BAR_FUSED_HEIGHT)
            .show_bottom_divider(false)
            .with_reserved_widths(120.0, 64.0)
            .show_title(false);
        assert_eq!(desc.height, 48.0);
        assert!(!desc.show_bottom_divider);
        assert_eq!(desc.left_reserved_width, 120.0);
        assert_eq!(desc.right_reserved_width, 64.0);
        assert!(!desc.show_title);
    }

    #[test]
    fn title_bar_desc_id_and_maximized_override_default_to_follow_context() {
        let desc = TitleBarDesc::new("Multi");
        assert_eq!(desc.maximized, None);
        assert!(desc.resolve_maximized(true));
        assert!(!desc.resolve_maximized(false));
        let custom = desc.clone().id(0x1234_5678);
        assert_eq!(custom.id, 0x1234_5678);
        assert_ne!(custom.id, TITLE_BAR_DRAG_ID);
    }

    #[test]
    fn title_bar_chrome_emits_background_band_and_lowest_priority_hit() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut font = text_ctx(&mut engine, &mut cache);
        let rect = Rect::new(0.0, 0.0, 1000.0, TITLE_BAR_HEIGHT);
        let out = TitleBarChrome::new(true)
            .show_bottom_divider(true)
            .transparent_background(false)
            .emit_laid_out(1, rect, ControlState::default(), &(), &mut font);

        assert_eq!(out.primitives.len(), 2);
        assert_eq!(out.primitives[0].depth_u16(), TITLE_BAR_CHROME_Z);
        const { assert!(TITLE_BAR_CHROME_Z > 80) };
        assert_eq!(out.primitives[1].depth_u16(), TITLE_BAR_CHROME_RULE_Z);
        const { assert!(TITLE_BAR_CHROME_RULE_Z > TITLE_BAR_CHROME_Z) };
        assert_eq!(
            out.primitives[1].size[1], 1.0,
            "divider must be exactly 1px"
        );
        assert_eq!(out.primitives[1].opacity(), 1.0);

        let hit = out
            .hit
            .as_ref()
            .expect("the title bar background must emit a hit region as the bubbling origin");
        assert_eq!((hit.layer, hit.z), (unbound_input::HitLayer::Canvas, 0));
        assert_eq!(hit.bounds.origin, rect.origin);
        assert_eq!(hit.bounds.size.y, rect.size.y);
        assert_eq!(
            hit.bounds.size.x,
            rect.size.x - TITLE_BAR_CAPTION_WIDTH * 3.0
        );
    }

    #[test]
    fn fused_title_bar_chrome_hides_divider_and_preserves_minimum_drag_width() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut font = text_ctx(&mut engine, &mut cache);

        let desc = TitleBarDesc::new("Fused")
            .with_fused_height(TITLE_BAR_FUSED_HEIGHT)
            .show_bottom_divider(false)
            .with_reserved_widths(200.0, 64.0);
        let chrome = TitleBarChrome::from_desc(&desc, true);

        let wide_rect = Rect::new(0.0, 0.0, 1000.0, TITLE_BAR_FUSED_HEIGHT);
        let wide_out = chrome.emit_laid_out(1, wide_rect, ControlState::default(), &(), &mut font);
        assert_eq!(wide_out.primitives.len(), 2);
        assert_eq!(
            wide_out.primitives[1].opacity(),
            0.0,
            "fused title bar must hide bottom divider via zero opacity"
        );
        let wide_hit = wide_out.hit.expect("drag region");
        assert_eq!(wide_hit.bounds.origin.x, 200.0);
        assert_eq!(
            wide_hit.bounds.size.x,
            1000.0 - 200.0 - 64.0 - TITLE_BAR_CAPTION_WIDTH * 3.0
        );

        for width in [48.0f32, 120.0, 180.0, 260.0, 400.0] {
            let narrow_rect = Rect::new(0.0, 0.0, width, TITLE_BAR_FUSED_HEIGHT);
            let drag = chrome.drag_rect(narrow_rect);
            assert!(
                drag.size.x >= TITLE_BAR_MIN_DRAG_WIDTH,
                "width={width}: drag width {} must be >= {}",
                drag.size.x,
                TITLE_BAR_MIN_DRAG_WIDTH
            );
            assert!(drag.max().x <= narrow_rect.max().x + 1e-4);
        }
    }

    #[test]
    fn window_caption_button_consumes_pointer_down_only() {
        let button = WindowCaptionButton::new(WindowCaptionKind::Close, TITLE_BAR_HEIGHT);
        let mut state = ();
        let rect = Rect::new(0.0, 0.0, TITLE_BAR_CAPTION_WIDTH, TITLE_BAR_HEIGHT);
        assert!(
            button
                .reduce(
                    &mut state,
                    rect,
                    &WidgetInputEvent::PointerDown {
                        button: unbound_input::PointerButton::Left,
                        pos: rect.center(),
                        click_count: 1,
                        shift: false,
                    },
                    &crate::WidgetReduceCtx::default()
                )
                .is_consumed()
        );
        assert!(
            !button
                .reduce(
                    &mut state,
                    rect,
                    &WidgetInputEvent::PointerUp {
                        pos: rect.center(),
                        button: unbound_input::PointerButton::Left
                    },
                    &crate::WidgetReduceCtx::default()
                )
                .is_consumed()
        );
    }

    #[test]
    fn window_caption_button_hover_highlight_and_geometry() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut font = text_ctx(&mut engine, &mut cache);
        let rect = Rect::new(0.0, 0.0, TITLE_BAR_CAPTION_WIDTH, TITLE_BAR_HEIGHT);

        let idle = WindowCaptionButton::new(WindowCaptionKind::Minimize, TITLE_BAR_HEIGHT)
            .emit_laid_out(1, rect, ControlState::default(), &(), &mut font);
        assert_eq!(idle.primitives.len(), 2);
        assert_eq!(idle.primitives[0].depth_u16(), TITLE_BAR_CAPTION_Z);
        assert_eq!(idle.primitives[0].opacity(), 0.0);
        assert_eq!(idle.primitives[1].depth_u16(), TITLE_BAR_CAPTION_GLYPH_Z);

        let hovered = WindowCaptionButton::new(WindowCaptionKind::Minimize, TITLE_BAR_HEIGHT)
            .emit_laid_out(
                1,
                rect,
                ControlState {
                    phase: PointerPhase::Hovered,
                    ..ControlState::default()
                },
                &(),
                &mut font,
            );
        assert_eq!(hovered.primitives[0].opacity(), 1.0);
        assert_eq!(hovered.primitives[0].size, [rect.size.x, rect.size.y]);

        let hit = hovered
            .hit
            .as_ref()
            .expect("caption buttons must emit a hit region");
        assert_eq!(hit.layer, crate::button::BUTTON_LAYER);
        assert_eq!(hit.z, u32::from(TITLE_BAR_CAPTION_Z));

        let max_out = WindowCaptionButton::new(
            WindowCaptionKind::Maximize { maximized: false },
            TITLE_BAR_HEIGHT,
        )
        .emit_laid_out(2, rect, ControlState::default(), &(), &mut font);
        let restore_out = WindowCaptionButton::new(
            WindowCaptionKind::Maximize { maximized: true },
            TITLE_BAR_HEIGHT,
        )
        .emit_laid_out(2, rect, ControlState::default(), &(), &mut font);
        assert_eq!(max_out.primitives.len(), 2);
        assert_eq!(restore_out.primitives.len(), 4);

        let close_out = WindowCaptionButton::new(WindowCaptionKind::Close, TITLE_BAR_HEIGHT)
            .emit_laid_out(3, rect, ControlState::default(), &(), &mut font);
        assert_eq!(close_out.primitives.len(), 3);
        assert_eq!(close_out.payloads.len(), 2);
    }

    #[test]
    fn restore_icon_is_hollow_outline_without_solid_occluder() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut font = text_ctx(&mut engine, &mut cache);
        let rect = Rect::new(0.0, 0.0, TITLE_BAR_CAPTION_WIDTH, TITLE_BAR_HEIGHT);
        let out = WindowCaptionButton::new(
            WindowCaptionKind::Maximize { maximized: true },
            TITLE_BAR_HEIGHT,
        )
        .emit_laid_out(2, rect, ControlState::default(), &(), &mut font);

        let fg = u32::from(Token::TEXT_PRIMARY.raw());
        for prim in &out.primitives[1..] {
            assert!(
                prim.fill_token_or_uv == fg
                    || prim.fill_token_or_uv == u32::from(Token::NONE.raw()),
                "restore icon fills may only be the foreground color or none; never mask the back square with a background block"
            );
            assert!(
                prim.border_token_or_tex == fg
                    || prim.border_token_or_tex == u32::from(Token::NONE.raw()),
                "restore icon borders may only be the foreground color or none"
            );
            assert_eq!(prim.depth_u16(), TITLE_BAR_CAPTION_GLYPH_Z);
        }

        let front_square = &out.primitives[1];
        assert_eq!(front_square.fill_token_or_uv, u32::from(Token::NONE.raw()));
        assert_eq!(front_square.border_token_or_tex, fg);

        assert_eq!(out.primitives[2].size, [8.0, 1.0]);
        assert_eq!(out.primitives[3].size, [1.0, 7.0]);
    }

    #[test]
    fn unfocused_caption_button_lowers_foreground_contrast() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut font = text_ctx(&mut engine, &mut cache);
        let rect = Rect::new(0.0, 0.0, TITLE_BAR_CAPTION_WIDTH, TITLE_BAR_HEIGHT);

        let focused = WindowCaptionButton::new(WindowCaptionKind::Minimize, TITLE_BAR_HEIGHT)
            .focused(true)
            .emit_laid_out(1, rect, ControlState::default(), &(), &mut font);
        let unfocused = WindowCaptionButton::new(WindowCaptionKind::Minimize, TITLE_BAR_HEIGHT)
            .focused(false)
            .emit_laid_out(1, rect, ControlState::default(), &(), &mut font);

        assert_eq!(
            focused.primitives[1].fill_token_or_uv,
            u32::from(Token::TEXT_PRIMARY.raw())
        );
        assert_eq!(
            unfocused.primitives[1].fill_token_or_uv,
            u32::from(Token::TEXT_DISABLED.raw()),
            "an unfocused window must lower the icon contrast"
        );
    }

    #[test]
    fn caption_buttons_default_win11_layout_and_custom_height() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut font = text_ctx(&mut engine, &mut cache);

        let desc = WindowCaptionButtons::new();
        assert_eq!(desc.intrinsic_size(), Vec2::new(138.0, 32.0));

        let bar = Rect::new(0.0, 0.0, 1000.0, TITLE_BAR_HEIGHT);
        let out = emit_window_caption_buttons(
            &desc,
            bar,
            false,
            WindowCaptionButtonControlStates::default(),
            &mut font,
        );
        assert_eq!(out.entries.len(), 3);
        assert_eq!(out.layout.bounds, Rect::new(862.0, 0.0, 138.0, 32.0));
        assert_eq!(
            out.layout.minimize_rect,
            Some(Rect::new(862.0, 0.0, 46.0, 32.0))
        );
        assert_eq!(
            out.layout.maximize_rect,
            Some(Rect::new(908.0, 0.0, 46.0, 32.0))
        );
        assert_eq!(
            out.layout.close_rect,
            Some(Rect::new(954.0, 0.0, 46.0, 32.0))
        );

        let tall = WindowCaptionButtons::new().height(40.0);
        assert_eq!(tall.intrinsic_size(), Vec2::new(138.0, 40.0));
        let clamped = WindowCaptionButtons::new().height(12.0);
        assert_eq!(clamped.height, 24.0);
    }

    #[test]
    fn caption_buttons_visibility_toggles_and_hit_contract() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut font = text_ctx(&mut engine, &mut cache);

        let bar = Rect::new(0.0, 0.0, 800.0, 36.0);
        let full = emit_window_caption_buttons(
            &WindowCaptionButtons::new().height(36.0),
            bar,
            false,
            WindowCaptionButtonControlStates::default(),
            &mut font,
        );
        assert_eq!(full.frame_hit_contract.title_bar_height, 0.0);
        assert_eq!(
            full.frame_hit_contract.maximize_button_rect,
            Rect::new(708.0, 0.0, 46.0, 36.0)
        );
        assert_eq!(full.frame_hit_contract.minimize_button_rect, Rect::ZERO);
        assert_eq!(full.frame_hit_contract.close_button_rect, Rect::ZERO);
        assert_eq!(
            full.entries[0].output.hit.as_ref().map(|h| h.bounds),
            full.layout.minimize_rect
        );
        assert_eq!(
            full.entries[2].output.hit.as_ref().map(|h| h.bounds),
            full.layout.close_rect
        );

        let dialog = WindowCaptionButtons::new()
            .show_minimize(false)
            .show_maximize(false);
        let dialog_out = emit_window_caption_buttons(
            &dialog,
            bar,
            false,
            WindowCaptionButtonControlStates::default(),
            &mut font,
        );
        assert_eq!(dialog_out.entries.len(), 1);
        assert_eq!(dialog_out.entries[0].kind, WindowCaptionKind::Close);
        assert_eq!(dialog_out.layout.minimize_rect, None);
        assert_eq!(dialog_out.layout.maximize_rect, None);
        assert_eq!(
            dialog_out.layout.close_rect,
            Some(Rect::new(754.0, 0.0, 46.0, 36.0))
        );
        assert_eq!(
            dialog_out.frame_hit_contract.maximize_button_rect,
            Rect::ZERO
        );
        assert_eq!(
            dialog_out.frame_hit_contract.minimize_button_rect,
            Rect::ZERO
        );
        assert_eq!(dialog_out.frame_hit_contract.close_button_rect, Rect::ZERO);
    }

    #[test]
    fn caption_buttons_sync_maximize_icon_and_close_hover_tokens() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut font = text_ctx(&mut engine, &mut cache);

        let desc = WindowCaptionButtons::new();
        let bar = Rect::new(0.0, 0.0, 600.0, TITLE_BAR_HEIGHT);

        let normal = emit_window_caption_buttons(
            &desc,
            bar,
            false,
            WindowCaptionButtonControlStates::default(),
            &mut font,
        );
        let maximized = emit_window_caption_buttons(
            &desc,
            bar,
            true,
            WindowCaptionButtonControlStates {
                close: ControlState {
                    phase: PointerPhase::Hovered,
                    ..ControlState::default()
                },
                ..WindowCaptionButtonControlStates::default()
            },
            &mut font,
        );
        assert_eq!(
            normal.entries[1].kind,
            WindowCaptionKind::Maximize { maximized: false }
        );
        assert_eq!(normal.entries[1].output.primitives.len(), 2);
        assert_eq!(
            normal.entries[1]
                .output
                .a11y
                .as_ref()
                .map(|a| a.label.as_str()),
            Some("Maximize window")
        );

        assert_eq!(
            maximized.entries[1].kind,
            WindowCaptionKind::Maximize { maximized: true }
        );
        assert_eq!(maximized.entries[1].output.primitives.len(), 4);
        assert_eq!(
            maximized.entries[1]
                .output
                .a11y
                .as_ref()
                .map(|a| a.label.as_str()),
            Some("Restore window")
        );

        let close_prims = &maximized.entries[2].output.primitives;
        assert_eq!(
            close_prims[0].fill_token_or_uv,
            u32::from(Token::CAPTION_CLOSE_HOVER.raw())
        );
        assert_eq!(close_prims[0].opacity(), 1.0);
        assert_eq!(
            close_prims[1].fill_token_or_uv,
            u32::from(Token::ON_CAPTION_CLOSE.raw())
        );

        let overridden = emit_window_caption_buttons(
            &desc.maximized(false),
            bar,
            true,
            WindowCaptionButtonControlStates::default(),
            &mut font,
        );
        assert_eq!(
            overridden.entries[1].kind,
            WindowCaptionKind::Maximize { maximized: false }
        );
    }

    #[test]
    fn title_bar_desc_composes_window_caption_buttons_consistently() {
        let caption = WindowCaptionButtons::new()
            .height(40.0)
            .show_minimize(false)
            .maximize_id(0xBEEF_0002)
            .close_id(0xBEEF_0003)
            .maximized(true);
        let desc = TitleBarDesc::new("Dialog")
            .with_caption_buttons(caption)
            .with_reserved_widths(40.0, 20.0);

        let exported = desc.caption_buttons(false);
        assert_eq!(exported.height, 40.0);
        assert!(!exported.show_minimize);
        assert!(exported.show_maximize);
        assert!(exported.show_close);
        assert_eq!(exported.maximize_id, 0xBEEF_0002);
        assert_eq!(exported.close_id, 0xBEEF_0003);
        assert!(!exported.focused);
        assert!(exported.resolve_maximized(false));

        let chrome = TitleBarChrome::from_desc(&desc, false);
        assert_eq!(chrome.caption_reserved_width, exported.total_width());
        assert_eq!(chrome.caption_reserved_width, TITLE_BAR_CAPTION_WIDTH * 2.0);
    }

    #[test]
    fn fused_title_bar_height_matches_win11_fluent_scale() {
        assert!((TITLE_BAR_FUSED_HEIGHT - 48.0).abs() < f32::EPSILON);
    }

    #[test]
    fn title_bar_desc_software_drag_defaults_false_and_toggles() {
        let default_desc = TitleBarDesc::new("Default");
        assert!(!default_desc.software_drag);

        let enabled = default_desc.software_drag(true);
        assert!(enabled.software_drag);

        let disabled = enabled.software_drag(false);
        assert!(!disabled.software_drag);
    }

    #[test]
    fn title_bar_chrome_from_desc_routes_hit_region_to_desc_id() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut font = text_ctx(&mut engine, &mut cache);
        let custom_root = 0x1122_3344_5566_7788;
        let desc = TitleBarDesc::new("Custom").id(custom_root);
        let chrome = TitleBarChrome::from_desc(&desc, true);
        let out = chrome.emit_laid_out(
            0xDEAD_BEEF,
            Rect::new(0.0, 0.0, 800.0, TITLE_BAR_HEIGHT),
            ControlState::default(),
            &(),
            &mut font,
        );
        let hit = out.hit.expect("drag region");
        assert_eq!(hit.node, custom_root);
    }

    #[test]
    fn title_bar_height_presets_and_backdrop_mode_resolution() {
        assert_eq!(TitleBarHeight::Compact.px(), TITLE_BAR_HEIGHT);
        assert_eq!(TitleBarHeight::Tall.px(), TITLE_BAR_FUSED_HEIGHT);
        assert_eq!(TitleBarHeight::Custom(40.0).px(), 40.0);
        assert_eq!(TitleBarHeight::Custom(12.0).px(), 24.0);

        let default_desc = TitleBarDesc::new("Default")
            .subtitle("Preview")
            .height_preset(TitleBarHeight::Tall);
        assert_eq!(default_desc.subtitle.as_deref(), Some("Preview"));
        assert_eq!(default_desc.height, TITLE_BAR_FUSED_HEIGHT);
        assert_eq!(
            default_desc.backdrop_mode,
            TitleBarBackdropMode::Transparent
        );
        assert!(default_desc.resolve_transparent(true));
        assert!(default_desc.resolve_transparent(false));

        let auto_desc = default_desc
            .clone()
            .backdrop_mode(TitleBarBackdropMode::Auto);
        assert_eq!(auto_desc.backdrop_mode, TitleBarBackdropMode::Auto);
        assert!(auto_desc.resolve_transparent(true));
        assert!(!auto_desc.resolve_transparent(false));

        let forced_transparent = auto_desc.clone().transparent_background(true);
        assert_eq!(
            forced_transparent.backdrop_mode,
            TitleBarBackdropMode::Transparent
        );
        assert!(forced_transparent.resolve_transparent(false));
        assert!(forced_transparent.resolve_transparent(true));

        let forced_solid = auto_desc.clone().transparent_background(false);
        assert_eq!(
            forced_solid.backdrop_mode,
            TitleBarBackdropMode::SolidSurface
        );
        assert!(!forced_solid.resolve_transparent(false));
        assert!(!forced_solid.resolve_transparent(true));

        let explicit_mode = auto_desc.backdrop_mode(TitleBarBackdropMode::SolidSurface);
        assert!(!explicit_mode.resolve_transparent(true));
    }

    #[test]
    fn title_bar_desc_resolve_maximized_follows_context_or_explicit_override() {
        let auto = TitleBarDesc::new("Auto");
        assert_eq!(auto.maximized, None);
        assert!(!auto.resolve_maximized(false));
        assert!(auto.resolve_maximized(true));

        let forced_true = TitleBarDesc::new("ForcedMax").maximized(true);
        assert_eq!(forced_true.maximized, Some(true));
        assert!(forced_true.resolve_maximized(false));
        assert!(forced_true.resolve_maximized(true));

        let forced_false = TitleBarDesc::new("ForcedNormal").maximized(false);
        assert_eq!(forced_false.maximized, Some(false));
        assert!(!forced_false.resolve_maximized(true));
    }

    #[test]
    fn title_bar_chrome_skips_surface_fallback_when_header_bg_is_transparent_and_emits_a11y() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut font = text_ctx(&mut engine, &mut cache);
        let rect = Rect::new(0.0, 0.0, 900.0, TITLE_BAR_HEIGHT);

        let theme_set = unbound_theme::ThemeSet::standard();
        for kind in [
            unbound_theme::ThemeKind::Dark,
            unbound_theme::ThemeKind::Light,
        ] {
            let lut = ThemeLut::from_palette(theme_set.palette(kind));
            assert!(lut.color(Token::HEADER_BG).a <= 0.001);
            assert_eq!(
                TitleBarChrome::resolve_solid_background_token(&lut),
                Token::NONE
            );

            let chrome = TitleBarChrome::new(true).with_theme_lut(&lut);
            let out = chrome.emit_laid_out(1, rect, ControlState::default(), &(), &mut font);
            assert_eq!(
                out.primitives[0].fill_token_or_uv,
                u32::from(Token::NONE.raw())
            );
            assert_eq!(out.primitives[0].opacity(), 0.0);
        }

        let dark_lut = ThemeLut::from_palette(theme_set.palette(unbound_theme::ThemeKind::Dark));
        let dark_chrome = TitleBarChrome::new(true).with_theme_lut(&dark_lut);
        let dark_out = dark_chrome.emit_laid_out(1, rect, ControlState::default(), &(), &mut font);

        let a11y = dark_out
            .a11y
            .as_ref()
            .expect("TitleBarChrome must emit an accessibility node");
        assert_eq!(a11y.role, Role::TitleBar);
        assert_eq!(a11y.bounds, rect);

        let hc_lut =
            ThemeLut::from_palette(theme_set.palette(unbound_theme::ThemeKind::HighContrast));
        assert!(hc_lut.color(Token::HEADER_BG).a > 0.001);
        assert_eq!(
            TitleBarChrome::resolve_solid_background_token(&hc_lut),
            Token::HEADER_BG
        );
        let hc_chrome = TitleBarChrome::new(true)
            .transparent_background(false)
            .with_theme_lut(&hc_lut);
        let hc_out = hc_chrome.emit_laid_out(1, rect, ControlState::default(), &(), &mut font);
        assert_eq!(
            hc_out.primitives[0].fill_token_or_uv,
            u32::from(Token::HEADER_BG.raw())
        );
    }

    #[test]
    fn window_caption_button_supports_keyboard_focus_activation_and_localized_labels() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut font = text_ctx(&mut engine, &mut cache);
        let rect = Rect::new(0.0, 0.0, TITLE_BAR_CAPTION_WIDTH, TITLE_BAR_HEIGHT);

        let labels = WindowCaptionLabels::new()
            .minimize("Shrink window")
            .maximize("Expand window")
            .restore("Unmaximize window")
            .close("Dismiss window");
        let button =
            WindowCaptionButton::new(WindowCaptionKind::Close, TITLE_BAR_HEIGHT).labels(labels);

        let mut state = ();
        assert!(
            button
                .reduce(
                    &mut state,
                    rect,
                    &WidgetInputEvent::Command {
                        id: unbound_input::commands::CommandId::new(
                            unbound_input::commands::builtin_commands::NAV_CONFIRM,
                        ),
                        phase: unbound_input::TriggerPhase::Press,
                    },
                    &crate::WidgetReduceCtx::default()
                )
                .is_consumed()
        );
        assert!(
            button
                .reduce(
                    &mut state,
                    rect,
                    &WidgetInputEvent::KeyDown(unbound_input::KeyChord::named("Space")),
                    &crate::WidgetReduceCtx::default()
                )
                .is_consumed()
        );
        let mut alt_space = unbound_input::KeyChord::named("Space");
        alt_space.alt = true;
        assert!(
            !button
                .reduce(
                    &mut state,
                    rect,
                    &WidgetInputEvent::KeyDown(alt_space),
                    &crate::WidgetReduceCtx::default()
                )
                .is_consumed()
        );

        let idle = button.emit_laid_out(3, rect, ControlState::default(), &(), &mut font);
        assert!(idle.focusable);
        assert_eq!(idle.primitives.len(), 3);
        let a11y = idle.a11y.as_ref().expect("caption button a11y");
        assert_eq!(a11y.role, Role::Button);
        assert_eq!(a11y.label, "Dismiss window");
        assert!(a11y.focusable);
        assert!(a11y.actions.contains(unbound_a11y::A11yAction::Click));
        assert!(a11y.actions.contains(unbound_a11y::A11yAction::Focus));

        let kb_focused = button.emit_laid_out(
            3,
            rect,
            ControlState {
                focused: true,
                focus_visible: true,
                ..ControlState::default()
            },
            &(),
            &mut font,
        );
        assert_eq!(kb_focused.primitives.len(), 3);
        assert!(
            kb_focused.focus_visual.is_some(),
            "keyboard-focused caption button must emit declarative FocusVisualSpec"
        );

        let desc = TitleBarDesc::new("Localized").caption_labels(labels);
        let caps = desc.caption_buttons(true);
        assert_eq!(caps.labels, labels);
        let btns = caps.buttons(true);
        assert_eq!(btns[0].1.labels.minimize, "Shrink window");
        assert_eq!(btns[1].1.labels.restore, "Unmaximize window");
        assert_eq!(btns[2].1.labels.close, "Dismiss window");
    }
}
