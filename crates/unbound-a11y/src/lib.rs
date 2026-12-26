#![forbid(unsafe_op_in_unsafe_fn)]

use accesskit::{
    Action, Live, Node, NodeId, Role, TextSelection, Toggled, TreeId, TreeInfo, TreeUpdate,
};
pub use accesskit::{
    Live as A11yLive, Role as A11yRole, TextPosition, TextSelection as A11yTextSelection,
    Toggled as A11yToggled,
};
use rustc_hash::{FxHashMap, FxHashSet};
use unbound_math::Rect;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum A11yAction {
    Click,
    Focus,
    Blur,
    SetValue,
    Increment,
    Decrement,
    Expand,
    Collapse,
    ScrollIntoView,
    ShowContextMenu,
    ReplaceSelectedText,
    SetTextSelection,
    ScrollUp,
    ScrollDown,
    ScrollLeft,
    ScrollRight,
    SetScrollOffset,
    SetSequentialFocusNavigationStartingPoint,
}

impl A11yAction {
    #[must_use]
    pub fn to_accesskit(self) -> Action {
        match self {
            Self::Click => Action::Click,
            Self::Focus => Action::Focus,
            Self::Blur => Action::Blur,
            Self::SetValue => Action::SetValue,
            Self::Increment => Action::Increment,
            Self::Decrement => Action::Decrement,
            Self::Expand => Action::Expand,
            Self::Collapse => Action::Collapse,
            Self::ScrollIntoView => Action::ScrollIntoView,
            Self::ShowContextMenu => Action::ShowContextMenu,
            Self::ReplaceSelectedText => Action::ReplaceSelectedText,
            Self::SetTextSelection => Action::SetTextSelection,
            Self::ScrollUp => Action::ScrollUp,
            Self::ScrollDown => Action::ScrollDown,
            Self::ScrollLeft => Action::ScrollLeft,
            Self::ScrollRight => Action::ScrollRight,
            Self::SetScrollOffset => Action::SetScrollOffset,
            Self::SetSequentialFocusNavigationStartingPoint => {
                Action::SetSequentialFocusNavigationStartingPoint
            }
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Click => "click",
            Self::Focus => "focus",
            Self::Blur => "blur",
            Self::SetValue => "set-value",
            Self::Increment => "increment",
            Self::Decrement => "decrement",
            Self::Expand => "expand",
            Self::Collapse => "collapse",
            Self::ScrollIntoView => "scroll-into-view",
            Self::ShowContextMenu => "show-context-menu",
            Self::ReplaceSelectedText => "replace-selected-text",
            Self::SetTextSelection => "set-text-selection",
            Self::ScrollUp => "scroll-up",
            Self::ScrollDown => "scroll-down",
            Self::ScrollLeft => "scroll-left",
            Self::ScrollRight => "scroll-right",
            Self::SetScrollOffset => "set-scroll-offset",
            Self::SetSequentialFocusNavigationStartingPoint => {
                "set-sequential-focus-navigation-starting-point"
            }
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct A11yActions(u32);

impl A11yActions {
    pub const NONE: Self = Self(0);

    #[must_use]
    pub fn single(action: A11yAction) -> Self {
        let mut set = Self::NONE;
        set.insert(action);
        set
    }

    pub fn insert(&mut self, action: A11yAction) {
        self.0 |= 1 << (action as u32);
    }

    pub fn remove(&mut self, action: A11yAction) {
        self.0 &= !(1 << (action as u32));
    }

    #[must_use]
    pub fn contains(self, action: A11yAction) -> bool {
        self.0 & (1 << (action as u32)) != 0
    }

    #[must_use]
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn iter(self) -> impl Iterator<Item = A11yAction> {
        const ALL: [A11yAction; 18] = [
            A11yAction::Click,
            A11yAction::Focus,
            A11yAction::Blur,
            A11yAction::SetValue,
            A11yAction::Increment,
            A11yAction::Decrement,
            A11yAction::Expand,
            A11yAction::Collapse,
            A11yAction::ScrollIntoView,
            A11yAction::ShowContextMenu,
            A11yAction::ReplaceSelectedText,
            A11yAction::SetTextSelection,
            A11yAction::ScrollUp,
            A11yAction::ScrollDown,
            A11yAction::ScrollLeft,
            A11yAction::ScrollRight,
            A11yAction::SetScrollOffset,
            A11yAction::SetSequentialFocusNavigationStartingPoint,
        ];
        let mut bits = self.0 & ((1u32 << ALL.len()) - 1);
        core::iter::from_fn(move || {
            if bits == 0 {
                return None;
            }
            let index = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            ALL.get(index).copied()
        })
    }
}

impl FromIterator<A11yAction> for A11yActions {
    fn from_iter<T: IntoIterator<Item = A11yAction>>(iter: T) -> Self {
        let mut set = Self::NONE;
        for action in iter {
            set.insert(action);
        }
        set
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct A11yNode {
    pub role: Role,
    pub label: String,
    pub description: String,
    pub value: String,
    pub bounds: Rect,
    pub disabled: bool,
    pub read_only: bool,
    pub selected: bool,
    pub toggled: Option<Toggled>,
    pub live: Option<Live>,
    pub expanded: Option<bool>,
    pub focusable: bool,
    pub level: u32,
    pub numeric_value: Option<f64>,
    pub min_numeric_value: Option<f64>,
    pub max_numeric_value: Option<f64>,
    pub numeric_value_step: Option<f64>,
    pub placeholder: String,
    pub text_selection: Option<TextSelection>,
    pub pos_in_set: Option<usize>,
    pub size_of_set: Option<usize>,
    pub active_descendant: Option<u64>,
    pub modal: bool,
    pub labelled_by: Vec<u64>,
    pub described_by: Vec<u64>,
    pub scroll_x: Option<f64>,
    pub scroll_y: Option<f64>,
    pub scroll_x_max: Option<f64>,
    pub scroll_y_max: Option<f64>,
    pub actions: A11yActions,
    pub z_index: i32,
    pub tags: Vec<String>,
}

impl Default for A11yNode {
    fn default() -> Self {
        Self {
            role: Role::Unknown,
            label: String::new(),
            description: String::new(),
            value: String::new(),
            bounds: Rect::ZERO,
            disabled: false,
            read_only: false,
            selected: false,
            toggled: None,
            live: None,
            expanded: None,
            focusable: false,
            level: 0,
            numeric_value: None,
            min_numeric_value: None,
            max_numeric_value: None,
            numeric_value_step: None,
            placeholder: String::new(),
            text_selection: None,
            pos_in_set: None,
            size_of_set: None,
            active_descendant: None,
            modal: false,
            labelled_by: Vec::new(),
            described_by: Vec::new(),
            scroll_x: None,
            scroll_y: None,
            scroll_x_max: None,
            scroll_y_max: None,
            actions: A11yActions::NONE,
            z_index: 0,
            tags: Vec::new(),
        }
    }
}

impl A11yNode {
    #[must_use]
    pub fn new(role: Role, label: impl Into<String>, bounds: Rect) -> Self {
        Self {
            role,
            label: label.into(),
            bounds,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn with_actions(mut self, actions: A11yActions) -> Self {
        self.actions = actions;
        self
    }

    #[must_use]
    pub fn static_text(text: impl Into<String>, bounds: Rect) -> Self {
        Self::new(Role::Label, text, bounds)
    }

    #[must_use]
    pub fn data(label: impl Into<String>, value: impl Into<String>, bounds: Rect) -> Self {
        let mut node = Self::new(Role::Label, label, bounds);
        node.value = value.into();
        node
    }

    #[must_use]
    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.value = value.into();
        self
    }

    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    #[must_use]
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    #[must_use]
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }

    #[must_use]
    pub fn with_level(mut self, level: u32) -> Self {
        self.level = level;
        self
    }

    #[must_use]
    pub fn clickable(mut self) -> Self {
        self.actions.insert(A11yAction::Click);
        self.actions.insert(A11yAction::Focus);
        self.focusable = true;
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    #[must_use]
    pub fn with_live(mut self, live: Live) -> Self {
        self.live = Some(live);
        self
    }

    #[must_use]
    pub const fn with_z_index(mut self, z_index: i32) -> Self {
        self.z_index = z_index;
        self
    }

    #[must_use]
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.push(tag.into());
        self
    }

    #[must_use]
    pub fn with_tags(mut self, tags: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.tags.extend(tags.into_iter().map(Into::into));
        self
    }

    #[must_use]
    pub const fn with_toggled(mut self, toggled: Toggled) -> Self {
        self.toggled = Some(toggled);
        self
    }

    #[must_use]
    pub const fn with_focusable(mut self, focusable: bool) -> Self {
        self.focusable = focusable;
        self
    }

    #[must_use]
    pub const fn with_numeric_value(mut self, value: f64) -> Self {
        self.numeric_value = Some(value);
        self
    }

    #[must_use]
    pub const fn with_numeric_range(mut self, min: f64, max: f64, step: Option<f64>) -> Self {
        self.min_numeric_value = Some(min);
        self.max_numeric_value = Some(max);
        self.numeric_value_step = step;
        self
    }

    #[must_use]
    pub const fn with_min_numeric_value(mut self, min: f64) -> Self {
        self.min_numeric_value = Some(min);
        self
    }

    #[must_use]
    pub const fn with_max_numeric_value(mut self, max: f64) -> Self {
        self.max_numeric_value = Some(max);
        self
    }

    #[must_use]
    pub const fn with_numeric_value_step(mut self, step: f64) -> Self {
        self.numeric_value_step = Some(step);
        self
    }

    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    #[must_use]
    pub const fn with_text_selection(mut self, selection: TextSelection) -> Self {
        self.text_selection = Some(selection);
        self
    }

    #[must_use]
    pub const fn with_position_in_set(mut self, pos: usize, size: usize) -> Self {
        self.pos_in_set = Some(pos);
        self.size_of_set = Some(size);
        self
    }

    #[must_use]
    pub const fn with_pos_in_set(mut self, pos: usize) -> Self {
        self.pos_in_set = Some(pos);
        self
    }

    #[must_use]
    pub const fn with_size_of_set(mut self, size: usize) -> Self {
        self.size_of_set = Some(size);
        self
    }

    #[must_use]
    pub const fn with_active_descendant(mut self, id: u64) -> Self {
        self.active_descendant = Some(id);
        self
    }

    #[must_use]
    pub const fn with_modal(mut self, modal: bool) -> Self {
        self.modal = modal;
        self
    }

    #[must_use]
    pub fn with_labelled_by(mut self, ids: impl IntoIterator<Item = u64>) -> Self {
        self.labelled_by = ids.into_iter().collect();
        self
    }

    #[must_use]
    pub fn with_described_by(mut self, ids: impl IntoIterator<Item = u64>) -> Self {
        self.described_by = ids.into_iter().collect();
        self
    }

    #[must_use]
    pub const fn with_scroll_x(mut self, offset: f64, max: f64) -> Self {
        self.scroll_x = Some(offset);
        self.scroll_x_max = Some(max);
        self
    }

    #[must_use]
    pub const fn with_scroll_y(mut self, offset: f64, max: f64) -> Self {
        self.scroll_y = Some(offset);
        self.scroll_y_max = Some(max);
        self
    }

    #[must_use]
    pub fn to_accesskit(&self, children: &[u64]) -> Node {
        self.to_accesskit_scaled(children, 1.0)
    }

    #[must_use]
    pub fn to_accesskit_scaled(&self, children: &[u64], scale_factor: f32) -> Node {
        self.to_accesskit_scaled_with_refs(
            children,
            scale_factor,
            self.active_descendant,
            &self.labelled_by,
            &self.described_by,
        )
    }

    fn to_accesskit_scaled_with_refs(
        &self,
        children: &[u64],
        scale_factor: f32,
        active_descendant: Option<u64>,
        labelled_by: &[u64],
        described_by: &[u64],
    ) -> Node {
        let scale = normalize_scale_factor(scale_factor);
        let mut node = Node::new(self.role);
        node.set_bounds(accesskit::Rect::from_origin_size(
            accesskit::Point::new(
                sanitize_finite_coord(self.bounds.origin.x) * scale,
                sanitize_finite_coord(self.bounds.origin.y) * scale,
            ),
            accesskit::Size::new(
                sanitize_finite_extent(self.bounds.size.x) * scale,
                sanitize_finite_extent(self.bounds.size.y) * scale,
            ),
        ));
        if !self.label.is_empty() {
            node.set_label(self.label.clone());
        }
        if !self.description.is_empty() {
            node.set_description(self.description.clone());
        }
        if !self.value.is_empty() {
            node.set_value(self.value.clone());
        }
        if !self.placeholder.is_empty() {
            node.set_placeholder(self.placeholder.clone());
        }
        if self.disabled {
            node.set_disabled();
        }
        if self.read_only {
            node.set_read_only();
        }
        if let Some(toggled) = self.toggled {
            node.set_toggled(toggled);
        }
        if let Some(live) = self.live {
            node.set_live(live);
        }
        if self.selected {
            node.set_selected(true);
        }
        if let Some(expanded) = self.expanded {
            node.set_expanded(expanded);
        }
        if self.focusable {
            node.add_action(Action::Focus);
        }
        if self.level > 0 {
            node.set_level(self.level as usize);
        }
        if let Some(numeric_value) = self.numeric_value.filter(|v| v.is_finite()) {
            node.set_numeric_value(numeric_value);
        }
        if let Some(min_numeric_value) = self.min_numeric_value.filter(|v| v.is_finite()) {
            node.set_min_numeric_value(min_numeric_value);
        }
        if let Some(max_numeric_value) = self.max_numeric_value.filter(|v| v.is_finite()) {
            node.set_max_numeric_value(max_numeric_value);
        }
        if let Some(numeric_value_step) = self.numeric_value_step.filter(|v| v.is_finite()) {
            node.set_numeric_value_step(numeric_value_step);
        }
        if let Some(text_selection) = self.text_selection {
            node.set_text_selection(text_selection);
        }
        if let Some(pos_in_set) = self.pos_in_set {
            node.set_position_in_set(pos_in_set);
        }
        if let Some(size_of_set) = self.size_of_set {
            node.set_size_of_set(size_of_set);
        }
        if let Some(active_descendant) = active_descendant {
            node.set_active_descendant(NodeId(active_descendant));
        }
        if self.modal {
            node.set_modal();
        }
        if !labelled_by.is_empty() {
            let ids: Vec<NodeId> = labelled_by.iter().map(|id| NodeId(*id)).collect();
            node.set_labelled_by(ids);
        }
        if !described_by.is_empty() {
            let ids: Vec<NodeId> = described_by.iter().map(|id| NodeId(*id)).collect();
            node.set_described_by(ids);
        }
        if let Some(scroll_x) = self.scroll_x.filter(|v| v.is_finite()) {
            node.set_scroll_x(scroll_x);
        }
        if let Some(scroll_y) = self.scroll_y.filter(|v| v.is_finite()) {
            node.set_scroll_y(scroll_y);
        }
        if let Some(scroll_x_max) = self.scroll_x_max.filter(|v| v.is_finite()) {
            node.set_scroll_x_max(scroll_x_max);
        }
        if let Some(scroll_y_max) = self.scroll_y_max.filter(|v| v.is_finite()) {
            node.set_scroll_y_max(scroll_y_max);
        }
        if !children.is_empty() {
            let ids: Vec<NodeId> = children.iter().map(|id| NodeId(*id)).collect();
            node.set_children(ids);
        }
        for action in self.actions.iter() {
            node.add_action(action.to_accesskit());
        }
        node
    }

    fn eq_bitwise(&self, other: &Self) -> bool {
        fn opt_f64_eq(a: Option<f64>, b: Option<f64>) -> bool {
            match (a, b) {
                (Some(x), Some(y)) => x.to_bits() == y.to_bits(),
                (None, None) => true,
                _ => false,
            }
        }
        fn rect_eq(a: Rect, b: Rect) -> bool {
            a.origin.x.to_bits() == b.origin.x.to_bits()
                && a.origin.y.to_bits() == b.origin.y.to_bits()
                && a.size.x.to_bits() == b.size.x.to_bits()
                && a.size.y.to_bits() == b.size.y.to_bits()
        }

        self.role == other.role
            && self.label == other.label
            && self.description == other.description
            && self.value == other.value
            && rect_eq(self.bounds, other.bounds)
            && self.disabled == other.disabled
            && self.read_only == other.read_only
            && self.selected == other.selected
            && self.toggled == other.toggled
            && self.live == other.live
            && self.expanded == other.expanded
            && self.focusable == other.focusable
            && self.level == other.level
            && opt_f64_eq(self.numeric_value, other.numeric_value)
            && opt_f64_eq(self.min_numeric_value, other.min_numeric_value)
            && opt_f64_eq(self.max_numeric_value, other.max_numeric_value)
            && opt_f64_eq(self.numeric_value_step, other.numeric_value_step)
            && self.placeholder == other.placeholder
            && self.text_selection == other.text_selection
            && self.pos_in_set == other.pos_in_set
            && self.size_of_set == other.size_of_set
            && self.active_descendant == other.active_descendant
            && self.modal == other.modal
            && self.labelled_by == other.labelled_by
            && self.described_by == other.described_by
            && opt_f64_eq(self.scroll_x, other.scroll_x)
            && opt_f64_eq(self.scroll_y, other.scroll_y)
            && opt_f64_eq(self.scroll_x_max, other.scroll_x_max)
            && opt_f64_eq(self.scroll_y_max, other.scroll_y_max)
            && self.actions == other.actions
            && self.z_index == other.z_index
            && self.tags == other.tags
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SemanticIntent {
    pub role: Option<Role>,
    pub label: Option<String>,
    pub description: Option<String>,
    pub value: Option<String>,
    pub selected: Option<bool>,
    pub toggled: Option<Toggled>,
    pub expanded: Option<bool>,
    pub disabled: Option<bool>,
    pub read_only: Option<bool>,
    pub focusable: Option<bool>,
    pub live: Option<Live>,
    pub level: Option<u32>,
    pub numeric_value: Option<f64>,
    pub min_numeric_value: Option<f64>,
    pub max_numeric_value: Option<f64>,
    pub numeric_value_step: Option<f64>,
    pub placeholder: Option<String>,
    pub text_selection: Option<TextSelection>,
    pub pos_in_set: Option<usize>,
    pub size_of_set: Option<usize>,
    pub active_descendant: Option<u64>,
    pub modal: Option<bool>,
    pub labelled_by: Option<Vec<u64>>,
    pub described_by: Option<Vec<u64>>,
    pub scroll_x: Option<f64>,
    pub scroll_y: Option<f64>,
    pub scroll_x_max: Option<f64>,
    pub scroll_y_max: Option<f64>,
    pub actions: Option<A11yActions>,
    pub z_index: Option<i32>,
    pub tags: Option<Vec<String>>,
}

impl SemanticIntent {
    #[must_use]
    pub fn new(role: Role, label: impl Into<String>) -> Self {
        Self {
            role: Some(role),
            label: Some(label.into()),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    #[must_use]
    pub fn with_selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    #[must_use]
    pub fn with_toggled(mut self, toggled: Toggled) -> Self {
        self.toggled = Some(toggled);
        self
    }

    #[must_use]
    pub fn with_expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }

    #[must_use]
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = Some(disabled);
        self
    }

    #[must_use]
    pub fn with_read_only(mut self, read_only: bool) -> Self {
        self.read_only = Some(read_only);
        self
    }

    #[must_use]
    pub fn with_focusable(mut self, focusable: bool) -> Self {
        self.focusable = Some(focusable);
        self
    }

    #[must_use]
    pub fn with_live(mut self, live: Live) -> Self {
        self.live = Some(live);
        self
    }

    #[must_use]
    pub fn with_level(mut self, level: u32) -> Self {
        self.level = Some(level);
        self
    }

    #[must_use]
    pub fn with_numeric_value(mut self, value: f64) -> Self {
        self.numeric_value = Some(value);
        self
    }

    #[must_use]
    pub fn with_numeric_range(mut self, min: f64, max: f64, step: Option<f64>) -> Self {
        self.min_numeric_value = Some(min);
        self.max_numeric_value = Some(max);
        self.numeric_value_step = step;
        self
    }

    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    #[must_use]
    pub fn with_text_selection(mut self, selection: TextSelection) -> Self {
        self.text_selection = Some(selection);
        self
    }

    #[must_use]
    pub fn with_position_in_set(mut self, pos: usize, size: usize) -> Self {
        self.pos_in_set = Some(pos);
        self.size_of_set = Some(size);
        self
    }

    #[must_use]
    pub fn with_pos_in_set(mut self, pos: usize) -> Self {
        self.pos_in_set = Some(pos);
        self
    }

    #[must_use]
    pub fn with_size_of_set(mut self, size: usize) -> Self {
        self.size_of_set = Some(size);
        self
    }

    #[must_use]
    pub fn with_active_descendant(mut self, id: u64) -> Self {
        self.active_descendant = Some(id);
        self
    }

    #[must_use]
    pub fn with_modal(mut self, modal: bool) -> Self {
        self.modal = Some(modal);
        self
    }

    #[must_use]
    pub fn with_labelled_by(mut self, ids: impl IntoIterator<Item = u64>) -> Self {
        self.labelled_by = Some(ids.into_iter().collect());
        self
    }

    #[must_use]
    pub fn with_described_by(mut self, ids: impl IntoIterator<Item = u64>) -> Self {
        self.described_by = Some(ids.into_iter().collect());
        self
    }

    #[must_use]
    pub fn with_scroll_x(mut self, offset: f64, max: f64) -> Self {
        self.scroll_x = Some(offset);
        self.scroll_x_max = Some(max);
        self
    }

    #[must_use]
    pub fn with_scroll_y(mut self, offset: f64, max: f64) -> Self {
        self.scroll_y = Some(offset);
        self.scroll_y_max = Some(max);
        self
    }

    #[must_use]
    pub fn with_actions(mut self, actions: A11yActions) -> Self {
        self.actions = Some(actions);
        self
    }

    #[must_use]
    pub fn with_z_index(mut self, z_index: i32) -> Self {
        self.z_index = Some(z_index);
        self
    }

    #[must_use]
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.get_or_insert_with(Vec::new).push(tag.into());
        self
    }

    #[must_use]
    pub fn with_tags(mut self, tags: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.tags
            .get_or_insert_with(Vec::new)
            .extend(tags.into_iter().map(Into::into));
        self
    }

    pub fn apply(&self, node: &mut A11yNode) {
        if let Some(role) = self.role {
            node.role = role;
        }
        if let Some(label) = &self.label {
            node.label.clone_from(label);
        }
        if let Some(description) = &self.description {
            node.description.clone_from(description);
        }
        if let Some(value) = &self.value {
            node.value.clone_from(value);
        }
        if let Some(selected) = self.selected {
            node.selected = selected;
        }
        if let Some(toggled) = self.toggled {
            node.toggled = Some(toggled);
        }
        if let Some(expanded) = self.expanded {
            node.expanded = Some(expanded);
        }
        if let Some(disabled) = self.disabled {
            node.disabled = disabled;
        }
        if let Some(read_only) = self.read_only {
            node.read_only = read_only;
        }
        if let Some(focusable) = self.focusable {
            node.focusable = focusable;
        }
        if let Some(live) = self.live {
            node.live = Some(live);
        }
        if let Some(level) = self.level {
            node.level = level;
        }
        if let Some(numeric_value) = self.numeric_value {
            node.numeric_value = Some(numeric_value);
        }
        if let Some(min_numeric_value) = self.min_numeric_value {
            node.min_numeric_value = Some(min_numeric_value);
        }
        if let Some(max_numeric_value) = self.max_numeric_value {
            node.max_numeric_value = Some(max_numeric_value);
        }
        if let Some(numeric_value_step) = self.numeric_value_step {
            node.numeric_value_step = Some(numeric_value_step);
        }
        if let Some(placeholder) = &self.placeholder {
            node.placeholder.clone_from(placeholder);
        }
        if let Some(text_selection) = self.text_selection {
            node.text_selection = Some(text_selection);
        }
        if let Some(pos_in_set) = self.pos_in_set {
            node.pos_in_set = Some(pos_in_set);
        }
        if let Some(size_of_set) = self.size_of_set {
            node.size_of_set = Some(size_of_set);
        }
        if let Some(active_descendant) = self.active_descendant {
            node.active_descendant = Some(active_descendant);
        }
        if let Some(modal) = self.modal {
            node.modal = modal;
        }
        if let Some(labelled_by) = &self.labelled_by {
            node.labelled_by.clone_from(labelled_by);
        }
        if let Some(described_by) = &self.described_by {
            node.described_by.clone_from(described_by);
        }
        if let Some(scroll_x) = self.scroll_x {
            node.scroll_x = Some(scroll_x);
        }
        if let Some(scroll_y) = self.scroll_y {
            node.scroll_y = Some(scroll_y);
        }
        if let Some(scroll_x_max) = self.scroll_x_max {
            node.scroll_x_max = Some(scroll_x_max);
        }
        if let Some(scroll_y_max) = self.scroll_y_max {
            node.scroll_y_max = Some(scroll_y_max);
        }
        if let Some(actions) = self.actions {
            node.actions = actions;
        }
        if let Some(z_index) = self.z_index {
            node.z_index = z_index;
        }
        if let Some(tags) = &self.tags {
            node.tags.clone_from(tags);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SemanticRegionSpace {
    #[default]
    ParentLocal,
    Viewport,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SemanticRegion {
    pub key: u64,
    pub parent_key: Option<u64>,
    pub role: Role,
    pub label: String,
    pub value: String,
    pub description: String,
    pub bounds: Rect,
    pub space: SemanticRegionSpace,
    pub z_index: i32,
    pub tags: Vec<String>,
    pub actions: A11yActions,
    pub selected: bool,
    pub disabled: bool,
}

impl SemanticRegion {
    #[must_use]
    pub fn new(key: u64, role: Role, label: impl Into<String>, bounds: Rect) -> Self {
        Self {
            key,
            parent_key: None,
            role,
            label: label.into(),
            value: String::new(),
            description: String::new(),
            bounds,
            space: SemanticRegionSpace::ParentLocal,
            z_index: 0,
            tags: Vec::new(),
            actions: A11yActions::NONE,
            selected: false,
            disabled: false,
        }
    }

    #[must_use]
    pub const fn with_parent(mut self, parent_key: u64) -> Self {
        self.parent_key = Some(parent_key);
        self
    }

    #[must_use]
    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.value = value.into();
        self
    }

    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    #[must_use]
    pub const fn with_space(mut self, space: SemanticRegionSpace) -> Self {
        self.space = space;
        self
    }

    #[must_use]
    pub const fn with_z_index(mut self, z_index: i32) -> Self {
        self.z_index = z_index;
        self
    }

    #[must_use]
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.push(tag.into());
        self
    }

    #[must_use]
    pub fn with_tags(mut self, tags: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.tags.extend(tags.into_iter().map(Into::into));
        self
    }

    #[must_use]
    pub const fn with_actions(mut self, actions: A11yActions) -> Self {
        self.actions = actions;
        self
    }

    #[must_use]
    pub const fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub fn to_a11y_node(&self, resolved_bounds: Rect) -> A11yNode {
        let role = if self.role == Role::Unknown {
            Role::GenericContainer
        } else {
            self.role
        };
        let mut node = A11yNode::new(role, self.label.clone(), resolved_bounds);
        node.value.clone_from(&self.value);
        node.description.clone_from(&self.description);
        node.actions = self.actions;
        node.selected = self.selected;
        node.disabled = self.disabled;
        node.z_index = self.z_index;
        node.tags.clone_from(&self.tags);
        node
    }
}

pub const MAX_TREE_DEPTH: usize = 256;

#[inline]
fn normalize_scale_factor(scale_factor: f32) -> f64 {
    if scale_factor.is_finite() && scale_factor > 0.0 {
        f64::from(scale_factor)
    } else {
        1.0
    }
}

#[inline]
fn sanitize_finite_coord(value: f32) -> f64 {
    if value.is_finite() {
        f64::from(value)
    } else {
        0.0
    }
}

#[inline]
fn sanitize_finite_extent(value: f32) -> f64 {
    if value.is_finite() && value > 0.0 {
        f64::from(value)
    } else {
        0.0
    }
}

fn encode_sanitized_node(
    id: u64,
    node: &A11yNode,
    children: &[u64],
    scale: f32,
    reachable: &FxHashSet<u64>,
) -> Node {
    let active_descendant = node.active_descendant.filter(|&target| target != id);
    if node.labelled_by.is_empty() && node.described_by.is_empty() {
        return node.to_accesskit_scaled_with_refs(children, scale, active_descendant, &[], &[]);
    }
    let filter_refs = |refs: &[u64]| -> Vec<u64> {
        let mut out = Vec::with_capacity(refs.len());
        for &target in refs {
            if target != id && reachable.contains(&target) && !out.contains(&target) {
                out.push(target);
            }
        }
        out
    };
    let labelled_by = if node.labelled_by.is_empty() {
        Vec::new()
    } else {
        filter_refs(&node.labelled_by)
    };
    let described_by = if node.described_by.is_empty() {
        Vec::new()
    } else {
        filter_refs(&node.described_by)
    };
    node.to_accesskit_scaled_with_refs(
        children,
        scale,
        active_descendant,
        &labelled_by,
        &described_by,
    )
}

#[derive(Clone, Debug)]
pub struct Semantics {
    nodes: FxHashMap<u64, A11yNode>,
    children: FxHashMap<u64, Vec<u64>>,
    parents: FxHashMap<u64, u64>,
    root: u64,
    focus: u64,
    active_modal_root: Option<u64>,
    published_modal_root: Option<u64>,
    dirty: FxHashSet<u64>,
    removed: FxHashSet<u64>,
    structural: FxHashSet<u64>,
    published: FxHashSet<u64>,
    frame_seen: FxHashSet<u64>,
    frame_tracking: bool,
    sweep_scratch: Vec<u64>,
    last_scale_factor: Option<f32>,
    initialized: bool,
    updates: u64,
}

impl Default for Semantics {
    fn default() -> Self {
        Self::new(1)
    }
}

struct ReachableSnapshot {
    order: Vec<u64>,
    reachable: FxHashSet<u64>,
    clean_children: FxHashMap<u64, Vec<u64>>,
    parent_in_tree: FxHashMap<u64, u64>,
    effective_modal_root: Option<u64>,
}

impl Semantics {
    #[must_use]
    pub fn new(root: u64) -> Self {
        Self {
            nodes: FxHashMap::default(),
            children: FxHashMap::default(),
            parents: FxHashMap::default(),
            root,
            focus: root,
            active_modal_root: None,
            published_modal_root: None,
            dirty: FxHashSet::default(),
            removed: FxHashSet::default(),
            structural: FxHashSet::default(),
            published: FxHashSet::default(),
            frame_seen: FxHashSet::default(),
            frame_tracking: false,
            sweep_scratch: Vec::new(),
            last_scale_factor: None,
            initialized: false,
            updates: 0,
        }
    }

    #[must_use]
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    #[must_use]
    pub fn root(&self) -> u64 {
        self.root
    }

    #[must_use]
    pub fn focus(&self) -> u64 {
        self.focus
    }

    #[must_use]
    pub const fn active_modal_root(&self) -> Option<u64> {
        self.active_modal_root
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    #[must_use]
    pub fn get(&self, id: u64) -> Option<&A11yNode> {
        self.nodes.get(&id)
    }

    #[must_use]
    pub fn children_of(&self, id: u64) -> &[u64] {
        self.children.get(&id).map_or(&[], Vec::as_slice)
    }

    pub fn mark_frame_alive(&mut self, id: u64) {
        if self.frame_tracking && self.nodes.contains_key(&id) {
            self.frame_seen.insert(id);
        }
    }

    #[must_use]
    pub const fn is_in_frame(&self) -> bool {
        self.frame_tracking
    }

    #[must_use]
    pub fn is_frame_alive(&self, id: u64) -> bool {
        !self.frame_tracking || id == self.root || self.frame_seen.contains(&id)
    }

    pub fn set_root_window_metadata(&mut self, title: impl Into<String>, logical_size: (f32, f32)) {
        let title = title.into();
        self.set_root_window_metadata_str(&title, logical_size);
    }

    fn set_root_window_metadata_str(&mut self, title: &str, logical_size: (f32, f32)) {
        let width = if logical_size.0.is_finite() && logical_size.0 > 0.0 {
            logical_size.0
        } else {
            0.0
        };
        let height = if logical_size.1.is_finite() && logical_size.1 > 0.0 {
            logical_size.1
        } else {
            0.0
        };
        let bounds = Rect::new(0.0, 0.0, width, height);
        if self.frame_tracking {
            self.frame_seen.insert(self.root);
        }
        if let Some(existing) = self.nodes.get_mut(&self.root) {
            let changed = existing.role != Role::Window
                || existing.label != title
                || existing.bounds != bounds;
            if changed {
                existing.role = Role::Window;
                existing.label.clear();
                existing.label.push_str(title);
                existing.bounds = bounds;
                self.dirty.insert(self.root);
            }
        } else {
            self.nodes
                .insert(self.root, A11yNode::new(Role::Window, title, bounds));
            self.dirty.insert(self.root);
        }
    }

    pub fn upsert(&mut self, id: u64, node: A11yNode) -> bool {
        if self.frame_tracking {
            self.frame_seen.insert(id);
        }
        if let Some(existing) = self.nodes.get_mut(&id) {
            if !existing.eq_bitwise(&node) {
                *existing = node;
                self.dirty.insert(id);
            }
            return false;
        }
        self.nodes.insert(id, node);
        self.dirty.insert(id);
        if id != self.root && !self.parents.contains_key(&id) {
            self.children.entry(self.root).or_default().push(id);
            self.parents.insert(id, self.root);
            self.structural.insert(self.root);
        }
        true
    }

    pub fn reset(&mut self, root: u64) {
        self.nodes.clear();
        self.children.clear();
        self.parents.clear();
        self.dirty.clear();
        self.removed.clear();
        self.structural.clear();
        self.published.clear();
        self.frame_seen.clear();
        self.frame_tracking = false;
        self.sweep_scratch.clear();
        self.last_scale_factor = None;
        self.root = root;
        self.focus = root;
        self.active_modal_root = None;
        self.published_modal_root = None;
        self.initialized = false;
    }

    pub fn begin_frame(&mut self, root: u64) {
        if self.root != root {
            self.reset(root);
        }
        if let std::collections::hash_map::Entry::Vacant(e) = self.nodes.entry(root) {
            e.insert(A11yNode::new(Role::Window, String::new(), Rect::ZERO));
            self.dirty.insert(root);
        }
        self.frame_seen.clear();
        self.frame_seen.insert(root);
        self.frame_tracking = true;
    }

    pub fn retain_frame_key(&mut self, id: u64) {
        if self.frame_tracking && self.nodes.contains_key(&id) {
            self.frame_seen.insert(id);
        }
    }

    pub fn end_frame(&mut self) -> bool {
        if !self.frame_tracking {
            return false;
        }
        self.frame_tracking = false;
        if self.frame_seen.len() == self.nodes.len() {
            return false;
        }
        let mut to_remove = std::mem::take(&mut self.sweep_scratch);
        to_remove.clear();
        for &id in self.nodes.keys() {
            if id != self.root && !self.frame_seen.contains(&id) {
                to_remove.push(id);
            }
        }
        let mut removed_any = false;
        for id in to_remove.drain(..) {
            if self.nodes.contains_key(&id) {
                self.remove(id);
                removed_any = true;
            }
        }
        self.sweep_scratch = to_remove;
        removed_any
    }

    pub fn set_children(&mut self, parent: u64, children: &[u64]) {
        if parent != self.root && !self.nodes.contains_key(&parent) {
            return;
        }
        if self.children_of(parent) == children
            && children
                .iter()
                .all(|child| self.parents.get(child) == Some(&parent))
        {
            return;
        }

        let mut inline_ancestors = [0u64; 32];
        let mut inline_len = 1usize;
        inline_ancestors[0] = parent;
        let mut overflow_ancestors: Vec<u64> = Vec::new();
        let mut chain_corrupted = false;
        {
            let mut current = self.parents.get(&parent).copied();
            let mut guard = 0usize;
            while let Some(node_id) = current {
                guard += 1;
                if guard > MAX_TREE_DEPTH
                    || inline_ancestors[..inline_len].contains(&node_id)
                    || overflow_ancestors.contains(&node_id)
                {
                    chain_corrupted = true;
                    break;
                }
                if inline_len < inline_ancestors.len() {
                    inline_ancestors[inline_len] = node_id;
                    inline_len += 1;
                } else {
                    overflow_ancestors.push(node_id);
                }
                current = self.parents.get(&node_id).copied();
            }
        }
        let is_ancestor = |candidate: u64| -> bool {
            candidate == self.root
                || inline_ancestors[..inline_len].contains(&candidate)
                || overflow_ancestors.contains(&candidate)
        };

        if chain_corrupted {
            return;
        }
        let mut accepted: Vec<u64> = Vec::with_capacity(children.len());
        let mut accepted_set: Option<FxHashSet<u64>> = None;
        if children.len() > 16 {
            let mut set = FxHashSet::with_capacity_and_hasher(children.len(), Default::default());
            for &child in children {
                if is_ancestor(child) || !set.insert(child) {
                    continue;
                }
                accepted.push(child);
            }
            accepted_set = Some(set);
        } else {
            for &child in children {
                if is_ancestor(child) || accepted.contains(&child) {
                    continue;
                }
                accepted.push(child);
            }
        }

        if self.children_of(parent) == accepted.as_slice()
            && accepted
                .iter()
                .all(|child| self.parents.get(child) == Some(&parent))
        {
            return;
        }

        if let Some(previous) = self.children.remove(&parent) {
            for old in &previous {
                let kept = match &accepted_set {
                    Some(set) => set.contains(old),
                    None => accepted.contains(old),
                };
                if !kept && self.parents.get(old) == Some(&parent) {
                    self.parents.remove(old);
                }
            }
        }

        for &child in &accepted {
            if let Some(old) = self.parents.get(&child).copied() {
                if old != parent {
                    let remove_empty = if let Some(list) = self.children.get_mut(&old) {
                        list.retain(|c| *c != child);
                        list.is_empty()
                    } else {
                        false
                    };
                    if remove_empty {
                        self.children.remove(&old);
                    }
                    self.dirty.insert(old);
                    self.structural.insert(old);
                }
            }
            self.parents.insert(child, parent);
        }
        if !accepted.is_empty() {
            self.children.insert(parent, accepted);
        }
        self.dirty.insert(parent);
        self.structural.insert(parent);
    }

    pub fn reparent(&mut self, child: u64, parent: u64) {
        if self.parents.get(&child) == Some(&parent)
            && self
                .children
                .get(&parent)
                .is_some_and(|list| list.contains(&child))
        {
            return;
        }
        if self.would_create_cycle(child, parent) {
            return;
        }
        if parent != self.root && !self.nodes.contains_key(&parent) {
            return;
        }
        if let Some(old) = self.parents.get(&child).copied() {
            if old != parent {
                if let Some(list) = self.children.get_mut(&old) {
                    list.retain(|c| *c != child);
                }
                self.dirty.insert(old);
                self.structural.insert(old);
            }
        }
        self.parents.insert(child, parent);
        let list = self.children.entry(parent).or_default();
        if !list.contains(&child) {
            list.push(child);
        }
        self.dirty.insert(parent);
        self.structural.insert(parent);
    }

    fn would_create_cycle(&self, child: u64, parent: u64) -> bool {
        if child == parent || child == self.root {
            return true;
        }
        let mut current = self.parents.get(&parent).copied();
        let mut guard = 0usize;
        while let Some(node_id) = current {
            guard += 1;
            if guard > MAX_TREE_DEPTH || node_id == parent {
                return true;
            }
            if node_id == child {
                return true;
            }
            current = self.parents.get(&node_id).copied();
        }
        false
    }

    pub fn set_focus(&mut self, id: u64) {
        if self.focus == id {
            return;
        }
        let previous = self.focus;
        self.focus = id;
        self.dirty.insert(previous);
        self.dirty.insert(id);
    }

    pub fn sync_focus(&mut self, focused: Option<u64>, window_active: bool) {
        let target = if window_active {
            focused.unwrap_or(self.root)
        } else {
            self.root
        };
        self.set_focus(target);
    }

    pub fn set_active_descendant(&mut self, host: u64, active_descendant: Option<u64>) {
        let Some(node) = self.nodes.get_mut(&host) else {
            return;
        };
        if node.active_descendant == active_descendant {
            return;
        }
        node.active_descendant = active_descendant;
        self.dirty.insert(host);
    }

    pub fn set_active_modal_root(&mut self, modal_root: Option<u64>) {
        if self.active_modal_root == modal_root {
            return;
        }
        let previous = self.active_modal_root;
        self.active_modal_root = modal_root;
        if let Some(prev) = previous {
            self.dirty.insert(prev);
            self.mark_ancestors_structural(prev);
        }
        if let Some(next) = modal_root {
            self.dirty.insert(next);
            self.mark_ancestors_structural(next);
        }
        self.structural.insert(self.root);
    }

    fn mark_ancestors_structural(&mut self, id: u64) {
        let mut current = self.parents.get(&id).copied();
        let mut guard = 0usize;
        while let Some(ancestor) = current {
            guard += 1;
            if guard > MAX_TREE_DEPTH || ancestor == id {
                break;
            }
            self.structural.insert(ancestor);
            if ancestor == self.root {
                break;
            }
            current = self.parents.get(&ancestor).copied();
        }
    }

    fn resolve_modal_ancestor_path(&self, modal_root: u64) -> Option<FxHashMap<u64, u64>> {
        if modal_root == self.root || !self.nodes.contains_key(&modal_root) {
            return None;
        }
        let mut required_child: FxHashMap<u64, u64> = FxHashMap::default();
        let mut current = modal_root;
        let mut guard = 0usize;
        while current != self.root {
            guard += 1;
            if guard > MAX_TREE_DEPTH {
                return None;
            }
            let parent = self.parents.get(&current).copied()?;
            if parent != self.root && !self.nodes.contains_key(&parent) {
                return None;
            }
            if !self.children_of(parent).contains(&current) {
                return None;
            }
            if required_child.insert(parent, current).is_some() {
                return None;
            }
            current = parent;
        }
        Some(required_child)
    }

    pub fn remove(&mut self, id: u64) {
        let parent = self.parent_of(id);
        let first_children = self.children.remove(&id);
        let removed_node = self.nodes.remove(&id).is_some();
        let removed_parent = self.parents.remove(&id).is_some();
        if !removed_node && !removed_parent && first_children.is_none() && parent.is_none() {
            return;
        }
        self.frame_seen.remove(&id);
        self.dirty.remove(&id);
        self.structural.remove(&id);
        self.removed.insert(id);

        if let Some(mut stack) = first_children.filter(|children| !children.is_empty()) {
            let mut seen = FxHashSet::with_capacity_and_hasher(stack.len() + 1, Default::default());
            seen.insert(id);
            while let Some(current) = stack.pop() {
                if !seen.insert(current) {
                    continue;
                }
                if let Some(children) = self.children.remove(&current) {
                    stack.extend(children);
                }
                self.nodes.remove(&current);
                self.frame_seen.remove(&current);
                self.dirty.remove(&current);
                self.structural.remove(&current);
                self.removed.insert(current);
                self.parents.remove(&current);
            }
        }
        if let Some(parent) = parent {
            let remove_empty = if let Some(children) = self.children.get_mut(&parent) {
                children.retain(|child| *child != id);
                children.is_empty()
            } else {
                false
            };
            if remove_empty {
                self.children.remove(&parent);
            }
            self.structural.insert(parent);
        }
    }

    #[must_use]
    pub fn parent_of(&self, id: u64) -> Option<u64> {
        self.parents.get(&id).copied()
    }

    pub fn iter(&self) -> impl Iterator<Item = (u64, &A11yNode)> {
        self.nodes.iter().map(|(id, node)| (*id, node))
    }

    #[must_use]
    pub fn descendants(&self, id: u64) -> Vec<u64> {
        if !self.nodes.contains_key(&id) {
            return Vec::new();
        }
        let direct_children = self.children_of(id);
        if direct_children.is_empty() {
            return vec![id];
        }
        let mut out = Vec::with_capacity(direct_children.len() + 1);
        let mut seen =
            FxHashSet::with_capacity_and_hasher(direct_children.len() + 1, Default::default());
        let mut stack = Vec::with_capacity(direct_children.len() + 1);
        stack.push((id, 0usize));
        while let Some((current, depth)) = stack.pop() {
            if !self.nodes.contains_key(&current) {
                continue;
            }
            if !seen.insert(current) {
                continue;
            }
            out.push(current);
            if depth >= MAX_TREE_DEPTH {
                continue;
            }
            for child in self.children_of(current).iter().rev() {
                stack.push((*child, depth + 1));
            }
        }
        out
    }

    #[must_use]
    pub fn contains_text(&self, needle: &str) -> bool {
        if needle.is_empty() {
            return false;
        }
        self.nodes
            .values()
            .any(|node| node.label.contains(needle) || node.value.contains(needle))
    }

    #[must_use]
    pub fn pending(&self) -> usize {
        if !self.initialized {
            return self.nodes.len();
        }
        let mut count = 0usize;
        for id in &self.dirty {
            if self.nodes.contains_key(id) {
                count += 1;
            }
        }
        for id in &self.structural {
            if self.nodes.contains_key(id) && !self.dirty.contains(id) {
                count += 1;
            }
        }
        count
    }

    fn collect_reachable_snapshot(&self) -> ReachableSnapshot {
        if self.nodes.is_empty() {
            return ReachableSnapshot {
                order: Vec::new(),
                reachable: FxHashSet::default(),
                clean_children: FxHashMap::default(),
                parent_in_tree: FxHashMap::default(),
                effective_modal_root: None,
            };
        }

        let cap = self.nodes.len().saturating_add(1);
        let mut order = Vec::with_capacity(cap);
        let mut reachable = FxHashSet::with_capacity_and_hasher(cap, Default::default());
        let mut clean_children: FxHashMap<u64, Vec<u64>> =
            FxHashMap::with_capacity_and_hasher(self.children.len(), Default::default());
        let mut parent_in_tree: FxHashMap<u64, u64> =
            FxHashMap::with_capacity_and_hasher(cap, Default::default());

        let modal_path = self
            .active_modal_root
            .and_then(|modal_root| self.resolve_modal_ancestor_path(modal_root));
        let effective_modal_root = modal_path.as_ref().and(self.active_modal_root);

        let mut queue = std::collections::VecDeque::with_capacity(cap.min(256));
        reachable.insert(self.root);
        queue.push_back((self.root, 0usize));

        while let Some((id, depth)) = queue.pop_front() {
            order.push(id);
            if depth >= MAX_TREE_DEPTH {
                continue;
            }
            let raw_children = self.children_of(id);
            if raw_children.is_empty() {
                continue;
            }
            let required_child = modal_path.as_ref().and_then(|path| path.get(&id).copied());
            let mut valid = Vec::with_capacity(if required_child.is_some() {
                1
            } else {
                raw_children.len()
            });
            for &child in raw_children {
                if required_child.is_some_and(|required| required != child) {
                    continue;
                }
                if !self.nodes.contains_key(&child) {
                    continue;
                }
                if !reachable.insert(child) {
                    continue;
                }
                valid.push(child);
                parent_in_tree.insert(child, id);
                queue.push_back((child, depth + 1));
            }
            if !valid.is_empty() {
                clean_children.insert(id, valid);
            }
        }

        ReachableSnapshot {
            order,
            reachable,
            clean_children,
            parent_in_tree,
            effective_modal_root,
        }
    }

    pub fn take_update(&mut self) -> Option<TreeUpdate> {
        self.take_update_scaled(1.0)
    }

    pub fn take_accessibility_update(
        &mut self,
        scale_factor: f32,
        window_title: &str,
        logical_size: (f32, f32),
    ) -> Option<TreeUpdate> {
        self.set_root_window_metadata_str(window_title, logical_size);
        self.take_update_scaled(scale_factor)
    }

    pub fn take_update_scaled(&mut self, scale_factor: f32) -> Option<TreeUpdate> {
        if self.frame_tracking {
            let _ = self.end_frame();
        }
        let scale = normalize_scale_factor(scale_factor) as f32;
        let scale_changed = self.initialized
            && self
                .last_scale_factor
                .is_some_and(|prev| (prev - scale).abs() > 1e-4);

        if self.initialized && !scale_changed && self.dirty.is_empty() && self.structural.is_empty()
        {
            self.removed.clear();
            return None;
        }
        if self.nodes.is_empty() {
            self.dirty.clear();
            self.structural.clear();
            self.removed.clear();
            return None;
        }

        if self.initialized
            && !scale_changed
            && self.structural.is_empty()
            && self.removed.is_empty()
        {
            if !self.published.contains(&self.focus) {
                self.focus = self.root;
            }
            let mut fallback_root: Option<A11yNode> = None;
            let mut nodes = Vec::with_capacity(self.dirty.len());
            let mut valid_children: Vec<u64> = Vec::new();
            for id in self.dirty.drain() {
                if !self.published.contains(&id) {
                    continue;
                }
                let node = if let Some(node) = self.nodes.get(&id) {
                    node
                } else if id == self.root {
                    fallback_root.get_or_insert_with(|| {
                        A11yNode::new(Role::Window, String::new(), Rect::ZERO)
                    })
                } else {
                    continue;
                };
                let raw_children = self.children.get(&id).map_or(&[][..], Vec::as_slice);
                let all_valid = raw_children.iter().all(|c| {
                    *c != id
                        && *c != self.root
                        && self.published.contains(c)
                        && self.parents.get(c) == Some(&id)
                });
                let children_slice = if all_valid {
                    raw_children
                } else {
                    valid_children.clear();
                    valid_children.extend(raw_children.iter().copied().filter(|c| {
                        *c != id
                            && *c != self.root
                            && self.published.contains(c)
                            && self.parents.get(c) == Some(&id)
                    }));
                    valid_children.as_slice()
                };
                let mut ak_node =
                    encode_sanitized_node(id, node, children_slice, scale, &self.published);
                if self.published_modal_root == Some(id) {
                    ak_node.set_modal();
                }
                nodes.push((NodeId(id), ak_node));
            }
            if nodes.is_empty() {
                return None;
            }
            self.updates += 1;
            return Some(TreeUpdate {
                nodes,
                tree: None,
                tree_id: TreeId::ROOT,
                focus: NodeId(self.focus),
            });
        }

        let ReachableSnapshot {
            order: reachable_order,
            reachable: reachable_set,
            clean_children,
            parent_in_tree,
            effective_modal_root,
        } = self.collect_reachable_snapshot();

        if !reachable_set.contains(&self.focus) {
            self.focus = self.root;
        }

        let first = !self.initialized;
        let ids: Vec<u64> = if first || scale_changed {
            reachable_order
        } else {
            let mut emit_set: FxHashSet<u64> = FxHashSet::with_capacity_and_hasher(
                self.dirty.len().saturating_add(self.structural.len()),
                Default::default(),
            );
            for &id in &self.dirty {
                if reachable_set.contains(&id) {
                    emit_set.insert(id);
                }
            }
            for &id in &self.structural {
                if reachable_set.contains(&id) {
                    emit_set.insert(id);
                }
            }
            if effective_modal_root != self.published_modal_root {
                if let Some(old_modal) = self
                    .published_modal_root
                    .filter(|id| reachable_set.contains(id))
                {
                    emit_set.insert(old_modal);
                }
                if let Some(new_modal) = effective_modal_root {
                    emit_set.insert(new_modal);
                    let mut current = parent_in_tree.get(&new_modal).copied();
                    let mut guard = 0usize;
                    while let Some(ancestor) = current {
                        guard += 1;
                        if guard > MAX_TREE_DEPTH {
                            break;
                        }
                        emit_set.insert(ancestor);
                        current = parent_in_tree.get(&ancestor).copied();
                    }
                }
            }
            for &id in &reachable_order {
                if !self.published.contains(&id) {
                    emit_set.insert(id);
                    if let Some(&parent) = parent_in_tree.get(&id) {
                        emit_set.insert(parent);
                    }
                }
            }
            reachable_order
                .into_iter()
                .filter(|id| emit_set.contains(id))
                .collect()
        };

        self.dirty.clear();
        self.structural.clear();
        self.removed.clear();

        if !first && ids.is_empty() {
            self.published = reachable_set;
            self.last_scale_factor = Some(scale);
            self.published_modal_root = effective_modal_root;
            return None;
        }

        self.updates += 1;
        self.initialized = true;
        self.published = reachable_set;
        self.last_scale_factor = Some(scale);
        self.published_modal_root = effective_modal_root;

        let mut fallback_root: Option<A11yNode> = None;
        let mut nodes = Vec::with_capacity(ids.len());
        for id in ids {
            let node = if let Some(node) = self.nodes.get(&id) {
                node
            } else if id == self.root {
                fallback_root
                    .get_or_insert_with(|| A11yNode::new(Role::Window, String::new(), Rect::ZERO))
            } else {
                continue;
            };
            let children = clean_children.get(&id).map_or(&[][..], Vec::as_slice);
            let mut accesskit_node =
                encode_sanitized_node(id, node, children, scale, &self.published);
            if effective_modal_root == Some(id) {
                accesskit_node.set_modal();
            }
            nodes.push((NodeId(id), accesskit_node));
        }

        let tree = if first {
            let mut tree = TreeInfo::new(NodeId(self.root));
            tree.toolkit_name = Some("Unbound UI".to_owned());
            tree.toolkit_version = Some(env!("CARGO_PKG_VERSION").to_owned());
            Some(tree)
        } else {
            None
        };

        Some(TreeUpdate {
            nodes,
            tree,
            tree_id: TreeId::ROOT,
            focus: NodeId(self.focus),
        })
    }

    #[must_use]
    pub fn path(&self, id: u64) -> String {
        use core::fmt::Write as _;

        const MAX_PATH_SEGMENTS: usize = 64;
        let mut chain = [0u64; MAX_PATH_SEGMENTS];
        let mut len = 0usize;
        let mut truncated = false;
        let mut current = Some(id);
        while let Some(node_id) = current {
            if len == MAX_PATH_SEGMENTS {
                truncated = true;
                break;
            }
            chain[len] = node_id;
            len += 1;
            current = self.parent_of(node_id);
        }

        let mut out = String::with_capacity(len * 24 + usize::from(truncated) * 4);
        if truncated {
            out.push_str("...");
        }
        for &node_id in chain[..len].iter().rev() {
            if !out.is_empty() {
                out.push('/');
            }
            match self.nodes.get(&node_id) {
                Some(node) => {
                    let _ = write!(out, "{:?}", node.role);
                    if !node.label.is_empty() {
                        out.push_str(" \"");
                        out.push_str(&node.label);
                        out.push('"');
                    }
                }
                None => {
                    let _ = write!(out, "#{node_id}");
                }
            }
        }
        out
    }

    #[must_use]
    pub fn updates(&self) -> u64 {
        self.updates
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, w, h)
    }

    #[test]
    fn a_cyclic_tree_still_yields_a_bounded_subtree() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Save", rect(10.0, 10.0, 80.0, 30.0)),
        );
        s.upsert(
            3,
            A11yNode::new(Role::Button, "Cancel", rect(10.0, 40.0, 80.0, 30.0)),
        );
        s.parents.insert(2, 3);
        s.parents.insert(3, 2);
        s.children.insert(2, vec![3]);
        s.children.insert(3, vec![2]);

        let subtree = s.descendants(1);
        assert!(
            subtree.len() <= 3,
            "a cyclic tree must not yield an unbounded subtree, got {}",
            subtree.len()
        );
    }

    #[test]
    fn cyclic_reparenting_is_refused() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Save", rect(10.0, 10.0, 80.0, 30.0)),
        );
        s.set_children(1, &[1]);
        assert!(!s.children_of(1).contains(&1), "self parenting is refused");

        s.set_children(1, &[2]);
        s.set_children(2, &[1]);
        assert!(
            !s.children_of(2).contains(&1),
            "reparenting an ancestor under a descendant is refused"
        );
    }

    fn tree() -> Semantics {
        let mut s = Semantics::new(1);
        s.upsert(
            1,
            A11yNode::new(Role::Window, "Demo", rect(0.0, 0.0, 800.0, 600.0)),
        );
        s
    }

    #[test]
    fn the_first_update_is_a_full_snapshot() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Save", rect(10.0, 10.0, 80.0, 30.0)).clickable(),
        );
        s.set_children(1, &[2]);
        let update = s.take_update().unwrap();
        assert_eq!(update.nodes.len(), 2);
        assert!(
            update.tree.is_some(),
            "the first update must carry the tree"
        );
        assert_eq!(update.focus, NodeId(1));
        let button = update.nodes.iter().find(|(id, _)| id.0 == 2).unwrap();
        assert_eq!(button.1.role(), Role::Button);
        assert!(button.1.supports_action(Action::Click));
    }

    #[test]
    fn a_second_update_only_carries_the_delta() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Save", rect(0.0, 0.0, 10.0, 10.0)),
        );
        s.set_children(1, &[2]);
        s.take_update();

        s.upsert(
            3,
            A11yNode::new(Role::Button, "Cancel", rect(20.0, 0.0, 10.0, 10.0)),
        );
        s.set_children(1, &[2, 3]);
        let update = s.take_update().unwrap();
        let mut ids: Vec<u64> = update.nodes.iter().map(|(id, _)| id.0).collect();
        ids.sort_unstable();
        assert_eq!(ids, vec![1, 3], "only the parent and the new node");
        assert!(update.tree.is_none());
    }

