//! 运行时托管的界面缩放浮层（`ScaleOsd`）配置、生命周期动画状态机与自定义外观快照（ADR-0081）。

use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_math::{Rect, RectAnchor, Vec2};
use unbound_widgets::{
    ControlState, PointerPhase, SCALE_OSD_DEFAULT_TIMEOUT_MS, SCALE_OSD_HEIGHT,
    SCALE_OSD_HOVER_LEAVE_TIMEOUT_MS, SCALE_OSD_MARGIN, SCALE_OSD_WIDTH, ScaleOsdDesc,
    ScaleOsdState, scale_osd_reset_node, scale_osd_zoom_in_node, scale_osd_zoom_out_node,
};

/// 运行时托管界面缩放浮层的保留节点键。
pub const MANAGED_SCALE_OSD_KEY: u64 = 0x554E_4253_4341_4C45;

/// 界面缩放浮层默认淡入时长（毫秒）。
pub const SCALE_OSD_FADE_IN_MS: f32 = 120.0;

/// 界面缩放浮层默认淡出时长（毫秒）。
pub const SCALE_OSD_FADE_OUT_MS: f32 = 220.0;

/// 判断给定节点键是否属于运行时托管的 `ScaleOsd` 胶囊或其内部子按钮。
#[must_use]
pub const fn is_managed_scale_osd_key(key: u64) -> bool {
    key == MANAGED_SCALE_OSD_KEY
        || key == scale_osd_zoom_out_node(MANAGED_SCALE_OSD_KEY)
        || key == scale_osd_reset_node(MANAGED_SCALE_OSD_KEY)
        || key == scale_osd_zoom_in_node(MANAGED_SCALE_OSD_KEY)
}

/// 界面缩放浮层（`ScaleOsd`）运行时配置（ADR-0081）。
///
/// 默认开启、居中显示、`1600ms` 自动隐藏、指针移出后 `800ms` 隐藏，
/// 并启用 `Ctrl+滚轮` 回落全局 UI 缩放。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScaleOsdConfig {
    /// 是否启用运行时托管的缩放浮层胶囊（默认 `true`）。
    pub enabled: bool,
    /// 浮层在视口内的九宫格锚点（默认 [`RectAnchor::Center`]）。
    pub anchor: RectAnchor,
    /// 触发后的自动隐藏倒计时（毫秒，默认 `1600`）。
    pub timeout_ms: u32,
    /// 指针从胶囊移出后的短自动隐藏倒计时（毫秒，默认 `800`）。
    pub hover_exit_timeout_ms: u32,
    /// 胶囊基准宽度（OS 逻辑像素，默认 `216.0`）。
    pub width: f32,
    /// 胶囊基准高度（OS 逻辑像素，默认 `52.0`）。
    pub height: f32,
    /// 胶囊与视口边缘的安全间距（OS 逻辑像素，默认 `16.0`）。
    pub margin: f32,
    /// 是否允许 `Ctrl+滚轮` 触发全局 UI 缩放（默认 `true`）。
    ///
    /// `AppRuntime` 路径遵循画布/3D 视口消费优先，`UnboundApp` 门面路径因 `on_wheel` 无消费返回值默认由框架统一处理（可设 `false` 关闭）。
    pub ctrl_wheel_zoom: bool,
    /// 是否对胶囊执行 `1.0 / ui_scale` 反缩放以维持恒定物理可读尺寸（默认 `true`）。
    pub ignore_ui_scale: bool,
}

impl Default for ScaleOsdConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            anchor: RectAnchor::Center,
            timeout_ms: SCALE_OSD_DEFAULT_TIMEOUT_MS,
            hover_exit_timeout_ms: SCALE_OSD_HOVER_LEAVE_TIMEOUT_MS,
            width: SCALE_OSD_WIDTH,
            height: SCALE_OSD_HEIGHT,
            margin: SCALE_OSD_MARGIN,
            ctrl_wheel_zoom: true,
            ignore_ui_scale: true,
        }
    }
}

