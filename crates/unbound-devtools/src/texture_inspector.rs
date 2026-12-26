use unbound_gpu::data::{
    ExternalTextureFilter, GpuClipNode, GpuInspectorParams, GpuPayload, IMAGE_FLAG_LINEAR_SOURCE,
    PrimType, SubElement,
};
use unbound_gpu::{
    DiagnosticSurface, DiagnosticViewMode, HdrAlphaMode, HdrChannelMode, HdrInspectorParams,
    HdrToneMapOp, PreviewSlotBinding, PreviewSlotSource,
};
use unbound_icons::FluentIcon;
use unbound_input::{CursorKind, DEBUG_LAYER, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::badge::BadgeVariant;
use unbound_widgets::button::ButtonVariant;
use unbound_widgets::ergonomics::{AlignX, AlignY};
use unbound_widgets::primitive::{instance, outlined};
use unbound_widgets::{
    BadgeDesc, ButtonDesc, ControlState, PointerPhase, ToggleButtonDesc, WidgetOutput,
};

use super::emit::{
    SpanTextEmitter, emit_native_badge, emit_native_button, emit_native_button_with_tokens,
    emit_native_toggle_button, push_fluent_icon, push_rgba_rect, soft_primary_button_tokens,
};
use super::i18n::DevToolsStrings;
use super::{VramChannelFilter, VramExportState};

pub const TEXTURE_INSPECTOR_MIN_ZOOM: f32 = 0.1;
pub const TEXTURE_INSPECTOR_MAX_ZOOM: f32 = 32.0;
pub const TEXTURE_INSPECTOR_CTRL_HEIGHT: f32 = 28.0;
pub const TEXTURE_INSPECTOR_CHANNEL_FOLD_WIDTH: f32 = 420.0;

const CHECKER_A_RGBA: [u8; 4] = [44, 46, 52, 255];
const CHECKER_B_RGBA: [u8; 4] = [60, 63, 70, 255];
const WIPE_LINE_RGBA: [u8; 4] = [245, 158, 11, 240];
const CROSSHAIR_RGBA: [u8; 4] = [56, 189, 248, 235];

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextureInspectorCaps {
    pub zoom_pan: bool,
    pub channels: bool,
    pub checkerboard: bool,
    pub overlay_bounds: bool,
    pub export_png: bool,
    pub depth_remap: bool,
    pub hdr_tonemap: bool,
    pub compare_wipe: bool,
    pub diagnostic_view: bool,
    pub pixel_crosshair: bool,
}

impl TextureInspectorCaps {
    pub const VRAM: Self = Self {
        zoom_pan: true,
        channels: true,
        checkerboard: true,
        overlay_bounds: true,
        export_png: true,
        depth_remap: false,
        hdr_tonemap: false,
        compare_wipe: false,
        diagnostic_view: false,
        pixel_crosshair: false,
    };

    pub const FRAME: Self = Self {
        zoom_pan: true,
        channels: true,
        checkerboard: true,
        overlay_bounds: false,
        export_png: true,
        depth_remap: true,
        hdr_tonemap: true,
        compare_wipe: true,
        diagnostic_view: true,
        pixel_crosshair: true,
    };
}

#[derive(Clone, Debug, PartialEq)]
pub enum TextureInspectorSource {
    VramResource {
        resource_id: u64,
        bindless_slot: Option<u32>,
        extent: (u32, u32),
        is_linear: bool,
        is_single_channel_r8: bool,
        uv_min: [f32; 2],
        uv_max: [f32; 2],
    },
    CapturedRt {
        capture_id: u64,
        snapshot_index: usize,
        bindless_slot: Option<u32>,
        extent: (u32, u32),
        is_depth: bool,
        is_hdr: bool,
    },
    ReplayedTarget {
        capture_id: u64,
        event_id: u32,
        bindless_slot: Option<u32>,
        extent: (u32, u32),
        is_depth: bool,
        is_hdr: bool,
    },
    Broken {
        reason: String,
    },
}

impl TextureInspectorSource {
    #[must_use]
    pub const fn extent(&self) -> (u32, u32) {
        match self {
            Self::VramResource { extent, .. }
            | Self::CapturedRt { extent, .. }
            | Self::ReplayedTarget { extent, .. } => *extent,
            Self::Broken { .. } => (0, 0),
        }
    }

    #[must_use]
    pub const fn is_depth(&self) -> bool {
        match self {
            Self::CapturedRt { is_depth, .. } | Self::ReplayedTarget { is_depth, .. } => *is_depth,
            Self::VramResource { .. } | Self::Broken { .. } => false,
        }
    }

    #[must_use]
    pub const fn is_single_channel_r8(&self) -> bool {
        match self {
            Self::VramResource {
                is_single_channel_r8,
                ..
            } => *is_single_channel_r8,
            Self::CapturedRt { .. } | Self::ReplayedTarget { .. } | Self::Broken { .. } => false,
        }
    }

    #[must_use]
    pub const fn is_hdr(&self) -> bool {
        match self {
            Self::CapturedRt { is_hdr, .. } | Self::ReplayedTarget { is_hdr, .. } => *is_hdr,
            Self::VramResource { .. } | Self::Broken { .. } => false,
        }
    }

    #[must_use]
    pub const fn uv_window(&self) -> ([f32; 2], [f32; 2]) {
        match self {
            Self::VramResource { uv_min, uv_max, .. } => (*uv_min, *uv_max),
            Self::CapturedRt { .. } | Self::ReplayedTarget { .. } | Self::Broken { .. } => {
                ([0.0, 0.0], [1.0, 1.0])
            }
        }
    }

    #[must_use]
    pub const fn to_preview_slot_source(&self) -> Option<PreviewSlotSource> {
        match self {
            Self::VramResource { resource_id, .. } => Some(PreviewSlotSource::VramResource {
                resource_id: *resource_id,
            }),
            Self::CapturedRt {
                capture_id,
                snapshot_index,
                ..
            } => Some(PreviewSlotSource::CapturedRt {
                capture_id: *capture_id,
                snapshot_index: *snapshot_index,
            }),
            Self::ReplayedTarget {
                capture_id,
                event_id,
                ..
            } => Some(PreviewSlotSource::ReplayedTarget {
                capture_id: *capture_id,
                event_id: *event_id,
            }),
            Self::Broken { .. } => None,
        }
    }

    #[must_use]
    pub const fn bindless_slot(&self) -> Option<u32> {
        match self {
            Self::VramResource { bindless_slot, .. }
            | Self::CapturedRt { bindless_slot, .. }
            | Self::ReplayedTarget { bindless_slot, .. } => *bindless_slot,
            Self::Broken { .. } => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextureInspectorState {
    pub zoom: f32,
    pub fit_mode: bool,
    pub pan: Vec2,
    pub panning: bool,
    pub channel: VramChannelFilter,
    pub channel_dropdown_open: bool,
    pub more_menu_open: bool,
    pub checkerboard: bool,
    pub overlay_bounds: bool,
    pub depth_range_enabled: bool,
    pub depth_range_min: f32,
    pub depth_range_max: f32,
    pub hdr_enabled: bool,
    pub tone_map: HdrToneMapOp,
    pub exposure_ev: f32,
    pub gamma: f32,
    pub srgb_output: bool,
    pub compare_enabled: bool,
    pub compare_wipe: f32,
    pub compare_dragging: bool,
    pub compare_slot_b: Option<PreviewSlotSource>,
    pub diagnostic_mode: DiagnosticViewMode,
    pub diagnostic_surface: DiagnosticSurface,
    pub show_crosshair: bool,
    pub crosshair_pixel: Option<[u32; 2]>,
    pub export_state: VramExportState,
}

impl Default for TextureInspectorState {
    fn default() -> Self {
        Self::new()
    }
}

impl TextureInspectorState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            zoom: 1.0,
            fit_mode: true,
            pan: Vec2::ZERO,
            panning: false,
            channel: VramChannelFilter::Rgba,
            channel_dropdown_open: false,
            more_menu_open: false,
            checkerboard: true,
            overlay_bounds: true,
            depth_range_enabled: false,
            depth_range_min: 0.0,
            depth_range_max: 1.0,
            hdr_enabled: false,
            tone_map: HdrToneMapOp::AcesFilmic,
            exposure_ev: 0.0,
            gamma: 1.0,
            srgb_output: true,
            compare_enabled: false,
            compare_wipe: 0.5,
            compare_dragging: false,
            compare_slot_b: None,
            diagnostic_mode: DiagnosticViewMode::Normal,
            diagnostic_surface: DiagnosticSurface::FrozenCanvas,
            show_crosshair: true,
            crosshair_pixel: None,
            export_state: VramExportState::Idle,
        }
    }

    pub fn zoom_at(&mut self, factor: f32, cursor_rel: Vec2) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let prev = self
            .zoom
            .clamp(TEXTURE_INSPECTOR_MIN_ZOOM, TEXTURE_INSPECTOR_MAX_ZOOM);
        let next = (prev * factor).clamp(TEXTURE_INSPECTOR_MIN_ZOOM, TEXTURE_INSPECTOR_MAX_ZOOM);
        let ratio = next / prev;
        if cursor_rel.x.is_finite() && cursor_rel.y.is_finite() {
            self.pan = Vec2::new(
                cursor_rel.x - (cursor_rel.x - self.pan.x) * ratio,
                cursor_rel.y - (cursor_rel.y - self.pan.y) * ratio,
            );
        }
        self.zoom = next;
        self.fit_mode = false;
    }

    pub fn pan_delta(&mut self, delta: Vec2) {
        if delta.x.is_finite() && delta.y.is_finite() {
            self.pan = Vec2::new(self.pan.x + delta.x, self.pan.y + delta.y);
            self.fit_mode = false;
        }
    }

    pub fn reset_fit(&mut self) {
        self.fit_mode = true;
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
    }

    pub fn set_one_to_one(&mut self) {
        self.fit_mode = false;
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
    }

    pub fn set_compare_wipe(&mut self, ratio: f32) {
        if ratio.is_finite() {
            self.compare_wipe = ratio.clamp(0.0, 1.0);
        }
    }

    #[must_use]
    pub fn effective_zoom(&self, canvas_rect: Rect, tex_extent: (u32, u32)) -> f32 {
        if tex_extent.0 == 0 || tex_extent.1 == 0 {
            return 1.0;
        }
        if !self.fit_mode {
            return self
                .zoom
                .clamp(TEXTURE_INSPECTOR_MIN_ZOOM, TEXTURE_INSPECTOR_MAX_ZOOM);
        }
        let avail_w = (canvas_rect.size.x - 16.0).max(16.0);
        let avail_h = (canvas_rect.size.y - 16.0).max(16.0);
        let sx = avail_w / tex_extent.0 as f32;
        let sy = avail_h / tex_extent.1 as f32;
        sx.min(sy)
            .clamp(TEXTURE_INSPECTOR_MIN_ZOOM, TEXTURE_INSPECTOR_MAX_ZOOM)
    }

    #[must_use]
    pub fn to_gpu_inspector_params(
        &self,
        is_depth: bool,
        is_linear_source: bool,
    ) -> GpuInspectorParams {
        let (channel_mode, alpha_mode) = match self.channel {
            VramChannelFilter::Rgba => (HdrChannelMode::Rgba, HdrAlphaMode::Straight),
            VramChannelFilter::Rgb => (HdrChannelMode::Rgba, HdrAlphaMode::Opaque),
            VramChannelFilter::Red => (HdrChannelMode::Red, HdrAlphaMode::Opaque),
            VramChannelFilter::Green => (HdrChannelMode::Green, HdrAlphaMode::Opaque),
            VramChannelFilter::Blue => (HdrChannelMode::Blue, HdrAlphaMode::Opaque),
            VramChannelFilter::Alpha => (HdrChannelMode::Alpha, HdrAlphaMode::Opaque),
            VramChannelFilter::Luma => (HdrChannelMode::Luma, HdrAlphaMode::Opaque),
        };
        let range_enabled = (is_depth && self.depth_range_enabled)
            || (self.depth_range_enabled && self.depth_range_max > self.depth_range_min);
        let params = HdrInspectorParams {
            tone_map: if self.hdr_enabled {
                self.tone_map
            } else {
                HdrToneMapOp::Linear
            },
            exposure_ev: if self.hdr_enabled {
                self.exposure_ev.clamp(-12.0, 12.0)
            } else {
                0.0
            },
            gamma: self.gamma.clamp(0.1, 4.0),
            srgb_output: self.srgb_output,
            source_srgb: !is_linear_source && !is_depth,
            range_enabled,
            range_min: self.depth_range_min,
            range_max: if self.depth_range_max > self.depth_range_min {
                self.depth_range_max
            } else {
                self.depth_range_min + 1e-4
            },
            channel_mode,
            alpha_mode,
            ..HdrInspectorParams::default()
        };
        params.to_gpu_params()
    }

    #[must_use]
    pub fn canvas_point_to_pixel(
        &self,
        canvas_rect: Rect,
        tex_extent: (u32, u32),
        point: Vec2,
    ) -> Option<[u32; 2]> {
        let inside = point.x >= canvas_rect.origin.x
            && point.x <= canvas_rect.max().x
            && point.y >= canvas_rect.origin.y
            && point.y <= canvas_rect.max().y;
        if tex_extent.0 == 0 || tex_extent.1 == 0 || !inside {
            return None;
        }
        let zoom = self.effective_zoom(canvas_rect, tex_extent);
        let draw_w = tex_extent.0 as f32 * zoom;
        let draw_h = tex_extent.1 as f32 * zoom;
        if draw_w <= 0.0 || draw_h <= 0.0 {
            return None;
        }
        let cx = canvas_rect.origin.x + canvas_rect.size.x * 0.5 + self.pan.x;
        let cy = canvas_rect.origin.y + canvas_rect.size.y * 0.5 + self.pan.y;
        let origin_x = cx - draw_w * 0.5;
        let origin_y = cy - draw_h * 0.5;
        let u = (point.x - origin_x) / draw_w;
        let v = (point.y - origin_y) / draw_h;
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            return None;
        }
        let px = ((u * tex_extent.0 as f32).floor() as u32).min(tex_extent.0 - 1);
        let py = ((v * tex_extent.1 as f32).floor() as u32).min(tex_extent.1 - 1);
        Some([px, py])
    }
}

