//! WinUI 3 风格媒体传输控制条（`MediaTransportControls`）与增强媒体进度条（`MediaProgressBar`）。
//!
//! 遵循 `unbound-widgets` 三原则：
//! 1. 交互视觉阶段由 [`ControlState`] 派生，不在描述符内存储悬停/按压布尔标志；
//! 2. 纯数据描述符（[`MediaProgressBarDesc`]、[`MediaTransportControlsDesc`]）+
//!    状态机（[`MediaProgressBarState`]、[`MediaTransportControlsState`]）+
//!    纯发射函数（[`emit_media_progress_bar`]、[`emit_media_transport_controls`]）；
//! 3. 所有颜色均引用 [`unbound_theme::Token`] 语义令牌。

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

/// 默认媒体帧率（用于 `TimeDisplayFormat::Frames` 换算）。
pub const MEDIA_DEFAULT_FPS: f32 = 24.0;
/// 默认快退/快进步进秒数。
pub const MEDIA_DEFAULT_STEP_SECONDS: f64 = 5.0;
/// 媒体进度条默认轨道高度（逻辑像素）。
pub const MEDIA_PROGRESS_TRACK_HEIGHT: f32 = 4.0;
/// 媒体进度条悬停/拖拽时轨道高度（逻辑像素）。
pub const MEDIA_PROGRESS_TRACK_ACTIVE_HEIGHT: f32 = 6.0;
/// 媒体进度条滑块拇指直径（逻辑像素）。
pub const MEDIA_PROGRESS_THUMB_DIAMETER: f32 = 14.0;
/// 媒体缩略图预览槽与轨道之间的默认垂直间距（逻辑像素）。
pub const MEDIA_PREVIEW_GAP: f32 = 10.0;
/// 完整双行媒体控制条推荐高度（逻辑像素）。
pub const MEDIA_TRANSPORT_FULL_HEIGHT: f32 = 88.0;
/// 紧凑单行媒体控制条推荐高度（逻辑像素）。
pub const MEDIA_TRANSPORT_COMPACT_HEIGHT: f32 = 44.0;
/// 默认倍速档位表。
pub const MEDIA_DEFAULT_PLAYBACK_RATES: &[f32] = &[0.5, 1.0, 1.25, 1.5, 2.0];

/// 控制条容器圆角（对齐 WinUI 3 `OverlayCornerRadius = 8`）。
const TRANSPORT_RADIUS: f32 = 8.0;
/// 内部图标按钮圆角（对齐 WinUI 3 `ControlCornerRadius = 4`）。
const BUTTON_RADIUS: f32 = 4.0;
/// 控制条内边距。
const TRANSPORT_PADDING: f32 = 10.0;
/// 按钮间距。
const BUTTON_GAP: f32 = 6.0;
/// 标准图标按钮尺寸。
const BUTTON_SIZE: f32 = 32.0;
/// 主播放/暂停按钮尺寸。
const PRIMARY_BUTTON_SIZE: f32 = 36.0;
/// 紧凑布局按钮尺寸。
const COMPACT_BUTTON_SIZE: f32 = 28.0;

/// 时间读数显示格式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TimeDisplayFormat {
    /// 时:分:秒（超过 1 小时显示 `HH:MM:SS`，否则显示 `MM:SS`）。
    #[default]
    Hms,
    /// 十进制秒数（保留一位小数，例如 `65.5s`）。
    Seconds,
    /// 帧号格式（按帧率换算为整数帧，例如 `1560f`）。
    Frames,
}

impl TimeDisplayFormat {
    /// 循环切换到下一种时间显示格式。
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Hms => Self::Seconds,
            Self::Seconds => Self::Frames,
            Self::Frames => Self::Hms,
        }
    }
}

/// 时间读数计时方向。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TimeDisplayMode {
    /// 正计时：显示已播放时长。
    #[default]
    Elapsed,
    /// 倒计时：显示剩余时长（带 `-` 前缀）。
    Remaining,
}

impl TimeDisplayMode {
    /// 在正计时与倒计时之间翻转。
    #[must_use]
    pub const fn toggle(self) -> Self {
        match self {
            Self::Elapsed => Self::Remaining,
            Self::Remaining => Self::Elapsed,
        }
    }
}

/// 媒体传输控制条的布局形态。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum MediaTransportLayout {
    /// 完整双行布局：顶部进度条与时间区，底部三段式控制栏（音量、播放步进、扩展槽）。
    #[default]
    Full,
    /// 紧凑单行布局：单行容纳播放/暂停、进度条、时间读数、静音与全屏按钮。
    Compact,
}

/// 媒体传输控制条的能力裁剪模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum MediaTransportMode {
    /// 完整视频模式：播停、逐帧/快进退、进度条+动态比例悬停预览浮窗插槽、音量/静音、倍速、音轨切换、循环、全屏。
    #[default]
    Video,
    /// 音频模式：隐藏逐帧与音轨，支持内嵌波形底轨插槽。
    Audio,
    /// 动图模式：隐藏音量、音轨与视频抽帧预览，保留播停、逐帧、倍速、循环。
    AnimatedImage,
}

