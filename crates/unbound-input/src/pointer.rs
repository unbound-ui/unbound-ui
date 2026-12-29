#![forbid(unsafe_op_in_unsafe_fn)]

use unbound_math::Vec2;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PointerButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Buttons {
    pub left: bool,
    pub right: bool,
    pub middle: bool,
    pub back: bool,
    pub forward: bool,
}

impl Buttons {
    fn set(&mut self, button: PointerButton, pressed: bool) {
        match button {
            PointerButton::Left => self.left = pressed,
            PointerButton::Right => self.right = pressed,
            PointerButton::Middle => self.middle = pressed,
            PointerButton::Back => self.back = pressed,
            PointerButton::Forward => self.forward = pressed,
        }
    }

    fn is_pressed(&self, button: PointerButton) -> bool {
        match button {
            PointerButton::Left => self.left,
            PointerButton::Right => self.right,
            PointerButton::Middle => self.middle,
            PointerButton::Back => self.back,
            PointerButton::Forward => self.forward,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum PointerEvent {
    Down {
        target: Option<u64>,
        position: Vec2,
        button: PointerButton,
        click_count: u8,
    },
    Move {
        position: Vec2,
        delta: Vec2,
        target: Option<u64>,
    },
    DragStart {
        target: u64,
        position: Vec2,
        button: PointerButton,
    },
    Drag {
        target: u64,
        position: Vec2,
        delta: Vec2,
    },
    DragEnd {
        target: u64,
        position: Vec2,
        button: PointerButton,
    },
    Up {
        target: Option<u64>,
        position: Vec2,
        button: PointerButton,
    },
    Click {
        target: u64,
        position: Vec2,
        count: u8,
    },
    DoubleClick {
        target: u64,
        position: Vec2,
    },
    CaptureLost {
        target: u64,
    },
}

impl PointerEvent {
    #[must_use]
    pub fn target(&self) -> Option<u64> {
        match self {
            Self::Down { target, .. } | Self::Move { target, .. } | Self::Up { target, .. } => {
                *target
            }
            Self::DragStart { target, .. }
            | Self::Drag { target, .. }
            | Self::DragEnd { target, .. }
            | Self::Click { target, .. }
            | Self::DoubleClick { target, .. }
            | Self::CaptureLost { target } => Some(*target),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PointerConfig {
    pub drag_slop: f32,
    pub double_click_window: f64,
    pub double_click_slop: f32,
    pub single_click_cooldown_ms: u32,
}

impl Default for PointerConfig {
    fn default() -> Self {
        Self {
            drag_slop: 3.0,
            double_click_window: 0.5,
            double_click_slop: 4.0,
            single_click_cooldown_ms: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PointerState {
    config: PointerConfig,
    position: Vec2,
    down_position: Vec2,
    pressed: Option<u64>,
    press_button: Option<PointerButton>,
    capture: Option<u64>,
    dragging: bool,
    buttons: Buttons,
    click_count: u8,
    last_click_time: f64,
    last_click_position: Vec2,
    last_click_target: Option<u64>,
    last_left_click_up_time: f64,
    suppressed_left_chatter_down: bool,
}

impl PointerState {
    #[must_use]
    pub fn new(config: PointerConfig) -> Self {
        Self {
            config,
            position: Vec2::ZERO,
            down_position: Vec2::ZERO,
            pressed: None,
            press_button: None,
            capture: None,
            dragging: false,
            buttons: Buttons::default(),
            click_count: 0,
            last_click_time: f64::NEG_INFINITY,
            last_click_position: Vec2::ZERO,
            last_click_target: None,
            last_left_click_up_time: f64::NEG_INFINITY,
            suppressed_left_chatter_down: false,
        }
    }

    #[must_use]
    pub const fn config(&self) -> PointerConfig {
        self.config
    }

    pub fn set_config(&mut self, config: PointerConfig) {
        self.config = config;
    }

    #[must_use]
    pub const fn single_click_cooldown_ms(&self) -> u32 {
        self.config.single_click_cooldown_ms
    }

    pub fn set_single_click_cooldown_ms(&mut self, cooldown_ms: u32) {
        self.config.single_click_cooldown_ms = cooldown_ms;
    }

    #[must_use]
    pub fn is_left_click_in_cooldown(&self, now: f64) -> bool {
        if self.config.single_click_cooldown_ms == 0 || !self.last_left_click_up_time.is_finite() {
            return false;
        }
        let cooldown_s = f64::from(self.config.single_click_cooldown_ms) / 1000.0;
        let dt = now - self.last_left_click_up_time;
        dt >= 0.0 && dt < cooldown_s
    }

    pub fn record_left_click_release(&mut self, now: f64) {
        if now.is_finite() {
            self.last_left_click_up_time = now;
        }
    }

    #[must_use]
    pub fn position(&self) -> Vec2 {
        self.position
    }

    #[must_use]
    pub fn capture(&self) -> Option<u64> {
        self.capture
    }

    #[must_use]
    pub fn pressed(&self) -> Option<u64> {
        self.pressed
    }

    #[must_use]
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    #[must_use]
    pub fn buttons(&self) -> Buttons {
        self.buttons
    }

    #[must_use]
    pub fn click_count(&self) -> u8 {
        self.click_count
    }

    #[inline]
    fn sanitize_position(position: Vec2, fallback: Vec2) -> Vec2 {
        if position.x.is_finite() && position.y.is_finite() {
            position
        } else {
            fallback
        }
    }

    pub fn on_down(
        &mut self,
        target: Option<u64>,
        position: Vec2,
        button: PointerButton,
        now: f64,
    ) -> Option<PointerEvent> {
        let position = Self::sanitize_position(position, self.position);
        self.position = position;
        self.buttons.set(button, true);
        if button == PointerButton::Left && self.is_left_click_in_cooldown(now) {
            self.suppressed_left_chatter_down = true;
            return None;
        }
        if matches!(
            button,
            PointerButton::Right | PointerButton::Back | PointerButton::Forward
        ) {
            let primary_active = if button == PointerButton::Right {
                matches!(
                    self.press_button,
                    Some(PointerButton::Left | PointerButton::Middle)
                )
            } else {
                matches!(
                    self.press_button,
                    Some(PointerButton::Left | PointerButton::Middle | PointerButton::Right)
                )
            };
            if !primary_active {
                self.down_position = position;
                self.pressed = target;
                self.press_button = Some(button);
                self.capture = target;
                self.dragging = false;
            }
            return Some(PointerEvent::Down {
                target,
                position,
                button,
                click_count: 1,
            });
        }
        if button == PointerButton::Left {
            self.suppressed_left_chatter_down = false;
            let dt = now - self.last_click_time;
            let window = if self.config.double_click_window.is_finite() {
                self.config.double_click_window.max(0.0)
            } else {
                0.0
            };
            let slop = if self.config.double_click_slop.is_finite() {
                self.config.double_click_slop.max(0.0)
            } else {
                0.0
            };
            let repeat = target.is_some()
                && target == self.last_click_target
                && dt.is_finite()
                && dt >= 0.0
                && dt <= window
                && (position - self.last_click_position).length_squared() <= slop * slop;
            self.click_count = if repeat {
                (self.click_count + 1).min(3)
            } else {
                1
            };
            self.last_click_time = if now.is_finite() {
                now
            } else {
                f64::NEG_INFINITY
            };
            self.last_click_position = position;
            self.last_click_target = target;
        }
        self.down_position = position;
        self.pressed = target;
        self.press_button = Some(button);
        self.capture = target;
        self.dragging = false;
        Some(PointerEvent::Down {
            target,
            position,
            button,
            click_count: self.click_count,
        })
    }

    pub fn on_move(&mut self, position: Vec2) -> Option<PointerEvent> {
        if !position.x.is_finite() || !position.y.is_finite() {
            return None;
        }
        let delta = position - self.position;
        self.position = position;
        if let Some(target) = self.pressed {
            if !self.dragging {
                let mut drag_slop = if self.config.drag_slop.is_finite() {
                    self.config.drag_slop.max(0.0)
                } else {
                    0.0
                };
                if self.press_button == Some(PointerButton::Left) && self.click_count >= 2 {
                    let double_click_slop = if self.config.double_click_slop.is_finite() {
                        self.config.double_click_slop.max(0.0)
                    } else {
                        0.0
                    };
                    drag_slop = drag_slop.max(double_click_slop);
                }
                if let Some(button) = self.press_button
                    && matches!(
                        button,
                        PointerButton::Left | PointerButton::Middle | PointerButton::Right
                    )
                    && (position - self.down_position).length_squared() >= drag_slop * drag_slop
                {
                    self.dragging = true;
                    return Some(PointerEvent::DragStart {
                        target,
                        position,
                        button,
                    });
                }
                return Some(PointerEvent::Move {
                    position,
                    delta,
                    target: Some(target),
                });
            }
            if self
                .press_button
                .is_some_and(|button| self.buttons.is_pressed(button))
            {
                return Some(PointerEvent::Drag {
                    target,
                    position,
                    delta,
                });
            }
        }
        Some(PointerEvent::Move {
            position,
            delta,
            target: self.capture,
        })
    }

    pub fn on_up(&mut self, position: Vec2, button: PointerButton, now: f64) -> Vec<PointerEvent> {
        let position = Self::sanitize_position(position, self.position);
        self.position = position;
        self.buttons.set(button, false);
        if button == PointerButton::Left && self.suppressed_left_chatter_down {
            self.suppressed_left_chatter_down = false;
            return Vec::new();
        }
        if self.press_button != Some(button) {
            let events = vec![PointerEvent::Up {
                target: self.pressed,
                position,
                button,
            }];
            return events;
        }
        let target = self.pressed;
        let dragged = self.dragging;
        self.pressed = None;
        self.press_button = None;
        self.capture = None;
        self.dragging = false;

        let mut events = vec![PointerEvent::Up {
            target,
            position,
            button,
        }];
        if dragged {
            if let Some(target) = target {
                events.push(PointerEvent::DragEnd {
                    target,
                    position,
                    button,
                });
            }
        }
        if button == PointerButton::Left && !dragged {
            if now.is_finite() {
                self.last_left_click_up_time = now;
            }
            if let Some(target) = target {
                events.push(PointerEvent::Click {
                    target,
                    position,
                    count: self.click_count,
                });
                if self.click_count == 2 {
                    events.push(PointerEvent::DoubleClick { target, position });
                }
            }
        }
        events
    }

    pub fn sync_buttons(&mut self, physical: Buttons) -> Option<PointerEvent> {
        self.buttons = physical;
        if !physical.left {
            self.suppressed_left_chatter_down = false;
        }
        if self
            .press_button
            .is_some_and(|button| !self.buttons.is_pressed(button))
        {
            let event = self.cancel();
            self.buttons = physical;
            return event;
        }
        None
    }

    pub fn cancel(&mut self) -> Option<PointerEvent> {
        if self.suppressed_left_chatter_down {
            self.suppressed_left_chatter_down = false;
            self.buttons.set(PointerButton::Left, false);
        }
        self.last_left_click_up_time = f64::NEG_INFINITY;
        let target = self.capture.or(self.pressed)?;
        self.pressed = None;
        self.press_button = None;
        self.capture = None;
        self.dragging = false;
        self.buttons = Buttons::default();
        Some(PointerEvent::CaptureLost { target })
    }

    pub fn reset_click_sequence(&mut self) {
        self.click_count = 0;
        self.last_click_time = f64::NEG_INFINITY;
        self.last_click_target = None;
        self.suppressed_left_chatter_down = false;
        self.last_left_click_up_time = f64::NEG_INFINITY;
    }

    pub fn grab(&mut self, target: u64) -> Option<PointerEvent> {
        let previous = self.capture.replace(target)?;
        if previous == target {
            return None;
        }
        Some(PointerEvent::CaptureLost { target: previous })
    }

    pub fn release_capture(&mut self) -> Option<PointerEvent> {
        let previous = self.capture.take()?;
        Some(PointerEvent::CaptureLost { target: previous })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> PointerState {
        PointerState::new(PointerConfig::default())
    }

    #[test]
    fn a_press_and_release_without_movement_is_a_click() {
        let mut p = state();
        let down = p.on_down(Some(7), Vec2::new(10.0, 10.0), PointerButton::Left, 0.0);
        assert!(matches!(
            down,
            Some(PointerEvent::Down {
                target: Some(7),
                click_count: 1,
                ..
            })
        ));
        let events = p.on_up(Vec2::new(10.0, 10.0), PointerButton::Left, 0.1);
        assert_eq!(events.len(), 2);
        assert!(matches!(events[0], PointerEvent::Up { .. }));
        assert!(matches!(
            events[1],
            PointerEvent::Click {
                target: 7,
                count: 1,
                ..
            }
        ));
        assert_eq!(p.capture(), None);
    }

    #[test]
    fn movement_past_the_slop_starts_a_drag_and_suppresses_the_click() {
        let mut p = state();
        p.on_down(Some(3), Vec2::new(0.0, 0.0), PointerButton::Left, 0.0);
        let start = p.on_move(Vec2::new(5.0, 0.0)).unwrap();
        assert!(matches!(start, PointerEvent::DragStart { target: 3, .. }));
        let drag = p.on_move(Vec2::new(9.0, 0.0)).unwrap();
        assert!(matches!(
            drag,
            PointerEvent::Drag {
                target: 3,
                delta,
                ..
            } if (delta.x - 4.0).abs() < 1e-6
        ));
        let events = p.on_up(Vec2::new(9.0, 0.0), PointerButton::Left, 0.2);
        assert_eq!(
            events.len(),
            2,
            "a drag must emit Up and DragEnd without a click"
        );
        assert!(matches!(events[0], PointerEvent::Up { .. }));
        assert!(matches!(
            events[1],
            PointerEvent::DragEnd {
                target: 3,
                button: PointerButton::Left,
                ..
            }
        ));
    }

    #[test]
    fn sub_slop_movement_stays_a_move() {
        let mut p = state();
        p.on_down(Some(3), Vec2::new(0.0, 0.0), PointerButton::Left, 0.0);
        let event = p.on_move(Vec2::new(1.0, 0.0)).unwrap();
        assert!(matches!(
            event,
            PointerEvent::Move {
                target: Some(3),
                ..
            }
        ));
        assert!(!p.is_dragging());
    }

    #[test]
    fn the_capture_keeps_routing_to_the_original_target() {
        let mut p = state();
        p.on_down(Some(1), Vec2::new(0.0, 0.0), PointerButton::Left, 0.0);
        p.on_move(Vec2::new(50.0, 0.0));
        assert_eq!(p.capture(), Some(1));
        let event = p.on_move(Vec2::new(500.0, 500.0)).unwrap();
        assert_eq!(
            event.target(),
            Some(1),
            "capture must survive leaving the node"
        );
    }

    #[test]
    fn a_double_click_is_detected_within_the_window() {
        let mut p = state();
        p.on_down(Some(4), Vec2::new(20.0, 20.0), PointerButton::Left, 0.0);
        p.on_up(Vec2::new(20.0, 20.0), PointerButton::Left, 0.1);
        let down = p
            .on_down(Some(4), Vec2::new(21.0, 20.0), PointerButton::Left, 0.2)
            .unwrap();
        assert!(matches!(down, PointerEvent::Down { click_count: 2, .. }));
        let events = p.on_up(Vec2::new(21.0, 20.0), PointerButton::Left, 0.25);
        assert!(
            events
                .iter()
                .any(|e| matches!(e, PointerEvent::DoubleClick { target: 4, .. }))
        );
    }

    #[test]
    fn a_slow_second_click_is_a_fresh_single_click() {
        let mut p = state();
        p.on_down(Some(4), Vec2::new(20.0, 20.0), PointerButton::Left, 0.0);
        p.on_up(Vec2::new(20.0, 20.0), PointerButton::Left, 0.05);
        let down = p
            .on_down(Some(4), Vec2::new(20.0, 20.0), PointerButton::Left, 2.0)
            .unwrap();
        assert!(matches!(down, PointerEvent::Down { click_count: 1, .. }));
    }

    #[test]
    fn clicking_a_different_target_resets_the_count() {
        let mut p = state();
        p.on_down(Some(1), Vec2::new(20.0, 20.0), PointerButton::Left, 0.0);
        p.on_up(Vec2::new(20.0, 20.0), PointerButton::Left, 0.05);
        let down = p
            .on_down(Some(2), Vec2::new(20.0, 20.0), PointerButton::Left, 0.1)
            .unwrap();
        assert!(matches!(down, PointerEvent::Down { click_count: 1, .. }));
    }

    #[test]
    fn the_right_button_drags_past_slop_and_emits_drag_end() {
        let mut p = state();
        p.on_down(Some(1), Vec2::new(0.0, 0.0), PointerButton::Right, 0.0);
        let sub = p.on_move(Vec2::new(1.5, 0.0)).unwrap();
        assert!(matches!(
            sub,
            PointerEvent::Move {
                target: Some(1),
                ..
            }
        ));
        assert!(!p.is_dragging());

        let start = p.on_move(Vec2::new(10.0, 0.0)).unwrap();
        assert!(matches!(start, PointerEvent::DragStart { target: 1, .. }));
        assert!(p.is_dragging());

        let drag = p.on_move(Vec2::new(24.0, 6.0)).unwrap();
        assert!(matches!(
            drag,
            PointerEvent::Drag {
                target: 1,
                delta,
                ..
            } if (delta.x - 14.0).abs() < 1e-6 && (delta.y - 6.0).abs() < 1e-6
        ));

        let events = p.on_up(Vec2::new(24.0, 6.0), PointerButton::Right, 0.2);
        assert_eq!(events.len(), 2);
        assert!(matches!(
            events[0],
            PointerEvent::Up {
                target: Some(1),
                button: PointerButton::Right,
                ..
            }
        ));
        assert!(matches!(
            events[1],
            PointerEvent::DragEnd {
                target: 1,
                button: PointerButton::Right,
                ..
            }
        ));
        assert!(!p.is_dragging());
        assert_eq!(p.capture(), None);
    }

    #[test]
    fn sub_slop_right_press_releases_without_drag_events() {
        let mut p = state();
        p.on_down(Some(4), Vec2::new(10.0, 10.0), PointerButton::Right, 0.0);
        let mv = p.on_move(Vec2::new(11.0, 10.5)).unwrap();
        assert!(matches!(
            mv,
            PointerEvent::Move {
                target: Some(4),
                ..
            }
        ));
        assert!(!p.is_dragging());
        let events = p.on_up(Vec2::new(11.0, 10.5), PointerButton::Right, 0.05);
        assert_eq!(events.len(), 1);
        assert!(matches!(
            events[0],
            PointerEvent::Up {
                target: Some(4),
                button: PointerButton::Right,
                ..
            }
        ));
    }

    #[test]
    fn a_secondary_press_is_captured_but_is_not_a_click() {
        let mut p = state();
        let down = p
            .on_down(Some(4), Vec2::new(10.0, 10.0), PointerButton::Right, 0.0)
            .unwrap();
        assert!(matches!(
            down,
            PointerEvent::Down {
                button: PointerButton::Right,
                ..
            }
        ));
        assert_eq!(p.capture(), Some(4), "the release needs a target");
        assert!(!p.is_dragging());
        let events = p.on_up(Vec2::new(10.0, 10.0), PointerButton::Right, 0.05);
        assert!(matches!(
            events[0],
            PointerEvent::Up {
                target: Some(4),
                button: PointerButton::Right,
                ..
            }
        ));
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, PointerEvent::Click { .. })),
            "a right click is a menu request, not an activation"
        );
    }

    #[test]
    fn the_middle_button_drags_without_clicking() {
        let mut p = state();
        p.on_down(Some(2), Vec2::new(0.0, 0.0), PointerButton::Middle, 0.0);
        let start = p.on_move(Vec2::new(10.0, 0.0)).unwrap();
        assert!(matches!(start, PointerEvent::DragStart { target: 2, .. }));
        let drag = p.on_move(Vec2::new(20.0, 0.0)).unwrap();
        assert!(matches!(drag, PointerEvent::Drag { target: 2, .. }));
        let events = p.on_up(Vec2::new(20.0, 0.0), PointerButton::Middle, 0.1);
        assert_eq!(events.len(), 2);
        assert!(matches!(
            events[1],
            PointerEvent::DragEnd {
                target: 2,
                button: PointerButton::Middle,
                ..
            }
        ));
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, PointerEvent::Click { .. }))
        );
    }

    #[test]
    fn cancel_reports_the_capture_and_clears_state() {
        let mut p = state();
        p.on_down(Some(5), Vec2::new(0.0, 0.0), PointerButton::Left, 0.0);
        p.on_move(Vec2::new(20.0, 0.0));
        let event = p.cancel().unwrap();
        assert_eq!(event, PointerEvent::CaptureLost { target: 5 });
        assert_eq!(p.capture(), None);
        assert!(!p.is_dragging());
        assert!(p.cancel().is_none(), "second cancel is a no-op");
    }

    #[test]
    fn a_click_outside_any_target_still_reports_up() {
        let mut p = state();
        p.on_down(None, Vec2::new(1.0, 1.0), PointerButton::Left, 0.0);
        let events = p.on_up(Vec2::new(1.0, 1.0), PointerButton::Left, 0.1);
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0], PointerEvent::Up { target: None, .. }));
    }

    #[test]
    fn releasing_the_secondary_button_does_not_abort_the_drag() {
        let mut p = state();
        p.on_down(Some(3), Vec2::new(0.0, 0.0), PointerButton::Left, 0.0);
        p.on_move(Vec2::new(30.0, 0.0));
        assert!(p.is_dragging());
        p.on_down(Some(3), Vec2::new(30.0, 0.0), PointerButton::Right, 0.1);
        let events = p.on_up(Vec2::new(30.0, 0.0), PointerButton::Right, 0.2);
        assert!(matches!(
            events[0],
            PointerEvent::Up {
                button: PointerButton::Right,
                ..
            }
        ));
        assert!(p.is_dragging(), "the drag must survive a secondary release");
        assert_eq!(p.capture(), Some(3), "the capture must survive too");
        let event = p.on_move(Vec2::new(60.0, 0.0)).unwrap();
        assert!(matches!(event, PointerEvent::Drag { .. }));
    }

    #[test]
    fn a_secondary_release_does_not_create_a_double_click() {
        let mut p = state();
        p.on_down(Some(3), Vec2::new(10.0, 10.0), PointerButton::Right, 0.0);
        p.on_up(Vec2::new(10.0, 10.0), PointerButton::Right, 0.05);
        p.on_down(Some(3), Vec2::new(10.0, 10.0), PointerButton::Left, 0.1);
        let events = p.on_up(Vec2::new(10.0, 10.0), PointerButton::Left, 0.15);
        assert!(
            events
                .iter()
                .all(|e| !matches!(e, PointerEvent::DoubleClick { .. })),
            "a right-click must not arm the double-click: {events:?}"
        );
    }

    #[test]
    fn a_right_click_does_not_arm_the_next_left_double_click() {
        let mut p = state();
        p.on_down(Some(3), Vec2::new(10.0, 10.0), PointerButton::Left, 0.0);
        p.on_up(Vec2::new(10.0, 10.0), PointerButton::Left, 0.05);
        p.on_down(Some(3), Vec2::new(10.0, 10.0), PointerButton::Right, 1.0);
        p.on_up(Vec2::new(10.0, 10.0), PointerButton::Right, 1.05);
        let down = p
            .on_down(Some(3), Vec2::new(10.0, 10.0), PointerButton::Left, 1.1)
            .unwrap();
        assert!(
            matches!(down, PointerEvent::Down { click_count: 1, .. }),
            "the left click after a right click must not continue the earlier sequence: {down:?}"
        );
        let events = p.on_up(Vec2::new(10.0, 10.0), PointerButton::Left, 1.15);
        assert!(
            events
                .iter()
                .all(|e| !matches!(e, PointerEvent::DoubleClick { .. })),
            "a right click must not arm a double click: {events:?}"
        );
    }

    #[test]
    fn stealing_the_capture_reports_the_loss() {
        let mut p = state();
        p.on_down(Some(1), Vec2::new(0.0, 0.0), PointerButton::Left, 0.0);
        let event = p.grab(9).unwrap();
        assert_eq!(event, PointerEvent::CaptureLost { target: 1 });
        assert_eq!(p.capture(), Some(9));
    }

    #[test]
    fn releasing_the_capture_reports_the_loss() {
        let mut p = state();
        p.on_down(Some(1), Vec2::new(0.0, 0.0), PointerButton::Left, 0.0);
        let event = p.release_capture().unwrap();
        assert_eq!(event, PointerEvent::CaptureLost { target: 1 });
        assert_eq!(p.capture(), None);
        assert!(p.release_capture().is_none(), "a second release is a no-op");
    }

    #[test]
    fn side_buttons_emit_down_and_up_without_click_or_drag() {
        for button in [PointerButton::Back, PointerButton::Forward] {
            let mut p = state();
            let down = p.on_down(Some(9), Vec2::new(12.0, 12.0), button, 0.0);
            assert_eq!(
                down,
                Some(PointerEvent::Down {
                    target: Some(9),
                    position: Vec2::new(12.0, 12.0),
                    button,
                    click_count: 1,
                })
            );
            assert_eq!(p.buttons().back, button == PointerButton::Back);
            assert_eq!(p.buttons().forward, button == PointerButton::Forward);

            let mv = p.on_move(Vec2::new(40.0, 12.0));
            assert!(matches!(mv, Some(PointerEvent::Move { .. })));
            assert!(!p.is_dragging());

            let events = p.on_up(Vec2::new(40.0, 12.0), button, 0.1);
            assert_eq!(
                events,
                vec![PointerEvent::Up {
                    target: Some(9),
                    position: Vec2::new(40.0, 12.0),
                    button,
                }]
            );
            assert!(!p.buttons().back);
            assert!(!p.buttons().forward);
        }
    }

    #[test]
    fn side_button_does_not_interrupt_primary_drag_or_arm_double_click() {
        let mut p = state();
        p.on_down(Some(3), Vec2::new(0.0, 0.0), PointerButton::Left, 0.0);
        let _ = p.on_move(Vec2::new(20.0, 0.0));
        assert!(p.is_dragging());

        let down = p.on_down(Some(3), Vec2::new(25.0, 0.0), PointerButton::Back, 0.1);
        assert!(matches!(
            down,
            Some(PointerEvent::Down {
                button: PointerButton::Back,
                ..
            })
        ));
        let up = p.on_up(Vec2::new(25.0, 0.0), PointerButton::Back, 0.15);
        assert_eq!(
            up,
            vec![PointerEvent::Up {
                target: Some(3),
                position: Vec2::new(25.0, 0.0),
                button: PointerButton::Back,
            }]
        );
        assert!(p.is_dragging());
        assert_eq!(p.capture(), Some(3));

        let _ = p.on_up(Vec2::new(25.0, 0.0), PointerButton::Left, 0.2);
        p.on_down(Some(3), Vec2::new(10.0, 10.0), PointerButton::Forward, 1.0);
        p.on_up(Vec2::new(10.0, 10.0), PointerButton::Forward, 1.05);
        let left_down = p
            .on_down(Some(3), Vec2::new(10.0, 10.0), PointerButton::Left, 1.1)
            .unwrap();
        assert!(matches!(
            left_down,
            PointerEvent::Down { click_count: 1, .. }
        ));
    }

    #[test]
    fn drag_start_carries_initiating_button_for_left_right_and_middle() {
        for button in [
            PointerButton::Left,
            PointerButton::Right,
            PointerButton::Middle,
        ] {
            let mut p = state();
            p.on_down(Some(9), Vec2::new(10.0, 10.0), button, 0.0);
            let start = p.on_move(Vec2::new(25.0, 10.0));
            assert_eq!(
                start,
                Some(PointerEvent::DragStart {
                    target: 9,
                    position: Vec2::new(25.0, 10.0),
                    button,
                })
            );
        }
    }

    #[test]
    fn sync_buttons_heals_sticky_drag_when_physical_button_is_released() {
        let mut p = state();
        p.on_down(Some(4), Vec2::new(0.0, 0.0), PointerButton::Left, 0.0);
        let _ = p.on_move(Vec2::new(20.0, 0.0));
        assert!(p.is_dragging());
        assert_eq!(p.capture(), Some(4));

        let keep = p.sync_buttons(Buttons {
            left: true,
            right: true,
            ..Buttons::default()
        });
        assert_eq!(keep, None);
        assert!(p.is_dragging());
        assert!(p.buttons().right);

        let healed = p.sync_buttons(Buttons {
            right: true,
            ..Buttons::default()
        });
        assert_eq!(healed, Some(PointerEvent::CaptureLost { target: 4 }));
        assert!(!p.is_dragging());
        assert_eq!(p.capture(), None);
        assert_eq!(p.pressed(), None);
        assert!(!p.buttons().left);
        assert!(p.buttons().right);
    }

    #[test]
    fn single_click_cooldown_defaults_to_zero_and_allows_zero_dt_clicks() {
        assert_eq!(PointerConfig::default().single_click_cooldown_ms, 0);
        let mut p = state();
        let pos = Vec2::new(12.0, 12.0);
        assert!(p.on_down(Some(1), pos, PointerButton::Left, 1.0).is_some());
        let first_up = p.on_up(pos, PointerButton::Left, 1.0);
        assert!(
            first_up
                .iter()
                .any(|e| matches!(e, PointerEvent::Click { count: 1, .. }))
        );

        assert!(p.on_down(Some(1), pos, PointerButton::Left, 1.0).is_some());
        let second_up = p.on_up(pos, PointerButton::Left, 1.0);
        assert!(
            second_up
                .iter()
                .any(|e| matches!(e, PointerEvent::DoubleClick { target: 1, .. }))
        );
    }

    #[test]
    fn single_click_cooldown_suppresses_chatter_pair_without_polluting_double_click() {
        let mut p = PointerState::new(PointerConfig {
            single_click_cooldown_ms: 80,
            ..PointerConfig::default()
        });
        let pos = Vec2::new(20.0, 20.0);

        let d1 = p.on_down(Some(9), pos, PointerButton::Left, 1.000);
        assert!(matches!(
            d1,
            Some(PointerEvent::Down { click_count: 1, .. })
        ));
        let u1 = p.on_up(pos, PointerButton::Left, 1.020);
        assert!(u1.iter().any(|e| matches!(
            e,
            PointerEvent::Click {
                target: 9,
                count: 1,
                ..
            }
        )));

        assert!(p.is_left_click_in_cooldown(1.050));
        assert_eq!(p.on_down(Some(9), pos, PointerButton::Left, 1.050), None);
        assert_eq!(p.click_count(), 1);
        let u_chatter = p.on_up(pos, PointerButton::Left, 1.060);
        assert!(
            u_chatter.is_empty(),
            "suppressed chatter up must emit zero orphan events"
        );
        assert!(!p.buttons().left);

        assert!(!p.is_left_click_in_cooldown(1.100));

        let d2 = p.on_down(Some(9), pos, PointerButton::Left, 1.200);
        assert!(matches!(
            d2,
            Some(PointerEvent::Down { click_count: 2, .. })
        ));
        let u2 = p.on_up(pos, PointerButton::Left, 1.220);
        assert!(u2.iter().any(|e| matches!(
            e,
            PointerEvent::Click {
                target: 9,
                count: 2,
                ..
            }
        )));
        assert!(
            u2.iter()
                .any(|e| matches!(e, PointerEvent::DoubleClick { target: 9, .. }))
        );
    }

    #[test]
    fn single_click_cooldown_chatter_does_not_refresh_double_click_timestamp() {
        let mut p = PointerState::new(PointerConfig {
            single_click_cooldown_ms: 80,
            ..PointerConfig::default()
        });
        let pos = Vec2::new(20.0, 20.0);

        assert!(
            p.on_down(Some(9), pos, PointerButton::Left, 1.000)
                .is_some()
        );
        let _ = p.on_up(pos, PointerButton::Left, 1.020);

        assert_eq!(p.on_down(Some(9), pos, PointerButton::Left, 1.050), None);
        assert!(p.on_up(pos, PointerButton::Left, 1.060).is_empty());

        let d_late = p.on_down(Some(9), pos, PointerButton::Left, 1.520);
        assert!(matches!(
            d_late,
            Some(PointerEvent::Down { click_count: 1, .. })
        ));
        let u_late = p.on_up(pos, PointerButton::Left, 1.540);
        assert!(
            !u_late
                .iter()
                .any(|e| matches!(e, PointerEvent::DoubleClick { .. }))
        );
    }

    #[test]
    fn single_click_cooldown_does_not_record_anchor_after_drag() {
        let mut p = PointerState::new(PointerConfig {
            single_click_cooldown_ms: 120,
            ..PointerConfig::default()
        });
        assert!(
            p.on_down(Some(3), Vec2::new(0.0, 0.0), PointerButton::Left, 1.000)
                .is_some()
        );
        assert!(matches!(
            p.on_move(Vec2::new(10.0, 0.0)),
            Some(PointerEvent::DragStart { target: 3, .. })
        ));
        let drag_end = p.on_up(Vec2::new(10.0, 0.0), PointerButton::Left, 1.050);
        assert!(
            drag_end
                .iter()
                .any(|e| matches!(e, PointerEvent::DragEnd { target: 3, .. }))
        );

        assert!(!p.is_left_click_in_cooldown(1.060));
        let next = p.on_down(Some(3), Vec2::new(10.0, 0.0), PointerButton::Left, 1.060);
        assert!(matches!(
            next,
            Some(PointerEvent::Down {
                target: Some(3),
                ..
            })
        ));
    }

    #[test]
    fn single_click_cooldown_exempts_non_left_buttons() {
        let mut p = PointerState::new(PointerConfig {
            single_click_cooldown_ms: 100,
            ..PointerConfig::default()
        });
        let pos = Vec2::new(15.0, 15.0);

        assert!(
            p.on_down(Some(5), pos, PointerButton::Left, 1.000)
                .is_some()
        );
        let _ = p.on_up(pos, PointerButton::Left, 1.010);
        assert!(p.is_left_click_in_cooldown(1.020));

        for (idx, button) in [
            PointerButton::Right,
            PointerButton::Middle,
            PointerButton::Back,
            PointerButton::Forward,
        ]
        .into_iter()
        .enumerate()
        {
            let t = 1.020 + (idx as f64) * 0.010;
            let down = p.on_down(Some(5), pos, button, t);
            assert!(
                matches!(down, Some(PointerEvent::Down { button: b, .. }) if b == button),
                "non-left button {button:?} must be exempt from single-click cooldown"
            );
            let up = p.on_up(pos, button, t + 0.005);
            assert!(
                up.iter()
                    .any(|e| matches!(e, PointerEvent::Up { button: b, .. } if *b == button)),
                "non-left button {button:?} release must not be swallowed"
            );
        }
    }

    #[test]
    fn single_click_cooldown_heals_on_cancel_and_reset_click_sequence() {
        let mut p = PointerState::new(PointerConfig {
            single_click_cooldown_ms: 100,
            ..PointerConfig::default()
        });
        let pos = Vec2::new(10.0, 10.0);

        assert!(
            p.on_down(Some(1), pos, PointerButton::Left, 1.000)
                .is_some()
        );
        let _ = p.on_up(pos, PointerButton::Left, 1.010);
        assert_eq!(p.on_down(Some(1), pos, PointerButton::Left, 1.030), None);
        assert_eq!(p.cancel(), None);
        assert!(!p.buttons().left);
        assert!(!p.is_left_click_in_cooldown(1.040));
        assert!(
            p.on_down(Some(1), pos, PointerButton::Left, 1.040)
                .is_some()
        );
        let _ = p.on_up(pos, PointerButton::Left, 1.050);

        assert!(p.is_left_click_in_cooldown(1.060));
        p.reset_click_sequence();
        assert!(!p.is_left_click_in_cooldown(1.060));
        assert!(
            p.on_down(Some(1), pos, PointerButton::Left, 1.060)
                .is_some()
        );
    }

    #[test]
    fn single_click_cooldown_heals_stale_suppression_when_paired_up_is_lost() {
        let mut p = PointerState::new(PointerConfig {
            single_click_cooldown_ms: 80,
            ..PointerConfig::default()
        });
        let pos = Vec2::new(16.0, 16.0);

        assert!(
            p.on_down(Some(7), pos, PointerButton::Left, 1.000)
                .is_some()
        );
        let _ = p.on_up(pos, PointerButton::Left, 1.010);
        assert_eq!(p.on_down(Some(7), pos, PointerButton::Left, 1.030), None);

        let next_down = p.on_down(Some(7), pos, PointerButton::Left, 1.150);
        assert!(matches!(
            next_down,
            Some(PointerEvent::Down {
                target: Some(7),
                click_count: 2,
                ..
            })
        ));
        let next_up = p.on_up(pos, PointerButton::Left, 1.160);
        assert!(next_up.iter().any(|e| matches!(
            e,
            PointerEvent::Click {
                target: 7,
                count: 2,
                ..
            }
        )));
        assert!(
            next_up
                .iter()
                .any(|e| matches!(e, PointerEvent::DoubleClick { target: 7, .. }))
        );
    }

    #[test]
    fn single_click_cooldown_sync_buttons_clears_suppression_when_left_physically_up() {
        let mut p = PointerState::new(PointerConfig {
            single_click_cooldown_ms: 80,
            ..PointerConfig::default()
        });
        let pos = Vec2::new(16.0, 16.0);

        assert!(
            p.on_down(Some(8), pos, PointerButton::Left, 1.000)
                .is_some()
        );
        let _ = p.on_up(pos, PointerButton::Left, 1.010);
        assert_eq!(p.on_down(Some(8), pos, PointerButton::Left, 1.030), None);
        assert!(p.buttons().left);

        assert_eq!(p.sync_buttons(Buttons::default()), None);
        assert!(!p.buttons().left);
        let up = p.on_up(pos, PointerButton::Left, 1.040);
        assert!(up.iter().any(|e| matches!(
            e,
            PointerEvent::Up {
                button: PointerButton::Left,
                ..
            }
        )));
    }

    #[test]
    fn pointer_state_guards_non_finite_positions_and_clock_rollback() {
        let mut p = state();
        let pos = Vec2::new(20.0, 30.0);
        let _ = p.on_down(Some(1), pos, PointerButton::Left, 10.0);
        assert_eq!(p.on_move(Vec2::new(f32::NAN, 30.0)), None);
        assert_eq!(p.on_move(Vec2::new(20.0, f32::INFINITY)), None);
        assert_eq!(p.position(), pos);

        let up = p.on_up(Vec2::new(f32::NAN, f32::NAN), PointerButton::Left, 10.1);
        assert!(matches!(up[0], PointerEvent::Up { position, .. } if position == pos));

        let second = p.on_down(Some(1), pos, PointerButton::Left, 9.9);
        assert!(matches!(
            second,
            Some(PointerEvent::Down { click_count: 1, .. })
        ));
    }

    #[test]
    fn double_click_second_press_tolerates_jitter_within_double_click_slop() {
        let mut p = state();
        let origin = Vec2::new(100.0, 100.0);
        assert!(
            p.on_down(Some(42), origin, PointerButton::Left, 1.0)
                .is_some()
        );
        let _ = p.on_up(origin, PointerButton::Left, 1.05);

        let down2 = p
            .on_down(Some(42), Vec2::new(101.0, 100.0), PointerButton::Left, 1.15)
            .expect("second down");
        assert!(matches!(down2, PointerEvent::Down { click_count: 2, .. }));

        let jitter = p
            .on_move(Vec2::new(104.5, 100.0))
            .expect("sub-double-click-slop move");
        assert!(
            matches!(jitter, PointerEvent::Move { .. }),
            "3.5px jitter during second press of a double-click must not prematurely start drag: {jitter:?}"
        );
        assert!(!p.is_dragging());

        let up2 = p.on_up(Vec2::new(104.5, 100.0), PointerButton::Left, 1.20);
        assert!(
            up2.iter()
                .any(|e| matches!(e, PointerEvent::DoubleClick { target: 42, .. })),
            "second release after sub-double-click-slop jitter must still emit DoubleClick: {up2:?}"
        );
    }
}
