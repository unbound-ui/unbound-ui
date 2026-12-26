
use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::color::linear_to_srgb;
use unbound_math::{Color, Rect, Srgba, Vec2};
use unbound_text::{GlyphQuad, SpanColor};
use unbound_theme::Token;

use crate::ergonomics::{
    AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome,
};
use crate::primitive::{glyphs as emit_glyphs, outlined, surface, surface_colored};
use crate::switch::CONTROL_LAYER;
use crate::text_input::TextEditState;
use crate::{ControlState, WidgetOutput};

pub const PICKER_PADDING: f32 = 10.0;
pub const PICKER_TRACK: f32 = 16.0;
pub const PICKER_TRACK_RADIUS: f32 = PICKER_TRACK * 0.5;
pub const PICKER_GAP: f32 = 8.0;
pub const PICKER_RADIUS: f32 = 4.0;
pub const SWATCH_SIZE: f32 = 32.0;
pub const SWATCH_RADIUS: f32 = 4.0;
pub const SV_GRID_COLS: usize = 16;
pub const SV_GRID_ROWS: usize = 12;
pub const HUE_BAR_SEGMENTS: usize = 36;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsva {
    pub h: f32,
    pub s: f32,
    pub v: f32,
    pub a: f32,
}

impl Hsva {
    #[must_use]
    pub fn new(h: f32, s: f32, v: f32, a: f32) -> Self {
        Self {
            h: h.rem_euclid(360.0),
            s: s.clamp(0.0, 1.0),
            v: v.clamp(0.0, 1.0),
            a: a.clamp(0.0, 1.0),
        }
    }

    #[must_use]
    pub fn to_srgb8(self) -> Srgba {
        let c = self.v * self.s;
        let h = self.h / 60.0;
        let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
        let (r, g, b) = match h as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = self.v - c;
        let byte = |value: f32| ((value + m).clamp(0.0, 1.0) * 255.0).round() as u8;
        Srgba::new(byte(r), byte(g), byte(b), (self.a * 255.0).round() as u8)
    }

    #[must_use]
    pub fn to_color(self) -> Color {
        let srgb = self.to_srgb8();
        Color::from_srgb8(srgb.r, srgb.g, srgb.b, srgb.a)
    }

    #[must_use]
    pub fn from_color(color: Color) -> Self {
        let r = linear_to_srgb(color.r.clamp(0.0, 1.0));
        let g = linear_to_srgb(color.g.clamp(0.0, 1.0));
        let b = linear_to_srgb(color.b.clamp(0.0, 1.0));
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let h = if delta <= f32::EPSILON {
            0.0
        } else if max == r {
            60.0 * (((g - b) / delta).rem_euclid(6.0))
        } else if max == g {
            60.0 * ((b - r) / delta + 2.0)
        } else {
            60.0 * ((r - g) / delta + 4.0)
        };
        let s = if max <= f32::EPSILON {
            0.0
        } else {
            delta / max
        };
        Self::new(h, s, max, color.a)
    }

    #[must_use]
    pub fn hex(self) -> String {
        let srgb = self.to_srgb8();
        if srgb.a == 255 {
            format!("#{:02x}{:02x}{:02x}", srgb.r, srgb.g, srgb.b)
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", srgb.r, srgb.g, srgb.b, srgb.a)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorFormat {
    #[default]
    Hex,
    Rgba,
    Oklch,
}

impl ColorFormat {
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Self::Hex => Self::Rgba,
            Self::Rgba => Self::Oklch,
            Self::Oklch => Self::Hex,
        }
    }

    #[must_use]
    pub fn format(self, hsva: Hsva) -> String {
        match self {
            Self::Hex => hsva.hex(),
            Self::Rgba => {
                let c = hsva.to_srgb8();
                format!("rgba({}, {}, {}, {:.2})", c.r, c.g, c.b, hsva.a)
            }
            Self::Oklch => {
                let lab = hsva.to_color().to_oklab();
                let c = lab.a.hypot(lab.b);
                let h = lab.b.atan2(lab.a).to_degrees().rem_euclid(360.0);
                format!("oklch({:.3} {:.3} {:.1} / {:.2})", lab.l, c, h, lab.alpha)
            }
        }
    }