/// 媒体循环播放模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum MediaRepeatMode {
    /// 关闭循环。
    #[default]
    Off,
    /// 列表循环。
    All,
    /// 单曲循环。
    One,
}

impl MediaRepeatMode {
    /// 切换到下一种循环模式。
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }

    /// 返回用于无障碍与状态标签的英文短名称。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Repeat Off",
            Self::All => "Repeat All",
            Self::One => "Repeat One",
        }
    }
}

/// 媒体传输控制条内部交互子部件标识。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MediaTransportPart {
    /// 播放/暂停主按钮。
    PlayPause,
    /// 后退步进按钮。
    StepBackward,
    /// 前进步进按钮。
    StepForward,
    /// 媒体进度条。
    ProgressBar,
    /// 时间读数标签（点击翻转正/倒计时）。
    TimeLabel,
    /// 静音切换按钮。
    VolumeToggle,
    /// 音量滑轨。
    VolumeSlider,
    /// 倍速切换按钮槽。
    PlaybackRate,
    /// 音轨选择按钮槽。
    AudioTrack,
    /// 循环模式切换按钮槽。
    RepeatMode,
    /// 全屏切换按钮槽。
    Fullscreen,
}

impl MediaTransportPart {
    /// 返回确定性子部件索引偏移量。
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

/// 生成媒体传输控制条子部件的确定性节点 ID。
#[must_use]
pub const fn media_transport_part_node(node: u64, part: MediaTransportPart) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ part.salt()
}

/// 按指定格式与计时模式格式化媒体时间。
///
/// - `TimeDisplayFormat::Hms`：当目标时间或总时长大于等于 3600 秒时输出 `HH:MM:SS`，否则输出 `MM:SS`；
/// - `TimeDisplayFormat::Seconds`：输出保留一位小数的秒数（例如 `65.5s`）；
/// - `TimeDisplayFormat::Frames`：按 `fps`（非法值自动回退至 [`MEDIA_DEFAULT_FPS`]）输出帧号（例如 `1560f`）；
/// - `TimeDisplayMode::Remaining`：计算剩余时长并添加 `-` 前缀。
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

/// 根据水平指针坐标与轨道矩形计算归一化的 `[0.0, 1.0]` 比例。
#[must_use]
pub fn media_ratio_from_x(x: f32, track_rect: Rect) -> f32 {
    if !x.is_finite() || track_rect.size.x <= f32::EPSILON {
        return 0.0;
    }
    ((x - track_rect.origin.x) / track_rect.size.x).clamp(0.0, 1.0)
}

/// 按源媒体尺寸与最大预览框计算 Contain 等比无裁剪、无黑边的预览浮窗尺寸。
///
/// 若 `max_box` 任一维度非正或非有限值，返回 [`Vec2::ZERO`]；
/// 若 `source_size` 任一维度非正或非有限值，则直接回退为 `max_box`。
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

/// 根据悬停/擦洗比例计算缩略图预览槽在视口内的矩形坐标。
///
/// 预览槽水平居中对齐于进度条上的目标点，并自动夹紧至 `viewport_bounds` 水平范围内，
/// 垂直方向置于轨道上方并留出 `gap` 像素间距。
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

/// 增强媒体进度条状态机。
///
/// 维护当前播放位置、总时长、帧率、时间格式、正/倒计时模式、拖拽擦洗态与悬停预览比例。
#[derive(Clone, Debug, PartialEq)]
pub struct MediaProgressBarState {
    /// 当前已确认播放位置（秒）。
    position_seconds: f64,
    /// 媒体总时长（秒）。
    duration_seconds: f64,
    /// 帧率（用于帧号格式化）。
    fps: f32,
    /// 时间显示格式。
    time_format: TimeDisplayFormat,
    /// 正/倒计时模式。
    time_mode: TimeDisplayMode,
    /// 拖拽擦洗中的临时比例（`Some` 表示正在拖拽擦洗）。
    scrub_ratio: Option<f32>,
    /// 指针悬停时的比例（用于缩略图预览槽位与悬停时间气泡）。
    hover_ratio: Option<f32>,
}

impl Default for MediaProgressBarState {
    fn default() -> Self {
        Self::new(0.0)
    }
}

impl MediaProgressBarState {
    /// 使用总时长（秒）构造默认进度条状态。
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

    /// 设置帧率（非正值将被忽略）。
    #[must_use]
    pub fn with_fps(mut self, fps: f32) -> Self {
        if fps.is_finite() && fps > 0.0 {
            self.fps = fps;
        }
        self
    }

    /// 设置初始时间显示格式。
    #[must_use]
    pub const fn with_time_format(mut self, format: TimeDisplayFormat) -> Self {
        self.time_format = format;
        self
    }

    /// 设置初始正/倒计时模式。
    #[must_use]
    pub const fn with_time_mode(mut self, mode: TimeDisplayMode) -> Self {
        self.time_mode = mode;
        self
    }

    /// 返回当前播放位置（秒）。
    #[must_use]
    pub const fn position_seconds(&self) -> f64 {
        self.position_seconds
    }

    /// 返回媒体总时长（秒）。
    #[must_use]
    pub const fn duration_seconds(&self) -> f64 {
        self.duration_seconds
    }