#[derive(Copy, Clone, Debug)]
pub struct TextureInspectorKeys {
    pub canvas: u64,
    pub zoom_fit: u64,
    pub zoom_one_to_one: u64,
    pub channel_key: fn(VramChannelFilter) -> u64,
    pub channel_dropdown: u64,
    pub checkerboard: u64,
    pub export_png: u64,
    pub overlay_bounds: Option<u64>,
    pub depth_remap: Option<u64>,
    pub hdr_tonemap: Option<u64>,
    pub compare_toggle: Option<u64>,
    pub compare_handle: Option<u64>,
    pub diagnostic_mode: Option<u64>,
    pub diagnostic_surface: Option<u64>,
    pub crosshair_toggle: Option<u64>,
    pub more_menu: Option<u64>,
    pub compare_slot_b: Option<u64>,
    pub depth_min_dec: Option<u64>,
    pub depth_min_inc: Option<u64>,
    pub depth_max_dec: Option<u64>,
    pub depth_max_inc: Option<u64>,
    pub depth_reset: Option<u64>,
    pub hdr_ev_dec: Option<u64>,
    pub hdr_ev_inc: Option<u64>,
    pub hdr_gamma_dec: Option<u64>,
    pub hdr_gamma_inc: Option<u64>,
    pub hdr_reset: Option<u64>,
    pub hdr_tonemap_op_key: Option<fn(HdrToneMapOp) -> u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureToolbarOverflowItem {
    pub key: u64,
    pub label: String,
    pub active: bool,
    pub disabled: bool,
}

#[derive(Clone, Debug, Default)]
pub struct TextureInspectorEmitResult {
    pub canvas_rect: Rect,
    pub full_tex_rect: Rect,
    pub preview_slots: [Option<PreviewSlotBinding>; 2],
    pub preview_primitive_indices: [Option<usize>; 2],
    pub channel_dropdown_btn_rect: Rect,
    pub more_menu_btn_rect: Rect,
    pub compare_slot_b_btn_rect: Rect,
    pub overflow_items: Vec<TextureToolbarOverflowItem>,
    pub wipe_handle_rect: Option<Rect>,
    pub compare_res_mismatch_badge_rect: Option<Rect>,
    pub compare_res_mismatch_badge_text: Option<String>,
    pub gpu_params: GpuInspectorParams,
}

#[must_use]
pub fn format_compare_resolution_mismatch_compact(
    strings: &DevToolsStrings,
    extent_a: (u32, u32),
    extent_b: (u32, u32),
) -> Option<String> {
    if extent_a.0 == 0
        || extent_a.1 == 0
        || extent_b.0 == 0
        || extent_b.1 == 0
        || extent_a == extent_b
    {
        return None;
    }
    Some(format!(
        "{}: {}×{} · {}: {}×{}",
        strings.tex_compare_slot_a,
        extent_a.0,
        extent_a.1,
        strings.tex_compare_slot_b,
        extent_b.0,
        extent_b.1
    ))
}

#[must_use]
pub fn format_compare_resolution_mismatch_badge(
    strings: &DevToolsStrings,
    extent_a: (u32, u32),
    extent_b: (u32, u32),
) -> Option<String> {
    let compact = format_compare_resolution_mismatch_compact(strings, extent_a, extent_b)?;
    if strings.tex_compare_res_mismatch_prefix.is_empty() {
        Some(compact)
    } else {
        Some(format!(
            "{} · {}",
            strings.tex_compare_res_mismatch_prefix, compact
        ))
    }
}

#[must_use]
pub const fn hdr_tone_map_label(op: HdrToneMapOp) -> &'static str {
    match op {
        HdrToneMapOp::Linear => "Linear",
        HdrToneMapOp::AcesFilmic => "ACES",
        HdrToneMapOp::AgX => "AgX",
        HdrToneMapOp::KhronosPbrNeutral => "PBR Neutral",
        HdrToneMapOp::ReinhardExtended => "Reinhard",
    }
}

