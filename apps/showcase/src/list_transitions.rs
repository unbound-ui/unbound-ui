use unbound_anim::{LayoutItemSnapshot, LayoutItemTransform, LayoutTransitionAxis, MotionPolicy};
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    WidgetLayoutTransition, WidgetLayoutTransitionSnapshot, stable_layout_item_key,
};

#[derive(Debug)]
pub struct ShowcaseListTransitions {
    pub components_hub: WidgetLayoutTransition,
    pub icons_fluent: WidgetLayoutTransition,
    pub icons_fluent_color: WidgetLayoutTransition,
    pub icons_duotone: WidgetLayoutTransition,
    motion_policy: MotionPolicy,
}

impl Default for ShowcaseListTransitions {
    fn default() -> Self {
        Self::new()
    }
}

impl ShowcaseListTransitions {
    #[must_use]
    pub fn new() -> Self {
        Self {
            components_hub: WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical),
            icons_fluent: WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical),
            icons_fluent_color: WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical),
            icons_duotone: WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical),
            motion_policy: MotionPolicy::normal(),
        }
    }

    pub fn set_motion_policy(&mut self, policy: MotionPolicy) {
        self.motion_policy = policy;
    }

    #[must_use]
    pub const fn motion_policy(&self) -> MotionPolicy {
        self.motion_policy
    }

    #[must_use]
    pub fn is_animating(&self) -> bool {
        self.components_hub.is_animating()
            || self.icons_fluent.is_animating()
            || self.icons_fluent_color.is_animating()
            || self.icons_duotone.is_animating()
    }

    pub fn step(&mut self, dt_secs: f32) -> bool {
        let safe_dt = if dt_secs.is_finite() && dt_secs > 0.0 {
            dt_secs.min(0.1)
        } else {
            0.0
        };
        let policy = self.motion_policy;
        let mut any_active = false;
        for ctrl in [
            &mut self.components_hub,
            &mut self.icons_fluent,
            &mut self.icons_fluent_color,
            &mut self.icons_duotone,
        ] {
            if ctrl.is_animating() {
                any_active = true;
                let _ = ctrl.step(safe_dt, policy);
            }
        }
        any_active || self.is_animating()
    }

    pub fn reconcile_components_hub(
        &mut self,
        snapshot: &WidgetLayoutTransitionSnapshot,
        dataset_epoch: u64,
    ) -> bool {
        self.components_hub.reconcile_auto_main_axis(
            snapshot,
            dataset_epoch,
            false,
            self.motion_policy,
        )
    }

    pub fn reconcile_icons_fluent(
        &mut self,
        snapshot: &WidgetLayoutTransitionSnapshot,
        dataset_epoch: u64,
    ) -> bool {
        self.icons_fluent.reconcile_auto_main_axis(
            snapshot,
            dataset_epoch,
            false,
            self.motion_policy,
        )
    }

    pub fn reconcile_icons_fluent_color(
        &mut self,
        snapshot: &WidgetLayoutTransitionSnapshot,
        dataset_epoch: u64,
    ) -> bool {
        self.icons_fluent_color.reconcile_auto_main_axis(
            snapshot,
            dataset_epoch,
            false,
            self.motion_policy,
        )
    }

    pub fn reconcile_icons_duotone(
        &mut self,
        snapshot: &WidgetLayoutTransitionSnapshot,
        dataset_epoch: u64,
    ) -> bool {
        self.icons_duotone.reconcile_auto_main_axis(
            snapshot,
            dataset_epoch,
            false,
            self.motion_policy,
        )
    }
}

#[inline]
#[must_use]
pub fn apply_flip_rect_offset(rect: Rect, transform: Option<LayoutItemTransform>) -> Rect {
    let Some(t) = transform.filter(|tr| !tr.is_spatial_identity()) else {
        return rect;
    };
    Rect::new(
        rect.origin.x + t.offset_x,
        rect.origin.y + t.offset_y,
        rect.size.x,
        rect.size.y,
    )
}

#[inline]
#[must_use]
pub fn hub_implemented_stable_key(id_debug_name: &str) -> u64 {
    stable_layout_item_key("showcase.hub.impl", id_debug_name)
}

#[inline]
#[must_use]
pub fn hub_planned_stable_key(roadmap_name: &str) -> u64 {
    stable_layout_item_key("showcase.hub.planned", roadmap_name)
}

