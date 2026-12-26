use rustc_hash::FxHashMap;
use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    ControlState, LoadingGateConfig, LoadingGatePhase, LoadingGateState, LoadingOverlayDesc,
    LoadingPlaceholder, LoadingTierPolicy, NavigationAxis, NavigationTransitionInfo,
    NavigationViewPaneDisplayMode, PageTransitionFrame, PageTransitionState, PersistKey,
    SkeletonDesc, SkeletonPreset, SkeletonState, SpinnerDesc, SpinnerState, TextCtx,
    TransitionMode, UiWidget, WidgetOutput, WidgetTickOutcome, emit_loading_overlay,
    infer_navigation_transition,
};

use crate::state_store::{MountPolicy, MountPolicyController, MountSyncOutcome, WidgetStateStore};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkeletonPolicy<S = ()> {
    AutoDerived,
    Custom(S),
    SyncInMemory,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContentPageSpec {
    pub page_id: u64,
    pub mount_policy: Option<MountPolicy>,
    pub renderable: bool,
    pub transition_mode: Option<TransitionMode>,
    pub loading: bool,
    pub loading_config: Option<LoadingGateConfig>,
    pub loading_tier_policy: Option<LoadingTierPolicy>,
    pub loading_placeholder: Option<SkeletonPreset>,
    pub loading_label: Option<String>,
    pub scroll_persist_keys: Vec<PersistKey>,
}

impl ContentPageSpec {
    #[must_use]
    pub const fn new(page_id: u64) -> Self {
        Self {
            page_id,
            mount_policy: None,
            renderable: true,
            transition_mode: None,
            loading: false,
            loading_config: None,
            loading_tier_policy: None,
            loading_placeholder: None,
            loading_label: None,
            scroll_persist_keys: Vec::new(),
        }
    }

    #[must_use]
    pub const fn with_mount_policy(mut self, policy: MountPolicy) -> Self {
        self.mount_policy = Some(policy);
        self
    }

    #[must_use]
    pub const fn with_renderable(mut self, renderable: bool) -> Self {
        self.renderable = renderable;
        self
    }

    #[must_use]
    pub const fn with_transition_mode(mut self, mode: TransitionMode) -> Self {
        self.transition_mode = Some(mode);
        self
    }

    #[must_use]
    pub const fn with_loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    #[must_use]
    pub const fn with_loading_config(mut self, config: LoadingGateConfig) -> Self {
        self.loading_config = Some(config);
        self
    }

    #[must_use]
    pub fn with_loading_tier_policy(mut self, policy: LoadingTierPolicy) -> Self {
        self.loading_tier_policy = Some(policy);
        self
    }

    #[must_use]
    pub fn with_loading_preset(mut self, preset: SkeletonPreset) -> Self {
        self.loading_placeholder = Some(preset);
        self
    }

    #[must_use]
    pub fn with_loading_optional_preset(mut self, preset: Option<SkeletonPreset>) -> Self {
        self.loading_placeholder = preset;
        self
    }

    #[must_use]
    pub fn with_loading_label(mut self, label: impl Into<String>) -> Self {
        self.loading_label = Some(label.into());
        self
    }

    #[must_use]
    pub fn with_scroll_persist_key(mut self, key: impl Into<PersistKey>) -> Self {
        self.scroll_persist_keys.push(key.into());
        self
    }

    #[must_use]
    pub fn with_scroll_persist_keys<I, K>(mut self, keys: I) -> Self
    where
        I: IntoIterator<Item = K>,
        K: Into<PersistKey>,
    {
        self.scroll_persist_keys
            .extend(keys.into_iter().map(Into::into));
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContentTransitionHostDesc {
    pub pages: Vec<ContentPageSpec>,
    pub active_page_id: u64,
    pub axis: NavigationAxis,
    pub transition_mode: TransitionMode,
    pub transition_override: Option<NavigationTransitionInfo>,
    pub default_mount_policy: MountPolicy,
    pub loading: bool,
    pub loading_config: Option<LoadingGateConfig>,
    pub loading_tier_policy: Option<LoadingTierPolicy>,
    pub loading_placeholder: Option<SkeletonPreset>,
    pub loading_label: String,
    pub scroll_persist_keys: Vec<PersistKey>,
}

impl ContentTransitionHostDesc {
    #[must_use]
    pub fn new(pages: Vec<ContentPageSpec>, active_page_id: u64) -> Self {
        Self {
            pages,
            active_page_id,
            axis: NavigationAxis::Horizontal,
            transition_mode: TransitionMode::SingleEnter,
            transition_override: None,
            default_mount_policy: MountPolicy::default(),
            loading: false,
            loading_config: None,
            loading_tier_policy: None,
            loading_placeholder: None,
            loading_label: "Loading".to_owned(),
            scroll_persist_keys: Vec::new(),
        }
    }

    #[must_use]
    pub fn tabs(pages: Vec<ContentPageSpec>, active_page_id: u64) -> Self {
        Self::new(pages, active_page_id).with_axis(NavigationAxis::Horizontal)
    }

    #[must_use]
    pub fn vertical_tabs(pages: Vec<ContentPageSpec>, active_page_id: u64) -> Self {
        Self::new(pages, active_page_id).with_axis(NavigationAxis::Vertical)
    }

    #[must_use]
    pub fn navigation(
        pages: Vec<ContentPageSpec>,
        active_page_id: u64,
        pane_mode: NavigationViewPaneDisplayMode,
    ) -> Self {
        let axis = match pane_mode {
            NavigationViewPaneDisplayMode::Top => NavigationAxis::Horizontal,
            NavigationViewPaneDisplayMode::Auto
            | NavigationViewPaneDisplayMode::Left
            | NavigationViewPaneDisplayMode::LeftCompact
            | NavigationViewPaneDisplayMode::LeftMinimal => NavigationAxis::Vertical,
        };
        Self::new(pages, active_page_id).with_axis(axis)
    }

    #[must_use]
    pub const fn with_axis(mut self, axis: NavigationAxis) -> Self {
        self.axis = axis;
        self
    }

    #[must_use]
    pub const fn with_transition_mode(mut self, mode: TransitionMode) -> Self {
        self.transition_mode = mode;
        self
    }

    #[must_use]
    pub const fn with_transition_override(mut self, info: NavigationTransitionInfo) -> Self {
        self.transition_override = Some(info);
        self
    }

    #[must_use]
    pub const fn with_default_mount_policy(mut self, policy: MountPolicy) -> Self {
        self.default_mount_policy = policy;
        self
    }

    #[must_use]
    pub const fn with_loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    #[must_use]
    pub const fn with_loading_config(mut self, config: LoadingGateConfig) -> Self {
        self.loading_config = Some(config);
        self
    }

    #[must_use]
    pub fn with_loading_tier_policy(mut self, policy: LoadingTierPolicy) -> Self {
        self.loading_config = Some(policy.gate_config());
        self.loading_tier_policy = Some(policy);
        self
    }

    #[must_use]
    pub fn with_loading_preset(mut self, preset: SkeletonPreset) -> Self {
        self.loading_placeholder = Some(preset);
        self
    }

    #[must_use]
    pub fn with_loading_optional_preset(mut self, preset: Option<SkeletonPreset>) -> Self {
        self.loading_placeholder = preset;
        self
    }

    #[must_use]
    pub fn with_loading_label(mut self, label: impl Into<String>) -> Self {
        self.loading_label = label.into();
        self
    }

    #[must_use]
    pub fn with_scroll_persist_key(mut self, key: impl Into<PersistKey>) -> Self {
        self.scroll_persist_keys.push(key.into());
        self
    }

    #[must_use]
    pub fn with_scroll_persist_keys<I, K>(mut self, keys: I) -> Self
    where
        I: IntoIterator<Item = K>,
        K: Into<PersistKey>,
    {
        self.scroll_persist_keys
            .extend(keys.into_iter().map(Into::into));
        self
    }

    #[must_use]
    pub fn find_page(&self, page_id: u64) -> Option<&ContentPageSpec> {
        self.pages.iter().find(|page| page.page_id == page_id)
    }

    #[must_use]
    pub fn effective_loading_tier_policy(&self, page_id: u64) -> Option<&LoadingTierPolicy> {
        self.find_page(page_id)
            .and_then(|page| page.loading_tier_policy.as_ref())
            .or(self.loading_tier_policy.as_ref())
    }

    #[must_use]
    pub fn effective_loading_config_with_default(
        &self,
        page_id: u64,
        default_policy: unbound_theme::LoadingFeedbackPolicy,
    ) -> LoadingGateConfig {
        if let Some(page) = self.find_page(page_id) {
            if let Some(cfg) = page.loading_config {
                return cfg;
            }
            if let Some(policy) = page.loading_tier_policy.as_ref() {
                return policy.gate_config();
            }
        }
        if let Some(cfg) = self.loading_config {
            return cfg;
        }
        if let Some(policy) = self.loading_tier_policy.as_ref() {
            return policy.gate_config();
        }
        LoadingGateConfig::from_policy(default_policy)
    }

    #[must_use]
    pub fn effective_loading_config(&self, page_id: u64) -> LoadingGateConfig {
        self.effective_loading_config_with_default(
            page_id,
            unbound_theme::LoadingFeedbackPolicy::default(),
        )
    }

    #[must_use]
    pub fn effective_loading_placeholder(&self, page_id: u64) -> Option<SkeletonPreset> {
        self.find_page(page_id)
            .and_then(|page| page.loading_placeholder.clone())
            .or_else(|| self.loading_placeholder.clone())
    }

    #[must_use]
    pub fn effective_loading_label(&self, page_id: u64) -> String {
        self.find_page(page_id)
            .and_then(|page| page.loading_label.clone())
            .unwrap_or_else(|| self.loading_label.clone())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContentTransitionSyncResult {
    pub frame: PageTransitionFrame,
    pub mount_outcome: MountSyncOutcome,
    pub active_loading_phase: LoadingGatePhase,
    pub active_content_ready: bool,
    pub ready_scroll_keys: Vec<PersistKey>,
    pub needs_animation: bool,
    pub next_discrete_wake_ms: Option<u32>,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ContentHostTickOutcome {
    pub(crate) structural_changed: bool,
    pub(crate) needs_continuous: bool,
    pub(crate) next_discrete_wake_ms: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct ContentTransitionHostState {
    transition: PageTransitionState,
    mount_controller: MountPolicyController,
    active_index: Option<usize>,
    active_page_id: Option<u64>,
    loading_gates: FxHashMap<u64, LoadingGateState>,
    last_notified_ready: FxHashMap<u64, bool>,
}

impl Default for ContentTransitionHostState {
    fn default() -> Self {
        Self::new(0, MountPolicy::default())
    }
}

impl ContentTransitionHostState {
    #[must_use]
    pub fn new(initial_page_id: u64, default_policy: MountPolicy) -> Self {
        Self {
            transition: PageTransitionState::new(initial_page_id),
            mount_controller: MountPolicyController::new(default_policy),
            active_index: None,
            active_page_id: None,
            loading_gates: FxHashMap::default(),
            last_notified_ready: FxHashMap::default(),
        }
    }

    pub fn sync(
        &mut self,
        desc: &ContentTransitionHostDesc,
        policy: MotionPolicy,
        store: &mut WidgetStateStore,
    ) -> ContentTransitionSyncResult {
        self.sync_with_loading_policy(
            desc,
            policy,
            unbound_theme::LoadingFeedbackPolicy::default(),
            store,
        )
    }

    pub fn sync_with_loading_policy(
        &mut self,
        desc: &ContentTransitionHostDesc,
        policy: MotionPolicy,
        loading_policy: unbound_theme::LoadingFeedbackPolicy,
        store: &mut WidgetStateStore,
    ) -> ContentTransitionSyncResult {
        self.transition.set_policy(policy);
        self.mount_controller
            .set_default_policy(desc.default_mount_policy);
        for page in &desc.pages {
            if let Some(override_policy) = page.mount_policy {
                self.mount_controller
                    .set_scope_policy(page.page_id, override_policy);
            } else {
                self.mount_controller.clear_scope_policy(page.page_id);
            }
        }

        let next_index = desc
            .pages
            .iter()
            .position(|page| page.page_id == desc.active_page_id);
        let active_page_id = if next_index.is_some() {
            desc.active_page_id
        } else if let Some(first) = desc.pages.first() {
            first.page_id
        } else {
            desc.active_page_id
        };
        let resolved_next_index = next_index.unwrap_or(0);

        if self.active_page_id != Some(active_page_id) {
            let previous_page_id = self.active_page_id;
            let requested_mode =
                self.resolve_requested_mode(desc, previous_page_id, active_page_id);
            if let Some(prev_id) = previous_page_id {
                let info = desc.transition_override.unwrap_or_else(|| {
                    infer_navigation_transition(desc.axis, self.active_index, resolved_next_index)
                });
                let prev_spec = desc.find_page(prev_id);
                let outgoing_renderable = prev_spec.is_some_and(|spec| spec.renderable)
                    && self.mount_controller.is_mounted(prev_id);
                self.transition.navigate_with_mode(
                    active_page_id,
                    info,
                    requested_mode,
                    outgoing_renderable,
                );
            } else {
                self.transition = PageTransitionState::new(active_page_id)
                    .with_mode(requested_mode)
                    .with_policy(policy);
            }
            self.active_page_id = Some(active_page_id);
            self.active_index = Some(resolved_next_index);
        } else {
            let requested_mode = self.resolve_requested_mode(
                desc,
                self.transition.outgoing_route_id(),
                active_page_id,
            );
            if requested_mode == TransitionMode::SingleEnter
                && self.transition.mode() != TransitionMode::SingleEnter
            {
                self.transition.set_mode(TransitionMode::SingleEnter);
            }
        }

        if let Some(out_id) = self.transition.outgoing_route_id() {
            let still_renderable = desc.find_page(out_id).is_some_and(|spec| spec.renderable)
                && self.mount_controller.is_mounted(out_id);
            if !still_renderable {
                self.transition.set_outgoing_renderable(false);
            }
        }

        let all_scopes: Vec<u64> = desc.pages.iter().map(|page| page.page_id).collect();
        let exiting_scope = self.transition.outgoing_route_id();
        let mount_outcome = self.mount_controller.sync(
            &all_scopes,
            (!all_scopes.is_empty()).then_some(active_page_id),
            exiting_scope,
            store,
        );

        for &evicted_id in &mount_outcome.evicted_scopes {
            self.loading_gates.remove(&evicted_id);
            self.last_notified_ready.remove(&evicted_id);
        }

        let mut ready_scroll_keys = Vec::new();
        for &scope_id in &mount_outcome.render_scopes {
            let Some(page) = desc.find_page(scope_id) else {
                continue;
            };
            let is_active = scope_id == active_page_id;
            let effective_loading = if is_active {
                desc.loading || page.loading
            } else {
                page.loading
            };
            let effective_config =
                desc.effective_loading_config_with_default(scope_id, loading_policy);
            let gate = self
                .loading_gates
                .entry(scope_id)
                .or_insert_with(|| LoadingGateState::with_config(effective_config));
            gate.set_config(effective_config);
            gate.set_loading_with_policy(effective_loading, policy);

            let ready = gate.content_ready();
            let prev_ready = self.last_notified_ready.get(&scope_id).copied();
            if ready && prev_ready != Some(true) {
                ready_scroll_keys.extend(page.scroll_persist_keys.iter().cloned());
                if is_active {
                    ready_scroll_keys.extend(desc.scroll_persist_keys.iter().cloned());
                }
            }
            self.last_notified_ready.insert(scope_id, ready);
        }

        let active_gate = self.loading_gates.get(&active_page_id);
        let active_loading_phase =
            active_gate.map_or(LoadingGatePhase::Ready, LoadingGateState::phase);
        let active_content_ready = active_gate.is_none_or(LoadingGateState::content_ready);
        let frame = self.transition.current_frame();
        let needs_animation = self.needs_continuous_animation(policy);
        let next_discrete_wake_ms = self.next_discrete_wake_ms();

        ContentTransitionSyncResult {
            frame,
            mount_outcome,
            active_loading_phase,
            active_content_ready,
            ready_scroll_keys,
            needs_animation,
            next_discrete_wake_ms,
        }
    }

    pub fn tick(&mut self, dt_s: f32, policy: MotionPolicy) -> bool {
        let outcome = self.tick_detailed(dt_s, policy);
        outcome.needs_continuous || outcome.next_discrete_wake_ms.is_some()
    }

    pub(crate) fn tick_detailed(
        &mut self,
        dt_s: f32,
        policy: MotionPolicy,
    ) -> ContentHostTickOutcome {
        let transition_was_anim = self.transition.is_animating();
        let transition_still_anim = self.transition.tick_with_policy(dt_s, policy);
        let mut structural_changed = transition_was_anim || transition_still_anim;

        for gate in self.loading_gates.values_mut() {
            let prev_phase = gate.phase();
            let prev_tier = gate.tier();
            let prev_ready = gate.content_ready();
            let _ = gate.tick(dt_s, policy);
            let next_phase = gate.phase();
            let next_tier = gate.tier();
            let next_ready = gate.content_ready();
            if prev_phase != next_phase
                || prev_tier != next_tier
                || prev_ready != next_ready
                || prev_phase == LoadingGatePhase::Revealing
                || next_phase == LoadingGatePhase::Revealing
            {
                structural_changed = true;
            }
        }

        ContentHostTickOutcome {
            structural_changed,
            needs_continuous: self.needs_continuous_animation(policy),
            next_discrete_wake_ms: self.next_discrete_wake_ms(),
        }
    }

    #[must_use]
    pub fn needs_continuous_animation(&self, policy: MotionPolicy) -> bool {
        self.transition.is_animating()
            || self
                .loading_gates
                .values()
                .any(|gate| gate.needs_continuous_animation(policy))
    }

    #[must_use]
    pub fn next_discrete_wake_ms(&self) -> Option<u32> {
        self.loading_gates
            .values()
            .filter_map(LoadingGateState::next_discrete_wake_ms)
            .min()
    }

    #[must_use]
    pub fn is_animating(&self, policy: MotionPolicy) -> bool {
        self.needs_continuous_animation(policy) || self.next_discrete_wake_ms().is_some()
    }

    #[must_use]
    pub const fn transition(&self) -> &PageTransitionState {
        &self.transition
    }

    #[must_use]
    pub const fn mount_controller(&self) -> &MountPolicyController {
        &self.mount_controller
    }

    #[must_use]
    pub fn loading_gate(&self, page_id: u64) -> Option<&LoadingGateState> {
        self.loading_gates.get(&page_id)
    }

    #[must_use]
    pub const fn active_page_id(&self) -> Option<u64> {
        self.active_page_id
    }

    fn resolve_requested_mode(
        &self,
        desc: &ContentTransitionHostDesc,
        outgoing_page_id: Option<u64>,
        incoming_page_id: u64,
    ) -> TransitionMode {
        let incoming_override = desc
            .find_page(incoming_page_id)
            .and_then(|page| page.transition_mode);
        let outgoing_override = outgoing_page_id
            .and_then(|id| desc.find_page(id))
            .and_then(|page| page.transition_mode);
        if incoming_override == Some(TransitionMode::SingleEnter)
            || outgoing_override == Some(TransitionMode::SingleEnter)
        {
            return TransitionMode::SingleEnter;
        }
        incoming_override.unwrap_or(desc.transition_mode)
    }
}

#[derive(Clone, Debug)]
pub struct LoadingScopeState {
    gate: LoadingGateState,
}

impl Default for LoadingScopeState {
    fn default() -> Self {
        Self::new()
    }
}

impl LoadingScopeState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            gate: LoadingGateState::new(),
        }
    }

    pub fn sync(
        &mut self,
        loading: bool,
        tier_policy: &LoadingTierPolicy,
        motion: MotionPolicy,
    ) -> LoadingGateState {
        self.sync_with_loading_policy(
            loading,
            Some(tier_policy),
            unbound_theme::LoadingFeedbackPolicy::default(),
            motion,
        )
    }

    pub fn sync_with_loading_policy(
        &mut self,
        loading: bool,
        tier_policy: Option<&LoadingTierPolicy>,
        default_policy: unbound_theme::LoadingFeedbackPolicy,
        motion: MotionPolicy,
    ) -> LoadingGateState {
        let cfg = tier_policy.map_or_else(
            || LoadingGateConfig::from_policy(default_policy),
            LoadingTierPolicy::gate_config,
        );
        self.gate.set_config(cfg);
        self.gate.set_loading_with_policy(loading, motion);
        self.gate
    }

    pub(crate) fn tick_detailed(
        &mut self,
        dt_s: f32,
        motion: MotionPolicy,
    ) -> ContentHostTickOutcome {
        let prev_phase = self.gate.phase();
        let prev_tier = self.gate.tier();
        let prev_ready = self.gate.content_ready();
        let _ = self.gate.tick(dt_s, motion);
        let next_phase = self.gate.phase();
        let next_tier = self.gate.tier();
        let next_ready = self.gate.content_ready();
        let structural_changed = prev_phase != next_phase
            || prev_tier != next_tier
            || prev_ready != next_ready
            || prev_phase == LoadingGatePhase::Revealing
            || next_phase == LoadingGatePhase::Revealing;
        ContentHostTickOutcome {
            structural_changed,
            needs_continuous: self.gate.needs_continuous_animation(motion),
            next_discrete_wake_ms: self.gate.next_discrete_wake_ms(),
        }
    }

    #[must_use]
    pub const fn gate(&self) -> &LoadingGateState {
        &self.gate
    }

    #[must_use]
    pub fn needs_continuous_animation(&self, motion: MotionPolicy) -> bool {
        self.gate.needs_continuous_animation(motion)
    }

    #[must_use]
    pub fn next_discrete_wake_ms(&self) -> Option<u32> {
        self.gate.next_discrete_wake_ms()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SkeletonBoxWidget {
    pub desc: SkeletonDesc,
    pub policy: MotionPolicy,
}

impl SkeletonBoxWidget {
    #[must_use]
    pub const fn new(desc: SkeletonDesc, policy: MotionPolicy) -> Self {
        Self { desc, policy }
    }
}

impl UiWidget for SkeletonBoxWidget {
    type State = SkeletonState;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::Decorative;

    fn sync_state(&self, state: &mut Self::State) {
        if let Some(shared) = self.desc.shared_phase {
            state.set_phase(shared);
        }
    }

    fn tick(&self, state: &mut Self::State, dt: f32, policy: MotionPolicy) -> WidgetTickOutcome {
        if !self.desc.animated || policy.should_snap_for(MotionCategory::Decorative, false) {
            return WidgetTickOutcome::IDLE;
        }
        let changed = state.tick_with_policy(dt, true, policy);
        WidgetTickOutcome {
            repaint: changed,
            relayout: false,
            keep_animating: true,
        }
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        self.desc.animated
            && !self
                .policy
                .should_snap_for(MotionCategory::Decorative, false)
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let w = if self.desc.rect.width() > 0.0 && self.desc.rect.width().is_finite() {
            self.desc.rect.width()
        } else {
            120.0
        };
        let h = if self.desc.rect.height() > 0.0 && self.desc.rect.height().is_finite() {
            self.desc.rect.height()
        } else {
            16.0
        };
        Vec2::new(w, h)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _state: ControlState,
        widget_state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut resolved = self.desc;
        resolved.rect = rect;
        resolved.shared_phase = None;
        resolved.render_with_policy(widget_state, self.policy)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SkeletonPresetWidget {
    pub preset: SkeletonPreset,
    pub animated: bool,
    pub label: String,
    pub shared_phase: Option<f32>,
    pub policy: MotionPolicy,
}

impl SkeletonPresetWidget {
    #[must_use]
    pub fn new(preset: SkeletonPreset, animated: bool, policy: MotionPolicy) -> Self {
        Self {
            preset,
            animated,
            label: "Loading".to_owned(),
            shared_phase: None,
            policy,
        }
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub fn with_shared_phase(mut self, phase: Option<f32>) -> Self {
        self.shared_phase = phase.map(|p| {
            if p.is_finite() {
                p.rem_euclid(1.0)
            } else {
                0.0
            }
        });
        self
    }
}

impl UiWidget for SkeletonPresetWidget {
    type State = SkeletonState;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::Decorative;

    fn sync_state(&self, state: &mut Self::State) {
        if let Some(shared) = self.shared_phase {
            state.set_phase(shared);
        }
    }

    fn tick(&self, state: &mut Self::State, dt: f32, policy: MotionPolicy) -> WidgetTickOutcome {
        if !self.animated || policy.should_snap_for(MotionCategory::Decorative, false) {
            return WidgetTickOutcome::IDLE;
        }
        let changed = state.tick_with_policy(dt, true, policy);
        WidgetTickOutcome {
            repaint: changed,
            relayout: false,
            keep_animating: true,
        }
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        self.animated
            && !self
                .policy
                .should_snap_for(MotionCategory::Decorative, false)
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(240.0, 140.0)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _state: ControlState,
        widget_state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let placeholder = LoadingPlaceholder::new(rect)
            .with_preset(self.preset.clone())
            .with_animated(self.animated)
            .with_label(self.label.clone());
        placeholder.render(widget_state, &SpinnerState::new(), true, self.policy)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpinnerWidget {
    pub desc: SpinnerDesc,
    pub active: bool,
    pub shared_phase: Option<f32>,
    pub policy: MotionPolicy,
}

impl SpinnerWidget {
    #[must_use]
    pub const fn new(desc: SpinnerDesc, active: bool, policy: MotionPolicy) -> Self {
        Self {
            desc,
            active,
            shared_phase: None,
            policy,
        }
    }

    #[must_use]
    pub fn with_shared_phase(mut self, phase: Option<f32>) -> Self {
        self.shared_phase = phase.map(|p| {
            if p.is_finite() {
                p.rem_euclid(1.0)
            } else {
                0.0
            }
        });
        self
    }
}

impl UiWidget for SpinnerWidget {
    type State = SpinnerState;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::Decorative;

    fn sync_state(&self, state: &mut Self::State) {
        if let Some(shared) = self.shared_phase {
            state.set_phase(shared);
        }
    }

    fn tick(&self, state: &mut Self::State, dt: f32, policy: MotionPolicy) -> WidgetTickOutcome {
        if !self.active || policy.reduced_motion {
            return WidgetTickOutcome::IDLE;
        }
        state.tick(dt, policy)
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        self.active && !self.policy.reduced_motion
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let w = if self.desc.rect.width() > 0.0 && self.desc.rect.width().is_finite() {
            self.desc.rect.width()
        } else {
            24.0
        };
        let h = if self.desc.rect.height() > 0.0 && self.desc.rect.height().is_finite() {
            self.desc.rect.height()
        } else {
            24.0
        };
        Vec2::new(w, h)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        state: ControlState,
        widget_state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut resolved = self.desc.clone();
        resolved.rect = rect;
        if self.active
            && !self
                .policy
                .should_snap_for(unbound_anim::MotionCategory::Decorative, false)
        {
            resolved.phase = widget_state.phase();
        }
        resolved.render_with_opacity(state, 1.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LoadingOverlayWidget {
    pub desc: LoadingOverlayDesc,
    pub shared_phase: Option<f32>,
    pub policy: MotionPolicy,
}

impl LoadingOverlayWidget {
    #[must_use]
    pub const fn new(desc: LoadingOverlayDesc, policy: MotionPolicy) -> Self {
        Self {
            desc,
            shared_phase: None,
            policy,
        }
    }

    #[must_use]
    pub fn with_shared_phase(mut self, phase: Option<f32>) -> Self {
        self.shared_phase = phase.map(|p| {
            if p.is_finite() {
                p.rem_euclid(1.0)
            } else {
                0.0
            }
        });
        self
    }
}

impl UiWidget for LoadingOverlayWidget {
    type State = SpinnerState;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::Decorative;

    fn sync_state(&self, state: &mut Self::State) {
        if let Some(shared) = self.shared_phase {
            state.set_phase(shared);
        }
    }

    fn tick(&self, state: &mut Self::State, dt: f32, policy: MotionPolicy) -> WidgetTickOutcome {
        if !self.desc.active || policy.reduced_motion {
            return WidgetTickOutcome::IDLE;
        }
        state.tick(dt, policy)
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        self.desc.active && !self.policy.reduced_motion
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let w = if self.desc.rect.width() > 0.0 && self.desc.rect.width().is_finite() {
            self.desc.rect.width()
        } else {
            160.0
        };
        let h = if self.desc.rect.height() > 0.0 && self.desc.rect.height().is_finite() {
            self.desc.rect.height()
        } else {
            120.0
        };
        Vec2::new(w, h)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        state: ControlState,
        widget_state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut resolved = self.desc.clone();
        resolved.rect = rect;
        if resolved.active
            && !self
                .policy
                .should_snap_for(unbound_anim::MotionCategory::Decorative, false)
        {
            resolved.phase = widget_state.phase();
        }
        emit_loading_overlay(&resolved, state)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct HostLoadingPlaceholderState {
    pub(crate) skeleton: SkeletonState,
    pub(crate) spinner: SpinnerState,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HostLoadingPlaceholderWidget {
    pub(crate) placeholder: LoadingPlaceholder,
    pub(crate) skeleton_state: SkeletonState,
    pub(crate) spinner_state: SpinnerState,
    pub(crate) busy: bool,
    pub(crate) policy: MotionPolicy,
}

impl UiWidget for HostLoadingPlaceholderWidget {
    type State = HostLoadingPlaceholderState;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::Decorative;

    fn sync_state(&self, state: &mut Self::State) {
        state.skeleton = self.skeleton_state;
        state.spinner = self.spinner_state;
    }

    fn tick(&self, state: &mut Self::State, dt: f32, policy: MotionPolicy) -> WidgetTickOutcome {
        if !self.placeholder.animated
            || !self.busy
            || policy.should_snap_for(MotionCategory::Decorative, false)
        {
            return WidgetTickOutcome::IDLE;
        }
        let sk_changed = state.skeleton.tick_with_policy(dt, true, policy);
        let sp_outcome = state.spinner.tick(dt, policy);
        WidgetTickOutcome {
            repaint: sk_changed || sp_outcome.repaint,
            relayout: false,
            keep_animating: true,
        }
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        self.placeholder.animated
            && self.busy
            && !self
                .policy
                .should_snap_for(MotionCategory::Decorative, false)
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(240.0, 140.0)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _state: ControlState,
        widget_state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut resolved = self.placeholder.clone();
        resolved.rect = rect;
        resolved.shared_phase = None;
        resolved.render(
            &widget_state.skeleton,
            &widget_state.spinner,
            self.busy,
            self.policy,
        )
    }
}

#[cfg(test)]
mod tests {
    use unbound_anim::MotionPolicy;
    use unbound_widgets::{
        LoadingGateConfig, LoadingGatePhase, NavigationTransitionInfo,
        NavigationViewPaneDisplayMode, PersistKey, SkeletonPreset, TransitionMode,
    };

    use super::{ContentPageSpec, ContentTransitionHostDesc, ContentTransitionHostState};
    use crate::state_store::{MountPhase, MountPolicy, WidgetStateStore};

    #[test]
    fn dual_slide_protects_outgoing_until_finish_then_freezes_or_evicts_by_policy() {
        let mut store = WidgetStateStore::new();
        let mut state = ContentTransitionHostState::new(1, MountPolicy::lazy_keep_alive(None));
        let policy = MotionPolicy::normal();

        let desc1 = ContentTransitionHostDesc::tabs(
            vec![
                ContentPageSpec::new(1),
                ContentPageSpec::new(2).with_mount_policy(MountPolicy::LazyUnmount),
                ContentPageSpec::new(3),
            ],
            1,
        )
        .with_transition_mode(TransitionMode::DualSlide);
        store.begin_frame();
        let sync1 = state.sync(&desc1, policy, &mut store);
        assert_eq!(sync1.mount_outcome.render_scopes, vec![1]);
        store.with_scope(1, |s| {
            *s.use_state::<u32>(101) = 42;
        });
        let _ = store.end_frame();

        let desc2 = ContentTransitionHostDesc::tabs(desc1.pages.clone(), 2)
            .with_transition_mode(TransitionMode::DualSlide);
        store.begin_frame();
        let sync2 = state.sync(&desc2, policy, &mut store);
        assert_eq!(sync2.frame.effective_mode, TransitionMode::DualSlide);
        assert_eq!(sync2.frame.incoming_route_id, 2);
        assert_eq!(sync2.frame.outgoing_route_id, Some(1));
        assert_eq!(
            state.transition().transition(),
            NavigationTransitionInfo::SlideFromRight
        );
        assert!(sync2.mount_outcome.render_scopes.contains(&1));
        assert!(sync2.mount_outcome.render_scopes.contains(&2));
        assert!(!store.is_scope_frozen(1));
        store.with_scope(1, |s| {
            let _ = s.use_state::<u32>(101);
        });
        store.with_scope(2, |s| {
            *s.use_state::<u32>(201) = 77;
        });
        let _ = store.end_frame();

        let mut steps = 0;
        while state.tick(0.05, policy) {
            steps += 1;
            assert!(steps < 60, "transition must converge within bounded steps");
        }
        store.begin_frame();
        let sync3 = state.sync(&desc2, policy, &mut store);
        assert_eq!(sync3.frame.outgoing_route_id, None);
        assert_eq!(sync3.mount_outcome.render_scopes, vec![2]);
        assert!(store.is_scope_frozen(1));
        assert_eq!(state.mount_controller().phase(1), MountPhase::Frozen);
        store.with_scope(2, |s| {
            let _ = s.use_state::<u32>(201);
        });
        let changes = store.end_frame();
        assert!(changes.unmounted.is_empty());
        assert_eq!(store.get::<u32>(101), Some(&42));

        let desc3 = ContentTransitionHostDesc::tabs(desc1.pages, 3)
            .with_transition_mode(TransitionMode::DualSlide);
        store.begin_frame();
        let sync4 = state.sync(&desc3, policy, &mut store);
        assert_eq!(sync4.frame.outgoing_route_id, Some(2));
        while state.tick(0.05, policy) {}
        store.begin_frame();
        let sync5 = state.sync(&desc3, policy, &mut store);
        assert!(sync5.mount_outcome.evicted_scopes.contains(&2));
        assert_eq!(state.mount_controller().phase(2), MountPhase::Unmounted);
        let changes_after = store.end_frame();
        assert!(changes_after.unmounted.contains(&201));
        assert_eq!(store.get::<u32>(101), Some(&42));
    }

    #[test]
    fn unrenderable_or_explicit_single_enter_degrades_safely() {
        let mut store = WidgetStateStore::new();
        let mut state = ContentTransitionHostState::new(1, MountPolicy::default());
        let policy = MotionPolicy::normal();

        let desc1 = ContentTransitionHostDesc::tabs(
            vec![
                ContentPageSpec::new(1).with_renderable(false),
                ContentPageSpec::new(2),
                ContentPageSpec::new(3).with_transition_mode(TransitionMode::SingleEnter),
            ],
            1,
        )
        .with_transition_mode(TransitionMode::DualSlide);
        let _ = state.sync(&desc1, policy, &mut store);

        let desc2 = ContentTransitionHostDesc::tabs(desc1.pages.clone(), 2)
            .with_transition_mode(TransitionMode::DualSlide);
        let sync2 = state.sync(&desc2, policy, &mut store);
        assert_eq!(sync2.frame.effective_mode, TransitionMode::SingleEnter);
        assert_eq!(sync2.frame.outgoing_route_id, None);
        assert!(sync2.frame.incoming.active);

        while state.tick(0.05, policy) {}
        let desc3 = ContentTransitionHostDesc::tabs(desc1.pages, 3)
            .with_transition_mode(TransitionMode::DualSlide);
        let sync3 = state.sync(&desc3, policy, &mut store);
        assert_eq!(sync3.frame.effective_mode, TransitionMode::SingleEnter);
        assert_eq!(sync3.frame.outgoing_route_id, None);
    }

    #[test]
    fn default_single_enter_has_no_outgoing_overlay_across_frames() {
        let mut store = WidgetStateStore::new();
        let mut state = ContentTransitionHostState::new(1, MountPolicy::default());
        let policy = MotionPolicy::normal();

        let pages = vec![ContentPageSpec::new(1), ContentPageSpec::new(2)];
        let desc1 = ContentTransitionHostDesc::navigation(
            pages.clone(),
            1,
            NavigationViewPaneDisplayMode::Left,
        );
        assert_eq!(desc1.transition_mode, TransitionMode::SingleEnter);

        store.begin_frame();
        let _ = state.sync(&desc1, policy, &mut store);
        let _ = store.end_frame();

        let desc2 =
            ContentTransitionHostDesc::navigation(pages, 2, NavigationViewPaneDisplayMode::Left);
        store.begin_frame();
        let sync2 = state.sync(&desc2, policy, &mut store);
        assert_eq!(sync2.frame.effective_mode, TransitionMode::SingleEnter);
        assert_eq!(sync2.frame.incoming_route_id, 2);
        assert_eq!(sync2.frame.outgoing_route_id, None);
        assert_eq!(sync2.frame.outgoing, None);
        assert_eq!(sync2.mount_outcome.render_scopes, vec![2]);
        assert!(sync2.needs_animation);
        let _ = store.end_frame();

        let mut steps = 0;
        while state.tick(0.03, policy) {
            steps += 1;
            assert!(steps < 60);
            let frame = state.transition().current_frame();
            assert_eq!(frame.effective_mode, TransitionMode::SingleEnter);
            assert_eq!(frame.outgoing_route_id, None);
            assert_eq!(frame.outgoing, None);
        }
    }

    #[test]
    fn reduced_motion_snaps_instantly_and_navigation_axis_adapts() {
        let mut store = WidgetStateStore::new();
        let mut state = ContentTransitionHostState::new(10, MountPolicy::default());

        let side_desc1 = ContentTransitionHostDesc::navigation(
            vec![ContentPageSpec::new(10), ContentPageSpec::new(20)],
            10,
            NavigationViewPaneDisplayMode::Left,
        );
        let _ = state.sync(&side_desc1, MotionPolicy::normal(), &mut store);
        let side_desc2 = ContentTransitionHostDesc::navigation(
            side_desc1.pages.clone(),
            20,
            NavigationViewPaneDisplayMode::Left,
        );
        let sync_normal = state.sync(&side_desc2, MotionPolicy::normal(), &mut store);
        assert_eq!(
            state.transition().transition(),
            NavigationTransitionInfo::SlideFromBottom
        );
        assert!(sync_normal.needs_animation);

        let sync_reduced = state.sync(&side_desc1, MotionPolicy::reduced(), &mut store);
        assert!(!sync_reduced.needs_animation);
        assert!(!state.tick(0.016, MotionPolicy::reduced()));
    }

    #[test]
    fn loading_gate_links_content_ready_and_scroll_persist_keys() {
        let mut store = WidgetStateStore::new();
        let mut state = ContentTransitionHostState::new(1, MountPolicy::default());
        let policy = MotionPolicy::normal();
        let scroll_key = PersistKey::new("settings.list");

        let loading_desc = ContentTransitionHostDesc::tabs(
            vec![
                ContentPageSpec::new(1)
                    .with_loading(true)
                    .with_loading_config(LoadingGateConfig::immediate().with_min_visible_ms(100))
                    .with_loading_preset(SkeletonPreset::list(4))
                    .with_scroll_persist_key(scroll_key.clone()),
            ],
            1,
        );

        let sync_loading = state.sync(&loading_desc, policy, &mut store);
        assert_eq!(sync_loading.active_loading_phase, LoadingGatePhase::Visible);
        assert!(!sync_loading.active_content_ready);
        assert!(sync_loading.ready_scroll_keys.is_empty());
        assert!(sync_loading.needs_animation);

        assert!(state.tick(0.12, policy));
        let ready_desc = ContentTransitionHostDesc::tabs(
            vec![
                ContentPageSpec::new(1)
                    .with_loading(false)
                    .with_loading_config(LoadingGateConfig::immediate().with_min_visible_ms(100))
                    .with_scroll_persist_key(scroll_key.clone()),
            ],
            1,
        );
        let sync_ready = state.sync(&ready_desc, policy, &mut store);
        assert!(sync_ready.active_content_ready);
        assert_eq!(sync_ready.ready_scroll_keys, vec![scroll_key]);

        let mut steps = 0;
        while state.tick(0.05, policy) {
            steps += 1;
            assert!(steps < 60);
        }
        let sync_settled = state.sync(&ready_desc, policy, &mut store);
        assert_eq!(sync_settled.active_loading_phase, LoadingGatePhase::Ready);
        assert!(!sync_settled.needs_animation);
    }

    #[test]
    fn app_runtime_drives_content_transition_host_and_loading_shortcuts_to_idle() {
        use unbound_abi::NodeFlags;
        use unbound_math::{Rect, Vec2};
        use unbound_widgets::{LoadingOverlayDesc, SkeletonDesc, SpinnerDesc};

        use crate::{
            AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
        };
        use unbound_text::TextStyle;

        struct HostTestState {
            active_page: u64,
            show_shortcuts: bool,
        }

        struct HostTestApp;

        impl Application for HostTestApp {
            type State = HostTestState;

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                HostTestState {
                    active_page: 1,
                    show_shortcuts: false,
                }
            }

            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                match event {
                    AppEvent::Custom { id: 1, .. } => {
                        state.active_page = 2;
                        EventOutcome::new(DirtyFlags::ALL)
                    }
                    AppEvent::Custom { id: 2, .. } => {
                        state.active_page = 1;
                        EventOutcome::new(DirtyFlags::ALL)
                    }
                    AppEvent::Custom { id: 3, .. } => {
                        state.show_shortcuts = true;
                        EventOutcome::new(DirtyFlags::ALL)
                    }
                    AppEvent::Custom { id: 4, .. } => {
                        state.show_shortcuts = false;
                        EventOutcome::new(DirtyFlags::ALL)
                    }
                    _ => EventOutcome::new(DirtyFlags::NONE),
                }
            }

            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let pages = vec![ContentPageSpec::new(1), ContentPageSpec::new(2)];
                ui.tab_content_host(9001u64, pages, state.active_page, |page_ui, page_id| {
                    *page_ui.use_state::<u32>(page_id * 100) = page_id as u32 * 10;
                    page_ui.text(
                        page_id * 100 + 1,
                        format!("Page {page_id}"),
                        TextStyle::default(),
                    );
                });
                if state.show_shortcuts {
                    ui.skeleton_preset(9101u64, SkeletonPreset::settings_cards(2), true);
                    ui.skeleton_box(
                        9102u64,
                        SkeletonDesc::new(Rect::new(0.0, 0.0, 80.0, 16.0)).animated(),
                    );
                    ui.spinner(
                        9103u64,
                        SpinnerDesc::new(Rect::new(0.0, 0.0, 24.0, 24.0), 0.0),
                    );
                    ui.loading_overlay(
                        9104u64,
                        LoadingOverlayDesc::new(Rect::new(0.0, 0.0, 200.0, 100.0), true, 0.0),
                    );
                }
            }
        }

        let mut rt = AppRuntime::new(HostTestApp, Vec2::new(800.0, 600.0));
        rt.set_motion_policy(unbound_anim::MotionPolicy::normal());
        let _ = rt.frame(0.0);

        let host_node = rt.node_keys.get(&9001u64).copied();
        assert!(host_node.is_some());
        if let Some(node_id) = host_node {
            let has_clip = rt
                .world()
                .get(node_id)
                .is_some_and(|n| n.desc.has(NodeFlags::CLIP));
            assert!(has_clip);
        }

        let _ = rt.dispatch(AppEvent::Custom {
            id: 1,
            payload: String::new(),
        });
        let _ = rt.frame(0.0);
        let first_tick = rt.tick(0.016);
        assert_ne!(first_tick, DirtyFlags::NONE);
        let _ = rt.frame(0.0);

        let mut settled = false;
        for _ in 0..80 {
            let d = rt.tick(0.05);
            let _ = rt.frame(0.0);
            if d == DirtyFlags::NONE {
                settled = true;
                break;
            }
        }
        assert!(
            settled,
            "content transition host must settle to DirtyFlags::NONE"
        );

        assert_eq!(rt.tick(0.016), DirtyFlags::NONE);

        let _ = rt.dispatch(AppEvent::Custom {
            id: 3,
            payload: String::new(),
        });
        let _ = rt.frame(0.0);
        assert_ne!(rt.tick(0.016), DirtyFlags::NONE);

        rt.set_motion_policy(MotionPolicy::reduced());
        let _ = rt.frame(0.0);
        assert_eq!(rt.tick(0.016), DirtyFlags::NONE);

        let _ = rt.dispatch(AppEvent::Custom {
            id: 2,
            payload: String::new(),
        });
        let _ = rt.frame(0.0);
        assert_eq!(rt.tick(0.016), DirtyFlags::NONE);
    }

    #[test]
    fn skeleton_policy_supports_explicit_variants() {
        let auto_policy: super::SkeletonPolicy = super::SkeletonPolicy::AutoDerived;
        let sync_policy: super::SkeletonPolicy = super::SkeletonPolicy::SyncInMemory;
        let custom_policy: super::SkeletonPolicy<u32> = super::SkeletonPolicy::Custom(42);

        assert_eq!(auto_policy, super::SkeletonPolicy::AutoDerived);
        assert_eq!(sync_policy, super::SkeletonPolicy::SyncInMemory);
        assert_eq!(custom_policy, super::SkeletonPolicy::Custom(42));
        assert_ne!(auto_policy, sync_policy);
    }
}
