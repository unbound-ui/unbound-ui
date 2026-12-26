use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_math::{Rect, RectAnchor, Vec2};
use unbound_widgets::{
    ControlState, PointerPhase, SCALE_OSD_DEFAULT_TIMEOUT_MS, SCALE_OSD_HEIGHT,
    SCALE_OSD_HOVER_LEAVE_TIMEOUT_MS, SCALE_OSD_MARGIN, SCALE_OSD_WIDTH, ScaleOsdDesc,
    ScaleOsdState, scale_osd_reset_node, scale_osd_zoom_in_node, scale_osd_zoom_out_node,
};

pub const MANAGED_SCALE_OSD_KEY: u64 = 0x554E_4253_4341_4C45;

pub const SCALE_OSD_FADE_IN_MS: f32 = 120.0;

pub const SCALE_OSD_FADE_OUT_MS: f32 = 220.0;

#[must_use]
pub const fn is_managed_scale_osd_key(key: u64) -> bool {
    key == MANAGED_SCALE_OSD_KEY
        || key == scale_osd_zoom_out_node(MANAGED_SCALE_OSD_KEY)
        || key == scale_osd_reset_node(MANAGED_SCALE_OSD_KEY)
        || key == scale_osd_zoom_in_node(MANAGED_SCALE_OSD_KEY)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScaleOsdConfig {
    pub enabled: bool,
    pub anchor: RectAnchor,
    pub timeout_ms: u32,
    pub hover_exit_timeout_ms: u32,
    pub width: f32,
    pub height: f32,
    pub margin: f32,
    pub ctrl_wheel_zoom: bool,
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
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            ctrl_wheel_zoom: false,
            ..Self::default()
        }
    }

    #[must_use]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    #[must_use]
    pub const fn with_anchor(mut self, anchor: RectAnchor) -> Self {
        self.anchor = anchor;
        self
    }

    #[must_use]
    pub fn with_timeout_ms(mut self, timeout_ms: u32) -> Self {
        self.timeout_ms = timeout_ms.max(100);
        self
    }

    #[must_use]
    pub fn with_hover_exit_timeout_ms(mut self, timeout_ms: u32) -> Self {
        self.hover_exit_timeout_ms = timeout_ms.max(100);
        self
    }

    #[must_use]
    pub const fn with_size(mut self, width: f32, height: f32) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    #[must_use]
    pub const fn with_margin(mut self, margin: f32) -> Self {
        self.margin = margin;
        self
    }

    #[must_use]
    pub const fn with_ctrl_wheel_zoom(mut self, enabled: bool) -> Self {
        self.ctrl_wheel_zoom = enabled;
        self
    }

    #[must_use]
    pub const fn with_ignore_ui_scale(mut self, ignore: bool) -> Self {
        self.ignore_ui_scale = ignore;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScaleOsdButton {
    ZoomOut,
    Reset,
    ZoomIn,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScaleOsdFrame {
    pub scale: f32,
    pub percentage: u32,
    pub opacity: f32,
    pub visible: bool,
    pub can_zoom_in: bool,
    pub can_zoom_out: bool,
    pub can_reset: bool,
    pub hovered: bool,
    pub hovered_button: Option<ScaleOsdButton>,
    pub pressed_button: Option<ScaleOsdButton>,
    pub remaining_ms: u32,
    pub pill_rect: Rect,
    pub zoom_out_rect: Rect,
    pub reset_rect: Rect,
    pub zoom_in_rect: Rect,
    pub anchor: RectAnchor,
    pub viewport: Rect,
}

impl ScaleOsdFrame {
    #[must_use]
    pub fn formatted_percentage(&self) -> String {
        format!("{}%", self.percentage)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScaleOsdPhase {
    Hidden,
    FadingIn,
    Showing,
    FadingOut,
}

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

    #[must_use]
    pub const fn config(&self) -> ScaleOsdConfig {
        self.config
    }

    #[must_use]
    pub const fn state(&self) -> &ScaleOsdState {
        &self.state
    }

    #[must_use]
    pub fn opacity(&self) -> f32 {
        if self.is_visible_on_screen() {
            self.opacity
        } else {
            0.0
        }
    }

    #[must_use]
    pub const fn pressed_button(&self) -> Option<ScaleOsdButton> {
        self.pressed_button
    }

    pub fn set_pressed_button(&mut self, btn: Option<ScaleOsdButton>) -> bool {
        let changed = self.pressed_button != btn;
        self.pressed_button = btn;
        if changed {
            self.dirty = true;
        }
        changed
    }

    #[inline]
    #[must_use]
    pub fn is_visible_on_screen(&self) -> bool {
        self.config.enabled && self.phase != ScaleOsdPhase::Hidden && self.opacity > 0.0
    }

    #[inline]
    #[must_use]
    pub fn is_interactive(&self) -> bool {
        self.config.enabled
            && matches!(self.phase, ScaleOsdPhase::FadingIn | ScaleOsdPhase::Showing)
    }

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

    pub fn take_dirty(&mut self) -> bool {
        core::mem::take(&mut self.dirty)
    }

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

    pub fn sync_scale_silent(&mut self, scale: f32) {
        let _ = self.state.set_scale_silent(scale);
        if self.is_visible_on_screen() {
            self.dirty = true;
        }
    }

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
            if self.opacity <= 0.0 {
                self.opacity = 0.01;
            }
            self.phase = ScaleOsdPhase::FadingIn;
        }
        self.dirty = true;
    }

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

        osd.sync_scale_silent(1.5);
        assert!(!osd.is_visible_on_screen());
        assert!((osd.state.scale() - 1.5).abs() < 1e-4);

        osd.trigger_show(1.75, MotionPolicy::normal());
        assert!(osd.is_visible_on_screen());
        assert!(osd.needs_animation());
        assert_eq!(osd.phase, ScaleOsdPhase::FadingIn);

        assert!(osd.tick(0.2, MotionPolicy::normal()));
        assert_eq!(osd.phase, ScaleOsdPhase::Showing);
        assert!((osd.opacity - 1.0).abs() < 1e-4);

        assert!(osd.update_pointer_hover(true, Some(ScaleOsdButton::ZoomIn)));
        assert!(!osd.needs_animation());
        let before = osd.state.remaining_ms();
        assert!(!osd.tick(1.0, MotionPolicy::normal()));
        assert_eq!(osd.state.remaining_ms(), before);

        assert!(osd.update_pointer_hover(false, None));
        assert_eq!(osd.state.remaining_ms(), 800);
        assert!(osd.needs_animation());

        assert!(osd.tick(0.8, MotionPolicy::normal()));
        assert_eq!(osd.phase, ScaleOsdPhase::FadingOut);
        assert!(osd.is_visible_on_screen());

        assert!(osd.tick(0.3, MotionPolicy::normal()));
        assert_eq!(osd.phase, ScaleOsdPhase::Hidden);
        assert!(!osd.is_visible_on_screen());
        assert!(!osd.needs_animation());

        osd.trigger_show(2.0, MotionPolicy::reduced());
        assert_eq!(osd.phase, ScaleOsdPhase::Showing);
        assert!((osd.opacity - 1.0).abs() < 1e-4);
        assert!(osd.tick(1.6, MotionPolicy::reduced()));
        assert_eq!(osd.phase, ScaleOsdPhase::Hidden);
        assert_eq!(osd.opacity, 0.0);
    }
}