#[inline]
#[must_use]
pub fn fluent_icon_stable_key(icon_name: &str) -> u64 {
    stable_layout_item_key("showcase.icons.fluent", icon_name)
}

#[inline]
#[must_use]
pub fn fluent_color_icon_stable_key(icon_name: &str) -> u64 {
    stable_layout_item_key("showcase.icons.fluent_color", icon_name)
}

#[inline]
#[must_use]
pub fn duotone_preset_stable_key(preset_name: &str) -> u64 {
    stable_layout_item_key("showcase.icons.duotone", preset_name)
}

#[inline]
#[must_use]
pub fn new_grid_snapshot(
    viewport_size: Vec2,
    scroll_offset_y: f32,
) -> WidgetLayoutTransitionSnapshot {
    let mut snapshot = WidgetLayoutTransitionSnapshot::empty(
        Rect::new(0.0, 0.0, viewport_size.x, viewport_size.y),
        LayoutTransitionAxis::Vertical,
    );
    snapshot.scroll_offset = Vec2::new(0.0, scroll_offset_y);
    snapshot
}

#[inline]
pub fn push_grid_item(snapshot: &mut WidgetLayoutTransitionSnapshot, key: u64, rect: Rect) {
    push_grid_item_with_visibility(snapshot, key, rect, true);
}

#[inline]
pub fn push_grid_item_with_visibility(
    snapshot: &mut WidgetLayoutTransitionSnapshot,
    key: u64,
    rect: Rect,
    visible: bool,
) {
    snapshot
        .items
        .push(LayoutItemSnapshot::new(key, rect, visible));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn showcase_grid_filter_triggers_flip_and_converges_to_idle() {
        let mut transitions = ShowcaseListTransitions::new();
        let k_a = hub_implemented_stable_key("Button");
        let k_b = hub_implemented_stable_key("Toggle");
        let k_c = hub_implemented_stable_key("Slider");

        let mut snap1 = new_grid_snapshot(Vec2::new(800.0, 600.0), 0.0);
        push_grid_item(&mut snap1, k_a, Rect::new(0.0, 0.0, 200.0, 120.0));
        push_grid_item(&mut snap1, k_b, Rect::new(212.0, 0.0, 200.0, 120.0));
        push_grid_item(&mut snap1, k_c, Rect::new(424.0, 0.0, 200.0, 120.0));
        assert!(!transitions.reconcile_components_hub(&snap1, 0));

        let mut snap2 = new_grid_snapshot(Vec2::new(800.0, 600.0), 0.0);
        push_grid_item(&mut snap2, k_a, Rect::new(0.0, 0.0, 200.0, 120.0));
        push_grid_item(&mut snap2, k_c, Rect::new(212.0, 0.0, 200.0, 120.0));
        assert!(transitions.reconcile_components_hub(&snap2, 0));
        let tf = transitions
            .components_hub
            .item_transform(k_c)
            .expect("reflowed item should carry FLIP transform");
        assert!(
            tf.offset_x > 100.0,
            "expected positive horizontal FLIP delta, got {}",
            tf.offset_x
        );

        for _ in 0..120 {
            if !transitions.step(1.0 / 60.0) {
                break;
            }
        }
        assert!(!transitions.is_animating());
        assert!(!transitions.step(1.0 / 60.0));
    }

    #[test]
    fn showcase_reduced_motion_snaps_instantly() {
        let mut transitions = ShowcaseListTransitions::new();
        transitions.set_motion_policy(MotionPolicy::reduced());
        let k_a = duotone_preset_stable_key("NewAdd");
        let k_b = duotone_preset_stable_key("Copy");

        let mut snap1 = new_grid_snapshot(Vec2::new(800.0, 600.0), 0.0);
        push_grid_item(&mut snap1, k_a, Rect::new(0.0, 0.0, 80.0, 84.0));
        push_grid_item(&mut snap1, k_b, Rect::new(88.0, 0.0, 80.0, 84.0));
        assert!(!transitions.reconcile_icons_duotone(&snap1, 0));

        let mut snap2 = new_grid_snapshot(Vec2::new(800.0, 600.0), 0.0);
        push_grid_item(&mut snap2, k_b, Rect::new(0.0, 0.0, 80.0, 84.0));
        assert!(!transitions.reconcile_icons_duotone(&snap2, 0));
        assert!(!transitions.is_animating());
    }
}