impl ScaleOsdConfig {
    /// 创建已禁用缩放浮层与 `Ctrl+滚轮` 全局缩放的配置（保留其余默认参数）。
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            ctrl_wheel_zoom: false,
            ..Self::default()
        }
    }

    /// 设置是否启用缩放浮层。
    #[must_use]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// 设置浮层九宫格锚点位置。
    #[must_use]
    pub const fn with_anchor(mut self, anchor: RectAnchor) -> Self {
        self.anchor = anchor;
        self
    }

    /// 设置自动隐藏倒计时（毫秒，最小钳制为 `100ms`）。
    #[must_use]
    pub fn with_timeout_ms(mut self, timeout_ms: u32) -> Self {
        self.timeout_ms = timeout_ms.max(100);
        self
    }

    /// 设置指针移出胶囊后的短自动隐藏倒计时（毫秒，最小钳制为 `100ms`）。
    #[must_use]
    pub fn with_hover_exit_timeout_ms(mut self, timeout_ms: u32) -> Self {
        self.hover_exit_timeout_ms = timeout_ms.max(100);
        self
    }

    /// 设置胶囊基准宽高（OS 逻辑像素）。
    #[must_use]
    pub const fn with_size(mut self, width: f32, height: f32) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    /// 设置胶囊距视口边缘的安全间距（OS 逻辑像素）。
    #[must_use]
    pub const fn with_margin(mut self, margin: f32) -> Self {
        self.margin = margin;
        self
    }

    /// 设置是否允许未消费的 `Ctrl+滚轮` 回落执行全局 UI 缩放。
    #[must_use]
    pub const fn with_ctrl_wheel_zoom(mut self, enabled: bool) -> Self {
        self.ctrl_wheel_zoom = enabled;
        self
    }

    /// 设置是否忽略全局 UI 缩放（默认 `true`）。
    #[must_use]
    pub const fn with_ignore_ui_scale(mut self, ignore: bool) -> Self {
        self.ignore_ui_scale = ignore;
        self
    }
}

/// 界面缩放浮层内部子按钮枚举。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScaleOsdButton {
    /// 左侧缩小（`-`）按钮。
    ZoomOut,
    /// 中央百分比复位（`100%`）区域。
    Reset,
    /// 右侧放大（`+`）按钮。
    ZoomIn,
}

/// 界面缩放浮层的单帧只读快照（供自定义外观渲染钩子读取，如 `Application::draw_scale_osd`）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScaleOsdFrame {
    /// 当前逻辑缩放比例（例如 `1.25` 表示 125%）。
    pub scale: f32,
    /// 当前缩放百分比整数（例如 `125`）。
    pub percentage: u32,
    /// 当前淡入/淡出动效不透明度（`0.0..=1.0`）。
    pub opacity: f32,
    /// 浮层当前是否处于可见或淡出展示状态。
    pub visible: bool,
    /// 放大（`+`）按钮当前是否可用。
    pub can_zoom_in: bool,
    /// 缩小（`-`）按钮当前是否可用。
    pub can_zoom_out: bool,
    /// 中央复位（`100%`）是否可用（非 `100%` 时为 `true`）。
    pub can_reset: bool,
    /// 指针是否正悬停在胶囊上。
    pub hovered: bool,
    /// 当前悬停的子按钮（若无则为 `None`）。
    pub hovered_button: Option<ScaleOsdButton>,
    /// 当前按下的子按钮（若无则为 `None`）。
    pub pressed_button: Option<ScaleOsdButton>,
    /// 剩余自动隐藏倒计时（毫秒）。
    pub remaining_ms: u32,
    /// 胶囊在逻辑视口坐标系中的外框矩形（已应用反缩放与九宫格定位）。
    pub pill_rect: Rect,
    /// 左侧缩小（`-`）按钮矩形。
    pub zoom_out_rect: Rect,
    /// 中央百分比复位区域矩形。
    pub reset_rect: Rect,
    /// 右侧放大（`+`）按钮矩形。
    pub zoom_in_rect: Rect,
    /// 当前生效的九宫格锚点。
    pub anchor: RectAnchor,
    /// 当前宿主视口矩形（逻辑坐标系）。
    pub viewport: Rect,
}

impl ScaleOsdFrame {
    /// 格式化为人类可读的百分比文本（例如 `"125%"`）。
    #[must_use]
    pub fn formatted_percentage(&self) -> String {
        format!("{}%", self.percentage)
    }
}

/// 界面缩放浮层的淡入/显示/淡出动画阶段。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScaleOsdPhase {
    Hidden,
    FadingIn,
    Showing,
    FadingOut,
}

