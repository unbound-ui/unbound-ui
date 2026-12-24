//! 滑块控件：轨道、已填充部分与滑块拇指。
//!
//! 滑块是唯一具有*连续*值的控件，因此也是唯一需要将指针位置映射为数值的控件。
//! 该映射仅存在于 [`value_from_pointer`]：应用请求数值，控件负责绘制。
//!
//!

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 默认轨道高度。
pub const SLIDER_TRACK: f32 = 4.0;

/// 默认滑块拇指尺寸。对齐 WinUI `SliderHorizontalThumbWidth/Height = 20`。
pub const SLIDER_THUMB: f32 = 20.0;

/// 拇指内圆点直径。对齐 WinUI `SliderThumbBackground` 内圈 12px。
pub const SLIDER_THUMB_DOT: f32 = 10.0;

/// 非空标签滑块的顶部标签与间距预留高度（顶部 16px 标签区 + 4px 间距）。
pub const SLIDER_LABEL_AREA_HEIGHT: f32 = 20.0;

/// 非空标签滑块的默认固有高度（顶部 16px 标签区 + 4px 间距 + 底部 24px 轨道与拇指区）。
pub const SLIDER_LABELED_HEIGHT: f32 = 44.0;

/// 滑块默认主轴长度（水平默认宽度 / 垂直默认轨道高度，ADR-0142）。
pub const SLIDER_DEFAULT_LENGTH: f32 = 160.0;

/// 启用双区防重叠轨道偏移的最小容器高度阈值。
const SLIDER_LABELED_MIN_HEIGHT: f32 = 40.0;

/// 滑块拇指外盘描边与抗锯齿出血预留（像素），与 `thumb_size * 0.5` 共同构成轨道两端安全内缩。
const SLIDER_THUMB_BLEED: f32 = 1.0;

/// 滑块的运行方向。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Orientation {
    /// 轨道从左到右。
    #[default]
    Horizontal,
    /// 轨道从下到上。
    Vertical,
}

/// 滑块方向公开类型别名。
pub type SliderOrientation = Orientation;

/// 滑块可识别的按键。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SliderKey {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
}

/// 滑块绘制所用的颜色槽位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SliderTokens {
    /// 滑块背后的轨道。
    pub track: Token,
    /// 轨道的已填充部分。
    pub fill: Token,
    /// 指针悬停在滑块上时的已填充部分。
    ///
    /// 滑块必须在被抓取前就响应指针，否则在开始拖拽前轨道看起来毫无反应。
    /// 状态仅改变填充解析到的颜色槽位，因此悬停只是修补单个图元，而非新建图元。
    pub fill_hover: Token,
    /// 拖拽滑块时的已填充部分。
    pub fill_pressed: Token,
    /// 滑块拇指。
    pub thumb: Token,
    /// 滑块拇指边框。
    pub thumb_border: Token,
    /// 禁用滑块的轨道。
    pub track_disabled: Token,
    /// 禁用滑块的已填充部分。
    pub fill_disabled: Token,
    /// 禁用滑块的拇指。
    pub thumb_disabled: Token,
    /// 禁用拇指的边框。
    pub thumb_border_disabled: Token,
    /// 标签。
    pub label: Token,
    /// 禁用滑块的标签。
    pub label_disabled: Token,
    /// 键盘焦点环。
    pub focus_ring: Token,
}

impl SliderTokens {
    /// 标准配色集。
    #[must_use]
    pub fn standard() -> Self {
        Self {
            track: Token::CONTROL_TRACK,
            fill: Token::PRIMARY,
            fill_hover: Token::PRIMARY_HOVER,
            fill_pressed: Token::PRIMARY_PRESSED,
            // WinUI 的滑块拇指内圆是强调色，而不是纯白：
            // 浅色 `#005FB8` / 深色 `#60CDFF`，与轨道填充同源。
            thumb: Token::PRIMARY,
            thumb_border: Token::OUTLINE,
            track_disabled: Token::SLIDER_TRACK_DISABLED,
            fill_disabled: Token::SLIDER_FILL_DISABLED,
            thumb_disabled: Token::SLIDER_THUMB_DISABLED,
            thumb_border_disabled: Token::CONTROL_DISABLED_BORDER,
            label: Token::TEXT_SECONDARY,
            label_disabled: Token::TEXT_DISABLED,
            focus_ring: Token::FOCUS_RING,
        }
    }
}

