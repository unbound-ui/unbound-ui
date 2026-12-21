//! 界面缩放浮层胶囊与步进控制器（`ScaleOsd`，ADR-0081）。
//!
//! 提供通用的缩放比例状态机（[`ScaleOsdState`]）与基于 [`OverlaySurface`]（`LayerTier::TopMost`）
//! 和应用内亚克力（[`AcrylicPreset::Transient`]）的横向居中反缩放胶囊发射器（[`emit_scale_osd`]），
//! 用于响应 `Ctrl+滚轮`、`Ctrl+±/0` 等界面缩放交互，并在无障碍树中以 `Live::Polite`
//! 播报当前缩放百分比。

use accesskit::{Live, Role};
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{CursorKind, HitLayer, HitRegion, Shape};
use unbound_math::{Rect, RectAnchor, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::{CANONICAL_SCALE_STEPS, Token};

use unbound_anim::{EnterDelayToken, IconMotionOverride};
use crate::icon_renderer::IconDrawCommand;
use crate::shell::icon_motion_action;
use crate::overlay::{ACRYLIC_OVERLAY_RADIUS, AcrylicPreset, OverlayEntry, OverlayStack};
use crate::primitive::{glyphs as emit_glyphs, surface};
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome, SurfaceOverride, SurfaceStyle};
use crate::{ControlState, OverlaySurface, PointerPhase, WidgetOutput};

/// 默认自动隐藏倒计时（毫秒，对齐 ADR-0081 的 1.6s）。
pub const SCALE_OSD_DEFAULT_TIMEOUT_MS: u32 = 1600;

/// 指针移出胶囊后的短自动隐藏倒计时（毫秒，对齐 ADR-0081 的 0.8s）。
pub const SCALE_OSD_HOVER_LEAVE_TIMEOUT_MS: u32 = 800;

/// 缩放浮层胶囊基准逻辑宽度（OS 逻辑像素）。
pub const SCALE_OSD_WIDTH: f32 = 216.0;

/// 缩放浮层胶囊基准逻辑高度（OS 逻辑像素）。
pub const SCALE_OSD_HEIGHT: f32 = 52.0;

/// 缩放浮层胶囊距视口边缘的默认安全间距（OS 逻辑像素）。
pub const SCALE_OSD_MARGIN: f32 = 16.0;

/// 两侧圆形幽灵 `-` / `+` 按钮的基准直径（OS 逻辑像素）。
pub const SCALE_OSD_BUTTON_DIAMETER: f32 = 36.0;

/// 胶囊左右及上下内边距基准值（OS 逻辑像素）。
pub const SCALE_OSD_PADDING: f32 = 8.0;

/// 两侧圆形按钮与中央百分比区之间的基准间距（OS 逻辑像素）。
pub const SCALE_OSD_INNER_GAP: f32 = 4.0;

/// 中央等宽百分比数字的推荐基准字号（OS 逻辑像素）。
pub const SCALE_OSD_FONT_SIZE: f32 = 20.0;

/// 两侧 `-` / `+` 矢量图标的基准光学尺寸（OS 逻辑像素）。
pub const SCALE_OSD_ICON_SIZE: f32 = 16.0;

/// 胶囊外框极细半透明描边基准宽度（OS 逻辑像素）。
pub const SCALE_OSD_BORDER_WIDTH: f32 = 1.0;

/// 胶囊海拔阴影基准模糊半径（OS 逻辑像素，对齐 `OverlayElevationTier::Island = 20.0dp`）。
pub const SCALE_OSD_SHADOW_BLUR: f32 = OverlayElevationTier::Island.shadow_radius();

/// 缩放浮层外框圆角基准半径（OS 逻辑像素，严格收口为 `8.0dp`）。
pub const SCALE_OSD_OUTER_CORNER_RADIUS: f32 = ACRYLIC_OVERLAY_RADIUS;

/// 缩放浮层内部 `-` / `+` 按钮圆角基准半径（OS 逻辑像素，严格 `8dp / 4dp` 2:1 嵌套）。
pub const SCALE_OSD_BUTTON_CORNER_RADIUS: f32 = 4.0;

/// 中央百分比区悬停圆角底板基准圆角半径（OS 逻辑像素，统一收口为 `4.0dp`）。
pub const SCALE_OSD_RESET_CORNER_RADIUS: f32 = 4.0;

/// 缩放浮层胶囊内部按钮的确定性子节点 ID（缩小按钮）。
#[must_use]
pub const fn scale_osd_zoom_out_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA101
}

/// 缩放浮层胶囊内部按钮的确定性子节点 ID（重置 100% 按钮）。
#[must_use]
pub const fn scale_osd_reset_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA102
}

/// 缩放浮层胶囊内部按钮的确定性子节点 ID（放大按钮）。
#[must_use]
pub const fn scale_osd_zoom_in_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA103
}

/// 界面缩放浮层状态机。
///
/// 维护规范缩放档位、当前缩放比例、可见性倒计时（默认 `1600ms`，移出悬停 `800ms`）、
/// 悬停保活、窗口失焦恢复以及边界禁用状态查询。
#[derive(Clone, Debug, PartialEq)]
pub struct ScaleOsdState {
    scale: f32,
    steps: Vec<f32>,
    visible: bool,
    remaining_ms: u32,
    timeout_ms: u32,
    hover_leave_timeout_ms: u32,
    hovered: bool,
    window_focused: bool,
}

impl Default for ScaleOsdState {
    fn default() -> Self {
        Self::new()
    }
}

impl ScaleOsdState {
    /// 使用规范缩放档位（[`CANONICAL_SCALE_STEPS`]）创建默认状态（100%，初始隐藏）。
    #[must_use]
    pub fn new() -> Self {
        Self {
            scale: 1.0,
            steps: CANONICAL_SCALE_STEPS.to_vec(),
            visible: false,
            remaining_ms: 0,
            timeout_ms: SCALE_OSD_DEFAULT_TIMEOUT_MS,
            hover_leave_timeout_ms: SCALE_OSD_HOVER_LEAVE_TIMEOUT_MS,
            hovered: false,
            window_focused: true,
        }
    }

    /// 替换为自定义缩放档位表（自动过滤非正值并升序去重）。
    #[must_use]
    pub fn with_steps(mut self, steps: Vec<f32>) -> Self {
        let mut clean: Vec<f32> = steps
            .into_iter()
            .filter(|v| v.is_finite() && *v > 0.0)
            .collect();
        clean.sort_by(|a, b| a.total_cmp(b));
        clean.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        if !clean.is_empty() {
            self.steps = clean;
            self.scale = self.snap_to_step(self.scale);
        }
        self
    }

    /// 配置默认自动隐藏超时时间（毫秒，最小钳制为 `100ms`）。
    #[must_use]
    pub fn with_timeout_ms(mut self, timeout_ms: u32) -> Self {
        self.timeout_ms = timeout_ms.max(100);
        self
    }

    /// 配置指针移出悬停后的短自动隐藏倒计时（毫秒，最小钳制为 `100ms`）。
    #[must_use]
    pub fn with_hover_leave_timeout_ms(mut self, timeout_ms: u32) -> Self {
        self.hover_leave_timeout_ms = timeout_ms.max(100);
        self
    }

