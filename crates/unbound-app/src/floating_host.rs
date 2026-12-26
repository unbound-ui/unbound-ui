use rustc_hash::FxHashMap;
use unbound_math::Vec2;
use unbound_platform::{
    FloatingPlacementStrategy, FloatingWindowCapabilities, FloatingWindowPolicy, GhostPurpose,
    RelativeMonitorAnchor, ScreenRect, SurfaceAlpha, WindowBackdropMaterial, WindowConfig,
    WindowId, WindowLaunchToken, WindowPosition, WindowRole,
};

#[must_use]
pub fn effective_policy(
    policy: FloatingWindowPolicy,
    caps: FloatingWindowCapabilities,
) -> FloatingWindowPolicy {
    FloatingWindowPolicy {
        no_activate: policy.no_activate && caps.supports_no_activate,
        always_on_top: policy.always_on_top && caps.supports_topmost,
        skip_taskbar: policy.skip_taskbar && caps.supports_skip_taskbar,
        click_through: policy.click_through && caps.supports_click_through,
        draggable: policy.draggable,
        ghost_purpose: policy.ghost_purpose,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FloatingHostState {
    pub id: WindowId,
    pub role: WindowRole,
    pub requested_policy: FloatingWindowPolicy,
    pub effective_policy: FloatingWindowPolicy,
    pub outer_rect: ScreenRect,
    pub visible: bool,
    pub generation: u64,
    pub last_snap_anchor: Option<RelativeMonitorAnchor>,
}

impl FloatingHostState {
    #[must_use]
    pub const fn ghost_purpose(&self) -> Option<GhostPurpose> {
        if matches!(self.role, WindowRole::Ghost) {
            self.requested_policy.ghost_purpose
        } else {
            None
        }
    }
}

pub const DEFAULT_DRAG_PROXY_CURSOR_OFFSET: (i32, i32) = (12, 12);

#[must_use]
pub fn compute_drag_proxy_rect(
    screen_physical: Vec2,
    size: (u32, u32),
    cursor_offset: (i32, i32),
) -> ScreenRect {
    let x = screen_physical.x.round() as i32 + cursor_offset.0;
    let y = screen_physical.y.round() as i32 + cursor_offset.1;
    ScreenRect::new(x, y, size.0.max(1), size.1.max(1))
}

#[derive(Clone, Debug, PartialEq)]
pub struct DragProxyGhostState {
    pub window_id: Option<WindowId>,
    pub source_window: WindowId,
    pub title: String,
    pub outer_rect: ScreenRect,
    pub visible: bool,
    pub spawn_pending: bool,
    pub purpose: GhostPurpose,
    pub launch_token: Option<WindowLaunchToken>,
}

#[derive(Clone, Debug)]
pub struct FloatingHost {
    entries: FxHashMap<WindowId, FloatingHostState>,
    capabilities: FloatingWindowCapabilities,
    drag_proxy: Option<DragProxyGhostState>,
    pooled_drag_proxy_id: Option<WindowId>,
}

impl Default for FloatingHost {
    fn default() -> Self {
        Self::with_current_platform()
    }
}

impl FloatingHost {
    #[must_use]
    pub fn new(capabilities: FloatingWindowCapabilities) -> Self {
        Self {
            entries: FxHashMap::default(),
            capabilities,
            drag_proxy: None,
            pooled_drag_proxy_id: None,
        }
    }

    #[must_use]
    pub fn with_current_platform() -> Self {
        Self::new(FloatingWindowCapabilities::current_platform())
    }

    #[must_use]
    pub const fn capabilities(&self) -> FloatingWindowCapabilities {
        self.capabilities
    }

    pub fn set_capabilities(&mut self, capabilities: FloatingWindowCapabilities) {
        self.capabilities = capabilities;
        for state in self.entries.values_mut() {
            state.effective_policy = effective_policy(state.requested_policy, capabilities);
        }
    }

    pub fn register(
        &mut self,
        id: WindowId,
        role: WindowRole,
        policy: FloatingWindowPolicy,
        outer_rect: ScreenRect,
        visible: bool,
    ) -> &FloatingHostState {
        let next_generation = self
            .entries
            .get(&id)
            .map_or(1, |prev| prev.generation.saturating_add(1));
        let effective = effective_policy(policy, self.capabilities);
        let state = FloatingHostState {
            id,
            role,
            requested_policy: policy,
            effective_policy: effective,
            outer_rect,
            visible,
            generation: next_generation,
            last_snap_anchor: None,
        };
        match self.entries.entry(id) {
            std::collections::hash_map::Entry::Occupied(mut occ) => {
                occ.insert(state);
                occ.into_mut()
            }
            std::collections::hash_map::Entry::Vacant(vac) => vac.insert(state),
        }
    }

    pub fn unregister(&mut self, id: WindowId) -> Option<FloatingHostState> {
        if self
            .drag_proxy
            .as_ref()
            .is_some_and(|proxy| proxy.window_id == Some(id))
        {
            self.drag_proxy = None;
        }
        if self.pooled_drag_proxy_id == Some(id) {
            self.pooled_drag_proxy_id = None;
        }
        self.entries.remove(&id)
    }

    #[must_use]
    pub fn get(&self, id: WindowId) -> Option<&FloatingHostState> {
        self.entries.get(&id)
    }

    pub fn get_mut(&mut self, id: WindowId) -> Option<&mut FloatingHostState> {
        self.entries.get_mut(&id)
    }

    #[must_use]
    pub fn is_floating(&self, id: WindowId) -> bool {
        self.entries.contains_key(&id)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &FloatingHostState> {
        self.entries.values()
    }

    #[must_use]
    pub fn ids(&self) -> Vec<WindowId> {
        self.entries.keys().copied().collect()
    }

    pub fn update_policy(
        &mut self,
        id: WindowId,
        policy: FloatingWindowPolicy,
    ) -> Option<FloatingWindowPolicy> {
        let state = self.entries.get_mut(&id)?;
        state.requested_policy = policy;
        state.effective_policy = effective_policy(policy, self.capabilities);
        Some(state.effective_policy)
    }

    pub fn set_visible(&mut self, id: WindowId, visible: bool) -> bool {
        let Some(state) = self.entries.get_mut(&id) else {
            return false;
        };
        state.visible = visible;
        true
    }

    pub fn set_always_on_top(&mut self, id: WindowId, topmost: bool) -> Option<bool> {
        let state = self.entries.get_mut(&id)?;
        state.requested_policy.always_on_top = topmost;
        state.effective_policy = effective_policy(state.requested_policy, self.capabilities);
        Some(state.effective_policy.always_on_top)
    }

    pub fn set_click_through(&mut self, id: WindowId, click_through: bool) -> Option<bool> {
        let state = self.entries.get_mut(&id)?;
        state.requested_policy.click_through = click_through;
        state.effective_policy = effective_policy(state.requested_policy, self.capabilities);
        Some(state.effective_policy.click_through)
    }

    pub fn set_outer_rect(&mut self, id: WindowId, rect: ScreenRect) -> Option<ScreenRect> {
        let state = self.entries.get_mut(&id)?;
        if self.capabilities.supports_global_positioning {
            state.outer_rect = rect;
        } else {
            state.outer_rect.width = rect.width;
            state.outer_rect.height = rect.height;
        }
        Some(state.outer_rect)
    }

    pub fn set_snap_anchor(
        &mut self,
        id: WindowId,
        rect: ScreenRect,
        anchor: Option<RelativeMonitorAnchor>,
    ) -> bool {
        let Some(state) = self.entries.get_mut(&id) else {
            return false;
        };
        if self.capabilities.supports_global_positioning {
            state.outer_rect = rect;
        } else {
            state.outer_rect.width = rect.width;
            state.outer_rect.height = rect.height;
        }
        state.last_snap_anchor = anchor;
        true
    }

    #[must_use]
    pub fn drag_proxy(&self) -> Option<&DragProxyGhostState> {
        self.drag_proxy.as_ref()
    }

    pub fn begin_drag_proxy(
        &mut self,
        source_window: WindowId,
        title: impl Into<String>,
        initial_rect: ScreenRect,
        visible: bool,
    ) -> &DragProxyGhostState {
        self.begin_drag_proxy_with_purpose(
            source_window,
            title,
            initial_rect,
            visible,
            GhostPurpose::DragProxy,
            None,
        )
    }

    pub fn begin_drag_proxy_with_purpose(
        &mut self,
        source_window: WindowId,
        title: impl Into<String>,
        initial_rect: ScreenRect,
        visible: bool,
        purpose: GhostPurpose,
        launch_token: Option<WindowLaunchToken>,
    ) -> &DragProxyGhostState {
        let existing_window = self
            .drag_proxy
            .as_ref()
            .and_then(|p| p.window_id)
            .or_else(|| {
                (purpose == GhostPurpose::DragProxy)
                    .then_some(self.pooled_drag_proxy_id)
                    .flatten()
                    .filter(|id| self.entries.contains_key(id))
            });
        let existing_token = self.drag_proxy.as_ref().and_then(|p| p.launch_token);
        let spawn_pending = existing_window.is_none();
        if let Some(win_id) = existing_window {
            let _ = self.set_outer_rect(win_id, initial_rect);
            let _ = self.set_visible(win_id, visible);
        }
        self.drag_proxy.insert(DragProxyGhostState {
            window_id: existing_window,
            source_window,
            title: title.into(),
            outer_rect: initial_rect,
            visible,
            spawn_pending,
            purpose,
            launch_token: launch_token.or(existing_token),
        })
    }

    #[must_use]
    pub fn ghosts_with_purpose(&self, purpose: GhostPurpose) -> Vec<WindowId> {
        self.entries
            .values()
            .filter(|state| state.ghost_purpose() == Some(purpose))
            .map(|state| state.id)
            .collect()
    }

    #[must_use]
    pub fn find_ghost_by_purpose(&self, purpose: GhostPurpose) -> Option<WindowId> {
        self.entries
            .values()
            .find(|state| state.ghost_purpose() == Some(purpose))
            .map(|state| state.id)
    }

    pub fn set_ghost_rect_for_purpose(
        &mut self,
        purpose: GhostPurpose,
        id: WindowId,
        rect: ScreenRect,
    ) -> Option<ScreenRect> {
        if self.entries.get(&id)?.ghost_purpose() != Some(purpose) {
            return None;
        }
        self.set_outer_rect(id, rect)
    }

    pub fn set_ghost_visible_for_purpose(
        &mut self,
        purpose: GhostPurpose,
        id: WindowId,
        visible: bool,
    ) -> bool {
        if self
            .entries
            .get(&id)
            .is_none_or(|state| state.ghost_purpose() != Some(purpose))
        {
            return false;
        }
        self.set_visible(id, visible)
    }

    pub fn bind_drag_proxy_window(&mut self, id: WindowId) -> bool {
        let Some(proxy_purpose) = self.drag_proxy.as_ref().map(|proxy| proxy.purpose) else {
            return false;
        };
        if let Some(entry) = self.entries.get(&id) {
            if entry.role != WindowRole::Ghost {
                return false;
            }
            if let Some(entry_purpose) = entry.requested_policy.ghost_purpose {
                if entry_purpose != proxy_purpose {
                    return false;
                }
            }
        }
        let Some(proxy) = self.drag_proxy.as_mut() else {
            return false;
        };
        if proxy.window_id.is_some() && proxy.window_id != Some(id) {
            return false;
        }
        proxy.window_id = Some(id);
        proxy.spawn_pending = false;
        let is_drag_proxy = proxy.purpose == GhostPurpose::DragProxy;
        let rect = proxy.outer_rect;
        let visible = proxy.visible;
        if let Some(entry) = self.entries.get_mut(&id) {
            if entry.requested_policy.ghost_purpose.is_none() {
                entry.requested_policy.ghost_purpose = Some(proxy_purpose);
                entry.effective_policy.ghost_purpose = Some(proxy_purpose);
            }
        }
        if is_drag_proxy {
            self.pooled_drag_proxy_id = Some(id);
        }
        let _ = self.set_outer_rect(id, rect);
        let _ = self.set_visible(id, visible);
        true
    }

    pub fn update_drag_proxy(
        &mut self,
        rect: ScreenRect,
        visible: bool,
    ) -> Option<(ScreenRect, bool, Option<WindowId>)> {
        let proxy = self.drag_proxy.as_mut()?;
        if self.capabilities.supports_global_positioning {
            proxy.outer_rect = rect;
        } else {
            proxy.outer_rect.width = rect.width;
            proxy.outer_rect.height = rect.height;
        }
        proxy.visible = visible;
        let applied_rect = proxy.outer_rect;
        let win_id = proxy.window_id;
        if let Some(id) = win_id {
            let _ = self.set_outer_rect(id, applied_rect);
            let _ = self.set_visible(id, visible);
        }
        Some((applied_rect, visible, win_id))
    }

    pub fn update_drag_proxy_with_metadata(
        &mut self,
        title: &str,
        rect: ScreenRect,
        visible: bool,
        purpose: GhostPurpose,
    ) -> Option<(ScreenRect, bool, Option<WindowId>)> {
        let proxy = self.drag_proxy.as_mut()?;
        if proxy.title != title {
            proxy.title.clear();
            proxy.title.push_str(title);
        }
        proxy.purpose = purpose;
        if self.capabilities.supports_global_positioning {
            proxy.outer_rect = rect;
        } else {
            proxy.outer_rect.width = rect.width;
            proxy.outer_rect.height = rect.height;
        }
        proxy.visible = visible;
        let applied_rect = proxy.outer_rect;
        let win_id = proxy.window_id;
        if let Some(id) = win_id {
            let _ = self.set_outer_rect(id, applied_rect);
            let _ = self.set_visible(id, visible);
        }
        Some((applied_rect, visible, win_id))
    }

    #[must_use]
    pub const fn pooled_drag_proxy_window_id(&self) -> Option<WindowId> {
        self.pooled_drag_proxy_id
    }

    pub fn hide_pooled_drag_proxy(&mut self) -> Option<WindowId> {
        let should_pool = self
            .drag_proxy
            .as_ref()
            .is_some_and(|p| p.purpose == GhostPurpose::DragProxy && p.window_id.is_some());
        if !should_pool {
            return None;
        }
        let win_id = self.drag_proxy.take()?.window_id?;
        self.pooled_drag_proxy_id = Some(win_id);
        let _ = self.set_visible(win_id, false);
        Some(win_id)
    }

    pub fn end_drag_proxy(&mut self) -> Option<WindowId> {
        self.drag_proxy.take().and_then(|proxy| proxy.window_id)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FloatingWindowSpec {
    pub config: WindowConfig,
    pub placement: Option<FloatingPlacementStrategy>,
}

impl FloatingWindowSpec {
    #[must_use]
    pub fn ghost(title: impl Into<String>, width: u32, height: u32) -> Self {
        let mut config = WindowConfig::default()
            .with_title(title)
            .with_size(width, height)
            .ghost();
        config.decorations = false;
        config.resizable = false;
        config.surface_alpha = SurfaceAlpha::PreMultiplied;
        config.role = WindowRole::Ghost;
        config.floating_policy = FloatingWindowPolicy::ghost_default();
        config.visible = false;
        Self {
            config,
            placement: None,
        }
    }

    #[must_use]
    pub fn ghost_with_purpose(
        title: impl Into<String>,
        width: u32,
        height: u32,
        purpose: GhostPurpose,
    ) -> Self {
        let mut spec = Self::ghost(title, width, height);
        spec.config.floating_policy = FloatingWindowPolicy::ghost_with_purpose(purpose);
        spec.config.ghost_purpose = Some(purpose);
        spec
    }

    #[must_use]
    pub fn drag_proxy_ghost(
        title: impl Into<String>,
        width: u32,
        height: u32,
        screen_pos: (i32, i32),
    ) -> Self {
        let mut spec =
            Self::ghost_with_purpose(title, width.max(1), height.max(1), GhostPurpose::DragProxy);
        spec.config.position = WindowPosition::Physical {
            x: screen_pos.0,
            y: screen_pos.1,
        };
        spec.config.visible = true;
        spec.config.backdrop = Some(WindowBackdropMaterial::Acrylic);
        spec.config.ghost_purpose = Some(GhostPurpose::DragProxy);
        spec
    }

    #[must_use]
    pub fn preview_popup_ghost(
        title: impl Into<String>,
        width: u32,
        height: u32,
        screen_pos: (i32, i32),
    ) -> Self {
        let mut spec = Self::ghost_with_purpose(
            title,
            width.max(1),
            height.max(1),
            GhostPurpose::PreviewPopup,
        );
        spec.config.position = WindowPosition::Physical {
            x: screen_pos.0,
            y: screen_pos.1,
        };
        spec.config.visible = false;
        spec.config.backdrop = Some(WindowBackdropMaterial::Acrylic);
        spec.config.ghost_purpose = Some(GhostPurpose::PreviewPopup);
        spec
    }

    #[must_use]
    pub fn floating_island(title: impl Into<String>, width: u32, height: u32) -> Self {
        let mut config = WindowConfig::default()
            .with_title(title)
            .with_size(width, height)
            .floating_island();
        config.decorations = false;
        config.surface_alpha = SurfaceAlpha::PreMultiplied;
        config.role = WindowRole::FloatingIsland;
        config.floating_policy = FloatingWindowPolicy::floating_island_default();
        config.visible = true;
        Self {
            config,
            placement: None,
        }
    }

    #[must_use]
    pub fn with_placement(mut self, placement: FloatingPlacementStrategy) -> Self {
        self.placement = Some(placement);
        self
    }

    #[must_use]
    pub fn with_policy(mut self, policy: FloatingWindowPolicy) -> Self {
        self.config.floating_policy = policy;
        self
    }

    #[must_use]
    pub fn with_visible(mut self, visible: bool) -> Self {
        self.config.visible = visible;
        self
    }

    #[must_use]
    pub fn with_resizable(mut self, resizable: bool) -> Self {
        self.config.resizable = resizable;
        self
    }

    #[must_use]
    pub fn with_backdrop(mut self, backdrop: Option<WindowBackdropMaterial>) -> Self {
        self.config.backdrop = backdrop;
        self
    }

    #[must_use]
    pub fn with_ghost_purpose(mut self, purpose: GhostPurpose) -> Self {
        self.config.ghost_purpose = Some(purpose);
        self.config.floating_policy.ghost_purpose = Some(purpose);
        self
    }

    #[must_use]
    pub fn with_launch_token(mut self, token: WindowLaunchToken) -> Self {
        self.config.launch_token = Some(token);
        self
    }

    #[must_use]
    pub fn build(self) -> (WindowConfig, Option<FloatingPlacementStrategy>) {
        (self.config, self.placement)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ghost_and_floating_island_specs_set_expected_defaults() {
        let ghost = FloatingWindowSpec::ghost("Preview Ghost", 360, 240);
        assert!(!ghost.config.decorations);
        assert_eq!(ghost.config.surface_alpha, SurfaceAlpha::PreMultiplied);
        assert_eq!(ghost.config.role, WindowRole::Ghost);
        assert!(!ghost.config.visible);
        assert!(ghost.config.floating_policy.no_activate);
        assert!(ghost.config.floating_policy.always_on_top);
        assert!(ghost.config.floating_policy.skip_taskbar);
        assert!(ghost.config.floating_policy.click_through);

        let island = FloatingWindowSpec::floating_island("Media Island", 320, 96);
        assert!(!island.config.decorations);
        assert_eq!(island.config.surface_alpha, SurfaceAlpha::PreMultiplied);
        assert_eq!(island.config.role, WindowRole::FloatingIsland);
        assert!(island.config.visible);
        assert!(island.config.floating_policy.no_activate);
        assert!(island.config.floating_policy.always_on_top);
        assert!(island.config.floating_policy.skip_taskbar);
        assert!(!island.config.floating_policy.click_through);
        assert!(island.config.floating_policy.draggable);
    }

    #[test]
    fn effective_policy_degrades_deterministically_across_platforms() {
        let requested = FloatingWindowPolicy::ghost_default();

        let win32 = effective_policy(requested, FloatingWindowCapabilities::win32_full());
        assert_eq!(win32, requested);

        let x11 = effective_policy(requested, FloatingWindowCapabilities::x11_default());
        assert!(x11.always_on_top);
        assert!(x11.skip_taskbar);
        assert!(x11.click_through);

        let wayland = effective_policy(
            requested,
            FloatingWindowCapabilities::wayland_xdg_fallback(),
        );
        assert!(!wayland.always_on_top);
        assert!(!wayland.no_activate);
        assert!(wayland.click_through);
    }

    #[test]
    fn hot_toggles_preserve_generation_while_re_register_increments_it() {
        let mut host = FloatingHost::new(FloatingWindowCapabilities::win32_full());
        let id = WindowId(42);
        let rect = ScreenRect::new(100, 120, 320, 180);

        let initial = host.register(
            id,
            WindowRole::FloatingIsland,
            FloatingWindowPolicy::floating_island_default(),
            rect,
            true,
        );
        assert_eq!(initial.generation, 1);

        assert_eq!(host.set_click_through(id, true), Some(true));
        assert_eq!(host.set_always_on_top(id, false), Some(false));
        assert!(host.set_visible(id, false));
        let moved = ScreenRect::new(240, 300, 320, 180);
        assert_eq!(host.set_outer_rect(id, moved), Some(moved));

        let after_hot_toggle = host.get(id).unwrap();
        assert_eq!(after_hot_toggle.generation, 1);
        assert!(after_hot_toggle.effective_policy.click_through);
        assert!(!after_hot_toggle.effective_policy.always_on_top);
        assert!(!after_hot_toggle.visible);
        assert_eq!(after_hot_toggle.outer_rect, moved);

        let recreated = host.register(
            id,
            WindowRole::FloatingIsland,
            FloatingWindowPolicy::floating_island_default(),
            rect,
            true,
        );
        assert_eq!(recreated.generation, 2);
    }

    #[test]
    fn wayland_fallback_ignores_global_position_changes_but_keeps_size() {
        let mut host = FloatingHost::new(FloatingWindowCapabilities::wayland_xdg_fallback());
        let id = WindowId(99);
        host.register(
            id,
            WindowRole::Ghost,
            FloatingWindowPolicy::ghost_default(),
            ScreenRect::new(0, 0, 300, 200),
            false,
        );

        let updated = host
            .set_outer_rect(id, ScreenRect::new(500, 400, 420, 260))
            .unwrap();
        assert_eq!(updated, ScreenRect::new(0, 0, 420, 260));
    }

    #[test]
    fn drag_proxy_ghost_spec_enforces_no_activate_click_through_topmost() {
        let spec = FloatingWindowSpec::drag_proxy_ghost("Tab Proxy", 220, 48, (-400, 120));
        assert!(!spec.config.decorations);
        assert!(!spec.config.resizable);
        assert_eq!(spec.config.surface_alpha, SurfaceAlpha::PreMultiplied);
        assert_eq!(spec.config.role, WindowRole::Ghost);
        assert_eq!(spec.config.backdrop, Some(WindowBackdropMaterial::Acrylic));
        assert!(spec.config.visible);
        assert!(spec.config.floating_policy.no_activate);
        assert!(spec.config.floating_policy.always_on_top);
        assert!(spec.config.floating_policy.skip_taskbar);
        assert!(spec.config.floating_policy.click_through);
        assert!(!spec.config.floating_policy.draggable);
        assert_eq!(
            spec.config.position,
            WindowPosition::Physical { x: -400, y: 120 }
        );
    }

    #[test]
    fn drag_proxy_lifecycle_tracks_position_visibility_and_cleanup() {
        let mut host = FloatingHost::new(FloatingWindowCapabilities::win32_full());
        let source = WindowId(1);
        let ghost = WindowId(77);
        let initial = compute_drag_proxy_rect(
            Vec2::new(640.0, 240.0),
            (196, 44),
            DEFAULT_DRAG_PROXY_CURSOR_OFFSET,
        );
        assert_eq!(initial, ScreenRect::new(652, 252, 196, 44));

        let started = host.begin_drag_proxy(source, "Inspector", initial, true);
        assert_eq!(started.source_window, source);
        assert!(started.spawn_pending);
        assert_eq!(started.window_id, None);

        host.register(
            ghost,
            WindowRole::Ghost,
            FloatingWindowPolicy::ghost_default(),
            initial,
            true,
        );
        assert!(host.bind_drag_proxy_window(ghost));
        assert!(!host.drag_proxy().unwrap().spawn_pending);
        assert_eq!(host.drag_proxy().unwrap().window_id, Some(ghost));

        let moved = ScreenRect::new(-320, 180, 196, 44);
        let updated = host.update_drag_proxy(moved, true).unwrap();
        assert_eq!(updated, (moved, true, Some(ghost)));
        assert_eq!(host.get(ghost).unwrap().outer_rect, moved);
        assert_eq!(host.get(ghost).unwrap().generation, 1);

        let hidden = host.update_drag_proxy(moved, false).unwrap();
        assert_eq!(hidden, (moved, false, Some(ghost)));
        assert!(!host.get(ghost).unwrap().visible);
        assert_eq!(host.get(ghost).unwrap().generation, 1);

        assert_eq!(host.end_drag_proxy(), Some(ghost));
        assert!(host.drag_proxy().is_none());
    }

    #[test]
    fn ghost_purpose_isolates_drag_proxy_tear_out_preview_and_custom_ghosts() {
        let mut host = FloatingHost::new(FloatingWindowCapabilities::win32_full());
        let source = WindowId(1);
        let tear_id = WindowId(10);
        let custom_id = WindowId(20);
        let proxy_id = WindowId(30);

        let tear_rect = ScreenRect::new(100, 100, 320, 200);
        let custom_rect = ScreenRect::new(500, 300, 240, 160);
        let proxy_rect = ScreenRect::new(800, 400, 196, 44);

        host.register(
            tear_id,
            WindowRole::Ghost,
            FloatingWindowPolicy::ghost_with_purpose(GhostPurpose::Custom(77)),
            tear_rect,
            false,
        );
        host.register(
            custom_id,
            WindowRole::Ghost,
            FloatingWindowPolicy::ghost_with_purpose(GhostPurpose::Custom(7)),
            custom_rect,
            true,
        );

        let _ = host.begin_drag_proxy(source, "Drag Proxy", proxy_rect, true);
        assert!(!host.bind_drag_proxy_window(tear_id));
        assert!(!host.bind_drag_proxy_window(custom_id));
        assert_eq!(host.get(tear_id).unwrap().outer_rect, tear_rect);
        assert!(!host.get(tear_id).unwrap().visible);
        assert_eq!(host.get(custom_id).unwrap().outer_rect, custom_rect);
        assert!(host.get(custom_id).unwrap().visible);

        host.register(
            proxy_id,
            WindowRole::Ghost,
            FloatingWindowPolicy::drag_proxy_default(),
            proxy_rect,
            true,
        );
        assert!(host.bind_drag_proxy_window(proxy_id));
        assert_eq!(
            host.find_ghost_by_purpose(GhostPurpose::DragProxy),
            Some(proxy_id)
        );
        assert_eq!(
            host.find_ghost_by_purpose(GhostPurpose::Custom(77)),
            Some(tear_id)
        );
        assert_eq!(
            host.find_ghost_by_purpose(GhostPurpose::Custom(7)),
            Some(custom_id)
        );

        assert!(
            host.set_ghost_rect_for_purpose(
                GhostPurpose::Custom(77),
                custom_id,
                ScreenRect::new(0, 0, 10, 10)
            )
            .is_none()
        );
        assert!(!host.set_ghost_visible_for_purpose(GhostPurpose::Custom(99), custom_id, false));
        assert_eq!(host.get(custom_id).unwrap().outer_rect, custom_rect);
        assert!(host.get(custom_id).unwrap().visible);
    }

    #[test]
    fn persistent_pooled_drag_proxy_hides_and_reuses_without_recreation() {
        let mut host = FloatingHost::new(FloatingWindowCapabilities::win32_full());
        let source = WindowId(1);
        let ghost = WindowId(77);
        let rect1 = ScreenRect::new(100, 120, 200, 56);

        let token = WindowLaunchToken::next();
        let state = host.begin_drag_proxy_with_purpose(
            source,
            "File A",
            rect1,
            true,
            GhostPurpose::DragProxy,
            Some(token),
        );
        assert!(state.spawn_pending);

        host.register(
            ghost,
            WindowRole::Ghost,
            FloatingWindowPolicy::ghost_with_purpose(GhostPurpose::DragProxy),
            rect1,
            true,
        );
        assert!(host.bind_drag_proxy_window(ghost));
        assert_eq!(host.pooled_drag_proxy_window_id(), Some(ghost));

        assert_eq!(host.hide_pooled_drag_proxy(), Some(ghost));
        assert!(host.drag_proxy().is_none());
        assert_eq!(host.pooled_drag_proxy_window_id(), Some(ghost));
        assert!(!host.get(ghost).unwrap().visible);
        assert_eq!(host.get(ghost).unwrap().generation, 1);

        let rect2 = ScreenRect::new(420, 260, 240, 64);
        let reused = host.begin_drag_proxy_with_purpose(
            source,
            "File B",
            rect2,
            true,
            GhostPurpose::DragProxy,
            None,
        );
        assert!(!reused.spawn_pending);
        assert_eq!(reused.window_id, Some(ghost));
        assert!(host.get(ghost).unwrap().visible);
        assert_eq!(host.get(ghost).unwrap().outer_rect, rect2);
        assert_eq!(host.get(ghost).unwrap().generation, 1);
    }
}