    #[test]
    fn focus_is_echoed_even_when_nothing_else_changed() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Save", rect(0.0, 0.0, 10.0, 10.0)),
        );
        s.set_children(1, &[2]);
        s.take_update();
        s.set_focus(2);
        let update = s.take_update().unwrap();
        assert_eq!(update.focus, NodeId(2));
        assert!(update.nodes.iter().any(|(id, _)| id.0 == 2));
    }

    #[test]
    fn no_change_means_no_update() {
        let mut s = tree();
        s.take_update();
        assert!(s.take_update().is_none());
        assert_eq!(s.updates(), 1);
    }

    #[test]
    fn a_removed_child_updates_its_parent() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Save", rect(0.0, 0.0, 10.0, 10.0)),
        );
        s.set_children(1, &[2]);
        s.take_update();
        s.remove(2);
        let update = s.take_update().unwrap();
        assert_eq!(update.nodes.len(), 1, "only the parent is re-sent");
        assert_eq!(update.nodes[0].0, NodeId(1));
        assert!(update.nodes[0].1.children().is_empty());
    }

    #[test]
    fn removing_a_subtree_takes_the_descendants_with_it() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::Group, "Panel", rect(0.0, 0.0, 10.0, 10.0)),
        );
        s.upsert(
            3,
            A11yNode::new(Role::Button, "Deep", rect(0.0, 0.0, 10.0, 10.0)),
        );
        s.set_children(1, &[2]);
        s.set_children(2, &[3]);
        s.take_update();
        s.remove(2);
        assert!(s.get(2).is_none());
        assert!(s.get(3).is_none(), "descendant must be gone too");
        let update = s.take_update().unwrap();
        assert_eq!(update.nodes.len(), 1);
    }

    #[test]
    fn remove_does_not_unilaterally_reset_focus_and_sync_focus_drives_it() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Save", rect(0.0, 0.0, 10.0, 10.0)),
        );
        s.upsert(
            3,
            A11yNode::new(Role::Button, "Cancel", rect(12.0, 0.0, 10.0, 10.0)),
        );
        s.set_children(1, &[2, 3]);
        s.sync_focus(Some(2), true);
        assert_eq!(s.focus(), 2);

        s.remove(2);
        assert_eq!(s.focus(), 2);

        s.sync_focus(Some(3), true);
        assert_eq!(s.focus(), 3);

        s.sync_focus(Some(3), false);
        assert_eq!(s.focus(), 1);
    }

    #[test]
    fn focus_set_to_a_missing_node_is_clamped_to_the_root_on_emit() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Save", rect(0.0, 0.0, 10.0, 10.0)),
        );
        s.set_children(1, &[2]);
        s.take_update();
        s.set_focus(99);
        let update = s.take_update().expect("focus change must emit an update");
        assert_eq!(update.focus, NodeId(1));
        assert_eq!(s.focus(), 1);
    }

    #[test]
    fn actions_round_trip_through_accesskit() {
        let set: A11yActions = [
            A11yAction::Click,
            A11yAction::SetValue,
            A11yAction::ScrollIntoView,
        ]
        .into_iter()
        .collect();
        assert!(set.contains(A11yAction::Click));
        assert!(!set.contains(A11yAction::Expand));
        let names: Vec<&str> = set.iter().map(A11yAction::name).collect();
        assert_eq!(names, vec!["click", "set-value", "scroll-into-view"]);
        assert_eq!(A11yAction::Click.to_accesskit(), Action::Click);
        assert_eq!(A11yAction::Expand.to_accesskit(), Action::Expand);
    }

    #[test]
    fn node_properties_reach_the_platform_node() {
        let mut node = A11yNode::new(Role::CheckBox, "Remember me", rect(2.0, 3.0, 4.0, 5.0));
        node.description = "keeps you signed in".to_owned();
        node.value = "on".to_owned();
        node.selected = true;
        node.expanded = Some(false);
        node.level = 2;
        node.focusable = true;
        node.disabled = true;
        let out = node.to_accesskit(&[]);
        assert_eq!(out.label().unwrap(), "Remember me");
        assert_eq!(out.description().unwrap(), "keeps you signed in");
        assert_eq!(out.value().unwrap(), "on");
        assert_eq!(out.is_selected(), Some(true));
        assert!(out.is_disabled());
        assert_eq!(out.is_expanded(), Some(false));
        assert!(out.supports_action(Action::Focus));
        assert_eq!(out.level(), Some(2));
        assert!((out.bounds().unwrap().width() - 4.0).abs() < 1e-9);
    }

    #[test]
    fn the_semantic_path_reads_root_first() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(
                Role::GenericContainer,
                "Toolbar",
                rect(0.0, 0.0, 10.0, 10.0),
            ),
        );
        s.upsert(
            3,
            A11yNode::new(Role::Button, "Save", rect(0.0, 0.0, 10.0, 10.0)),
        );
        s.set_children(1, &[2]);
        s.set_children(2, &[3]);
        assert_eq!(
            s.path(3),
            "Window \"Demo\"/GenericContainer \"Toolbar\"/Button \"Save\""
        );
    }

    #[test]
    fn an_orphan_node_is_attached_to_the_root() {
        let mut s = tree();
        s.upsert(
            9,
            A11yNode::new(Role::Button, "Loose", rect(0.0, 0.0, 1.0, 1.0)),
        );
        assert_eq!(s.parent_of(9), Some(1));
        assert_eq!(s.children_of(1), &[9]);
    }

    #[test]
    fn reparenting_keeps_the_parent_map_consistent() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::GenericContainer, "A", rect(0.0, 0.0, 1.0, 1.0)),
        );
        s.upsert(
            3,
            A11yNode::new(Role::GenericContainer, "B", rect(0.0, 0.0, 1.0, 1.0)),
        );
        s.upsert(
            4,
            A11yNode::new(Role::Button, "X", rect(0.0, 0.0, 1.0, 1.0)),
        );
        s.set_children(2, &[4]);
        assert_eq!(s.parent_of(4), Some(2));
        s.set_children(3, &[4]);
        assert_eq!(s.parent_of(4), Some(3));
        assert!(s.children_of(2).is_empty());
    }

    #[test]
    fn a_single_label_change_costs_one_node() {
        let mut s = tree();
        let ids: Vec<u64> = (10..1010).collect();
        for id in &ids {
            s.upsert(
                *id,
                A11yNode::new(Role::Button, "row", rect(0.0, 0.0, 10.0, 10.0)),
            );
        }
        s.set_children(1, &ids);
        s.take_update();
        let mut node = A11yNode::new(Role::Button, "row 500", rect(0.0, 0.0, 10.0, 10.0));
        node.value = "500".to_owned();
        s.upsert(500, node);
        let update = s.take_update().unwrap();
        assert_eq!(update.nodes.len(), 1);
        assert_eq!(update.nodes[0].0, NodeId(500));
    }

    #[test]
    fn removing_an_ancestor_of_the_focused_node_resets_focus_to_root() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(
                Role::GenericContainer,
                "Dialog",
                rect(0.0, 0.0, 100.0, 100.0),
            ),
        );
        s.upsert(
            3,
            A11yNode::new(Role::Button, "Confirm", rect(10.0, 10.0, 40.0, 20.0)).clickable(),
        );
        s.set_children(1, &[2]);
        s.set_children(2, &[3]);
        s.set_focus(3);
        let _ = s.take_update();

        s.remove(2);
        assert_eq!(s.focus(), 3);
        let update = s
            .take_update()
            .expect("removing focused subtree must emit an update");
        assert_eq!(update.focus, NodeId(1));
        assert_eq!(s.focus(), 1);
    }

    #[test]
    fn semantic_region_builder_preserves_geometry_z_index_and_tags() {
        let region = SemanticRegion::new(
            42,
            Role::Document,
            "Canvas Surface",
            Rect::new(10.0, 20.0, 300.0, 400.0),
        )
        .with_parent(7)
        .with_value("100%")
        .with_description("Primary viewport region")
        .with_space(SemanticRegionSpace::Viewport)
        .with_z_index(12)
        .with_tag("surface")
        .with_tags(["interactive", "zoomable"])
        .with_selected(true)
        .with_disabled(false);

        assert_eq!(region.space, SemanticRegionSpace::Viewport);
        assert_eq!(region.parent_key, Some(7));
        let node = region.to_a11y_node(Rect::new(10.0, 20.0, 300.0, 400.0));
        assert_eq!(node.role, Role::Document);
        assert_eq!(node.label, "Canvas Surface");
        assert_eq!(node.value, "100%");
        assert_eq!(node.description, "Primary viewport region");
        assert_eq!(node.z_index, 12);
        assert_eq!(node.tags, vec!["surface", "interactive", "zoomable"]);
        assert!(node.selected);
        assert!(!node.disabled);
    }

    #[test]
    fn semantic_region_unknown_role_falls_back_to_generic_container() {
        let region = SemanticRegion::new(
            99,
            Role::Unknown,
            "Fallback",
            Rect::new(0.0, 0.0, 10.0, 10.0),
        );
        let node = region.to_a11y_node(region.bounds);
        assert_eq!(node.role, Role::GenericContainer);
    }

    struct NoopTreeChangeHandler;

    impl accesskit_consumer::TreeChangeHandler for NoopTreeChangeHandler {
        fn node_added(&mut self, _node: &accesskit_consumer::NodeRef<'_>) {}
        fn node_updated(
            &mut self,
            _old_node: &accesskit_consumer::NodeRef<'_>,
            _new_node: &accesskit_consumer::NodeRef<'_>,
        ) {
        }
        fn focus_moved(
            &mut self,
            _old_node: Option<&accesskit_consumer::NodeRef<'_>>,
            _new_node: Option<&accesskit_consumer::NodeRef<'_>>,
        ) {
        }
        fn node_removed(&mut self, _node: &accesskit_consumer::NodeRef<'_>) {}
    }

    #[test]
    fn take_update_filters_orphan_nodes_and_satisfies_accesskit_consumer() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Keep", rect(10.0, 10.0, 80.0, 30.0)),
        );
        for orphan_id in 100..113 {
            s.upsert(
                orphan_id,
                A11yNode::new(
                    Role::Button,
                    format!("Orphan {orphan_id}"),
                    rect(0.0, 0.0, 20.0, 20.0),
                ),
            );
        }
        s.set_children(1, &[2]);
        s.set_focus(105);

        let initial = s.take_update().expect("initial snapshot must be emitted");
        assert_eq!(initial.nodes.len(), 2);
        assert_eq!(initial.focus, NodeId(1));

        let mut consumer = accesskit_consumer::Tree::new(initial, true);
        assert_eq!(consumer.state().root().children().count(), 1);

        s.upsert(
            100,
            A11yNode::new(Role::Button, "Still Orphan", rect(0.0, 0.0, 20.0, 20.0)),
        );
        assert!(
            s.take_update().is_none(),
            "dirty orphan nodes must not be emitted in incremental updates"
        );

        s.reparent(101, 2);
        let delta = s.take_update().expect("reattached node must emit delta");
        let mut handler = NoopTreeChangeHandler;
        consumer.update_and_process_changes(delta, &mut handler);
        let keep_node = consumer
            .state()
            .root()
            .children()
            .next()
            .expect("parent node 2 must exist");
        assert_eq!(keep_node.children().count(), 1);
    }

    #[test]
    fn reparent_to_missing_parent_does_not_orphan_child() {
        let mut s = tree();
        s.upsert(
            10,
            A11yNode::new(Role::Button, "SubItem", rect(0.0, 0.0, 40.0, 20.0)),
        );
        s.reparent(10, 999);
        assert_eq!(s.parent_of(10), Some(1));

        let update = s.take_update().expect("initial snapshot");
        let consumer = accesskit_consumer::Tree::new(update, true);
        assert_eq!(consumer.state().root().children().count(), 1);
    }

    #[test]
    fn dangling_child_references_are_stripped_before_consumer_update() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::Group, "Container", rect(0.0, 0.0, 100.0, 50.0)),
        );
        s.set_children(1, &[2, 9999]);
        s.set_children(2, &[8888]);

        let update = s.take_update().expect("initial snapshot");
        let consumer = accesskit_consumer::Tree::new(update, true);
        let children: Vec<_> = consumer.state().root().children().collect();
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].children().count(), 0);
    }

    #[test]
    fn take_update_synthesizes_root_when_children_exist_without_explicit_root() {
        let mut s = Semantics::new(1);
        s.upsert(
            5,
            A11yNode::new(Role::Button, "Submit", rect(0.0, 0.0, 80.0, 24.0)),
        );

        let update = s
            .take_update()
            .expect("children without explicit root must emit valid snapshot");
        let consumer = accesskit_consumer::Tree::new(update, true);
        assert_eq!(consumer.state().root().children().count(), 1);
    }

    #[test]
    fn extended_node_properties_and_actions_reach_accesskit() {
        let sel = TextSelection {
            anchor: TextPosition {
                node: NodeId(20),
                character_index: 2,
            },
            focus: TextPosition {
                node: NodeId(20),
                character_index: 5,
            },
        };
        let actions: A11yActions = [
            A11yAction::ReplaceSelectedText,
            A11yAction::SetTextSelection,
            A11yAction::ScrollUp,
            A11yAction::ScrollDown,
            A11yAction::ScrollLeft,
            A11yAction::ScrollRight,
            A11yAction::SetScrollOffset,
            A11yAction::SetSequentialFocusNavigationStartingPoint,
        ]
        .into_iter()
        .collect();

        let node = A11yNode::new(Role::Slider, "Volume", rect(10.0, 20.0, 120.0, 24.0))
            .with_toggled(Toggled::Mixed)
            .with_numeric_value(42.5)
            .with_numeric_range(0.0, 100.0, Some(0.5))
            .with_placeholder("Enter volume")
            .with_text_selection(sel)
            .with_position_in_set(3, 10)
            .with_active_descendant(99)
            .with_modal(true)
            .with_labelled_by([11, 12])
            .with_described_by([13])
            .with_scroll_x(5.0, 50.0)
            .with_scroll_y(10.0, 200.0)
            .with_live(Live::Polite)
            .with_actions(actions);

        let out = node.to_accesskit(&[]);
        assert_eq!(out.toggled(), Some(Toggled::Mixed));
        assert_eq!(out.numeric_value(), Some(42.5));
        assert_eq!(out.min_numeric_value(), Some(0.0));
        assert_eq!(out.max_numeric_value(), Some(100.0));
        assert_eq!(out.numeric_value_step(), Some(0.5));
        assert_eq!(out.placeholder(), Some("Enter volume"));
        assert_eq!(out.text_selection(), Some(&sel));
        assert_eq!(out.position_in_set(), Some(3));
        assert_eq!(out.size_of_set(), Some(10));
        assert_eq!(out.active_descendant(), Some(NodeId(99)));
        assert!(out.is_modal());
        assert_eq!(out.labelled_by(), &[NodeId(11), NodeId(12)]);
        assert_eq!(out.described_by(), &[NodeId(13)]);
        assert_eq!(out.scroll_x(), Some(5.0));
        assert_eq!(out.scroll_x_max(), Some(50.0));
        assert_eq!(out.scroll_y(), Some(10.0));
        assert_eq!(out.scroll_y_max(), Some(200.0));
        assert_eq!(out.live(), Some(Live::Polite));
        assert!(out.supports_action(Action::ReplaceSelectedText));
        assert!(out.supports_action(Action::SetTextSelection));
        assert!(out.supports_action(Action::ScrollUp));
        assert!(out.supports_action(Action::ScrollDown));
        assert!(out.supports_action(Action::ScrollLeft));
        assert!(out.supports_action(Action::ScrollRight));
        assert!(out.supports_action(Action::SetScrollOffset));
        assert!(out.supports_action(Action::SetSequentialFocusNavigationStartingPoint));
    }

    #[test]
    fn semantic_intent_applies_all_extended_fields() {
        let intent = SemanticIntent::new(Role::Switch, "Dark Mode")
            .with_toggled(Toggled::True)
            .with_read_only(true)
            .with_focusable(true)
            .with_live(Live::Assertive)
            .with_level(2)
            .with_numeric_value(75.0)
            .with_numeric_range(0.0, 100.0, Some(5.0))
            .with_placeholder("Theme")
            .with_position_in_set(1, 4)
            .with_active_descendant(88)
            .with_modal(true)
            .with_labelled_by([10])
            .with_described_by([20])
            .with_scroll_x(1.0, 10.0)
            .with_scroll_y(2.0, 20.0)
            .with_z_index(7)
            .with_tag("settings")
            .with_tags(["appearance"]);

        let mut node = A11yNode::default();
        intent.apply(&mut node);

        assert_eq!(node.role, Role::Switch);
        assert_eq!(node.label, "Dark Mode");
        assert_eq!(node.toggled, Some(Toggled::True));
        assert!(node.read_only);
        assert!(node.focusable);
        assert_eq!(node.live, Some(Live::Assertive));
        assert_eq!(node.level, 2);
        assert_eq!(node.numeric_value, Some(75.0));
        assert_eq!(node.min_numeric_value, Some(0.0));
        assert_eq!(node.max_numeric_value, Some(100.0));
        assert_eq!(node.numeric_value_step, Some(5.0));
        assert_eq!(node.placeholder, "Theme");
        assert_eq!(node.pos_in_set, Some(1));
        assert_eq!(node.size_of_set, Some(4));
        assert_eq!(node.active_descendant, Some(88));
        assert!(node.modal);
        assert_eq!(node.labelled_by, vec![10]);
        assert_eq!(node.described_by, vec![20]);
        assert_eq!(node.scroll_x, Some(1.0));
        assert_eq!(node.scroll_x_max, Some(10.0));
        assert_eq!(node.scroll_y, Some(2.0));
        assert_eq!(node.scroll_y_max, Some(20.0));
        assert_eq!(node.z_index, 7);
        assert_eq!(node.tags, vec!["settings", "appearance"]);
    }

    #[test]
    fn frame_incremental_diff_emits_only_changes_and_prunes_stale_nodes() {
        let mut s = Semantics::new(1);

        s.begin_frame(1);
        s.set_root_window_metadata("Demo", (800.0, 600.0));
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Save", rect(10.0, 10.0, 80.0, 30.0)).clickable(),
        );
        s.upsert(
            3,
            A11yNode::new(Role::Button, "Cancel", rect(100.0, 10.0, 80.0, 30.0)).clickable(),
        );
        s.set_children(1, &[2, 3]);
        s.end_frame();

        let frame1 = s.take_update().expect("frame 1 must emit full tree");
        assert!(frame1.tree.is_some());
        assert_eq!(frame1.nodes.len(), 3);
        let mut consumer = accesskit_consumer::Tree::new(frame1, true);
        assert_eq!(consumer.state().root().children().count(), 2);

        s.begin_frame(1);
        s.set_root_window_metadata("Demo", (800.0, 600.0));
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Save", rect(10.0, 10.0, 80.0, 30.0)).clickable(),
        );
        s.upsert(
            3,
            A11yNode::new(Role::Button, "Cancel", rect(100.0, 10.0, 80.0, 30.0)).clickable(),
        );
        s.set_children(1, &[2, 3]);
        s.end_frame();
        assert!(
            s.take_update().is_none(),
            "unchanged frame must not emit TreeUpdate"
        );

        s.begin_frame(1);
        s.set_root_window_metadata("Demo", (800.0, 600.0));
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Save All", rect(10.0, 10.0, 80.0, 30.0)).clickable(),
        );
        s.upsert(
            3,
            A11yNode::new(Role::Button, "Cancel", rect(100.0, 10.0, 80.0, 30.0)).clickable(),
        );
        s.set_children(1, &[2, 3]);
        s.end_frame();
        let frame3 = s.take_update().expect("frame 3 must emit delta");
        assert!(frame3.tree.is_none());
        assert_eq!(frame3.nodes.len(), 1);
        assert_eq!(frame3.nodes[0].0, NodeId(2));
        let mut handler = NoopTreeChangeHandler;
        consumer.update_and_process_changes(frame3, &mut handler);

        s.begin_frame(1);
        s.set_root_window_metadata("Demo", (800.0, 600.0));
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Save All", rect(10.0, 10.0, 80.0, 30.0)).clickable(),
        );
        s.set_children(1, &[2]);
        s.end_frame();
        assert!(s.get(3).is_none(), "stale node 3 must be pruned");
        let frame4 = s.take_update().expect("frame 4 must emit parent delta");
        assert!(frame4.tree.is_none());
        assert_eq!(frame4.nodes.len(), 1);
        assert_eq!(frame4.nodes[0].0, NodeId(1));
        consumer.update_and_process_changes(frame4, &mut handler);
        assert_eq!(consumer.state().root().children().count(), 1);
    }

    #[test]
    fn incremental_frame_steady_state_emits_no_update() {
        let mut s = Semantics::new(1);
        s.begin_frame(1);
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Save", rect(10.0, 10.0, 80.0, 30.0)),
        );
        s.upsert(
            3,
            A11yNode::new(Role::Button, "Cancel", rect(100.0, 10.0, 80.0, 30.0)),
        );
        s.set_children(1, &[2, 3]);
        assert!(!s.end_frame());

        let initial = s
            .take_update()
            .expect("initial frame must emit full snapshot");
        assert!(initial.tree.is_some());
        assert_eq!(initial.nodes.len(), 3);
        assert!(s.is_initialized());
        assert_eq!(s.updates(), 1);

        s.begin_frame(1);
        assert!(!s.upsert(
            2,
            A11yNode::new(Role::Button, "Save", rect(10.0, 10.0, 80.0, 30.0)),
        ));
        assert!(!s.upsert(
            3,
            A11yNode::new(Role::Button, "Cancel", rect(100.0, 10.0, 80.0, 30.0)),
        ));
        s.set_children(1, &[2, 3]);
        assert!(!s.end_frame());
        assert!(s.take_update().is_none());
        assert_eq!(s.updates(), 1);
    }

    #[test]
    fn incremental_frame_single_node_mutation_emits_only_dirty_node() {
        let mut s = Semantics::new(1);
        s.begin_frame(1);
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Save", rect(10.0, 10.0, 80.0, 30.0)),
        );
        s.upsert(
            3,
            A11yNode::new(Role::Button, "Cancel", rect(100.0, 10.0, 80.0, 30.0)),
        );
        s.set_children(1, &[2, 3]);
        assert!(!s.end_frame());

        let initial = s.take_update().expect("initial snapshot");
        let mut consumer = accesskit_consumer::Tree::new(initial, true);

        s.begin_frame(1);
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Saved", rect(10.0, 10.0, 80.0, 30.0)),
        );
        s.upsert(
            3,
            A11yNode::new(Role::Button, "Cancel", rect(100.0, 10.0, 80.0, 30.0)),
        );
        s.set_children(1, &[2, 3]);
        assert!(!s.end_frame());

        let delta = s
            .take_update()
            .expect("single property change must emit incremental delta");
        assert!(delta.tree.is_none());
        assert_eq!(delta.nodes.len(), 1);
        assert_eq!(delta.nodes[0].0, NodeId(2));
        assert_eq!(delta.nodes[0].1.label(), Some("Saved"));

        let mut handler = NoopTreeChangeHandler;
        consumer.update_and_process_changes(delta, &mut handler);
        assert_eq!(consumer.state().root().children().count(), 2);
    }

    #[test]
    fn incremental_frame_vanished_node_swept_by_end_frame() {
        let mut s = Semantics::new(1);
        s.begin_frame(1);
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Keep", rect(10.0, 10.0, 80.0, 30.0)),
        );
        s.upsert(
            3,
            A11yNode::new(Role::Button, "Transient", rect(100.0, 10.0, 80.0, 30.0)),
        );
        s.set_children(1, &[2, 3]);
        assert!(!s.end_frame());

        let initial = s.take_update().expect("initial snapshot");
        let mut consumer = accesskit_consumer::Tree::new(initial, true);
        assert_eq!(consumer.state().root().children().count(), 2);

        s.begin_frame(1);
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Keep", rect(10.0, 10.0, 80.0, 30.0)),
        );
        assert!(s.end_frame());
        assert!(s.get(3).is_none());
        assert_eq!(s.children_of(1), &[2]);

        let delta = s
            .take_update()
            .expect("vanished node must emit structural parent update");
        assert!(delta.tree.is_none());
        let mut handler = NoopTreeChangeHandler;
        consumer.update_and_process_changes(delta, &mut handler);

        assert_eq!(consumer.state().root().children().count(), 1);
    }

    #[test]
    fn dpi_scaling_and_root_window_metadata_are_applied_at_export() {
        let mut s = Semantics::new(1);
        s.begin_frame(1);
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Apply", rect(10.0, 20.0, 80.0, 30.0)).clickable(),
        );
        s.set_children(1, &[2]);
        s.end_frame();

        let update = s
            .take_accessibility_update(2.0, "Settings", (800.0, 600.0))
            .expect("first scaled update");
        let root_node = update
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 1)
            .expect("root node present")
            .1
            .clone();
        assert_eq!(root_node.role(), Role::Window);
        assert_eq!(root_node.label(), Some("Settings"));
        let root_bounds = root_node.bounds().expect("root bounds");
        assert!((root_bounds.x0 - 0.0).abs() < 1e-6);
        assert!((root_bounds.y0 - 0.0).abs() < 1e-6);
        assert!((root_bounds.x1 - 1600.0).abs() < 1e-6);
        assert!((root_bounds.y1 - 1200.0).abs() < 1e-6);

        let btn_node = update
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 2)
            .expect("button node present")
            .1
            .clone();
        let btn_bounds = btn_node.bounds().expect("button bounds");
        assert!((btn_bounds.x0 - 20.0).abs() < 1e-6);
        assert!((btn_bounds.y0 - 40.0).abs() < 1e-6);
        assert!((btn_bounds.x1 - 180.0).abs() < 1e-6);
        assert!((btn_bounds.y1 - 100.0).abs() < 1e-6);

        assert!(
            s.take_accessibility_update(2.0, "Settings", (800.0, 600.0))
                .is_none()
        );

        let rescaled = s
            .take_accessibility_update(1.5, "Settings", (800.0, 600.0))
            .expect("DPI change must re-emit bounds");
        assert!(rescaled.tree.is_none());
        assert_eq!(rescaled.nodes.len(), 2);
        let btn_rescaled = rescaled
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 2)
            .expect("button present")
            .1
            .bounds()
            .expect("bounds");
        assert!((btn_rescaled.x0 - 15.0).abs() < 1e-6);
        assert!((btn_rescaled.y0 - 30.0).abs() < 1e-6);
        assert!((btn_rescaled.x1 - 135.0).abs() < 1e-6);
        assert!((btn_rescaled.y1 - 75.0).abs() < 1e-6);
    }

    #[test]
    fn incremental_frame_retain_frame_key_prevents_sweep() {
        let mut s = Semantics::new(1);
        s.begin_frame(1);
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Memoized", rect(10.0, 10.0, 80.0, 30.0)),
        );
        s.set_children(1, &[2]);
        assert!(!s.end_frame());
        let _ = s.take_update().expect("initial snapshot");

        s.begin_frame(1);
        s.retain_frame_key(2);
        assert!(!s.end_frame());
        assert!(s.get(2).is_some());
        assert!(s.take_update().is_none());
    }

    #[test]
    fn set_children_and_reparent_unchanged_are_noops() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::Group, "Container", rect(0.0, 0.0, 100.0, 50.0)),
        );
        s.upsert(
            3,
            A11yNode::new(Role::Button, "Action", rect(10.0, 10.0, 80.0, 30.0)),
        );
        s.set_children(1, &[2]);
        s.set_children(2, &[3]);
        let _ = s.take_update().expect("initial snapshot");

        s.set_children(1, &[2]);
        s.set_children(2, &[3]);
        s.reparent(3, 2);
        assert!(
            s.take_update().is_none(),
            "unchanged set_children and reparent must not dirty the tree"
        );
    }

    #[test]
    fn active_descendant_and_modal_properties_map_to_accesskit_and_semantic_intent() {
        let node = A11yNode::new(Role::ListBox, "Options", rect(0.0, 0.0, 200.0, 120.0))
            .with_active_descendant(42)
            .with_modal(true);
        let out = node.to_accesskit(&[42]);
        assert_eq!(out.active_descendant(), Some(NodeId(42)));
        assert!(out.is_modal());

        let mut target = A11yNode::new(Role::Dialog, "Confirm", rect(0.0, 0.0, 300.0, 200.0));
        SemanticIntent::new(Role::AlertDialog, "Delete item")
            .with_active_descendant(77)
            .with_modal(true)
            .apply(&mut target);
        assert_eq!(target.role, Role::AlertDialog);
        assert_eq!(target.active_descendant, Some(77));
        assert!(target.modal);

        SemanticIntent::default()
            .with_description("Permanent action")
            .apply(&mut target);
        assert_eq!(target.active_descendant, Some(77));
        assert!(target.modal);
        assert_eq!(target.description, "Permanent action");
    }

    #[test]
    fn semantics_active_descendant_projects_and_clears_in_same_frame() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::ListBox, "Items", rect(0.0, 0.0, 200.0, 100.0)),
        );
        s.upsert(
            3,
            A11yNode::new(Role::ListBoxOption, "First", rect(0.0, 0.0, 200.0, 30.0)),
        );
        s.upsert(
            4,
            A11yNode::new(Role::ListBoxOption, "Second", rect(0.0, 30.0, 200.0, 30.0)),
        );
        s.set_children(1, &[2]);
        s.set_children(2, &[3, 4]);

        let initial = s.take_update().expect("initial snapshot must be emitted");
        let list_node = initial
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 2)
            .expect("listbox must exist");
        assert_eq!(list_node.1.active_descendant(), None);
        let mut consumer = accesskit_consumer::Tree::new(initial, true);
        let mut handler = NoopTreeChangeHandler;

        s.set_active_descendant(2, Some(3));
        let update_first = s
            .take_update()
            .expect("setting active_descendant must emit an update");
        let list_node = update_first
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 2)
            .expect("listbox must be emitted");
        assert_eq!(list_node.1.active_descendant(), Some(NodeId(3)));
        consumer.update_and_process_changes(update_first, &mut handler);

        s.set_active_descendant(2, Some(3));
        assert!(s.take_update().is_none());

        s.set_active_descendant(2, Some(4));
        let update_second = s
            .take_update()
            .expect("changing active_descendant must emit an update");
        let list_node = update_second
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 2)
            .expect("listbox must be emitted");
        assert_eq!(list_node.1.active_descendant(), Some(NodeId(4)));
        consumer.update_and_process_changes(update_second, &mut handler);

        s.set_active_descendant(2, None);
        let update_clear = s
            .take_update()
            .expect("clearing active_descendant must emit an update");
        let list_node = update_clear
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 2)
            .expect("listbox must be emitted");
        assert_eq!(list_node.1.active_descendant(), None);
        consumer.update_and_process_changes(update_clear, &mut handler);

        assert!(s.take_update().is_none());
    }

    #[test]
    fn active_modal_root_prunes_background_siblings_and_restores_incrementally() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::Group, "Background", rect(0.0, 0.0, 400.0, 300.0)),
        );
        s.upsert(
            3,
            A11yNode::new(Role::Button, "BgButton", rect(10.0, 10.0, 80.0, 30.0)).clickable(),
        );
        s.upsert(
            4,
            A11yNode::new(
                Role::Dialog,
                "ConfirmModal",
                rect(100.0, 100.0, 300.0, 200.0),
            ),
        );
        s.upsert(
            5,
            A11yNode::new(Role::Button, "Confirm", rect(120.0, 220.0, 80.0, 30.0)).clickable(),
        );
        s.set_children(1, &[2, 4]);
        s.set_children(2, &[3]);
        s.set_children(4, &[5]);
        s.set_focus(3);

        let initial = s.take_update().expect("initial snapshot");
        let mut consumer = accesskit_consumer::Tree::new(initial, true);
        let mut handler = NoopTreeChangeHandler;
        assert_eq!(consumer.state().root().children().count(), 2);

        s.set_active_modal_root(Some(4));
        assert_eq!(s.active_modal_root(), Some(4));
        let modal_open = s.take_update().expect("opening modal must emit update");
        assert_eq!(modal_open.focus, NodeId(1));
        assert!(
            modal_open
                .nodes
                .iter()
                .all(|(id, _)| id.0 != 2 && id.0 != 3),
            "background nodes must not be emitted while modal is active"
        );
        let root_node = modal_open
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 1)
            .expect("root must update children");
        assert_eq!(root_node.1.children(), &[NodeId(4)]);
        let modal_node = modal_open
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 4)
            .expect("modal root must be emitted");
        assert!(modal_node.1.is_modal());
        consumer.update_and_process_changes(modal_open, &mut handler);
        assert_eq!(consumer.state().root().children().count(), 1);

        s.set_active_modal_root(Some(4));
        assert!(s.take_update().is_none());

        s.set_active_modal_root(None);
        assert_eq!(s.active_modal_root(), None);
        let modal_close = s.take_update().expect("closing modal must emit update");
        let root_node = modal_close
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 1)
            .expect("root must restore children");
        assert_eq!(root_node.1.children(), &[NodeId(2), NodeId(4)]);
        assert!(modal_close.nodes.iter().any(|(id, _)| id.0 == 2));
        assert!(modal_close.nodes.iter().any(|(id, _)| id.0 == 3));
        let modal_node = modal_close
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 4)
            .expect("old modal root must clear modal flag");
        assert!(!modal_node.1.is_modal());
        consumer.update_and_process_changes(modal_close, &mut handler);
        assert_eq!(consumer.state().root().children().count(), 2);

        assert!(s.take_update().is_none());
    }

    #[test]
    fn nested_modal_roots_switch_and_restore_cleanly() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::Group, "MainView", rect(0.0, 0.0, 800.0, 600.0)),
        );
        s.upsert(
            3,
            A11yNode::new(
                Role::GenericContainer,
                "OverlayHost",
                rect(0.0, 0.0, 800.0, 600.0),
            ),
        );
        s.upsert(
            4,
            A11yNode::new(Role::Dialog, "OuterModal", rect(80.0, 80.0, 400.0, 300.0)),
        );
        s.upsert(
            5,
            A11yNode::new(Role::Button, "OuterAction", rect(100.0, 120.0, 80.0, 30.0)),
        );
        s.upsert(
            6,
            A11yNode::new(
                Role::AlertDialog,
                "InnerModal",
                rect(140.0, 140.0, 260.0, 160.0),
            ),
        );
        s.upsert(
            7,
            A11yNode::new(Role::Button, "InnerConfirm", rect(160.0, 220.0, 80.0, 30.0)),
        );
        s.upsert(
            8,
            A11yNode::new(
                Role::Group,
                "BackgroundPopover",
                rect(20.0, 20.0, 120.0, 80.0),
            ),
        );
        s.set_children(1, &[2, 3]);
        s.set_children(3, &[4, 8]);
        s.set_children(4, &[5, 6]);
        s.set_children(6, &[7]);

        let initial = s.take_update().expect("initial snapshot");
        let mut consumer = accesskit_consumer::Tree::new(initial, true);
        let mut handler = NoopTreeChangeHandler;

        s.set_active_modal_root(Some(4));
        let step1 = s.take_update().expect("outer modal update");
        let root_node = step1
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 1)
            .expect("root updated");
        assert_eq!(root_node.1.children(), &[NodeId(3)]);
        let host_node = step1
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 3)
            .expect("overlay host updated");
        assert_eq!(host_node.1.children(), &[NodeId(4)]);
        let outer = step1
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 4)
            .expect("outer modal updated");
        assert!(outer.1.is_modal());
        consumer.update_and_process_changes(step1, &mut handler);

        s.set_active_modal_root(Some(6));
        let step2 = s.take_update().expect("inner modal update");
        let outer = step2
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 4)
            .expect("outer modal updated");
        assert_eq!(outer.1.children(), &[NodeId(6)]);
        assert!(!outer.1.is_modal());
        let inner = step2
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 6)
            .expect("inner modal updated");
        assert!(inner.1.is_modal());
        consumer.update_and_process_changes(step2, &mut handler);

        s.set_active_modal_root(Some(4));
        let step3 = s.take_update().expect("restore outer modal update");
        let outer = step3
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 4)
            .expect("outer modal restored");
        assert_eq!(outer.1.children(), &[NodeId(5), NodeId(6)]);
        assert!(outer.1.is_modal());
        assert!(step3.nodes.iter().any(|(id, _)| id.0 == 5));
        assert!(step3.nodes.iter().all(|(id, _)| id.0 != 2 && id.0 != 8));
        consumer.update_and_process_changes(step3, &mut handler);

        s.set_active_modal_root(None);
        let step4 = s.take_update().expect("restore full tree update");
        assert!(step4.nodes.iter().any(|(id, _)| id.0 == 2));
        assert!(step4.nodes.iter().any(|(id, _)| id.0 == 8));
        consumer.update_and_process_changes(step4, &mut handler);
        assert_eq!(consumer.state().root().children().count(), 2);
        assert!(s.take_update().is_none());
    }

    #[test]
    fn invalid_active_modal_root_falls_back_safely_to_full_tree() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::Button, "First", rect(0.0, 0.0, 60.0, 24.0)),
        );
        s.upsert(
            3,
            A11yNode::new(Role::Button, "Second", rect(70.0, 0.0, 60.0, 24.0)),
        );
        s.upsert(
            99,
            A11yNode::new(Role::Dialog, "DetachedModal", rect(0.0, 0.0, 100.0, 100.0)),
        );
        s.set_children(1, &[2, 3]);

        s.set_active_modal_root(Some(9999));
        let initial = s.take_update().expect("initial snapshot");
        let mut consumer = accesskit_consumer::Tree::new(initial, true);
        let mut handler = NoopTreeChangeHandler;
        assert_eq!(consumer.state().root().children().count(), 2);

        s.set_active_modal_root(Some(99));
        if let Some(delta) = s.take_update() {
            consumer.update_and_process_changes(delta, &mut handler);
        }
        assert_eq!(consumer.state().root().children().count(), 2);

        s.set_active_modal_root(Some(1));
        if let Some(delta) = s.take_update() {
            consumer.update_and_process_changes(delta, &mut handler);
        }
        assert_eq!(consumer.state().root().children().count(), 2);
    }
    #[test]
    fn non_finite_bounds_and_window_size_are_sanitized_on_export() {
        let node = A11yNode::new(
            Role::Button,
            "Broken",
            Rect::new(f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::NAN),
        );
        let ak = node.to_accesskit_scaled(&[], f32::NAN);
        let bounds = ak.bounds().expect("bounds must be present");
        assert_eq!(bounds.x0, 0.0);
        assert_eq!(bounds.y0, 0.0);
        assert_eq!(bounds.x1, 0.0);
        assert_eq!(bounds.y1, 0.0);

        let mut s = Semantics::new(1);
        let update = s
            .take_accessibility_update(2.0, "App", (f32::INFINITY, f32::NAN))
            .expect("initial update");
        let root_bounds = update.nodes[0].1.bounds().expect("root bounds");
        assert_eq!(root_bounds.x0, 0.0);
        assert_eq!(root_bounds.y0, 0.0);
        assert_eq!(root_bounds.x1, 0.0);
        assert_eq!(root_bounds.y1, 0.0);
    }

    #[test]
    fn mark_frame_alive_on_missing_node_does_not_skip_end_frame_sweep() {
        let mut s = Semantics::new(1);
        s.begin_frame(1);
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Old", rect(0.0, 0.0, 40.0, 20.0)),
        );
        s.set_children(1, &[2]);
        assert!(!s.end_frame());
        let _ = s.take_update().expect("initial snapshot");

        s.begin_frame(1);
        s.mark_frame_alive(999);
        assert!(s.end_frame(), "vanished node 2 must still be swept");
        assert!(s.get(2).is_none());
    }

    #[test]
    fn set_children_large_list_deduplicates_and_rejects_cycles() {
        let mut s = tree();
        let mut ids = Vec::new();
        for id in 10..42u64 {
            s.upsert(
                id,
                A11yNode::new(
                    Role::Button,
                    format!("Item {id}"),
                    rect(0.0, 0.0, 10.0, 10.0),
                ),
            );
            ids.push(id);
        }
        let mut noisy = ids.clone();
        noisy.push(1);
        noisy.push(15);
        noisy.push(20);
        s.set_children(1, &noisy);
        assert_eq!(s.children_of(1), ids.as_slice());

        let subset: Vec<u64> = (10..20).collect();
        s.set_children(1, &subset);
        assert_eq!(s.children_of(1), subset.as_slice());
        assert_eq!(s.parent_of(25), None);
        assert_eq!(s.parent_of(12), Some(1));

        s.set_children(1, &[]);
        assert!(s.children_of(1).is_empty());
        assert_eq!(s.parent_of(12), None);
    }

    #[test]
    fn path_handles_missing_nodes_unlabeled_roles_and_cyclic_truncation() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::Group, "", rect(0.0, 0.0, 10.0, 10.0)),
        );
        s.set_children(1, &[2]);
        assert_eq!(s.path(2), "Window \"Demo\"/Group");
        assert_eq!(s.path(777), "#777");

        s.upsert(
            3,
            A11yNode::new(Role::Button, "A", rect(0.0, 0.0, 10.0, 10.0)),
        );
        s.upsert(
            4,
            A11yNode::new(Role::Button, "B", rect(0.0, 0.0, 10.0, 10.0)),
        );
        s.parents.insert(3, 4);
        s.parents.insert(4, 3);
        let cyclic_path = s.path(3);
        assert!(cyclic_path.starts_with(".../"));
        assert_eq!(cyclic_path.split('/').count(), 65);
    }

    #[test]
    fn descendants_leaf_and_missing_fast_paths_and_action_iter_order() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Leaf", rect(0.0, 0.0, 10.0, 10.0)),
        );
        s.set_children(1, &[2]);
        assert_eq!(s.descendants(2), vec![2]);
        assert!(s.descendants(999).is_empty());

        assert_eq!(A11yActions::NONE.iter().count(), 0);
        let all: A11yActions = [
            A11yAction::SetSequentialFocusNavigationStartingPoint,
            A11yAction::Click,
            A11yAction::ScrollUp,
            A11yAction::Blur,
        ]
        .into_iter()
        .collect();
        let ordered: Vec<A11yAction> = all.iter().collect();
        assert_eq!(
            ordered,
            vec![
                A11yAction::Click,
                A11yAction::Blur,
                A11yAction::ScrollUp,
                A11yAction::SetSequentialFocusNavigationStartingPoint,
            ]
        );
    }

    #[test]
    fn upsert_nan_node_keeps_steady_state_clean_and_filters_non_finite_accesskit_values() {
        let mut s = tree();
        let node = A11yNode::new(Role::Slider, "Volume", rect(f32::NAN, 0.0, 100.0, 20.0))
            .with_numeric_value(f64::NAN)
            .with_numeric_range(f64::NEG_INFINITY, f64::INFINITY, Some(f64::NAN))
            .with_scroll_x(f64::NAN, f64::INFINITY)
            .with_scroll_y(12.5, f64::NAN);
        assert!(s.upsert(2, node.clone()));
        let first_update = s.take_update().expect("initial update");
        let ak_node = first_update
            .nodes
            .iter()
            .find(|(id, _)| *id == NodeId(2))
            .map(|(_, n)| n)
            .expect("node 2 exported");
        assert_eq!(ak_node.numeric_value(), None);
        assert_eq!(ak_node.min_numeric_value(), None);
        assert_eq!(ak_node.max_numeric_value(), None);
        assert_eq!(ak_node.numeric_value_step(), None);
        assert_eq!(ak_node.scroll_x(), None);
        assert_eq!(ak_node.scroll_x_max(), None);
        assert_eq!(ak_node.scroll_y(), Some(12.5));
        assert_eq!(ak_node.scroll_y_max(), None);

        assert!(!s.upsert(2, node));
        assert_eq!(s.pending(), 0);
        assert!(s.take_update().is_none());
    }

    #[test]
    fn upsert_preserves_preexisting_parent_and_remove_missing_keeps_fast_path() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(
                Role::GenericContainer,
                "Container",
                rect(0.0, 0.0, 100.0, 100.0),
            ),
        );
        s.set_children(2, &[3]);
        assert!(s.upsert(
            3,
            A11yNode::new(Role::Button, "Child", rect(0.0, 0.0, 50.0, 20.0))
        ));
        assert_eq!(s.parent_of(3), Some(2));
        assert!(!s.children_of(1).contains(&3));

        assert!(s.take_update().is_some());
        s.remove(9999);
        assert!(s.removed.is_empty());
        assert!(s.take_update().is_none());

        s.remove(3);
        assert!(!s.children.contains_key(&2));
    }

    #[test]
    fn set_children_refuses_corrupted_chain_and_traversal_respects_max_depth() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::GenericContainer, "A", rect(0.0, 0.0, 10.0, 10.0)),
        );
        s.upsert(
            3,
            A11yNode::new(Role::GenericContainer, "B", rect(0.0, 0.0, 10.0, 10.0)),
        );
        s.upsert(
            4,
            A11yNode::new(Role::Button, "Leaf", rect(0.0, 0.0, 10.0, 10.0)),
        );
        s.set_children(2, &[4]);
        s.parents.insert(2, 3);
        s.parents.insert(3, 2);
        s.set_children(2, &[3]);
        assert_eq!(s.children_of(2), &[4]);

        let mut deep = tree();
        let chain_len = MAX_TREE_DEPTH + 10;
        for id in 2..=(chain_len as u64 + 1) {
            deep.upsert(
                id,
                A11yNode::new(Role::GenericContainer, "", rect(0.0, 0.0, 1.0, 1.0)),
            );
            deep.parents.insert(id, id - 1);
            deep.children.insert(id - 1, vec![id]);
        }
        deep.children.insert(1, vec![2]);
        let desc = deep.descendants(1);
        assert_eq!(desc.len(), MAX_TREE_DEPTH + 1);
        let snap = deep.collect_reachable_snapshot();
        assert_eq!(snap.order.len(), MAX_TREE_DEPTH + 1);
    }

    #[test]
    fn set_children_rejects_missing_parent_and_forbids_reparenting_root() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::Button, "Keep", rect(0.0, 0.0, 60.0, 24.0)),
        );
        s.upsert(
            3,
            A11yNode::new(Role::Group, "Detached", rect(0.0, 0.0, 60.0, 24.0)),
        );
        s.set_children(1, &[2]);
        assert_eq!(s.parent_of(2), Some(1));
        assert_eq!(s.parent_of(3), None);

        s.set_children(999, &[2]);
        assert_eq!(s.parent_of(2), Some(1));
        assert_eq!(s.children_of(1), &[2]);

        s.set_children(3, &[1]);
        assert!(!s.children_of(3).contains(&1));
        assert_eq!(s.parent_of(1), None);

        s.reparent(1, 3);
        assert!(!s.children_of(3).contains(&1));
        assert_eq!(s.parent_of(1), None);

        let update = s.take_update().expect("initial snapshot");
        let consumer = accesskit_consumer::Tree::new(update, true);
        assert_eq!(consumer.state().root().children().count(), 1);
    }

    #[test]
    fn export_sanitizes_self_cyclic_and_orphan_relation_references() {
        let mut s = tree();
        s.upsert(
            3,
            A11yNode::new(Role::Label, "ValidLabel", rect(0.0, 0.0, 80.0, 20.0)),
        );
        s.upsert(
            100,
            A11yNode::new(Role::Label, "OrphanLabel", rect(0.0, 0.0, 80.0, 20.0)),
        );
        s.upsert(
            2,
            A11yNode::new(Role::TextInput, "Input", rect(0.0, 24.0, 120.0, 28.0))
                .with_active_descendant(2)
                .with_labelled_by([2, 3, 999, 100, 3])
                .with_described_by([2, 100, 3]),
        );
        s.set_children(1, &[2, 3]);

        let initial = s.take_update().expect("initial snapshot");
        let input_node = initial
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 2)
            .expect("node 2 exported");
        assert_eq!(input_node.1.active_descendant(), None);
        assert_eq!(input_node.1.labelled_by(), &[NodeId(3)]);
        assert_eq!(input_node.1.described_by(), &[NodeId(3)]);

        let mut consumer = accesskit_consumer::Tree::new(initial, true);
        let mut handler = NoopTreeChangeHandler;

        s.upsert(
            2,
            A11yNode::new(
                Role::TextInput,
                "Input Updated",
                rect(0.0, 24.0, 120.0, 28.0),
            )
            .with_active_descendant(2)
            .with_labelled_by([2, 3, 100])
            .with_described_by([999, 2]),
        );
        let delta = s.take_update().expect("fast path delta");
        let updated = delta
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 2)
            .expect("node 2 updated");
        assert_eq!(updated.1.active_descendant(), None);
        assert_eq!(updated.1.labelled_by(), &[NodeId(3)]);
        assert!(updated.1.described_by().is_empty());
        consumer.update_and_process_changes(delta, &mut handler);
    }

    #[test]
    fn fast_path_strips_corrupted_self_child_and_modal_self_cycle_terminates() {
        let mut s = tree();
        s.upsert(
            2,
            A11yNode::new(Role::Group, "Container", rect(0.0, 0.0, 100.0, 100.0)),
        );
        s.set_children(1, &[2]);
        let initial = s.take_update().expect("initial snapshot");
        let mut consumer = accesskit_consumer::Tree::new(initial, true);
        let mut handler = NoopTreeChangeHandler;

        s.children.insert(2, vec![2, 1]);
        s.parents.insert(2, 2);
        s.upsert(
            2,
            A11yNode::new(Role::Group, "Container Dirty", rect(0.0, 0.0, 100.0, 100.0)),
        );
        let delta = s.take_update().expect("dirty fast path update");
        let node2 = delta
            .nodes
            .iter()
            .find(|(id, _)| id.0 == 2)
            .expect("node 2 emitted");
        assert!(node2.1.children().is_empty());
        consumer.update_and_process_changes(delta, &mut handler);

        s.set_active_modal_root(Some(2));
        if let Some(modal_delta) = s.take_update() {
            consumer.update_and_process_changes(modal_delta, &mut handler);
        }
    }
}