/// 运行时托管的界面缩放浮层状态机（聚合 [`ScaleOsdConfig`]、[`ScaleOsdState`] 与透明度动效）。
#[derive(Clone, Debug)]
pub struct ManagedScaleOsd {
    pub(crate) config: ScaleOsdConfig,
    pub(crate) state: ScaleOsdState,
    pub(crate) phase: ScaleOsdPhase,
    pub(crate) opacity: f32,
    elapsed_ms_accum: f32,
    pub(crate) hovered_button: Option<ScaleOsdButton>,
    pub(crate) pressed_button: Option<ScaleOsdButton>,
    dirty: bool,
}

impl Default for ManagedScaleOsd {
    fn default() -> Self {
        Self::new()
    }
}

impl ManagedScaleOsd {
    #[must_use]
    pub fn new() -> Self {
        let config = ScaleOsdConfig::default();
        let state = ScaleOsdState::new()
            .with_timeout_ms(config.timeout_ms)
            .with_hover_leave_timeout_ms(config.hover_exit_timeout_ms);
        Self {
            config,
            state,
            phase: ScaleOsdPhase::Hidden,
            opacity: 0.0,
            elapsed_ms_accum: 0.0,
            hovered_button: None,
            pressed_button: None,
            dirty: false,
        }
    }

    /// 读取当前缩放浮层配置。
    #[must_use]
    pub const fn config(&self) -> ScaleOsdConfig {
        self.config
    }

    /// 只读借用底层 [`ScaleOsdState`] 状态机。
    #[must_use]
    pub const fn state(&self) -> &ScaleOsdState {
        &self.state
    }

    /// 返回当前淡入/淡出不透明度（`0.0..=1.0`）。
    #[must_use]
    pub fn opacity(&self) -> f32 {
        if self.is_visible_on_screen() {
            self.opacity
        } else {
            0.0
        }
    }

    /// 读取当前按下的胶囊子按钮。
    #[must_use]
    pub const fn pressed_button(&self) -> Option<ScaleOsdButton> {
        self.pressed_button
    }

    /// 设置当前按下的胶囊子按钮；状态变更时返回 `true`。
    pub fn set_pressed_button(&mut self, btn: Option<ScaleOsdButton>) -> bool {
        let changed = self.pressed_button != btn;
        self.pressed_button = btn;
        if changed {
            self.dirty = true;
        }
        changed
    }

    /// 是否正在屏幕上显示（包含淡入、保持与淡出阶段）。
    #[inline]
    #[must_use]
    pub fn is_visible_on_screen(&self) -> bool {
        self.config.enabled && self.phase != ScaleOsdPhase::Hidden && self.opacity > 0.0
    }

    /// 是否处于可交互态（淡入或保持阶段；淡出与隐藏态不拦截点击）。
    #[inline]
    #[must_use]
    pub fn is_interactive(&self) -> bool {
        self.config.enabled
            && matches!(self.phase, ScaleOsdPhase::FadingIn | ScaleOsdPhase::Showing)
    }

    /// 是否需要帧节拍器持续推进（倒计时中、淡入中或淡出中返回 `true`；悬停暂停且满透明度时返回 `false`）。
    #[inline]
    #[must_use]
    pub fn needs_animation(&self) -> bool {
        if !self.config.enabled {
            return false;
        }
        match self.phase {
            ScaleOsdPhase::Hidden => false,
            ScaleOsdPhase::FadingIn | ScaleOsdPhase::FadingOut => true,
            ScaleOsdPhase::Showing => {
                self.state.is_visible()
                    && !(self.state.is_hovered() && self.state.is_window_focused())
                    && self.state.remaining_ms() > 0
            }
        }
    }

    /// 返回兼容 `AppContext::scale_osd_remaining` 字段的剩余秒数。
    #[inline]
    #[must_use]
    pub fn remaining_secs(&self) -> f32 {
        if !self.config.enabled {
            return 0.0;
        }
        match self.phase {
            ScaleOsdPhase::Hidden => 0.0,
            ScaleOsdPhase::FadingIn | ScaleOsdPhase::Showing => {
                self.state.remaining_ms() as f32 / 1000.0
            }
            ScaleOsdPhase::FadingOut => (self.opacity * SCALE_OSD_FADE_OUT_MS / 1000.0).max(0.0),
        }
    }

    /// 消费并重置脏标志。
    pub fn take_dirty(&mut self) -> bool {
        core::mem::take(&mut self.dirty)
    }