/// 滑块的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct SliderDesc {
    /// 滑块占用的行矩形。
    pub rect: Rect,
    /// 视觉标签（同时作为未指定 `accessible_name` 时的无障碍名称回退）。
    pub label: String,
    /// 显式无障碍名称（当行内已有外部标题且视觉 `label` 留空时保留无障碍语义）。
    pub accessible_name: Option<String>,
    /// 当前数值。
    pub value: f32,
    /// 最小值。
    pub min: f32,
    /// 最大值。
    pub max: f32,
    /// 步长；0 表示连续滑动。
    pub step: f32,
    /// 轨道高度（垂直模式下为轨道宽度）。
    pub track_height: f32,
    /// 滑块拇指尺寸。
    pub thumb_size: f32,
    /// 轨道是水平还是垂直排列。
    pub orientation: Orientation,
    /// 双滑块区间的下限值（若有）。
    pub range_start: Option<f32>,
    /// 是否在每个步进位置绘制刻度。
    pub show_ticks: bool,
    /// 数值提示气泡是否跟随拇指。
    pub show_value_tooltip: bool,
    /// 磁吸刻度点列表（非空时拖拽或设值在 `snap_tolerance` 范围内自动吸附）。
    pub snap_points: Vec<f32>,
    /// 磁吸吸附容差。
    pub snap_tolerance: f32,
    /// 绘制顺序键。
    pub z: u16,
}

impl SliderDesc {
    /// 使用默认尺寸创建的滑块。
    #[must_use]
    pub fn new(rect: Rect, label: impl Into<String>, value: f32, min: f32, max: f32) -> Self {
        let safe_min = if min.is_finite() { min } else { 0.0 };
        let safe_max = if max.is_finite() { max } else { safe_min };
        let lo = safe_min.min(safe_max);
        let hi = safe_min.max(safe_max);
        let safe_value = if value.is_finite() {
            value.clamp(lo, hi)
        } else {
            lo
        };
        let span = (f64::from(hi) - f64::from(lo)).abs();
        let snap_tolerance = (span * 0.03).min(f64::from(f32::MAX)) as f32;
        Self {
            rect,
            label: label.into(),
            accessible_name: None,
            value: safe_value,
            min: safe_min,
            max: safe_max,
            step: 0.0,
            track_height: SLIDER_TRACK,
            thumb_size: SLIDER_THUMB,
            orientation: Orientation::Horizontal,
            range_start: None,
            show_ticks: false,
            show_value_tooltip: false,
            snap_points: Vec::new(),
            snap_tolerance,
            z: 700,
        }
    }

    /// 创建无 Rect 垂直滑块（底部对应 `min`，顶部对应 `max`）。
    #[must_use]
    pub fn vertical(value: f32, min: f32, max: f32) -> Self {
        Self::new(Rect::ZERO, "", value, min, max).with_orientation(Orientation::Vertical)
    }

    /// 创建无 Rect 水平滑块（左侧对应 `min`，右侧对应 `max`）。
    #[must_use]
    pub fn horizontal(value: f32, min: f32, max: f32) -> Self {
        Self::new(Rect::ZERO, "", value, min, max).with_orientation(Orientation::Horizontal)
    }

    /// 设置显式无障碍名称（视觉标签留空时仍向无障碍树暴露语义名称）。
    #[must_use]
    pub fn with_accessible_name(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        self.accessible_name = (!name.is_empty()).then_some(name);
        self
    }

    /// 返回生效的无障碍名称（优先 `accessible_name`，次选 `label`）。
    #[must_use]
    pub fn effective_accessible_name(&self) -> &str {
        if let Some(name) = self.accessible_name.as_deref()
            && !name.is_empty()
        {
            return name;
        }
        &self.label
    }

    /// 设置步长。
    #[must_use]
    pub fn with_step(mut self, step: f32) -> Self {
        self.step = step;
        self
    }

