
use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::avoidance::{AvoidanceItem, AvoidanceLayerId, AvoidanceRole};
use crate::overlay::ACRYLIC_OVERLAY_RADIUS;
use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined, surface};
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};
use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome};

pub const MEDIA_DEFAULT_FPS: f32 = 24.0;
pub const MEDIA_DEFAULT_STEP_SECONDS: f64 = 5.0;
pub const MEDIA_PROGRESS_TRACK_HEIGHT: f32 = 4.0;
pub const MEDIA_PROGRESS_TRACK_ACTIVE_HEIGHT: f32 = 6.0;
pub const MEDIA_PROGRESS_THUMB_DIAMETER: f32 = 14.0;
pub const MEDIA_PREVIEW_GAP: f32 = 10.0;
pub const MEDIA_TRANSPORT_FULL_HEIGHT: f32 = 88.0;
pub const MEDIA_TRANSPORT_COMPACT_HEIGHT: f32 = 44.0;
pub const MEDIA_DEFAULT_PLAYBACK_RATES: &[f32] = &[0.5, 1.0, 1.25, 1.5, 2.0];

const TRANSPORT_RADIUS: f32 = 8.0;
const BUTTON_RADIUS: f32 = 4.0;
const TRANSPORT_PADDING: f32 = 10.0;
const BUTTON_GAP: f32 = 6.0;
const BUTTON_SIZE: f32 = 32.0;
const PRIMARY_BUTTON_SIZE: f32 = 36.0;
const COMPACT_BUTTON_SIZE: f32 = 28.0;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TimeDisplayFormat {
    #[default]
    Hms,
    Seconds,
    Frames,
}

