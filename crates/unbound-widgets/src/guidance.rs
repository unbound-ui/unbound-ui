use std::collections::BTreeMap;

use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_math::Rect;
use unbound_theme::Token;

use crate::WidgetOutput;
use crate::primitive::outlined;

pub const DEFAULT_FOCUS_PULSE_DURATION_SECS: f32 = 1.8;

pub const MIN_FOCUS_PULSE_DURATION_SECS: f32 = 1.5;

pub const MAX_FOCUS_PULSE_DURATION_SECS: f32 = 2.0;

pub const FOCUS_PULSE_BORDER_WIDTH: f32 = 2.5;

pub const FOCUS_PULSE_OUTSET_PX: f32 = 2.0;

pub const FOCUS_PULSE_CORNER_RADIUS: f32 = 6.0;

pub const FOCUS_PULSE_DEFAULT_Z: u16 = 850;

#[derive(Clone, Copy, Debug, PartialEq)]
struct AnchorEntry {
    rect: Rect,
    frame: u64,
}

#[inline]
fn is_valid_rect(rect: Rect) -> bool {
    let x = rect.origin.x;
    let y = rect.origin.y;
    let w = rect.width();
    let h = rect.height();
    x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TargetAnchorRegistry {
    frame: u64,
    entries: BTreeMap<String, AnchorEntry>,
}

impl TargetAnchorRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub const fn frame(&self) -> u64 {
        self.frame
    }

    pub fn begin_frame(&mut self) {
        self.frame = self.frame.saturating_add(1);
    }

    pub fn register(&mut self, target_id: impl Into<String>, rect: Rect) -> bool {
        let id = target_id.into();
        if !is_valid_rect(rect) {
            self.entries.remove(&id);
            return false;
        }
        self.entries.insert(
            id,
            AnchorEntry {
                rect,
                frame: self.frame,
            },
        );
        true
    }

    #[must_use]
    pub fn resolve(&self, target_id: &str) -> Option<Rect> {
        let entry = self.entries.get(target_id)?;
        if entry.frame == self.frame && is_valid_rect(entry.rect) {
            Some(entry.rect)
        } else {
            None
        }
    }

    #[must_use]
    pub fn contains(&self, target_id: &str) -> bool {
        self.resolve(target_id).is_some()
    }

    pub fn remove(&mut self, target_id: &str) -> Option<Rect> {
        self.entries.remove(target_id).map(|e| e.rect)
    }

    pub fn clear_stale(&mut self) {
        let current = self.frame;
        self.entries.retain(|_, entry| entry.frame == current);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries
            .values()
            .filter(|entry| entry.frame == self.frame && is_valid_rect(entry.rect))
            .count()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FocusPulseConfig {
    pub duration_secs: f32,
    pub outset_px: f32,
    pub border_width: f32,
    pub corner_radius: f32,
    pub cycles: f32,
    pub token: Token,
    pub z: u16,
}

impl Default for FocusPulseConfig {
    fn default() -> Self {
        Self {
            duration_secs: DEFAULT_FOCUS_PULSE_DURATION_SECS,
            outset_px: FOCUS_PULSE_OUTSET_PX,
            border_width: FOCUS_PULSE_BORDER_WIDTH,
            corner_radius: FOCUS_PULSE_CORNER_RADIUS,
            cycles: 2.0,
            token: Token::ACCENT,
            z: FOCUS_PULSE_DEFAULT_Z,
        }
    }
}

impl FocusPulseConfig {
    #[must_use]
    pub fn with_duration_secs(mut self, duration_secs: f32) -> Self {
        self.duration_secs = clamp_pulse_duration(duration_secs);
        self
    }

    #[must_use]
    pub const fn with_token(mut self, token: Token) -> Self {
        self.token = token;
        self
    }

    #[must_use]
    pub fn with_border_width(mut self, border_width: f32) -> Self {
        if border_width.is_finite() && border_width > 0.0 {
            self.border_width = border_width;
        }
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }
}

#[inline]
fn clamp_pulse_duration(secs: f32) -> f32 {
    if !secs.is_finite() {
        return DEFAULT_FOCUS_PULSE_DURATION_SECS;
    }
    secs.clamp(MIN_FOCUS_PULSE_DURATION_SECS, MAX_FOCUS_PULSE_DURATION_SECS)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FocusPulseDismissReason {
    Timeout,
    TargetInteraction,
    RouteChanged,
    Cleared,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FocusPulseState {
    target_id: Option<String>,
    route_id: Option<u64>,
    elapsed_secs: f32,
    duration_secs: f32,
    started: bool,
    last_dismiss_reason: Option<FocusPulseDismissReason>,
}

impl Default for FocusPulseState {
    fn default() -> Self {
        Self {
            target_id: None,
            route_id: None,
            elapsed_secs: 0.0,
            duration_secs: DEFAULT_FOCUS_PULSE_DURATION_SECS,
            started: false,
            last_dismiss_reason: None,
        }
    }
}

impl FocusPulseState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn arm(
        &mut self,
        target_id: impl Into<String>,
        route_id: Option<u64>,
        config: &FocusPulseConfig,
    ) {
        self.target_id = Some(target_id.into());
        self.route_id = route_id;
        self.elapsed_secs = 0.0;
        self.duration_secs = clamp_pulse_duration(config.duration_secs);
        self.started = false;
        self.last_dismiss_reason = None;
    }

    pub fn start_if_ready(&mut self, registry: &TargetAnchorRegistry) -> Option<Rect> {
        let target_id = self.target_id.as_deref()?;
        let rect = registry.resolve(target_id)?;
        self.started = true;
        Some(rect)
    }

    pub fn start_with_rect(&mut self, rect: Rect) -> bool {
        if self.target_id.is_none() || !is_valid_rect(rect) {
            return false;
        }
        self.started = true;
        true
    }

    pub fn tick(&mut self, dt_secs: f32) -> bool {
        if !self.started || self.target_id.is_none() {
            return false;
        }
        if dt_secs.is_finite() && dt_secs > 0.0 {
            self.elapsed_secs += dt_secs;
        }
        if self.elapsed_secs >= self.duration_secs {
            self.dismiss(FocusPulseDismissReason::Timeout);
            return false;
        }
        true
    }

    pub fn on_target_interaction(&mut self, interacted_target_id: &str) -> bool {
        if self.target_id.as_deref() == Some(interacted_target_id) {
            self.dismiss(FocusPulseDismissReason::TargetInteraction);
            return true;
        }
        false
    }

    pub fn on_route_changed(&mut self, new_route_id: u64) -> bool {
        if self.target_id.is_some() && self.route_id.is_some_and(|r| r != new_route_id) {
            self.dismiss(FocusPulseDismissReason::RouteChanged);
            return true;
        }
        false
    }

    pub fn clear(&mut self) {
        if self.target_id.is_some() {
            self.dismiss(FocusPulseDismissReason::Cleared);
        }
    }

    #[must_use]
    pub const fn is_armed(&self) -> bool {
        self.target_id.is_some()
    }

    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.target_id.is_some() && self.started && self.elapsed_secs < self.duration_secs
    }

    #[must_use]
    pub fn target_id(&self) -> Option<&str> {
        self.target_id.as_deref()
    }

    #[must_use]
    pub const fn route_id(&self) -> Option<u64> {
        self.route_id
    }

    #[must_use]
    pub const fn elapsed_secs(&self) -> f32 {
        self.elapsed_secs
    }

    #[must_use]
    pub const fn duration_secs(&self) -> f32 {
        self.duration_secs
    }

    #[must_use]
    pub const fn last_dismiss_reason(&self) -> Option<FocusPulseDismissReason> {
        self.last_dismiss_reason
    }

    #[must_use]
    pub fn pulse_opacity(&self, config: &FocusPulseConfig) -> f32 {
        if !self.is_active() || self.duration_secs <= 0.0 {
            return 0.0;
        }
        let t = (self.elapsed_secs / self.duration_secs).clamp(0.0, 1.0);
        let cycles = if config.cycles.is_finite() && config.cycles > 0.0 {
            config.cycles
        } else {
            2.0
        };
        let phase = t * cycles * core::f32::consts::TAU;
        let breath = 0.725 + 0.275 * phase.sin();
        let fade_out = 1.0 - t * t;
        (breath * fade_out).clamp(0.0, 1.0)
    }

    fn dismiss(&mut self, reason: FocusPulseDismissReason) {
        self.target_id = None;
        self.route_id = None;
        self.elapsed_secs = 0.0;
        self.started = false;
        self.last_dismiss_reason = Some(reason);
    }
}

#[must_use]
pub fn emit_focus_pulse(
    target_rect: Rect,
    state: &FocusPulseState,
    config: &FocusPulseConfig,
) -> WidgetOutput {
    if !state.is_active() || !is_valid_rect(target_rect) {
        return WidgetOutput::default();
    }
    let opacity = state.pulse_opacity(config);
    if opacity <= 0.0 {
        return WidgetOutput::default();
    }
    let outset = if config.outset_px.is_finite() && config.outset_px >= 0.0 {
        config.outset_px
    } else {
        FOCUS_PULSE_OUTSET_PX
    };
    let ring_rect = Rect::new(
        target_rect.origin.x - outset,
        target_rect.origin.y - outset,
        target_rect.width() + outset * 2.0,
        target_rect.height() + outset * 2.0,
    );
    let mut ring = outlined(
        ring_rect,
        config.corner_radius,
        Token::NONE,
        config.token,
        config.border_width,
        0.0,
        config.z,
    );
    ring.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(ring.depth_u16(), opacity);

    WidgetOutput {
        primitives: vec![ring],
        hit: None,
        a11y: None,
        focusable: false,
        ..Default::default()
    }
}

#[must_use]
pub fn emit_focus_pulse_for_target(
    registry: &TargetAnchorRegistry,
    state: &mut FocusPulseState,
    config: &FocusPulseConfig,
) -> Option<WidgetOutput> {
    let rect = state.start_if_ready(registry)?;
    let out = emit_focus_pulse(rect, state, config);
    if out.primitives.is_empty() {
        None
    } else {
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchor_registry_registers_overwrites_and_degrades_safely() {
        let mut reg = TargetAnchorRegistry::new();
        assert!(reg.is_empty());
        assert_eq!(reg.resolve("missing.target"), None);

        let r1 = Rect::new(10.0, 20.0, 120.0, 40.0);
        assert!(reg.register("settings.item_a", r1));
        assert_eq!(reg.resolve("settings.item_a"), Some(r1));
        assert_eq!(reg.len(), 1);

        let r2 = Rect::new(30.0, 50.0, 180.0, 44.0);
        assert!(reg.register("settings.item_a", r2));
        assert_eq!(reg.resolve("settings.item_a"), Some(r2));

        assert!(!reg.register("settings.item_a", Rect::new(0.0, 0.0, 0.0, 20.0)));
        assert_eq!(reg.resolve("settings.item_a"), None);
        assert!(!reg.register("settings.nan", Rect::new(f32::NAN, 0.0, 40.0, 40.0)));
        assert_eq!(reg.resolve("settings.nan"), None);
    }

    #[test]
    fn anchor_registry_invalidates_stale_entries_across_frames() {
        let mut reg = TargetAnchorRegistry::new();
        let rect = Rect::new(16.0, 32.0, 200.0, 48.0);
        assert!(reg.register("item.persisted", rect));
        assert!(reg.register("item.unmounted", rect));

        reg.begin_frame();
        assert_eq!(reg.resolve("item.unmounted"), None);
        assert_eq!(reg.resolve("item.persisted"), None);
        assert!(reg.register("item.persisted", rect));
        assert_eq!(reg.resolve("item.persisted"), Some(rect));
        assert_eq!(reg.resolve("item.unmounted"), None);
        assert_eq!(reg.len(), 1);

        reg.clear_stale();
        assert_eq!(reg.remove("item.unmounted"), None);
    }

    #[test]
    fn focus_pulse_clamps_duration_and_waits_for_ready_rect() {
        let short_cfg = FocusPulseConfig::default().with_duration_secs(0.5);
        assert_eq!(short_cfg.duration_secs, MIN_FOCUS_PULSE_DURATION_SECS);
        let long_cfg = FocusPulseConfig::default().with_duration_secs(9.0);
        assert_eq!(long_cfg.duration_secs, MAX_FOCUS_PULSE_DURATION_SECS);
        let nan_cfg = FocusPulseConfig::default().with_duration_secs(f32::NAN);
        assert_eq!(nan_cfg.duration_secs, DEFAULT_FOCUS_PULSE_DURATION_SECS);

        let mut reg = TargetAnchorRegistry::new();
        let mut state = FocusPulseState::new();
        let cfg = FocusPulseConfig::default();

        state.arm("settings.target", Some(100), &cfg);
        assert!(state.is_armed());
        assert!(!state.is_active());
        assert!(!state.tick(1.0));
        assert!(state.is_armed());
        assert_eq!(state.elapsed_secs(), 0.0);
        assert!(emit_focus_pulse_for_target(&reg, &mut state, &cfg).is_none());

        let rect = Rect::new(20.0, 40.0, 160.0, 36.0);
        reg.register("settings.target", rect);
        let out = emit_focus_pulse_for_target(&reg, &mut state, &cfg);
        assert!(out.is_some());
        assert!(state.is_active());

        assert!(state.tick(1.0));
        assert!(state.is_active());
        assert!(!state.tick(1.0));
        assert!(!state.is_armed());
        assert!(!state.is_active());
        assert_eq!(
            state.last_dismiss_reason(),
            Some(FocusPulseDismissReason::Timeout)
        );
    }

    #[test]
    fn focus_pulse_dismisses_on_target_interaction_and_route_change() {
        let cfg = FocusPulseConfig::default();
        let mut state = FocusPulseState::new();
        state.arm("item.alpha", Some(1), &cfg);
        assert!(state.start_with_rect(Rect::new(0.0, 0.0, 100.0, 32.0)));

        assert!(!state.on_target_interaction("item.beta"));
        assert!(!state.on_route_changed(1));
        assert!(state.is_active());

        assert!(state.on_target_interaction("item.alpha"));
        assert!(!state.is_armed());
        assert_eq!(
            state.last_dismiss_reason(),
            Some(FocusPulseDismissReason::TargetInteraction)
        );

        state.arm("item.gamma", Some(1), &cfg);
        assert!(state.start_with_rect(Rect::new(0.0, 0.0, 100.0, 32.0)));
        assert!(state.on_route_changed(2));
        assert!(!state.is_armed());
        assert_eq!(
            state.last_dismiss_reason(),
            Some(FocusPulseDismissReason::RouteChanged)
        );
    }

    #[test]
    fn emit_focus_pulse_has_no_scrim_no_hit_and_is_not_focusable() {
        let cfg = FocusPulseConfig::default();
        let mut state = FocusPulseState::new();
        let target = Rect::new(40.0, 60.0, 200.0, 48.0);
        state.arm("settings.card", Some(7), &cfg);
        assert!(state.start_with_rect(target));

        let out = emit_focus_pulse(target, &state, &cfg);
        assert_eq!(out.primitives.len(), 1);
        assert!(out.hit.is_none());
        assert!(out.a11y.is_none());
        assert!(!out.focusable);
        assert!(out.surfaces.is_empty());

        let prim = &out.primitives[0];
        assert_eq!(prim.fill_token_or_uv, u32::from(Token::NONE.raw()));
        assert_eq!(prim.border_token_or_tex, u32::from(Token::ACCENT.raw()));
        assert_eq!(prim.local_pos[0], target.origin.x - cfg.outset_px);
        assert_eq!(prim.local_pos[1], target.origin.y - cfg.outset_px);
        assert_eq!(prim.size[0], target.width() + cfg.outset_px * 2.0);
        assert_eq!(prim.size[1], target.height() + cfg.outset_px * 2.0);
    }
}