    /// 当前逻辑缩放比例（例如 `1.0` 表示 100%）。
    #[must_use]
    pub const fn scale(&self) -> f32 {
        self.scale
    }

    /// 当前缩放百分比整数（例如 `125` 表示 125%）。
    #[must_use]
    pub fn percentage(&self) -> u32 {
        (self.scale * 100.0).round().max(1.0) as u32
    }

    /// 格式化为人类可读的百分比文本（例如 `"100%"`）。
    #[must_use]
    pub fn formatted_percentage(&self) -> String {
        format!("{}%", self.percentage())
    }

    /// 返回当前生效的缩放档位表。
    #[must_use]
    pub fn steps(&self) -> &[f32] {
        &self.steps
    }

    /// 浮层当前是否可见。
    #[must_use]
    pub const fn is_visible(&self) -> bool {
        self.visible
    }

    /// 指针是否正悬停在浮层上（悬停期间暂停倒计时）。
    #[must_use]
    pub const fn is_hovered(&self) -> bool {
        self.hovered
    }

    /// 宿主窗口当前是否拥有焦点。
    #[must_use]
    pub const fn is_window_focused(&self) -> bool {
        self.window_focused
    }

    /// 当前剩余的自动隐藏倒计时（毫秒）。
    #[must_use]
    pub const fn remaining_ms(&self) -> u32 {
        self.remaining_ms
    }

    /// 配置的默认自动隐藏超时时间（毫秒）。
    #[must_use]
    pub const fn timeout_ms(&self) -> u32 {
        self.timeout_ms
    }

    /// 配置的指针移出悬停短倒计时（毫秒）。
    #[must_use]
    pub const fn hover_leave_timeout_ms(&self) -> u32 {
        self.hover_leave_timeout_ms
    }

    /// 是否还能继续放大。
    #[must_use]
    pub fn can_zoom_in(&self) -> bool {
        self.current_step_index() + 1 < self.steps.len()
    }

    /// 是否还能继续缩小。
    #[must_use]
    pub fn can_zoom_out(&self) -> bool {
        self.current_step_index() > 0
    }

    /// 是否已到达最小缩放边界（此时缩小 `-` 按钮应置灰禁用）。
    #[must_use]
    pub fn is_at_min_scale(&self) -> bool {
        !self.can_zoom_out()
    }

    /// 是否已到达最大缩放边界（此时放大 `+` 按钮应置灰禁用）。
    #[must_use]
    pub fn is_at_max_scale(&self) -> bool {
        !self.can_zoom_in()
    }

    /// 当前是否允许单击中央数字复位至 `100%`（当前非 `100%` 时返回 `true`）。
    #[must_use]
    pub fn can_reset(&self) -> bool {
        (self.scale - 1.0).abs() > 1e-4
    }

    /// 当前是否已处于默认 `100%` 缩放比例。
    #[must_use]
    pub fn is_default_scale(&self) -> bool {
        !self.can_reset()
    }

    /// 向上步进一档；无论是否到达边界都会唤醒并刷新浮层倒计时。
    ///
    /// 当缩放比例实际发生变化时返回 `true`。
    pub fn zoom_in(&mut self) -> bool {
        let idx = self.current_step_index();
        let next_idx = (idx + 1).min(self.steps.len().saturating_sub(1));
        let next = self.steps[next_idx];
        let changed = (next - self.scale).abs() > 1e-4;
        self.scale = next;
        self.show();
        changed
    }

    /// 向下步进一档；无论是否到达边界都会唤醒并刷新浮层倒计时。
    ///
    /// 当缩放比例实际发生变化时返回 `true`。
    pub fn zoom_out(&mut self) -> bool {
        let idx = self.current_step_index();
        let prev_idx = idx.saturating_sub(1);
        let prev = self.steps[prev_idx];
        let changed = (prev - self.scale).abs() > 1e-4;
        self.scale = prev;
        self.show();
        changed
    }

    /// 重置缩放比例至 100%（若档位表不含 `1.0`，则吸附到最接近 `1.0` 的档位）。
    pub fn reset(&mut self) -> bool {
        self.set_scale(1.0)
    }

    /// 将缩放比例设置为指定值（自动吸附至最近档位），并唤醒浮层倒计时。
    pub fn set_scale(&mut self, target: f32) -> bool {
        if !target.is_finite() || target <= 0.0 {
            return false;
        }
        let snapped = self.snap_to_step(target);
        let changed = (snapped - self.scale).abs() > 1e-4;
        self.scale = snapped;
        self.show();
        changed
    }

    /// 静默同步缩放比例（吸附至最近档位）而不唤醒浮层，适用于冷启动状态恢复。
    pub fn set_scale_silent(&mut self, target: f32) -> bool {
        if !target.is_finite() || target <= 0.0 {
            return false;
        }
        let snapped = self.snap_to_step(target);
        let changed = (snapped - self.scale).abs() > 1e-4;
        self.scale = snapped;
        changed
    }

    /// 处理 `Ctrl + 滚轮` 缩放手势（`delta_y > 0` 放大，`delta_y < 0` 缩小）。
    pub fn handle_wheel(&mut self, delta_y: f32, ctrl: bool) -> bool {
        if !ctrl || delta_y.abs() < f32::EPSILON {
            return false;
        }
        if delta_y > 0.0 {
            self.zoom_in()
        } else {
            self.zoom_out()
        }
    }

    /// 更新指针悬停状态：悬停期间暂停自动隐藏倒计时，移出后切入短倒计时（默认 `800ms`）。
    pub fn set_hovered(&mut self, hovered: bool) {
        let was_hovered = self.hovered;
        self.hovered = hovered;
        if was_hovered && !hovered && self.visible {
            self.remaining_ms = self.hover_leave_timeout_ms;
        }
    }

    /// 窗口失焦时取消悬停挂起并恢复倒计时，避免浮层永久滞留。
    pub fn on_window_blur(&mut self) {
        self.window_focused = false;
        self.hovered = false;
        if self.visible && self.remaining_ms == 0 {
            self.remaining_ms = self.hover_leave_timeout_ms.min(self.timeout_ms);
        }
    }

    /// 窗口重新获得焦点。
    pub fn on_window_focus(&mut self) {
        self.window_focused = true;
    }

    /// 推进可见性倒计时 `dt_ms` 毫秒；若本次推进导致浮层由可见变为隐藏则返回 `true`。
    pub fn tick(&mut self, dt_ms: u32) -> bool {
        if !self.visible {
            return false;
        }
        if self.hovered && self.window_focused {
            return false;
        }
        self.remaining_ms = self.remaining_ms.saturating_sub(dt_ms);
        if self.remaining_ms == 0 {
            self.visible = false;
            return true;
        }
        false
    }

    /// 立即隐藏浮层并清零倒计时。
    pub fn hide(&mut self) {
        self.visible = false;
        self.remaining_ms = 0;
        self.hovered = false;
    }

    fn show(&mut self) {
        self.visible = true;
        self.remaining_ms = self.timeout_ms;
    }