    /// 返回当前帧率。
    #[must_use]
    pub const fn fps(&self) -> f32 {
        self.fps
    }

    /// 返回当前时间显示格式。
    #[must_use]
    pub const fn time_format(&self) -> TimeDisplayFormat {
        self.time_format
    }

    /// 设置时间显示格式。
    pub fn set_time_format(&mut self, format: TimeDisplayFormat) {
        self.time_format = format;
    }

    /// 循环切换时间显示格式。
    pub fn cycle_time_format(&mut self) -> TimeDisplayFormat {
        self.time_format = self.time_format.next();
        self.time_format
    }

    /// 返回当前正/倒计时模式。
    #[must_use]
    pub const fn time_mode(&self) -> TimeDisplayMode {
        self.time_mode
    }

    /// 设置正/倒计时模式。
    pub fn set_time_mode(&mut self, mode: TimeDisplayMode) {
        self.time_mode = mode;
    }

    /// 翻转正/倒计时模式并返回翻转后的模式。
    pub fn toggle_time_mode(&mut self) -> TimeDisplayMode {
        self.time_mode = self.time_mode.toggle();
        self.time_mode
    }

    /// 设置总时长并重新夹紧当前位置。
    pub fn set_duration_seconds(&mut self, duration_seconds: f64) {
        self.duration_seconds = if duration_seconds.is_finite() && duration_seconds > 0.0 {
            duration_seconds
        } else {
            0.0
        };
        self.position_seconds = self.clamp_seconds(self.position_seconds);
    }

    /// 设置当前播放位置（秒），自动夹紧到 `[0.0, duration]`。
    pub fn set_position_seconds(&mut self, seconds: f64) {
        self.position_seconds = self.clamp_seconds(seconds);
    }

    /// 相对当前位置步进（正数快进，负数快退），返回步进后的秒数。
    pub fn step_seconds(&mut self, delta_seconds: f64) -> f64 {
        if delta_seconds.is_finite() {
            self.position_seconds = self.clamp_seconds(self.position_seconds + delta_seconds);
        }
        self.position_seconds
    }

    /// 是否正处于拖拽擦洗状态。
    #[must_use]
    pub const fn is_scrubbing(&self) -> bool {
        self.scrub_ratio.is_some()
    }

    /// 返回当前寻址/播放进度比例（拖拽擦洗时优先返回擦洗比例，等价于 [`Self::display_ratio`]）。
    #[must_use]
    pub fn seek_ratio(&self) -> f32 {
        self.display_ratio()
    }

    /// 返回当前正在显示的进度比例（拖拽擦洗时优先返回擦洗比例）。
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

    /// 返回当前正在显示的时间（秒，拖拽擦洗时对应擦洗位置）。
    #[must_use]
    pub fn display_seconds(&self) -> f64 {
        if let Some(scrub) = self.scrub_ratio {
            return self.duration_seconds * f64::from(scrub.clamp(0.0, 1.0));
        }
        self.position_seconds
    }

    /// 返回当前悬停比例（若指针正悬停在轨道上）。
    #[must_use]
    pub const fn hover_ratio(&self) -> Option<f32> {
        self.hover_ratio
    }

    /// 返回当前悬停点对应的媒体时间（秒）。
    #[must_use]
    pub fn hover_time_seconds(&self) -> Option<f64> {
        self.hover_ratio
            .map(|r| self.duration_seconds * f64::from(r.clamp(0.0, 1.0)))
    }

    /// 按轨道水平坐标点击寻址，直接更新播放位置并返回新的秒数。
    pub fn seek_to_x(&mut self, x: f32, track_rect: Rect) -> f64 {
        let ratio = media_ratio_from_x(x, track_rect);
        self.seek_to_ratio(ratio)
    }

    /// 按归一化比例寻址，直接更新播放位置并返回新的秒数。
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

    /// 开始拖拽擦洗（记录临时擦洗比例并同步悬停比例），返回对应预览秒数。
    pub fn begin_scrub(&mut self, x: f32, track_rect: Rect) -> f64 {
        let ratio = media_ratio_from_x(x, track_rect);
        self.scrub_ratio = Some(ratio);
        self.hover_ratio = Some(ratio);
        self.duration_seconds * f64::from(ratio)
    }

    /// 更新拖拽擦洗位置，若未处于擦洗态则直接返回当前位置。
    pub fn update_scrub(&mut self, x: f32, track_rect: Rect) -> f64 {
        if self.scrub_ratio.is_none() {
            return self.position_seconds;
        }
        let ratio = media_ratio_from_x(x, track_rect);
        self.scrub_ratio = Some(ratio);
        self.hover_ratio = Some(ratio);
        self.duration_seconds * f64::from(ratio)
    }

    /// 结束拖拽擦洗并将擦洗位置提交为正式播放位置，返回最终秒数。
    pub fn end_scrub(&mut self) -> f64 {
        if let Some(ratio) = self.scrub_ratio.take() {
            self.position_seconds = self.duration_seconds * f64::from(ratio.clamp(0.0, 1.0));
        }
        self.position_seconds
    }

    /// 取消拖拽擦洗而不提交更改。
    pub fn cancel_scrub(&mut self) {
        self.scrub_ratio = None;
    }