    /// 设置排列方向。
    #[must_use]
    pub fn with_orientation(mut self, orientation: Orientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// 添加第二个下限滑块拇指。
    #[must_use]
    pub fn with_range_start(mut self, range_start: f32) -> Self {
        self.range_start = Some(range_start);
        self
    }

    /// 在每个步进位置绘制刻度。
    #[must_use]
    pub fn with_ticks(mut self, show_ticks: bool) -> Self {
        self.show_ticks = show_ticks;
        self
    }

    /// 启用数值提示气泡。
    #[must_use]
    pub fn with_value_tooltip(mut self, show_value_tooltip: bool) -> Self {
        self.show_value_tooltip = show_value_tooltip;
        self
    }

    /// 配置磁吸刻度点并自动开启刻度显示。
    #[must_use]
    pub fn with_snap_points(mut self, snap_points: Vec<f32>) -> Self {
        self.show_ticks = !snap_points.is_empty() || self.show_ticks;
        self.snap_points = snap_points;
        self
    }

    /// 设置磁吸吸附容差。
    #[must_use]
    pub fn with_snap_tolerance(mut self, tolerance: f32) -> Self {
        self.snap_tolerance = if tolerance.is_finite() {
            tolerance.max(0.0)
        } else {
            0.0
        };
        self
    }

    /// 对输入值应用磁吸刻度吸附计算。
    #[must_use]
    pub fn snap_value(&self, raw: f32) -> f32 {
        let (lo, hi) = self.finite_bounds();
        let clamped = if raw.is_finite() {
            raw.clamp(lo, hi)
        } else {
            lo
        };
        let tol = if self.snap_tolerance.is_finite() {
            self.snap_tolerance.max(0.0)
        } else {
            0.0
        };
        for &pt in &self.snap_points {
            if pt.is_finite() && (clamped - pt).abs() <= tol {
                return pt.clamp(lo, hi);
            }
        }
        clamped
    }

    /// 返回经非有限值清洗后的合法区间 `(lo, hi)`（保证 `lo <= hi` 且均有限）。
    fn finite_bounds(&self) -> (f32, f32) {
        let a = if self.min.is_finite() { self.min } else { 0.0 };
        let b = if self.max.is_finite() { self.max } else { a };
        (a.min(b), a.max(b))
    }

    /// 将数值归一化到 `[0, 1]`。
    #[must_use]
    pub fn ratio_of(&self, value: f32) -> f32 {
        if !value.is_finite() || !self.min.is_finite() || !self.max.is_finite() {
            return 0.0;
        }
        let span = f64::from(self.max) - f64::from(self.min);
        if !span.is_finite() || span.abs() < f64::from(f32::EPSILON) {
            0.0
        } else {
            (((f64::from(value) - f64::from(self.min)) / span).clamp(0.0, 1.0)) as f32
        }
    }

    /// 归一化到 `[0, 1]` 的当前值。
    #[must_use]
    pub fn ratio(&self) -> f32 {
        self.ratio_of(self.value)
    }

    /// 双滑块区间的下限值，夹紧至 `[min, value]`。
    #[must_use]
    pub fn range_start_ratio(&self) -> Option<f32> {
        self.range_start
            .map(|start| self.ratio_of(start.min(self.value)))
    }

    /// 在行内居中的轨道矩形。
    ///
    /// 轨道主轴两端各安全内缩 `thumb_size * 0.5 + 1.0`（含 1px 描边与抗锯齿出血），
    /// 确保 `0%`–`100%` 的完整拇指始终落在 `self.rect` 内；窄容器下有效长度以 `0.0` 保底。
    /// 当 `label` 非空且容器高度不低于 `40.0` 时，将水平轨道垂直居中于底部轨道区
    /// （`y + 20.0 + (height - 20.0) * 0.5`），并对中心 Y 施加底边上限钳制，
    /// 避免顶部 12px 标签与 20px 拇指重叠且确保拇指不向下溢出容器底边；
    /// 空标签或紧凑高度保持原有居中逻辑向后兼容。
    #[must_use]
    pub fn track_rect(&self) -> Rect {
        let end_inset = (self.thumb_size * 0.5 + SLIDER_THUMB_BLEED).max(0.0);
        match self.orientation {
            Orientation::Horizontal => {
                let center_y =
                    if !self.label.is_empty() && self.rect.size.y >= SLIDER_LABELED_MIN_HEIGHT {
                        let raw_center_y = self.rect.origin.y
                            + SLIDER_LABEL_AREA_HEIGHT
                            + (self.rect.size.y - SLIDER_LABEL_AREA_HEIGHT) * 0.5;
                        let max_center_y =
                            self.rect.origin.y + self.rect.size.y - self.thumb_size * 0.5;
                        raw_center_y.min(max_center_y)
                    } else {
                        self.rect.origin.y + self.rect.size.y * 0.5
                    };
                let avail_w = self.rect.size.x.max(0.0);
                let inset_x = end_inset.min(avail_w * 0.5);
                let track_w = (avail_w - end_inset * 2.0).max(0.0);
                Rect::new(
                    self.rect.origin.x + inset_x,
                    center_y - self.track_height * 0.5,
                    track_w,
                    self.track_height,
                )
            }
            Orientation::Vertical => {
                // 非空标签垂直滑块在顶部预留 `SLIDER_LABEL_AREA_HEIGHT`，避免标签文本与垂直轨道重叠。
                let top_inset =
                    if !self.label.is_empty() && self.rect.size.y > SLIDER_LABEL_AREA_HEIGHT {
                        SLIDER_LABEL_AREA_HEIGHT
                    } else {
                        0.0
                    };
                let avail_h = (self.rect.size.y - top_inset).max(0.0);
                let inset_y = end_inset.min(avail_h * 0.5);
                let track_h = (avail_h - end_inset * 2.0).max(0.0);
                Rect::new(
                    self.rect.origin.x + self.rect.size.x * 0.5 - self.track_height * 0.5,
                    self.rect.origin.y + top_inset + inset_y,
                    self.track_height,
                    track_h,
                )
            }
        }
    }

    /// 轨道的已填充部分矩形。
    ///
    /// 存在区间起点时填充跨越两个拇指；否则从轨道起点延伸到当前值。
    #[must_use]
    pub fn fill_rect(&self) -> Rect {
        let track = self.track_rect();
        let high = self.ratio();
        let low = self
            .range_start_ratio()
            .map_or(0.0, |start| start.min(high));
        match self.orientation {
            Orientation::Horizontal => Rect::new(
                track.origin.x + track.size.x * low,
                track.origin.y,
                track.size.x * (high - low),
                track.size.y,
            ),
            Orientation::Vertical => Rect::new(
                track.origin.x,
                track.origin.y + track.size.y * (1.0 - high),
                track.size.x,
                track.size.y * (high - low),
            ),
        }
    }

    /// 在 `ratio` 比例位置处的拇指矩形。
    #[must_use]
    pub fn thumb_rect_at(&self, ratio: f32) -> Rect {
        let track = self.track_rect();
        let half = self.thumb_size * 0.5;
        match self.orientation {
            Orientation::Horizontal => Rect::new(
                track.origin.x + track.size.x * ratio - half,
                track.origin.y + track.size.y * 0.5 - half,
                self.thumb_size,
                self.thumb_size,
            ),
            Orientation::Vertical => Rect::new(
                track.origin.x + track.size.x * 0.5 - half,
                track.origin.y + track.size.y * (1.0 - ratio) - half,
                self.thumb_size,
                self.thumb_size,
            ),
        }
    }

    /// 当前拇指矩形。
    #[must_use]
    pub fn thumb_rect(&self) -> Rect {
        self.thumb_rect_at(self.ratio())
    }

    /// 双滑块区间的下限拇指矩形。
    #[must_use]
    pub fn range_start_thumb_rect(&self) -> Option<Rect> {
        self.range_start_ratio()
            .map(|ratio| self.thumb_rect_at(ratio))
    }

    /// 刻度标记所处的归一化比例列表。
    ///
    /// 步进滑块在每个步进处绘制刻度（上限 64 个）；连续滑块在四分位点绘制刻度。
    #[must_use]
    pub fn tick_ratios(&self) -> Vec<f32> {
        if !self.min.is_finite() || !self.max.is_finite() {
            return Vec::new();
        }
        let span = (f64::from(self.max) - f64::from(self.min)).abs();
        if !span.is_finite() || span < f64::from(f32::EPSILON) {
            return Vec::new();
        }
        if !self.snap_points.is_empty() {
            return self
                .snap_points
                .iter()
                .filter(|pt| pt.is_finite())
                .map(|&pt| self.ratio_of(pt))
                .collect();
        }
        if self.step.is_finite() && self.step > 0.0 {
            let count_f = (span / f64::from(self.step)).round();
            if count_f.is_finite() && (1.0..=64.0).contains(&count_f) {
                let count = count_f as usize;
                return (0..=count)
                    .map(|index| index as f32 / count as f32)
                    .collect();
            }
        }
        vec![0.25, 0.5, 0.75]
    }

    /// `ratio` 位置处的单个刻度矩形。
    #[must_use]
    pub fn tick_rect(&self, ratio: f32) -> Rect {
        let track = self.track_rect();
        match self.orientation {
            Orientation::Horizontal => Rect::new(
                track.origin.x + track.size.x * ratio - 1.0,
                track.origin.y + track.size.y * 0.5 - 4.0,
                2.0,
                8.0,
            ),
            Orientation::Vertical => Rect::new(
                track.origin.x + track.size.x * 0.5 - 4.0,
                track.origin.y + track.size.y * (1.0 - ratio) - 1.0,
                8.0,
                2.0,
            ),
        }
    }

    /// 拇指上方（或侧方）的提示气泡矩形。
    #[must_use]
    pub fn tooltip_rect(&self) -> Rect {
        let thumb = self.thumb_rect();
        match self.orientation {
            Orientation::Horizontal => Rect::new(
                thumb.origin.x + thumb.size.x * 0.5 - 20.0,
                thumb.origin.y - 26.0,
                40.0,
                20.0,
            ),
            Orientation::Vertical => Rect::new(
                thumb.max().x + 8.0,
                thumb.origin.y + thumb.size.y * 0.5 - 10.0,
                40.0,
                20.0,
            ),
        }
    }
}

/// 指针位置对应的数值。
///
/// 指针被夹紧到轨道范围，原始值按步长吸附（若设置了步长），最终结果夹紧到 `[min, max]`。
/// 步长*相对于 `min`* 应用，因此从 `10` 开始、步长 `0.5` 会产生 `10.0, 10.5, 11.0 …` 而不会漂移。
#[must_use]
pub fn value_from_pointer(pointer: Vec2, desc: &SliderDesc) -> f32 {
    let (lo, hi) = desc.finite_bounds();
    if !desc.min.is_finite() || !desc.max.is_finite() {
        return lo;
    }
    let track = desc.track_rect();
    let ratio = match desc.orientation {
        Orientation::Horizontal => {
            if !pointer.x.is_finite()
                || !track.origin.x.is_finite()
                || !track.size.x.is_finite()
                || track.size.x.abs() < f32::EPSILON
            {
                0.0
            } else {
                ((pointer.x - track.origin.x) / track.size.x).clamp(0.0, 1.0)
            }
        }
        Orientation::Vertical => {
            if !pointer.y.is_finite()
                || !track.origin.y.is_finite()
                || !track.size.y.is_finite()
                || track.size.y.abs() < f32::EPSILON
            {
                0.0
            } else {
                (1.0 - (pointer.y - track.origin.y) / track.size.y).clamp(0.0, 1.0)
            }
        }
    };
    let raw = (f64::from(desc.min) + f64::from(ratio) * (f64::from(desc.max) - f64::from(desc.min)))
        .clamp(f64::from(lo), f64::from(hi)) as f32;
    let stepped = if desc.step.is_finite() && desc.step > 0.0 {
        let step_f = f64::from(desc.step);
        let min_f = f64::from(desc.min);
        (((f64::from(raw) - min_f) / step_f).round() * step_f + min_f)
            .clamp(f64::from(lo), f64::from(hi)) as f32
    } else {
        raw
    };
    desc.snap_value(stepped)
}

/// 单次键盘事件将滑块移动到的目标值。
///
/// Left/Down 减小，Right/Up 增大，PageUp/PageDown 移动十个步长，Home/End 跳至两端。
/// 连续滑块每次移动总跨度的 1%。
#[must_use]
pub fn reduce_slider_key(desc: &SliderDesc, key: SliderKey) -> f32 {
    let (lo, hi) = desc.finite_bounds();
    let current = if desc.value.is_finite() {
        desc.value.clamp(lo, hi)
    } else {
        lo
    };
    let span = (f64::from(hi) - f64::from(lo)).abs();
    let step = if desc.step.is_finite() && desc.step > 0.0 {
        f64::from(desc.step)
    } else {
        span * 0.01
    };
    let value = match key {
        SliderKey::Left | SliderKey::Down => f64::from(current) - step,
        SliderKey::Right | SliderKey::Up => f64::from(current) + step,
        SliderKey::PageDown => f64::from(current) - step * 10.0,
        SliderKey::PageUp => f64::from(current) + step * 10.0,
        SliderKey::Home => f64::from(lo),
        SliderKey::End => f64::from(hi),
    };
    if value.is_finite() {
        value.clamp(f64::from(lo), f64::from(hi)) as f32
    } else {
        current
    }
}

/// 滑块当前是否处于拖拽状态。
///
/// 路由器在按下时会捕获指针，因此即使指针离开轨道返回值仍保持为 true——与原生滑块一致。
#[must_use]
pub fn is_dragging(router: &unbound_input::Router, node: u64) -> bool {
    router.pointer().pressed() == Some(node)
}

/// 输出滑块：轨道、已填充部分、拇指与焦点环。
#[must_use]
pub fn emit_slider(
    node: u64,
    desc: &SliderDesc,
    state: ControlState,
    label: &[GlyphQuad],
    tokens: SliderTokens,
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(8 + label.len());
    let mut payloads = Vec::with_capacity(label.len());
    let z = desc.z;

    primitives.push(surface(
        desc.track_rect(),
        desc.track_height * 0.5,
        if state.disabled {
            tokens.track_disabled
        } else {
            tokens.track
        },
        z,
    )
    .with_corner_exempt());
    primitives.push(surface(
        desc.fill_rect(),
        desc.track_height * 0.5,
        fill_slot(state, tokens),
        z,
    )
    .with_corner_exempt());

    if desc.show_ticks {
        for ratio in desc.tick_ratios() {
            primitives.push(surface(
                desc.tick_rect(ratio),
                1.0,
                if state.disabled {
                    tokens.label_disabled
                } else {
                    tokens.label
                },
                z,
            ));
        }
    }

    let thumb_fill = if state.disabled {
        tokens.thumb_disabled
    } else {
        tokens.thumb
    };

    // WinUI 的滑块拇指是「20px 外盘 + 12px 强调色内圆点」：
    // 参考截图中外盘浅色纯白、深色 #454545，内圆点大小为 12px。
    // 旧实现把整个 18px 圆用强调色填满，既不透明也没有白色底盘。
    let thumb_border = if state.disabled {
        tokens.thumb_border_disabled
    } else {
        tokens.thumb_border
    };
    let thumb = desc.thumb_rect();
    primitives.push(
        outlined(
            thumb,
            desc.thumb_size * 0.5,
            Token::SLIDER_THUMB_DISK,
            thumb_border,
            1.0,
            0.0,
            z,
        )
        .with_corner_exempt(),
    );
    let dot = Rect::new(
        thumb.origin.x + (thumb.size.x - SLIDER_THUMB_DOT) * 0.5,
        thumb.origin.y + (thumb.size.y - SLIDER_THUMB_DOT) * 0.5,
        SLIDER_THUMB_DOT,
        SLIDER_THUMB_DOT,
    );
    primitives.push(surface(dot, SLIDER_THUMB_DOT * 0.5, thumb_fill, z).with_corner_exempt());

    if let Some(start) = desc.range_start_thumb_rect() {
        primitives.push(
            outlined(
                start,
                desc.thumb_size * 0.5,
                Token::SLIDER_THUMB_DISK,
                thumb_border,
                1.0,
                0.0,
                z,
            )
            .with_corner_exempt(),
        );
        let ring = Rect::new(
            start.origin.x + (start.size.x - SLIDER_THUMB_DOT) * 0.5,
            start.origin.y + (start.size.y - SLIDER_THUMB_DOT) * 0.5,
            SLIDER_THUMB_DOT,
            SLIDER_THUMB_DOT,
        );
        primitives.push(surface(ring, SLIDER_THUMB_DOT * 0.5, thumb_fill, z).with_corner_exempt());
    }

    if desc.show_value_tooltip {
        primitives.push(outlined(
            desc.tooltip_rect(),
            6.0,
            thumb_fill,
            if state.disabled {
                tokens.thumb_border_disabled
            } else {
                tokens.thumb_border
            },
            1.0,
            4.0,
            z,
        ));
    }

    glyphs(
        label,
        if state.disabled {
            tokens.label_disabled
        } else {
            tokens.label
        },
        z,
        &mut primitives,
        &mut payloads,
    );

    // 声明式键盘焦点视觉由统一 Focus Adorner Pass 在顶层绘制双层焦点框。
    //

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), desc.rect)
            .with_shape(Shape::Rounded {
                radii: [desc.thumb_size * 0.5; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let effective = desc.effective_accessible_name();
    let a11y_label = if effective.is_empty() {
        "Slider".to_owned()
    } else {
        effective.to_owned()
    };
    let mut a11y = A11yNode::new(Role::Slider, a11y_label, desc.rect)
        .clickable()
        .disabled(state.disabled)
        .with_value(format!("{}", desc.value))
        .with_numeric_value(f64::from(desc.value))
        .with_numeric_range(
            f64::from(desc.min),
            f64::from(desc.max),
            (desc.step > 0.0).then_some(f64::from(desc.step)),
        );
    a11y.actions.insert(A11yAction::Increment);
    a11y.actions.insert(A11yAction::Decrement);
    a11y.actions.insert(A11yAction::SetValue);

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual: (state.focus_visible && !state.disabled)
            .then(|| crate::FocusVisualSpec::slider(desc.rect, 4.0)),
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }
    out
}

/// 已填充轨道绘制所用的颜色槽位。
fn fill_slot(state: ControlState, tokens: SliderTokens) -> Token {
    if state.disabled {
        return tokens.fill_disabled;
    }
    match state.phase {
        PointerPhase::Idle => tokens.fill,
        PointerPhase::Hovered => tokens.fill_hover,
        PointerPhase::Pressed => tokens.fill_pressed,
    }
}

/// 正在拖拽中的滑块状态。
#[must_use]
pub fn pressed_state(dragging: bool) -> ControlState {
    ControlState {
        phase: if dragging {
            PointerPhase::Pressed
        } else {
            PointerPhase::Idle
        },
        ..ControlState::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> SliderDesc {
        SliderDesc::new(
            Rect::new(0.0, 0.0, 200.0, 32.0),
            "Density",
            50.0,
            0.0,
            100.0,
        )
    }

    #[test]
    fn the_thumb_follows_the_value() {
        let mut desc = desc();
        let inset = desc.thumb_size * 0.5 + SLIDER_THUMB_BLEED;
        assert_eq!(inset, 11.0);
        desc.value = 0.0;
        assert_eq!(desc.thumb_rect().origin.x, 1.0);
        assert!(desc.thumb_rect().origin.x - SLIDER_THUMB_BLEED >= desc.rect.origin.x);
        desc.value = 100.0;
        assert_eq!(desc.thumb_rect().origin.x, 179.0);
        assert!(desc.thumb_rect().max().x + SLIDER_THUMB_BLEED <= desc.rect.max().x);
        desc.value = 50.0;
        assert_eq!(desc.thumb_rect().origin.x, 90.0);
    }

    #[test]
    fn the_pointer_maps_onto_the_value_range() {
        let desc = desc();
        let track = desc.track_rect();
        assert_eq!(value_from_pointer(Vec2::new(0.0, 0.0), &desc), 0.0);
        assert_eq!(
            value_from_pointer(Vec2::new(track.origin.x, 0.0), &desc),
            0.0
        );
        assert_eq!(value_from_pointer(Vec2::new(100.0, 0.0), &desc), 50.0);
        assert_eq!(
            value_from_pointer(Vec2::new(track.max().x, 0.0), &desc),
            100.0
        );
        assert_eq!(value_from_pointer(Vec2::new(200.0, 0.0), &desc), 100.0);
    }

    #[test]
    fn the_pointer_is_clamped_to_the_track() {
        let desc = desc();
        assert_eq!(value_from_pointer(Vec2::new(-500.0, 0.0), &desc), 0.0);
        assert_eq!(value_from_pointer(Vec2::new(500.0, 0.0), &desc), 100.0);
    }

    #[test]
    fn a_step_snaps_relative_to_the_minimum() {
        let desc = SliderDesc::new(Rect::new(0.0, 0.0, 200.0, 32.0), "Size", 0.0, 10.0, 20.0)
            .with_step(0.5);
        let track = desc.track_rect();
        let at_ratio = |ratio: f32| Vec2::new(track.origin.x + track.size.x * ratio, 0.0);
        assert_eq!(value_from_pointer(at_ratio(0.25), &desc), 12.5);
        assert_eq!(value_from_pointer(at_ratio(0.26), &desc), 12.5);
        assert_eq!(value_from_pointer(at_ratio(0.28), &desc), 13.0);
    }

    #[test]
    fn a_stepped_slider_never_leaves_the_range() {
        let desc = SliderDesc::new(Rect::new(0.0, 0.0, 200.0, 32.0), "Size", 0.0, 10.0, 20.0)
            .with_step(3.0);
        let value = value_from_pointer(Vec2::new(200.0, 0.0), &desc);
        assert!(value <= 20.0, "{value} exceeds the upper bound");
        assert!(value >= 10.0);
    }

    #[test]
    fn the_fill_grows_with_the_value() {
        let mut desc = desc();
        let track = desc.track_rect();
        desc.value = 25.0;
        assert_eq!(desc.fill_rect().origin.x, track.origin.x);
        assert_eq!(desc.fill_rect().size.x, track.size.x * 0.25);
        desc.value = 75.0;
        assert_eq!(desc.fill_rect().size.x, track.size.x * 0.75);
    }

    #[test]
    fn the_semantic_node_carries_the_value() {
        let tokens = SliderTokens::standard();
        let output = emit_slider(1, &desc(), ControlState::default(), &[], tokens);
        let a11y = output.a11y.expect("a slider is always reachable");
        assert_eq!(a11y.role, Role::Slider);
        assert_eq!(a11y.value, "50");
    }

    #[test]
    fn a_disabled_slider_leaves_the_hit_set() {
        let tokens = SliderTokens::standard();
        let output = emit_slider(
            1,
            &desc(),
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        assert!(output.hit.is_none());
        assert!(!output.focusable);
    }

    #[test]
    fn a_focused_slider_emits_a_focus_ring() {
        let tokens = SliderTokens::standard();
        let output = emit_slider(
            1,
            &desc(),
            ControlState {
                focused: true,
                focus_visible: true,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        let fv = output
            .focus_visual
            .expect("keyboard-focused slider must emit declarative FocusVisualSpec");
        assert_eq!(fv.margin, crate::FocusVisualMargin::Slider);
        assert_eq!(fv.rect, desc().rect);
    }

    #[test]
    fn labeled_slider_intrinsic_height_and_track_avoid_label_overlap() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = crate::TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        // 非空标签默认固有高度扩展至 44.0，空标签保持 32.0 向后兼容。
        let labeled_zero = SliderDesc::range(0.0, 100.0, 50.0).label("Volume");
        let unlabeled_zero = SliderDesc::range(0.0, 100.0, 50.0).label("");
        assert_eq!(
            crate::UiWidget::intrinsic_size(&labeled_zero, &mut text_ctx).y,
            44.0
        );
        assert_eq!(
            crate::UiWidget::intrinsic_size(&unlabeled_zero, &mut text_ctx).y,
            32.0
        );

        // 非空标签且高度 >= 40.0 时，轨道居中于底部轨道区，轨道与拇指上边界均不侵入顶部 16px 标签区且拇指不溢出底边。
        let labeled = SliderDesc::new(
            Rect::new(10.0, 20.0, 200.0, 44.0),
            "Volume",
            50.0,
            0.0,
            100.0,
        );
        let track = labeled.track_rect();
        let thumb = labeled.thumb_rect();
        let expected_center_y = 20.0 + 20.0 + (44.0 - 20.0) * 0.5;
        assert_eq!(track.origin.y + track.size.y * 0.5, expected_center_y);
        assert!(track.origin.y >= 20.0 + 16.0);
        assert!(thumb.origin.y >= 20.0 + 16.0);
        assert!(thumb.max().y <= 20.0 + 44.0);
        assert_eq!(
            value_from_pointer(Vec2::new(110.0, expected_center_y), &labeled),
            50.0
        );

        // 空标签保持原有居中逻辑。
        let unlabeled = SliderDesc::new(Rect::new(10.0, 20.0, 200.0, 32.0), "", 50.0, 0.0, 100.0);
        let u_track = unlabeled.track_rect();
        assert_eq!(u_track.origin.y + u_track.size.y * 0.5, 20.0 + 16.0);
    }

    #[test]
    fn vertical_slider_intrinsic_size_geometry_pointer_and_keyboard() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = crate::TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        // 1. 固有尺寸：窄高布局，带标签时顶部额外增加标签区高度。
        let v_unlabeled = SliderDesc::vertical(50.0, 0.0, 100.0);
        let v_labeled = SliderDesc::vertical(50.0, 0.0, 100.0).label("Gain");
        assert_eq!(v_unlabeled.orientation, SliderOrientation::Vertical);
        let u_size = crate::UiWidget::intrinsic_size(&v_unlabeled, &mut text_ctx);
        let l_size = crate::UiWidget::intrinsic_size(&v_labeled, &mut text_ctx);
        assert!(u_size.x >= unbound_theme::typography::geometry::INPUT_HEIGHT);
        assert!(u_size.y >= 160.0);
        assert_eq!(l_size.y, 160.0 + SLIDER_LABEL_AREA_HEIGHT);

        // 2. 带标签垂直滑块的轨道顶部避让标签区，并满足两端安全内缩。
        let mut laid_labeled = v_labeled.clone();
        laid_labeled.rect = Rect::new(0.0, 10.0, 32.0, 180.0);
        let labeled_track = laid_labeled.track_rect();
        let inset = laid_labeled.thumb_size * 0.5 + SLIDER_THUMB_BLEED;
        assert_eq!(
            labeled_track.origin.y,
            10.0 + SLIDER_LABEL_AREA_HEIGHT + inset
        );
        assert_eq!(labeled_track.size.y, 160.0 - inset * 2.0);

        // 3. 指针点击与拖拽：底部为 min，顶部为 max。
        let rect = Rect::new(0.0, 0.0, 32.0, 200.0);
        let mut state = crate::UiWidget::initial_state(&v_unlabeled);
        let reduce_ctx = crate::WidgetReduceCtx::default();
        assert!(
            crate::UiWidget::reduce(
                &v_unlabeled,
                &mut state,
                rect,
                &crate::WidgetInputEvent::PointerDown {
                    button: unbound_input::PointerButton::Left,
                    pos: Vec2::new(16.0, 200.0),
                    click_count: 1,
                    shift: false,
                },
                &reduce_ctx,
            )
            .is_consumed()
        );
        assert_eq!(state, 0.0);
        assert!(
            crate::UiWidget::reduce(
                &v_unlabeled,
                &mut state,
                rect,
                &crate::WidgetInputEvent::PointerDrag {
                    pos: Vec2::new(16.0, 0.0),
                },
                &reduce_ctx,
            )
            .is_consumed()
        );
        assert_eq!(state, 100.0);
        assert!(
            crate::UiWidget::reduce(
                &v_unlabeled,
                &mut state,
                rect,
                &crate::WidgetInputEvent::PointerDrag {
                    pos: Vec2::new(16.0, 100.0),
                },
                &reduce_ctx,
            )
            .is_consumed()
        );
        assert_eq!(state, 50.0);

        // 4. 键盘导航：Up/Down/Home/End 通过 `UiWidget::reduce` 更新状态。
        let stepped = SliderDesc::vertical(50.0, 0.0, 100.0).with_step(5.0);
        let mut kstate = 50.0_f32;
        let send_cmd = |state: &mut f32, cmd_id: &'static str| {
            crate::UiWidget::reduce(
                &stepped,
                state,
                rect,
                &crate::WidgetInputEvent::Command {
                    id: unbound_input::commands::CommandId::new(cmd_id),
                    phase: unbound_input::TriggerPhase::Press,
                },
                &reduce_ctx,
            )
            .is_consumed()
        };
        assert!(send_cmd(&mut kstate, unbound_input::commands::builtin_commands::NAV_UP));
        assert_eq!(kstate, 55.0);
        assert!(send_cmd(&mut kstate, unbound_input::commands::builtin_commands::NAV_DOWN));
        assert_eq!(kstate, 50.0);
        assert!(send_cmd(&mut kstate, unbound_input::commands::builtin_commands::NAV_HOME));
        assert_eq!(kstate, 0.0);
        assert!(send_cmd(&mut kstate, unbound_input::commands::builtin_commands::NAV_END));
        assert_eq!(kstate, 100.0);
    }

    #[test]
    fn narrow_container_produces_non_negative_track_and_no_nan() {
        for width in [0.0_f32, 10.0, 21.0, 22.0] {
            let h = SliderDesc::new(Rect::new(5.0, 0.0, width, 32.0), "", 50.0, 0.0, 100.0);
            let track = h.track_rect();
            assert!(track.size.x >= 0.0, "width={width}: negative track width");
            assert!(track.size.x.is_finite());
            assert!(track.origin.x.is_finite());
            assert!(track.origin.x >= h.rect.origin.x);
            assert!(track.max().x <= h.rect.max().x);

            let v = value_from_pointer(Vec2::new(5.0 + width * 0.5, 16.0), &h);
            assert!(v.is_finite(), "width={width}: value_from_pointer is NaN");
            assert!((0.0..=100.0).contains(&v));
            assert!(h.fill_rect().size.x >= 0.0);
            assert!(h.fill_rect().size.x.is_finite());
        }

        for height in [0.0_f32, 10.0, 21.0, 22.0] {
            let v = SliderDesc::new(Rect::new(0.0, 5.0, 32.0, height), "", 50.0, 0.0, 100.0)
                .with_orientation(Orientation::Vertical);
            let track = v.track_rect();
            assert!(track.size.y >= 0.0, "height={height}: negative track height");
            assert!(track.size.y.is_finite());
            assert!(track.origin.y.is_finite());
            assert!(track.origin.y >= v.rect.origin.y);
            assert!(track.max().y <= v.rect.max().y);

            let val = value_from_pointer(Vec2::new(16.0, 5.0 + height * 0.5), &v);
            assert!(val.is_finite(), "height={height}: value_from_pointer is NaN");
            assert!((0.0..=100.0).contains(&val));
            assert!(v.fill_rect().size.y >= 0.0);
            assert!(v.fill_rect().size.y.is_finite());
        }
    }
}
