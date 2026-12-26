use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};

use crate::{AppKey, Modifiers};

pub const DEFAULT_GESTURE_LEASE_TIMEOUT_MS: u64 = 30_000;

const EDGE_ANCHOR_MAX_INSET_DP: f32 = 8.0;

const EDGE_ANCHOR_INSET_RATIO: f32 = 0.1;

const TAB_BAR_ANCHOR_MAX_Y_DP: f32 = 18.0;

const OUTSIDE_ZERO_FALLBACK_DP: f32 = 32.0;

#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum SemanticAnchor {
    #[default]
    Center,
    LeftEdge,
    RightEdge,
    TopEdge,
    BottomEdge,
    TabBar,
    Gutter,
}

impl SemanticAnchor {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Center => "center",
            Self::LeftEdge => "left-edge",
            Self::RightEdge => "right-edge",
            Self::TopEdge => "top-edge",
            Self::BottomEdge => "bottom-edge",
            Self::TabBar => "tab-bar",
            Self::Gutter => "gutter",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        let normalized = raw.trim().to_ascii_lowercase().replace(['-', '_'], "");
        match normalized.as_str() {
            "" | "center" => Ok(Self::Center),
            "leftedge" | "left" => Ok(Self::LeftEdge),
            "rightedge" | "right" => Ok(Self::RightEdge),
            "topedge" | "top" => Ok(Self::TopEdge),
            "bottomedge" | "bottom" => Ok(Self::BottomEdge),
            "tabbar" => Ok(Self::TabBar),
            "gutter" => Ok(Self::Gutter),
            _ => Err(format!("unknown semantic anchor `{raw}`")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SemanticAnchorTarget {
    Node {
        node: u64,
        #[serde(default)]
        anchor: SemanticAnchor,
        #[serde(default)]
        offset_dp: [f32; 2],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<u64>,
    },
    OutsideWindow {
        window: u64,
        dx: f32,
        dy: f32,
    },
    RawWindowPoint {
        window: u64,
        x: f32,
        y: f32,
    },
}

impl SemanticAnchorTarget {
    #[must_use]
    pub const fn node(node: u64) -> Self {
        Self::Node {
            node,
            anchor: SemanticAnchor::Center,
            offset_dp: [0.0, 0.0],
            window: None,
        }
    }

    #[must_use]
    pub const fn node_anchor(node: u64, anchor: SemanticAnchor) -> Self {
        Self::Node {
            node,
            anchor,
            offset_dp: [0.0, 0.0],
            window: None,
        }
    }

    #[must_use]
    pub const fn node_with_offset(node: u64, anchor: SemanticAnchor, offset_dp: [f32; 2]) -> Self {
        Self::Node {
            node,
            anchor,
            offset_dp,
            window: None,
        }
    }

    #[must_use]
    pub const fn outside_window(window: u64, dx: f32, dy: f32) -> Self {
        Self::OutsideWindow { window, dx, dy }
    }

    #[must_use]
    pub const fn raw_window_point(window: u64, x: f32, y: f32) -> Self {
        Self::RawWindowPoint { window, x, y }
    }
}

#[must_use]
pub fn resolve_anchor_point(rect: Rect, anchor: SemanticAnchor, offset: [f32; 2]) -> Vec2 {
    let min = rect.min();
    let max = rect.max();
    let center = rect.center();
    let width = rect.width().max(0.0);
    let height = rect.height().max(0.0);
    let inset_x = (width * EDGE_ANCHOR_INSET_RATIO).min(EDGE_ANCHOR_MAX_INSET_DP);
    let inset_y = (height * EDGE_ANCHOR_INSET_RATIO).min(EDGE_ANCHOR_MAX_INSET_DP);

    let base = match anchor {
        SemanticAnchor::Center | SemanticAnchor::Gutter => center,
        SemanticAnchor::LeftEdge => Vec2::new(min.x + inset_x, center.y),
        SemanticAnchor::RightEdge => Vec2::new(max.x - inset_x, center.y),
        SemanticAnchor::TopEdge => Vec2::new(center.x, min.y + inset_y),
        SemanticAnchor::BottomEdge => Vec2::new(center.x, max.y - inset_y),
        SemanticAnchor::TabBar => {
            let tab_y = min.y + (height * 0.25).min(TAB_BAR_ANCHOR_MAX_Y_DP);
            Vec2::new(center.x, tab_y)
        }
    };

    Vec2::new(base.x + offset[0], base.y + offset[1])
}

#[must_use]
pub fn resolve_outside_window_point(window_rect: Rect, dx: f32, dy: f32) -> Vec2 {
    let min = window_rect.min();
    let max = window_rect.max();
    let center = window_rect.center();

    if dx == 0.0 && dy == 0.0 {
        return Vec2::new(max.x + OUTSIDE_ZERO_FALLBACK_DP, center.y);
    }

    let x = if dx < 0.0 {
        min.x + dx
    } else if dx > 0.0 {
        max.x + dx
    } else {
        center.x
    };

    let y = if dy < 0.0 {
        min.y + dy
    } else if dy > 0.0 {
        max.y + dy
    } else {
        center.y
    };

    Vec2::new(x, y)
}

#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum GesturePointerButton {
    #[default]
    Left,
    Right,
    Middle,
}

impl GesturePointerButton {
    #[must_use]
    pub const fn to_pointer_button(self) -> PointerButton {
        match self {
            Self::Left => PointerButton::Left,
            Self::Right => PointerButton::Right,
            Self::Middle => PointerButton::Middle,
        }
    }
}

impl From<PointerButton> for GesturePointerButton {
    fn from(button: PointerButton) -> Self {
        match button {
            PointerButton::Right => Self::Right,
            PointerButton::Middle => Self::Middle,
            PointerButton::Left | PointerButton::Back | PointerButton::Forward => Self::Left,
        }
    }
}

const fn default_move_steps() -> usize {
    4
}

const fn default_key_pressed() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum StagedGestureAction {
    Begin {
        target: SemanticAnchorTarget,
        #[serde(default)]
        button: GesturePointerButton,
    },
    Move {
        target: SemanticAnchorTarget,
        #[serde(default = "default_move_steps")]
        steps: usize,
    },
    Hover {
        ms: u64,
    },
    Modifier {
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        meta: bool,
    },
    Key {
        key: String,
        #[serde(default = "default_key_pressed")]
        pressed: bool,
    },
    Wheel {
        #[serde(default)]
        dx: f32,
        #[serde(default)]
        dy: f32,
    },
    Status,
    Commit,
    Cancel,
}

impl StagedGestureAction {
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Begin { .. } => "begin",
            Self::Move { .. } => "move",
            Self::Hover { .. } => "hover",
            Self::Modifier { .. } => "modifier",
            Self::Key { .. } => "key",
            Self::Wheel { .. } => "wheel",
            Self::Status => "status",
            Self::Commit => "commit",
            Self::Cancel => "cancel",
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DragModifiersSnapshot {
    pub alt: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub meta: bool,
}

impl DragModifiersSnapshot {
    #[must_use]
    pub const fn to_modifiers(self) -> Modifiers {
        Modifiers {
            shift: self.shift,
            ctrl: self.ctrl,
            alt: self.alt,
            meta: self.meta,
        }
    }
}

impl From<Modifiers> for DragModifiersSnapshot {
    fn from(m: Modifiers) -> Self {
        Self {
            alt: m.alt,
            ctrl: m.ctrl,
            shift: m.shift,
            meta: m.meta,
        }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DockCandidateSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_window: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_node: Option<u64>,
    pub zone: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_bounds: Option<[f32; 4]>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DropNegotiationSnapshot {
    pub decision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DragWindowSummary {
    pub id: u64,
    pub title: String,
    pub purpose: String,
    pub bounds: [f32; 4],
    pub z_order: u32,
    pub visible: bool,
    pub focused: bool,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DragDiagnosticsSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_drag_kind: Option<String>,
    pub pointer_screen: [f32; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_window: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_local: Option<[f32; 2]>,
    pub occluded_by_external: bool,
    pub modifiers: DragModifiersSnapshot,
    #[serde(default)]
    pub nesting_breadcrumb: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dock_candidate: Option<DockCandidateSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop_negotiation: Option<DropNegotiationSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hud_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hud_position: Option<[f32; 2]>,
    #[serde(default)]
    pub windows: Vec<DragWindowSummary>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GestureCancelReason {
    ExplicitCancel,
    LeaseExpired,
    OrphanReentry,
    HumanPointerPreempt,
    HumanEscapePreempt,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum GestureLeaseVerdict {
    Active { remaining_ms: u64 },
    Expired { overdue_ms: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GestureLeaseState {
    pub session_id: String,
    pub started_at_ms: u64,
    pub last_activity_ms: u64,
    pub timeout_ms: u64,
}

impl GestureLeaseState {
    #[must_use]
    pub fn new(session_id: impl Into<String>, now_ms: u64, timeout_ms: u64) -> Self {
        Self {
            session_id: session_id.into(),
            started_at_ms: now_ms,
            last_activity_ms: now_ms,
            timeout_ms,
        }
    }

    #[must_use]
    pub fn with_default_timeout(session_id: impl Into<String>, now_ms: u64) -> Self {
        Self::new(session_id, now_ms, DEFAULT_GESTURE_LEASE_TIMEOUT_MS)
    }

    pub fn renew(&mut self, now_ms: u64) {
        self.last_activity_ms = self.last_activity_ms.max(now_ms);
    }

    #[must_use]
    pub fn evaluate(&self, now_ms: u64) -> GestureLeaseVerdict {
        let elapsed = now_ms.saturating_sub(self.last_activity_ms);
        if elapsed >= self.timeout_ms {
            GestureLeaseVerdict::Expired {
                overdue_ms: elapsed - self.timeout_ms,
            }
        } else {
            GestureLeaseVerdict::Active {
                remaining_ms: self.timeout_ms - elapsed,
            }
        }
    }

    #[must_use]
    pub fn is_expired(&self, now_ms: u64) -> bool {
        matches!(self.evaluate(now_ms), GestureLeaseVerdict::Expired { .. })
    }

    #[must_use]
    pub fn remaining_ms(&self, now_ms: u64) -> u64 {
        match self.evaluate(now_ms) {
            GestureLeaseVerdict::Active { remaining_ms } => remaining_ms,
            GestureLeaseVerdict::Expired { .. } => 0,
        }
    }
}

pub fn parse_gesture_key(raw: &str) -> Result<AppKey, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("empty gesture key name".to_owned());
    }
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "esc" | "escape" => return Ok(AppKey::Escape),
        "tab" => return Ok(AppKey::Tab),
        "enter" | "return" => return Ok(AppKey::Enter),
        "space" => return Ok(AppKey::Space),
        "backspace" => return Ok(AppKey::Backspace),
        "delete" | "del" => return Ok(AppKey::Delete),
        "insert" | "ins" => return Ok(AppKey::Insert),
        "left" | "arrowleft" => return Ok(AppKey::Left),
        "right" | "arrowright" => return Ok(AppKey::Right),
        "up" | "arrowup" => return Ok(AppKey::Up),
        "down" | "arrowdown" => return Ok(AppKey::Down),
        "home" => return Ok(AppKey::Home),
        "end" => return Ok(AppKey::End),
        "pageup" | "pgup" => return Ok(AppKey::PageUp),
        "pagedown" | "pgdn" => return Ok(AppKey::PageDown),
        "contextmenu" => return Ok(AppKey::ContextMenu),
        "capslock" => return Ok(AppKey::CapsLock),
        "copy" => return Ok(AppKey::Copy),
        "cut" => return Ok(AppKey::Cut),
        "paste" => return Ok(AppKey::Paste),
        "undo" => return Ok(AppKey::Undo),
        "redo" => return Ok(AppKey::Redo),
        _ => {}
    }

    if let Some(num) = lower.strip_prefix('f').and_then(|s| s.parse::<u8>().ok()) {
        if (1..=24).contains(&num) {
            return Ok(AppKey::F(num));
        }
    }

    let mut chars = trimmed.chars();
    if let (Some(ch), None) = (chars.next(), chars.next()) {
        return Ok(AppKey::Character(ch));
    }

    Err(format!("unsupported gesture key `{raw}`"))
}