    /// 更新配置（同步超时参数；若禁用则立即隐藏）。
    pub fn set_config(&mut self, mut config: ScaleOsdConfig) {
        config.timeout_ms = config.timeout_ms.max(100);
        config.hover_exit_timeout_ms = config.hover_exit_timeout_ms.max(100);
        let was_visible = self.is_visible_on_screen();
        self.config = config;
        let current_scale = self.state.scale();
        let was_hovered = self.state.is_hovered();
        let was_focused = self.state.is_window_focused();
        let was_state_visible = self.state.is_visible();
        let prev_remaining = self.state.remaining_ms();
        let mut rebuilt = ScaleOsdState::new()
            .with_timeout_ms(config.timeout_ms)
            .with_hover_leave_timeout_ms(config.hover_exit_timeout_ms);
        let _ = rebuilt.set_scale_silent(current_scale);
        if !was_focused {
            rebuilt.on_window_blur();
        }
        if config.enabled && was_state_visible {
            let _ = rebuilt.set_scale(current_scale);
            // 保留已过进度，不无故拉长原有倒计时，但钳制到新上限。
            let clamped_remaining = prev_remaining.min(config.timeout_ms);
            if clamped_remaining < config.timeout_ms {
                let _ = rebuilt.tick(config.timeout_ms - clamped_remaining);
            }
            if was_hovered {
                rebuilt.set_hovered(true);
            }
        }
        self.state = rebuilt;
        if !config.enabled {
            self.hide_immediately();
        } else if was_visible {
            self.dirty = true;
        }
    }

