use crate::AppContext;
use unbound_input::{FocusId, FocusVisualPolicy, FocusVisualState, ScopeId};

impl AppContext {
    #[must_use]
    pub const fn is_window_focused(&self) -> bool {
        self.window_focused
    }

    pub fn set_focus_visual_policy(&mut self, policy: FocusVisualPolicy) {
        self.focus_visual_policy = policy;
        self.pending_focus_visual_policy = Some(policy);
    }

    #[must_use]
    pub const fn focus_visual_policy(&self) -> FocusVisualPolicy {
        self.focus_visual_policy
    }

    pub fn take_pending_focus_visual_policy(&mut self) -> Option<FocusVisualPolicy> {
        self.pending_focus_visual_policy.take()
    }

    pub(crate) fn on_scale_osd_window_focus_changed(&mut self, focused: bool) -> bool {
        let changed = self.scale_osd.on_window_focus_changed(focused);
        self.scale_osd_remaining = self.scale_osd.remaining_secs();
        changed
    }

    #[must_use]
    pub const fn focused_id(&self) -> Option<FocusId> {
        self.focused_id
    }

    #[must_use]
    pub fn focused_raw(&self) -> Option<u64> {
        self.focused_id.map(FocusId::raw)
    }

    #[must_use]
    pub fn is_focused(&self, id: impl Into<FocusId>) -> bool {
        self.focused_id == Some(id.into())
    }

    #[must_use]
    pub fn is_scope_focused(&self, scope_id: ScopeId) -> bool {
        self.focused_id == Some(scope_id.as_focus_id())
    }

    #[must_use]
    pub fn is_focus_within(&self, scope_id: ScopeId) -> bool {
        self.focused_id.is_some()
            && (self.focused_id == Some(scope_id.as_focus_id())
                || self.focused_scope_ancestors.contains(&scope_id))
    }

    #[must_use]
    pub fn focus_visual(&self, id: impl Into<FocusId>) -> FocusVisualState {
        let focused = self.focused_id == Some(id.into());
        let show_focus_ring = focused
            && self.window_focused
            && match self.focus_visual_policy {
                FocusVisualPolicy::Auto => self.focus_visual_active,
                FocusVisualPolicy::Always => true,
                FocusVisualPolicy::Never => false,
            };
        FocusVisualState {
            focused,
            show_focus_ring,
        }
    }

    #[inline]
    pub fn route_if_unconsumed<R>(&self, fallback: impl FnOnce() -> R) -> Option<R> {
        if self.is_widget_consumed() {
            None
        } else {
            Some(fallback())
        }
    }

    #[inline]
    pub fn route_if_unconsumed_non_ime<R>(&self, fallback: impl FnOnce() -> R) -> Option<R> {
        if self.is_widget_consumed() || self.ime_preedit_active() {
            None
        } else {
            Some(fallback())
        }
    }
}
