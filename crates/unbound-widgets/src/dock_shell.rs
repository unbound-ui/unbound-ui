use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{FocusId, HitLayer, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::primitive::surface;
use crate::splitter_bar::splitter_cursor;
use crate::switch::CONTROL_LAYER;
use crate::{ScrollAxis, WidgetOutput};

pub const DOCK_SHELL_MIN_SIDE_SIZE: f32 = 240.0;
pub const DOCK_SHELL_MIN_BOTTOM_SIZE: f32 = 180.0;
pub const DOCK_SHELL_DEFAULT_SIDE_SIZE: f32 = 420.0;
pub const DOCK_SHELL_DEFAULT_BOTTOM_SIZE: f32 = 300.0;
pub const DOCK_SHELL_MAX_VIEWPORT_RATIO: f32 = 0.70;
pub const DOCK_SHELL_RESIZE_HANDLE_THICKNESS: f32 = 4.0;
pub const DOCK_SHELL_UNDOCKED_DEFAULT_SIZE: Vec2 = Vec2::new(960.0, 640.0);
pub const DOCK_SHELL_WIDE_BREAKPOINT: f32 = 640.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DockShellMode {
    #[default]
    Right,
    Bottom,
    Left,
    Undocked,
}

impl DockShellMode {
    pub const THREE_STATES: [Self; 3] = [Self::Right, Self::Bottom, Self::Undocked];
    pub const ALL: [Self; 4] = [Self::Right, Self::Bottom, Self::Left, Self::Undocked];

    #[must_use]
    pub const fn is_docked(self) -> bool {
        !matches!(self, Self::Undocked)
    }

    #[must_use]
    pub const fn is_undocked(self) -> bool {
        matches!(self, Self::Undocked)
    }

    #[must_use]
    pub const fn is_side_dock(self) -> bool {
        matches!(self, Self::Right | Self::Left)
    }

    #[must_use]
    pub const fn next_three_state(self) -> Self {
        match self {
            Self::Right | Self::Left => Self::Bottom,
            Self::Bottom => Self::Undocked,
            Self::Undocked => Self::Right,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DockShellFocusPolicy {
    #[default]
    PreserveControl,
    ResetToContainerOnWindowChange,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockShellConfig {
    pub min_side_size: f32,
    pub min_bottom_size: f32,
    pub max_viewport_ratio: f32,
    pub resize_handle_thickness: f32,
    pub wide_breakpoint: f32,
    pub undocked_default_size: Vec2,
}

impl Default for DockShellConfig {
    fn default() -> Self {
        Self {
            min_side_size: DOCK_SHELL_MIN_SIDE_SIZE,
            min_bottom_size: DOCK_SHELL_MIN_BOTTOM_SIZE,
            max_viewport_ratio: DOCK_SHELL_MAX_VIEWPORT_RATIO,
            resize_handle_thickness: DOCK_SHELL_RESIZE_HANDLE_THICKNESS,
            wide_breakpoint: DOCK_SHELL_WIDE_BREAKPOINT,
            undocked_default_size: DOCK_SHELL_UNDOCKED_DEFAULT_SIZE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockShellLayout {
    pub mode: DockShellMode,
    pub host_content_rect: Rect,
    pub shell_rect: Rect,
    pub resize_handle_rect: Rect,
    pub body_rect: Rect,
    pub use_side_rail: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DockShellFocusHandoff {
    pub previous_control_focus: Option<FocusId>,
    pub fallback_focus: FocusId,
    pub target_focus: FocusId,
    pub crossed_window_boundary: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DockShellTransition {
    pub previous_mode: DockShellMode,
    pub next_mode: DockShellMode,
    pub focus_handoff: DockShellFocusHandoff,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DockShellState<T> {
    pub mode: DockShellMode,
    pub right_size: f32,
    pub left_size: f32,
    pub bottom_size: f32,
    pub config: DockShellConfig,
    pub focus_policy: DockShellFocusPolicy,
    pub fallback_focus: FocusId,
    pub active_focus_slot: Option<FocusId>,
    pub content: T,
}

impl<T> DockShellState<T> {
    #[must_use]
    pub fn new(mode: DockShellMode, fallback_focus: FocusId, content: T) -> Self {
        Self {
            mode,
            right_size: DOCK_SHELL_DEFAULT_SIDE_SIZE,
            left_size: DOCK_SHELL_DEFAULT_SIDE_SIZE,
            bottom_size: DOCK_SHELL_DEFAULT_BOTTOM_SIZE,
            config: DockShellConfig::default(),
            focus_policy: DockShellFocusPolicy::PreserveControl,
            fallback_focus,
            active_focus_slot: None,
            content,
        }
    }

    #[must_use]
    pub const fn with_focus_policy(mut self, policy: DockShellFocusPolicy) -> Self {
        self.focus_policy = policy;
        self
    }

    #[must_use]
    pub const fn with_config(mut self, config: DockShellConfig) -> Self {
        self.config = config;
        self
    }

    #[must_use]
    pub const fn active_panel_size(&self) -> f32 {
        match self.mode {
            DockShellMode::Right => self.right_size,
            DockShellMode::Left => self.left_size,
            DockShellMode::Bottom => self.bottom_size,
            DockShellMode::Undocked => self.config.undocked_default_size.x,
        }
    }

    pub fn set_active_panel_size(&mut self, size: f32) {
        if !size.is_finite() || size <= 0.0 {
            return;
        }
        match self.mode {
            DockShellMode::Right => self.right_size = size,
            DockShellMode::Left => self.left_size = size,
            DockShellMode::Bottom => self.bottom_size = size,
            DockShellMode::Undocked => {}
        }
    }

    #[must_use]
    pub fn clamped_panel_size(&self, viewport: Vec2) -> f32 {
        let ratio = self.config.max_viewport_ratio.clamp(0.1, 0.95);
        match self.mode {
            DockShellMode::Right | DockShellMode::Left => {
                let vw = if viewport.x.is_finite() {
                    viewport.x.max(0.0)
                } else {
                    0.0
                };
                let max_s = (vw * ratio).max(0.0);
                let min_s = self.config.min_side_size.min(max_s);
                self.active_panel_size().clamp(min_s, max_s)
            }
            DockShellMode::Bottom => {
                let vh = if viewport.y.is_finite() {
                    viewport.y.max(0.0)
                } else {
                    0.0
                };
                let max_s = (vh * ratio).max(0.0);
                let min_s = self.config.min_bottom_size.min(max_s);
                self.active_panel_size().clamp(min_s, max_s)
            }
            DockShellMode::Undocked => {
                if viewport.x.is_finite() {
                    viewport.x.max(0.0)
                } else {
                    0.0
                }
            }
        }
    }

    #[must_use]
    pub fn compute_layout(&self, viewport: Vec2) -> DockShellLayout {
        let vw = if viewport.x.is_finite() {
            viewport.x.max(0.0)
        } else {
            0.0
        };
        let vh = if viewport.y.is_finite() {
            viewport.y.max(0.0)
        } else {
            0.0
        };
        let full = Rect::new(0.0, 0.0, vw, vh);
        let handle = self.config.resize_handle_thickness.max(0.0);

        match self.mode {
            DockShellMode::Right => {
                let size = self.clamped_panel_size(viewport);
                let content_w = (vw - size).max(0.0);
                let shell_rect = Rect::new(content_w, 0.0, size, vh);
                let h_w = handle.min(size);
                let resize_handle_rect = Rect::new(shell_rect.origin.x, 0.0, h_w, vh);
                let body_rect =
                    Rect::new(shell_rect.origin.x + h_w, 0.0, (size - h_w).max(0.0), vh);
                DockShellLayout {
                    mode: self.mode,
                    host_content_rect: Rect::new(0.0, 0.0, content_w, vh),
                    shell_rect,
                    resize_handle_rect,
                    body_rect,
                    use_side_rail: body_rect.size.x >= self.config.wide_breakpoint,
                }
            }
            DockShellMode::Left => {
                let size = self.clamped_panel_size(viewport);
                let content_w = (vw - size).max(0.0);
                let shell_rect = Rect::new(0.0, 0.0, size, vh);
                let h_w = handle.min(size);
                let resize_handle_rect = Rect::new((size - h_w).max(0.0), 0.0, h_w, vh);
                let body_rect = Rect::new(0.0, 0.0, (size - h_w).max(0.0), vh);
                DockShellLayout {
                    mode: self.mode,
                    host_content_rect: Rect::new(size, 0.0, content_w, vh),
                    shell_rect,
                    resize_handle_rect,
                    body_rect,
                    use_side_rail: body_rect.size.x >= self.config.wide_breakpoint,
                }
            }
            DockShellMode::Bottom => {
                let size = self.clamped_panel_size(viewport);
                let content_h = (vh - size).max(0.0);
                let shell_rect = Rect::new(0.0, content_h, vw, size);
                let h_h = handle.min(size);
                let resize_handle_rect = Rect::new(0.0, shell_rect.origin.y, vw, h_h);
                let body_rect =
                    Rect::new(0.0, shell_rect.origin.y + h_h, vw, (size - h_h).max(0.0));
                DockShellLayout {
                    mode: self.mode,
                    host_content_rect: Rect::new(0.0, 0.0, vw, content_h),
                    shell_rect,
                    resize_handle_rect,
                    body_rect,
                    use_side_rail: true,
                }
            }
            DockShellMode::Undocked => DockShellLayout {
                mode: self.mode,
                host_content_rect: full,
                shell_rect: full,
                resize_handle_rect: Rect::ZERO,
                body_rect: full,
                use_side_rail: vw >= self.config.wide_breakpoint || vw >= vh,
            },
        }
    }

    pub fn transition_mode(
        &mut self,
        next_mode: DockShellMode,
        current_focus: Option<FocusId>,
    ) -> DockShellTransition {
        let previous_mode = self.mode;
        let captured_focus = current_focus.or(self.active_focus_slot);
        self.active_focus_slot = captured_focus;
        self.mode = next_mode;

        let crossed_window_boundary = previous_mode.is_docked() != next_mode.is_docked();
        let target_focus = match self.focus_policy {
            DockShellFocusPolicy::PreserveControl => captured_focus.unwrap_or(self.fallback_focus),
            DockShellFocusPolicy::ResetToContainerOnWindowChange => {
                if crossed_window_boundary {
                    self.fallback_focus
                } else {
                    captured_focus.unwrap_or(self.fallback_focus)
                }
            }
        };

        DockShellTransition {
            previous_mode,
            next_mode,
            focus_handoff: DockShellFocusHandoff {
                previous_control_focus: captured_focus,
                fallback_focus: self.fallback_focus,
                target_focus,
                crossed_window_boundary,
            },
        }
    }
}

#[must_use]
pub const fn plan_dock_shell_focus_handoff(
    previous_mode: DockShellMode,
    next_mode: DockShellMode,
    current_focus: Option<FocusId>,
    fallback_focus: FocusId,
    policy: DockShellFocusPolicy,
) -> DockShellFocusHandoff {
    let crossed_window_boundary = previous_mode.is_docked() != next_mode.is_docked();
    let target_focus = match policy {
        DockShellFocusPolicy::PreserveControl => match current_focus {
            Some(fid) => fid,
            None => fallback_focus,
        },
        DockShellFocusPolicy::ResetToContainerOnWindowChange => {
            if crossed_window_boundary {
                fallback_focus
            } else {
                match current_focus {
                    Some(fid) => fid,
                    None => fallback_focus,
                }
            }
        }
    };
    DockShellFocusHandoff {
        previous_control_focus: current_focus,
        fallback_focus,
        target_focus,
        crossed_window_boundary,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DockShellDesc {
    pub layout: DockShellLayout,
    pub z_index: u16,
    pub hit_layer: HitLayer,
    pub a11y_label: String,
    pub resize_handle_active: bool,
}

impl DockShellDesc {
    #[must_use]
    pub fn new(layout: DockShellLayout, a11y_label: impl Into<String>) -> Self {
        Self {
            layout,
            z_index: 100,
            hit_layer: CONTROL_LAYER,
            a11y_label: a11y_label.into(),
            resize_handle_active: false,
        }
    }

    #[must_use]
    pub const fn with_z_index(mut self, z_index: u16) -> Self {
        self.z_index = z_index;
        self
    }

    #[must_use]
    pub const fn with_hit_layer(mut self, hit_layer: HitLayer) -> Self {
        self.hit_layer = hit_layer;
        self
    }

    #[must_use]
    pub const fn with_resize_handle_active(mut self, active: bool) -> Self {
        self.resize_handle_active = active;
        self
    }
}

#[must_use]
pub const fn dock_shell_root_node(base_id: u64) -> u64 {
    base_id
}

#[must_use]
pub const fn dock_shell_resize_handle_node(base_id: u64) -> u64 {
    base_id.wrapping_add(1)
}

pub fn emit_dock_shell_chrome(out: &mut WidgetOutput, base_id: u64, desc: &DockShellDesc) {
    let shell = desc.layout.shell_rect;
    if shell.size.x <= 1.0 || shell.size.y <= 1.0 {
        return;
    }

    let z_bg = desc.z_index;
    let z_handle = desc.z_index.saturating_add(2);
    let root_id = dock_shell_root_node(base_id);

    out.primitives
        .push(surface(shell, 0.0, Token::SURFACE_RAISED, z_bg));
    out.sub_hits.push(HitRegion::new(
        root_id,
        desc.hit_layer,
        u32::from(z_bg),
        shell,
    ));
    out.sub_a11y.push((
        root_id,
        A11yNode::new(Role::Region, desc.a11y_label.clone(), shell),
    ));

    let handle = desc.layout.resize_handle_rect;
    if desc.layout.mode.is_docked() && handle.size.x > 0.0 && handle.size.y > 0.0 {
        let handle_id = dock_shell_resize_handle_node(base_id);
        let divider_token = if desc.resize_handle_active {
            Token::PRIMARY
        } else {
            Token::DIVIDER
        };
        let divider_rect = match desc.layout.mode {
            DockShellMode::Right => Rect::new(handle.origin.x, handle.origin.y, 1.0, handle.size.y),
            DockShellMode::Left => Rect::new(
                (handle.max().x - 1.0).max(handle.origin.x),
                handle.origin.y,
                1.0,
                handle.size.y,
            ),
            DockShellMode::Bottom => {
                Rect::new(handle.origin.x, handle.origin.y, handle.size.x, 1.0)
            }
            DockShellMode::Undocked => Rect::ZERO,
        };
        if divider_rect.size.x > 0.0 && divider_rect.size.y > 0.0 {
            out.primitives
                .push(surface(divider_rect, 0.0, divider_token, z_handle));
        }

        let cursor = if desc.layout.mode.is_side_dock() {
            splitter_cursor(ScrollAxis::Horizontal)
        } else {
            splitter_cursor(ScrollAxis::Vertical)
        };
        let mut handle_hit = HitRegion::new(handle_id, desc.hit_layer, u32::from(z_handle), handle);
        handle_hit.cursor = Some(cursor);
        out.sub_hits.push(handle_hit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct MockInspectorState {
        active_tab: usize,
        filter_draft: String,
        selected_row: Option<usize>,
    }

    #[test]
    fn three_state_transitions_preserve_inner_state_and_per_edge_sizes() {
        let panel_root = FocusId::new(100);
        let filter_input = FocusId::new(101);
        let mut shell = DockShellState::new(
            DockShellMode::Right,
            panel_root,
            MockInspectorState {
                active_tab: 2,
                filter_draft: "shader_pass".to_owned(),
                selected_row: Some(7),
            },
        );
        shell.set_active_panel_size(460.0);

        let vp = Vec2::new(1280.0, 800.0);
        let right_layout = shell.compute_layout(vp);
        assert_eq!(right_layout.shell_rect.size.x, 460.0);
        assert_eq!(right_layout.host_content_rect.size.x, 820.0);

        let t1 = shell.transition_mode(DockShellMode::Bottom, Some(filter_input));
        assert_eq!(t1.previous_mode, DockShellMode::Right);
        assert_eq!(t1.next_mode, DockShellMode::Bottom);
        assert!(!t1.focus_handoff.crossed_window_boundary);
        assert_eq!(t1.focus_handoff.target_focus, filter_input);
        assert_eq!(shell.content.active_tab, 2);
        assert_eq!(shell.content.filter_draft, "shader_pass");
        assert_eq!(shell.content.selected_row, Some(7));

        shell.set_active_panel_size(280.0);
        let bottom_layout = shell.compute_layout(vp);
        assert_eq!(bottom_layout.shell_rect.size.y, 280.0);
        assert_eq!(bottom_layout.host_content_rect.size.y, 520.0);
        assert!(bottom_layout.use_side_rail);

        let t2 = shell.transition_mode(DockShellMode::Undocked, Some(filter_input));
        assert!(t2.focus_handoff.crossed_window_boundary);
        assert_eq!(t2.focus_handoff.target_focus, filter_input);
        assert_eq!(shell.content.filter_draft, "shader_pass");

        let undocked_layout = shell.compute_layout(Vec2::new(960.0, 640.0));
        assert_eq!(undocked_layout.resize_handle_rect, Rect::ZERO);
        assert_eq!(undocked_layout.shell_rect.size, Vec2::new(960.0, 640.0));

        let t3 = shell.transition_mode(DockShellMode::Right, None);
        assert!(t3.focus_handoff.crossed_window_boundary);
        assert_eq!(t3.focus_handoff.target_focus, filter_input);
        assert_eq!(shell.active_panel_size(), 460.0);
        assert_eq!(shell.content.filter_draft, "shader_pass");
    }

    #[test]
    fn reset_to_container_policy_keeps_focus_within_dock_and_resets_across_windows() {
        let panel_root = FocusId::new(200);
        let search_box = FocusId::new(201);
        let mut shell = DockShellState::new(DockShellMode::Right, panel_root, ())
            .with_focus_policy(DockShellFocusPolicy::ResetToContainerOnWindowChange);

        let t_dock = shell.transition_mode(DockShellMode::Bottom, Some(search_box));
        assert!(!t_dock.focus_handoff.crossed_window_boundary);
        assert_eq!(t_dock.focus_handoff.target_focus, search_box);

        let t_undock = shell.transition_mode(DockShellMode::Undocked, Some(search_box));
        assert!(t_undock.focus_handoff.crossed_window_boundary);
        assert_eq!(
            t_undock.focus_handoff.previous_control_focus,
            Some(search_box)
        );
        assert_eq!(t_undock.focus_handoff.target_focus, panel_root);
    }

    #[test]
    fn emit_dock_shell_chrome_emits_region_and_resize_cursor() {
        let shell = DockShellState::new(DockShellMode::Right, FocusId::new(1), ());
        let layout = shell.compute_layout(Vec2::new(1280.0, 800.0));
        let desc =
            DockShellDesc::new(layout, "Inspector dock shell").with_resize_handle_active(true);
        let mut out = WidgetOutput::default();
        emit_dock_shell_chrome(&mut out, 0x7000, &desc);
        assert!(out.sub_a11y.iter().any(|(_, n)| n.role == Role::Region));
        assert!(
            out.sub_hits
                .iter()
                .any(|h| h.cursor == Some(splitter_cursor(ScrollAxis::Horizontal)))
        );
    }
}