    /// 切换启用状态（禁用时立即隐藏）。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.config.enabled == enabled {
            return;
        }
        self.config.enabled = enabled;
        if !enabled {
            self.hide_immediately();
        } else {
            self.dirty = true;
        }
    }

    /// 静默同步缩放比例而不唤醒浮层。
    pub fn sync_scale_silent(&mut self, scale: f32) {
        let _ = self.state.set_scale_silent(scale);
        if self.is_visible_on_screen() {
            self.dirty = true;
        }
    }

    /// 同步缩放比例并在启用时唤醒浮层（刷新倒计时与淡入动画）。
    pub fn trigger_show(&mut self, scale: f32, policy: MotionPolicy) {
        if !self.config.enabled {
            let _ = self.state.set_scale_silent(scale);
            return;
        }
        let _ = self.state.set_scale(scale);
        self.elapsed_ms_accum = 0.0;
        if policy.should_snap_for(MotionCategory::SurfaceFade, false) || self.opacity >= 0.999 {
            self.opacity = 1.0;
            self.phase = ScaleOsdPhase::Showing;
        } else {
            // 淡入首帧确保 `opacity > 0.0` 使其立即可见并开始平滑递增。
            if self.opacity <= 0.0 {
                self.opacity = 0.01;
            }
            self.phase = ScaleOsdPhase::FadingIn;
        }
        self.dirty = true;
    }

    /// 立即隐藏浮层并清零不透明度（用于 `Esc` 关闭、显式 `dismiss_scale_osd()` 或禁用）。
    pub fn hide_immediately(&mut self) {
        let changed = self.phase != ScaleOsdPhase::Hidden
            || self.opacity > 0.0
            || self.state.is_visible()
            || self.hovered_button.is_some()
            || self.pressed_button.is_some();
        self.state.hide();
        self.phase = ScaleOsdPhase::Hidden;
        self.opacity = 0.0;
        self.elapsed_ms_accum = 0.0;
        self.hovered_button = None;
        self.pressed_button = None;
        if changed {
            self.dirty = true;
        }
    }

    /// 外部点击触发立即开始收起（减弱动画时瞬时隐藏，常规模式下平滑淡出）。
    pub fn begin_fade_out(&mut self, policy: MotionPolicy) {
        if self.phase == ScaleOsdPhase::Hidden {
            return;
        }
        self.state.hide();
        self.hovered_button = None;
        self.pressed_button = None;
        self.elapsed_ms_accum = 0.0;
        if policy.should_snap_for(MotionCategory::SurfaceFade, false) || self.opacity <= 0.0 {
            self.phase = ScaleOsdPhase::Hidden;
            self.opacity = 0.0;
        } else {
            self.phase = ScaleOsdPhase::FadingOut;
        }
        self.dirty = true;
    }

    /// 更新指针在胶囊上的悬停态与悬停子按钮。返回是否产生视觉或状态变化。
    pub fn update_pointer_hover(
        &mut self,
        inside_pill: bool,
        hovered_button: Option<ScaleOsdButton>,
    ) -> bool {
        if !self.is_interactive() {
            return false;
        }
        let prev_hovered = self.state.is_hovered();
        let prev_btn = self.hovered_button;
        self.state.set_hovered(inside_pill);
        self.hovered_button = if inside_pill { hovered_button } else { None };
        let changed = prev_hovered != self.state.is_hovered() || prev_btn != self.hovered_button;
        if changed {
            self.dirty = true;
        }
        changed
    }

    /// 同步宿主窗口聚焦/失焦状态（失焦时取消悬停并立即恢复倒计时）。
    pub fn on_window_focus_changed(&mut self, focused: bool) -> bool {
        if focused {
            self.state.on_window_focus();
            false
        } else {
            let had_hover = self.state.is_hovered()
                || self.hovered_button.is_some()
                || self.pressed_button.is_some();
            self.state.on_window_blur();
            self.hovered_button = None;
            self.pressed_button = None;
            if had_hover && self.is_visible_on_screen() {
                self.dirty = true;
                true
            } else {
                false
            }
        }
    }

    /// 推进淡入/倒计时/淡出动效 `dt_secs` 秒；若视觉外观或可见性变更则返回 `true`。
    pub fn tick(&mut self, dt_secs: f32, policy: MotionPolicy) -> bool {
        if !self.config.enabled || self.phase == ScaleOsdPhase::Hidden || dt_secs <= 0.0 {
            return false;
        }
        let dt_ms_f = dt_secs * 1000.0;
        let fade_dt_ms = policy.effective_dt_for(MotionCategory::SurfaceFade, dt_secs) * 1000.0;
        let snap_fade = policy.should_snap_for(MotionCategory::SurfaceFade, false);
        match self.phase {
            ScaleOsdPhase::Hidden => false,
            ScaleOsdPhase::FadingIn => {
                let prev_opacity = self.opacity;
                if snap_fade || SCALE_OSD_FADE_IN_MS <= 0.0 {
                    self.opacity = 1.0;
                    self.phase = ScaleOsdPhase::Showing;
                } else {
                    self.opacity = (self.opacity + fade_dt_ms / SCALE_OSD_FADE_IN_MS).min(1.0);
                    if self.opacity >= 1.0 {
                        self.opacity = 1.0;
                        self.phase = ScaleOsdPhase::Showing;
                    }
                }
                // 淡入期间同步推进主倒计时，确保总可见周期准确对齐 `timeout_ms`。
                let _ = self.advance_countdown(dt_ms_f, policy);
                (self.opacity - prev_opacity).abs() > 1e-4 || self.phase != ScaleOsdPhase::FadingIn
            }
            ScaleOsdPhase::Showing => self.advance_countdown(dt_ms_f, policy),
            ScaleOsdPhase::FadingOut => {
                if snap_fade || SCALE_OSD_FADE_OUT_MS <= 0.0 {
                    self.opacity = 0.0;
                    self.phase = ScaleOsdPhase::Hidden;
                    return true;
                }
                let prev_opacity = self.opacity;
                self.opacity = (self.opacity - fade_dt_ms / SCALE_OSD_FADE_OUT_MS).max(0.0);
                if self.opacity <= 0.0 {
                    self.opacity = 0.0;
                    self.phase = ScaleOsdPhase::Hidden;
                }
                (self.opacity - prev_opacity).abs() > 1e-4 || self.phase == ScaleOsdPhase::Hidden
            }
        }
    }

    fn advance_countdown(&mut self, dt_ms_f: f32, policy: MotionPolicy) -> bool {
        if self.state.is_hovered() && self.state.is_window_focused() {
            self.elapsed_ms_accum = 0.0;
            return false;
        }
        self.elapsed_ms_accum += dt_ms_f;
        let whole_ms = self.elapsed_ms_accum.floor() as u32;
        if whole_ms == 0 {
            return false;
        }
        self.elapsed_ms_accum -= whole_ms as f32;
        if self.state.tick(whole_ms) {
            self.hovered_button = None;
            self.pressed_button = None;
            if policy.should_snap_for(MotionCategory::SurfaceFade, false)
                || SCALE_OSD_FADE_OUT_MS <= 0.0
            {
                self.opacity = 0.0;
                self.phase = ScaleOsdPhase::Hidden;
            } else {
                self.phase = ScaleOsdPhase::FadingOut;
            }
            return true;
        }
        false
    }

    /// 基于当前视口与全局主题/透明开关构造 [`ScaleOsdDesc`]。
    #[must_use]
    pub fn build_desc(
        &self,
        viewport: Rect,
        transparency_enabled: bool,
        high_contrast: bool,
    ) -> ScaleOsdDesc {
        let phase_for = |btn: ScaleOsdButton| -> PointerPhase {
            if self.pressed_button == Some(btn) {
                PointerPhase::Pressed
            } else if self.hovered_button == Some(btn) {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            }
        };
        let zoom_out_state = ControlState {
            phase: phase_for(ScaleOsdButton::ZoomOut),
            disabled: !self.state.can_zoom_out(),
            ..ControlState::default()
        };
        let reset_state = ControlState {
            phase: phase_for(ScaleOsdButton::Reset),
            disabled: !self.state.can_reset(),
            ..ControlState::default()
        };
        let zoom_in_state = ControlState {
            phase: phase_for(ScaleOsdButton::ZoomIn),
            disabled: !self.state.can_zoom_in(),
            ..ControlState::default()
        };

        ScaleOsdDesc::new(viewport, self.state.scale())
            .with_visible(self.is_visible_on_screen())
            .with_opacity(self.opacity)
            .with_anchor(self.config.anchor)
            .with_margin(self.config.margin)
            .with_size(self.config.width, self.config.height)
            .with_ignore_ui_scale(self.config.ignore_ui_scale)
            .with_transparency_enabled(transparency_enabled)
            .with_high_contrast(high_contrast)
            .with_can_zoom_out(self.state.can_zoom_out())
            .with_can_zoom_in(self.state.can_zoom_in())
            .with_zoom_out_state(zoom_out_state)
            .with_reset_state(reset_state)
            .with_zoom_in_state(zoom_in_state)
    }

    /// 构造供自定义外观渲染钩子使用的只读快照（隐藏时返回 `None`）。
    #[must_use]
    pub fn build_frame(
        &self,
        viewport: Rect,
        transparency_enabled: bool,
        high_contrast: bool,
    ) -> Option<ScaleOsdFrame> {
        if !self.is_visible_on_screen() {
            return None;
        }
        let desc = self.build_desc(viewport, transparency_enabled, high_contrast);
        Some(ScaleOsdFrame {
            scale: self.state.scale(),
            percentage: self.state.percentage(),
            opacity: desc.effective_opacity(),
            visible: true,
            can_zoom_in: self.state.can_zoom_in(),
            can_zoom_out: self.state.can_zoom_out(),
            can_reset: self.state.can_reset(),
            hovered: self.state.is_hovered(),
            hovered_button: self.hovered_button,
            pressed_button: self.pressed_button,
            remaining_ms: self.state.remaining_ms(),
            pill_rect: desc.pill_rect(),
            zoom_out_rect: desc.zoom_out_rect(),
            reset_rect: desc.reset_rect(),
            zoom_in_rect: desc.zoom_in_rect(),
            anchor: self.config.anchor,
            viewport,
        })
    }

    /// 命中测试：返回点 `pos`（宿主逻辑坐标系）是否落在胶囊内以及命中的子按钮。
    #[must_use]
    pub fn hit_test(&self, viewport: Rect, pos: Vec2) -> (bool, Option<ScaleOsdButton>) {
        if !self.is_interactive() {
            return (false, None);
        }
        let desc = self.build_desc(viewport, true, false);
        if !desc.pill_rect().contains_point(pos) {
            return (false, None);
        }
        let btn = if desc.zoom_out_rect().contains_point(pos) {
            Some(ScaleOsdButton::ZoomOut)
        } else if desc.zoom_in_rect().contains_point(pos) {
            Some(ScaleOsdButton::ZoomIn)
        } else if desc.reset_rect().contains_point(pos) {
            Some(ScaleOsdButton::Reset)
        } else {
            None
        };
        (true, btn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults_and_builders_match_adr0081() {
        let cfg = ScaleOsdConfig::default();
        assert!(cfg.enabled);
        assert_eq!(cfg.anchor, RectAnchor::Center);
        assert_eq!(cfg.timeout_ms, 1600);
        assert_eq!(cfg.hover_exit_timeout_ms, 800);
        assert!((cfg.width - SCALE_OSD_WIDTH).abs() < 1e-4);
        assert!((cfg.height - SCALE_OSD_HEIGHT).abs() < 1e-4);
        assert!((cfg.margin - SCALE_OSD_MARGIN).abs() < 1e-4);
        assert!(cfg.ctrl_wheel_zoom);
        assert!(cfg.ignore_ui_scale);

        let disabled = ScaleOsdConfig::disabled();
        assert!(!disabled.enabled);
        assert!(
            !disabled.ctrl_wheel_zoom,
            "ScaleOsdConfig::disabled() must also disable ctrl_wheel_zoom"
        );
        assert_eq!(disabled.anchor, RectAnchor::Center);
        let disabled_with_wheel = ScaleOsdConfig::disabled().with_ctrl_wheel_zoom(true);
        assert!(!disabled_with_wheel.enabled);
        assert!(disabled_with_wheel.ctrl_wheel_zoom);

        let custom = ScaleOsdConfig::default()
            .with_anchor(RectAnchor::BottomRight)
            .with_timeout_ms(2000)
            .with_hover_exit_timeout_ms(500)
            .with_size(240.0, 56.0)
            .with_margin(24.0)
            .with_ctrl_wheel_zoom(false)
            .with_ignore_ui_scale(false);
        assert_eq!(custom.anchor, RectAnchor::BottomRight);
        assert_eq!(custom.timeout_ms, 2000);
        assert_eq!(custom.hover_exit_timeout_ms, 500);
        assert!((custom.width - 240.0).abs() < 1e-4);
        assert!((custom.height - 56.0).abs() < 1e-4);
        assert!((custom.margin - 24.0).abs() < 1e-4);
        assert!(!custom.ctrl_wheel_zoom);
        assert!(!custom.ignore_ui_scale);
    }

    #[test]
    fn managed_lifecycle_handles_fade_hover_blur_and_reduced_motion() {
        let mut osd = ManagedScaleOsd::new();
        assert!(!osd.is_visible_on_screen());
        assert!(!osd.needs_animation());

        // 静默同步不唤醒。
        osd.sync_scale_silent(1.5);
        assert!(!osd.is_visible_on_screen());
        assert!((osd.state.scale() - 1.5).abs() < 1e-4);

        // 常规模式唤醒 -> 淡入 -> 满透明度 -> 悬停暂停 -> 移出 800ms -> 淡出 -> 隐藏。
        osd.trigger_show(1.75, MotionPolicy::normal());
        assert!(osd.is_visible_on_screen());
        assert!(osd.needs_animation());
        assert_eq!(osd.phase, ScaleOsdPhase::FadingIn);

        assert!(osd.tick(0.2, MotionPolicy::normal()));
        assert_eq!(osd.phase, ScaleOsdPhase::Showing);
        assert!((osd.opacity - 1.0).abs() < 1e-4);

        // 悬停暂停倒计时且停止动画保活。
        assert!(osd.update_pointer_hover(true, Some(ScaleOsdButton::ZoomIn)));
        assert!(!osd.needs_animation());
        let before = osd.state.remaining_ms();
        assert!(!osd.tick(1.0, MotionPolicy::normal()));
        assert_eq!(osd.state.remaining_ms(), before);

        // 移出后切换 800ms 短倒计时并恢复动画保活。
        assert!(osd.update_pointer_hover(false, None));
        assert_eq!(osd.state.remaining_ms(), 800);
        assert!(osd.needs_animation());

        // 推进 800ms 后进入平滑淡出阶段。
        assert!(osd.tick(0.8, MotionPolicy::normal()));
        assert_eq!(osd.phase, ScaleOsdPhase::FadingOut);
        assert!(osd.is_visible_on_screen());

        // 再推进淡出时长后彻底隐藏。
        assert!(osd.tick(0.3, MotionPolicy::normal()));
        assert_eq!(osd.phase, ScaleOsdPhase::Hidden);
        assert!(!osd.is_visible_on_screen());
        assert!(!osd.needs_animation());

        // 减弱动画模式：瞬间满透明度，超时后瞬间隐藏。
        osd.trigger_show(2.0, MotionPolicy::reduced());
        assert_eq!(osd.phase, ScaleOsdPhase::Showing);
        assert!((osd.opacity - 1.0).abs() < 1e-4);
        assert!(osd.tick(1.6, MotionPolicy::reduced()));
        assert_eq!(osd.phase, ScaleOsdPhase::Hidden);
        assert_eq!(osd.opacity, 0.0);
    }
}