    /// 更新指针在轨道上的悬停比例并返回归一化比例。
    pub fn update_hover(&mut self, x: f32, track_rect: Rect) -> f32 {
        let ratio = media_ratio_from_x(x, track_rect);
        self.hover_ratio = Some(ratio);
        ratio
    }

    /// 清除指针悬停状态。
    pub fn clear_hover(&mut self) {
        self.hover_ratio = None;
    }

    /// 计算当前缩略图预览槽矩形（仅在悬停或拖拽擦洗时返回 `Some`）。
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

    /// 格式化当前显示时间（遵循 `time_format` 与 `time_mode`）。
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

    /// 格式化总时长（始终使用正计时模式与当前 `time_format`）。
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

/// 增强媒体进度条的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct MediaProgressBarDesc {
    /// 进度条整体交互矩形（包含垂直热区留白）。
    pub rect: Rect,
    /// 已缓冲比例（`0.0..=1.0`）。
    pub buffered_ratio: f32,
    /// 缩略图预览槽最大逻辑包围尺寸（宽 × 高，像素）；任一维度为 0 时不绘制预览槽。
    pub preview_size: Vec2,
    /// 可选的源媒体宽高（用于 Contain 等比缩放预览浮窗，避免写死 16:9 导致裁剪或黑边）。
    pub preview_source_size: Option<Vec2>,
    /// 预览槽夹紧使用的视口边界（默认与 `rect` 水平对齐）。
    pub viewport_bounds: Option<Rect>,
    /// 是否启用内嵌波形底轨插槽（通常在音频模式下启用）。
    pub show_waveform_slot: bool,
    /// 可选的归一化波形峰值样本（`0.0..=1.0`），用于内嵌波形底轨插槽渲染。
    pub waveform_peaks: Vec<f32>,
    /// 是否绘制滑块拇指。
    pub show_thumb: bool,
    /// 无障碍名称。
    pub label: String,
    /// 绘制深度键。
    pub z: u16,
}

impl MediaProgressBarDesc {
    /// 创建默认媒体进度条描述符。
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