    #[must_use]
    pub fn parse(self, text: &str) -> Option<Hsva> {
        match self {
            Self::Hex => parse_hex(text),
            Self::Rgba => parse_rgba(text),
            Self::Oklch => parse_oklch(text),
        }
    }
}

#[must_use]
pub fn parse_hex(text: &str) -> Option<Hsva> {
    let digits = text.trim().trim_start_matches('#');
    let nibble = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    };
    let pair = |i: usize| -> Option<u8> {
        let hi = nibble(*digits.as_bytes().get(i)?)?;
        let lo = nibble(*digits.as_bytes().get(i + 1)?)?;
        Some(hi << 4 | lo)
    };
    let bytes = digits.as_bytes();
    let (r, g, b, a) = match bytes.len() {
        3 => {
            let r = nibble(bytes[0])?;
            let g = nibble(bytes[1])?;
            let b = nibble(bytes[2])?;
            (r * 17, g * 17, b * 17, 255)
        }
        6 => (pair(0)?, pair(2)?, pair(4)?, 255),
        8 => (pair(0)?, pair(2)?, pair(4)?, pair(6)?),
        _ => return None,
    };
    Some(Hsva::from_color(Color::from_srgb8(r, g, b, a)))
}

#[must_use]
pub fn parse_rgba(text: &str) -> Option<Hsva> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    if close <= open {
        return None;
    }
    let mut parts = text.get(open + 1..close)?
        .split([',', ' '])
        .filter(|part| !part.trim().is_empty());
    let mut channel = || -> Option<u8> {
        let raw = parts.next()?.trim();
        if let Some(pct) = raw.strip_suffix('%') {
            let value: f32 = pct.trim().parse().ok()?;
            Some((value / 100.0 * 255.0).round().clamp(0.0, 255.0) as u8)
        } else {
            let value: f32 = raw.parse().ok()?;
            Some(value.round().clamp(0.0, 255.0) as u8)
        }
    };
    let r = channel()?;
    let g = channel()?;
    let b = channel()?;
    let a = match parts.next() {
        None => 255,
        Some(raw) => {
            let raw = raw.trim();
            if let Some(pct) = raw.strip_suffix('%') {
                let value: f32 = pct.trim().parse().ok()?;
                (value / 100.0 * 255.0).round().clamp(0.0, 255.0) as u8
            } else {
                let value: f32 = raw.parse().ok()?;
                if value <= 1.0 {
                    (value * 255.0).round() as u8
                } else {
                    value.round().clamp(0.0, 255.0) as u8
                }
            }
        }
    };
    Some(Hsva::from_color(Color::from_srgb8(r, g, b, a)))
}

#[must_use]
pub fn parse_oklch(text: &str) -> Option<Hsva> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    if close <= open {
        return None;
    }
    let body = text.get(open + 1..close)?;
    let (channels, alpha) = match body.split_once('/') {
        Some((left, right)) => (left, Some(right.trim().parse::<f32>().ok()?)),
        None => (body, None),
    };
    let mut parts = channels.split_whitespace();
    let l_raw = parts.next()?;
    let l = if let Some(percent) = l_raw.strip_suffix('%') {
        percent.parse::<f32>().ok()? / 100.0
    } else {
        l_raw.parse::<f32>().ok()?
    };
    let c: f32 = parts.next()?.parse().ok()?;
    let h: f32 = parts.next()?.trim_end_matches("deg").parse().ok()?;
    let alpha = alpha.unwrap_or(1.0);
    let lab = unbound_math::Oklab {
        l: l.clamp(0.0, 1.0),
        a: c * h.to_radians().cos(),
        b: c * h.to_radians().sin(),
        alpha: alpha.clamp(0.0, 1.0),
    };
    Some(Hsva::from_color(lab.to_linear()))
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColorPickerDesc {
    pub rect: Rect,
    pub label: String,
    pub disabled: bool,
    pub format: ColorFormat,
    pub swatches: Vec<Token>,
    pub z: u16,
}