impl TimeDisplayFormat {
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Hms => Self::Seconds,
            Self::Seconds => Self::Frames,
            Self::Frames => Self::Hms,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TimeDisplayMode {
    #[default]
    Elapsed,
    Remaining,
}

impl TimeDisplayMode {
    #[must_use]
    pub const fn toggle(self) -> Self {
        match self {
            Self::Elapsed => Self::Remaining,
            Self::Remaining => Self::Elapsed,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum MediaTransportLayout {
    #[default]
    Full,
    Compact,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum MediaTransportMode {
    #[default]
    Video,
    Audio,
    AnimatedImage,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum MediaRepeatMode {
    #[default]
    Off,
    All,
    One,
}

impl MediaRepeatMode {
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Repeat Off",
            Self::All => "Repeat All",
            Self::One => "Repeat One",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MediaTransportPart {
    PlayPause,
    StepBackward,
    StepForward,
    ProgressBar,
    TimeLabel,
    VolumeToggle,
    VolumeSlider,
    PlaybackRate,
    AudioTrack,
    RepeatMode,
    Fullscreen,
}

impl MediaTransportPart {
    #[must_use]
    const fn salt(self) -> u64 {
        match self {
            Self::PlayPause => 0x4D01,
            Self::StepBackward => 0x4D02,
            Self::StepForward => 0x4D03,
            Self::ProgressBar => 0x4D04,
            Self::TimeLabel => 0x4D05,
            Self::VolumeToggle => 0x4D06,
            Self::VolumeSlider => 0x4D07,
            Self::PlaybackRate => 0x4D08,
            Self::AudioTrack => 0x4D09,
            Self::RepeatMode => 0x4D0A,
            Self::Fullscreen => 0x4D0B,
        }
    }
}

#[must_use]
pub const fn media_transport_part_node(node: u64, part: MediaTransportPart) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ part.salt()
}

#[must_use]
pub fn format_media_time(
    seconds: f64,
    duration_seconds: f64,
    format: TimeDisplayFormat,
    mode: TimeDisplayMode,
    fps: f32,
) -> String {
    let safe_duration = if duration_seconds.is_finite() && duration_seconds > 0.0 {
        duration_seconds
    } else {
        0.0
    };
    let clamped = if seconds.is_finite() {
        if safe_duration > 0.0 {
            seconds.clamp(0.0, safe_duration)
        } else {
            seconds.max(0.0)
        }
    } else {
        0.0
    };
    let (prefix, value) = match mode {
        TimeDisplayMode::Elapsed => ("", clamped),
        TimeDisplayMode::Remaining => ("-", (safe_duration - clamped).max(0.0)),
    };

    match format {
        TimeDisplayFormat::Hms => {
            let total_secs = value.round().max(0.0) as u64;
            let hours = total_secs / 3600;
            let minutes = (total_secs % 3600) / 60;
            let secs = total_secs % 60;
            if hours > 0 || safe_duration >= 3600.0 {
                format!("{prefix}{hours:02}:{minutes:02}:{secs:02}")
            } else {
                format!("{prefix}{minutes:02}:{secs:02}")
            }
        }
        TimeDisplayFormat::Seconds => {
            format!("{prefix}{value:.1}s")
        }
        TimeDisplayFormat::Frames => {
            let effective_fps = if fps.is_finite() && fps > 0.0 {
                f64::from(fps)
            } else {
                f64::from(MEDIA_DEFAULT_FPS)
            };
            let frames = (value * effective_fps).round().max(0.0) as u64;
            format!("{prefix}{frames}f")
        }
    }
}

#[must_use]
pub fn media_ratio_from_x(x: f32, track_rect: Rect) -> f32 {
    if !x.is_finite() || track_rect.size.x <= f32::EPSILON {
        return 0.0;
    }
    ((x - track_rect.origin.x) / track_rect.size.x).clamp(0.0, 1.0)
}

#[must_use]
pub fn compute_contain_preview_size(source_size: Vec2, max_box: Vec2) -> Vec2 {
    if !max_box.x.is_finite() || !max_box.y.is_finite() || max_box.x <= 0.0 || max_box.y <= 0.0 {
        return Vec2::ZERO;
    }
    if !source_size.x.is_finite()
        || !source_size.y.is_finite()
        || source_size.x <= 0.0
        || source_size.y <= 0.0
    {
        return max_box;
    }
    let scale = (max_box.x / source_size.x).min(max_box.y / source_size.y);
    Vec2::new(
        (source_size.x * scale).max(1.0),
        (source_size.y * scale).max(1.0),
    )
}

#[must_use]
pub fn compute_thumbnail_preview_rect(
    track_rect: Rect,
    ratio: f32,
    preview_size: Vec2,
    viewport_bounds: Rect,
    gap: f32,
) -> Rect {
    let clamped_ratio = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let width = preview_size.x.max(0.0);
    let height = preview_size.y.max(0.0);
    let anchor_x = track_rect.origin.x + track_rect.size.x * clamped_ratio;
    let min_x = viewport_bounds.origin.x;
    let max_x = (viewport_bounds.max().x - width).max(min_x);
    let origin_x = (anchor_x - width * 0.5).clamp(min_x, max_x);
    let preferred_y = track_rect.origin.y - gap.max(0.0) - height;
    let min_y = viewport_bounds.origin.y;
    let max_y = (viewport_bounds.max().y - height).max(min_y);
    let origin_y = preferred_y.clamp(min_y, max_y);
    Rect::new(origin_x, origin_y, width, height)
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediaProgressBarState {
    position_seconds: f64,
    duration_seconds: f64,
    fps: f32,
    time_format: TimeDisplayFormat,
    time_mode: TimeDisplayMode,
    scrub_ratio: Option<f32>,
    hover_ratio: Option<f32>,
}

impl Default for MediaProgressBarState {
    fn default() -> Self {
        Self::new(0.0)
    }
}

impl MediaProgressBarState {
    #[must_use]
    pub fn new(duration_seconds: f64) -> Self {
        let safe_duration = if duration_seconds.is_finite() && duration_seconds > 0.0 {
            duration_seconds
        } else {
            0.0
        };
        Self {
            position_seconds: 0.0,
            duration_seconds: safe_duration,
            fps: MEDIA_DEFAULT_FPS,
            time_format: TimeDisplayFormat::Hms,
            time_mode: TimeDisplayMode::Elapsed,
            scrub_ratio: None,
            hover_ratio: None,
        }
    }

    #[must_use]
    pub fn with_fps(mut self, fps: f32) -> Self {
        if fps.is_finite() && fps > 0.0 {
            self.fps = fps;
        }
        self
    }

    #[must_use]
    pub const fn with_time_format(mut self, format: TimeDisplayFormat) -> Self {
        self.time_format = format;
        self
    }

    #[must_use]
    pub const fn with_time_mode(mut self, mode: TimeDisplayMode) -> Self {
        self.time_mode = mode;
        self
    }

    #[must_use]
    pub const fn position_seconds(&self) -> f64 {
        self.position_seconds
    }

    #[must_use]
    pub const fn duration_seconds(&self) -> f64 {
        self.duration_seconds
    }

    #[must_use]
    pub const fn fps(&self) -> f32 {
        self.fps
    }

    #[must_use]
    pub const fn time_format(&self) -> TimeDisplayFormat {
        self.time_format
    }

    pub fn set_time_format(&mut self, format: TimeDisplayFormat) {
        self.time_format = format;
    }

    pub fn cycle_time_format(&mut self) -> TimeDisplayFormat {
        self.time_format = self.time_format.next();
        self.time_format
    }

    #[must_use]
    pub const fn time_mode(&self) -> TimeDisplayMode {
        self.time_mode
    }

    pub fn set_time_mode(&mut self, mode: TimeDisplayMode) {
        self.time_mode = mode;
    }

    pub fn toggle_time_mode(&mut self) -> TimeDisplayMode {
        self.time_mode = self.time_mode.toggle();
        self.time_mode
    }

    pub fn set_duration_seconds(&mut self, duration_seconds: f64) {
        self.duration_seconds = if duration_seconds.is_finite() && duration_seconds > 0.0 {
            duration_seconds
        } else {
            0.0
        };
        self.position_seconds = self.clamp_seconds(self.position_seconds);
    }

    pub fn set_position_seconds(&mut self, seconds: f64) {
        self.position_seconds = self.clamp_seconds(seconds);
    }

    pub fn step_seconds(&mut self, delta_seconds: f64) -> f64 {
        if delta_seconds.is_finite() {
            self.position_seconds = self.clamp_seconds(self.position_seconds + delta_seconds);
        }
        self.position_seconds
    }

    #[must_use]
    pub const fn is_scrubbing(&self) -> bool {
        self.scrub_ratio.is_some()
    }

    #[must_use]
    pub fn seek_ratio(&self) -> f32 {
        self.display_ratio()
    }

    #[must_use]
    pub fn display_ratio(&self) -> f32 {
        if let Some(scrub) = self.scrub_ratio {
            return scrub.clamp(0.0, 1.0);
        }
        if self.duration_seconds <= f64::EPSILON {
            return 0.0;
        }
        (self.position_seconds / self.duration_seconds).clamp(0.0, 1.0) as f32
    }

    #[must_use]
    pub fn display_seconds(&self) -> f64 {
        if let Some(scrub) = self.scrub_ratio {
            return self.duration_seconds * f64::from(scrub.clamp(0.0, 1.0));
        }
        self.position_seconds
    }

    #[must_use]
    pub const fn hover_ratio(&self) -> Option<f32> {
        self.hover_ratio
    }

    #[must_use]
    pub fn hover_time_seconds(&self) -> Option<f64> {
        self.hover_ratio
            .map(|r| self.duration_seconds * f64::from(r.clamp(0.0, 1.0)))
    }

    pub fn seek_to_x(&mut self, x: f32, track_rect: Rect) -> f64 {
        let ratio = media_ratio_from_x(x, track_rect);
        self.seek_to_ratio(ratio)
    }

    pub fn seek_to_ratio(&mut self, ratio: f32) -> f64 {
        let clamped = if ratio.is_finite() {
            ratio.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.position_seconds = self.duration_seconds * f64::from(clamped);
        self.scrub_ratio = None;
        self.position_seconds
    }

    pub fn begin_scrub(&mut self, x: f32, track_rect: Rect) -> f64 {
        let ratio = media_ratio_from_x(x, track_rect);
        self.scrub_ratio = Some(ratio);
        self.hover_ratio = Some(ratio);
        self.duration_seconds * f64::from(ratio)
    }

    pub fn update_scrub(&mut self, x: f32, track_rect: Rect) -> f64 {
        if self.scrub_ratio.is_none() {
            return self.position_seconds;
        }
        let ratio = media_ratio_from_x(x, track_rect);
        self.scrub_ratio = Some(ratio);
        self.hover_ratio = Some(ratio);
        self.duration_seconds * f64::from(ratio)
    }

    pub fn end_scrub(&mut self) -> f64 {
        if let Some(ratio) = self.scrub_ratio.take() {
            self.position_seconds = self.duration_seconds * f64::from(ratio.clamp(0.0, 1.0));
        }
        self.position_seconds
    }

    pub fn cancel_scrub(&mut self) {
        self.scrub_ratio = None;
    }

    pub fn update_hover(&mut self, x: f32, track_rect: Rect) -> f32 {
        let ratio = media_ratio_from_x(x, track_rect);
        self.hover_ratio = Some(ratio);
        ratio
    }

    pub fn clear_hover(&mut self) {
        self.hover_ratio = None;
    }

    #[must_use]
    pub fn thumbnail_preview_rect(
        &self,
        track_rect: Rect,
        preview_size: Vec2,
        viewport_bounds: Rect,
    ) -> Option<Rect> {
        let ratio = self.scrub_ratio.or(self.hover_ratio)?;
        Some(compute_thumbnail_preview_rect(
            track_rect,
            ratio,
            preview_size,
            viewport_bounds,
            MEDIA_PREVIEW_GAP,
        ))
    }

    #[must_use]
    pub fn formatted_time(&self) -> String {
        format_media_time(
            self.display_seconds(),
            self.duration_seconds,
            self.time_format,
            self.time_mode,
            self.fps,
        )
    }

    #[must_use]
    pub fn formatted_duration(&self) -> String {
        format_media_time(
            self.duration_seconds,
            self.duration_seconds,
            self.time_format,
            TimeDisplayMode::Elapsed,
            self.fps,
        )
    }

    fn clamp_seconds(&self, seconds: f64) -> f64 {
        if !seconds.is_finite() {
            return 0.0;
        }
        if self.duration_seconds > 0.0 {
            seconds.clamp(0.0, self.duration_seconds)
        } else {
            seconds.max(0.0)
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediaProgressBarDesc {
    pub rect: Rect,
    pub buffered_ratio: f32,
    pub preview_size: Vec2,
    pub preview_source_size: Option<Vec2>,
    pub viewport_bounds: Option<Rect>,
    pub show_waveform_slot: bool,
    pub waveform_peaks: Vec<f32>,
    pub show_thumb: bool,
    pub label: String,
    pub z: u16,
}

impl MediaProgressBarDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            buffered_ratio: 0.0,
            preview_size: Vec2::new(128.0, 72.0),
            preview_source_size: None,
            viewport_bounds: None,
            show_waveform_slot: false,
            waveform_peaks: Vec::new(),
            show_thumb: true,
            label: "Media Progress".to_owned(),
            z: 500,
        }
    }

    #[must_use]
    pub fn with_buffered_ratio(mut self, ratio: f32) -> Self {
        self.buffered_ratio = if ratio.is_finite() {
            ratio.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self
    }

    #[must_use]
    pub const fn with_preview_size(mut self, size: Vec2) -> Self {
        self.preview_size = size;
        self
    }

    #[must_use]
    pub const fn with_preview_source_size(mut self, source_size: Vec2) -> Self {
        self.preview_source_size = Some(source_size);
        self
    }

    #[must_use]
    pub fn with_preview_aspect_ratio(mut self, aspect_ratio: f32) -> Self {
        if aspect_ratio.is_finite() && aspect_ratio > 0.0 {
            self.preview_source_size = Some(Vec2::new(aspect_ratio, 1.0));
        }
        self
    }

    #[must_use]
    pub const fn with_waveform_slot(mut self, show: bool) -> Self {
        self.show_waveform_slot = show;
        self
    }

    #[must_use]
    pub fn with_waveform_peaks(mut self, peaks: Vec<f32>) -> Self {
        self.waveform_peaks = peaks;
        self
    }

    #[must_use]
    pub fn effective_preview_size(&self) -> Vec2 {
        if !self.preview_size.x.is_finite()
            || !self.preview_size.y.is_finite()
            || self.preview_size.x <= 0.0
            || self.preview_size.y <= 0.0
        {
            return Vec2::ZERO;
        }
        match self.preview_source_size {
            Some(source) => compute_contain_preview_size(source, self.preview_size),
            None => self.preview_size,
        }
    }

    #[must_use]
    pub const fn with_viewport_bounds(mut self, bounds: Rect) -> Self {
        self.viewport_bounds = Some(bounds);
        self
    }

    #[must_use]
    pub const fn with_show_thumb(mut self, show: bool) -> Self {
        self.show_thumb = show;
        self
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn track_rect(&self, active: bool) -> Rect {
        let height = if active {
            MEDIA_PROGRESS_TRACK_ACTIVE_HEIGHT
        } else {
            MEDIA_PROGRESS_TRACK_HEIGHT
        };
        let inset = MEDIA_PROGRESS_THUMB_DIAMETER * 0.5;
        let width = (self.rect.size.x - inset * 2.0).max(0.0);
        let origin_x = self.rect.origin.x + inset;
        let origin_y = self.rect.origin.y + (self.rect.size.y - height) * 0.5;
        Rect::new(origin_x, origin_y, width, height)
    }
}

#[must_use]
pub fn emit_media_progress_bar(
    node: u64,
    desc: &MediaProgressBarDesc,
    state: &MediaProgressBarState,
    control: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let active = !control.disabled
        && (state.is_scrubbing()
            || state.hover_ratio().is_some()
            || matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed));
    let track = desc.track_rect(active);
    let track_radius = track.size.y * 0.5;
    let ratio = state.display_ratio();
    let buffered = desc.buffered_ratio.clamp(0.0, 1.0);

    let mut primitives = Vec::with_capacity(10 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());

    if desc.show_waveform_slot && track.size.x > 0.0 {
        let wave_h = (desc.rect.size.y - 4.0).max(track.size.y + 6.0);
        let wave_rect = Rect::new(
            track.origin.x,
            desc.rect.origin.y + (desc.rect.size.y - wave_h) * 0.5,
            track.size.x,
            wave_h,
        );
        primitives.push(surface(
            wave_rect,
            BUTTON_RADIUS,
            Token::SURFACE_SUNKEN,
            desc.z,
        ));
        if !desc.waveform_peaks.is_empty() {
            let count = desc.waveform_peaks.len().min(64);
            let step = wave_rect.size.x / count as f32;
            let bar_w = (step * 0.55).clamp(1.5, 4.0);
            for (idx, peak) in desc.waveform_peaks.iter().take(count).enumerate() {
                let amp = if peak.is_finite() {
                    peak.clamp(0.1, 1.0)
                } else {
                    0.2
                };
                let bar_h = (wave_rect.size.y * 0.8 * amp).max(2.0);
                let cx = wave_rect.origin.x + step * (idx as f32 + 0.5);
                let bar_rect = Rect::new(
                    cx - bar_w * 0.5,
                    wave_rect.center().y - bar_h * 0.5,
                    bar_w,
                    bar_h,
                );
                let bar_ratio = (idx as f32 + 0.5) / count as f32;
                let bar_token = if control.disabled {
                    Token::SLIDER_TRACK_DISABLED
                } else if bar_ratio <= ratio {
                    Token::PRIMARY_SOFT
                } else {
                    Token::CONTROL_STROKE_SUBTLE
                };
                primitives.push(surface(bar_rect, bar_w * 0.5, bar_token, desc.z));
            }
        }
    }

    let track_token = if control.disabled {
        Token::SLIDER_TRACK_DISABLED
    } else {
        Token::CONTROL_TRACK
    };
    primitives.push(surface(track, track_radius, track_token, desc.z));

    if buffered > 0.0 && track.size.x > 0.0 {
        let buf_rect = Rect::new(
            track.origin.x,
            track.origin.y,
            track.size.x * buffered,
            track.size.y,
        );
        primitives.push(surface(
            buf_rect,
            track_radius,
            Token::CONTROL_HOVER,
            desc.z + 1,
        ));
    }

    if ratio > 0.0 && track.size.x > 0.0 {
        let fill_token = if control.disabled {
            Token::SLIDER_FILL_DISABLED
        } else if control.phase == PointerPhase::Pressed || state.is_scrubbing() {
            Token::PRIMARY_PRESSED
        } else if control.phase == PointerPhase::Hovered {
            Token::PRIMARY_HOVER
        } else {
            Token::PRIMARY
        };
        let fill_rect = Rect::new(
            track.origin.x,
            track.origin.y,
            track.size.x * ratio,
            track.size.y,
        );
        primitives.push(surface(fill_rect, track_radius, fill_token, desc.z + 2));
    }

    let mut surfaces = smallvec::SmallVec::new();
    if let Some(preview_ratio) = state.scrub_ratio.or(state.hover_ratio) {
        let preview_opacity = if control.disabled { 0.0 } else { 1.0 };
        let marker_x = track.origin.x + track.size.x * preview_ratio.clamp(0.0, 1.0);
        let marker_rect = Rect::new(
            marker_x - 1.0,
            track.origin.y - 2.0,
            2.0,
            track.size.y + 4.0,
        );
        let mut marker = surface(marker_rect, 1.0, Token::TEXT_PRIMARY, desc.z + 3);
        marker.z_and_opacity =
            GpuPrimitiveInstance::pack_z_opacity(marker.depth_u16(), preview_opacity);
        primitives.push(marker);

        let eff_preview_size = desc.effective_preview_size();
        if eff_preview_size.x > 0.0 && eff_preview_size.y > 0.0 {
            let bounds = desc.viewport_bounds.unwrap_or_else(|| {
                Rect::new(
                    desc.rect.origin.x,
                    desc.rect.origin.y - eff_preview_size.y - MEDIA_PREVIEW_GAP - 4.0,
                    desc.rect.size.x,
                    desc.rect.size.y + eff_preview_size.y + MEDIA_PREVIEW_GAP + 4.0,
                )
            });
            if let Some(preview_rect) =
                state.thumbnail_preview_rect(track, eff_preview_size, bounds)
            {
                surfaces.push(
                    SurfaceChrome::panel(preview_rect, desc.z + 5)
                        .with_node(node)
                        .with_radius(ACRYLIC_OVERLAY_RADIUS)
                        .with_elevation(OverlayElevationTier::Tooltip)
                        .with_opacity(preview_opacity),
                );
            }
        }
    }

    if desc.show_thumb {
        let thumb_diameter = if active {
            MEDIA_PROGRESS_THUMB_DIAMETER
        } else {
            MEDIA_PROGRESS_THUMB_DIAMETER - 2.0
        };
        let thumb_cx = track.origin.x + track.size.x * ratio;
        let thumb_cy = track.origin.y + track.size.y * 0.5;
        let outer = Rect::new(
            thumb_cx - thumb_diameter * 0.5,
            thumb_cy - thumb_diameter * 0.5,
            thumb_diameter,
            thumb_diameter,
        );
        let outer_fill = if control.disabled {
            Token::SLIDER_THUMB_DISABLED
        } else {
            Token::SLIDER_THUMB_DISK
        };
        primitives.push(outlined(
            outer,
            thumb_diameter * 0.5,
            outer_fill,
            Token::CONTROL_STROKE,
            1.0,
            2.0,
            desc.z + 4,
        ));
        let inner_diameter = if control.phase == PointerPhase::Pressed || state.is_scrubbing() {
            thumb_diameter * 0.45
        } else if active {
            thumb_diameter * 0.62
        } else {
            thumb_diameter * 0.55
        };
        let inner = Rect::new(
            thumb_cx - inner_diameter * 0.5,
            thumb_cy - inner_diameter * 0.5,
            inner_diameter,
            inner_diameter,
        );
        let inner_fill = if control.disabled {
            Token::SLIDER_FILL_DISABLED
        } else {
            Token::PRIMARY
        };
        primitives.push(surface(inner, inner_diameter * 0.5, inner_fill, desc.z + 5));
    }

    let focus_visual = (control.focus_visible && !control.disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, BUTTON_RADIUS));
    if !label_glyphs.is_empty() {
        let text_token = if control.disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        };
        emit_glyphs(
            label_glyphs,
            text_token,
            desc.z + 6,
            &mut primitives,
            &mut payloads,
        );
    }

    let cursor = if control.disabled {
        CursorKind::Default
    } else if state.is_scrubbing() {
        CursorKind::Grabbing
    } else {
        CursorKind::Pointer
    };
    let a11y_label = if desc.label.is_empty() {
        "Playback position".to_owned()
    } else {
        desc.label.clone()
    };
    let mut a11y = A11yNode::new(Role::Slider, a11y_label, desc.rect)
        .clickable()
        .disabled(control.disabled)
        .with_value(state.formatted_time())
        .with_description(format!(
            "{} / {}",
            state.formatted_time(),
            state.formatted_duration()
        ))
        .with_numeric_value(state.position_seconds)
        .with_numeric_range(0.0, state.duration_seconds.max(0.0), Some(1.0));
    a11y.actions.insert(A11yAction::Increment);
    a11y.actions.insert(A11yAction::Decrement);
    a11y.actions.insert(A11yAction::SetValue);

    WidgetOutput {
        focus_contract: None,
        primitives,
        payloads,
        clips: Vec::new(),
        transforms: Vec::new(),
        pass_layer: Default::default(),
        hit: (!control.disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
                .with_shape(Shape::Rect)
                .with_cursor(cursor)
        }),
        sub_hits: smallvec::SmallVec::new(),
        scroll_areas: smallvec::SmallVec::new(),
        a11y: Some(a11y),
        sub_a11y: smallvec::SmallVec::new(),
        focusable: !control.disabled,
        text_input_mode: unbound_input::TextInputMode::None,
        focus_emits: (!control.disabled)
            .then(|| {
                crate::FocusEmit::Node(
                    unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                        .with_shortcut_context(
                            unbound_input::commands::builtin_contexts::MEDIA_TRANSPORT,
                        ),
                )
            })
            .into_iter()
            .collect(),
        overlays: smallvec::SmallVec::new(),
        icons: Vec::new(),
        surfaces,
        inspector_params: Vec::new(),
        outset_outlines: Vec::new(),
        concentric_prim_fallbacks: smallvec::SmallVec::new(),
        concentric_outer: None,
        focus_visual,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediaTransportControlsState {
    pub progress: MediaProgressBarState,
    pub playing: bool,
    volume: f32,
    volume_before_mute: f32,
    muted: bool,
    playback_rate: f32,
    playback_rates: Vec<f32>,
    audio_track_index: usize,
    audio_tracks: Vec<String>,
    pub repeat_mode: MediaRepeatMode,
    pub fullscreen: bool,
    pub step_seconds: f64,
    hovered: bool,
    volume_scrubbing: bool,
}

impl Default for MediaTransportControlsState {
    fn default() -> Self {
        Self::new(0.0)
    }
}

impl MediaTransportControlsState {
    #[must_use]
    pub fn new(duration_seconds: f64) -> Self {
        Self {
            progress: MediaProgressBarState::new(duration_seconds),
            playing: false,
            volume: 0.8,
            volume_before_mute: 0.8,
            muted: false,
            playback_rate: 1.0,
            playback_rates: MEDIA_DEFAULT_PLAYBACK_RATES.to_vec(),
            audio_track_index: 0,
            audio_tracks: vec!["Default".to_owned()],
            repeat_mode: MediaRepeatMode::Off,
            fullscreen: false,
            step_seconds: MEDIA_DEFAULT_STEP_SECONDS,
            hovered: false,
            volume_scrubbing: false,
        }
    }

    pub fn toggle_play_pause(&mut self) -> bool {
        self.playing = !self.playing;
        self.playing
    }

    pub fn step_backward(&mut self) -> f64 {
        let delta = -self.step_seconds.abs();
        self.progress.step_seconds(delta)
    }

    pub fn step_forward(&mut self) -> f64 {
        let delta = self.step_seconds.abs();
        self.progress.step_seconds(delta)
    }

    #[must_use]
    pub const fn effective_volume(&self) -> f32 {
        if self.muted { 0.0 } else { self.volume }
    }

    #[must_use]
    pub const fn volume(&self) -> f32 {
        self.volume
    }

    #[must_use]
    pub const fn is_muted(&self) -> bool {
        self.muted
    }

    pub fn set_volume(&mut self, volume: f32) {
        if !volume.is_finite() {
            return;
        }
        let clamped = volume.clamp(0.0, 1.0);
        self.volume = clamped;
        if clamped > 0.0 {
            self.volume_before_mute = clamped;
            self.muted = false;
        } else {
            self.muted = true;
        }
    }

    pub fn toggle_mute(&mut self) -> bool {
        if self.muted {
            self.muted = false;
            if self.volume <= 0.0 {
                self.volume = self.volume_before_mute.clamp(0.1, 1.0);
            }
        } else {
            if self.volume > 0.0 {
                self.volume_before_mute = self.volume;
            }
            self.muted = true;
        }
        self.muted
    }

    #[must_use]
    pub const fn playback_rate(&self) -> f32 {
        self.playback_rate
    }

    pub fn set_playback_rate(&mut self, rate: f32) {
        if rate.is_finite() && rate > 0.0 {
            self.playback_rate = rate;
        }
    }

    pub fn set_playback_rates(&mut self, rates: Vec<f32>) {
        let mut clean: Vec<f32> = rates
            .into_iter()
            .filter(|v| v.is_finite() && *v > 0.0)
            .collect();
        clean.sort_by(|a, b| a.total_cmp(b));
        clean.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        if !clean.is_empty() {
            self.playback_rates = clean;
        }
    }

    pub fn cycle_playback_rate(&mut self) -> f32 {
        if self.playback_rates.is_empty() {
            return self.playback_rate;
        }
        let next_idx = self
            .playback_rates
            .iter()
            .position(|r| (*r - self.playback_rate).abs() < 1e-3)
            .map_or(0, |idx| (idx + 1) % self.playback_rates.len());
        self.playback_rate = self.playback_rates[next_idx];
        self.playback_rate
    }

    #[must_use]
    pub fn formatted_playback_rate(&self) -> String {
        if (self.playback_rate - self.playback_rate.round()).abs() < 1e-3 {
            format!("{}x", self.playback_rate.round() as u32)
        } else {
            format!("{:.2}x", self.playback_rate)
        }
    }

    pub fn set_audio_tracks(&mut self, tracks: Vec<String>) {
        self.audio_tracks = tracks;
        if self.audio_track_index >= self.audio_tracks.len() {
            self.audio_track_index = 0;
        }
    }

    #[must_use]
    pub const fn audio_track_index(&self) -> usize {
        self.audio_track_index
    }

    #[must_use]
    pub fn active_audio_track(&self) -> Option<&str> {
        self.audio_tracks
            .get(self.audio_track_index)
            .map(String::as_str)
    }

    pub fn cycle_audio_track(&mut self) -> usize {
        if self.audio_tracks.is_empty() {
            self.audio_track_index = 0;
            return 0;
        }
        self.audio_track_index = (self.audio_track_index + 1) % self.audio_tracks.len();
        self.audio_track_index
    }

    pub fn cycle_repeat_mode(&mut self) -> MediaRepeatMode {
        self.repeat_mode = self.repeat_mode.next();
        self.repeat_mode
    }

    pub fn toggle_fullscreen(&mut self) -> bool {
        self.fullscreen = !self.fullscreen;
        self.fullscreen
    }

    #[must_use]
    pub const fn is_hovered(&self) -> bool {
        self.hovered
    }

    pub fn set_hovered(&mut self, hovered: bool) {
        self.hovered = hovered;
    }

    #[must_use]
    pub const fn is_volume_scrubbing(&self) -> bool {
        self.volume_scrubbing
    }

    pub fn set_volume_scrubbing(&mut self, scrubbing: bool) {
        self.volume_scrubbing = scrubbing;
    }

    #[must_use]
    pub const fn hover_ratio(&self) -> Option<f32> {
        self.progress.hover_ratio()
    }

    #[must_use]
    pub fn seek_ratio(&self) -> f32 {
        self.progress.seek_ratio()
    }

    #[must_use]
    pub fn hover_time_seconds(&self) -> Option<f64> {
        self.progress.hover_time_seconds()
    }

    #[must_use]
    pub fn should_keep_alive(&self, desc: &MediaTransportControlsDesc) -> bool {
        if !desc.auto_hide_enabled {
            return true;
        }
        desc.hover_keep_alive
            && (self.hovered
                || self.progress.is_scrubbing()
                || self.progress.hover_ratio().is_some()
                || self.volume_scrubbing)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediaTransportControlsLayout {
    pub container: Rect,
    pub progress_bar: Rect,
    pub waveform_slot: Option<Rect>,
    pub time_label: Rect,
    pub play_pause: Rect,
    pub step_backward: Option<Rect>,
    pub step_forward: Option<Rect>,
    pub volume_toggle: Option<Rect>,
    pub volume_slider: Option<Rect>,
    pub playback_rate: Option<Rect>,
    pub audio_track: Option<Rect>,
    pub repeat_mode: Option<Rect>,
    pub fullscreen: Option<Rect>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediaTransportControlsDesc {
    pub rect: Rect,
    pub mode: MediaTransportMode,
    pub layout: MediaTransportLayout,
    pub buffered_ratio: f32,
    pub preview_size: Vec2,
    pub preview_source_size: Option<Vec2>,
    pub show_waveform: bool,
    pub waveform_peaks: Vec<f32>,
    pub show_step_buttons: bool,
    pub show_volume: bool,
    pub show_playback_rate: bool,
    pub show_audio_track: bool,
    pub show_repeat_mode: bool,
    pub show_fullscreen: bool,
    pub auto_hide_enabled: bool,
    pub hover_keep_alive: bool,
    pub avoidance_layer: AvoidanceLayerId,
    pub avoidance_priority: i32,
    pub avoidance_role: AvoidanceRole,
    pub keeps_footprint_when_hidden: bool,
    pub avoidance_bounds: Option<Rect>,
    pub label: String,
    pub z: u16,
}

impl MediaTransportControlsDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            mode: MediaTransportMode::Video,
            layout: MediaTransportLayout::Full,
            buffered_ratio: 0.0,
            preview_size: Vec2::new(128.0, 72.0),
            preview_source_size: None,
            show_waveform: true,
            waveform_peaks: Vec::new(),
            show_step_buttons: true,
            show_volume: true,
            show_playback_rate: true,
            show_audio_track: true,
            show_repeat_mode: true,
            show_fullscreen: true,
            auto_hide_enabled: true,
            hover_keep_alive: true,
            avoidance_layer: AvoidanceLayerId::CHROME,
            avoidance_priority: 100,
            avoidance_role: AvoidanceRole::Fixed,
            keeps_footprint_when_hidden: true,
            avoidance_bounds: None,
            label: "Media Transport Controls".to_owned(),
            z: 520,
        }
    }

    #[must_use]
    pub const fn with_mode(mut self, mode: MediaTransportMode) -> Self {
        self.mode = mode;
        self
    }

    #[must_use]
    pub const fn with_layout(mut self, layout: MediaTransportLayout) -> Self {
        self.layout = layout;
        self
    }

    #[must_use]
    pub fn with_buffered_ratio(mut self, ratio: f32) -> Self {
        self.buffered_ratio = if ratio.is_finite() {
            ratio.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self
    }

    #[must_use]
    pub const fn with_preview_size(mut self, size: Vec2) -> Self {
        self.preview_size = size;
        self
    }

    #[must_use]
    pub const fn with_step_buttons(mut self, show: bool) -> Self {
        self.show_step_buttons = show;
        self
    }

    #[must_use]
    pub const fn with_volume(mut self, show: bool) -> Self {
        self.show_volume = show;
        self
    }

    #[must_use]
    pub const fn with_playback_rate(mut self, show: bool) -> Self {
        self.show_playback_rate = show;
        self
    }

    #[must_use]
    pub const fn with_audio_track(mut self, show: bool) -> Self {
        self.show_audio_track = show;
        self
    }

    #[must_use]
    pub const fn with_repeat_mode(mut self, show: bool) -> Self {
        self.show_repeat_mode = show;
        self
    }

    #[must_use]
    pub const fn with_fullscreen(mut self, show: bool) -> Self {
        self.show_fullscreen = show;
        self
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub const fn with_preview_source_size(mut self, source_size: Vec2) -> Self {
        self.preview_source_size = Some(source_size);
        self
    }

    #[must_use]
    pub fn with_preview_aspect_ratio(mut self, aspect_ratio: f32) -> Self {
        if aspect_ratio.is_finite() && aspect_ratio > 0.0 {
            self.preview_source_size = Some(Vec2::new(aspect_ratio, 1.0));
        }
        self
    }

    #[must_use]
    pub const fn with_waveform(mut self, show: bool) -> Self {
        self.show_waveform = show;
        self
    }

    #[must_use]
    pub fn with_waveform_peaks(mut self, peaks: Vec<f32>) -> Self {
        self.waveform_peaks = peaks;
        self
    }

    #[must_use]
    pub const fn with_auto_hide_enabled(mut self, enabled: bool) -> Self {
        self.auto_hide_enabled = enabled;
        self
    }

    #[must_use]
    pub const fn with_hover_keep_alive(mut self, keep_alive: bool) -> Self {
        self.hover_keep_alive = keep_alive;
        self
    }

    #[must_use]
    pub const fn with_avoidance_layer(mut self, layer: AvoidanceLayerId) -> Self {
        self.avoidance_layer = layer;
        self
    }

    #[must_use]
    pub const fn with_avoidance_priority(mut self, priority: i32) -> Self {
        self.avoidance_priority = priority;
        self
    }

    #[must_use]
    pub const fn with_avoidance_role(mut self, role: AvoidanceRole) -> Self {
        self.avoidance_role = role;
        self
    }

    #[must_use]
    pub const fn with_keeps_footprint_when_hidden(mut self, keep: bool) -> Self {
        self.keeps_footprint_when_hidden = keep;
        self
    }

    #[must_use]
    pub const fn with_avoidance_bounds(mut self, bounds: Rect) -> Self {
        self.avoidance_bounds = Some(bounds);
        self
    }

    #[must_use]
    pub const fn effective_step_buttons(&self) -> bool {
        self.show_step_buttons && !matches!(self.mode, MediaTransportMode::Audio)
    }

    #[must_use]
    pub const fn effective_volume(&self) -> bool {
        self.show_volume && !matches!(self.mode, MediaTransportMode::AnimatedImage)
    }

    #[must_use]
    pub const fn effective_playback_rate(&self) -> bool {
        self.show_playback_rate
    }

    #[must_use]
    pub const fn effective_audio_track(&self) -> bool {
        self.show_audio_track && matches!(self.mode, MediaTransportMode::Video)
    }

    #[must_use]
    pub const fn effective_repeat_mode(&self) -> bool {
        self.show_repeat_mode
    }

    #[must_use]
    pub const fn effective_fullscreen(&self) -> bool {
        self.show_fullscreen
    }

    #[must_use]
    pub const fn effective_preview_popup(&self) -> bool {
        matches!(self.mode, MediaTransportMode::Video)
    }

    #[must_use]
    pub const fn effective_waveform(&self) -> bool {
        self.show_waveform && matches!(self.mode, MediaTransportMode::Audio)
    }

    #[must_use]
    pub const fn avoidance_item(&self, id: u64, rect: Rect, hidden: bool) -> AvoidanceItem {
        let base = match self.avoidance_role {
            AvoidanceRole::Fixed => {
                AvoidanceItem::fixed(id, self.avoidance_layer, self.avoidance_priority, rect)
            }
            AvoidanceRole::Dragging => AvoidanceItem::dragging(id, self.avoidance_layer, rect),
            AvoidanceRole::Movable => {
                AvoidanceItem::movable(id, self.avoidance_layer, self.avoidance_priority, rect)
            }
        };
        base.with_hidden(hidden)
            .with_keeps_footprint_when_hidden(self.keeps_footprint_when_hidden)
    }

    #[must_use]
    pub fn compute_layout(&self) -> MediaTransportControlsLayout {
        match self.layout {
            MediaTransportLayout::Full => self.compute_full_layout(),
            MediaTransportLayout::Compact => self.compute_compact_layout(),
        }
    }

    fn compute_full_layout(&self) -> MediaTransportControlsLayout {
        let inner_x = self.rect.origin.x + TRANSPORT_PADDING;
        let inner_w = (self.rect.size.x - TRANSPORT_PADDING * 2.0).max(0.0);
        let top_y = self.rect.origin.y + 8.0;
        let progress_h = 24.0;
        let time_w = 104.0_f32.min(inner_w * 0.35);
        let progress_w = (inner_w - time_w - BUTTON_GAP).max(0.0);
        let progress_bar = Rect::new(inner_x, top_y, progress_w, progress_h);
        let time_label = Rect::new(progress_bar.max().x + BUTTON_GAP, top_y, time_w, progress_h);

        let bottom_row_y = (self.rect.max().y - TRANSPORT_PADDING - PRIMARY_BUTTON_SIZE)
            .max(progress_bar.max().y + 4.0);
        let btn_y = bottom_row_y + (PRIMARY_BUTTON_SIZE - BUTTON_SIZE) * 0.5;

        let center_x = self.rect.origin.x + self.rect.size.x * 0.5;
        let play_pause = Rect::new(
            center_x - PRIMARY_BUTTON_SIZE * 0.5,
            bottom_row_y,
            PRIMARY_BUTTON_SIZE,
            PRIMARY_BUTTON_SIZE,
        );
        let step_backward = self.effective_step_buttons().then(|| {
            Rect::new(
                play_pause.origin.x - BUTTON_GAP - BUTTON_SIZE,
                btn_y,
                BUTTON_SIZE,
                BUTTON_SIZE,
            )
        });
        let step_forward = self.effective_step_buttons().then(|| {
            Rect::new(
                play_pause.max().x + BUTTON_GAP,
                btn_y,
                BUTTON_SIZE,
                BUTTON_SIZE,
            )
        });

        let (volume_toggle, volume_slider) = if self.effective_volume() {
            let toggle = Rect::new(inner_x, btn_y, BUTTON_SIZE, BUTTON_SIZE);
            let left_limit = step_backward.map_or(play_pause.origin.x, |r| r.origin.x) - BUTTON_GAP;
            let slider_x = toggle.max().x + BUTTON_GAP;
            let slider_w = (left_limit - slider_x).clamp(0.0, 96.0);
            let slider =
                (slider_w >= 28.0).then(|| Rect::new(slider_x, btn_y, slider_w, BUTTON_SIZE));
            (Some(toggle), slider)
        } else {
            (None, None)
        };

        let mut cursor_right = self.rect.max().x - TRANSPORT_PADDING;
        let right_limit = step_forward.map_or(play_pause.max().x, |r| r.max().x) + BUTTON_GAP;

        let mut alloc_right = |enabled: bool, width: f32| -> Option<Rect> {
            if !enabled || cursor_right - width < right_limit {
                return None;
            }
            let rect = Rect::new(cursor_right - width, btn_y, width, BUTTON_SIZE);
            cursor_right = rect.origin.x - BUTTON_GAP;
            Some(rect)
        };

        let fullscreen = alloc_right(self.effective_fullscreen(), BUTTON_SIZE);
        let repeat_mode = alloc_right(self.effective_repeat_mode(), BUTTON_SIZE);
        let audio_track = alloc_right(self.effective_audio_track(), BUTTON_SIZE);
        let playback_rate = alloc_right(self.effective_playback_rate(), 44.0);
        let waveform_slot = self.effective_waveform().then_some(progress_bar);

        MediaTransportControlsLayout {
            container: self.rect,
            progress_bar,
            waveform_slot,
            time_label,
            play_pause,
            step_backward,
            step_forward,
            volume_toggle,
            volume_slider,
            playback_rate,
            audio_track,
            repeat_mode,
            fullscreen,
        }
    }

    fn compute_compact_layout(&self) -> MediaTransportControlsLayout {
        let inner_x = self.rect.origin.x + 8.0;
        let row_y = self.rect.origin.y + (self.rect.size.y - COMPACT_BUTTON_SIZE) * 0.5;
        let play_pause = Rect::new(inner_x, row_y, COMPACT_BUTTON_SIZE, COMPACT_BUTTON_SIZE);

        let mut cursor_right = self.rect.max().x - 8.0;
        let fullscreen = self.effective_fullscreen().then(|| {
            let rect = Rect::new(
                cursor_right - COMPACT_BUTTON_SIZE,
                row_y,
                COMPACT_BUTTON_SIZE,
                COMPACT_BUTTON_SIZE,
            );
            cursor_right = rect.origin.x - BUTTON_GAP;
            rect
        });
        let volume_toggle = self.effective_volume().then(|| {
            let rect = Rect::new(
                cursor_right - COMPACT_BUTTON_SIZE,
                row_y,
                COMPACT_BUTTON_SIZE,
                COMPACT_BUTTON_SIZE,
            );
            cursor_right = rect.origin.x - BUTTON_GAP;
            rect
        });

        let time_w = 68.0_f32
            .min((cursor_right - play_pause.max().x) * 0.35)
            .max(0.0);
        let time_label = Rect::new(
            (cursor_right - time_w).max(play_pause.max().x + BUTTON_GAP),
            row_y,
            time_w,
            COMPACT_BUTTON_SIZE,
        );
        let progress_x = play_pause.max().x + BUTTON_GAP;
        let progress_w = (time_label.origin.x - BUTTON_GAP - progress_x).max(0.0);
        let progress_bar = Rect::new(progress_x, row_y, progress_w, COMPACT_BUTTON_SIZE);

        let waveform_slot = self.effective_waveform().then_some(progress_bar);

        MediaTransportControlsLayout {
            container: self.rect,
            progress_bar,
            waveform_slot,
            time_label,
            play_pause,
            step_backward: None,
            step_forward: None,
            volume_toggle,
            volume_slider: None,
            playback_rate: None,
            audio_track: None,
            repeat_mode: None,
            fullscreen,
        }
    }
}

#[must_use]
pub fn emit_media_transport_controls(
    node: u64,
    desc: &MediaTransportControlsDesc,
    state: &MediaTransportControlsState,
    control: ControlState,
    text_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let layout = desc.compute_layout();
    let primitives = Vec::with_capacity(32 + text_glyphs.len());
    let payloads = Vec::with_capacity(16 + text_glyphs.len());

    let mut surfaces = smallvec::SmallVec::new();
    surfaces.push(
        SurfaceChrome::panel(desc.rect, desc.z)
            .with_node(node)
            .with_radius(TRANSPORT_RADIUS)
            .with_shadow(0.0),
    );

    let mut output = WidgetOutput {
        focus_contract: None,
        primitives,
        payloads,
        clips: Vec::new(),
        transforms: Vec::new(),
        pass_layer: Default::default(),
        hit: (!control.disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
                .with_shape(Shape::Rect)
                .with_cursor(CursorKind::Default)
        }),
        sub_hits: smallvec::SmallVec::new(),
        scroll_areas: smallvec::SmallVec::new(),
        a11y: Some(
            A11yNode::new(
                Role::Toolbar,
                if desc.label.is_empty() {
                    "Media controls".to_owned()
                } else {
                    desc.label.clone()
                },
                desc.rect,
            )
            .with_description(format!(
                "{}, {}, {}",
                if state.playing { "Playing" } else { "Paused" },
                state.progress.formatted_time(),
                state.formatted_playback_rate()
            ))
            .disabled(control.disabled),
        ),
        sub_a11y: smallvec::SmallVec::new(),
        focusable: !control.disabled,
        text_input_mode: unbound_input::TextInputMode::None,
        focus_emits: (!control.disabled)
            .then(|| {
                crate::FocusEmit::Node(
                    unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                        .with_shortcut_context(
                            unbound_input::commands::builtin_contexts::MEDIA_TRANSPORT,
                        ),
                )
            })
            .into_iter()
            .collect(),
        overlays: smallvec::SmallVec::new(),
        icons: Vec::new(),
        surfaces,
        inspector_params: Vec::new(),
        outset_outlines: Vec::new(),
        concentric_prim_fallbacks: smallvec::SmallVec::new(),
        concentric_outer: None,
        focus_visual: None,
    };

    let progress_node = media_transport_part_node(node, MediaTransportPart::ProgressBar);
    let mut progress_desc = MediaProgressBarDesc::new(layout.progress_bar)
        .with_buffered_ratio(desc.buffered_ratio)
        .with_preview_size(if desc.effective_preview_popup() {
            desc.preview_size
        } else {
            Vec2::ZERO
        })
        .with_waveform_slot(desc.effective_waveform())
        .with_waveform_peaks(desc.waveform_peaks.clone())
        .with_z(desc.z + 2);
    if desc.effective_preview_popup() {
        if let Some(src_size) = desc.preview_source_size {
            progress_desc = progress_desc.with_preview_source_size(src_size);
        }
    }
    if let Some(bounds) = desc.avoidance_bounds {
        progress_desc = progress_desc.with_viewport_bounds(bounds);
    }
    let progress_out =
        emit_media_progress_bar(progress_node, &progress_desc, &state.progress, control, &[]);
    let payload_offset = output.payloads.len() as u32;
    for mut prim in progress_out.primitives {
        if prim.extra_payload_idx > 0 || !progress_out.payloads.is_empty() {
            prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_offset);
        }
        output.primitives.push(prim);
    }
    output.payloads.extend(progress_out.payloads);
    output.surfaces.extend(progress_out.surfaces);
    if let (Some(hit), Some(a11y)) = (progress_out.hit, progress_out.a11y) {
        output.with_sub_control(progress_node, hit, a11y, !control.disabled);
    }

    let play_fill = if control.disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.playing {
        Token::PRIMARY
    } else {
        Token::CONTROL_FILL
    };
    let play_icon = if control.disabled {
        Token::TEXT_DISABLED
    } else if state.playing {
        Token::ON_PRIMARY
    } else {
        Token::TEXT_PRIMARY
    };
    output.primitives.push(outlined(
        layout.play_pause,
        layout.play_pause.size.y * 0.5,
        play_fill,
        Token::CONTROL_STROKE,
        1.0,
        0.0,
        desc.z + 2,
    ));
    emit_play_pause_glyph(
        layout.play_pause,
        state.playing,
        play_icon,
        desc.z + 3,
        &mut output.primitives,
        &mut output.payloads,
    );
    register_button_part(
        &mut output,
        node,
        MediaTransportPart::PlayPause,
        layout.play_pause,
        if state.playing { "Pause" } else { "Play" },
        desc.z + 3,
        control.disabled,
    );

    if let Some(rect) = layout.step_backward {
        emit_slot_button(
            &mut output,
            node,
            MediaTransportPart::StepBackward,
            rect,
            "Step Backward",
            false,
            desc.z + 2,
            control.disabled,
        );
        emit_step_chevron(
            rect,
            false,
            icon_token(control.disabled, false),
            desc.z + 3,
            &mut output.primitives,
            &mut output.payloads,
        );
    }
    if let Some(rect) = layout.step_forward {
        emit_slot_button(
            &mut output,
            node,
            MediaTransportPart::StepForward,
            rect,
            "Step Forward",
            false,
            desc.z + 2,
            control.disabled,
        );
        emit_step_chevron(
            rect,
            true,
            icon_token(control.disabled, false),
            desc.z + 3,
            &mut output.primitives,
            &mut output.payloads,
        );
    }

    if let Some(rect) = layout.volume_toggle {
        emit_slot_button(
            &mut output,
            node,
            MediaTransportPart::VolumeToggle,
            rect,
            if state.is_muted() { "Unmute" } else { "Mute" },
            state.is_muted(),
            desc.z + 2,
            control.disabled,
        );
        emit_volume_glyph(
            rect,
            state.is_muted(),
            icon_token(control.disabled, state.is_muted()),
            desc.z + 3,
            &mut output.primitives,
            &mut output.payloads,
        );
    }
    if let Some(rect) = layout.volume_slider {
        let vol_track = Rect::new(rect.origin.x, rect.center().y - 2.0, rect.size.x, 4.0);
        output.primitives.push(surface(
            vol_track,
            2.0,
            if control.disabled {
                Token::SLIDER_TRACK_DISABLED
            } else {
                Token::CONTROL_TRACK
            },
            desc.z + 2,
        ));
        let eff_vol = state.effective_volume().clamp(0.0, 1.0);
        if eff_vol > 0.0 {
            output.primitives.push(surface(
                Rect::new(
                    vol_track.origin.x,
                    vol_track.origin.y,
                    vol_track.size.x * eff_vol,
                    vol_track.size.y,
                ),
                2.0,
                if control.disabled {
                    Token::SLIDER_FILL_DISABLED
                } else {
                    Token::PRIMARY
                },
                desc.z + 3,
            ));
        }
        let vol_node = media_transport_part_node(node, MediaTransportPart::VolumeSlider);
        if !control.disabled {
            output.with_sub_control(
                vol_node,
                HitRegion::new(vol_node, CONTROL_LAYER, u32::from(desc.z + 3), rect)
                    .with_shape(Shape::Rect)
                    .with_cursor(CursorKind::Pointer),
                {
                    let mut vol_a11y = A11yNode::new(Role::Slider, "Volume", rect)
                        .clickable()
                        .with_value(format!("{}%", (eff_vol * 100.0).round() as u32))
                        .with_numeric_value(f64::from(eff_vol * 100.0))
                        .with_numeric_range(0.0, 100.0, Some(5.0));
                    vol_a11y.actions.insert(A11yAction::Increment);
                    vol_a11y.actions.insert(A11yAction::Decrement);
                    vol_a11y.actions.insert(A11yAction::SetValue);
                    vol_a11y
                },
                true,
            );
        }
    }

    if layout.time_label.size.x > 0.0 {
        register_button_part(
            &mut output,
            node,
            MediaTransportPart::TimeLabel,
            layout.time_label,
            &format!("Toggle Time Mode ({})", state.progress.formatted_time()),
            desc.z + 3,
            control.disabled,
        );
    }

    if let Some(rect) = layout.playback_rate {
        emit_slot_button(
            &mut output,
            node,
            MediaTransportPart::PlaybackRate,
            rect,
            &format!("Playback Rate {}", state.formatted_playback_rate()),
            (state.playback_rate() - 1.0).abs() > 1e-3,
            desc.z + 2,
            control.disabled,
        );
    }
    if let Some(rect) = layout.audio_track {
        let track_name = state.active_audio_track().unwrap_or("None");
        emit_slot_button(
            &mut output,
            node,
            MediaTransportPart::AudioTrack,
            rect,
            &format!("Audio Track: {track_name}"),
            state.audio_track_index() > 0,
            desc.z + 2,
            control.disabled,
        );
    }
    if let Some(rect) = layout.repeat_mode {
        emit_slot_button(
            &mut output,
            node,
            MediaTransportPart::RepeatMode,
            rect,
            state.repeat_mode.label(),
            state.repeat_mode != MediaRepeatMode::Off,
            desc.z + 2,
            control.disabled,
        );
    }
    if let Some(rect) = layout.fullscreen {
        emit_slot_button(
            &mut output,
            node,
            MediaTransportPart::Fullscreen,
            rect,
            if state.fullscreen {
                "Exit Fullscreen"
            } else {
                "Enter Fullscreen"
            },
            state.fullscreen,
            desc.z + 2,
            control.disabled,
        );
        emit_fullscreen_glyph(
            rect,
            icon_token(control.disabled, state.fullscreen),
            desc.z + 3,
            &mut output.primitives,
            &mut output.payloads,
        );
    }

    if control.focus_visible && !control.disabled {
        output.focus_visual = Some(crate::FocusVisualSpec::standard(
            desc.rect,
            TRANSPORT_RADIUS,
        ));
    }
    if !text_glyphs.is_empty() {
        emit_glyphs(
            text_glyphs,
            if control.disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            },
            desc.z + 6,
            &mut output.primitives,
            &mut output.payloads,
        );
    }

    output
}

fn icon_token(disabled: bool, active: bool) -> Token {
    if disabled {
        Token::TEXT_DISABLED
    } else if active {
        Token::PRIMARY
    } else {
        Token::TEXT_PRIMARY
    }
}

fn register_button_part(
    output: &mut WidgetOutput,
    parent_node: u64,
    part: MediaTransportPart,
    rect: Rect,
    label: &str,
    z: u16,
    disabled: bool,
) {
    if disabled {
        return;
    }
    let sub_node = media_transport_part_node(parent_node, part);
    output.with_sub_control(
        sub_node,
        HitRegion::new(sub_node, CONTROL_LAYER, u32::from(z), rect)
            .with_shape(Shape::Rect)
            .with_cursor(CursorKind::Pointer),
        A11yNode::new(Role::Button, label, rect).clickable(),
        true,
    );
}

#[allow(clippy::too_many_arguments)]
fn emit_slot_button(
    output: &mut WidgetOutput,
    parent_node: u64,
    part: MediaTransportPart,
    rect: Rect,
    label: &str,
    selected: bool,
    z: u16,
    disabled: bool,
) {
    let fill = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if selected {
        Token::PRIMARY_SOFT
    } else {
        Token::CONTROL_FILL
    };
    output.primitives.push(outlined(
        rect,
        BUTTON_RADIUS,
        fill,
        Token::CONTROL_STROKE_SUBTLE,
        1.0,
        0.0,
        z,
    ));
    register_button_part(output, parent_node, part, rect, label, z + 1, disabled);
}

fn emit_play_pause_glyph(
    rect: Rect,
    playing: bool,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let cx = rect.center().x;
    let cy = rect.center().y;
    if playing {
        let bar_w = 3.0;
        let bar_h = 12.0;
        primitives.push(surface(
            Rect::new(cx - 4.5, cy - bar_h * 0.5, bar_w, bar_h),
            1.0,
            color,
            z,
        ));
        primitives.push(surface(
            Rect::new(cx + 1.5, cy - bar_h * 0.5, bar_w, bar_h),
            1.0,
            color,
            z,
        ));
    } else {
        let left = cx - 4.0;
        let right = cx + 6.0;
        let top = cy - 6.0;
        let bottom = cy + 6.0;
        curve_stroke(
            [left, top],
            [right, cy],
            2.0,
            color,
            z,
            primitives,
            payloads,
        );
        curve_stroke(
            [right, cy],
            [left, bottom],
            2.0,
            color,
            z,
            primitives,
            payloads,
        );
        curve_stroke(
            [left, bottom],
            [left, top],
            2.0,
            color,
            z,
            primitives,
            payloads,
        );
    }
}

fn emit_step_chevron(
    rect: Rect,
    forward: bool,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let cx = rect.center().x;
    let cy = rect.center().y;
    let dir = if forward { 1.0 } else { -1.0 };
    curve_stroke(
        [cx - 3.0 * dir, cy - 5.0],
        [cx + 3.0 * dir, cy],
        1.8,
        color,
        z,
        primitives,
        payloads,
    );
    curve_stroke(
        [cx + 3.0 * dir, cy],
        [cx - 3.0 * dir, cy + 5.0],
        1.8,
        color,
        z,
        primitives,
        payloads,
    );
}

fn emit_volume_glyph(
    rect: Rect,
    muted: bool,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let cx = rect.center().x;
    let cy = rect.center().y;
    primitives.push(surface(
        Rect::new(cx - 6.0, cy - 3.0, 5.0, 6.0),
        1.0,
        color,
        z,
    ));
    if muted {
        curve_stroke(
            [cx + 1.0, cy - 4.0],
            [cx + 7.0, cy + 4.0],
            1.6,
            color,
            z,
            primitives,
            payloads,
        );
        curve_stroke(
            [cx + 7.0, cy - 4.0],
            [cx + 1.0, cy + 4.0],
            1.6,
            color,
            z,
            primitives,
            payloads,
        );
    } else {
        curve_stroke(
            [cx + 2.0, cy - 4.0],
            [cx + 5.0, cy],
            1.6,
            color,
            z,
            primitives,
            payloads,
        );
        curve_stroke(
            [cx + 5.0, cy],
            [cx + 2.0, cy + 4.0],
            1.6,
            color,
            z,
            primitives,
            payloads,
        );
    }
}

fn emit_fullscreen_glyph(
    rect: Rect,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let cx = rect.center().x;
    let cy = rect.center().y;
    let half = 5.0;
    curve_stroke(
        [cx - half, cy - half],
        [cx - half + 3.5, cy - half],
        1.5,
        color,
        z,
        primitives,
        payloads,
    );
    curve_stroke(
        [cx - half, cy - half],
        [cx - half, cy - half + 3.5],
        1.5,
        color,
        z,
        primitives,
        payloads,
    );
    curve_stroke(
        [cx + half, cy + half],
        [cx + half - 3.5, cy + half],
        1.5,
        color,
        z,
        primitives,
        payloads,
    );
    curve_stroke(
        [cx + half, cy + half],
        [cx + half, cy + half - 3.5],
        1.5,
        color,
        z,
        primitives,
        payloads,
    );
}

impl UiWidget for MediaProgressBarDesc {
    type State = crate::media_transport_controls::MediaProgressBarState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction { activation: unbound_input::ActivationPolicy::None };

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(200.0), self.rect.height().max(24.0))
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
            let track = desc.track_rect(true);
            match event {
                WidgetInputEvent::PointerMove { pos } => {
                    if rect.contains_point(*pos) {
                        let prev = state.hover_ratio();
                        let next = state.update_hover(pos.x, track);
                        prev.is_none_or(|p| (p - next).abs() > 1e-4)
                    } else if state.hover_ratio().is_some() {
                        state.clear_hover();
                        true
                    } else {
                        false
                    }
                }
                WidgetInputEvent::PointerDown { pos, .. } => {
                    if rect.contains_point(*pos) {
                        state.begin_scrub(pos.x, track);
                        true
                    } else {
                        false
                    }
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    if state.is_scrubbing() {
                        state.update_scrub(pos.x, track);
                        true
                    } else {
                        false
                    }
                }
                WidgetInputEvent::PointerUp { pos, .. } => {
                    if state.is_scrubbing() {
                        state.update_scrub(pos.x, track);
                        state.end_scrub();
                        true
                    } else {
                        false
                    }
                }
                WidgetInputEvent::PointerCancel => {
                    if state.is_scrubbing() {
                        state.end_scrub();
                        true
                    } else {
                        false
                    }
                }
                WidgetInputEvent::Command { id, .. } => match id.as_str() {
                    unbound_input::commands::builtin_commands::MEDIA_SEEK_BACKWARD => {
                        state.step_seconds(
                            -crate::media_transport_controls::MEDIA_DEFAULT_STEP_SECONDS,
                        );
                        true
                    }
                    unbound_input::commands::builtin_commands::MEDIA_SEEK_FORWARD => {
                        state.step_seconds(
                            crate::media_transport_controls::MEDIA_DEFAULT_STEP_SECONDS,
                        );
                        true
                    }
                    unbound_input::commands::builtin_commands::MEDIA_SEEK_START => {
                        state.seek_to_ratio(0.0);
                        true
                    }
                    unbound_input::commands::builtin_commands::MEDIA_SEEK_END => {
                        state.seek_to_ratio(1.0);
                        true
                    }
                    _ => false,
                },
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
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        crate::media_transport_controls::emit_media_progress_bar(node, &desc, state, control, &[])
    }
}

impl UiWidget for MediaTransportControlsDesc {
    type State = crate::media_transport_controls::MediaTransportControlsState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::RovingGroup { orientation: unbound_input::RovingOrientation::Horizontal, activation: unbound_input::RovingActivation::ManualActivate };

    fn claims_pointer_drag(&self) -> bool {
        true
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let min_h = match self.layout {
            crate::media_transport_controls::MediaTransportLayout::Full => {
                crate::media_transport_controls::MEDIA_TRANSPORT_FULL_HEIGHT
            }
            crate::media_transport_controls::MediaTransportLayout::Compact => {
                crate::media_transport_controls::MEDIA_TRANSPORT_COMPACT_HEIGHT
            }
        };
        let min_w = match self.layout {
            crate::media_transport_controls::MediaTransportLayout::Full => 420.0,
            crate::media_transport_controls::MediaTransportLayout::Compact => 280.0,
        };
        Vec2::new(self.rect.width().max(min_w), self.rect.height().max(min_h))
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
            let layout = desc.compute_layout();
            match event {
                WidgetInputEvent::PointerMove { pos } => {
                    let inside = rect.contains_point(*pos);
                    let mut changed = state.is_hovered() != inside;
                    state.set_hovered(inside);
                    if layout.progress_bar.contains_point(*pos) {
                        let p_desc = crate::media_transport_controls::MediaProgressBarDesc::new(
                            layout.progress_bar,
                        );
                        let track = p_desc.track_rect(true);
                        let prev = state.progress.hover_ratio();
                        let next = state.progress.update_hover(pos.x, track);
                        if prev.is_none_or(|p| (p - next).abs() > 1e-4) {
                            changed = true;
                        }
                    } else if state.progress.hover_ratio().is_some() {
                        state.progress.clear_hover();
                        changed = true;
                    }
                    changed
                }
                WidgetInputEvent::PointerDown { pos, .. } => {
                    if layout.progress_bar.contains_point(*pos) {
                        let p_desc = crate::media_transport_controls::MediaProgressBarDesc::new(
                            layout.progress_bar,
                        );
                        state.progress.begin_scrub(pos.x, p_desc.track_rect(true));
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.play_pause.contains_point(*pos) {
                        state.toggle_play_pause();
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.step_backward.is_some_and(|r| r.contains_point(*pos)) {
                        state.step_backward();
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.step_forward.is_some_and(|r| r.contains_point(*pos)) {
                        state.step_forward();
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.volume_toggle.is_some_and(|r| r.contains_point(*pos)) {
                        state.toggle_mute();
                        return WidgetReduceOutcome::consumed();
                    }
                    if let Some(vol_rect) = layout.volume_slider.filter(|r| r.contains_point(*pos))
                    {
                        let ratio =
                            crate::media_transport_controls::media_ratio_from_x(pos.x, vol_rect);
                        state.set_volume(ratio);
                        state.set_volume_scrubbing(true);
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.time_label.contains_point(*pos) {
                        state.progress.toggle_time_mode();
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.playback_rate.is_some_and(|r| r.contains_point(*pos)) {
                        state.cycle_playback_rate();
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.audio_track.is_some_and(|r| r.contains_point(*pos)) {
                        state.cycle_audio_track();
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.repeat_mode.is_some_and(|r| r.contains_point(*pos)) {
                        state.cycle_repeat_mode();
                        return WidgetReduceOutcome::consumed();
                    }
                    if layout.fullscreen.is_some_and(|r| r.contains_point(*pos)) {
                        state.toggle_fullscreen();
                        return WidgetReduceOutcome::consumed();
                    }
                    false
                }
                WidgetInputEvent::PointerDrag { pos } => {
                    if state.progress.is_scrubbing() {
                        let p_desc = crate::media_transport_controls::MediaProgressBarDesc::new(
                            layout.progress_bar,
                        );
                        state.progress.update_scrub(pos.x, p_desc.track_rect(true));
                        return WidgetReduceOutcome::consumed();
                    }
                    if state.is_volume_scrubbing() {
                        if let Some(vol_rect) = layout.volume_slider {
                            let ratio = crate::media_transport_controls::media_ratio_from_x(
                                pos.x, vol_rect,
                            );
                            state.set_volume(ratio);
                            return WidgetReduceOutcome::consumed();
                        }
                    }
                    false
                }
                WidgetInputEvent::PointerUp { pos, .. } => {
                    let mut changed = false;
                    if state.progress.is_scrubbing() {
                        let p_desc = crate::media_transport_controls::MediaProgressBarDesc::new(
                            layout.progress_bar,
                        );
                        let track = p_desc.track_rect(true);
                        state.progress.update_scrub(pos.x, track);
                        state.progress.end_scrub();
                        changed = true;
                    }
                    if state.is_volume_scrubbing() {
                        state.set_volume_scrubbing(false);
                        changed = true;
                    }
                    changed
                }
                WidgetInputEvent::PointerCancel => {
                    let mut changed = false;
                    if state.progress.is_scrubbing() {
                        state.progress.end_scrub();
                        changed = true;
                    }
                    if state.is_volume_scrubbing() {
                        state.set_volume_scrubbing(false);
                        changed = true;
                    }
                    changed
                }
                WidgetInputEvent::Command { id, .. } => match id.as_str() {
                    unbound_input::commands::builtin_commands::MEDIA_PLAY_PAUSE => {
                        state.toggle_play_pause();
                        true
                    }
                    unbound_input::commands::builtin_commands::MEDIA_SEEK_BACKWARD => {
                        state.step_backward();
                        true
                    }
                    unbound_input::commands::builtin_commands::MEDIA_SEEK_FORWARD => {
                        state.step_forward();
                        true
                    }
                    unbound_input::commands::builtin_commands::MEDIA_SEEK_START => {
                        state.progress.seek_to_ratio(0.0);
                        true
                    }
                    unbound_input::commands::builtin_commands::MEDIA_SEEK_END => {
                        state.progress.seek_to_ratio(1.0);
                        true
                    }
                    _ => false,
                },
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
        let layout = desc.compute_layout();
        let mut glyphs = Vec::new();
        let time_str = format!(
            "{} / {}",
            state.progress.formatted_time(),
            state.progress.formatted_duration()
        );
        glyphs.extend(text_ctx.shape_line_ellipsized(
            &time_str,
            layout.time_label,
            12.0,
            400,
            AlignX::Right,
            AlignY::Middle,
        ));
        if let Some(rate_rect) = layout.playback_rate {
            let rate_str = state.formatted_playback_rate();
            glyphs.extend(text_ctx.shape_line_ellipsized(
                &rate_str,
                rate_rect,
                12.0,
                500,
                AlignX::Center,
                AlignY::Middle,
            ));
        }
        crate::media_transport_controls::emit_media_transport_controls(
            node, &desc, state, control, &glyphs,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idle() -> ControlState {
        ControlState {
            phase: PointerPhase::Idle,
            focused: false,
            focus_visible: false,
            disabled: false,
            selected: false,
        }
    }

    #[test]
    fn format_media_time_supports_hms_seconds_frames_and_remaining() {
        assert_eq!(
            format_media_time(
                65.0,
                180.0,
                TimeDisplayFormat::Hms,
                TimeDisplayMode::Elapsed,
                24.0
            ),
            "01:05"
        );
        assert_eq!(
            format_media_time(
                3661.0,
                7200.0,
                TimeDisplayFormat::Hms,
                TimeDisplayMode::Elapsed,
                24.0
            ),
            "01:01:01"
        );
        assert_eq!(
            format_media_time(
                65.0,
                180.0,
                TimeDisplayFormat::Hms,
                TimeDisplayMode::Remaining,
                24.0
            ),
            "-01:55"
        );
        assert_eq!(
            format_media_time(
                12.5,
                60.0,
                TimeDisplayFormat::Seconds,
                TimeDisplayMode::Elapsed,
                24.0
            ),
            "12.5s"
        );
        assert_eq!(
            format_media_time(
                12.5,
                60.0,
                TimeDisplayFormat::Seconds,
                TimeDisplayMode::Remaining,
                24.0
            ),
            "-47.5s"
        );
        assert_eq!(
            format_media_time(
                2.0,
                10.0,
                TimeDisplayFormat::Frames,
                TimeDisplayMode::Elapsed,
                30.0
            ),
            "60f"
        );
        assert_eq!(
            format_media_time(
                2.0,
                10.0,
                TimeDisplayFormat::Frames,
                TimeDisplayMode::Remaining,
                30.0
            ),
            "-240f"
        );
    }

    #[test]
    fn media_progress_bar_scrub_seek_hover_and_thumbnail_slot() {
        let track = Rect::new(20.0, 100.0, 200.0, 4.0);
        let viewport = Rect::new(0.0, 0.0, 240.0, 200.0);
        let preview_size = Vec2::new(80.0, 45.0);
        let mut state = MediaProgressBarState::new(100.0).with_fps(25.0);

        let pos = state.seek_to_x(70.0, track);
        assert!((pos - 25.0).abs() < 1e-4);
        assert!((state.display_ratio() - 0.25).abs() < 1e-4);

        let left_ratio = state.update_hover(24.0, track);
        assert!((left_ratio - 0.02).abs() < 1e-4);
        let clamped_left = state
            .thumbnail_preview_rect(track, preview_size, viewport)
            .expect("preview rect present while hovering");
        assert_eq!(clamped_left.origin.x, viewport.origin.x);
        assert_eq!(clamped_left.max().y + MEDIA_PREVIEW_GAP, track.origin.y);

        let preview_sec = state.begin_scrub(120.0, track);
        assert!(state.is_scrubbing());
        assert!((preview_sec - 50.0).abs() < 1e-4);
        assert!((state.position_seconds() - 25.0).abs() < 1e-4);
        assert!((state.display_seconds() - 50.0).abs() < 1e-4);

        let updated = state.update_scrub(170.0, track);
        assert!((updated - 75.0).abs() < 1e-4);
        let committed = state.end_scrub();
        assert!(!state.is_scrubbing());
        assert!((committed - 75.0).abs() < 1e-4);
        assert!((state.position_seconds() - 75.0).abs() < 1e-4);

        assert_eq!(state.toggle_time_mode(), TimeDisplayMode::Remaining);
        assert_eq!(state.formatted_time(), "-00:25");
        assert_eq!(state.cycle_time_format(), TimeDisplayFormat::Seconds);
        assert_eq!(state.formatted_time(), "-25.0s");
        assert_eq!(state.cycle_time_format(), TimeDisplayFormat::Frames);
        assert_eq!(state.formatted_time(), "-625f");
    }

    #[test]
    fn media_progress_bar_emitter_emits_preview_and_thumb() {
        let desc =
            MediaProgressBarDesc::new(Rect::new(0.0, 80.0, 300.0, 24.0)).with_buffered_ratio(0.6);
        let mut state = MediaProgressBarState::new(120.0);
        state.set_position_seconds(36.0);
        state.update_hover(150.0, desc.track_rect(true));

        let out = emit_media_progress_bar(42, &desc, &state, idle(), &[]);
        assert!(out.hit.is_some());
        assert!(out.a11y.is_some());
        assert!(out.primitives.len() >= 6);
        assert_eq!(out.surfaces.len(), 1);
        assert_eq!(out.surfaces[0].corner_radii, [ACRYLIC_OVERLAY_RADIUS; 4]);
        assert_eq!(
            out.surfaces[0].elevation_shadow,
            OverlayElevationTier::Tooltip.shadow_radius()
        );
    }

    #[test]
    fn media_transport_controls_full_and_compact_layouts_and_state() {
        let mut state = MediaTransportControlsState::new(120.0);
        state.set_audio_tracks(vec!["English".to_owned(), "Japanese".to_owned()]);
        assert!(state.toggle_play_pause());
        assert!((state.step_forward() - 5.0).abs() < 1e-4);
        assert!((state.step_backward() - 0.0).abs() < 1e-4);

        state.set_volume(0.65);
        assert!(state.toggle_mute());
        assert_eq!(state.effective_volume(), 0.0);
        assert!(!state.toggle_mute());
        assert!((state.effective_volume() - 0.65).abs() < 1e-4);

        assert!((state.cycle_playback_rate() - 1.25).abs() < 1e-4);
        assert_eq!(state.formatted_playback_rate(), "1.25x");
        assert_eq!(state.cycle_audio_track(), 1);
        assert_eq!(state.active_audio_track(), Some("Japanese"));
        assert_eq!(state.cycle_repeat_mode(), MediaRepeatMode::All);
        assert!(state.toggle_fullscreen());

        let full_desc = MediaTransportControlsDesc::new(Rect::new(0.0, 0.0, 640.0, 88.0))
            .with_layout(MediaTransportLayout::Full);
        let full_layout = full_desc.compute_layout();
        assert!(full_layout.step_backward.is_some());
        assert!(full_layout.step_forward.is_some());
        assert!(full_layout.volume_toggle.is_some());
        assert!(full_layout.volume_slider.is_some());
        assert!(full_layout.playback_rate.is_some());
        assert!(full_layout.audio_track.is_some());
        assert!(full_layout.repeat_mode.is_some());
        assert!(full_layout.fullscreen.is_some());

        let full_out = emit_media_transport_controls(100, &full_desc, &state, idle(), &[]);
        assert!(full_out.sub_hits.len() >= 10);
        assert_eq!(full_out.sub_hits.len(), full_out.sub_a11y.len());

        let compact_desc = MediaTransportControlsDesc::new(Rect::new(0.0, 0.0, 420.0, 44.0))
            .with_layout(MediaTransportLayout::Compact);
        let compact_layout = compact_desc.compute_layout();
        assert!(compact_layout.step_backward.is_none());
        assert!(compact_layout.step_forward.is_none());
        assert!(compact_layout.volume_slider.is_none());
        assert!(compact_layout.playback_rate.is_none());
        assert!(compact_layout.audio_track.is_none());
        assert!(compact_layout.repeat_mode.is_none());
        assert!(compact_layout.volume_toggle.is_some());
        assert!(compact_layout.fullscreen.is_some());

        let compact_out = emit_media_transport_controls(101, &compact_desc, &state, idle(), &[]);
        assert!(compact_out.sub_hits.len() < full_out.sub_hits.len());
        assert!(compact_out.sub_hits.len() >= 4);
    }
}