    fn current_step_index(&self) -> usize {
        self.steps
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (*a - self.scale).abs().total_cmp(&(*b - self.scale).abs()))
            .map_or(0, |(idx, _)| idx)
    }

    fn snap_to_step(&self, value: f32) -> f32 {
        self.steps
            .iter()
            .copied()
            .min_by(|a, b| (*a - value).abs().total_cmp(&(*b - value).abs()))
            .unwrap_or(1.0)
    }
}

/// 界面缩放浮层胶囊描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ScaleOsdDesc {
    /// 宿主视口矩形（当前 UI 逻辑坐标系）。
    pub viewport: Rect,
    /// 当前逻辑缩放比例（例如 `1.0` = 100%，`2.5` = 250%）。
    pub scale: f32,
    /// 浮层当前是否可见（不可见时保持恒定图元数，但透明且不产生背板模糊与命中区域）。
    pub visible: bool,
    /// 淡入/淡出动效不透明度（`0.0..=1.0`，默认 `1.0`）。
    pub opacity: f32,
    /// 浮层在视口内的九宫格锚点位置（默认 [`RectAnchor::Center`]）。
    pub anchor: RectAnchor,
    /// 浮层与视口边缘的安全间距（OS 逻辑像素基准，开启 `ignore_ui_scale` 时按 `1/scale` 反缩放）。
    pub margin: f32,
    /// 胶囊基准宽度（OS 逻辑像素，默认 `216.0`）。
    pub width: f32,
    /// 胶囊基准高度（OS 逻辑像素，默认 `52.0`）。
    pub height: f32,
    /// 是否忽略全局 UI 缩放（默认 `true`，对几何、字号、图标、描边与阴影统一应用 `1/scale` 反缩放）。
    pub ignore_ui_scale: bool,
    /// 应用内亚克力材质预设（默认 [`AcrylicPreset::Transient`]）。
    pub acrylic_preset: AcrylicPreset,
    /// 全局透明效果开关（`false` 时自动无抖动回退 [`AcrylicPreset::Solid`] / `Token::ACRYLIC_FALLBACK`）。
    pub transparency_enabled: bool,
    /// 高对比度主题标志（`true` 时自动无抖动回退 [`AcrylicPreset::Solid`] / `Token::ACRYLIC_FALLBACK`）。
    pub high_contrast: bool,
    /// 缩小（`-`）按钮当前是否可用（到达下限时为 `false`，按钮置灰禁用且不触发交互）。
    pub can_zoom_out: bool,
    /// 放大（`+`）按钮当前是否可用（到达上限时为 `false`，按钮置灰禁用且不触发交互）。
    pub can_zoom_in: bool,
    /// 缩小（`-`）圆形幽灵按钮的独立子交互态。
    pub zoom_out_state: ControlState,
    /// 放大（`+`）圆形幽灵按钮的独立子交互态。
    pub zoom_in_state: ControlState,
    /// 中央百分比复位区的独立子交互态。
    pub reset_state: ControlState,
    /// 可选局部表面材质覆写逃生舱（ADR-0085）。
    pub surface_override: Option<SurfaceOverride>,
}

impl ScaleOsdDesc {
    /// 创建默认居中、应用内亚克力（`AcrylicPreset::Transient`）的缩放浮层描述符。
    #[must_use]
    pub fn new(viewport: Rect, scale: f32) -> Self {
        let min_step = CANONICAL_SCALE_STEPS.first().copied().unwrap_or(1.0);
        let max_step = CANONICAL_SCALE_STEPS.last().copied().unwrap_or(3.5);
        Self {
            viewport,
            scale,
            visible: true,
            opacity: 1.0,
            anchor: RectAnchor::Center,
            margin: SCALE_OSD_MARGIN,
            width: SCALE_OSD_WIDTH,
            height: SCALE_OSD_HEIGHT,
            ignore_ui_scale: true,
            acrylic_preset: AcrylicPreset::Transient,
            transparency_enabled: true,
            high_contrast: false,
            can_zoom_out: scale > min_step + 1e-4,
            can_zoom_in: scale < max_step - 1e-4,
            zoom_out_state: ControlState::default(),
            zoom_in_state: ControlState::default(),
            reset_state: ControlState::default(),
            surface_override: None,
        }
    }

    /// 附加局部表面材质覆写逃生舱（ADR-0085）。
    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    /// 直接从 [`ScaleOsdState`] 构造描述符，自动同步可见性与上下限边界禁用状态。
    #[must_use]
    pub fn from_state(viewport: Rect, state: &ScaleOsdState) -> Self {
        Self::new(viewport, state.scale())
            .with_visible(state.is_visible())
            .with_can_zoom_out(state.can_zoom_out())
            .with_can_zoom_in(state.can_zoom_in())
    }

    /// 设置九宫格锚点位置。
    #[must_use]
    pub const fn with_anchor(mut self, anchor: RectAnchor) -> Self {
        self.anchor = anchor;
        self
    }