    /// 设置已缓冲比例（`0.0..=1.0`）。
    #[must_use]
    pub fn with_buffered_ratio(mut self, ratio: f32) -> Self {
        self.buffered_ratio = if ratio.is_finite() {
            ratio.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self
    }

    /// 设置缩略图预览槽最大包围尺寸。
    #[must_use]
    pub const fn with_preview_size(mut self, size: Vec2) -> Self {
        self.preview_size = size;
        self
    }

    /// 设置源媒体尺寸以启用动态 Contain 等比预览浮窗（无裁剪、无黑边）。
    #[must_use]
    pub const fn with_preview_source_size(mut self, source_size: Vec2) -> Self {
        self.preview_source_size = Some(source_size);
        self
    }

    /// 设置源媒体宽高比以启用动态 Contain 等比预览浮窗。
    #[must_use]
    pub fn with_preview_aspect_ratio(mut self, aspect_ratio: f32) -> Self {
        if aspect_ratio.is_finite() && aspect_ratio > 0.0 {
            self.preview_source_size = Some(Vec2::new(aspect_ratio, 1.0));
        }
        self
    }

    /// 配置是否启用内嵌波形底轨插槽。
    #[must_use]
    pub const fn with_waveform_slot(mut self, show: bool) -> Self {
        self.show_waveform_slot = show;
        self
    }

    /// 设置内嵌波形底轨插槽的归一化峰值样本。
    #[must_use]
    pub fn with_waveform_peaks(mut self, peaks: Vec<f32>) -> Self {
        self.waveform_peaks = peaks;
        self
    }

    /// 计算当前生效的预览浮窗尺寸（若配置了源尺寸/宽高比则按 Contain 等比适配）。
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

    /// 设置缩略图预览槽夹紧边界。
    #[must_use]
    pub const fn with_viewport_bounds(mut self, bounds: Rect) -> Self {
        self.viewport_bounds = Some(bounds);
        self
    }

    /// 配置是否显示滑块拇指。
    #[must_use]
    pub const fn with_show_thumb(mut self, show: bool) -> Self {
        self.show_thumb = show;
        self
    }

    /// 设置无障碍名称。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 设置绘制深度键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 计算居中于交互矩形内的水平轨道矩形。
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

/// 发射增强媒体进度条（轨道、缓冲条、进度填充、悬停缩略图预览槽、拇指与无障碍节点）。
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

    // 0. 可选内嵌波形底轨插槽（音频模式）。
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

    // 1. 轨道背景。
    let track_token = if control.disabled {
        Token::SLIDER_TRACK_DISABLED
    } else {
        Token::CONTROL_TRACK
    };
    primitives.push(surface(track, track_radius, track_token, desc.z));

    // 2. 缓冲进度条。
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

    // 3. 已播放进度条。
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

    // 4. 悬停/擦洗指示线与缩略图预览槽位（常规流兼容：`SurfaceChrome::panel`，ADR-0126 / #2227）。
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

    // 5. 滑块拇指（外盘 + 强调色内芯，对齐 WinUI 3 Slider 规范）。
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

    // 6. 焦点环与可选时间标签字形。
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

/// 媒体传输控制条状态机。
///
/// 聚合内嵌 [`MediaProgressBarState`] 与播/停、音量/静音、倍速、音轨、循环模式和全屏切换状态。
#[derive(Clone, Debug, PartialEq)]
pub struct MediaTransportControlsState {
    /// 内嵌媒体进度条状态。
    pub progress: MediaProgressBarState,
    /// 当前是否正在播放。
    pub playing: bool,
    /// 当前音量（`0.0..=1.0`）。
    volume: f32,
    /// 静音前保存的音量（用于取消静音恢复）。
    volume_before_mute: f32,
    /// 是否静音。
    muted: bool,
    /// 当前倍速值（例如 `1.0`）。
    playback_rate: f32,
    /// 可选倍速预设列表。
    playback_rates: Vec<f32>,
    /// 当前选中音轨索引。
    audio_track_index: usize,
    /// 可用音轨名称列表。
    audio_tracks: Vec<String>,
    /// 当前循环模式。
    pub repeat_mode: MediaRepeatMode,
    /// 当前是否全屏。
    pub fullscreen: bool,
    /// 快退/快进步进秒数。
    pub step_seconds: f64,
    /// 指针是否正悬停在控制条区域内（用于悬停保活）。
    hovered: bool,
    /// 是否正在拖拽音量滑轨。
    volume_scrubbing: bool,
}

impl Default for MediaTransportControlsState {
    fn default() -> Self {
        Self::new(0.0)
    }
}

impl MediaTransportControlsState {
    /// 使用媒体总时长（秒）创建默认传输控制状态。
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

    /// 切换播放/暂停并返回新状态。
    pub fn toggle_play_pause(&mut self) -> bool {
        self.playing = !self.playing;
        self.playing
    }

    /// 后退一个步进单位，返回新播放位置（秒）。
    pub fn step_backward(&mut self) -> f64 {
        let delta = -self.step_seconds.abs();
        self.progress.step_seconds(delta)
    }

    /// 前进一个步进单位，返回新播放位置（秒）。
    pub fn step_forward(&mut self) -> f64 {
        let delta = self.step_seconds.abs();
        self.progress.step_seconds(delta)
    }

    /// 返回当前有效音量（静音时返回 `0.0`）。
    #[must_use]
    pub const fn effective_volume(&self) -> f32 {
        if self.muted { 0.0 } else { self.volume }
    }

    /// 返回音量设置值（`0.0..=1.0`）。
    #[must_use]
    pub const fn volume(&self) -> f32 {
        self.volume
    }

    /// 是否处于静音状态。
    #[must_use]
    pub const fn is_muted(&self) -> bool {
        self.muted
    }

    /// 设置音量（自动夹紧至 `0.0..=1.0`；非零音量自动解除静音）。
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

    /// 切换静音状态；取消静音时恢复静音前音量。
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

    /// 返回当前播放倍速。
    #[must_use]
    pub const fn playback_rate(&self) -> f32 {
        self.playback_rate
    }

    /// 设置当前播放倍速（仅接受正有限值）。
    pub fn set_playback_rate(&mut self, rate: f32) {
        if rate.is_finite() && rate > 0.0 {
            self.playback_rate = rate;
        }
    }

    /// 替换倍速预设表（过滤非正值并去重）。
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

    /// 循环切换到下一档倍速预设并返回新倍速。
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

    /// 格式化当前倍速标签（例如 `"1.25x"` 或 `"1x"`）。
    #[must_use]
    pub fn formatted_playback_rate(&self) -> String {
        if (self.playback_rate - self.playback_rate.round()).abs() < 1e-3 {
            format!("{}x", self.playback_rate.round() as u32)
        } else {
            format!("{:.2}x", self.playback_rate)
        }
    }

    /// 配置可用音轨名称列表。
    pub fn set_audio_tracks(&mut self, tracks: Vec<String>) {
        self.audio_tracks = tracks;
        if self.audio_track_index >= self.audio_tracks.len() {
            self.audio_track_index = 0;
        }
    }

    /// 返回当前选中的音轨索引。
    #[must_use]
    pub const fn audio_track_index(&self) -> usize {
        self.audio_track_index
    }

    /// 返回当前选中的音轨名称（无音轨时返回 `None`）。
    #[must_use]
    pub fn active_audio_track(&self) -> Option<&str> {
        self.audio_tracks
            .get(self.audio_track_index)
            .map(String::as_str)
    }

    /// 切换到下一条音轨并返回新索引。
    pub fn cycle_audio_track(&mut self) -> usize {
        if self.audio_tracks.is_empty() {
            self.audio_track_index = 0;
            return 0;
        }
        self.audio_track_index = (self.audio_track_index + 1) % self.audio_tracks.len();
        self.audio_track_index
    }

    /// 循环切换循环模式并返回新模式。
    pub fn cycle_repeat_mode(&mut self) -> MediaRepeatMode {
        self.repeat_mode = self.repeat_mode.next();
        self.repeat_mode
    }

    /// 切换全屏状态并返回新状态。
    pub fn toggle_fullscreen(&mut self) -> bool {
        self.fullscreen = !self.fullscreen;
        self.fullscreen
    }

    /// 当前指针是否正悬停在控制条上。
    #[must_use]
    pub const fn is_hovered(&self) -> bool {
        self.hovered
    }

    /// 设置指针悬停状态。
    pub fn set_hovered(&mut self, hovered: bool) {
        self.hovered = hovered;
    }

    /// 是否正处于音量滑轨拖拽状态。
    #[must_use]
    pub const fn is_volume_scrubbing(&self) -> bool {
        self.volume_scrubbing
    }

    /// 设置音量滑轨拖拽状态。
    pub fn set_volume_scrubbing(&mut self, scrubbing: bool) {
        self.volume_scrubbing = scrubbing;
    }

    /// 返回当前进度条悬停比例。
    #[must_use]
    pub const fn hover_ratio(&self) -> Option<f32> {
        self.progress.hover_ratio()
    }

    /// 返回当前进度条寻址比例。
    #[must_use]
    pub fn seek_ratio(&self) -> f32 {
        self.progress.seek_ratio()
    }

    /// 返回当前进度条悬停时间（秒）。
    #[must_use]
    pub fn hover_time_seconds(&self) -> Option<f64> {
        self.progress.hover_time_seconds()
    }

    /// 结合描述符的悬停保活配置，判断当前是否应抑制空闲自动隐藏。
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

/// 媒体传输控制条各子部件的计算布局。
#[derive(Clone, Debug, PartialEq)]
pub struct MediaTransportControlsLayout {
    /// 控制条外框矩形。
    pub container: Rect,
    /// 进度条区域。
    pub progress_bar: Rect,
    /// 内嵌波形底轨插槽（仅音频模式且启用波形时为 `Some`）。
    pub waveform_slot: Option<Rect>,
    /// 时间读数区域。
    pub time_label: Rect,
    /// 播放/暂停主按钮。
    pub play_pause: Rect,
    /// 后退步进按钮（紧凑模式下为 `None`）。
    pub step_backward: Option<Rect>,
    /// 前进步进按钮（紧凑模式下为 `None`）。
    pub step_forward: Option<Rect>,
    /// 静音按钮。
    pub volume_toggle: Option<Rect>,
    /// 音量滑轨（紧凑模式下为 `None`）。
    pub volume_slider: Option<Rect>,
    /// 倍速按钮槽（紧凑模式下为 `None`）。
    pub playback_rate: Option<Rect>,
    /// 音轨切换槽（紧凑模式下为 `None`）。
    pub audio_track: Option<Rect>,
    /// 循环模式槽（紧凑模式下为 `None`）。
    pub repeat_mode: Option<Rect>,
    /// 全屏切换槽。
    pub fullscreen: Option<Rect>,
}

/// 媒体传输控制条的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct MediaTransportControlsDesc {
    /// 控制条边界矩形。
    pub rect: Rect,
    /// 能力裁剪模式（视频 / 音频 / 动图）。
    pub mode: MediaTransportMode,
    /// 布局形态（完整双行 / 紧凑单行）。
    pub layout: MediaTransportLayout,
    /// 进度条缓冲比例（`0.0..=1.0`）。
    pub buffered_ratio: f32,
    /// 缩略图预览槽最大包围尺寸。
    pub preview_size: Vec2,
    /// 可选的源媒体宽高（用于 Contain 等比自适应预览浮窗）。
    pub preview_source_size: Option<Vec2>,
    /// 在音频模式下是否显示内嵌波形底轨插槽。
    pub show_waveform: bool,
    /// 可选的归一化波形峰值样本（`0.0..=1.0`）。
    pub waveform_peaks: Vec<f32>,
    /// 是否启用 ± 步进/逐帧按钮。
    pub show_step_buttons: bool,
    /// 是否启用音量/静音控件。
    pub show_volume: bool,
    /// 是否启用倍速按钮槽。
    pub show_playback_rate: bool,
    /// 是否启用音轨选择槽。
    pub show_audio_track: bool,
    /// 是否启用循环模式槽。
    pub show_repeat_mode: bool,
    /// 是否启用全屏切换槽。
    pub show_fullscreen: bool,
    /// 是否启用空闲自动隐藏元数据。
    pub auto_hide_enabled: bool,
    /// 悬停或拖拽擦洗时是否保活（抑制自动隐藏）。
    pub hover_keep_alive: bool,
    /// 自动避让所在层级（默认 [`AvoidanceLayerId::CHROME`]）。
    pub avoidance_layer: AvoidanceLayerId,
    /// 自动避让优先级（数值越大越先落位）。
    pub avoidance_priority: i32,
    /// 自动避让移动角色（默认 [`AvoidanceRole::Fixed`]）。
    pub avoidance_role: AvoidanceRole,
    /// 处于自动隐藏态时是否仍保留避让占位（默认 `true`）。
    pub keeps_footprint_when_hidden: bool,
    /// 可选的避让/预览边界矩形。
    pub avoidance_bounds: Option<Rect>,
    /// 无障碍名称。
    pub label: String,
    /// 绘制深度键。
    pub z: u16,
}

impl MediaTransportControlsDesc {
    /// 创建默认完整双行视频媒体传输控制条描述符。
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

    /// 设置能力裁剪模式（视频 / 音频 / 动图）。
    #[must_use]
    pub const fn with_mode(mut self, mode: MediaTransportMode) -> Self {
        self.mode = mode;
        self
    }

    /// 设置布局形态（完整 / 紧凑）。
    #[must_use]
    pub const fn with_layout(mut self, layout: MediaTransportLayout) -> Self {
        self.layout = layout;
        self
    }

    /// 设置缓冲比例。
    #[must_use]
    pub fn with_buffered_ratio(mut self, ratio: f32) -> Self {
        self.buffered_ratio = if ratio.is_finite() {
            ratio.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self
    }

    /// 设置预览槽尺寸。
    #[must_use]
    pub const fn with_preview_size(mut self, size: Vec2) -> Self {
        self.preview_size = size;
        self
    }

    /// 配置是否显示 ± 步进按钮。
    #[must_use]
    pub const fn with_step_buttons(mut self, show: bool) -> Self {
        self.show_step_buttons = show;
        self
    }

    /// 配置是否显示音量与静音控件。
    #[must_use]
    pub const fn with_volume(mut self, show: bool) -> Self {
        self.show_volume = show;
        self
    }

    /// 配置是否显示倍速按钮槽。
    #[must_use]
    pub const fn with_playback_rate(mut self, show: bool) -> Self {
        self.show_playback_rate = show;
        self
    }

    /// 配置是否显示音轨选择槽。
    #[must_use]
    pub const fn with_audio_track(mut self, show: bool) -> Self {
        self.show_audio_track = show;
        self
    }

    /// 配置是否显示循环模式槽。
    #[must_use]
    pub const fn with_repeat_mode(mut self, show: bool) -> Self {
        self.show_repeat_mode = show;
        self
    }

    /// 配置是否显示全屏切换槽。
    #[must_use]
    pub const fn with_fullscreen(mut self, show: bool) -> Self {
        self.show_fullscreen = show;
        self
    }

    /// 设置无障碍名称。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 设置绘制深度键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 设置源媒体尺寸以启用动态 Contain 等比预览浮窗。
    #[must_use]
    pub const fn with_preview_source_size(mut self, source_size: Vec2) -> Self {
        self.preview_source_size = Some(source_size);
        self
    }

    /// 设置源媒体宽高比以启用动态 Contain 等比预览浮窗。
    #[must_use]
    pub fn with_preview_aspect_ratio(mut self, aspect_ratio: f32) -> Self {
        if aspect_ratio.is_finite() && aspect_ratio > 0.0 {
            self.preview_source_size = Some(Vec2::new(aspect_ratio, 1.0));
        }
        self
    }

    /// 配置音频模式下是否显示内嵌波形底轨插槽。
    #[must_use]
    pub const fn with_waveform(mut self, show: bool) -> Self {
        self.show_waveform = show;
        self
    }

    /// 设置内嵌波形底轨插槽的归一化峰值样本。
    #[must_use]
    pub fn with_waveform_peaks(mut self, peaks: Vec<f32>) -> Self {
        self.waveform_peaks = peaks;
        self
    }

    /// 配置是否启用空闲自动隐藏。
    #[must_use]
    pub const fn with_auto_hide_enabled(mut self, enabled: bool) -> Self {
        self.auto_hide_enabled = enabled;
        self
    }

    /// 配置悬停/擦洗时是否保活。
    #[must_use]
    pub const fn with_hover_keep_alive(mut self, keep_alive: bool) -> Self {
        self.hover_keep_alive = keep_alive;
        self
    }

    /// 配置自动避让层。
    #[must_use]
    pub const fn with_avoidance_layer(mut self, layer: AvoidanceLayerId) -> Self {
        self.avoidance_layer = layer;
        self
    }

    /// 配置自动避让优先级。
    #[must_use]
    pub const fn with_avoidance_priority(mut self, priority: i32) -> Self {
        self.avoidance_priority = priority;
        self
    }

    /// 配置自动避让角色。
    #[must_use]
    pub const fn with_avoidance_role(mut self, role: AvoidanceRole) -> Self {
        self.avoidance_role = role;
        self
    }

    /// 配置自动隐藏时是否保留避让占位。
    #[must_use]
    pub const fn with_keeps_footprint_when_hidden(mut self, keep: bool) -> Self {
        self.keeps_footprint_when_hidden = keep;
        self
    }

    /// 配置避让与预览夹紧边界。
    #[must_use]
    pub const fn with_avoidance_bounds(mut self, bounds: Rect) -> Self {
        self.avoidance_bounds = Some(bounds);
        self
    }

    /// 当前能力模式下是否显示逐帧/步进按钮。
    #[must_use]
    pub const fn effective_step_buttons(&self) -> bool {
        self.show_step_buttons && !matches!(self.mode, MediaTransportMode::Audio)
    }

    /// 当前能力模式下是否显示音量与静音控件。
    #[must_use]
    pub const fn effective_volume(&self) -> bool {
        self.show_volume && !matches!(self.mode, MediaTransportMode::AnimatedImage)
    }

    /// 当前能力模式下是否显示倍速按钮。
    #[must_use]
    pub const fn effective_playback_rate(&self) -> bool {
        self.show_playback_rate
    }

    /// 当前能力模式下是否显示音轨切换按钮。
    #[must_use]
    pub const fn effective_audio_track(&self) -> bool {
        self.show_audio_track && matches!(self.mode, MediaTransportMode::Video)
    }

    /// 当前能力模式下是否显示循环模式按钮。
    #[must_use]
    pub const fn effective_repeat_mode(&self) -> bool {
        self.show_repeat_mode
    }

    /// 当前能力模式下是否显示全屏按钮。
    #[must_use]
    pub const fn effective_fullscreen(&self) -> bool {
        self.show_fullscreen
    }

    /// 当前能力模式下是否显示视频抽帧悬停预览浮窗。
    #[must_use]
    pub const fn effective_preview_popup(&self) -> bool {
        matches!(self.mode, MediaTransportMode::Video)
    }

    /// 当前能力模式下是否启用内嵌波形底轨插槽。
    #[must_use]
    pub const fn effective_waveform(&self) -> bool {
        self.show_waveform && matches!(self.mode, MediaTransportMode::Audio)
    }

    /// 构造用于分层避让求解器的 [`AvoidanceItem`] 描述。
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

    /// 根据当前布局形态与可见槽位配置计算所有子部件的几何矩形。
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

        // 中央主传输区：后退步进 + 播/停 + 前进步进。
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

        // 左侧音量区：静音按钮 + 音量滑轨。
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

        // 右侧扩展槽：从右向左依次排布 全屏、循环、音轨、倍速。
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

/// 发射 WinUI 3 媒体传输控制条（容器表面、内嵌进度条、主/副操作槽与多部件命中/无障碍树）。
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

    // 1. 控制条悬浮表面背景统一经由 `SurfaceChrome::panel` 解析（8dp 圆角、0 外扩投影，兼容常规流 `< PORTAL_Z_BASE`）。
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

    // 2. 内嵌增强媒体进度条。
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

    // 3. 播/停主按钮（强调色圆角按钮 + 矢量播放/暂停符号）。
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

    // 4. ± 步进按钮。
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

    // 5. 静音按钮与音量滑轨。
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

    // 6. 时间读数交互区域（点击翻转正/倒计时）。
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

    // 7. 扩展槽：倍速、音轨、循环、全屏。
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

    // 8. 焦点环与调用方塑形的文字字形（如时间读数与倍速文本）。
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
        // 双竖条暂停图标。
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
        // 播放三角形轮廓。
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

        // 点击寻址至 25%。
        let pos = state.seek_to_x(70.0, track);
        assert!((pos - 25.0).abs() < 1e-4);
        assert!((state.display_ratio() - 0.25).abs() < 1e-4);

        // 悬停预览比例与缩略图槽位夹紧测试。
        let left_ratio = state.update_hover(24.0, track);
        assert!((left_ratio - 0.02).abs() < 1e-4);
        let clamped_left = state
            .thumbnail_preview_rect(track, preview_size, viewport)
            .expect("preview rect present while hovering");
        assert_eq!(clamped_left.origin.x, viewport.origin.x);
        assert_eq!(clamped_left.max().y + MEDIA_PREVIEW_GAP, track.origin.y);

        // 开始拖拽擦洗并验证未提交前不覆盖 position_seconds。
        let preview_sec = state.begin_scrub(120.0, track);
        assert!(state.is_scrubbing());
        assert!((preview_sec - 50.0).abs() < 1e-4);
        assert!((state.position_seconds() - 25.0).abs() < 1e-4);
        assert!((state.display_seconds() - 50.0).abs() < 1e-4);

        // 拖拽至 75% 并结束提交。
        let updated = state.update_scrub(170.0, track);
        assert!((updated - 75.0).abs() < 1e-4);
        let committed = state.end_scrub();
        assert!(!state.is_scrubbing());
        assert!((committed - 75.0).abs() < 1e-4);
        assert!((state.position_seconds() - 75.0).abs() < 1e-4);

        // 正/倒计时翻转与格式切换。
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
        // 轨道 + 缓冲 + 进度 + 悬停线 + 拇指外盘 + 拇指内芯 = 6 个图元，缩略图预览外框经 `SurfaceChrome::panel` 发射。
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

        // 静音与音量恢复。
        state.set_volume(0.65);
        assert!(state.toggle_mute());
        assert_eq!(state.effective_volume(), 0.0);
        assert!(!state.toggle_mute());
        assert!((state.effective_volume() - 0.65).abs() < 1e-4);

        // 倍速、音轨与循环切换。
        assert!((state.cycle_playback_rate() - 1.25).abs() < 1e-4);
        assert_eq!(state.formatted_playback_rate(), "1.25x");
        assert_eq!(state.cycle_audio_track(), 1);
        assert_eq!(state.active_audio_track(), Some("Japanese"));
        assert_eq!(state.cycle_repeat_mode(), MediaRepeatMode::All);
        assert!(state.toggle_fullscreen());

        // 完整双行布局：包含全部步进、音量滑轨与右侧扩展槽。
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

        // 紧凑单行布局：隐藏步进、音量滑轨与倍速/音轨/循环槽，保留主控与进度条。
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
