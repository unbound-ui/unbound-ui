use unbound_abi::Edges;
use unbound_icons::FluentIcon;
use unbound_widgets::{DragFeedbackHudSpec, WidgetIcon};
use unbound_workspace::{
    ActiveDragKind, BeforeCloseContext, BeforeCloseHook, CloneProvider, CloseDecision,
    ClosedTabCapturePolicy, ClosedTabPayload, ContentId, NodeId as WorkspaceNodeId, SlotId,
    WindowId, Workspace, WorkspaceLifecycleEvent,
};

use crate::ViewBuilder;

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceTabMeta {
    pub title: String,
    pub icon: Option<FluentIcon>,
    pub widget_icon: WidgetIcon,
    pub closable: bool,
    pub tooltip: Option<String>,
    pub badge: Option<String>,
    pub dirty: bool,
}

impl WorkspaceTabMeta {
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            icon: None,
            widget_icon: WidgetIcon::None,
            closable: true,
            tooltip: None,
            badge: None,
            dirty: false,
        }
    }

    #[must_use]
    pub const fn with_icon(mut self, icon: FluentIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    #[must_use]
    pub fn with_widget_icon(mut self, icon: WidgetIcon) -> Self {
        self.widget_icon = icon;
        self
    }

    #[must_use]
    pub const fn with_closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    #[must_use]
    pub fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    #[must_use]
    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    #[must_use]
    pub const fn with_dirty(mut self, dirty: bool) -> Self {
        self.dirty = dirty;
        self
    }

    #[must_use]
    pub fn resolved_widget_icon(&self) -> WidgetIcon {
        if self.widget_icon != WidgetIcon::None {
            self.widget_icon.clone()
        } else if let Some(icon) = self.icon {
            WidgetIcon::fluent(icon)
        } else {
            WidgetIcon::None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkspaceContentRenderContext {
    pub window_id: WindowId,
    pub group_id: WorkspaceNodeId,
    pub slot_id: SlotId,
    pub content_id: ContentId,
    pub is_focused_pane: bool,
    pub nesting_depth: usize,
    pub top_inset: f32,
    pub mount_key: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceContentSnapshot {
    pub opaque_state: Option<String>,
    pub icon_key: Option<String>,
    pub capture_policy: ClosedTabCapturePolicy,
}

impl Default for WorkspaceContentSnapshot {
    fn default() -> Self {
        Self {
            opaque_state: None,
            icon_key: None,
            capture_policy: ClosedTabCapturePolicy::normal(),
        }
    }
}

impl WorkspaceContentSnapshot {
    #[must_use]
    pub fn persistable(opaque_state: impl Into<String>) -> Self {
        Self {
            opaque_state: Some(opaque_state.into()),
            icon_key: None,
            capture_policy: ClosedTabCapturePolicy::normal(),
        }
    }

    #[must_use]
    pub fn ephemeral(opaque_state: Option<String>) -> Self {
        Self {
            opaque_state,
            icon_key: None,
            capture_policy: ClosedTabCapturePolicy::ephemeral(),
        }
    }

    #[must_use]
    pub const fn incognito() -> Self {
        Self {
            opaque_state: None,
            icon_key: None,
            capture_policy: ClosedTabCapturePolicy::incognito(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceMenuAction {
    pub id: String,
    pub label: String,
    pub enabled: bool,
    pub separator_before: bool,
    pub shortcut: Option<String>,
    pub icon: WidgetIcon,
    pub children: Vec<WorkspaceMenuAction>,
}

impl WorkspaceMenuAction {
    #[must_use]
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            enabled: true,
            separator_before: false,
            shortcut: None,
            icon: WidgetIcon::None,
            children: Vec::new(),
        }
    }

    #[must_use]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    #[must_use]
    pub const fn with_separator_before(mut self, separator_before: bool) -> Self {
        self.separator_before = separator_before;
        self
    }

    #[must_use]
    pub fn with_shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<WidgetIcon>) -> Self {
        self.icon = icon.into();
        self
    }

    #[must_use]
    pub fn with_children(mut self, children: Vec<WorkspaceMenuAction>) -> Self {
        self.children = children;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabContextMenuContext {
    pub window_id: WindowId,
    pub group_id: WorkspaceNodeId,
    pub slot_id: SlotId,
    pub content_id: Option<ContentId>,
    pub is_nested: bool,
    pub pinned: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabAddMenuContext {
    pub window_id: WindowId,
    pub group_id: WorkspaceNodeId,
    pub is_vertical_tabs: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DragHudCustomizeContext {
    pub active_drag: ActiveDragKind,
    pub slot_id: Option<SlotId>,
    pub content_id: Option<ContentId>,
}

pub const STANDARD_TAB_CONTENT_INSET_X: f32 = 24.0;

pub const STANDARD_TAB_CONTENT_INSET_Y: f32 = 20.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum TabContentInset {
    #[default]
    Standard,
    Flush,
    Custom(Edges),
}

impl TabContentInset {
    #[inline]
    #[must_use]
    pub const fn standard_edges() -> Edges {
        Edges::xy(STANDARD_TAB_CONTENT_INSET_X, STANDARD_TAB_CONTENT_INSET_Y)
    }

    #[inline]
    #[must_use]
    pub const fn resolve(self) -> Edges {
        match self {
            Self::Standard => Self::standard_edges(),
            Self::Flush => Edges::ZERO,
            Self::Custom(edges) => edges,
        }
    }

    #[inline]
    #[must_use]
    pub fn is_flush(self) -> bool {
        let e = self.resolve();
        e.left == 0.0 && e.top == 0.0 && e.right == 0.0 && e.bottom == 0.0
    }
}

pub trait WorkspaceDelegate {
    fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta;

    fn render_content(
        &mut self,
        content_id: ContentId,
        ctx: &WorkspaceContentRenderContext,
        ui: &mut ViewBuilder<'_>,
    );

    fn content_inset(&self, _content_id: ContentId) -> Option<TabContentInset> {
        None
    }

    fn is_singleton(&self, _content_id: ContentId) -> bool {
        false
    }

    fn singleton_key(&self, _content_id: ContentId) -> Option<String> {
        None
    }

    fn can_clone(&self, content_id: ContentId) -> bool {
        !self.is_singleton(content_id)
    }

    fn clone_content(&mut self, _content_id: ContentId) -> Option<ContentId> {
        None
    }

    fn create_default_content(&mut self) -> Option<ContentId> {
        None
    }

    fn before_close(&mut self, _ctx: &BeforeCloseContext) -> CloseDecision {
        CloseDecision::Allow
    }

    fn snapshot_state(&self, _content_id: ContentId) -> Option<WorkspaceContentSnapshot> {
        None
    }

    fn restore_from_snapshot(&mut self, _payload: &ClosedTabPayload) -> Option<ContentId> {
        None
    }

    fn on_lifecycle_event(&mut self, _event: &WorkspaceLifecycleEvent) {}

    fn tab_context_menu_items(&self, _ctx: &TabContextMenuContext) -> Vec<WorkspaceMenuAction> {
        Vec::new()
    }

    fn on_context_menu_action(&mut self, _action_id: &str, _ctx: &TabContextMenuContext) {}

    fn add_tab_menu_items(&self, _ctx: &TabAddMenuContext) -> Vec<WorkspaceMenuAction> {
        Vec::new()
    }

    fn on_add_tab_menu_action(&mut self, _action_id: &str, _ctx: &TabAddMenuContext) {}

    fn add_dropdown_menu_items(&self, _ctx: &TabAddMenuContext) -> Vec<WorkspaceMenuAction> {
        Vec::new()
    }

    fn on_add_dropdown_action(&mut self, _action_id: &str, _ctx: &TabAddMenuContext) {}

    fn customize_drag_hud(
        &self,
        _ctx: &DragHudCustomizeContext,
        default_spec: DragFeedbackHudSpec,
    ) -> DragFeedbackHudSpec {
        default_spec
    }

    fn can_organize_tabs(&self) -> bool {
        false
    }

    fn organize_tabs(&mut self, _group_id: WorkspaceNodeId, _workspace: &mut Workspace) -> bool {
        false
    }

    fn window_title(&self, active_content: Option<ContentId>) -> String {
        active_content
            .map(|cid| self.tab_meta(cid).title)
            .unwrap_or_else(|| "Workspace".to_owned())
    }
}

pub struct DelegateCloseHook<'a, D: WorkspaceDelegate> {
    delegate: &'a mut D,
}

impl<'a, D: WorkspaceDelegate> DelegateCloseHook<'a, D> {
    pub fn new(delegate: &'a mut D) -> Self {
        Self { delegate }
    }
}

impl<D: WorkspaceDelegate> BeforeCloseHook for DelegateCloseHook<'_, D> {
    fn before_close(&mut self, ctx: &BeforeCloseContext) -> CloseDecision {
        self.delegate.before_close(ctx)
    }
}

pub struct DelegateCloneProvider<'a, D: WorkspaceDelegate> {
    delegate: &'a mut D,
    fallback_next_id: u64,
}

impl<'a, D: WorkspaceDelegate> DelegateCloneProvider<'a, D> {
    pub fn new(delegate: &'a mut D, fallback_start_id: u64) -> Self {
        Self {
            delegate,
            fallback_next_id: fallback_start_id.max(1),
        }
    }
}

impl<D: WorkspaceDelegate> CloneProvider for DelegateCloneProvider<'_, D> {
    fn is_singleton(&self, content_id: ContentId) -> bool {
        self.delegate.is_singleton(content_id) || !self.delegate.can_clone(content_id)
    }

    fn clone_content(&mut self, content_id: ContentId) -> ContentId {
        if let Some(cloned) = self.delegate.clone_content(content_id) {
            return cloned;
        }
        let id = ContentId::new(self.fallback_next_id);
        self.fallback_next_id = self.fallback_next_id.saturating_add(1);
        id
    }
}