#[must_use]
pub const fn diagnostic_mode_label(
    mode: DiagnosticViewMode,
    strings: &DevToolsStrings,
) -> &'static str {
    match mode {
        DiagnosticViewMode::Normal => strings.tex_diag_normal,
        DiagnosticViewMode::Overdraw => strings.tex_diag_overdraw,
        DiagnosticViewMode::Wireframe => strings.tex_diag_wireframe,
        DiagnosticViewMode::ClipBounds => strings.tex_diag_clip_bounds,
        DiagnosticViewMode::OpaqueCore => strings.tex_diag_opaque_core,
        DiagnosticViewMode::PassIsolation { .. } => strings.tex_diag_pass_isolation,
    }
}

#[expect(clippy::too_many_arguments)]
pub(crate) fn emit_texture_inspector(
    bounds: Rect,
    caps: TextureInspectorCaps,
    state: &TextureInspectorState,
    source_a: Option<&TextureInspectorSource>,
    source_b: Option<&TextureInspectorSource>,
    keys: &TextureInspectorKeys,
    compare_b_label: Option<&str>,
    hovered_key: Option<u64>,
    strings: &DevToolsStrings,
    z_chrome: u16,
    z_content: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    tooltips: &mut Vec<(u64, Rect, &'static str)>,
) -> TextureInspectorEmitResult {
    let mut res = TextureInspectorEmitResult::default();
    if bounds.size.x <= 8.0 || bounds.size.y <= 8.0 {
        return res;
    }

    let ctrl_h = TEXTURE_INSPECTOR_CTRL_HEIGHT.min(bounds.size.y);
    let ctrl_rect = Rect::new(bounds.origin.x, bounds.origin.y, bounds.size.x, ctrl_h);
    let show_depth_bar = caps.depth_remap && state.depth_range_enabled;
    let show_hdr_bar = caps.hdr_tonemap && state.hdr_enabled;
    let show_compare_bar = caps.compare_wipe && state.compare_enabled;
    let active_param_rows =
        usize::from(show_depth_bar) + usize::from(show_hdr_bar) + usize::from(show_compare_bar);
    let param_row_h = 24.0f32;
    let max_param_h =
        ((bounds.size.y - ctrl_h - 48.0).max(0.0)).min(active_param_rows as f32 * param_row_h);
    let param_bar_h = if active_param_rows > 0 && max_param_h >= param_row_h {
        max_param_h
    } else {
        0.0
    };
    let canvas_y = bounds.origin.y + ctrl_h + param_bar_h;
    let canvas_rect = Rect::new(
        bounds.origin.x,
        canvas_y,
        bounds.size.x,
        (bounds.max().y - canvas_y).max(0.0),
    );
    res.canvas_rect = canvas_rect;

    out.primitives.push(outlined(
        ctrl_rect,
        0.0,
        Token::SURFACE_RAISED,
        Token::DIVIDER,
        1.0,
        0.0,
        z_chrome,
    ));

    let mut cx = ctrl_rect.origin.x + 6.0;
    let cy = ctrl_rect.origin.y + 3.0;
    let btn_h = (ctrl_h - 6.0).max(18.0);
    let max_x = ctrl_rect.max().x - 6.0;

    if caps.zoom_pan && cx + 76.0 <= max_x {
        let fit_rect = Rect::new(cx, cy, 34.0, btn_h);
        emit_small_toggle(
            out,
            emitter,
            keys.zoom_fit,
            fit_rect,
            "Fit",
            state.fit_mode,
            hovered_key == Some(keys.zoom_fit),
            z_chrome + 1,
        );
        cx += 38.0;

        let one_rect = Rect::new(cx, cy, 34.0, btn_h);
        let is_1to1 = !state.fit_mode && (state.zoom - 1.0).abs() < 0.01;
        emit_small_toggle(
            out,
            emitter,
            keys.zoom_one_to_one,
            one_rect,
            "1:1",
            is_1to1,
            hovered_key == Some(keys.zoom_one_to_one),
            z_chrome + 1,
        );
        cx += 40.0;
    }

    if caps.channels && cx + 52.0 <= max_x {
        let fold_channels = bounds.size.x < TEXTURE_INSPECTOR_CHANNEL_FOLD_WIDTH;
        if fold_channels {
            let w = 58.0f32.min((max_x - cx).max(36.0));
            let r = Rect::new(cx, cy, w, btn_h);
            res.channel_dropdown_btn_rect = r;
            let label = format!("{} ▾", state.channel.label());
            emit_small_toggle(
                out,
                emitter,
                keys.channel_dropdown,
                r,
                &label,
                state.channel_dropdown_open,
                hovered_key == Some(keys.channel_dropdown),
                z_chrome + 1,
            );
            cx += w + 4.0;
        } else {
            let single_r8 = source_a.is_some_and(TextureInspectorSource::is_single_channel_r8);
            for ch in VramChannelFilter::ALL {
                let lbl = ch.label();
                let w = (emitter.measure_width(lbl, 10.0, 600) + 12.0).max(24.0);
                if cx + w > max_x {
                    break;
                }
                let r = Rect::new(cx, cy, w, btn_h);
                let k = (keys.channel_key)(ch);
                let disabled = single_r8
                    && matches!(
                        ch,
                        VramChannelFilter::Green
                            | VramChannelFilter::Blue
                            | VramChannelFilter::Alpha
                    );
                emit_small_toggle_ex(
                    out,
                    emitter,
                    k,
                    r,
                    lbl,
                    state.channel == ch && !disabled,
                    hovered_key == Some(k) && !disabled,
                    disabled,
                    z_chrome + 1,
                );
                cx += w + 2.0;
            }
            cx += 4.0;
        }
    }

    if caps.checkerboard && cx + 26.0 <= max_x {
        let r = Rect::new(cx, cy, 24.0, btn_h);
        emit_icon_toggle(
            out,
            keys.checkerboard,
            r,
            FluentIcon::Grid,
            state.checkerboard,
            hovered_key == Some(keys.checkerboard),
            z_chrome + 1,
            z_text,
        );
        cx += 28.0;
    }

    let right_reserve = if keys.more_menu.is_some() || caps.export_png {
        28.0
    } else {
        0.0
    };
    let inline_max_x = (max_x - right_reserve).max(cx);

    if caps.depth_remap
        && let Some(k) = keys.depth_remap
    {
        let w = (emitter.measure_width(strings.tex_depth_remap, 10.0, 600) + 12.0).max(44.0);
        if cx + w <= inline_max_x {
            let r = Rect::new(cx, cy, w, btn_h);
            emit_small_toggle(
                out,
                emitter,
                k,
                r,
                strings.tex_depth_remap,
                state.depth_range_enabled,
                hovered_key == Some(k),
                z_chrome + 1,
            );
            cx += w + 4.0;
        } else if keys.more_menu.is_some() {
            res.overflow_items.push(TextureToolbarOverflowItem {
                key: k,
                label: strings.tex_depth_remap.to_owned(),
                active: state.depth_range_enabled,
                disabled: false,
            });
        }
    }

    if caps.hdr_tonemap
        && let Some(k) = keys.hdr_tonemap
    {
        let hdr_lbl = if state.hdr_enabled {
            format!(
                "{} {}",
                strings.tex_hdr_tonemap,
                hdr_tone_map_label(state.tone_map)
            )
        } else {
            strings.tex_hdr_tonemap.to_owned()
        };
        let w = (emitter.measure_width(&hdr_lbl, 10.0, 600) + 12.0).max(42.0);
        if cx + w <= inline_max_x {
            let r = Rect::new(cx, cy, w, btn_h);
            emit_small_toggle(
                out,
                emitter,
                k,
                r,
                &hdr_lbl,
                state.hdr_enabled,
                hovered_key == Some(k),
                z_chrome + 1,
            );
            cx += w + 4.0;
        } else if keys.more_menu.is_some() {
            res.overflow_items.push(TextureToolbarOverflowItem {
                key: k,
                label: hdr_lbl,
                active: state.hdr_enabled,
                disabled: false,
            });
        }
    }

    if caps.compare_wipe
        && let Some(k) = keys.compare_toggle
    {
        let w = (emitter.measure_width(strings.tex_compare_wipe, 10.0, 600) + 12.0).max(52.0);
        if cx + w <= inline_max_x {
            let r = Rect::new(cx, cy, w, btn_h);
            emit_small_toggle(
                out,
                emitter,
                k,
                r,
                strings.tex_compare_wipe,
                state.compare_enabled,
                hovered_key == Some(k),
                z_chrome + 1,
            );
            cx += w + 4.0;
        } else if keys.more_menu.is_some() {
            res.overflow_items.push(TextureToolbarOverflowItem {
                key: k,
                label: strings.tex_compare_wipe.to_owned(),
                active: state.compare_enabled,
                disabled: false,
            });
        }
    }

    if caps.diagnostic_view
        && let Some(k) = keys.diagnostic_mode
    {
        let label = diagnostic_mode_label(state.diagnostic_mode, strings);
        let w = (emitter.measure_width(label, 10.0, 600) + 12.0).max(52.0);
        if cx + w <= inline_max_x {
            let r = Rect::new(cx, cy, w, btn_h);
            emit_small_toggle(
                out,
                emitter,
                k,
                r,
                label,
                state.diagnostic_mode != DiagnosticViewMode::Normal,
                hovered_key == Some(k),
                z_chrome + 1,
            );
            cx += w + 4.0;
        } else if keys.more_menu.is_some() {
            res.overflow_items.push(TextureToolbarOverflowItem {
                key: k,
                label: label.to_owned(),
                active: state.diagnostic_mode != DiagnosticViewMode::Normal,
                disabled: false,
            });
        }
    }

    if caps.diagnostic_view
        && let Some(k) = keys.diagnostic_surface
    {
        let is_live = state.diagnostic_surface == DiagnosticSurface::LiveViewport;
        let label = if is_live {
            strings.tex_diag_surface_live
        } else {
            strings.tex_diag_surface_frozen
        };
        let w = (emitter.measure_width(label, 10.0, 600) + 12.0).max(44.0);
        if cx + w <= inline_max_x {
            let r = Rect::new(cx, cy, w, btn_h);
            emit_small_toggle(
                out,
                emitter,
                k,
                r,
                label,
                is_live,
                hovered_key == Some(k),
                z_chrome + 1,
            );
            cx += w + 4.0;
        } else if keys.more_menu.is_some() {
            res.overflow_items.push(TextureToolbarOverflowItem {
                key: k,
                label: label.to_owned(),
                active: is_live,
                disabled: false,
            });
        }
    }

    if caps.pixel_crosshair
        && let Some(k) = keys.crosshair_toggle
    {
        if cx + 26.0 <= inline_max_x {
            let r = Rect::new(cx, cy, 24.0, btn_h);
            emit_icon_toggle(
                out,
                k,
                r,
                FluentIcon::Inspect,
                state.show_crosshair,
                hovered_key == Some(k),
                z_chrome + 1,
                z_text,
            );
            tooltips.push((k, r, strings.tex_crosshair));
            cx += 28.0;
        } else if keys.more_menu.is_some() {
            res.overflow_items.push(TextureToolbarOverflowItem {
                key: k,
                label: strings.tex_crosshair.to_owned(),
                active: state.show_crosshair,
                disabled: false,
            });
        }
    }

    let export_busy = matches!(state.export_state, VramExportState::InProgress { .. });
    let export_inline = caps.export_png
        && (res.overflow_items.is_empty() && cx + 28.0 <= max_x
            || keys.more_menu.is_none() && cx + 28.0 <= max_x);
    if export_inline {
        let exp_w = 24.0;
        let r = Rect::new(max_x - exp_w, cy, exp_w, btn_h);
        let mut desc = ButtonDesc::new(r, "").with_variant(ButtonVariant::Subtle);
        desc.radius = 4.0;
        let ctrl_state = ControlState {
            phase: if hovered_key == Some(keys.export_png) && !export_busy {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            },
            focused: false,
            focus_visible: false,
            disabled: export_busy,
            selected: false,
        };
        emit_native_button(
            out,
            emitter,
            keys.export_png,
            &desc,
            ctrl_state,
            "",
            10.0,
            500,
            z_chrome + 1,
            None,
        );
        push_fluent_icon(
            out,
            FluentIcon::Download,
            r,
            13.0,
            if export_busy {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            },
            z_text,
        );
    } else if caps.export_png && keys.more_menu.is_some() {
        res.overflow_items.push(TextureToolbarOverflowItem {
            key: keys.export_png,
            label: strings.tex_export_png.to_owned(),
            active: false,
            disabled: export_busy,
        });
    }

    if !res.overflow_items.is_empty()
        && let Some(more_key) = keys.more_menu
        && max_x - ctrl_rect.origin.x >= 28.0
    {
        let more_w = 24.0;
        let r = Rect::new(
            (max_x - more_w).max(ctrl_rect.origin.x + 4.0),
            cy,
            more_w,
            btn_h,
        );
        res.more_menu_btn_rect = r;
        emit_icon_toggle(
            out,
            more_key,
            r,
            FluentIcon::MoreHorizontal,
            state.more_menu_open,
            hovered_key == Some(more_key),
            z_chrome + 1,
            z_text,
        );
        tooltips.push((more_key, r, strings.tex_more_menu));
    }

    if param_bar_h > 0.0 {
        let mut py = ctrl_rect.max().y;
        let param_max_y = ctrl_rect.max().y + param_bar_h;
        if show_depth_bar && py + param_row_h <= param_max_y + 0.5 {
            let row_rect = Rect::new(bounds.origin.x, py, bounds.size.x, param_row_h);
            emit_depth_param_row(
                row_rect,
                state,
                keys,
                hovered_key,
                strings,
                z_chrome,
                z_text,
                out,
                emitter,
            );
            py += param_row_h;
        }
        if show_hdr_bar && py + param_row_h <= param_max_y + 0.5 {
            let row_rect = Rect::new(bounds.origin.x, py, bounds.size.x, param_row_h);
            emit_hdr_param_row(
                row_rect,
                state,
                keys,
                hovered_key,
                strings,
                z_chrome,
                z_text,
                out,
                emitter,
            );
            py += param_row_h;
        }
        if show_compare_bar && py + param_row_h <= param_max_y + 0.5 {
            let row_rect = Rect::new(bounds.origin.x, py, bounds.size.x, param_row_h);
            res.compare_slot_b_btn_rect = emit_compare_param_row(
                row_rect,
                state,
                keys,
                compare_b_label.unwrap_or(strings.tex_compare_auto),
                hovered_key,
                strings,
                z_chrome,
                z_text,
                out,
                emitter,
            );
        }
    }

    if canvas_rect.size.x <= 4.0 || canvas_rect.size.y <= 4.0 {
        return res;
    }

    let canvas_clip_idx = out.clips.len() as u32;
    out.clips.push(GpuClipNode::from_aabb([
        canvas_rect.origin.x,
        canvas_rect.origin.y,
        canvas_rect.max().x,
        canvas_rect.max().y,
    ]));

    let mut bg = outlined(
        canvas_rect,
        0.0,
        Token::SURFACE_SUNKEN,
        Token::DIVIDER,
        1.0,
        0.0,
        z_content,
    );
    bg.clip_idx = canvas_clip_idx;
    out.primitives.push(bg);

    out.sub_hits.push(
        HitRegion::new(
            keys.canvas,
            DEBUG_LAYER,
            u32::from(z_content + 1),
            canvas_rect,
        )
        .with_cursor(if state.panning {
            CursorKind::Grabbing
        } else if caps.pixel_crosshair && state.show_crosshair {
            CursorKind::Crosshair
        } else {
            CursorKind::Grab
        }),
    );

    let Some(src_a) = source_a else {
        emitter.push_plain(
            out,
            strings.tex_unavailable_hint,
            canvas_rect,
            10.5,
            500,
            AlignX::Center,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_text,
        );
        return res;
    };

    if let TextureInspectorSource::Broken { reason } = src_a {
        emitter.push_plain(
            out,
            reason,
            canvas_rect,
            10.5,
            500,
            AlignX::Center,
            AlignY::Middle,
            Token::ERROR,
            z_text,
        );
        return res;
    }

    let tex_extent = src_a.extent();
    if tex_extent.0 == 0 || tex_extent.1 == 0 {
        emitter.push_plain(
            out,
            strings.tex_unavailable_hint,
            canvas_rect,
            10.5,
            500,
            AlignX::Center,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_text,
        );
        return res;
    }

    let is_linear_a = matches!(
        src_a,
        TextureInspectorSource::VramResource {
            is_linear: true,
            ..
        }
    ) || src_a.is_hdr();
    let gpu_params = state.to_gpu_inspector_params(src_a.is_depth(), is_linear_a);
    res.gpu_params = gpu_params;

    let effective_zoom = state.effective_zoom(canvas_rect, tex_extent);
    let draw_w = tex_extent.0 as f32 * effective_zoom;
    let draw_h = tex_extent.1 as f32 * effective_zoom;
    let cx_pos = canvas_rect.origin.x + canvas_rect.size.x * 0.5 + state.pan.x;
    let cy_pos = canvas_rect.origin.y + canvas_rect.size.y * 0.5 + state.pan.y;
    let full_tex_rect = Rect::new(cx_pos - draw_w * 0.5, cy_pos - draw_h * 0.5, draw_w, draw_h);
    res.full_tex_rect = full_tex_rect;

    if state.checkerboard {
        emit_checkerboard(
            out,
            full_tex_rect,
            canvas_rect,
            canvas_clip_idx,
            z_content + 1,
        );
    }

    let (uv_min_a, uv_max_a) = src_a.uv_window();
    let compare_active = caps.compare_wipe && state.compare_enabled && source_b.is_some();
    let wipe_t = state.compare_wipe.clamp(0.0, 1.0);
    let wipe_x = full_tex_rect.origin.x + full_tex_rect.size.x * wipe_t;

    let slot_a_rect = if compare_active {
        Rect::new(
            full_tex_rect.origin.x,
            full_tex_rect.origin.y,
            (wipe_x - full_tex_rect.origin.x).max(0.0),
            full_tex_rect.size.y,
        )
    } else {
        full_tex_rect
    };
    let slot_a_uv_max = if compare_active {
        [
            uv_min_a[0] + (uv_max_a[0] - uv_min_a[0]) * wipe_t,
            uv_max_a[1],
        ]
    } else {
        uv_max_a
    };

    if let Some(slot_src_a) = src_a.to_preview_slot_source() {
        let prim_idx = push_inspector_texture_quad(
            out,
            slot_a_rect,
            uv_min_a,
            slot_a_uv_max,
            src_a.bindless_slot(),
            is_linear_a,
            state.channel,
            effective_zoom >= 2.0,
            canvas_clip_idx,
            z_content + 2,
        );
        res.preview_primitive_indices[0] = Some(prim_idx);
        res.preview_slots[0] = Some(PreviewSlotBinding {
            slot_index: 0,
            source: slot_src_a,
            bindless_slot: src_a.bindless_slot(),
            extent: tex_extent,
            is_depth: src_a.is_depth(),
            uv_min: uv_min_a,
            uv_max: slot_a_uv_max,
        });
    }

    if compare_active
        && let Some(src_b) = source_b
        && let Some(slot_src_b) = src_b.to_preview_slot_source()
    {
        let (uv_min_b, uv_max_b) = src_b.uv_window();
        let slot_b_uv_min = [
            uv_min_b[0] + (uv_max_b[0] - uv_min_b[0]) * wipe_t,
            uv_min_b[1],
        ];
        let slot_b_rect = Rect::new(
            wipe_x,
            full_tex_rect.origin.y,
            (full_tex_rect.max().x - wipe_x).max(0.0),
            full_tex_rect.size.y,
        );
        let is_linear_b = matches!(
            src_b,
            TextureInspectorSource::VramResource {
                is_linear: true,
                ..
            }
        ) || src_b.is_hdr();
        let prim_idx_b = push_inspector_texture_quad(
            out,
            slot_b_rect,
            slot_b_uv_min,
            uv_max_b,
            src_b.bindless_slot(),
            is_linear_b,
            state.channel,
            effective_zoom >= 2.0,
            canvas_clip_idx,
            z_content + 3,
        );
        res.preview_primitive_indices[1] = Some(prim_idx_b);
        res.preview_slots[1] = Some(PreviewSlotBinding {
            slot_index: 1,
            source: slot_src_b,
            bindless_slot: src_b.bindless_slot(),
            extent: src_b.extent(),
            is_depth: src_b.is_depth(),
            uv_min: slot_b_uv_min,
            uv_max: uv_max_b,
        });

        let vis_top = full_tex_rect.origin.y.max(canvas_rect.origin.y);
        let vis_bot = full_tex_rect.max().y.min(canvas_rect.max().y);
        let vis_h = (vis_bot - vis_top).max(0.0);
        let line_rect = Rect::new(wipe_x - 1.0, vis_top, 2.0, vis_h);
        push_rgba_rect(
            &mut out.primitives,
            line_rect,
            WIPE_LINE_RGBA,
            0.0,
            z_content + 4,
        );
        if let Some(last) = out.primitives.last_mut() {
            last.clip_idx = canvas_clip_idx;
        }
        let handle_rect = Rect::new(wipe_x - 6.0, vis_top, 12.0, vis_h);
        res.wipe_handle_rect = Some(handle_rect);
        if let Some(handle_key) = keys.compare_handle {
            out.sub_hits.push(
                HitRegion::new(
                    handle_key,
                    DEBUG_LAYER,
                    u32::from(z_content + 6),
                    handle_rect,
                )
                .with_cursor(CursorKind::ResizeEastWest),
            );
        }

        let extent_b = src_b.extent();
        if let Some(full_label) =
            format_compare_resolution_mismatch_badge(strings, tex_extent, extent_b)
        {
            const BADGE_H: f32 = 18.0;
            const BADGE_PAD: f32 = 6.0;
            let max_badge_w = (canvas_rect.size.x - BADGE_PAD * 2.0).max(0.0);
            if max_badge_w >= 40.0 && canvas_rect.size.y >= BADGE_H + BADGE_PAD * 2.0 {
                let full_w = (emitter.measure_width(&full_label, 9.5, 600) + 14.0).ceil();
                let (badge_text, badge_w) = if full_w <= max_badge_w {
                    (full_label, full_w)
                } else {
                    let compact =
                        format_compare_resolution_mismatch_compact(strings, tex_extent, extent_b)
                            .unwrap_or(full_label);
                    let compact_w = (emitter.measure_width(&compact, 9.5, 600) + 14.0)
                        .ceil()
                        .min(max_badge_w);
                    (compact, compact_w)
                };
                let badge_rect = Rect::new(
                    canvas_rect.max().x - badge_w - BADGE_PAD,
                    canvas_rect.origin.y + BADGE_PAD,
                    badge_w,
                    BADGE_H,
                );
                let prim_start = out.primitives.len();
                let badge_desc =
                    BadgeDesc::new(badge_rect, &badge_text).variant(BadgeVariant::Warning);
                emit_native_badge(
                    out,
                    emitter,
                    &badge_desc,
                    &badge_text,
                    9.5,
                    600,
                    z_content + 6,
                );
                for prim in &mut out.primitives[prim_start..] {
                    prim.clip_idx = canvas_clip_idx;
                }
                res.compare_res_mismatch_badge_rect = Some(badge_rect);
                res.compare_res_mismatch_badge_text = Some(badge_text);
            }
        }
    }

    if caps.pixel_crosshair
        && state.show_crosshair
        && let Some([px, py]) = state.crosshair_pixel
        && px < tex_extent.0
        && py < tex_extent.1
    {
        let screen_x = full_tex_rect.origin.x + (px as f32 + 0.5) * effective_zoom;
        let screen_y = full_tex_rect.origin.y + (py as f32 + 0.5) * effective_zoom;
        if screen_x >= canvas_rect.origin.x
            && screen_x <= canvas_rect.max().x
            && screen_y >= canvas_rect.origin.y
            && screen_y <= canvas_rect.max().y
        {
            let h_line = Rect::new(
                canvas_rect.origin.x,
                screen_y - 0.5,
                canvas_rect.size.x,
                1.0,
            );
            let v_line = Rect::new(
                screen_x - 0.5,
                canvas_rect.origin.y,
                1.0,
                canvas_rect.size.y,
            );
            push_rgba_rect(
                &mut out.primitives,
                h_line,
                CROSSHAIR_RGBA,
                0.0,
                z_content + 5,
            );
            if let Some(last) = out.primitives.last_mut() {
                last.clip_idx = canvas_clip_idx;
            }
            push_rgba_rect(
                &mut out.primitives,
                v_line,
                CROSSHAIR_RGBA,
                0.0,
                z_content + 5,
            );
            if let Some(last) = out.primitives.last_mut() {
                last.clip_idx = canvas_clip_idx;
            }
        }
    }

    res
}

#[expect(clippy::too_many_arguments)]
fn emit_depth_param_row(
    row_rect: Rect,
    state: &TextureInspectorState,
    keys: &TextureInspectorKeys,
    hovered_key: Option<u64>,
    strings: &DevToolsStrings,
    z_chrome: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    out.primitives.push(outlined(
        row_rect,
        0.0,
        Token::SURFACE_SUNKEN,
        Token::DIVIDER,
        1.0,
        0.0,
        z_chrome,
    ));
    let mut x = row_rect.origin.x + 8.0;
    let y = row_rect.origin.y + 3.0;
    let h = (row_rect.size.y - 6.0).max(16.0);
    let max_x = row_rect.max().x - 8.0;

    let min_lbl = format!("{}: {:.2}", strings.tex_depth_min, state.depth_range_min);
    let min_w = (emitter.measure_width(&min_lbl, 10.0, 500) + 4.0).max(48.0);
    if x + min_w <= max_x {
        emitter.push_plain(
            out,
            &min_lbl,
            Rect::new(x, row_rect.origin.y, min_w, row_rect.size.y),
            10.0,
            500,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_text,
        );
        x += min_w + 4.0;
    }
    for (opt_key, lbl) in [(keys.depth_min_dec, "-"), (keys.depth_min_inc, "+")] {
        if let Some(k) = opt_key
            && x + 20.0 <= max_x
        {
            emit_small_toggle(
                out,
                emitter,
                k,
                Rect::new(x, y, 18.0, h),
                lbl,
                false,
                hovered_key == Some(k),
                z_chrome + 1,
            );
            x += 20.0;
        }
    }
    x += 6.0;

    let max_lbl = format!("{}: {:.2}", strings.tex_depth_max, state.depth_range_max);
    let max_w = (emitter.measure_width(&max_lbl, 10.0, 500) + 4.0).max(48.0);
    if x + max_w <= max_x {
        emitter.push_plain(
            out,
            &max_lbl,
            Rect::new(x, row_rect.origin.y, max_w, row_rect.size.y),
            10.0,
            500,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_text,
        );
        x += max_w + 4.0;
    }
    for (opt_key, lbl) in [(keys.depth_max_dec, "-"), (keys.depth_max_inc, "+")] {
        if let Some(k) = opt_key
            && x + 20.0 <= max_x
        {
            emit_small_toggle(
                out,
                emitter,
                k,
                Rect::new(x, y, 18.0, h),
                lbl,
                false,
                hovered_key == Some(k),
                z_chrome + 1,
            );
            x += 20.0;
        }
    }
    if let Some(k) = keys.depth_reset {
        let rw = (emitter.measure_width(strings.tex_reset, 9.5, 500) + 10.0).max(36.0);
        if x + 6.0 + rw <= max_x {
            emit_small_toggle(
                out,
                emitter,
                k,
                Rect::new(x + 6.0, y, rw, h),
                strings.tex_reset,
                false,
                hovered_key == Some(k),
                z_chrome + 1,
            );
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_hdr_param_row(
    row_rect: Rect,
    state: &TextureInspectorState,
    keys: &TextureInspectorKeys,
    hovered_key: Option<u64>,
    strings: &DevToolsStrings,
    z_chrome: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    out.primitives.push(outlined(
        row_rect,
        0.0,
        Token::SURFACE_SUNKEN,
        Token::DIVIDER,
        1.0,
        0.0,
        z_chrome,
    ));
    let mut x = row_rect.origin.x + 8.0;
    let y = row_rect.origin.y + 3.0;
    let h = (row_rect.size.y - 6.0).max(16.0);
    let max_x = row_rect.max().x - 8.0;

    if let Some(op_key_fn) = keys.hdr_tonemap_op_key {
        let ops = [
            HdrToneMapOp::Linear,
            HdrToneMapOp::AcesFilmic,
            HdrToneMapOp::AgX,
            HdrToneMapOp::KhronosPbrNeutral,
            HdrToneMapOp::ReinhardExtended,
        ];
        for op in ops {
            let lbl = hdr_tone_map_label(op);
            let w = (emitter.measure_width(lbl, 9.5, 500) + 8.0).max(34.0);
            if x + w > max_x {
                break;
            }
            let k = op_key_fn(op);
            let active = state.tone_map == op && (state.hdr_enabled || op == HdrToneMapOp::Linear);
            emit_small_toggle(
                out,
                emitter,
                k,
                Rect::new(x, y, w, h),
                lbl,
                active,
                hovered_key == Some(k),
                z_chrome + 1,
            );
            x += w + 3.0;
        }
        x += 5.0;
    } else if let Some(k) = keys.hdr_tonemap {
        let op_lbl = hdr_tone_map_label(state.tone_map);
        let op_w = (emitter.measure_width(op_lbl, 10.0, 600) + 10.0).max(46.0);
        if x + op_w <= max_x {
            emit_small_toggle(
                out,
                emitter,
                k,
                Rect::new(x, y, op_w, h),
                op_lbl,
                true,
                hovered_key == Some(k),
                z_chrome + 1,
            );
            x += op_w + 8.0;
        }
    }

    let ev_lbl = format!("{}: {:+.1}", strings.tex_hdr_ev, state.exposure_ev);
    let ev_w = (emitter.measure_width(&ev_lbl, 10.0, 500) + 4.0).max(48.0);
    if x + ev_w <= max_x {
        emitter.push_plain(
            out,
            &ev_lbl,
            Rect::new(x, row_rect.origin.y, ev_w, row_rect.size.y),
            10.0,
            500,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_text,
        );
        x += ev_w + 4.0;
    }
    for (opt_key, lbl) in [(keys.hdr_ev_dec, "-"), (keys.hdr_ev_inc, "+")] {
        if let Some(k) = opt_key
            && x + 20.0 <= max_x
        {
            emit_small_toggle(
                out,
                emitter,
                k,
                Rect::new(x, y, 18.0, h),
                lbl,
                false,
                hovered_key == Some(k),
                z_chrome + 1,
            );
            x += 20.0;
        }
    }
    x += 6.0;

    let gamma_lbl = format!("{}: {:.2}", strings.tex_hdr_gamma, state.gamma);
    let gamma_w = (emitter.measure_width(&gamma_lbl, 10.0, 500) + 4.0).max(56.0);
    if x + gamma_w <= max_x {
        emitter.push_plain(
            out,
            &gamma_lbl,
            Rect::new(x, row_rect.origin.y, gamma_w, row_rect.size.y),
            10.0,
            500,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_text,
        );
        x += gamma_w + 4.0;
    }
    for (opt_key, lbl) in [(keys.hdr_gamma_dec, "-"), (keys.hdr_gamma_inc, "+")] {
        if let Some(k) = opt_key
            && x + 20.0 <= max_x
        {
            emit_small_toggle(
                out,
                emitter,
                k,
                Rect::new(x, y, 18.0, h),
                lbl,
                false,
                hovered_key == Some(k),
                z_chrome + 1,
            );
            x += 20.0;
        }
    }
    if let Some(k) = keys.hdr_reset {
        let rw = (emitter.measure_width(strings.tex_reset, 9.5, 500) + 10.0).max(36.0);
        if x + 6.0 + rw <= max_x {
            emit_small_toggle(
                out,
                emitter,
                k,
                Rect::new(x + 6.0, y, rw, h),
                strings.tex_reset,
                false,
                hovered_key == Some(k),
                z_chrome + 1,
            );
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_compare_param_row(
    row_rect: Rect,
    state: &TextureInspectorState,
    keys: &TextureInspectorKeys,
    compare_b_label: &str,
    hovered_key: Option<u64>,
    strings: &DevToolsStrings,
    z_chrome: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> Rect {
    out.primitives.push(outlined(
        row_rect,
        0.0,
        Token::SURFACE_SUNKEN,
        Token::DIVIDER,
        1.0,
        0.0,
        z_chrome,
    ));
    let x = row_rect.origin.x + 8.0;
    let y = row_rect.origin.y + 3.0;
    let h = (row_rect.size.y - 6.0).max(16.0);
    let max_x = row_rect.max().x - 8.0;
    let wipe_pct = (state.compare_wipe.clamp(0.0, 1.0) * 100.0).round() as u32;
    let btn_label = format!("{}: {} ▾", strings.tex_compare_b_prefix, compare_b_label);
    let btn_w =
        (emitter.measure_width(&btn_label, 10.0, 600) + 14.0).clamp(76.0, (max_x - x).max(76.0));
    let mut btn_rect = Rect::ZERO;
    if let Some(k) = keys.compare_slot_b
        && x + btn_w <= max_x
    {
        let r = Rect::new(x, y, btn_w, h);
        btn_rect = r;
        emit_small_toggle(
            out,
            emitter,
            k,
            r,
            &btn_label,
            false,
            hovered_key == Some(k),
            z_chrome + 1,
        );
    }
    let pct_lbl = format!("{wipe_pct}%");
    let pct_w = (emitter.measure_width(&pct_lbl, 10.0, 500) + 6.0).max(32.0);
    if max_x - pct_w > x + btn_w + 6.0 {
        emitter.push_plain(
            out,
            &pct_lbl,
            Rect::new(max_x - pct_w, row_rect.origin.y, pct_w, row_rect.size.y),
            10.0,
            500,
            AlignX::Right,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_text,
        );
    }
    btn_rect
}

#[expect(clippy::too_many_arguments)]
fn push_inspector_texture_quad(
    out: &mut WidgetOutput,
    rect: Rect,
    uv_min: [f32; 2],
    uv_max: [f32; 2],
    bindless_slot: Option<u32>,
    is_linear: bool,
    channel: VramChannelFilter,
    use_nearest: bool,
    clip_idx: u32,
    z_order: u16,
) -> usize {
    let (channel_mask, enable_alpha) = channel.to_shader_params();
    let filter = if use_nearest {
        ExternalTextureFilter::Nearest
    } else {
        ExternalTextureFilter::Bilinear
    };
    let mut payload =
        GpuPayload::image_sampled(uv_min, uv_max, channel_mask, enable_alpha, filter, false);
    if is_linear {
        payload.flags |= IMAGE_FLAG_LINEAR_SOURCE;
    }
    let payload_idx = out.payloads.len() as u32;
    out.payloads.push(payload);

    let mut prim = instance(
        rect,
        [0.0; 4],
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Image,
        SubElement::Content,
        z_order,
    );
    prim.border_token_or_tex = bindless_slot.unwrap_or(0);
    prim.extra_payload_idx = payload_idx;
    prim.clip_idx = clip_idx;
    let idx = out.primitives.len();
    out.primitives.push(prim);
    idx
}

fn emit_checkerboard(
    out: &mut WidgetOutput,
    tex_rect: Rect,
    clip_rect: Rect,
    clip_idx: u32,
    z_order: u16,
) {
    let x0 = tex_rect.origin.x.max(clip_rect.origin.x);
    let y0 = tex_rect.origin.y.max(clip_rect.origin.y);
    let x1 = tex_rect.max().x.min(clip_rect.max().x);
    let y1 = tex_rect.max().y.min(clip_rect.max().y);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let tile = 12.0f32;
    let cols = (((x1 - x0) / tile).ceil() as usize).min(48);
    let rows = (((y1 - y0) / tile).ceil() as usize).min(48);
    let step_x = (x1 - x0) / cols.max(1) as f32;
    let step_y = (y1 - y0) / rows.max(1) as f32;

    for r in 0..rows {
        for c in 0..cols {
            let rgba = if (r + c) % 2 == 0 {
                CHECKER_A_RGBA
            } else {
                CHECKER_B_RGBA
            };
            let cell = Rect::new(
                x0 + c as f32 * step_x,
                y0 + r as f32 * step_y,
                step_x,
                step_y,
            );
            push_rgba_rect(&mut out.primitives, cell, rgba, 0.0, z_order);
            if let Some(last) = out.primitives.last_mut() {
                last.clip_idx = clip_idx;
            }
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_small_toggle(
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    key: u64,
    rect: Rect,
    label: &str,
    active: bool,
    hovered: bool,
    z_base: u16,
) {
    emit_small_toggle_ex(
        out, emitter, key, rect, label, active, hovered, false, z_base,
    );
}

#[expect(clippy::too_many_arguments)]
fn emit_small_toggle_ex(
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    key: u64,
    rect: Rect,
    label: &str,
    active: bool,
    hovered: bool,
    disabled: bool,
    z_base: u16,
) {
    let mut desc = ToggleButtonDesc::new(rect, label, active);
    desc.radius = 4.0;
    let ctrl_state = ControlState {
        phase: if hovered && !disabled {
            PointerPhase::Hovered
        } else {
            PointerPhase::Idle
        },
        focused: false,
        focus_visible: false,
        disabled,
        selected: active,
    };
    if active {
        let mut btn = ButtonDesc::new(rect, label).with_variant(ButtonVariant::Secondary);
        btn.radius = 4.0;
        emit_native_button_with_tokens(
            out,
            emitter,
            key,
            &btn,
            ctrl_state,
            soft_primary_button_tokens(),
            label,
            10.0,
            600,
            z_base,
            None,
        );
    } else {
        emit_native_toggle_button(
            out, emitter, key, &desc, active, ctrl_state, label, 10.0, 500, z_base, None,
        );
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_icon_toggle(
    out: &mut WidgetOutput,
    key: u64,
    rect: Rect,
    icon: FluentIcon,
    active: bool,
    hovered: bool,
    z_base: u16,
    z_text: u16,
) {
    let bg = if active {
        Token::PRIMARY_SOFT
    } else if hovered {
        Token::HOVER
    } else {
        Token::SURFACE
    };
    let border = if active {
        Token::PRIMARY
    } else {
        Token::DIVIDER
    };
    out.primitives
        .push(outlined(rect, 4.0, bg, border, 1.0, 0.0, z_base));
    push_fluent_icon(
        out,
        icon,
        rect,
        13.0,
        if active {
            Token::PRIMARY
        } else {
            Token::TEXT_PRIMARY
        },
        z_text,
    );
    out.sub_hits.push(
        HitRegion::new(key, DEBUG_LAYER, u32::from(z_base + 1), rect)
            .with_cursor(CursorKind::Pointer),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_i18n::Locale;

    fn test_keys() -> TextureInspectorKeys {
        TextureInspectorKeys {
            zoom_fit: 1001,
            zoom_one_to_one: 1002,
            channel_dropdown: 1003,
            channel_key: |ch| 1010 + ch.index() as u64,
            checkerboard: 1020,
            overlay_bounds: None,
            export_png: 1021,
            canvas: 1022,
            depth_remap: Some(1023),
            hdr_tonemap: Some(1024),
            compare_toggle: Some(1025),
            compare_handle: Some(1026),
            diagnostic_mode: Some(1027),
            diagnostic_surface: Some(1028),
            crosshair_toggle: Some(1029),
            more_menu: Some(1030),
            compare_slot_b: Some(1031),
            depth_min_dec: Some(1032),
            depth_min_inc: Some(1033),
            depth_max_dec: Some(1034),
            depth_max_inc: Some(1035),
            depth_reset: Some(1036),
            hdr_ev_dec: Some(1037),
            hdr_ev_inc: Some(1038),
            hdr_gamma_dec: Some(1039),
            hdr_gamma_inc: Some(1040),
            hdr_reset: Some(1041),
            hdr_tonemap_op_key: None,
        }
    }

    fn captured_rt(snapshot_index: usize, extent: (u32, u32)) -> TextureInspectorSource {
        TextureInspectorSource::CapturedRt {
            capture_id: 1,
            snapshot_index,
            bindless_slot: Some(snapshot_index as u32 + 1),
            extent,
            is_depth: false,
            is_hdr: false,
        }
    }

    #[test]
    fn compare_resolution_mismatch_badge_hidden_when_same_resolution_or_disabled() {
        let bounds = Rect::new(0.0, 0.0, 640.0, 420.0);
        let keys = test_keys();
        let strings = &DevToolsStrings::for_locale(Locale::EnUs);
        let src_a = captured_rt(0, (1440, 900));
        let src_b_same = captured_rt(1, (1440, 900));
        let src_b_diff = captured_rt(1, (720, 450));

        let mut state_same = TextureInspectorState::new();
        state_same.compare_enabled = true;
        let mut out_same = WidgetOutput::default();
        let mut emitter_same = SpanTextEmitter::headless(None);
        let mut tooltips_same = Vec::new();
        let res_same = emit_texture_inspector(
            bounds,
            TextureInspectorCaps::FRAME,
            &state_same,
            Some(&src_a),
            Some(&src_b_same),
            &keys,
            None,
            None,
            strings,
            10,
            12,
            14,
            &mut out_same,
            &mut emitter_same,
            &mut tooltips_same,
        );
        assert!(res_same.compare_res_mismatch_badge_rect.is_none());
        assert!(res_same.compare_res_mismatch_badge_text.is_none());

        let state_off = TextureInspectorState::new();
        let mut out_off = WidgetOutput::default();
        let mut emitter_off = SpanTextEmitter::headless(None);
        let mut tooltips_off = Vec::new();
        let res_off = emit_texture_inspector(
            bounds,
            TextureInspectorCaps::FRAME,
            &state_off,
            Some(&src_a),
            Some(&src_b_diff),
            &keys,
            None,
            None,
            strings,
            10,
            12,
            14,
            &mut out_off,
            &mut emitter_off,
            &mut tooltips_off,
        );
        assert!(res_off.compare_res_mismatch_badge_rect.is_none());
        assert!(res_off.compare_res_mismatch_badge_text.is_none());
    }

    #[test]
    fn compare_resolution_mismatch_badge_shown_when_resolutions_differ_bilingual() {
        let bounds = Rect::new(0.0, 0.0, 640.0, 420.0);
        let keys = test_keys();
        let src_a = captured_rt(0, (1440, 900));
        let src_b = captured_rt(1, (720, 450));

        let mut state = TextureInspectorState::new();
        state.compare_enabled = true;
        state.compare_wipe = 0.5;

        for (locale, expected_prefix) in [
            (
                Locale::EnUs,
                DevToolsStrings::for_locale(Locale::EnUs).tex_compare_res_mismatch_prefix,
            ),
            (
                Locale::ZhCn,
                DevToolsStrings::for_locale(Locale::ZhCn).tex_compare_res_mismatch_prefix,
            ),
        ] {
            let strings = &DevToolsStrings::for_locale(locale);
            let mut out = WidgetOutput::default();
            let mut emitter = SpanTextEmitter::headless(None);
            let mut tooltips = Vec::new();
            let res = emit_texture_inspector(
                bounds,
                TextureInspectorCaps::FRAME,
                &state,
                Some(&src_a),
                Some(&src_b),
                &keys,
                None,
                None,
                strings,
                10,
                12,
                14,
                &mut out,
                &mut emitter,
                &mut tooltips,
            );

            let badge_rect = res
                .compare_res_mismatch_badge_rect
                .expect("mismatched resolutions must emit corner badge rect");
            let badge_text = res
                .compare_res_mismatch_badge_text
                .as_deref()
                .expect("mismatched resolutions must emit corner badge text");

            assert!(badge_text.contains(expected_prefix));
            assert!(badge_text.contains("A: 1440×900"));
            assert!(badge_text.contains("B: 720×450"));

            assert!(badge_rect.origin.x >= res.canvas_rect.origin.x);
            assert!(badge_rect.origin.y >= res.canvas_rect.origin.y);
            assert!(badge_rect.max().x <= res.canvas_rect.max().x);
            assert!(badge_rect.max().y <= res.canvas_rect.max().y);

            assert!(!out.sub_hits.iter().any(|h| h.bounds == badge_rect));
        }
    }

    #[test]
    fn compare_resolution_mismatch_badge_falls_back_to_compact_on_narrow_canvas() {
        let bounds = Rect::new(0.0, 0.0, 175.0, 220.0);
        let keys = test_keys();
        let strings = &DevToolsStrings::for_locale(Locale::EnUs);
        let src_a = captured_rt(0, (1440, 900));
        let src_b = captured_rt(1, (720, 450));

        let mut state = TextureInspectorState::new();
        state.compare_enabled = true;

        let mut out = WidgetOutput::default();
        let mut emitter = SpanTextEmitter::headless(None);
        let mut tooltips = Vec::new();
        let res = emit_texture_inspector(
            bounds,
            TextureInspectorCaps::FRAME,
            &state,
            Some(&src_a),
            Some(&src_b),
            &keys,
            None,
            None,
            strings,
            10,
            12,
            14,
            &mut out,
            &mut emitter,
            &mut tooltips,
        );

        let badge_rect = res
            .compare_res_mismatch_badge_rect
            .expect("narrow canvas should still emit compact badge");
        let badge_text = res
            .compare_res_mismatch_badge_text
            .as_deref()
            .expect("narrow canvas should still emit compact badge text");
        assert_eq!(badge_text, "A: 1440×900 · B: 720×450");
        assert!(badge_rect.origin.x >= res.canvas_rect.origin.x);
        assert!(badge_rect.max().x <= res.canvas_rect.max().x);
    }
}