    /// 设置可见性。
    #[must_use]
    pub const fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// 设置淡入/淡出动效不透明度（钳制到 `0.0..=1.0`）。
    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self
    }

    /// 设置是否忽略全局 UI 缩放。
    #[must_use]
    pub const fn with_ignore_ui_scale(mut self, ignore: bool) -> Self {
        self.ignore_ui_scale = ignore;
        self
    }

    /// 设置视口安全边距（OS 逻辑像素基准）。
    #[must_use]
    pub const fn with_margin(mut self, margin: f32) -> Self {
        self.margin = margin;
        self
    }

    /// 设置胶囊基准尺寸（OS 逻辑像素）。
    #[must_use]
    pub const fn with_size(mut self, width: f32, height: f32) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    /// 设置应用内亚克力材质预设。
    #[must_use]
    pub const fn with_acrylic_preset(mut self, preset: AcrylicPreset) -> Self {
        self.acrylic_preset = preset;
        self
    }

    /// 设置全局透明效果开关（关闭时自动回退纯色底板 `Token::ACRYLIC_FALLBACK`）。
    #[must_use]
    pub const fn with_transparency_enabled(mut self, enabled: bool) -> Self {
        self.transparency_enabled = enabled;
        self
    }

    /// 设置高对比度主题标志（开启时自动回退纯色底板 `Token::ACRYLIC_FALLBACK`）。
    #[must_use]
    pub const fn with_high_contrast(mut self, high_contrast: bool) -> Self {
        self.high_contrast = high_contrast;
        self
    }

    /// 显式设置缩小（`-`）按钮是否可用。
    #[must_use]
    pub const fn with_can_zoom_out(mut self, can_zoom_out: bool) -> Self {
        self.can_zoom_out = can_zoom_out;
        self
    }

    /// 显式设置放大（`+`）按钮是否可用。
    #[must_use]
    pub const fn with_can_zoom_in(mut self, can_zoom_in: bool) -> Self {
        self.can_zoom_in = can_zoom_in;
        self
    }

    /// 设置缩小（`-`）按钮的子交互态。
    #[must_use]
    pub const fn with_zoom_out_state(mut self, state: ControlState) -> Self {
        self.zoom_out_state = state;
        self
    }

    /// 设置放大（`+`）按钮的子交互态。
    #[must_use]
    pub const fn with_zoom_in_state(mut self, state: ControlState) -> Self {
        self.zoom_in_state = state;
        self
    }

    /// 设置中央百分比复位区的子交互态。
    #[must_use]
    pub const fn with_reset_state(mut self, state: ControlState) -> Self {
        self.reset_state = state;
        self
    }

    /// 当前生效的反缩放因子：开启 `ignore_ui_scale` 时为 `1.0 / scale`，否则为 `1.0`。
    #[must_use]
    pub fn inverse_scale_factor(&self) -> f32 {
        if self.ignore_ui_scale && self.scale.is_finite() && self.scale > 0.0 {
            1.0 / self.scale
        } else {
            1.0
        }
    }

    /// 当前生效的综合不透明度（不可见时恒为 `0.0`）。
    #[must_use]
    pub fn effective_opacity(&self) -> f32 {
        if !self.visible || !self.opacity.is_finite() {
            0.0
        } else {
            self.opacity.clamp(0.0, 1.0)
        }
    }

    /// 解析当前生效的材质预设（透明关闭或高对比度主题下强制回退 [`AcrylicPreset::Solid`]）。
    #[must_use]
    pub const fn effective_acrylic_preset(&self) -> AcrylicPreset {
        if !self.transparency_enabled || self.high_contrast {
            AcrylicPreset::Solid
        } else {
            self.acrylic_preset
        }
    }

    /// 当前是否允许单击中央数字复位至 `100%`（当前非 `100%` 时返回 `true`）。
    #[must_use]
    pub fn can_reset(&self) -> bool {
        (self.scale - 1.0).abs() > 1e-4
    }

    /// 计算胶囊在视口内的实际矩形（通过 [`RectAnchor::place_in`] 自动完成九宫格定位与防越界钳制）。
    #[must_use]
    pub fn pill_rect(&self) -> Rect {
        let factor = self.inverse_scale_factor();
        let size = Vec2::new(self.width * factor, self.height * factor);
        let margin = self.margin * factor;
        self.anchor.place_in(self.viewport, size, margin)
    }

    /// 胶囊外框圆角半径（反缩放后的逻辑像素，基准 `8.0 * factor`，极端窄视口下受 `height * 0.5` 钳制）。
    #[must_use]
    pub fn pill_corner_radius(&self) -> f32 {
        let r = self.pill_rect();
        let scale_h = self.layout_scale(r);
        (SCALE_OSD_OUTER_CORNER_RADIUS * scale_h).min(r.height() * 0.5)
    }

    /// 两侧 `-` / `+` 内部按钮圆角半径（反缩放后的逻辑像素，基准 `4.0 * factor`）。
    #[must_use]
    pub fn button_corner_radius(&self) -> f32 {
        let r = self.pill_rect();
        let scale_h = self.layout_scale(r);
        let btn_r = self.zoom_out_rect();
        (SCALE_OSD_BUTTON_CORNER_RADIUS * scale_h).min(btn_r.height() * 0.5)
    }

    /// 内部几何比例因子：常规视口下等于 [`Self::inverse_scale_factor`]，极端窄视口下随胶囊高度等比收缩。
    fn layout_scale(&self, pill: Rect) -> f32 {
        if self.height.is_finite() && self.height > 0.0 {
            pill.height() / self.height
        } else {
            self.inverse_scale_factor()
        }
    }

    /// 胶囊内边距（反缩放后的逻辑像素）。
    #[must_use]
    pub fn button_padding(&self) -> f32 {
        let r = self.pill_rect();
        let scale_h = self.layout_scale(r);
        (SCALE_OSD_PADDING * scale_h).min(r.height() * 0.25)
    }

    /// 两侧圆形 `-` / `+` 按钮直径（反缩放后的逻辑像素，基准 `36.0 * factor`）。
    #[must_use]
    pub fn button_diameter(&self) -> f32 {
        let r = self.pill_rect();
        let scale_h = self.layout_scale(r);
        let pad = (SCALE_OSD_PADDING * scale_h).min(r.height() * 0.25);
        (SCALE_OSD_BUTTON_DIAMETER * scale_h)
            .min((r.height() - pad * 2.0).max(0.0))
            .min(r.width() * 0.35)
    }

    /// 缩小（`-`）圆形按钮矩形。
    #[must_use]
    pub fn zoom_out_rect(&self) -> Rect {
        let r = self.pill_rect();
        let pad = self.button_padding();
        let btn = self.button_diameter();
        Rect::new(
            r.origin.x + pad,
            r.origin.y + (r.height() - btn) * 0.5,
            btn,
            btn,
        )
    }

    /// 放大（`+`）圆形按钮矩形。
    #[must_use]
    pub fn zoom_in_rect(&self) -> Rect {
        let r = self.pill_rect();
        let pad = self.button_padding();
        let btn = self.button_diameter();
        Rect::new(
            r.max().x - pad - btn,
            r.origin.y + (r.height() - btn) * 0.5,
            btn,
            btn,
        )
    }

    /// 中央等宽百分比复位区域矩形。
    #[must_use]
    pub fn reset_rect(&self) -> Rect {
        let r = self.pill_rect();
        let scale_h = self.layout_scale(r);
        let gap = SCALE_OSD_INNER_GAP * scale_h;
        let left = self.zoom_out_rect().max().x + gap;
        let right = self.zoom_in_rect().origin.x - gap;
        let h = self.button_diameter();
        Rect::new(
            left,
            r.origin.y + (r.height() - h) * 0.5,
            (right - left).max(0.0),
            h,
        )
    }

    /// 中央百分比区悬停底板圆角半径（反缩放后的逻辑像素）。
    #[must_use]
    pub fn reset_corner_radius(&self) -> f32 {
        let r = self.pill_rect();
        let scale_h = self.layout_scale(r);
        let reset_r = self.reset_rect();
        (SCALE_OSD_RESET_CORNER_RADIUS * scale_h).min(reset_r.height() * 0.5)
    }

    /// 中央百分比数字的推荐逻辑字号（`20.0 * factor`，保证任意 `ui_scale` 下物理字号恒定）。
    #[must_use]
    pub fn recommended_font_size(&self) -> f32 {
        SCALE_OSD_FONT_SIZE * self.inverse_scale_factor()
    }

    /// 两侧 `-` / `+` 矢量图标的逻辑光学尺寸（`16.0 * factor`）。
    #[must_use]
    pub fn icon_size(&self) -> f32 {
        SCALE_OSD_ICON_SIZE * self.inverse_scale_factor()
    }

    /// 胶囊外框 `1px` 极细半透明描边的逻辑宽度（`1.0 * factor`）。
    #[must_use]
    pub fn border_width(&self) -> f32 {
        SCALE_OSD_BORDER_WIDTH * self.inverse_scale_factor()
    }

    /// 胶囊海拔阴影的逻辑模糊半径（`20.0 * factor`）。
    #[must_use]
    pub fn shadow_blur(&self) -> f32 {
        SCALE_OSD_SHADOW_BLUR * self.inverse_scale_factor()
    }

    /// 应用内亚克力背板模糊的逻辑半径（按 `factor` 反缩放，`Solid` 预设返回 `0.0`）。
    #[must_use]
    pub fn backdrop_blur(&self) -> f32 {
        self.effective_acrylic_preset().default_blur() * self.inverse_scale_factor()
    }

    /// 将当前缩放浮层挂载到 [`OverlayStack`]（不可见时自动卸载并返回 `None`）。
    pub fn mount_in_overlay(
        &self,
        stack: &mut OverlayStack,
        node: u64,
        anchor: u64,
    ) -> Option<u64> {
        if !self.visible {
            stack.close(node);
            return None;
        }
        let entry = OverlayEntry::tooltip(node, anchor, self.pill_rect());
        Some(stack.push(entry))
    }

    /// 从 [`OverlayStack`] 中卸载指定缩放浮层节点。
    pub fn unmount_from_overlay(stack: &mut OverlayStack, node: u64) -> bool {
        stack.close(node)
    }
}

