//! 指针捕获与点击/拖拽状态机。
//!
//! 一旦开始拖拽，指针即被**捕获**：后续所有移动与释放事件都会路由到
//! 被捕获的节点，即使光标离开窗口或划过其他无关控件亦然。这一条规则
//! 保证了滚动条滑块、框选与画布平移在快速移动下的稳定表现，也正是本模块
//! 统一管理拖拽决策而非交由各控件自行处理的原因。
//!
//!
//!
//! 时间以 `f64` 秒数显式传入，而非直接读取系统时钟，从而使整个状态机
//! 具有完全的确定性，并可在无头测试框架中重放。

#![forbid(unsafe_op_in_unsafe_fn)]

use unbound_math::Vec2;

/// 产生该事件的鼠标按键。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PointerButton {
    Left,
    Right,
    Middle,
    /// 鼠标后退侧键（例如 Win32 `XBUTTON1`）。
    Back,
    /// 鼠标前进侧键（例如 Win32 `XBUTTON2`）。
    Forward,
}

/// 当前处于按住状态的按键掩码。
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

/// 输入层向外发送的所有指针事件。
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
    /// Emitted when a pointer drag gesture finishes on button release.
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
    /// 捕获被强制收回（窗口失焦、按下 Escape 或目标节点被移除）。
    CaptureLost {
        target: u64,
    },
}

impl PointerEvent {
    /// 事件关联的目标节点（若有）。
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

/// 时间与距离阈值配置。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PointerConfig {
    /// 按下后移动多少距离才判定为开始拖拽。
    pub drag_slop: f32,
    /// 双击两次点击之间的最大时间间隔（单位：秒）。
    pub double_click_window: f64,
    /// 双击两次点击之间的最大允许位移。
    pub double_click_slop: f32,
    /// 左键单击误触冷却时长（单位：毫秒，`0` 表示关闭）。
    ///
    /// 仅覆盖 [`PointerButton::Left`]；在上一次有效非拖拽左键释放后的冷却窗口内，
    /// 新到达的左键按下会被拦截并与后续释放成对吞噬，防止鼠标微动抖动连击误触。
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

/// 单指针状态机。
#[derive(Clone, Debug)]
pub struct PointerState {
    config: PointerConfig,
    position: Vec2,
    down_position: Vec2,
    pressed: Option<u64>,
    /// 启动当前交互的按键。
    ///
    /// 只有该按键的释放才能结束当前交互：在主键按住期间释放次键
    /// 绝不能中止拖拽。
    press_button: Option<PointerButton>,
    capture: Option<u64>,
    dragging: bool,
    buttons: Buttons,
    click_count: u8,
    last_click_time: f64,
    last_click_position: Vec2,
    last_click_target: Option<u64>,
    /// 最近一次有效非拖拽左键释放的单调时间戳（单位：秒，用于左键单击误触冷却判定）。
    last_left_click_up_time: f64,
    /// 当前左键按下是否已被单击误触冷却拦截，需在配对左键释放到达时成对吞噬。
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

    /// 返回当前生效的指针配置。
    #[must_use]
    pub const fn config(&self) -> PointerConfig {
        self.config
    }

    /// 运行时覆写指针配置。
    pub fn set_config(&mut self, config: PointerConfig) {
        self.config = config;
    }

    /// 返回当前生效的左键单击误触冷却时长（毫秒，`0` 表示关闭）。
    #[must_use]
    pub const fn single_click_cooldown_ms(&self) -> u32 {
        self.config.single_click_cooldown_ms
    }

    /// 运行时热更新左键单击误触冷却时长（毫秒，`0` 表示关闭）。
    pub fn set_single_click_cooldown_ms(&mut self, cooldown_ms: u32) {
        self.config.single_click_cooldown_ms = cooldown_ms;
    }

    /// 判定给定单调时间戳 `now`（秒）是否仍处于上一次有效非拖拽左键释放的冷却窗口内。
    ///
    /// 纯确定性判定，不读取任何系统时钟；当冷却关闭（`0ms`）、尚无有效释放锚点
    /// 或时间戳回退（`dt < 0.0`）时一律返回 `false`。
    #[must_use]
    pub fn is_left_click_in_cooldown(&self, now: f64) -> bool {
        if self.config.single_click_cooldown_ms == 0 || !self.last_left_click_up_time.is_finite() {
            return false;
        }
        let cooldown_s = f64::from(self.config.single_click_cooldown_ms) / 1000.0;
        let dt = now - self.last_left_click_up_time;
        dt >= 0.0 && dt < cooldown_s
    }

