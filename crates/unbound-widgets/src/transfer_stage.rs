
use accesskit::{Live, Role};
use unbound_a11y::A11yNode;
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget, WidgetTickOutcome};
use unbound_anim::MotionPolicy;
use unbound_icons::IconRenderOptions;

use crate::icon_renderer::IconDrawCommand;
use crate::primitive::{
    arc_stroke, curve_stroke, glyphs_with_opacity, instance, outlined_exempt, surface,
};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, WidgetIcon, WidgetOutput};

pub const TRANSFER_STAGE_DEFAULT_HEIGHT: f32 = 168.0;
pub const TRANSFER_STAGE_MIN_WIDTH: f32 = 340.0;
pub const TRANSFER_STAGE_SHEET_SLOTS: usize = 4;
pub const TRANSFER_STAGE_FLYER_SLOTS: usize = 4;

const ENDPOINT_DIMMED_ALPHA: f32 = 0.48;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TransferStagePhase {
    #[default]
    Unconfigured,
    Setup,
    Probing,
    Active,
    Paused,
    Done,
    Error,
}

impl TransferStagePhase {
    #[must_use]
    pub const fn is_animated(self) -> bool {
        matches!(self, Self::Probing | Self::Active)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TransferPace {
    #[default]
    StandardCopy,
    FastLink,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TransferEndpoint {
    pub title: String,
    pub subtitle: String,
    pub icon: WidgetIcon,
}

impl TransferEndpoint {
    #[must_use]
    pub fn new(title: impl Into<String>, subtitle: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            subtitle: subtitle.into(),
            icon: WidgetIcon::None,
        }
    }

    #[must_use]
    pub fn with_icon(mut self, icon: WidgetIcon) -> Self {
        self.icon = icon;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TransferStageDesc {
    pub rect: Rect,
    pub source: TransferEndpoint,
    pub target: TransferEndpoint,
    pub phase: TransferStagePhase,
    pub pace: TransferPace,
    pub progress: Option<f32>,
    pub caption: Option<String>,
}

impl TransferStageDesc {
    #[must_use]
    pub fn new(source: TransferEndpoint, target: TransferEndpoint) -> Self {
        Self {
            rect: Rect::new(0.0, 0.0, 560.0, TRANSFER_STAGE_DEFAULT_HEIGHT),
            source,
            target,
            phase: TransferStagePhase::Setup,
            pace: TransferPace::StandardCopy,
            progress: None,
            caption: None,
        }
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self {
            rect,
            source: TransferEndpoint::new("Source Library", "D:\\Assets\\Source"),
            target: TransferEndpoint::new("Target Vault", "Z:\\Assets\\Target"),
            phase: TransferStagePhase::Active,
            pace: TransferPace::StandardCopy,
            progress: Some(0.58),
            caption: Some("Transferring assets · 58%".to_owned()),
        }
    }

    #[must_use]
    pub const fn with_rect(mut self, rect: Rect) -> Self {
        self.rect = rect;
        self
    }

    #[must_use]
    pub const fn with_phase(mut self, phase: TransferStagePhase) -> Self {
        self.phase = phase;
        self
    }

    #[must_use]
    pub const fn with_pace(mut self, pace: TransferPace) -> Self {
        self.pace = pace;
        self
    }

    #[must_use]
    pub fn with_progress(mut self, progress: Option<f32>) -> Self {
        self.progress = progress.map(|p| p.clamp(0.0, 1.0));
        self
    }

    #[must_use]
    pub fn with_caption(mut self, caption: impl Into<String>) -> Self {
        let text = caption.into();
        self.caption = if text.trim().is_empty() {
            None
        } else {
            Some(text)
        };
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TransferStageState {
    pub phase_time: f32,
}

impl TransferStageState {
    #[must_use]
    pub const fn new() -> Self {
        Self { phase_time: 0.0 }
    }
}

impl UiWidget for TransferStageDesc {
    type State = TransferStageState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(
            self.rect.width().max(TRANSFER_STAGE_MIN_WIDTH),
            self.rect.height().max(TRANSFER_STAGE_DEFAULT_HEIGHT),
        )
    }

    fn tick(&self, state: &mut Self::State, dt: f32, policy: MotionPolicy) -> WidgetTickOutcome {
        if !self.phase.is_animated() || !policy.enabled || policy.reduced_motion {
            return WidgetTickOutcome::IDLE;
        }
        if dt > 0.0 {
            let speed = match (self.phase, self.pace) {
                (TransferStagePhase::Active, TransferPace::FastLink) => 1.65,
                (TransferStagePhase::Active, TransferPace::StandardCopy) => 1.0,
                (TransferStagePhase::Probing, _) => 1.25,
                _ => 0.0,
            };
            state.phase_time = (state.phase_time + dt * speed).rem_euclid(1000.0);
        }
        WidgetTickOutcome {
            repaint: dt > 0.0,
            relayout: false,
            keep_animating: true,
        }
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        self.phase.is_animated()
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
        emit_transfer_stage_with_shaper(node, &desc, control, state, |text, bounds, size, bold| {
            let weight = if bold { 600 } else { 400 };
            text_ctx.shape_line_ellipsized(
                text,
                bounds,
                size,
                weight,
                AlignX::Center,
                AlignY::Middle,
            )
        })
    }
}

fn surface_alpha(rect: Rect, radius: f32, fill: Token, alpha: f32, z: u16) -> GpuPrimitiveInstance {
    let mut prim = surface(rect, radius, fill, z);
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, alpha.clamp(0.0, 1.0));
    prim
}

#[expect(clippy::too_many_arguments)]
fn glass_panel(
    rect: Rect,
    radius: f32,
    fill: Token,
    border: Token,
    border_width: f32,
    shadow: f32,
    alpha: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    let mut prim = instance(
        rect,
        [radius; 4],
        fill,
        border,
        border_width,
        shadow,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    );
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, alpha.clamp(0.0, 1.0));
    prim
}

#[expect(clippy::too_many_arguments)]
fn stroke_alpha(
    start: [f32; 2],
    end: [f32; 2],
    thickness: f32,
    color: Token,
    alpha: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let before = primitives.len();
    curve_stroke(start, end, thickness, color, z, primitives, payloads);
    for prim in &mut primitives[before..] {
        prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, alpha.clamp(0.0, 1.0));
    }
}

fn resolve_deck_fills(phase: TransferStagePhase, progress: Option<f32>) -> (f32, f32) {
    let p = progress.unwrap_or(0.5).clamp(0.0, 1.0);
    match phase {
        TransferStagePhase::Unconfigured => (0.25, 0.0),
        TransferStagePhase::Setup | TransferStagePhase::Probing => (0.95, 0.2),
        TransferStagePhase::Active | TransferStagePhase::Paused | TransferStagePhase::Error => {
            ((1.0 - p * 0.8).max(0.2), p.max(0.15))
        }
        TransferStagePhase::Done => (0.15, 1.0),
    }
}

const fn resolve_endpoint_activity(phase: TransferStagePhase) -> (bool, bool) {
    match phase {
        TransferStagePhase::Probing => (true, false),
        TransferStagePhase::Active | TransferStagePhase::Done => (true, true),
        TransferStagePhase::Unconfigured
        | TransferStagePhase::Setup
        | TransferStagePhase::Paused
        | TransferStagePhase::Error => (false, false),
    }
}

struct FolderDeckParams<'a> {
    center: Vec2,
    folder_w: f32,
    folder_h: f32,
    fill_level: f32,
    is_target: bool,
    endpoint_active: bool,
    accent_token: Token,
    show_check: bool,
    icon: &'a WidgetIcon,
    z_base: u16,
}

#[expect(clippy::too_many_arguments)]
fn emit_internal_format_card(
    slot: usize,
    card_rect: Rect,
    alpha: f32,
    accent_token: Token,
    z_card: u16,
    z_detail: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let a = alpha.clamp(0.0, 1.0);
    let x = card_rect.origin.x;
    let y = card_rect.origin.y;
    let w = card_rect.size.x;
    let h = card_rect.size.y;

    primitives.push(glass_panel(
        card_rect,
        4.5,
        Token::SURFACE_RAISED,
        Token::OUTLINE,
        0.8,
        0.0,
        a,
        z_card,
    ));

    match slot {
        0 => {
            primitives.push(surface_alpha(
                Rect::new(x + 3.5, y + 3.5, (w - 7.0).max(4.0), 4.0),
                2.0,
                Token::SECONDARY_SOFT,
                a * 0.95,
                z_detail,
            ));
            primitives.push(surface_alpha(
                Rect::new(x + 3.5, y + 9.5, (w * 0.28).max(4.0), 4.5),
                1.5,
                Token::OUTLINE_STRONG,
                a * 0.72,
                z_detail,
            ));
            primitives.push(surface_alpha(
                Rect::new(x + 6.5 + w * 0.28, y + 10.5, (w * 0.42).max(4.0), 2.2),
                1.1,
                Token::OUTLINE,
                a * 0.68,
                z_detail,
            ));
        }
        1 => {
            let thumb_x = x + 3.5;
            let thumb_y = y + 3.5;
            let thumb_w = (w - 7.0).max(8.0);
            let thumb_h = (h * 0.44).clamp(11.0, 17.0);
            primitives.push(surface_alpha(
                Rect::new(thumb_x, thumb_y, thumb_w, thumb_h),
                2.5,
                Token::PRIMARY_SOFT,
                a * 0.95,
                z_detail,
            ));
            let sun_d = (thumb_h * 0.28).clamp(3.0, 4.4);
            primitives.push(surface_alpha(
                Rect::new(
                    thumb_x + thumb_w - sun_d - 3.0,
                    thumb_y + 2.4,
                    sun_d,
                    sun_d,
                ),
                sun_d * 0.5,
                Token::WARNING,
                a * 0.92,
                z_detail,
            ));
            let base_y = thumb_y + thumb_h - 2.2;
            let peak_x = thumb_x + thumb_w * 0.42;
            let peak_y = thumb_y + thumb_h * 0.34;
            stroke_alpha(
                [thumb_x + 3.0, base_y],
                [peak_x, peak_y],
                1.5,
                accent_token,
                a * 0.9,
                z_detail,
                primitives,
                payloads,
            );
            stroke_alpha(
                [peak_x, peak_y],
                [thumb_x + thumb_w * 0.78, base_y],
                1.5,
                accent_token,
                a * 0.9,
                z_detail,
                primitives,
                payloads,
            );
        }
        2 => {
            let view_x = x + 3.5;
            let view_y = y + 3.5;
            let view_w = (w - 7.0).max(8.0);
            let view_h = (h * 0.42).clamp(10.5, 16.0);
            primitives.push(surface_alpha(
                Rect::new(view_x, view_y, view_w, view_h),
                2.5,
                Token::WARNING_SOFT,
                a * 0.95,
                z_detail,
            ));
            primitives.push(surface_alpha(
                Rect::new(view_x + 2.5, view_y + view_h - 3.2, view_w * 0.52, 2.0),
                1.0,
                Token::WARNING,
                a * 0.95,
                z_detail,
            ));
            let play_cx = view_x + view_w * 0.5;
            let play_cy = view_y + view_h * 0.44;
            let play_r = (view_h * 0.22).clamp(2.2, 3.4);
            stroke_alpha(
                [play_cx - play_r * 0.65, play_cy - play_r],
                [play_cx + play_r * 0.85, play_cy],
                1.6,
                Token::WARNING,
                a * 0.95,
                z_detail,
                primitives,
                payloads,
            );
            stroke_alpha(
                [play_cx - play_r * 0.65, play_cy + play_r],
                [play_cx + play_r * 0.85, play_cy],
                1.6,
                Token::WARNING,
                a * 0.95,
                z_detail,
                primitives,
                payloads,
            );
        }
        _ => {
            primitives.push(surface_alpha(
                Rect::new(x + 4.0, y + 4.0, (w * 0.46).max(6.0), 3.0),
                1.5,
                accent_token,
                a * 0.95,
                z_detail,
            ));
            primitives.push(surface_alpha(
                Rect::new(x + 4.0, y + 9.2, (w - 8.0).max(6.0), 2.0),
                1.0,
                Token::OUTLINE_STRONG,
                a * 0.78,
                z_detail,
            ));
            primitives.push(surface_alpha(
                Rect::new(x + 4.0, y + 13.2, (w * 0.68).max(5.0), 2.0),
                1.0,
                Token::OUTLINE,
                a * 0.65,
                z_detail,
            ));
        }
    }
}

fn emit_folder_deck(
    params: &FolderDeckParams<'_>,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
    icon_commands: &mut Vec<IconDrawCommand>,
) {
    let center = params.center;
    let folder_w = params.folder_w;
    let folder_h = params.folder_h;
    let x = center.x - folder_w * 0.5;
    let y = center.y - folder_h * 0.5;
    let base_alpha = if params.endpoint_active {
        1.0
    } else {
        ENDPOINT_DIMMED_ALPHA
    };
    let z = params.z_base;

    let back_fill = if params.is_target {
        Token::ACCENT_SOFT
    } else {
        Token::SURFACE_SUNKEN
    };
    primitives.push(glass_panel(
        Rect::new(x, y - 2.0, folder_w, folder_h),
        11.0,
        back_fill,
        Token::OUTLINE_STRONG,
        1.0,
        if params.endpoint_active { 8.0 } else { 2.0 },
        base_alpha,
        z,
    ));

    let visible_sheets = (params.fill_level * TRANSFER_STAGE_SHEET_SLOTS as f32).round() as usize;
    let first_visible = TRANSFER_STAGE_SHEET_SLOTS.saturating_sub(visible_sheets);
    let slot_layouts: [(f32, f32, f32); TRANSFER_STAGE_SHEET_SLOTS] = [
        (-5.5, 11.5, 0.72),
        (5.5, 8.5, 0.80),
        (-3.5, 5.0, 0.88),
        (2.0, 1.5, 0.96),
    ];
    let card_w = (folder_w * 0.66).max(26.0);
    let card_h = (folder_h * 0.58).max(22.0);
    for (i, &(dx, lift, depth_alpha)) in slot_layouts.iter().enumerate() {
        let active = i >= first_visible;
        let sheet_alpha = if active {
            base_alpha * depth_alpha
        } else {
            0.0
        };
        let card_x = center.x - card_w * 0.5 + dx;
        let card_y = y - lift + 3.0;
        let z_card = z + 1 + (i as u16) * 2;
        let z_detail = z_card + 1;
        emit_internal_format_card(
            i,
            Rect::new(card_x, card_y, card_w, card_h),
            sheet_alpha,
            params.accent_token,
            z_card,
            z_detail,
            primitives,
            payloads,
        );
    }

    let pocket_h = folder_h * 0.68;
    let pocket_y = center.y + folder_h * 0.5 - pocket_h;
    let pocket_rect = Rect::new(x - 1.5, pocket_y, folder_w + 3.0, pocket_h);
    primitives.push(glass_panel(
        pocket_rect,
        11.0,
        Token::SURFACE_RAISED,
        Token::OUTLINE_STRONG,
        1.0,
        if params.endpoint_active { 10.0 } else { 3.0 },
        base_alpha * 0.96,
        z + 9,
    ));

    primitives.push(surface_alpha(
        Rect::new(x + 10.0, pocket_y + 1.0, (folder_w - 20.0).max(6.0), 1.0),
        0.5,
        Token::OUTLINE_STRONG,
        base_alpha * 0.75,
        z + 10,
    ));

    let bar_w = folder_w * 0.54;
    let bar_x = center.x - bar_w * 0.5;
    let bar_y = pocket_y + pocket_h * 0.62;
    primitives.push(surface_alpha(
        Rect::new(bar_x, bar_y, bar_w, 4.0),
        2.0,
        Token::CONTROL_TRACK,
        base_alpha * 0.8,
        z + 10,
    ));
    let bar_fill_w =
        (bar_w * params.fill_level).max(if params.fill_level > 0.02 { 4.0 } else { 0.0 });
    let bar_fill_color = if params.is_target {
        params.accent_token
    } else {
        Token::WARNING
    };
    primitives.push(surface_alpha(
        Rect::new(bar_x, bar_y, bar_fill_w, 4.0),
        2.0,
        bar_fill_color,
        if params.fill_level > 0.02 {
            base_alpha
        } else {
            0.0
        },
        z + 11,
    ));

    if let WidgetIcon::Source(ref source) = *params.icon {
        let icon_box = Rect::new(center.x - 10.0, pocket_y + 4.0, 20.0, 20.0);
        icon_commands.push(IconDrawCommand::centered(
            source.clone(),
            icon_box,
            18.0,
            IconRenderOptions::default(),
        ));
    }

    let check_alpha = if params.show_check { 1.0 } else { 0.0 };
    let badge_cx = x + folder_w - 3.0;
    let badge_cy = pocket_y + 3.0;
    primitives.push(surface_alpha(
        Rect::new(badge_cx - 8.5, badge_cy - 8.5, 17.0, 17.0),
        8.5,
        Token::SUCCESS,
        check_alpha,
        z + 12,
    ));
    stroke_alpha(
        [badge_cx - 3.5, badge_cy + 0.2],
        [badge_cx - 0.8, badge_cy + 2.8],
        1.8,
        Token::ON_ACCENT,
        check_alpha,
        z + 13,
        primitives,
        payloads,
    );
    stroke_alpha(
        [badge_cx - 0.8, badge_cy + 2.8],
        [badge_cx + 4.0, badge_cy - 2.6],
        1.8,
        Token::ON_ACCENT,
        check_alpha,
        z + 13,
        primitives,
        payloads,
    );
}

#[expect(clippy::too_many_arguments)]
fn emit_probe_magnifier(
    source_center: Vec2,
    folder_w: f32,
    folder_h: f32,
    phase_time: f32,
    visible: bool,
    accent_token: Token,
    z_base: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let alpha = if visible { 1.0 } else { 0.0 };
    let angle = phase_time * core::f32::consts::TAU * 0.55;
    let orbit_rx = folder_w * 0.16;
    let orbit_ry = folder_h * 0.14;
    let lens_cx = source_center.x + angle.cos() * orbit_rx;
    let lens_cy = (source_center.y - folder_h * 0.06) + angle.sin() * orbit_ry;

    let lens_r = (folder_w * 0.135).clamp(8.5, 13.0);
    let rim_thickness = (lens_r * 0.22).max(2.0);
    let handle_thickness = (lens_r * 0.26).max(2.4);

    primitives.push(surface_alpha(
        Rect::new(
            lens_cx - lens_r,
            lens_cy - lens_r,
            lens_r * 2.0,
            lens_r * 2.0,
        ),
        lens_r,
        Token::SURFACE_RAISED,
        alpha * 0.55,
        z_base,
    ));

    arc_stroke(
        [lens_cx, lens_cy],
        lens_r,
        0.0,
        core::f32::consts::TAU,
        rim_thickness,
        accent_token,
        alpha,
        z_base + 1,
        primitives,
        payloads,
    );

    let diag = core::f32::consts::FRAC_1_SQRT_2;
    let start_r = lens_r + rim_thickness * 0.2;
    let end_r = lens_r + lens_r * 0.92;
    stroke_alpha(
        [lens_cx + diag * start_r, lens_cy + diag * start_r],
        [lens_cx + diag * end_r, lens_cy + diag * end_r],
        handle_thickness,
        accent_token,
        alpha,
        z_base + 1,
        primitives,
        payloads,
    );
}

fn emit_mini_file_card(
    center: Vec2,
    w: f32,
    h: f32,
    alpha: f32,
    accent_token: Token,
    z_base: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
) {
    let x = center.x - w * 0.5;
    let y = center.y - h * 0.5;
    let a = alpha.clamp(0.0, 1.0);

    primitives.push(glass_panel(
        Rect::new(x, y, w, h),
        5.0,
        Token::SURFACE_RAISED,
        accent_token,
        1.0,
        if a > 0.1 { 6.0 } else { 0.0 },
        a,
        z_base,
    ));
    primitives.push(surface_alpha(
        Rect::new(x + 4.0, y + 4.5, (w * 0.44).max(4.0), 2.8),
        1.4,
        accent_token,
        a,
        z_base + 1,
    ));
    primitives.push(surface_alpha(
        Rect::new(x + 4.0, y + 10.0, (w - 8.0).max(4.0), 2.0),
        1.0,
        Token::OUTLINE_STRONG,
        a * 0.75,
        z_base + 1,
    ));
    primitives.push(surface_alpha(
        Rect::new(x + 4.0, y + 14.2, (w * 0.62).max(4.0), 2.0),
        1.0,
        Token::OUTLINE,
        a * 0.65,
        z_base + 1,
    ));
}

fn emit_center_badge(
    center: Vec2,
    phase: TransferStagePhase,
    accent_token: Token,
    z_base: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let visible = !matches!(phase, TransferStagePhase::Active);
    let badge_alpha = if visible { 1.0 } else { 0.0 };
    let r = 16.0;
    let neutral_badge = matches!(
        phase,
        TransferStagePhase::Unconfigured | TransferStagePhase::Probing
    );
    let border_token = if neutral_badge {
        Token::OUTLINE
    } else {
        accent_token
    };
    primitives.push(glass_panel(
        Rect::new(center.x - r, center.y - r, r * 2.0, r * 2.0),
        r,
        Token::SURFACE_RAISED,
        border_token,
        1.2,
        if visible { 6.0 } else { 0.0 },
        badge_alpha,
        z_base,
    ));

    let icon_color = if neutral_badge {
        Token::TEXT_SECONDARY
    } else {
        accent_token
    };

    let (s0, s1, s2, s3) = match phase {
        TransferStagePhase::Done => (
            (
                [center.x - 5.5, center.y + 0.5],
                [center.x - 1.2, center.y + 4.8],
                badge_alpha,
            ),
            (
                [center.x - 1.2, center.y + 4.8],
                [center.x + 6.0, center.y - 4.2],
                badge_alpha,
            ),
            ([center.x, center.y], [center.x, center.y], 0.0),
            ([center.x, center.y], [center.x, center.y], 0.0),
        ),
        TransferStagePhase::Paused => (
            (
                [center.x - 3.5, center.y - 5.0],
                [center.x - 3.5, center.y + 5.0],
                badge_alpha,
            ),
            (
                [center.x + 3.5, center.y - 5.0],
                [center.x + 3.5, center.y + 5.0],
                badge_alpha,
            ),
            ([center.x, center.y], [center.x, center.y], 0.0),
            ([center.x, center.y], [center.x, center.y], 0.0),
        ),
        TransferStagePhase::Error => (
            (
                [center.x - 4.5, center.y - 4.5],
                [center.x + 4.5, center.y + 4.5],
                badge_alpha,
            ),
            (
                [center.x + 4.5, center.y - 4.5],
                [center.x - 4.5, center.y + 4.5],
                badge_alpha,
            ),
            ([center.x, center.y], [center.x, center.y], 0.0),
            ([center.x, center.y], [center.x, center.y], 0.0),
        ),
        _ => (
            (
                [center.x - 5.5, center.y],
                [center.x + 5.0, center.y],
                badge_alpha,
            ),
            (
                [center.x + 1.2, center.y - 4.2],
                [center.x + 5.5, center.y],
                badge_alpha,
            ),
            (
                [center.x + 1.2, center.y + 4.2],
                [center.x + 5.5, center.y],
                badge_alpha,
            ),
            ([center.x, center.y], [center.x, center.y], 0.0),
        ),
    };

    for (a, b, alpha) in [s0, s1, s2, s3] {
        stroke_alpha(
            a,
            b,
            1.8,
            icon_color,
            alpha,
            z_base + 1,
            primitives,
            payloads,
        );
    }
}

#[must_use]
pub fn emit_transfer_stage_with_shaper<F>(
    _node: u64,
    desc: &TransferStageDesc,
    control: ControlState,
    state: &TransferStageState,
    mut shape_text: F,
) -> WidgetOutput
where
    F: FnMut(&str, Rect, f32, bool) -> Vec<GlyphQuad>,
{
    let rect = desc.rect;
    let cx = rect.origin.x + rect.size.x * 0.5;
    let cy = rect.origin.y + rect.size.y * 0.43;
    let compact = rect.size.y < 148.0 || rect.size.x < 420.0;

    let span = (rect.size.x * 0.58).clamp(160.0, 420.0);
    let left_x = cx - span * 0.5;
    let right_x = cx + span * 0.5;
    let folder_w = if compact { 68.0 } else { 88.0 };
    let folder_h = if compact { 48.0 } else { 62.0 };

    let ready = !matches!(desc.phase, TransferStagePhase::Unconfigured);
    let is_active = matches!(desc.phase, TransferStagePhase::Active);
    let is_probing = matches!(desc.phase, TransferStagePhase::Probing);
    let (src_active, dst_active) = resolve_endpoint_activity(desc.phase);

    let accent_token = match desc.phase {
        TransferStagePhase::Done => Token::SUCCESS,
        TransferStagePhase::Paused => Token::WARNING,
        TransferStagePhase::Error => Token::ERROR,
        _ => Token::ACCENT,
    };

    let (src_fill, dst_fill) = resolve_deck_fills(desc.phase, desc.progress);

    let mut primitives = Vec::with_capacity(96);
    let mut payloads = Vec::with_capacity(24);
    let mut icon_commands = Vec::with_capacity(2);
    let z_base = u16::from(CONTROL_LAYER.as_u8());

    if control.focused && control.focus_visible {
        primitives.push(outlined_exempt(
            rect,
            12.0,
            Token::SURFACE,
            Token::FOCUS_RING,
            2.0,
            0.0,
            z_base,
        ));
    } else {
        primitives.push(surface_alpha(rect, 12.0, Token::SURFACE, 0.0, z_base));
    }

    let bridge_x = left_x + folder_w * 0.34;
    let bridge_w = (span - folder_w * 0.68).max(24.0);
    let bridge_alpha = if is_active {
        0.55
    } else if is_probing {
        0.16
    } else if ready {
        0.22
    } else {
        0.10
    };
    primitives.push(surface_alpha(
        Rect::new(bridge_x, cy - 2.5, bridge_w, 5.0),
        2.5,
        if is_active || desc.phase == TransferStagePhase::Done {
            Token::ACCENT_SOFT
        } else {
            Token::DIVIDER
        },
        bridge_alpha,
        z_base + 1,
    ));

    let pulse_u = ((state.phase_time * 0.7).sin() + 1.0) * 0.5;
    let pulse_w = (bridge_w * 0.28).max(20.0);
    let pulse_x = bridge_x + pulse_u * (bridge_w - pulse_w).max(0.0);
    primitives.push(surface_alpha(
        Rect::new(pulse_x, cy - 2.5, pulse_w, 5.0),
        2.5,
        accent_token,
        if is_active { 0.65 } else { 0.0 },
        z_base + 2,
    ));

    let z_deck = z_base + 3;
    emit_folder_deck(
        &FolderDeckParams {
            center: Vec2::new(left_x, cy),
            folder_w,
            folder_h,
            fill_level: src_fill,
            is_target: false,
            endpoint_active: src_active,
            accent_token,
            show_check: false,
            icon: &desc.source.icon,
            z_base: z_deck,
        },
        &mut primitives,
        &mut payloads,
        &mut icon_commands,
    );

    emit_folder_deck(
        &FolderDeckParams {
            center: Vec2::new(right_x, cy),
            folder_w,
            folder_h,
            fill_level: dst_fill,
            is_target: true,
            endpoint_active: dst_active,
            accent_token,
            show_check: desc.phase == TransferStagePhase::Done,
            icon: &desc.target.icon,
            z_base: z_deck,
        },
        &mut primitives,
        &mut payloads,
        &mut icon_commands,
    );

    emit_probe_magnifier(
        Vec2::new(left_x, cy),
        folder_w,
        folder_h,
        state.phase_time,
        is_probing,
        accent_token,
        z_deck + 12,
        &mut primitives,
        &mut payloads,
    );

    let visible_flyers = if is_active {
        match desc.pace {
            TransferPace::FastLink => 4,
            TransferPace::StandardCopy => 3,
        }
    } else {
        0
    };
    let card_w = if compact { 22.0 } else { 28.0 };
    let card_h = if compact { 25.0 } else { 32.0 };
    let lift_h = if compact { 24.0 } else { 34.0 };
    let arc_extra = if compact { 10.0 } else { 18.0 };
    let base_t = state.phase_time * 0.48;

    for i in 0..TRANSFER_STAGE_FLYER_SLOTS {
        let active = i < visible_flyers;
        let u = (base_t + (i as f32) / (visible_flyers.max(1) as f32)).rem_euclid(1.0);
        let (fx, fy, alpha) = if !active {
            (cx, cy, 0.0)
        } else if u < 0.22 {
            let k = u / 0.22;
            let ease = 1.0 - (1.0 - k).powi(3);
            (left_x + ease * 12.0, cy - 8.0 - ease * lift_h, k)
        } else if u < 0.78 {
            let k = (u - 0.22) / 0.56;
            let ease = if k < 0.5 {
                2.0 * k * k
            } else {
                1.0 - (-2.0 * k + 2.0).powi(2) * 0.5
            };
            (
                (left_x + 12.0) + ease * (span - 24.0),
                cy - 8.0 - lift_h - (k * core::f32::consts::PI).sin() * arc_extra,
                1.0,
            )
        } else {
            let k = (u - 0.78) / 0.22;
            let ease = k * k;
            (
                (right_x - 12.0) + ease * 12.0,
                cy - 8.0 - lift_h + ease * lift_h,
                1.0 - k,
            )
        };

        let flyer_accent = match i % 3 {
            0 => accent_token,
            1 => Token::SUCCESS,
            _ => Token::WARNING,
        };
        emit_mini_file_card(
            Vec2::new(fx, fy),
            card_w,
            card_h,
            alpha,
            flyer_accent,
            z_base + 18,
            &mut primitives,
        );
    }

    emit_center_badge(
        Vec2::new(cx, cy),
        desc.phase,
        accent_token,
        z_base + 21,
        &mut primitives,
        &mut payloads,
    );

    let label_y = cy + folder_h * 0.5 + 8.0;
    let label_w = (span * 0.55).max(110.0);
    let src_title_rect = Rect::new(left_x - label_w * 0.5, label_y, label_w, 18.0);
    let src_sub_rect = Rect::new(left_x - label_w * 0.5, label_y + 17.0, label_w, 15.0);
    let dst_title_rect = Rect::new(right_x - label_w * 0.5, label_y, label_w, 18.0);
    let dst_sub_rect = Rect::new(right_x - label_w * 0.5, label_y + 17.0, label_w, 15.0);

    let src_title_quads = shape_text(&desc.source.title, src_title_rect, 12.5, true);
    let src_sub_quads = shape_text(&desc.source.subtitle, src_sub_rect, 11.0, false);
    let dst_title_quads = shape_text(&desc.target.title, dst_title_rect, 12.5, true);
    let dst_sub_quads = shape_text(&desc.target.subtitle, dst_sub_rect, 11.0, false);

    glyphs_with_opacity(
        &src_title_quads,
        if src_active {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        },
        if src_active { 1.0 } else { 0.72 },
        z_base + 23,
        &mut primitives,
        &mut payloads,
    );
    glyphs_with_opacity(
        &src_sub_quads,
        Token::TEXT_SECONDARY,
        if src_active { 0.85 } else { 0.62 },
        z_base + 23,
        &mut primitives,
        &mut payloads,
    );
    glyphs_with_opacity(
        &dst_title_quads,
        if dst_active {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        },
        if dst_active { 1.0 } else { 0.72 },
        z_base + 23,
        &mut primitives,
        &mut payloads,
    );
    glyphs_with_opacity(
        &dst_sub_quads,
        Token::TEXT_SECONDARY,
        if dst_active { 0.85 } else { 0.62 },
        z_base + 23,
        &mut primitives,
        &mut payloads,
    );

    let has_caption = desc.caption.is_some();
    let pill_alpha = if has_caption { 1.0 } else { 0.0 };
    let pill_w = (rect.size.x * 0.52).clamp(180.0, 360.0);
    let pill_h = 24.0;
    let pill_rect = Rect::new(
        cx - pill_w * 0.5,
        rect.origin.y + rect.size.y - pill_h - 4.0,
        pill_w,
        pill_h,
    );
    primitives.push(glass_panel(
        pill_rect,
        pill_h * 0.5,
        Token::SURFACE_RAISED,
        if is_active {
            accent_token
        } else {
            Token::OUTLINE
        },
        1.0,
        0.0,
        pill_alpha,
        z_base + 23,
    ));
    primitives.push(surface_alpha(
        Rect::new(
            pill_rect.origin.x + 11.0,
            pill_rect.origin.y + 8.5,
            7.0,
            7.0,
        ),
        3.5,
        if ready {
            accent_token
        } else {
            Token::TEXT_DISABLED
        },
        pill_alpha,
        z_base + 24,
    ));
    if let Some(ref caption) = desc.caption {
        let cap_rect = Rect::new(
            pill_rect.origin.x + 22.0,
            pill_rect.origin.y + 2.0,
            (pill_rect.size.x - 30.0).max(20.0),
            pill_h - 4.0,
        );
        let cap_quads = shape_text(caption, cap_rect, 11.5, false);
        glyphs_with_opacity(
            &cap_quads,
            Token::TEXT_PRIMARY,
            1.0,
            z_base + 24,
            &mut primitives,
            &mut payloads,
        );
    }

    let phase_word = match desc.phase {
        TransferStagePhase::Unconfigured => "unconfigured",
        TransferStagePhase::Setup => "ready",
        TransferStagePhase::Probing => "scanning",
        TransferStagePhase::Active => "transferring",
        TransferStagePhase::Paused => "paused",
        TransferStagePhase::Done => "completed",
        TransferStagePhase::Error => "error",
    };
    let a11y_label = if let Some(p) = desc.progress {
        format!(
            "{} to {}: {} ({}%)",
            desc.source.title,
            desc.target.title,
            phase_word,
            (p * 100.0).round() as u32
        )
    } else {
        format!(
            "{} to {}: {}",
            desc.source.title, desc.target.title, phase_word
        )
    };
    let mut a11y = A11yNode::new(Role::ProgressIndicator, a11y_label, rect);
    if let Some(p) = desc.progress {
        a11y.value = format!("{}%", (p * 100.0).round() as u32);
    }
    if desc.phase.is_animated() {
        a11y.live = Some(Live::Polite);
    }

    WidgetOutput {
        primitives,
        payloads,
        a11y: Some(a11y),
        icons: icon_commands,
        ..WidgetOutput::default()
    }
}

#[must_use]
pub fn emit_transfer_stage(
    node: u64,
    desc: &TransferStageDesc,
    control: ControlState,
    state: &TransferStageState,
) -> WidgetOutput {
    emit_transfer_stage_with_shaper(node, desc, control, state, |_, _, _, _| Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOLDER_DECK_PRIM_COUNT: usize = 26;
    const IDX_BRIDGE_PULSE: usize = 2;
    const IDX_SRC_DECK_START: usize = 3;
    const IDX_DST_DECK_START: usize = IDX_SRC_DECK_START + FOLDER_DECK_PRIM_COUNT;
    const IDX_MAGNIFIER_START: usize = IDX_DST_DECK_START + FOLDER_DECK_PRIM_COUNT;
    const IDX_FLYERS_START: usize = IDX_MAGNIFIER_START + 3;
    const DECK_OFFSET_POCKET: usize = 19;

    fn prim_z(prim: &GpuPrimitiveInstance) -> u16 {
        (prim.z_and_opacity >> 16) as u16
    }

    fn prim_opacity(prim: &GpuPrimitiveInstance) -> f32 {
        f32::from((prim.z_and_opacity & 0xFFFF) as u16) / 65535.0
    }

    fn sample_desc(phase: TransferStagePhase) -> TransferStageDesc {
        TransferStageDesc::new(
            TransferEndpoint::new("Source", "D:\\Source"),
            TransferEndpoint::new("Target", "Z:\\Target"),
        )
        .with_phase(phase)
        .with_progress(Some(0.5))
    }

    #[test]
    fn setup_phase_is_static_while_active_animates() {
        let setup_desc = sample_desc(TransferStagePhase::Setup);
        let mut state = TransferStageState::new();
        let outcome = setup_desc.tick(&mut state, 0.016, MotionPolicy::normal());
        assert!(!outcome.keep_animating);
        assert!(!outcome.repaint);
        assert_eq!(state.phase_time, 0.0);

        let active_desc = sample_desc(TransferStagePhase::Active);
        let outcome = active_desc.tick(&mut state, 0.016, MotionPolicy::normal());
        assert!(outcome.keep_animating);
        assert!(outcome.repaint);
        assert!(state.phase_time > 0.0);
    }

    #[test]
    fn reduced_motion_disables_continuous_tick() {
        let active_desc = sample_desc(TransferStagePhase::Active);
        let mut state = TransferStageState::new();
        let outcome = active_desc.tick(&mut state, 0.016, MotionPolicy::reduced());
        assert!(!outcome.keep_animating);
        assert!(!outcome.repaint);
        assert_eq!(state.phase_time, 0.0);
    }

    #[test]
    fn fast_link_advances_faster_than_standard_copy() {
        let mut s_std = TransferStageState::new();
        let mut s_fast = TransferStageState::new();
        let d_std = sample_desc(TransferStagePhase::Active).with_pace(TransferPace::StandardCopy);
        let d_fast = sample_desc(TransferStagePhase::Active).with_pace(TransferPace::FastLink);

        let _ = d_std.tick(&mut s_std, 0.1, MotionPolicy::normal());
        let _ = d_fast.tick(&mut s_fast, 0.1, MotionPolicy::normal());
        assert!(s_fast.phase_time > s_std.phase_time);
    }

    #[test]
    fn stable_shape_across_all_phases() {
        let phases = [
            TransferStagePhase::Unconfigured,
            TransferStagePhase::Setup,
            TransferStagePhase::Probing,
            TransferStagePhase::Active,
            TransferStagePhase::Paused,
            TransferStagePhase::Done,
            TransferStagePhase::Error,
        ];
        let mut prim_counts = Vec::new();
        let mut payload_counts = Vec::new();
        for phase in phases {
            let desc = sample_desc(phase);
            let out = emit_transfer_stage(
                100,
                &desc,
                ControlState::default(),
                &TransferStageState { phase_time: 0.35 },
            );
            assert!(out.a11y.is_some());
            prim_counts.push(out.primitives.len());
            payload_counts.push(out.payloads.len());
        }
        let first_prims = prim_counts[0];
        let first_payloads = payload_counts[0];
        assert!(
            prim_counts.iter().all(|&c| c == first_prims),
            "primitive counts differed across phases: {prim_counts:?}"
        );
        assert!(
            payload_counts.iter().all(|&c| c == first_payloads),
            "payload counts differed across phases: {payload_counts:?}"
        );
    }

    #[test]
    fn probing_activates_source_with_magnifier_and_keeps_bridge_static() {
        let desc = sample_desc(TransferStagePhase::Probing);
        let out_t0 = emit_transfer_stage(
            101,
            &desc,
            ControlState::default(),
            &TransferStageState { phase_time: 0.0 },
        );
        let out_t1 = emit_transfer_stage(
            101,
            &desc,
            ControlState::default(),
            &TransferStageState { phase_time: 0.45 },
        );

        let src_alpha = prim_opacity(&out_t0.primitives[IDX_SRC_DECK_START]);
        let dst_alpha = prim_opacity(&out_t0.primitives[IDX_DST_DECK_START]);
        assert!(
            (src_alpha - 1.0).abs() < 0.01,
            "source should be active in Probing, got {src_alpha}"
        );
        assert!(
            (dst_alpha - ENDPOINT_DIMMED_ALPHA).abs() < 0.02,
            "target should be dimmed in Probing, got {dst_alpha}"
        );

        let mag_t0 = &out_t0.primitives[IDX_MAGNIFIER_START..IDX_MAGNIFIER_START + 3];
        let mag_t1 = &out_t1.primitives[IDX_MAGNIFIER_START..IDX_MAGNIFIER_START + 3];
        assert!(prim_opacity(&mag_t0[0]) > 0.4);
        assert!((prim_opacity(&mag_t0[1]) - 1.0).abs() < 0.01);
        assert!((prim_opacity(&mag_t0[2]) - 1.0).abs() < 0.01);
        assert_ne!(
            mag_t0[1].local_pos, mag_t1[1].local_pos,
            "probing magnifier should move smoothly over time"
        );

        assert_eq!(
            prim_opacity(&out_t0.primitives[IDX_BRIDGE_PULSE]),
            0.0,
            "bridge pulse must be hidden during Probing"
        );
        let flyers = &out_t0.primitives[IDX_FLYERS_START..IDX_FLYERS_START + 16];
        assert!(
            flyers.iter().all(|p| prim_opacity(p) == 0.0),
            "all flying cards must be hidden during Probing"
        );
    }

    #[test]
    fn active_lights_both_endpoints_with_bridge_pulse_and_flyers() {
        let desc = sample_desc(TransferStagePhase::Active);
        let out = emit_transfer_stage(
            102,
            &desc,
            ControlState::default(),
            &TransferStageState { phase_time: 0.4 },
        );

        let src_alpha = prim_opacity(&out.primitives[IDX_SRC_DECK_START]);
        let dst_alpha = prim_opacity(&out.primitives[IDX_DST_DECK_START]);
        assert!(
            (src_alpha - 1.0).abs() < 0.01,
            "source should be active in Active phase, got {src_alpha}"
        );
        assert!(
            (dst_alpha - 1.0).abs() < 0.01,
            "target should be active in Active phase, got {dst_alpha}"
        );

        let mag = &out.primitives[IDX_MAGNIFIER_START..IDX_MAGNIFIER_START + 3];
        assert!(
            mag.iter().all(|p| prim_opacity(p) == 0.0),
            "magnifier must be hidden during Active phase"
        );

        assert!(
            prim_opacity(&out.primitives[IDX_BRIDGE_PULSE]) > 0.5,
            "bridge pulse must be visible during Active phase"
        );
        let flyers = &out.primitives[IDX_FLYERS_START..IDX_FLYERS_START + 16];
        assert!(
            flyers.iter().any(|p| prim_opacity(p) > 0.2),
            "at least one flying card must be visible during Active phase"
        );
    }

    #[test]
    fn folder_deck_z_order_is_strictly_layered() {
        let desc = sample_desc(TransferStagePhase::Probing);
        let out = emit_transfer_stage(
            103,
            &desc,
            ControlState::default(),
            &TransferStageState::new(),
        );

        let src_deck = &out.primitives[IDX_SRC_DECK_START..IDX_SRC_DECK_START + FOLDER_DECK_PRIM_COUNT];
        let back_z = prim_z(&src_deck[0]);
        let pocket_z = prim_z(&src_deck[DECK_OFFSET_POCKET]);
        let highlight_z = prim_z(&src_deck[DECK_OFFSET_POCKET + 1]);
        let mag_lens_z = prim_z(&out.primitives[IDX_MAGNIFIER_START]);
        let mag_rim_z = prim_z(&out.primitives[IDX_MAGNIFIER_START + 1]);

        for prim in &src_deck[1..DECK_OFFSET_POCKET] {
            let z = prim_z(prim);
            assert!(
                z > back_z && z < pocket_z,
                "internal file card z ({z}) must be strictly between back ({back_z}) and pocket ({pocket_z})"
            );
        }
        assert!(pocket_z < highlight_z);
        assert!(highlight_z < mag_lens_z);
        assert!(mag_lens_z < mag_rim_z);
    }

    #[test]
    fn unconfigured_and_setup_dim_inactive_endpoints_while_done_keeps_both_clear() {
        for phase in [TransferStagePhase::Unconfigured, TransferStagePhase::Setup] {
            let desc = sample_desc(phase);
            let out = emit_transfer_stage(
                104,
                &desc,
                ControlState::default(),
                &TransferStageState::new(),
            );
            let src_alpha = prim_opacity(&out.primitives[IDX_SRC_DECK_START]);
            let dst_alpha = prim_opacity(&out.primitives[IDX_DST_DECK_START]);
            assert!((src_alpha - ENDPOINT_DIMMED_ALPHA).abs() < 0.02);
            assert!((dst_alpha - ENDPOINT_DIMMED_ALPHA).abs() < 0.02);
        }

        let done_desc = sample_desc(TransferStagePhase::Done);
        let done_out = emit_transfer_stage(
            105,
            &done_desc,
            ControlState::default(),
            &TransferStageState::new(),
        );
        assert!((prim_opacity(&done_out.primitives[IDX_SRC_DECK_START]) - 1.0).abs() < 0.01);
        assert!((prim_opacity(&done_out.primitives[IDX_DST_DECK_START]) - 1.0).abs() < 0.01);
    }

    #[test]
    fn endpoint_icon_emits_icon_commands() {
        let desc = TransferStageDesc::new(
            TransferEndpoint::new("Source", "D:\\A").with_icon(WidgetIcon::external_texture(7)),
            TransferEndpoint::new("Target", "Z:\\B").with_icon(WidgetIcon::external_texture(8)),
        );
        let out = emit_transfer_stage(
            1,
            &desc,
            ControlState::default(),
            &TransferStageState::new(),
        );
        assert_eq!(out.icons.len(), 2);
    }
}