/// 解析幽灵按钮或中央复位区的交互填充色令牌与有效不透明度。
#[inline]
fn subtle_fill(phase: PointerPhase, enabled: bool, opacity: f32) -> (Token, f32) {
    if !enabled || opacity <= 0.0 {
        return (Token::NONE, 0.0);
    }
    match phase {
        PointerPhase::Pressed => (Token::PRESSED, opacity),
        PointerPhase::Hovered => (Token::HOVER, opacity),
        PointerPhase::Idle => (Token::NONE, 0.0),
    }
}

/// 发射应用内亚克力居中反缩放界面缩放胶囊。
///
/// 所有可见图元、亚克力背板请求、矢量 `-` / `+` 图标与门户命中区均写入
/// [`OverlaySurface::tooltip`]（`LayerTier::TopMost`），保持 24 态恒定图元数
/// （主输出 `primitives = 0`，浮层固定图元 = 海拔阴影 + 釉面/回退底板 + 1px 描边
/// + 缩小幽灵底 + 中央复位悬停底 + 放大幽灵底 + 焦点环 = `7` 个固定图元，另加可选字形）。
#[must_use]
pub fn emit_scale_osd(
    node: u64,
    desc: &ScaleOsdDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let rect = desc.pill_rect();
    let opacity = desc.effective_opacity();
    let is_shown = opacity > 0.0;
    let pill_radius = desc.pill_corner_radius();
    let effective_override = desc.surface_override.or_else(|| {
        matches!(desc.effective_acrylic_preset(), AcrylicPreset::Solid)
            .then_some(SurfaceOverride::Style(SurfaceStyle::Solid))
    });

    // 禁用外框自裁剪，确保反缩放海拔阴影完整呈现而不被硬裁切。
    let mut overlay = OverlaySurface::tooltip(node, rect).with_clip_to_bounds(false);

    // 1. 浮层底板与按需亚克力背板请求统一通过 `SurfaceChrome(SurfaceRole::Overlay)` 提交，
    //    隐藏态（`!is_shown`）跳过底板与背板声明，确保零模糊 Pass 与零视觉残留。
    if is_shown {
        let chrome = SurfaceChrome::overlay(rect, 0)
            .with_node(node)
            .with_radius(pill_radius)
            .with_shadow(desc.shadow_blur())
            .with_border_width(desc.border_width())
            .with_override_opt(effective_override);
        overlay = overlay.with_surface_chrome(chrome);
    }
    overlay.primitives.reserve(4 + label_glyphs.len());

    // 3. 计算三段子控件的有效可用性与交互态。
    let out_disabled = state.disabled || desc.zoom_out_state.disabled || !desc.can_zoom_out;
    let in_disabled = state.disabled || desc.zoom_in_state.disabled || !desc.can_zoom_in;
    let reset_enabled = !state.disabled && !desc.reset_state.disabled && desc.can_reset();

    let out_r = desc.zoom_out_rect();
    let reset_r = desc.reset_rect();
    let in_r = desc.zoom_in_rect();
    let btn_radius = desc.button_corner_radius();
    let reset_radius = desc.reset_corner_radius();

    // 4. 左侧 `-` 圆形幽灵按钮底板（常态无硬框，悬停/按下显现柔和圆底）。
    let (out_token, out_alpha) = subtle_fill(desc.zoom_out_state.phase, !out_disabled, opacity);
    let mut out_bg = surface(out_r, btn_radius, out_token, 1);
    out_bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(1, out_alpha);
    overlay.primitives.push(out_bg);

    // 5. 中央等宽百分比区底板（常态无内框；非 100% 且悬停/按下时浮现轻柔圆角底）。
    let (reset_token, reset_alpha) = subtle_fill(desc.reset_state.phase, reset_enabled, opacity);
    let mut reset_bg = surface(reset_r, reset_radius, reset_token, 1);
    reset_bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(1, reset_alpha);
    overlay.primitives.push(reset_bg);

    // 6. 右侧 `+` 圆形幽灵按钮底板（常态无硬框，悬停/按下显现柔和圆底）。
    let (in_token, in_alpha) = subtle_fill(desc.zoom_in_state.phase, !in_disabled, opacity);
    let mut in_bg = surface(in_r, btn_radius, in_token, 1);
    in_bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(1, in_alpha);
    overlay.primitives.push(in_bg);

    // 7. 矢量 `-` 与 `+` 图标指令（复用 ADR-0078 统一图标管线，按反缩放光学尺寸物理像素对齐光栅化）。
    if is_shown {
        let icon_size = desc.icon_size();
        let minus_src = IconSource::fluent(FluentIcon::Minus);
        overlay.icons.push(
            IconDrawCommand::centered(
                minus_src.clone(),
                out_r,
                icon_size,
                IconRenderOptions::new(Token::TEXT_PRIMARY)
                    .with_disabled(out_disabled)
                    .with_opacity(opacity)
                    .with_z(2),
            )
            .with_motion_slot(icon_motion_action(
                0,
                &minus_src,
                Some(scale_osd_zoom_out_node(node)),
                EnterDelayToken::Micro,
                out_disabled,
                false,
                IconMotionOverride::Default,
            )),
        );
        let plus_src = IconSource::fluent(FluentIcon::Plus);
        overlay.icons.push(
            IconDrawCommand::centered(
                plus_src.clone(),
                in_r,
                icon_size,
                IconRenderOptions::new(Token::TEXT_PRIMARY)
                    .with_disabled(in_disabled)
                    .with_opacity(opacity)
                    .with_z(2),
            )
            .with_motion_slot(icon_motion_action(
                1,
                &plus_src,
                Some(scale_osd_zoom_in_node(node)),
                EnterDelayToken::Micro,
                in_disabled,
                false,
                IconMotionOverride::Default,
            )),
        );
    }

    // 8. 焦点环（第 7 个固定图元，反缩放外扩与线宽）。
    if state.focus_visible && !state.disabled && is_shown {
        overlay.focus_visual = Some(crate::FocusVisualSpec::standard(rect, pill_radius));
    }

    // 9. 中央百分比数字字形（跟随整体淡入/淡出不透明度）。
    if is_shown && !label_glyphs.is_empty() {
        let text_token = if state.disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        };
        let glyph_start = overlay.primitives.len();
        emit_glyphs(
            label_glyphs,
            text_token,
            2,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );
        if opacity < 0.9999 {
            for prim in &mut overlay.primitives[glyph_start..] {
                let scaled = (prim.opacity() * opacity).clamp(0.0, 1.0);
                prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(prim.depth_u16(), scaled);
            }
        }
    }

    // 10. 无障碍播报（Role::Status + Live::Polite）与门户命中路由。
    let pct_text = format!("{}%", (desc.scale * 100.0).round().max(1.0) as u32);
    let a11y = A11yNode::new(Role::Status, "Interface Scale", rect)
        .with_value(pct_text)
        .with_live(Live::Polite)
        .disabled(state.disabled);

    if is_shown && !state.disabled {
        // 胶囊本体热区拦截点击以支持内部调节与悬停保活，但不覆盖有效子按钮的高 Z 热区。
        overlay.hits.push(
            HitRegion::new(node, HitLayer::TopMost, 0, rect)
                .with_shape(Shape::Rounded {
                    radii: [pill_radius; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Default),
        );

        let out_id = scale_osd_zoom_out_node(node);
        let out_a11y = if out_disabled {
            A11yNode::new(Role::Button, "Zoom Out", out_r).disabled(true)
        } else {
            A11yNode::new(Role::Button, "Zoom Out", out_r).clickable()
        };
        if out_disabled {
            overlay.a11y.push((out_id, out_a11y));
        } else {
            overlay.with_sub_control(
                out_id,
                HitRegion::new(out_id, HitLayer::TopMost, 1, out_r)
                    .with_shape(Shape::Rounded {
                        radii: [btn_radius; 4],
                        corner_n: 2.0,
                    })
                    .with_cursor(CursorKind::Pointer),
                out_a11y,
                true,
            );
        }

        let reset_id = scale_osd_reset_node(node);
        let reset_a11y = if reset_enabled {
            A11yNode::new(Role::Button, "Reset Zoom", reset_r).clickable()
        } else {
            A11yNode::new(Role::Button, "Reset Zoom", reset_r).disabled(true)
        };
        if reset_enabled {
            overlay.with_sub_control(
                reset_id,
                HitRegion::new(reset_id, HitLayer::TopMost, 1, reset_r)
                    .with_shape(Shape::Rounded {
                        radii: [reset_radius; 4],
                        corner_n: 2.0,
                    })
                    .with_cursor(CursorKind::Pointer),
                reset_a11y,
                true,
            );
        } else {
            overlay.a11y.push((reset_id, reset_a11y));
        }

        let in_id = scale_osd_zoom_in_node(node);
        let in_a11y = if in_disabled {
            A11yNode::new(Role::Button, "Zoom In", in_r).disabled(true)
        } else {
            A11yNode::new(Role::Button, "Zoom In", in_r).clickable()
        };
        if in_disabled {
            overlay.a11y.push((in_id, in_a11y));
        } else {
            overlay.with_sub_control(
                in_id,
                HitRegion::new(in_id, HitLayer::TopMost, 1, in_r)
                    .with_shape(Shape::Rounded {
                        radii: [btn_radius; 4],
                        corner_n: 2.0,
                    })
                    .with_cursor(CursorKind::Pointer),
                in_a11y,
                true,
            );
        }
    }

    let mut out = WidgetOutput {
        a11y: Some(a11y),
        focusable: is_shown && !state.disabled,
        ..Default::default()
    };
    out.overlays.push(overlay);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SceneCollector;
    use crate::overlay::OverlayKind;
    use unbound_abi::LayerTier;
    use unbound_headless::{FrameBuilder, Harness, NodeKind};

    #[test]
    fn scale_osd_steps_boundaries_reset_and_silent_sync() {
        let mut state = ScaleOsdState::new();
        assert_eq!(state.scale(), 1.0);
        assert_eq!(state.formatted_percentage(), "100%");
        assert!(!state.is_visible());
        assert!(state.is_at_min_scale());
        assert!(!state.is_at_max_scale());
        assert!(!state.can_zoom_out());
        assert!(state.can_zoom_in());
        assert!(!state.can_reset());
        assert!(state.is_default_scale());

        // 静默同步不唤醒浮层。
        assert!(state.set_scale_silent(1.5));
        assert!((state.scale() - 1.5).abs() < 1e-4);
        assert!(!state.is_visible());
        assert!(state.can_reset());
        assert!(!state.is_default_scale());

        assert!(state.zoom_in());
        assert!((state.scale() - 1.75).abs() < 1e-4);
        assert!(state.is_visible());
        assert_eq!(state.remaining_ms(), SCALE_OSD_DEFAULT_TIMEOUT_MS);

        // 连续放大直至上限（3.5）。
        while state.can_zoom_in() {
            assert!(state.zoom_in());
        }
        assert!((state.scale() - 3.5).abs() < 1e-4);
        assert!(state.is_at_max_scale());
        assert!(!state.zoom_in());
        assert!(state.is_visible());

        // 连续缩小直至下限（1.0）。
        while state.can_zoom_out() {
            assert!(state.zoom_out());
        }
        assert!((state.scale() - 1.0).abs() < 1e-4);
        assert!(state.is_at_min_scale());
        assert!(!state.zoom_out());

        // 放大后重置回 100%。
        assert!(state.zoom_in());
        assert!(state.reset());
        assert!((state.scale() - 1.0).abs() < 1e-4);
        assert!(!state.can_reset());
    }

    #[test]
    fn scale_osd_auto_hide_1600ms_hover_leave_800ms_and_blur_resume() {
        let mut state = ScaleOsdState::new();
        assert_eq!(state.timeout_ms(), 1600);
        assert_eq!(state.hover_leave_timeout_ms(), 800);

        state.zoom_in();
        assert!(state.is_visible());
        assert_eq!(state.remaining_ms(), 1600);

        // 推进 1000ms，尚未隐藏。
        assert!(!state.tick(1000));
        assert!(state.is_visible());
        assert_eq!(state.remaining_ms(), 600);

        // 悬停时暂停倒计时。
        state.set_hovered(true);
        assert!(!state.tick(5000));
        assert!(state.is_visible());
        assert_eq!(state.remaining_ms(), 600);

        // 移出悬停后切入 800ms 短倒计时。
        state.set_hovered(false);
        assert!(!state.is_hovered());
        assert_eq!(state.remaining_ms(), SCALE_OSD_HOVER_LEAVE_TIMEOUT_MS);
        assert!(!state.tick(300));
        assert_eq!(state.remaining_ms(), 500);

        // 再次悬停后窗口失焦：取消悬停挂起并恢复倒计时。
        state.set_hovered(true);
        state.on_window_blur();
        assert!(!state.is_hovered());
        assert!(!state.is_window_focused());
        assert!(!state.tick(200));
        assert_eq!(state.remaining_ms(), 300);
        assert!(state.tick(300));
        assert!(!state.is_visible());
    }

    #[test]
    fn scale_osd_default_center_and_all_nine_rect_anchors() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let desc = ScaleOsdDesc::new(viewport, 1.0);
        assert_eq!(desc.anchor, RectAnchor::Center);
        let center_pill = desc.pill_rect();
        assert_eq!(center_pill, Rect::new(532.0, 334.0, 216.0, 52.0));
        assert!((desc.pill_corner_radius() - 8.0).abs() < 1e-4);
        assert!((desc.button_corner_radius() - 4.0).abs() < 1e-4);
        assert!((desc.reset_corner_radius() - 4.0).abs() < 1e-4);

        let mut rects = Vec::with_capacity(9);
        for anchor in RectAnchor::ALL {
            let anchored = desc.clone().with_anchor(anchor);
            let r = anchored.pill_rect();
            assert!(
                viewport.contains_rect(&r),
                "anchor={anchor:?} out of bounds"
            );
            assert!((r.width() - SCALE_OSD_WIDTH).abs() < 1e-4);
            assert!((r.height() - SCALE_OSD_HEIGHT).abs() < 1e-4);
            rects.push(r);
        }
        // 九宫格全部 9 个方位互不重合。
        for i in 0..rects.len() {
            for j in (i + 1)..rects.len() {
                assert_ne!(rects[i], rects[j]);
            }
        }
    }

    #[test]
    fn scale_osd_full_inverse_scaling_keeps_constant_physical_dimensions() {
        for ui_scale in [1.0_f32, 1.5, 2.5, 3.5] {
            let viewport = Rect::new(0.0, 0.0, 1280.0 / ui_scale, 720.0 / ui_scale);
            let desc = ScaleOsdDesc::new(viewport, ui_scale);
            let pill = desc.pill_rect();
            let out_r = desc.zoom_out_rect();
            let in_r = desc.zoom_in_rect();
            let reset_r = desc.reset_rect();

            assert!((pill.width() * ui_scale - SCALE_OSD_WIDTH).abs() < 1e-3);
            assert!((pill.height() * ui_scale - SCALE_OSD_HEIGHT).abs() < 1e-3);
            assert!((desc.pill_corner_radius() * ui_scale - 8.0).abs() < 1e-3);
            assert!((desc.button_corner_radius() * ui_scale - 4.0).abs() < 1e-3);
            assert!((desc.reset_corner_radius() * ui_scale - 4.0).abs() < 1e-3);
            assert!((out_r.width() * ui_scale - SCALE_OSD_BUTTON_DIAMETER).abs() < 1e-3);
            assert!((out_r.height() * ui_scale - SCALE_OSD_BUTTON_DIAMETER).abs() < 1e-3);
            assert!((in_r.width() * ui_scale - SCALE_OSD_BUTTON_DIAMETER).abs() < 1e-3);
            assert!((desc.button_padding() * ui_scale - SCALE_OSD_PADDING).abs() < 1e-3);
            assert!((desc.recommended_font_size() * ui_scale - SCALE_OSD_FONT_SIZE).abs() < 1e-3);
            assert!((desc.icon_size() * ui_scale - SCALE_OSD_ICON_SIZE).abs() < 1e-3);
            assert!((desc.border_width() * ui_scale - SCALE_OSD_BORDER_WIDTH).abs() < 1e-3);
            assert!((desc.shadow_blur() * ui_scale - SCALE_OSD_SHADOW_BLUR).abs() < 1e-3);
            assert!(reset_r.width() * ui_scale > 100.0);

            // 验证发射出的描边、阴影与图标尺寸同样遵守完整反缩放。
            let out = emit_scale_osd(10, &desc, ControlState::default(), &[]);
            let ov = &out.overlays[0];
            let chrome = ov
                .surface_chrome
                .expect("visible ScaleOsd must declare SurfaceChrome");
            assert!((chrome.elevation_shadow * ui_scale - SCALE_OSD_SHADOW_BLUR).abs() < 0.05);
            assert!(
                (chrome.border_width_override.unwrap_or(0.0) * ui_scale - SCALE_OSD_BORDER_WIDTH)
                    .abs()
                    < 0.02
            );
            assert_eq!(ov.icons.len(), 2);
            for cmd in &ov.icons {
                let sz = cmd.options.size.expect("icon must have explicit size");
                assert!((sz * ui_scale - SCALE_OSD_ICON_SIZE).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn scale_osd_overlay_surface_topmost_acrylic_and_solid_fallback() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let desc = ScaleOsdDesc::new(viewport, 1.25);
        assert_eq!(desc.acrylic_preset, AcrylicPreset::Transient);

        let out = emit_scale_osd(42, &desc, ControlState::default(), &[]);
        assert!(out.primitives.is_empty());
        assert_eq!(out.overlays.len(), 1);
        let ov = &out.overlays[0];
        assert_eq!(ov.kind, OverlayKind::Tooltip);
        assert!(!ov.clip_to_bounds);
        let chrome = ov
            .surface_chrome
            .expect("visible ScaleOsd must declare SurfaceChrome");
        assert_eq!(chrome.corner_radii, [desc.pill_corner_radius(); 4]);

        // 经 SceneCollector 收集后应落入 LayerTier::TopMost 与 HitLayer::TopMost，并按 SurfaceContext 产出亚克力底板与模糊请求。
        let mut collector = SceneCollector::new(0);
        collector.push(42, out);
        assert!(!collector.primitives.is_empty());
        assert_eq!(
            collector.primitives[0].fill_token_or_uv,
            u32::from(Token::ACRYLIC_TINT_TRANSIENT.raw())
        );
        assert_eq!(
            collector.primitives[0].border_token_or_tex,
            u32::from(Token::FLYOUT_STROKE.raw())
        );
        for prim in &collector.primitives {
            assert!(prim.depth_u16() >= LayerTier::TOP_MOST_TOOLTIP_BASE);
        }
        assert_eq!(collector.backdrops.len(), 1);
        assert_eq!(collector.backdrops[0].preset, AcrylicPreset::Transient);
        assert_eq!(
            collector.backdrops[0].corner_radii,
            [desc.pill_corner_radius(); 4]
        );
        assert!(collector.backdrops[0].z >= LayerTier::TOP_MOST_TOOLTIP_BASE);
        for hit in collector.regions {
            assert_eq!(hit.layer, HitLayer::TopMost);
            assert!(hit.z >= u32::from(LayerTier::TOP_MOST_TOOLTIP_BASE));
        }

        // 关闭透明效果、高对比度或显式 Solid 均无抖动回退至 ACRYLIC_FALLBACK 且零模糊请求。
        for fallback_desc in [
            desc.clone().with_transparency_enabled(false),
            desc.clone().with_high_contrast(true),
            desc.clone().with_acrylic_preset(AcrylicPreset::Solid),
        ] {
            assert_eq!(
                fallback_desc.effective_acrylic_preset(),
                AcrylicPreset::Solid
            );
            let fb_out = emit_scale_osd(42, &fallback_desc, ControlState::default(), &[]);
            let mut fb_collector = SceneCollector::new(0);
            fb_collector.push(42, fb_out);
            assert!(fb_collector.backdrops.is_empty());
            assert_eq!(
                fb_collector.primitives[0].fill_token_or_uv,
                u32::from(Token::ACRYLIC_FALLBACK.raw())
            );
            assert_eq!(fb_collector.primitives[0].opacity(), 1.0);
        }
    }

    #[test]
    fn scale_osd_ghost_buttons_boundary_disable_and_center_reset_interaction() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let hovered = ControlState {
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        };
        let pressed = ControlState {
            phase: PointerPhase::Pressed,
            ..ControlState::default()
        };

        // 100% 下限边界：`-` 与中央复位均禁用、无悬停底板且不注册点击热区，`+` 正常可悬停。
        let at_min = ScaleOsdDesc::new(viewport, 1.0)
            .with_zoom_out_state(hovered)
            .with_reset_state(hovered)
            .with_zoom_in_state(hovered);
        assert!(!at_min.can_zoom_out);
        assert!(at_min.can_zoom_in);
        assert!(!at_min.can_reset());
        let min_out = emit_scale_osd(7, &at_min, ControlState::default(), &[]);
        let min_ov = &min_out.overlays[0];
        // 图元索引：0 = zoom_out bg, 1 = reset bg, 2 = zoom_in bg（底板由 SurfaceChrome 统一提交）
        assert_eq!(
            min_ov.primitives[0].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(min_ov.primitives[0].opacity(), 0.0);
        assert_eq!(
            min_ov.primitives[1].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(min_ov.primitives[1].opacity(), 0.0);
        assert_eq!(
            min_ov.primitives[2].fill_token_or_uv,
            u32::from(Token::HOVER.raw())
        );
        assert!(min_ov.primitives[2].opacity() > 0.99);
        assert_eq!(
            min_ov.icons[0].source,
            IconSource::fluent(FluentIcon::Minus)
        );
        assert!(min_ov.icons[0].options.disabled);
        assert_eq!(min_ov.icons[1].source, IconSource::fluent(FluentIcon::Plus));
        assert!(!min_ov.icons[1].options.disabled);
        assert!(
            !min_ov
                .hits
                .iter()
                .any(|h| h.node == scale_osd_zoom_out_node(7))
        );
        assert!(
            !min_ov
                .hits
                .iter()
                .any(|h| h.node == scale_osd_reset_node(7))
        );
        assert!(
            min_ov
                .hits
                .iter()
                .any(|h| h.node == scale_osd_zoom_in_node(7))
        );

        // 150% 常规态：常态无独立内框/硬框；悬停中央数字浮现柔和底板并可单击复位。
        let mid_idle = ScaleOsdDesc::new(viewport, 1.5);
        let mid_idle_ov = &emit_scale_osd(7, &mid_idle, ControlState::default(), &[]).overlays[0];
        assert_eq!(mid_idle_ov.primitives[0].opacity(), 0.0);
        assert_eq!(mid_idle_ov.primitives[1].opacity(), 0.0);
        assert_eq!(mid_idle_ov.primitives[2].opacity(), 0.0);

        let mid_hover = mid_idle
            .with_zoom_out_state(pressed)
            .with_reset_state(hovered);
        let mid_ov = &emit_scale_osd(7, &mid_hover, ControlState::default(), &[]).overlays[0];
        assert_eq!(
            mid_ov.primitives[0].fill_token_or_uv,
            u32::from(Token::PRESSED.raw())
        );
        assert_eq!(
            mid_ov.primitives[1].fill_token_or_uv,
            u32::from(Token::HOVER.raw())
        );
        assert!(
            mid_ov
                .hits
                .iter()
                .any(|h| h.node == scale_osd_zoom_out_node(7))
        );
        assert!(
            mid_ov
                .hits
                .iter()
                .any(|h| h.node == scale_osd_reset_node(7))
        );
        assert!(
            mid_ov
                .hits
                .iter()
                .any(|h| h.node == scale_osd_zoom_in_node(7))
        );

        // 350% 上限边界：`+` 置灰禁用且不注册点击热区。
        let at_max = ScaleOsdDesc::new(viewport, 3.5).with_zoom_in_state(hovered);
        assert!(!at_max.can_zoom_in);
        let max_ov = &emit_scale_osd(7, &at_max, ControlState::default(), &[]).overlays[0];
        assert!(max_ov.icons[1].options.disabled);
        assert_eq!(max_ov.primitives[2].opacity(), 0.0);
        assert!(
            !max_ov
                .hits
                .iter()
                .any(|h| h.node == scale_osd_zoom_in_node(7))
        );
    }

    #[test]
    fn scale_osd_overlay_mount_opacity_and_a11y_live_polite() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let mut state = ScaleOsdState::new();
        state.set_scale(1.25);

        let desc = ScaleOsdDesc::from_state(viewport, &state)
            .with_anchor(RectAnchor::TopRight)
            .with_opacity(0.5);
        let mut stack = OverlayStack::new();
        assert!(desc.mount_in_overlay(&mut stack, 42, 1).is_some());
        assert!(stack.contains(42));

        let out = emit_scale_osd(42, &desc, ControlState::default(), &[]);
        let ov = &out.overlays[0];
        assert!(ov.surface_chrome.is_some());
        assert!((ov.icons[0].options.opacity - 0.5).abs() < 1e-4);

        let a11y = out.a11y.as_ref().expect("ScaleOsd must emit A11yNode");
        assert_eq!(a11y.role, Role::Status);
        assert_eq!(a11y.value, "125%");
        assert_eq!(a11y.live, Some(Live::Polite));
        let ak_node = a11y.to_accesskit(&[]);
        assert_eq!(ak_node.live(), Some(Live::Polite));

        // 隐藏态不发射背板、图标与命中热区。
        let hidden = desc.with_visible(false);
        let hidden_out = emit_scale_osd(42, &hidden, ControlState::default(), &[]);
        assert!(hidden_out.overlays[0].surface_chrome.is_none());
        assert!(hidden_out.overlays[0].backdrop.is_none());
        assert!(hidden_out.overlays[0].icons.is_empty());
        assert!(hidden_out.overlays[0].hits.is_empty());

        assert!(ScaleOsdDesc::unmount_from_overlay(&mut stack, 42));
        assert!(!stack.contains(42));
    }

    #[test]
    fn scale_osd_stable_shape_and_headless_geometry() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let desc = ScaleOsdDesc::new(viewport, 1.5);
        let base = emit_scale_osd(1, &desc, ControlState::default(), &[]);
        let base_main_len = base.primitives.len();
        let base_overlay_len = base.overlays[0].primitives.len();
        assert_eq!(base_main_len, 0);
        assert_eq!(base_overlay_len, 3);

        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let st = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let out = emit_scale_osd(1, &desc, st, &[]);
                        assert_eq!(out.primitives.len(), base_main_len);
                        assert_eq!(out.overlays[0].primitives.len(), base_overlay_len);
                    }
                }
            }
        }

        // 无头几何健康检查（胶囊本体与三个内部交互热区均无越界与重叠）。
        let desc = ScaleOsdDesc::new(viewport, 1.0);
        let pill = desc.pill_rect();
        let mut frame = FrameBuilder::new(viewport);
        frame.open(NodeKind::Container, viewport, "Root");
        frame.open(NodeKind::Container, pill, "ScaleOsd");
        frame.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            desc.zoom_out_rect(),
            "ZoomOut",
        );
        frame.close();
        frame.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            desc.reset_rect(),
            "ResetZoom",
        );
        frame.close();
        frame.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            desc.zoom_in_rect(),
            "ZoomIn",
        );
        frame.close();
        frame.close();
        frame.close();
        let report = Harness::assert_clean(&frame.build());
        assert!(
            report.is_clean(),
            "ScaleOsd must pass headless geometry checks"
        );
    }
}