impl ColorPickerDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            label: String::new(),
            disabled: false,
            format: ColorFormat::Hex,
            swatches: vec![
                Token::PRIMARY,
                Token::SECONDARY,
                Token::ACCENT,
                Token::SUCCESS,
                Token::WARNING,
                Token::ERROR,
            ],
            z: 735,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorPart {
    Sv,
    Hue,
    Alpha,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColorPickerLayout {
    pub sv: Rect,
    pub hue: Rect,
    pub alpha: Rect,
    pub swatches: Vec<Rect>,
}

impl ColorPickerDesc {
    #[must_use]
    pub fn layout(&self) -> ColorPickerLayout {
        let content = self.rect.inflate(-PICKER_PADDING);
        let track = PICKER_TRACK;
        let stride = SWATCH_SIZE + PICKER_GAP;
        let columns = (((content.size.x + PICKER_GAP) / stride).floor() as usize).max(1);
        let rows = self.swatches.len().div_ceil(columns).max(1);
        let swatch_row = if self.swatches.is_empty() {
            0.0
        } else {
            rows as f32 * SWATCH_SIZE + (rows as f32 - 1.0) * PICKER_GAP + PICKER_GAP
        };
        let sv_height = (content.size.y - track * 2.0 - PICKER_GAP * 2.0 - swatch_row).max(0.0);
        let sv = Rect::new(
            content.origin.x,
            content.origin.y,
            content.size.x,
            sv_height,
        );
        let hue = Rect::new(
            content.origin.x,
            sv.max().y + PICKER_GAP,
            content.size.x,
            track,
        );
        let alpha = Rect::new(
            content.origin.x,
            hue.max().y + PICKER_GAP,
            content.size.x,
            track,
        );
        let swatches = (0..self.swatches.len())
            .map(|index| {
                let column = index % columns;
                let row = index / columns;
                Rect::new(
                    content.origin.x + column as f32 * stride,
                    alpha.max().y + PICKER_GAP + row as f32 * stride,
                    SWATCH_SIZE,
                    SWATCH_SIZE,
                )
            })
            .collect();
        ColorPickerLayout {
            sv,
            hue,
            alpha,
            swatches,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColorPickerState {
    hsva: Hsva,
    format: ColorFormat,
    active: Option<ColorPart>,
    editor: TextEditState,
}

impl Default for ColorPickerState {
    fn default() -> Self {
        Self::new(Color::from_srgb8(59, 130, 246, 255))
    }
}

impl ColorPickerState {
    #[must_use]
    pub fn new(color: Color) -> Self {
        Self {
            hsva: Hsva::from_color(color),
            format: ColorFormat::Hex,
            active: None,
            editor: TextEditState::new(),
        }
    }

    #[must_use]
    pub fn hsva(&self) -> Hsva {
        self.hsva
    }

    #[must_use]
    pub fn color(&self) -> Color {
        self.hsva.to_color()
    }

    #[must_use]
    pub fn active(&self) -> Option<ColorPart> {
        self.active
    }

    #[must_use]
    pub fn format(&self) -> ColorFormat {
        self.format
    }

    pub fn set_hsva(&mut self, hsva: Hsva) {
        self.hsva = hsva;
    }

    pub fn set_color(&mut self, color: Color) {
        self.hsva = Hsva::from_color(color);
    }

    pub fn cycle_format(&mut self) {
        self.format = self.format.next();
    }

    pub fn set_from_pointer(&mut self, part: ColorPart, x: f32, y: f32, rect: Rect) {
        if rect.size.x <= 0.0 || rect.size.y <= 0.0 {
            return;
        }
        let u = ((x - rect.origin.x) / rect.size.x).clamp(0.0, 1.0);
        match part {
            ColorPart::Sv => {
                let v = 1.0 - ((y - rect.origin.y) / rect.size.y).clamp(0.0, 1.0);
                self.hsva.s = u;
                self.hsva.v = v;
            }
            ColorPart::Hue => self.hsva.h = (u * 360.0).rem_euclid(360.0),
            ColorPart::Alpha => self.hsva.a = u,
        }
    }

    pub fn begin(&mut self, part: ColorPart) {
        self.active = Some(part);
    }

    pub fn end(&mut self) {
        self.active = None;
    }

    #[must_use]
    pub fn editor(&self) -> &TextEditState {
        &self.editor
    }

    #[must_use]
    pub fn text(&self) -> String {
        self.format.format(self.hsva)
    }

    pub fn begin_edit(&mut self) {
        self.editor = TextEditState::with_text(self.format.format(self.hsva));
    }

    pub fn commit_edit(&mut self) -> bool {
        let Some(hsva) = self.format.parse(self.editor.text()) else {
            return false;
        };
        self.hsva = hsva;
        true
    }
}

#[must_use]
pub fn emit_color_picker(
    node: u64,
    desc: &ColorPickerDesc,
    state: &ColorPickerState,
    control: ControlState,
    glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let rect = desc.rect;
    let layout = desc.layout();
    let z = desc.z;
    let mut primitives = Vec::with_capacity(
        SV_GRID_COLS * SV_GRID_ROWS + HUE_BAR_SEGMENTS + 24 + desc.swatches.len() + glyphs.len(),
    );
    let mut payloads = Vec::with_capacity(glyphs.len());

    let fill = if control.disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    primitives.push(surface(rect, PICKER_RADIUS, fill, z));
    primitives.push(outlined(
        rect,
        PICKER_RADIUS,
        Token::NONE,
        if control.disabled {
            Token::CONTROL_DISABLED_BORDER
        } else {
            Token::CONTROL_STROKE
        },
        1.0,
        0.0,
        z,
    ));

    if layout.sv.size.x > 0.0 && layout.sv.size.y > 0.0 {
        for row in 0..SV_GRID_ROWS {
            let y0 = layout.sv.origin.y + layout.sv.size.y * (row as f32 / SV_GRID_ROWS as f32);
            let y1 =
                layout.sv.origin.y + layout.sv.size.y * ((row + 1) as f32 / SV_GRID_ROWS as f32);
            let v = 1.0 - (row as f32 + 0.5) / SV_GRID_ROWS as f32;
            for col in 0..SV_GRID_COLS {
                let x0 =
                    layout.sv.origin.x + layout.sv.size.x * (col as f32 / SV_GRID_COLS as f32);
                let x1 = layout.sv.origin.x
                    + layout.sv.size.x * ((col + 1) as f32 / SV_GRID_COLS as f32);
                let s = (col as f32 + 0.5) / SV_GRID_COLS as f32;
                let rgba = Hsva::new(state.hsva.h, s, v, 1.0).to_srgb8();
                primitives.push(surface_colored(
                    Rect::new(x0, y0, x1 - x0, y1 - y0),
                    0.0,
                    SpanColor::Rgba([rgba.r, rgba.g, rgba.b, rgba.a]),
                    z,
                ));
            }
        }
    }
    primitives.push(outlined(
        layout.sv,
        PICKER_RADIUS,
        Token::NONE,
        Token::CONTROL_STROKE,
        1.0,
        0.0,
        z,
    ));

    if layout.hue.size.x > 0.0 && layout.hue.size.y > 0.0 {
        let hue_inner_y = layout.hue.origin.y + 1.0;
        let hue_inner_h = (layout.hue.size.y - 2.0).max(1.0);
        for seg in 0..HUE_BAR_SEGMENTS {
            let x0 = layout.hue.origin.x
                + layout.hue.size.x * (seg as f32 / HUE_BAR_SEGMENTS as f32);
            let x1 = layout.hue.origin.x
                + layout.hue.size.x * ((seg + 1) as f32 / HUE_BAR_SEGMENTS as f32);
            let h = ((seg as f32 + 0.5) / HUE_BAR_SEGMENTS as f32) * 360.0;
            let rgba = Hsva::new(h, 1.0, 1.0, 1.0).to_srgb8();
            primitives.push(surface_colored(
                Rect::new(x0, hue_inner_y, x1 - x0, hue_inner_h),
                0.0,
                SpanColor::Rgba([rgba.r, rgba.g, rgba.b, rgba.a]),
                z,
            ));
        }
    }
    primitives.push(outlined(
        layout.hue,
        PICKER_TRACK_RADIUS,
        Token::NONE,
        Token::CONTROL_STROKE,
        1.0,
        0.0,
        z,
    ));

    primitives.push(outlined(
        layout.alpha,
        PICKER_TRACK_RADIUS,
        Token::SURFACE_SUNKEN,
        Token::CONTROL_STROKE,
        1.0,
        0.0,
        z,
    ));
    for index in 0..4u16 {
        let cell = layout.alpha.size.x / 4.0;
        let x = layout.alpha.origin.x + f32::from(index) * cell;
        if index % 2 == 0 {
            primitives.push(surface(
                Rect::new(
                    x,
                    layout.alpha.origin.y + 1.0,
                    cell,
                    (layout.alpha.size.y - 2.0).max(1.0),
                ),
                2.0,
                Token::CONTROL_TRACK,
                z,
            ));
        }
    }

    let mark_z = z.saturating_add(1);
    let mark = |center_x: f32, center_y: f32| {
        outlined(
            Rect::new(center_x - 5.0, center_y - 5.0, 10.0, 10.0),
            5.0,
            Token::NONE,
            Token::ON_PRIMARY,
            2.0,
            0.0,
            mark_z,
        )
    };
    primitives.push(mark(
        layout.sv.origin.x + layout.sv.size.x * state.hsva.s,
        layout.sv.origin.y + layout.sv.size.y * (1.0 - state.hsva.v),
    ));
    primitives.push(mark(
        layout.hue.origin.x + layout.hue.size.x * (state.hsva.h / 360.0),
        layout.hue.center().y,
    ));
    primitives.push(mark(
        layout.alpha.origin.x + layout.alpha.size.x * state.hsva.a,
        layout.alpha.center().y,
    ));

    for (token, swatch) in desc.swatches.iter().zip(&layout.swatches) {
        primitives.push(surface(*swatch, SWATCH_RADIUS, *token, z));
        primitives.push(outlined(
            *swatch,
            SWATCH_RADIUS,
            Token::NONE,
            Token::CONTROL_STROKE,
            1.0,
            0.0,
            z,
        ));
    }

    emit_glyphs(
        glyphs,
        Token::TEXT_SECONDARY,
        z,
        &mut primitives,
        &mut payloads,
    );

    let focus_visual = (control.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(rect, PICKER_RADIUS));

    let hit = (!control.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), rect)
            .with_shape(Shape::Rounded {
                radii: [PICKER_RADIUS; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Crosshair)
    });
    let mut a11y = A11yNode::new(Role::ColorWell, desc.label.clone(), rect)
        .clickable()
        .disabled(control.disabled);
    a11y.value = state.hsva.hex();
    a11y.actions.insert(A11yAction::SetValue);

    WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !control.disabled,
        focus_visual,
        ..Default::default()
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ThemeSettingsState {
    pub preset: unbound_theme::ProductPreset,
    pub kind: unbound_theme::ThemeKind,
    pub accent: unbound_theme::AccentBrand,
    pub ui_scale: f32,
}

impl Default for ThemeSettingsState {
    fn default() -> Self {
        Self::new(
            Default::default(),
            unbound_theme::ThemeKind::Light,
            Default::default(),
        )
    }
}

impl ThemeSettingsState {
    #[must_use]
    pub const fn new(
        preset: unbound_theme::ProductPreset,
        kind: unbound_theme::ThemeKind,
        accent: unbound_theme::AccentBrand,
    ) -> Self {
        Self {
            preset,
            kind,
            accent,
            ui_scale: 1.0,
        }
    }
}

impl ColorPickerDesc {
    #[must_use]
    pub fn picker() -> Self {
        Self::new(Rect::ZERO)
    }
    #[must_use]
    pub fn with_format(mut self, format: crate::color_picker::ColorFormat) -> Self {
        self.format = format;
        self
    }
}

impl UiWidget for ColorPickerDesc {
    type State = crate::color_picker::ColorPickerState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::OverlayHost;

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(220.0), self.rect.height().max(180.0))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            let mut desc = self.clone();
            desc.rect = rect;
            let layout = desc.layout();
            match event {
                WidgetInputEvent::PointerDown { pos, .. } => {
                    if layout.sv.contains_point(*pos) {
                        state.begin(crate::color_picker::ColorPart::Sv);
                        state.set_from_pointer(
                            crate::color_picker::ColorPart::Sv,
                            pos.x,
                            pos.y,
                            layout.sv,
                        );
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.hue.contains_point(*pos) {
                        state.begin(crate::color_picker::ColorPart::Hue);
                        state.set_from_pointer(
                            crate::color_picker::ColorPart::Hue,
                            pos.x,
                            pos.y,
                            layout.hue,
                        );
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.alpha.contains_point(*pos) {
                        state.begin(crate::color_picker::ColorPart::Alpha);
                        state.set_from_pointer(
                            crate::color_picker::ColorPart::Alpha,
                            pos.x,
                            pos.y,
                            layout.alpha,
                        );
                        return WidgetReduceOutcome::consumed();
                    }
                    false
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    if let Some(part) = state.active() {
                        let target_r = match part {
                            crate::color_picker::ColorPart::Sv => layout.sv,
                            crate::color_picker::ColorPart::Hue => layout.hue,
                            crate::color_picker::ColorPart::Alpha => layout.alpha,
                        };
                        state.set_from_pointer(part, pos.x, pos.y, target_r);
                        return WidgetReduceOutcome::consumed();
                    }
                    false
                }
                WidgetInputEvent::PointerUp { .. } | WidgetInputEvent::PointerCancel => {
                    if state.active().is_some() {
                        state.end();
                        return WidgetReduceOutcome::consumed();
                    }
                    false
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
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let txt = desc.format.format(state.hsva());
        let label_r = Rect::new(
            rect.origin.x + 12.0,
            rect.max().y - 26.0,
            (rect.width() - 24.0).max(24.0),
            20.0,
        );
        let mut glyphs =
            text_ctx.shape_line(&txt, label_r, 11.5, 500, AlignX::Right, AlignY::Middle);
        crate::color_picker::emit_color_picker(node, &desc, state, control, &mut glyphs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_primaries_convert_to_rgb() {
        assert_eq!(
            Hsva::new(0.0, 1.0, 1.0, 1.0).to_srgb8(),
            Srgba::new(255, 0, 0, 255)
        );
        assert_eq!(
            Hsva::new(120.0, 1.0, 1.0, 1.0).to_srgb8(),
            Srgba::new(0, 255, 0, 255)
        );
        assert_eq!(
            Hsva::new(240.0, 1.0, 1.0, 1.0).to_srgb8(),
            Srgba::new(0, 0, 255, 255)
        );
        assert_eq!(
            Hsva::new(0.0, 0.0, 0.5, 1.0).to_srgb8(),
            Srgba::new(128, 128, 128, 255)
        );
    }

    #[test]
    fn converting_from_a_color_round_trips() {
        let color = Color::from_srgb8(24, 128, 200, 255);
        let hsva = Hsva::from_color(color);
        assert_eq!(hsva.to_srgb8(), Srgba::new(24, 128, 200, 255));
        assert_eq!(hsva.hex(), "#1880c8");
    }

    #[test]
    fn hex_accepts_three_six_and_eight_digits() {
        assert_eq!(parse_hex("#fff").map(Hsva::hex), Some("#ffffff".into()));
        assert_eq!(parse_hex("1880c8").map(Hsva::hex), Some("#1880c8".into()));
        assert_eq!(
            parse_hex("#1880c880").map(Hsva::to_srgb8),
            Some(Srgba::new(24, 128, 200, 128))
        );
        assert!(parse_hex("#12").is_none());
        assert!(parse_hex("#gggggg").is_none());
    }

    #[test]
    fn rgba_and_oklch_parse_and_format() {
        let rgba = parse_rgba("rgba(255, 0, 0, 0.5)").expect("parses");
        assert_eq!(rgba.to_srgb8(), Srgba::new(255, 0, 0, 128));

        let picked = Hsva::new(200.0, 0.6, 0.7, 1.0);
        let text = ColorFormat::Oklch.format(picked);
        let parsed = ColorFormat::Oklch.parse(&text).expect("round trips");
        assert!((parsed.to_srgb8().r as i32 - picked.to_srgb8().r as i32).abs() <= 1);
        assert!((parsed.to_srgb8().b as i32 - picked.to_srgb8().b as i32).abs() <= 1);
        assert!((parsed.h - picked.h).abs() <= 2.0);
    }

    #[test]
    fn format_cycles_through_three_representations() {
        assert_eq!(ColorFormat::Hex.next(), ColorFormat::Rgba);
        assert_eq!(ColorFormat::Rgba.next(), ColorFormat::Oklch);
        assert_eq!(ColorFormat::Oklch.next(), ColorFormat::Hex);
    }

    #[test]
    fn the_pointer_maps_onto_the_pad_and_tracks() {
        let mut state = ColorPickerState::new(Color::from_srgb8(0, 0, 0, 255));
        let pad = Rect::new(0.0, 0.0, 100.0, 50.0);
        state.begin(ColorPart::Sv);
        state.set_from_pointer(ColorPart::Sv, 25.0, 10.0, pad);
        assert!((state.hsva().s - 0.25).abs() < 1e-6);
        assert!((state.hsva().v - 0.8).abs() < 1e-6);
        state.set_from_pointer(ColorPart::Hue, 75.0, 0.0, Rect::new(0.0, 0.0, 100.0, 10.0));
        assert!((state.hsva().h - 270.0).abs() < 1e-4);
        state.set_from_pointer(
            ColorPart::Alpha,
            40.0,
            0.0,
            Rect::new(0.0, 0.0, 100.0, 10.0),
        );
        assert!((state.hsva().a - 0.4).abs() < 1e-6);
        state.end();
        assert_eq!(state.active(), None);
    }

    #[test]
    fn the_editor_commits_only_valid_text() {
        let mut state = ColorPickerState::new(Color::from_srgb8(0, 0, 0, 255));
        state.begin_edit();
        assert_eq!(state.text(), "#000000");
        state.editor = TextEditState::with_text("#ff0000");
        assert!(state.commit_edit());
        assert_eq!(state.hsva().to_srgb8(), Srgba::new(255, 0, 0, 255));
        state.editor = TextEditState::with_text("nope");
        assert!(!state.commit_edit());
        assert_eq!(state.hsva().to_srgb8(), Srgba::new(255, 0, 0, 255));
    }

    #[test]
    fn the_layout_stacks_pad_tracks_and_swatches() {
        let desc = ColorPickerDesc::new(Rect::new(0.0, 0.0, 220.0, 200.0));
        let layout = desc.layout();
        assert!(layout.sv.size.y > 0.0);
        assert!(layout.sv.max().y < layout.hue.origin.y);
        assert!(layout.hue.max().y <= layout.alpha.origin.y);
        assert_eq!(layout.swatches.len(), desc.swatches.len());
        assert!(layout.swatches[0].origin.x >= PICKER_PADDING);
    }

    #[test]
    fn the_emitter_reports_a_color_well() {
        let state = ColorPickerState::new(Color::from_srgb8(0, 0, 0, 255));
        let output = emit_color_picker(
            7,
            &ColorPickerDesc::new(Rect::new(0.0, 0.0, 220.0, 200.0)),
            &state,
            ControlState::default(),
            &mut [],
        );
        let a11y = output.a11y.expect("reachable");
        assert_eq!(a11y.role, Role::ColorWell);
        assert_eq!(a11y.value, "#000000");
        assert_eq!(
            output.hit.as_ref().map(|hit| hit.cursor),
            Some(Some(CursorKind::Crosshair))
        );
    }

    #[test]
    fn percentage_rgb_and_rgba_strings_scale_to_0_255() {
        let parsed = parse_rgba("rgb(100%, 50%, 0%, 50%)").expect("percentage rgb");
        let srgb = parsed.to_srgb8();
        assert_eq!(srgb.r, 255);
        assert_eq!(srgb.g, 128);
        assert_eq!(srgb.b, 0);
        assert_eq!(srgb.a, 128);
    }

    #[test]
    fn emit_draws_tight_sv_grid_and_hue_bar_with_direct_rgba() {
        use unbound_gpu::data::{PrimFlags, pack_rgba8};

        let desc = ColorPickerDesc::new(Rect::new(0.0, 0.0, 220.0, 200.0));
        let layout = desc.layout();
        let mut state = ColorPickerState::new(Color::from_srgb8(255, 0, 0, 255));
        state.set_hsva(Hsva::new(0.0, 1.0, 1.0, 1.0));

        let output = emit_color_picker(9, &desc, &state, ControlState::default(), &mut []);
        let direct_flag = u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;

        let direct_prims: Vec<_> = output
            .primitives
            .iter()
            .filter(|p| (p.prim_type_and_flags & direct_flag) != 0)
            .collect();
        let expected_cells = SV_GRID_COLS * SV_GRID_ROWS + HUE_BAR_SEGMENTS;
        assert_eq!(direct_prims.len(), expected_cells);

        assert!(output.payloads.is_empty());

        let sv_first = direct_prims[0];
        let sv_last = direct_prims[SV_GRID_COLS * SV_GRID_ROWS - 1];
        assert!((sv_first.local_pos[0] - layout.sv.origin.x).abs() < 1e-4);
        assert!((sv_first.local_pos[1] - layout.sv.origin.y).abs() < 1e-4);
        assert!(
            (sv_last.local_pos[0] + sv_last.size[0] - (layout.sv.origin.x + layout.sv.size.x))
                .abs()
                < 1e-3
        );
        assert!(
            (sv_last.local_pos[1] + sv_last.size[1] - (layout.sv.origin.y + layout.sv.size.y))
                .abs()
                < 1e-3
        );

        let sv_row0_col1 = direct_prims[1];
        assert!((sv_first.local_pos[0] + sv_first.size[0] - sv_row0_col1.local_pos[0]).abs() < 1e-4);
        assert_ne!(sv_first.fill_token_or_uv, sv_row0_col1.fill_token_or_uv);

        let hue_start = SV_GRID_COLS * SV_GRID_ROWS;
        let hue_first = direct_prims[hue_start];
        let hue_third = direct_prims[hue_start + HUE_BAR_SEGMENTS / 3];
        let hue_two_thirds = direct_prims[hue_start + (HUE_BAR_SEGMENTS * 2) / 3];
        let hue_last = direct_prims[hue_start + HUE_BAR_SEGMENTS - 1];
        assert!((hue_first.local_pos[0] - layout.hue.origin.x).abs() < 1e-4);
        assert!(
            (hue_last.local_pos[0] + hue_last.size[0]
                - (layout.hue.origin.x + layout.hue.size.x))
                .abs()
                < 1e-3
        );
        let red_sample = Hsva::new((0.5 / HUE_BAR_SEGMENTS as f32) * 360.0, 1.0, 1.0, 1.0).to_srgb8();
        assert_eq!(
            hue_first.fill_token_or_uv,
            pack_rgba8([red_sample.r, red_sample.g, red_sample.b, red_sample.a])
        );
        assert_ne!(hue_first.fill_token_or_uv, hue_third.fill_token_or_uv);
        assert_ne!(hue_third.fill_token_or_uv, hue_two_thirds.fill_token_or_uv);

        let mut green_state = state;
        green_state.set_hsva(Hsva::new(120.0, 1.0, 1.0, 1.0));
        let green_out =
            emit_color_picker(9, &desc, &green_state, ControlState::default(), &mut []);
        let green_direct: Vec<_> = green_out
            .primitives
            .iter()
            .filter(|p| (p.prim_type_and_flags & direct_flag) != 0)
            .collect();
        let top_right_idx = SV_GRID_COLS - 1;
        assert_ne!(
            direct_prims[top_right_idx].fill_token_or_uv,
            green_direct[top_right_idx].fill_token_or_uv
        );
    }
}
