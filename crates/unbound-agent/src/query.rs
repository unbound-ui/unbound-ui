use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_math::Rect;

#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NodePredicate {
    Disabled,
    Enabled,
    Selected,
    Unselected,
    Expanded,
    Collapsed,
    Focusable,
    Focused,
}

impl NodePredicate {
    #[must_use]
    pub fn matches(&self, node: &A11yNode, focused: bool) -> bool {
        match self {
            Self::Disabled => node.disabled,
            Self::Enabled => !node.disabled,
            Self::Selected => node.selected,
            Self::Unselected => !node.selected,
            Self::Expanded => node.expanded == Some(true),
            Self::Collapsed => node.expanded == Some(false),
            Self::Focusable => node.focusable,
            Self::Focused => focused,
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Enabled => "enabled",
            Self::Selected => "selected",
            Self::Unselected => "unselected",
            Self::Expanded => "expanded",
            Self::Collapsed => "collapsed",
            Self::Focusable => "focusable",
            Self::Focused => "focused",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SpatialRelation {
    RightOf,
    LeftOf,
    Below,
    Above,
    Near,
    Overlapping,
}

#[inline]
fn rect_is_finite(rect: Rect) -> bool {
    let min = rect.min();
    let max = rect.max();
    min.x.is_finite() && min.y.is_finite() && max.x.is_finite() && max.y.is_finite()
}

impl SpatialRelation {
    #[must_use]
    pub fn holds(self, anchor: Rect, candidate: Rect) -> bool {
        if !rect_is_finite(anchor) || !rect_is_finite(candidate) {
            return false;
        }
        let a = anchor.center();
        let c = candidate.center();
        if !a.x.is_finite() || !a.y.is_finite() || !c.x.is_finite() || !c.y.is_finite() {
            return false;
        }
        match self {
            Self::RightOf => c.x > a.x && (c.y - a.y).abs() <= anchor.height().max(1.0),
            Self::LeftOf => c.x < a.x && (c.y - a.y).abs() <= anchor.height().max(1.0),
            Self::Below => c.y > a.y && (c.x - a.x).abs() <= anchor.width().max(1.0),
            Self::Above => c.y < a.y && (c.x - a.x).abs() <= anchor.width().max(1.0),
            Self::Near => {
                let dx = c.x - a.x;
                let dy = c.y - a.y;
                dx * dx + dy * dy <= 48.0 * 48.0
            }
            Self::Overlapping => {
                let min_x = anchor.min().x.max(candidate.min().x);
                let min_y = anchor.min().y.max(candidate.min().y);
                let max_x = anchor.max().x.min(candidate.max().x);
                let max_y = anchor.max().y.min(candidate.max().y);
                max_x > min_x && max_y > min_y
            }
        }
    }
}

pub const OPTION_ROLES: [Role; 3] = [Role::ListBoxOption, Role::MenuListOption, Role::MenuItem];

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NodeQuery {
    pub role: Option<Role>,
    pub name: Option<String>,
    pub name_contains: Option<String>,
    pub value: Option<String>,
    pub within: Option<u64>,
    pub predicates: Vec<NodePredicate>,
    pub relative_to: Option<(u64, SpatialRelation)>,
    pub limit: usize,
}

impl NodeQuery {
    #[must_use]
    pub fn any() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn role(mut self, role: Role) -> Self {
        self.role = Some(role);
        self
    }

    #[must_use]
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    #[must_use]
    pub fn name_contains(mut self, name: impl Into<String>) -> Self {
        self.name_contains = Some(name.into());
        self
    }

    #[must_use]
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    #[must_use]
    pub fn within(mut self, ancestor: u64) -> Self {
        self.within = Some(ancestor);
        self
    }

    #[must_use]
    pub fn predicate(mut self, predicate: NodePredicate) -> Self {
        self.predicates.push(predicate);
        self
    }

    #[must_use]
    pub fn relative_to(mut self, anchor: u64, relation: SpatialRelation) -> Self {
        self.relative_to = Some((anchor, relation));
        self
    }

    #[must_use]
    pub fn limit(mut self, limit: usize) -> Self {
        self.limit = limit;
        self
    }

    #[must_use]
    pub fn matches(&self, node: &A11yNode, focused: bool) -> bool {
        if let Some(role) = self.role {
            if node.role != role {
                return false;
            }
        }
        if let Some(name) = &self.name {
            if node.label != *name {
                return false;
            }
        }
        if let Some(contains) = &self.name_contains {
            if !node.label.contains(contains.as_str()) {
                return false;
            }
        }
        if let Some(value) = &self.value {
            if node.value != *value {
                return false;
            }
        }
        self.predicates
            .iter()
            .all(|predicate| predicate.matches(node, focused))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCommandBinding {
    pub command_id: String,
    pub title: String,
    pub group: String,
    pub shortcut: Option<String>,
    pub phase: String,
    pub context: Option<String>,
    pub overridden: bool,
}

#[must_use]
pub fn discover_command_shortcuts(
    registry: &unbound_input::CommandRegistry,
    overrides: &unbound_input::KeymapOverrides,
) -> Vec<AgentCommandBinding> {
    registry
        .resolve_effective_bindings(overrides)
        .into_iter()
        .map(|eff| AgentCommandBinding {
            command_id: eff.command_id.0,
            title: eff.title,
            group: eff.group,
            shortcut: eff.sequence.map(|seq| seq.display_label()),
            phase: eff.phase.label().to_owned(),
            context: eff.context,
            overridden: eff.overridden,
        })
        .collect()
}

#[cfg(test)]
mod shortcut_tests {
    use super::*;
    use unbound_input::{
        CommandId, CommandRegistry, InputChord, InputSequence, KeymapOverrides, TriggerPhase,
        builtin_commands,
    };

    #[test]
    fn agent_discovers_live_overridden_shortcuts() {
        let reg = CommandRegistry::with_builtin_defaults();
        let mut ov = KeymapOverrides::new();
        ov.set_binding(
            CommandId::new(builtin_commands::PALETTE_TOGGLE),
            InputSequence::single(InputChord::function(9)),
            TriggerPhase::Press,
            None,
        );
        let list = discover_command_shortcuts(&reg, &ov);
        let item = list
            .iter()
            .find(|b| b.command_id == builtin_commands::PALETTE_TOGGLE)
            .expect("palette command present");
        assert_eq!(item.shortcut.as_deref(), Some("F9"));
        assert!(item.overridden);
    }
}

#[cfg(test)]
mod spatial_edge_tests {
    use super::*;
    use unbound_math::Vec2;

    #[test]
    fn spatial_relation_rejects_nan_and_infinite_rects() {
        let valid = Rect::new(10.0, 10.0, 40.0, 20.0);
        let nan_rect = Rect::from_min_max(Vec2::new(f32::NAN, 0.0), Vec2::new(50.0, 50.0));
        let inf_rect = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(f32::INFINITY, 20.0));

        let relations = [
            SpatialRelation::RightOf,
            SpatialRelation::LeftOf,
            SpatialRelation::Below,
            SpatialRelation::Above,
            SpatialRelation::Near,
            SpatialRelation::Overlapping,
        ];
        for rel in relations {
            assert!(
                !rel.holds(valid, nan_rect),
                "{rel:?} must reject NaN candidate"
            );
            assert!(
                !rel.holds(nan_rect, valid),
                "{rel:?} must reject NaN anchor"
            );
            assert!(
                !rel.holds(valid, inf_rect),
                "{rel:?} must reject Inf candidate"
            );
            assert!(
                !rel.holds(inf_rect, valid),
                "{rel:?} must reject Inf anchor"
            );
        }
    }

    #[test]
    fn spatial_relation_near_respects_exact_radius_boundary() {
        let anchor = Rect::new(0.0, 0.0, 20.0, 20.0);
        let on_boundary = Rect::new(48.0, 0.0, 20.0, 20.0);
        let beyond = Rect::new(48.1, 0.0, 20.0, 20.0);
        assert!(SpatialRelation::Near.holds(anchor, on_boundary));
        assert!(!SpatialRelation::Near.holds(anchor, beyond));
    }
}