    /// 显式记录一次外部已完成的有效非拖拽左键释放锚点（如左键鼠标快捷键消费释放后）。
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

    /// 当前按下周期累计的点击次数。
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

    /// 在 `target` 上按下按键。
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
            // 冷却期内拦截左键微动按下，不刷新双击时间与点击计数，等待配对释放成对吞噬。
            self.suppressed_left_chatter_down = true;
            return None;
        }
        if matches!(
            button,
            PointerButton::Right | PointerButton::Back | PointerButton::Forward
        ) {
            // 次键与导航侧键不得干扰左键双击计时器：先右键或侧键再左键属于不同手势。
            // 若主键拖拽已在进行中，则保留原捕获，次键/侧键仅上报自身事件。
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
        // 双击判定只属于左键：次键（中键、右键）的按下与释放都不得
        // 写入左键双击所用的时间、位置与目标。
        //
        if button == PointerButton::Left {
            // 正常放行新的左键按下时自愈清零残余冷却抑制标记，避免前序配对释放丢失导致卡死。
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

    /// 指针移动。每次最多返回一个事件：发生状态转换的那一帧上报
    /// `DragStart` 而非 `Drag`，使消费方不会同时收到两者。
    pub fn on_move(&mut self, position: Vec2) -> Option<PointerEvent> {
        if !position.x.is_finite() || !position.y.is_finite() {
            return None;
        }
        let delta = position - self.position;
        self.position = position;
        if let Some(target) = self.pressed {
            if !self.dragging {
                let drag_slop = if self.config.drag_slop.is_finite() {
                    self.config.drag_slop.max(0.0)
                } else {
                    0.0
                };
                // Left, middle, and right buttons can cross the drag threshold;
                // navigation side buttons stay non-draggable.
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
        // 非捕获移动时 `self.capture` 为 `None`，由 `InputRouter::pointer_move` 回填真实命中目标。
        Some(PointerEvent::Move {
            position,
            delta,
            target: self.capture,
        })
    }

    /// 指针释放。
    ///
    /// 返回 `Up` 事件；若该按压从未演变为拖拽，则紧随其后返回 `Click`
    /// （若为连续第二次点击，则附带 `DoubleClick`）。
    pub fn on_up(&mut self, position: Vec2, button: PointerButton, now: f64) -> Vec<PointerEvent> {
        let position = Self::sanitize_position(position, self.position);
        self.position = position;
        self.buttons.set(button, false);
        if button == PointerButton::Left && self.suppressed_left_chatter_down {
            // 成对吞噬被冷却拦截的左键释放，绝不发射孤儿 Up/Click/DoubleClick，也不刷新冷却锚点。
            self.suppressed_left_chatter_down = false;
            return Vec::new();
        }
        // 只有启动当前交互的按键才能结束它。在主键按住期间释放
        // **次键**绝不能结束拖拽：用户此时仍按住左键在拖拽。
        //
        if self.press_button != Some(button) {
            let events = vec![PointerEvent::Up {
                target: self.pressed,
                position,
                button,
            }];
            // 次键释放不构成点击，且不得触动双击计时器，
            // 否则先右键再左键会被误判为双击。
            //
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
            // 仅在有效非拖拽左键释放时写入单击冷却锚点；拖拽结束不写入锚点。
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

    /// 按物理按键位掩码同步 `buttons`；若当前主导按压键物理上已松开，则自愈取消捕获与拖拽。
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

    /// 中止当前交互（窗口失焦、按下 Escape 或目标节点被移除）。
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

    /// 重置待配对的点击计数与左键单击误触冷却状态。
    ///
    /// 当释放位置落在原按下目标之外、路由器扣留点击事件时调用：
    /// 既然未派发点击，下一次按下必须从 1 重新计数，而非触发幽灵双击。
    ///
    pub fn reset_click_sequence(&mut self) {
        self.click_count = 0;
        self.last_click_time = f64::NEG_INFINITY;
        self.last_click_target = None;
        self.suppressed_left_chatter_down = false;
        self.last_left_click_up_time = f64::NEG_INFINITY;
    }

    /// 在未发生按下的情况下直接接管捕获（例如滚动条滑块抓取）。
    ///
    /// 原捕获持有者会被逐出并收到通知：若捕获悄无声息地消失而未触发
    /// `CaptureLost`，原持有者将卡死在拖拽状态中。
    ///
    pub fn grab(&mut self, target: u64) -> Option<PointerEvent> {
        let previous = self.capture.replace(target)?;
        if previous == target {
            return None;
        }
        Some(PointerEvent::CaptureLost { target: previous })
    }

    /// 释放捕获但保留按键状态。
    ///
    /// 通知原持有者其已失去捕获。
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
        // Sub-slop movement stays a Move so short presses remain context-menu clicks.
        let sub = p.on_move(Vec2::new(1.5, 0.0)).unwrap();
        assert!(matches!(
            sub,
            PointerEvent::Move {
                target: Some(1),
                ..
            }
        ));
        assert!(!p.is_dragging());

        // Crossing the drag slop starts a right-button drag stream.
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

    /// 次键按下会被捕获以便释放时拥有目标，但它不产生点击：
    /// 运行时将其转换为上下文菜单请求。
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

    /// 中键与主键一样拥有拖拽权（用于画布平移），但永不合成点击事件。
    ///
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

    /// 释放次键绝不能中止主键拖拽。
    ///
    /// 用户仍按住左键并继续拖拽：交互持续进行，捕获不会被释放。
    ///
    #[test]
    fn releasing_the_secondary_button_does_not_abort_the_drag() {
        let mut p = state();
        p.on_down(Some(3), Vec2::new(0.0, 0.0), PointerButton::Left, 0.0);
        p.on_move(Vec2::new(30.0, 0.0));
        assert!(p.is_dragging());
        // 左键按住期间，右键完成一次按下与释放。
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
        // 拖拽依然持续上报 Drag 事件。
        let event = p.on_move(Vec2::new(60.0, 0.0)).unwrap();
        assert!(matches!(event, PointerEvent::Drag { .. }));
    }

    /// 次键释放绝不能触动双击计时器。
    ///
    /// 否则在同一目标上先右键再左键会被误判为双击。
    ///
    #[test]
    fn a_secondary_release_does_not_create_a_double_click() {
        let mut p = state();
        p.on_down(Some(3), Vec2::new(10.0, 10.0), PointerButton::Right, 0.0);
        p.on_up(Vec2::new(10.0, 10.0), PointerButton::Right, 0.05);
        // 紧随其后的左键点击必须是单击，而非双击。
        p.on_down(Some(3), Vec2::new(10.0, 10.0), PointerButton::Left, 0.1);
        let events = p.on_up(Vec2::new(10.0, 10.0), PointerButton::Left, 0.15);
        assert!(
            events
                .iter()
                .all(|e| !matches!(e, PointerEvent::DoubleClick { .. })),
            "a right-click must not arm the double-click: {events:?}"
        );
    }

    /// 右键的按下与释放都不得写入左键双击计时。
    ///
    /// 先完成一次左键单击（计数为 1），超过双击窗口后再右键，
    /// 紧接着在 0.5 秒内左键单击：它必须是全新的单击，而非双击。
    ///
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

    /// 抢占或释放捕获时必须通知前一个持有者。
    ///
    /// 若捕获消失却未收到 `CaptureLost`，原持有者会卡死在拖拽状态中。
    ///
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

            // 侧键按住期间移动不应进入拖拽状态。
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

        // 拖拽途中按下并释放后退侧键，不得中止左键拖拽捕获。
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

        // 结束左键拖拽后，按下并释放前进侧键，随后左键点击不得被误判为双击。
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

        // 物理状态仍按住左键（并额外按下右键）时不得误取消左键拖拽。
        let keep = p.sync_buttons(Buttons {
            left: true,
            right: true,
            ..Buttons::default()
        });
        assert_eq!(keep, None);
        assert!(p.is_dragging());
        assert!(p.buttons().right);

        // 主导左键在物理位掩码中归零（例如释放事件被外部吞掉），立即自愈返回 CaptureLost。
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

        // 1. 首次有效单击：Down=1.000, Up=1.020（冷却锚点=1.020，双击基准=1.000）。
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

        // 2. 冷却期内（dt = 30ms < 80ms）微动连击：Down 被拦截，配对 Up 被成对吞噬。
        assert!(p.is_left_click_in_cooldown(1.050));
        assert_eq!(p.on_down(Some(9), pos, PointerButton::Left, 1.050), None);
        assert_eq!(p.click_count(), 1);
        let u_chatter = p.on_up(pos, PointerButton::Left, 1.060);
        assert!(
            u_chatter.is_empty(),
            "suppressed chatter up must emit zero orphan events"
        );
        assert!(!p.buttons().left);

        // 3. 被吞噬的微动不得推进冷却锚点：1.020 + 0.080 = 1.100 即解除冷却，而非 1.060 + 0.080。
        assert!(!p.is_left_click_in_cooldown(1.100));

        // 4. 冷却外且在双击窗口内（1.200 - 1.000 = 200ms <= 500ms）：正常触发 DoubleClick。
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

        // 首次点击在 t=1.000..1.020，双击窗口在 1.500 过期。
        assert!(
            p.on_down(Some(9), pos, PointerButton::Left, 1.000)
                .is_some()
        );
        let _ = p.on_up(pos, PointerButton::Left, 1.020);

        // 1.050 触发微动被拦截；它不得把 last_click_time 刷新到 1.050。
        assert_eq!(p.on_down(Some(9), pos, PointerButton::Left, 1.050), None);
        assert!(p.on_up(pos, PointerButton::Left, 1.060).is_empty());

        // 1.520 距离首次点击 520ms (> 500ms)，但距离被拦截微动仅 470ms；应按新单击计数 1。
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

        // 拖拽结束后立即点击（dt = 10ms < 120ms）不得被误杀。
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

        // 先产生一次左键有效点击以激活冷却锚点（t=1.010）。
        assert!(
            p.on_down(Some(5), pos, PointerButton::Left, 1.000)
                .is_some()
        );
        let _ = p.on_up(pos, PointerButton::Left, 1.010);
        assert!(p.is_left_click_in_cooldown(1.020));

        // 冷却期内右键、中键、后退侧键、前进侧键均完全豁免。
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

        // 1. cancel() 同步清理冷却锚点与已拦截的按下抑制状态。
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

        // 2. reset_click_sequence() 同步清理冷却锚点与抑制状态。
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

        // 1. 首次单击写入冷却锚点（t=1.010），随后冷却内微动按下（t=1.030）被拦截但故意丢失配对 Up。
        assert!(
            p.on_down(Some(7), pos, PointerButton::Left, 1.000)
                .is_some()
        );
        let _ = p.on_up(pos, PointerButton::Left, 1.010);
        assert_eq!(p.on_down(Some(7), pos, PointerButton::Left, 1.030), None);

        // 2. 冷却期满后直接到达新的正常左键按下（t=1.150）：on_down 必须自愈清零抑制标记，
        // 使后续正常释放（t=1.160）正常派发 Up 与 Click/DoubleClick 而非被残余标记误吞。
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

        // 首次单击后触发冷却拦截并故意丢失配对 Up。
        assert!(
            p.on_down(Some(8), pos, PointerButton::Left, 1.000)
                .is_some()
        );
        let _ = p.on_up(pos, PointerButton::Left, 1.010);
        assert_eq!(p.on_down(Some(8), pos, PointerButton::Left, 1.030), None);
        assert!(p.buttons().left);

        // 外部物理位掩码同步显示左键已松开：立即清零残余抑制标记，后续 Up 正常按无按压释放处理。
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
        // Malformed NaN/Inf move is dropped without poisoning stored position.
        assert_eq!(p.on_move(Vec2::new(f32::NAN, 30.0)), None);
        assert_eq!(p.on_move(Vec2::new(20.0, f32::INFINITY)), None);
        assert_eq!(p.position(), pos);

        // Non-finite release falls back to last valid position.
        let up = p.on_up(Vec2::new(f32::NAN, f32::NAN), PointerButton::Left, 10.1);
        assert!(matches!(up[0], PointerEvent::Up { position, .. } if position == pos));

        // Clock rollback (now < last_click_time) must not trigger a spurious double-click.
        let second = p.on_down(Some(1), pos, PointerButton::Left, 9.9);
        assert!(matches!(
            second,
            Some(PointerEvent::Down { click_count: 1, .. })
        ));
    }
}
