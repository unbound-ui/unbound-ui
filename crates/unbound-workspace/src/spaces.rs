use std::collections::{BTreeMap, VecDeque};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::WorkspaceError;
use crate::history::{ClosedTabHistory, PersistedClosedHistory};
use crate::id::{ContentId, IdGenerator, NodeId, SlotId, WindowId};
use crate::policy::{
    DEFAULT_VERTICAL_STRIP_WIDTH_DP, MAX_VERTICAL_STRIP_WIDTH_DP, MIN_VERTICAL_STRIP_WIDTH_DP,
    WorkspacePolicy,
};
use crate::tree::{
    LayoutNode, TabGroupColor, TabGroupNode, TabSlot, TabSlotKind, normalize_tree, validate_tree,
};
use crate::workspace::WindowLayout;

pub const WORKSPACE_SPACES_SCHEMA_VERSION: u32 = 1;

pub const DEFAULT_WORKSPACE_SPACE_NAME: &str = "Default Window";

pub const DEFAULT_WARM_SUSPENDED_LRU_CAPACITY: usize = 3;

pub type Workspace = WorkspaceSpace;

pub type WorkspaceId = WorkspaceSpaceId;

pub type WorkspaceIcon = WorkspaceSpaceIcon;

pub type WorkspaceManager = WorkspaceSpaceManager;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WorkspaceSpaceId(pub u64);

impl WorkspaceSpaceId {
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl fmt::Display for WorkspaceSpaceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "space-{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum WorkspaceSpaceIcon {
    #[default]
    Default,
    Folder,
    Code,
    Globe,
    Sparkles,
    Layers,
    Bookmark,
}

impl WorkspaceSpaceIcon {
    #[must_use]
    pub const fn presets() -> [Self; 7] {
        [
            Self::Default,
            Self::Folder,
            Self::Code,
            Self::Globe,
            Self::Sparkles,
            Self::Layers,
            Self::Bookmark,
        ]
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Folder => "Folder",
            Self::Code => "Code",
            Self::Globe => "Globe",
            Self::Sparkles => "Sparkles",
            Self::Layers => "Layers",
            Self::Bookmark => "Bookmark",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceSpace {
    pub id: WorkspaceSpaceId,
    pub name: String,
    pub icon: WorkspaceSpaceIcon,
    pub accent_color: TabGroupColor,
    pub is_default: bool,
    pub layout_tree: LayoutNode,
    pub focused_group_id: NodeId,
    pub zoomed_group_id: Option<NodeId>,
    pub vertical_tabs: bool,
    pub vertical_strip_pinned: bool,
    pub vertical_strip_width_dp: f32,
    pub closed_history: PersistedClosedHistory,
    pub content_snapshots: BTreeMap<SlotId, String>,
}

impl WorkspaceSpace {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn from_workspace(
        id: WorkspaceSpaceId,
        name: impl Into<String>,
        icon: WorkspaceSpaceIcon,
        accent_color: TabGroupColor,
        is_default: bool,
        workspace: &WindowLayout,
        closed_history: &ClosedTabHistory,
        content_snapshots: BTreeMap<SlotId, String>,
    ) -> Self {
        let policy = workspace.policy();
        Self {
            id,
            name: name.into(),
            icon,
            accent_color,
            is_default,
            layout_tree: workspace.root().clone(),
            focused_group_id: workspace.focused_group_id(),
            zoomed_group_id: workspace.zoomed_group_id(),
            vertical_tabs: policy.vertical_tabs,
            vertical_strip_pinned: policy.vertical_strip_pinned,
            vertical_strip_width_dp: clamp_vertical_width(policy.vertical_strip_width_dp),
            closed_history: closed_history.to_persisted_snapshot(),
            content_snapshots,
        }
    }

    #[must_use]
    pub fn tab_count(&self) -> usize {
        count_layout_tabs(&self.layout_tree)
    }

    pub fn capture_from_workspace(
        &mut self,
        workspace: &WindowLayout,
        closed_history: &ClosedTabHistory,
        content_snapshots: BTreeMap<SlotId, String>,
    ) {
        let policy = workspace.policy();
        self.layout_tree = workspace.root().clone();
        self.focused_group_id = workspace.focused_group_id();
        self.zoomed_group_id = workspace.zoomed_group_id();
        self.vertical_tabs = policy.vertical_tabs;
        self.vertical_strip_pinned = policy.vertical_strip_pinned;
        self.vertical_strip_width_dp = clamp_vertical_width(policy.vertical_strip_width_dp);
        self.closed_history = closed_history.to_persisted_snapshot();
        self.content_snapshots = content_snapshots;
    }

    pub fn restore_runtime(
        &self,
        window_id: WindowId,
        is_main_window: bool,
        base_policy: &WorkspacePolicy,
    ) -> Result<(WindowLayout, ClosedTabHistory, BTreeMap<SlotId, String>), WorkspaceSpaceError>
    {
        let mut policy = base_policy.clone();
        policy.vertical_tabs = self.vertical_tabs;
        policy.vertical_strip_pinned = self.vertical_strip_pinned;
        policy.vertical_strip_width_dp = clamp_vertical_width(self.vertical_strip_width_dp);

        let mut workspace = WindowLayout::from_tree(
            window_id,
            is_main_window,
            self.layout_tree.clone(),
            policy.clone(),
        )
        .map_err(WorkspaceSpaceError::InvalidLayout)?;

        if let Some(zoomed_id) = self.zoomed_group_id {
            if workspace.focus_group(zoomed_id).is_ok() {
                let _ = workspace.toggle_zoom(Some(zoomed_id));
            }
        }
        let _ = workspace.focus_group(self.focused_group_id);

        let closed_history = ClosedTabHistory::from_persisted_snapshot(
            &self.closed_history,
            policy.closed_history_limit,
        );
        Ok((workspace, closed_history, self.content_snapshots.clone()))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum WorkspaceSpaceError {
    SpaceNotFound(WorkspaceSpaceId),
    CannotDeleteDefaultSpace(WorkspaceSpaceId),
    EmptySpaceName,
    SpaceAlreadyOpenInWindow {
        space_id: WorkspaceSpaceId,
        window_id: WindowId,
    },
    UnsupportedSchemaVersion {
        found: u32,
        supported: u32,
    },
    DefaultSpaceEmpty,
    MissingDefaultSpace,
    InvalidLayout(WorkspaceError),
}

impl fmt::Display for WorkspaceSpaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SpaceNotFound(id) => write!(f, "workspace space {id} not found"),
            Self::CannotDeleteDefaultSpace(id) => {
                write!(f, "default workspace space {id} cannot be deleted")
            }
            Self::EmptySpaceName => write!(f, "workspace space name cannot be empty"),
            Self::SpaceAlreadyOpenInWindow {
                space_id,
                window_id,
            } => {
                write!(
                    f,
                    "workspace space {space_id} is already open in {window_id}"
                )
            }
            Self::UnsupportedSchemaVersion { found, supported } => {
                write!(
                    f,
                    "unsupported workspace spaces schema version {found}, expected {supported}"
                )
            }
            Self::DefaultSpaceEmpty => {
                write!(
                    f,
                    "default workspace space has no valid pages left after tolerant recovery"
                )
            }
            Self::MissingDefaultSpace => {
                write!(
                    f,
                    "workspace spaces snapshot does not contain a default space"
                )
            }
            Self::InvalidLayout(err) => write!(f, "workspace space layout invalid: {err}"),
        }
    }
}

impl std::error::Error for WorkspaceSpaceError {}

#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum SwitchSpaceInPlaceOutcome {
    Switched {
        space_id: WorkspaceSpaceId,
        workspace: WindowLayout,
        closed_history: ClosedTabHistory,
        content_snapshots: BTreeMap<SlotId, String>,
    },
    FocusExistingWindow(WindowId),
}

#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum OpenSpaceInNewWindowOutcome {
    Opened {
        space_id: WorkspaceSpaceId,
        workspace: WindowLayout,
        closed_history: ClosedTabHistory,
        content_snapshots: BTreeMap<SlotId, String>,
    },
    FocusExistingWindow(WindowId),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedCorruptedSpacePage {
    pub space_id: WorkspaceSpaceId,
    pub slot_id: SlotId,
    pub content_id: ContentId,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceSpacesSnapshot {
    pub schema_version: u32,
    pub active_space_id: Option<WorkspaceSpaceId>,
    pub spaces: Vec<WorkspaceSpace>,
    pub next_space_id: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RestoredWorkspaceSpaces {
    pub manager: WorkspaceSpaceManager,
    pub active_space_id: WorkspaceSpaceId,
    pub skipped_pages: Vec<SkippedCorruptedSpacePage>,
    pub dropped_spaces: Vec<WorkspaceSpaceId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkspaceHibernationState {
    Active(WindowId),
    WarmSuspended,
    ColdSnapshot,
}

impl WorkspaceHibernationState {
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Active(_))
    }

    #[must_use]
    pub const fn is_warm_suspended(self) -> bool {
        matches!(self, Self::WarmSuspended)
    }

    #[must_use]
    pub const fn is_cold_snapshot(self) -> bool {
        matches!(self, Self::ColdSnapshot)
    }

    #[must_use]
    pub const fn active_window(self) -> Option<WindowId> {
        match self {
            Self::Active(window_id) => Some(window_id),
            Self::WarmSuspended | Self::ColdSnapshot => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorkspaceLifecycleTransition {
    Suspended {
        space_id: WorkspaceSpaceId,
        previous_window_id: WindowId,
    },
    EvictedToColdSnapshot {
        space_id: WorkspaceSpaceId,
    },
    WarmResumed {
        space_id: WorkspaceSpaceId,
        window_id: WindowId,
    },
    ColdHydrated {
        space_id: WorkspaceSpaceId,
        window_id: WindowId,
    },
}

#[derive(Debug, Clone, PartialEq)]
struct WarmSuspendedRuntime {
    layout: WindowLayout,
    closed_history: ClosedTabHistory,
    content_snapshots: BTreeMap<SlotId, String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkspaceSpaceManager {
    spaces: Vec<WorkspaceSpace>,
    active_window_by_space: BTreeMap<WorkspaceSpaceId, WindowId>,
    warm_suspended: BTreeMap<WorkspaceSpaceId, WarmSuspendedRuntime>,
    warm_lru_order: VecDeque<WorkspaceSpaceId>,
    warm_lru_capacity: usize,
    pending_transitions: Vec<WorkspaceLifecycleTransition>,
    next_space_id: u64,
}

impl WorkspaceSpaceManager {
    #[must_use]
    pub fn new(initial_window_id: WindowId, initial_workspace: &WindowLayout) -> Self {
        let default_id = WorkspaceSpaceId::new(1);
        let default_space = WorkspaceSpace::from_workspace(
            default_id,
            DEFAULT_WORKSPACE_SPACE_NAME,
            WorkspaceSpaceIcon::Default,
            TabGroupColor::Blue,
            true,
            initial_workspace,
            &ClosedTabHistory::new(initial_workspace.policy().closed_history_limit),
            BTreeMap::new(),
        );
        let mut active_window_by_space = BTreeMap::new();
        active_window_by_space.insert(default_id, initial_window_id);
        Self {
            spaces: vec![default_space],
            active_window_by_space,
            warm_suspended: BTreeMap::new(),
            warm_lru_order: VecDeque::new(),
            warm_lru_capacity: DEFAULT_WARM_SUSPENDED_LRU_CAPACITY,
            pending_transitions: Vec::new(),
            next_space_id: 2,
        }
    }

    #[must_use]
    pub fn default_space_id(&self) -> WorkspaceSpaceId {
        self.spaces
            .iter()
            .find(|space| space.is_default)
            .map_or(WorkspaceSpaceId::new(1), |space| space.id)
    }

    #[must_use]
    pub fn spaces(&self) -> &[WorkspaceSpace] {
        &self.spaces
    }

    #[must_use]
    pub fn space(&self, id: WorkspaceSpaceId) -> Option<&WorkspaceSpace> {
        self.spaces.iter().find(|space| space.id == id)
    }

    pub fn space_mut(&mut self, id: WorkspaceSpaceId) -> Option<&mut WorkspaceSpace> {
        self.spaces.iter_mut().find(|space| space.id == id)
    }

    #[must_use]
    pub const fn active_window_by_space(&self) -> &BTreeMap<WorkspaceSpaceId, WindowId> {
        &self.active_window_by_space
    }

    #[must_use]
    pub fn active_window_for_space(&self, id: WorkspaceSpaceId) -> Option<WindowId> {
        self.active_window_by_space.get(&id).copied()
    }

    #[must_use]
    pub fn space_for_window(&self, window_id: WindowId) -> Option<WorkspaceSpaceId> {
        self.active_window_by_space
            .iter()
            .find_map(|(&space_id, &win_id)| (win_id == window_id).then_some(space_id))
    }

    #[must_use]
    pub fn hibernation_state(&self, id: WorkspaceSpaceId) -> Option<WorkspaceHibernationState> {
        self.space(id)?;
        if let Some(&window_id) = self.active_window_by_space.get(&id) {
            return Some(WorkspaceHibernationState::Active(window_id));
        }
        if self.warm_suspended.contains_key(&id) {
            return Some(WorkspaceHibernationState::WarmSuspended);
        }
        Some(WorkspaceHibernationState::ColdSnapshot)
    }

    #[must_use]
    pub const fn warm_lru_capacity(&self) -> usize {
        self.warm_lru_capacity
    }

    pub fn set_warm_lru_capacity(&mut self, capacity: usize) {
        self.warm_lru_capacity = capacity;
        self.evict_warm_overflow();
    }

    #[must_use]
    pub fn warm_suspended_count(&self) -> usize {
        self.warm_suspended.len()
    }

    #[must_use]
    pub fn warm_suspended_lru_order(&self) -> Vec<WorkspaceSpaceId> {
        self.warm_lru_order.iter().copied().collect()
    }

    #[must_use]
    pub fn lifecycle_transitions(&self) -> &[WorkspaceLifecycleTransition] {
        &self.pending_transitions
    }

    pub fn drain_lifecycle_transitions(&mut self) -> Vec<WorkspaceLifecycleTransition> {
        std::mem::take(&mut self.pending_transitions)
    }

    fn remove_warm_entry(&mut self, space_id: WorkspaceSpaceId) -> Option<WarmSuspendedRuntime> {
        self.warm_lru_order.retain(|&id| id != space_id);
        self.warm_suspended.remove(&space_id)
    }

    fn evict_warm_overflow(&mut self) {
        while self.warm_lru_order.len() > self.warm_lru_capacity {
            if let Some(evicted_id) = self.warm_lru_order.pop_front() {
                self.warm_suspended.remove(&evicted_id);
                self.pending_transitions.push(
                    WorkspaceLifecycleTransition::EvictedToColdSnapshot {
                        space_id: evicted_id,
                    },
                );
            }
        }
    }

    fn park_warm_suspended(
        &mut self,
        space_id: WorkspaceSpaceId,
        previous_window_id: WindowId,
        runtime: WarmSuspendedRuntime,
    ) {
        self.pending_transitions
            .push(WorkspaceLifecycleTransition::Suspended {
                space_id,
                previous_window_id,
            });
        self.warm_lru_order.retain(|&id| id != space_id);
        if self.warm_lru_capacity == 0 {
            self.warm_suspended.remove(&space_id);
            self.pending_transitions
                .push(WorkspaceLifecycleTransition::EvictedToColdSnapshot { space_id });
            return;
        }
        self.warm_suspended.insert(space_id, runtime);
        self.warm_lru_order.push_back(space_id);
        self.evict_warm_overflow();
    }

    fn activate_runtime_for_window(
        &mut self,
        target_space_id: WorkspaceSpaceId,
        window_id: WindowId,
        is_main_window: bool,
        base_policy: &WorkspacePolicy,
    ) -> Result<(WindowLayout, ClosedTabHistory, BTreeMap<SlotId, String>), WorkspaceSpaceError>
    {
        if let Some(mut warm) = self.remove_warm_entry(target_space_id) {
            warm.layout.rebind_window(window_id, is_main_window);
            self.pending_transitions
                .push(WorkspaceLifecycleTransition::WarmResumed {
                    space_id: target_space_id,
                    window_id,
                });
            return Ok((warm.layout, warm.closed_history, warm.content_snapshots));
        }

        let target_space = self
            .space(target_space_id)
            .ok_or(WorkspaceSpaceError::SpaceNotFound(target_space_id))?;
        let restored = target_space.restore_runtime(window_id, is_main_window, base_policy)?;
        self.pending_transitions
            .push(WorkspaceLifecycleTransition::ColdHydrated {
                space_id: target_space_id,
                window_id,
            });
        Ok(restored)
    }

    pub fn create_space(
        &mut self,
        name: impl Into<String>,
        icon: WorkspaceSpaceIcon,
        accent_color: TabGroupColor,
        layout_tree: LayoutNode,
        policy: &WorkspacePolicy,
    ) -> Result<WorkspaceSpaceId, WorkspaceSpaceError> {
        let trimmed = name.into().trim().to_owned();
        if trimmed.is_empty() {
            return Err(WorkspaceSpaceError::EmptySpaceName);
        }
        let normalized = normalize_tree(layout_tree, policy).ok_or(
            WorkspaceSpaceError::InvalidLayout(WorkspaceError::EmptyRoot),
        )?;
        validate_tree(&normalized, policy).map_err(WorkspaceSpaceError::InvalidLayout)?;
        let focused_group_id =
            normalized
                .first_group_id()
                .ok_or(WorkspaceSpaceError::InvalidLayout(
                    WorkspaceError::EmptyRoot,
                ))?;

        let id = WorkspaceSpaceId::new(self.next_space_id);
        self.next_space_id = self.next_space_id.saturating_add(1);
        self.spaces.push(WorkspaceSpace {
            id,
            name: trimmed,
            icon,
            accent_color,
            is_default: false,
            layout_tree: normalized,
            focused_group_id,
            zoomed_group_id: None,
            vertical_tabs: policy.vertical_tabs,
            vertical_strip_pinned: policy.vertical_strip_pinned,
            vertical_strip_width_dp: clamp_vertical_width(policy.vertical_strip_width_dp),
            closed_history: PersistedClosedHistory {
                entries: Vec::new(),
            },
            content_snapshots: BTreeMap::new(),
        });
        Ok(id)
    }

    pub fn create_space_with_default_tab(
        &mut self,
        name: impl Into<String>,
        icon: WorkspaceSpaceIcon,
        accent_color: TabGroupColor,
        default_content_id: ContentId,
        policy: &WorkspacePolicy,
    ) -> Result<WorkspaceSpaceId, WorkspaceSpaceError> {
        let mut ids = IdGenerator::new();
        let group_id = ids.next_node_id();
        let slot_id = ids.next_slot_id();
        let root = LayoutNode::TabGroup(TabGroupNode {
            id: group_id,
            slots: vec![TabSlot {
                id: slot_id,
                pinned: false,
                custom_title: None,
                color_group_id: None,
                kind: TabSlotKind::Page(default_content_id),
            }],
            active_slot: Some(slot_id),
            color_groups: Vec::new(),
        });
        self.create_space(name, icon, accent_color, root, policy)
    }

    pub fn rename_space(
        &mut self,
        id: WorkspaceSpaceId,
        new_name: impl Into<String>,
    ) -> Result<(), WorkspaceSpaceError> {
        let trimmed = new_name.into().trim().to_owned();
        if trimmed.is_empty() {
            return Err(WorkspaceSpaceError::EmptySpaceName);
        }
        let space = self
            .space_mut(id)
            .ok_or(WorkspaceSpaceError::SpaceNotFound(id))?;
        space.name = trimmed;
        Ok(())
    }

    pub fn recolor_space(
        &mut self,
        id: WorkspaceSpaceId,
        accent_color: TabGroupColor,
    ) -> Result<(), WorkspaceSpaceError> {
        let space = self
            .space_mut(id)
            .ok_or(WorkspaceSpaceError::SpaceNotFound(id))?;
        space.accent_color = accent_color;
        Ok(())
    }

    pub fn set_space_icon(
        &mut self,
        id: WorkspaceSpaceId,
        icon: WorkspaceSpaceIcon,
    ) -> Result<(), WorkspaceSpaceError> {
        let space = self
            .space_mut(id)
            .ok_or(WorkspaceSpaceError::SpaceNotFound(id))?;
        space.icon = icon;
        Ok(())
    }

    pub fn delete_space(
        &mut self,
        id: WorkspaceSpaceId,
    ) -> Result<WorkspaceSpace, WorkspaceSpaceError> {
        let pos = self
            .spaces
            .iter()
            .position(|space| space.id == id)
            .ok_or(WorkspaceSpaceError::SpaceNotFound(id))?;
        if self.spaces[pos].is_default {
            return Err(WorkspaceSpaceError::CannotDeleteDefaultSpace(id));
        }
        if let Some(&window_id) = self.active_window_by_space.get(&id) {
            return Err(WorkspaceSpaceError::SpaceAlreadyOpenInWindow {
                space_id: id,
                window_id,
            });
        }
        let _ = self.remove_warm_entry(id);
        Ok(self.spaces.remove(pos))
    }

    pub fn bind_window_to_space(
        &mut self,
        window_id: WindowId,
        space_id: WorkspaceSpaceId,
    ) -> Result<(), WorkspaceSpaceError> {
        if self.space(space_id).is_none() {
            return Err(WorkspaceSpaceError::SpaceNotFound(space_id));
        }
        if let Some(&existing) = self.active_window_by_space.get(&space_id)
            && existing != window_id
        {
            return Err(WorkspaceSpaceError::SpaceAlreadyOpenInWindow {
                space_id,
                window_id: existing,
            });
        }
        if let Some(prev_space) = self.space_for_window(window_id) {
            self.active_window_by_space.remove(&prev_space);
        }
        let _ = self.remove_warm_entry(space_id);
        self.active_window_by_space.insert(space_id, window_id);
        Ok(())
    }

    pub fn unbind_window(&mut self, window_id: WindowId) -> Option<WorkspaceSpaceId> {
        let space_id = self.space_for_window(window_id)?;
        self.active_window_by_space.remove(&space_id);
        Some(space_id)
    }

    pub fn suspend_window_space(
        &mut self,
        workspace: &WindowLayout,
        closed_history: &ClosedTabHistory,
        content_snapshots: BTreeMap<SlotId, String>,
    ) -> Result<WorkspaceSpaceId, WorkspaceSpaceError> {
        let window_id = workspace.window_id();
        let space_id = self
            .space_for_window(window_id)
            .unwrap_or_else(|| self.default_space_id());
        let space = self
            .space_mut(space_id)
            .ok_or(WorkspaceSpaceError::SpaceNotFound(space_id))?;
        space.capture_from_workspace(workspace, closed_history, content_snapshots.clone());
        self.active_window_by_space.remove(&space_id);
        self.park_warm_suspended(
            space_id,
            window_id,
            WarmSuspendedRuntime {
                layout: workspace.clone(),
                closed_history: closed_history.clone(),
                content_snapshots,
            },
        );
        Ok(space_id)
    }

    pub fn save_active_space_snapshot(
        &mut self,
        workspace: &WindowLayout,
        closed_history: &ClosedTabHistory,
        content_snapshots: BTreeMap<SlotId, String>,
    ) -> Result<WorkspaceSpaceId, WorkspaceSpaceError> {
        let space_id = self
            .space_for_window(workspace.window_id())
            .unwrap_or_else(|| self.default_space_id());
        let space = self
            .space_mut(space_id)
            .ok_or(WorkspaceSpaceError::SpaceNotFound(space_id))?;
        space.capture_from_workspace(workspace, closed_history, content_snapshots);
        Ok(space_id)
    }

    pub fn switch_space_in_place(
        &mut self,
        current_workspace: &WindowLayout,
        current_closed_history: &ClosedTabHistory,
        current_content_snapshots: BTreeMap<SlotId, String>,
        target_space_id: WorkspaceSpaceId,
    ) -> Result<SwitchSpaceInPlaceOutcome, WorkspaceSpaceError> {
        if self.space(target_space_id).is_none() {
            return Err(WorkspaceSpaceError::SpaceNotFound(target_space_id));
        }

        let current_window_id = current_workspace.window_id();
        if let Some(&existing_window) = self.active_window_by_space.get(&target_space_id)
            && existing_window != current_window_id
        {
            return Ok(SwitchSpaceInPlaceOutcome::FocusExistingWindow(
                existing_window,
            ));
        }

        let current_space_id = self.space_for_window(current_window_id);
        if let Some(prev_space_id) = current_space_id {
            if let Some(current_space) = self.space_mut(prev_space_id) {
                current_space.capture_from_workspace(
                    current_workspace,
                    current_closed_history,
                    current_content_snapshots.clone(),
                );
            }
            if prev_space_id == target_space_id {
                return Ok(SwitchSpaceInPlaceOutcome::Switched {
                    space_id: target_space_id,
                    workspace: current_workspace.clone(),
                    closed_history: current_closed_history.clone(),
                    content_snapshots: current_content_snapshots,
                });
            }
            self.active_window_by_space.remove(&prev_space_id);
            self.park_warm_suspended(
                prev_space_id,
                current_window_id,
                WarmSuspendedRuntime {
                    layout: current_workspace.clone(),
                    closed_history: current_closed_history.clone(),
                    content_snapshots: current_content_snapshots,
                },
            );
        }

        self.active_window_by_space
            .insert(target_space_id, current_window_id);

        let is_main = current_workspace.is_main_window();
        let base_policy = current_workspace.policy().clone();
        let (workspace, closed_history, content_snapshots) = self.activate_runtime_for_window(
            target_space_id,
            current_window_id,
            is_main,
            &base_policy,
        )?;

        Ok(SwitchSpaceInPlaceOutcome::Switched {
            space_id: target_space_id,
            workspace,
            closed_history,
            content_snapshots,
        })
    }

    pub fn switch_space_in_place_with_hook<F>(
        &mut self,
        current_workspace: &WindowLayout,
        current_closed_history: &ClosedTabHistory,
        current_content_snapshots: BTreeMap<SlotId, String>,
        target_space_id: WorkspaceSpaceId,
        mut on_transition: F,
    ) -> Result<SwitchSpaceInPlaceOutcome, WorkspaceSpaceError>
    where
        F: FnMut(WorkspaceLifecycleTransition),
    {
        let start_idx = self.pending_transitions.len();
        let outcome = self.switch_space_in_place(
            current_workspace,
            current_closed_history,
            current_content_snapshots,
            target_space_id,
        )?;
        for transition in self.pending_transitions.drain(start_idx..) {
            on_transition(transition);
        }
        Ok(outcome)
    }

    pub fn open_space_in_new_window(
        &mut self,
        target_space_id: WorkspaceSpaceId,
        new_window_id: WindowId,
        base_policy: &WorkspacePolicy,
    ) -> Result<OpenSpaceInNewWindowOutcome, WorkspaceSpaceError> {
        if self.space(target_space_id).is_none() {
            return Err(WorkspaceSpaceError::SpaceNotFound(target_space_id));
        }
        if let Some(&existing_window) = self.active_window_by_space.get(&target_space_id) {
            return Ok(OpenSpaceInNewWindowOutcome::FocusExistingWindow(
                existing_window,
            ));
        }

        self.active_window_by_space
            .insert(target_space_id, new_window_id);
        let (workspace, closed_history, content_snapshots) =
            self.activate_runtime_for_window(target_space_id, new_window_id, false, base_policy)?;

        Ok(OpenSpaceInNewWindowOutcome::Opened {
            space_id: target_space_id,
            workspace,
            closed_history,
            content_snapshots,
        })
    }

    pub fn open_space_in_new_window_with_hook<F>(
        &mut self,
        target_space_id: WorkspaceSpaceId,
        new_window_id: WindowId,
        base_policy: &WorkspacePolicy,
        mut on_transition: F,
    ) -> Result<OpenSpaceInNewWindowOutcome, WorkspaceSpaceError>
    where
        F: FnMut(WorkspaceLifecycleTransition),
    {
        let start_idx = self.pending_transitions.len();
        let outcome = self.open_space_in_new_window(target_space_id, new_window_id, base_policy)?;
        for transition in self.pending_transitions.drain(start_idx..) {
            on_transition(transition);
        }
        Ok(outcome)
    }

    #[must_use]
    pub fn to_snapshot(
        &self,
        active_space_id: Option<WorkspaceSpaceId>,
    ) -> WorkspaceSpacesSnapshot {
        WorkspaceSpacesSnapshot {
            schema_version: WORKSPACE_SPACES_SCHEMA_VERSION,
            active_space_id: active_space_id.or_else(|| Some(self.default_space_id())),
            spaces: self.spaces.clone(),
            next_space_id: self.next_space_id,
        }
    }

    pub fn from_snapshot_tolerant<F>(
        snapshot: &WorkspaceSpacesSnapshot,
        active_window_id: WindowId,
        policy: &WorkspacePolicy,
        mut validate_payload: F,
    ) -> Result<RestoredWorkspaceSpaces, WorkspaceSpaceError>
    where
        F: FnMut(WorkspaceSpaceId, SlotId, ContentId, Option<&str>) -> Result<(), String>,
    {
        if snapshot.schema_version != WORKSPACE_SPACES_SCHEMA_VERSION {
            return Err(WorkspaceSpaceError::UnsupportedSchemaVersion {
                found: snapshot.schema_version,
                supported: WORKSPACE_SPACES_SCHEMA_VERSION,
            });
        }

        let mut skipped_pages = Vec::new();
        let mut dropped_spaces = Vec::new();
        let mut restored_spaces = Vec::with_capacity(snapshot.spaces.len());

        for space in &snapshot.spaces {
            let mut should_remove = |slot_id: SlotId, content_id: ContentId| -> bool {
                let payload = space.content_snapshots.get(&slot_id).map(String::as_str);
                match validate_payload(space.id, slot_id, content_id, payload) {
                    Ok(()) => false,
                    Err(reason) => {
                        skipped_pages.push(SkippedCorruptedSpacePage {
                            space_id: space.id,
                            slot_id,
                            content_id,
                            reason,
                        });
                        true
                    }
                }
            };

            let pruned = prune_space_slots(space.layout_tree.clone(), &mut should_remove);
            let normalized = pruned.and_then(|tree| normalize_tree(tree, policy));
            let Some(root) = normalized else {
                if space.is_default {
                    return Err(WorkspaceSpaceError::DefaultSpaceEmpty);
                }
                dropped_spaces.push(space.id);
                continue;
            };

            validate_tree(&root, policy).map_err(WorkspaceSpaceError::InvalidLayout)?;

            let mut kept_snapshots = BTreeMap::new();
            collect_kept_slot_snapshots(&root, &space.content_snapshots, &mut kept_snapshots);

            let focused_group_id = if root.find_group(space.focused_group_id).is_some() {
                space.focused_group_id
            } else {
                root.first_group_id()
                    .ok_or(WorkspaceSpaceError::DefaultSpaceEmpty)?
            };
            let zoomed_group_id = space
                .zoomed_group_id
                .filter(|&gid| root.find_group(gid).is_some());

            restored_spaces.push(WorkspaceSpace {
                id: space.id,
                name: space.name.clone(),
                icon: space.icon,
                accent_color: space.accent_color,
                is_default: space.is_default,
                layout_tree: root,
                focused_group_id,
                zoomed_group_id,
                vertical_tabs: space.vertical_tabs,
                vertical_strip_pinned: space.vertical_strip_pinned,
                vertical_strip_width_dp: clamp_vertical_width(space.vertical_strip_width_dp),
                closed_history: space.closed_history.clone(),
                content_snapshots: kept_snapshots,
            });
        }

        let default_space_id = restored_spaces
            .iter()
            .find(|space| space.is_default)
            .map(|space| space.id)
            .ok_or(WorkspaceSpaceError::MissingDefaultSpace)?;

        let active_space_id = snapshot
            .active_space_id
            .filter(|id| restored_spaces.iter().any(|space| space.id == *id))
            .unwrap_or(default_space_id);

        let max_id = restored_spaces
            .iter()
            .map(|space| space.id.raw())
            .max()
            .unwrap_or(1);
        let next_space_id = snapshot.next_space_id.max(max_id.saturating_add(1));

        let mut active_window_by_space = BTreeMap::new();
        active_window_by_space.insert(active_space_id, active_window_id);

        Ok(RestoredWorkspaceSpaces {
            manager: Self {
                spaces: restored_spaces,
                active_window_by_space,
                warm_suspended: BTreeMap::new(),
                warm_lru_order: VecDeque::new(),
                warm_lru_capacity: DEFAULT_WARM_SUSPENDED_LRU_CAPACITY,
                pending_transitions: Vec::new(),
                next_space_id,
            },
            active_space_id,
            skipped_pages,
            dropped_spaces,
        })
    }
}

fn clamp_vertical_width(width_dp: f32) -> f32 {
    if width_dp.is_finite() {
        width_dp.clamp(MIN_VERTICAL_STRIP_WIDTH_DP, MAX_VERTICAL_STRIP_WIDTH_DP)
    } else {
        DEFAULT_VERTICAL_STRIP_WIDTH_DP
    }
}

fn count_layout_tabs(node: &LayoutNode) -> usize {
    match node {
        LayoutNode::TabGroup(group) => group
            .slots
            .iter()
            .map(|slot| match &slot.kind {
                TabSlotKind::Page(_) => 1,
                TabSlotKind::Nested(sub) => count_layout_tabs(sub),
            })
            .sum(),
        LayoutNode::Split(split) => split.children.iter().map(count_layout_tabs).sum(),
    }
}

fn collect_kept_slot_snapshots(
    node: &LayoutNode,
    source: &BTreeMap<SlotId, String>,
    dest: &mut BTreeMap<SlotId, String>,
) {
    match node {
        LayoutNode::TabGroup(group) => {
            for slot in &group.slots {
                if let Some(payload) = source.get(&slot.id) {
                    dest.insert(slot.id, payload.clone());
                }
                if let TabSlotKind::Nested(sub) = &slot.kind {
                    collect_kept_slot_snapshots(sub, source, dest);
                }
            }
        }
        LayoutNode::Split(split) => {
            for child in &split.children {
                collect_kept_slot_snapshots(child, source, dest);
            }
        }
    }
}

fn prune_space_slots(
    node: LayoutNode,
    should_remove: &mut impl FnMut(SlotId, ContentId) -> bool,
) -> Option<LayoutNode> {
    match node {
        LayoutNode::TabGroup(mut group) => {
            let mut kept_slots = Vec::with_capacity(group.slots.len());
            for slot in group.slots.drain(..) {
                match slot.kind {
                    TabSlotKind::Page(cid) => {
                        if !should_remove(slot.id, cid) {
                            kept_slots.push(slot);
                        }
                    }
                    TabSlotKind::Nested(sub) => {
                        if let Some(pruned_sub) = prune_space_slots(*sub, should_remove) {
                            kept_slots.push(TabSlot {
                                id: slot.id,
                                pinned: slot.pinned,
                                custom_title: slot.custom_title,
                                color_group_id: slot.color_group_id,
                                kind: TabSlotKind::Nested(Box::new(pruned_sub)),
                            });
                        }
                    }
                }
            }

            if kept_slots.is_empty() {
                return None;
            }

            group.slots = kept_slots;
            let active_valid = group
                .active_slot
                .is_some_and(|sid| group.slots.iter().any(|s| s.id == sid));
            if !active_valid {
                group.active_slot = group.slots.first().map(|s| s.id);
            }
            Some(LayoutNode::TabGroup(group))
        }
        LayoutNode::Split(mut split) => {
            let mut kept_children = Vec::with_capacity(split.children.len());
            let mut kept_weights = Vec::with_capacity(split.weights.len());
            for (child, weight) in split
                .children
                .into_iter()
                .zip(split.weights.into_iter().chain(std::iter::repeat(1.0)))
            {
                if let Some(pruned_child) = prune_space_slots(child, should_remove) {
                    kept_children.push(pruned_child);
                    kept_weights.push(weight);
                }
            }
            if kept_children.is_empty() {
                return None;
            }
            split.children = kept_children;
            split.weights = kept_weights;
            Some(LayoutNode::Split(split))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::AllowAllCloseHook;
    use crate::history::{ClosedEntry, ClosedTabCapturePolicy, ClosedTabPayload};

    fn make_workspace(win_id: u64, content_start: u64, count: usize) -> WindowLayout {
        let mut ws = WindowLayout::new(
            WindowId::new(win_id),
            win_id == 1,
            ContentId::new(content_start),
            WorkspacePolicy::default(),
        );
        let gid = ws.focused_group_id();
        for offset in 1..count {
            let _ = ws.add_tab(gid, ContentId::new(content_start + offset as u64), false);
        }
        ws
    }

    #[test]
    fn default_space_is_initialized_and_cannot_be_deleted() {
        let ws = make_workspace(1, 100, 2);
        let mut mgr = WorkspaceSpaceManager::new(WindowId::new(1), &ws);

        let default_id = mgr.default_space_id();
        let default_space = mgr.space(default_id).expect("default space must exist");
        assert!(default_space.is_default);
        assert_eq!(default_space.name, DEFAULT_WORKSPACE_SPACE_NAME);
        assert_eq!(default_space.tab_count(), 2);

        let err = mgr
            .delete_space(default_id)
            .expect_err("default space must not be deletable");
        assert_eq!(
            err,
            WorkspaceSpaceError::CannotDeleteDefaultSpace(default_id)
        );
    }

    #[test]
    fn in_place_hot_switch_isolates_closed_history_and_content_snapshots() {
        let mut ws = make_workspace(1, 100, 3);
        let mut history = ClosedTabHistory::new(16);
        let mut mgr = WorkspaceSpaceManager::new(WindowId::new(1), &ws);
        let default_id = mgr.default_space_id();

        let design_id = mgr
            .create_space_with_default_tab(
                "Design System",
                WorkspaceSpaceIcon::Sparkles,
                TabGroupColor::Purple,
                ContentId::new(500),
                &WorkspacePolicy::default(),
            )
            .expect("create design space");

        let gid = ws.focused_group_id();
        let third_slot = ws.root().find_group(gid).expect("group").slots[2].id;
        let _ = ws.close_tab(gid, third_slot, &mut AllowAllCloseHook, || {
            ContentId::new(999)
        });
        let _ = history.push_single_tab(
            ClosedTabPayload {
                content_id: ContentId::new(102),
                title: "Default Closed Tab".to_owned(),
                icon_key: None,
                pinned: false,
                opaque_state: Some("default-state".to_owned()),
                persistable: true,
            },
            crate::history::RestoreAnchor {
                window_id: WindowId::new(1),
                group_id: gid,
                tab_index: 2,
            },
            ClosedTabCapturePolicy::normal(),
            1000,
        );
        assert_eq!(history.len(), 1);

        let mut default_snapshots = BTreeMap::new();
        let first_slot = ws.root().find_group(gid).expect("group").slots[0].id;
        default_snapshots.insert(first_slot, "scroll=42".to_owned());

        let outcome = mgr
            .switch_space_in_place(&ws, &history, default_snapshots.clone(), design_id)
            .expect("switch to design");
        let (design_ws, design_history, design_snaps) = match outcome {
            SwitchSpaceInPlaceOutcome::Switched {
                space_id,
                workspace,
                closed_history,
                content_snapshots,
            } => {
                assert_eq!(space_id, design_id);
                (workspace, closed_history, content_snapshots)
            }
            SwitchSpaceInPlaceOutcome::FocusExistingWindow(win) => {
                panic!("unexpected existing window {win}");
            }
        };
        assert_eq!(design_history.len(), 0);
        assert!(design_snaps.is_empty());
        assert_eq!(design_ws.total_leaf_tab_count(), 1);

        let back = mgr
            .switch_space_in_place(&design_ws, &design_history, BTreeMap::new(), default_id)
            .expect("switch back to default");
        match back {
            SwitchSpaceInPlaceOutcome::Switched {
                space_id,
                workspace,
                closed_history,
                content_snapshots,
            } => {
                assert_eq!(space_id, default_id);
                assert_eq!(workspace.total_leaf_tab_count(), 2);
                assert_eq!(closed_history.len(), 1);
                match &closed_history.entries()[0] {
                    ClosedEntry::SingleTab { payload, .. } => {
                        assert_eq!(payload.title, "Default Closed Tab");
                    }
                    other => panic!("unexpected entry: {other:?}"),
                }
                assert_eq!(
                    content_snapshots.get(&first_slot).map(String::as_str),
                    Some("scroll=42")
                );
            }
            SwitchSpaceInPlaceOutcome::FocusExistingWindow(win) => {
                panic!("unexpected existing window {win}");
            }
        }
    }

    #[test]
    fn single_active_prevents_dual_write_and_returns_existing_window_focus() {
        let ws = make_workspace(1, 100, 1);
        let mut mgr = WorkspaceSpaceManager::new(WindowId::new(1), &ws);

        let research_id = mgr
            .create_space_with_default_tab(
                "Research",
                WorkspaceSpaceIcon::Globe,
                TabGroupColor::Teal,
                ContentId::new(200),
                &WorkspacePolicy::default(),
            )
            .expect("create research space");

        let open_first = mgr
            .open_space_in_new_window(research_id, WindowId::new(2), &WorkspacePolicy::default())
            .expect("open in window 2");
        assert!(matches!(
            open_first,
            OpenSpaceInNewWindowOutcome::Opened { space_id, .. } if space_id == research_id
        ));

        let open_dup = mgr
            .open_space_in_new_window(research_id, WindowId::new(3), &WorkspacePolicy::default())
            .expect("duplicate open must focus existing");
        assert_eq!(
            open_dup,
            OpenSpaceInNewWindowOutcome::FocusExistingWindow(WindowId::new(2))
        );

        let switch_dup = mgr
            .switch_space_in_place(
                &ws,
                &ClosedTabHistory::new(16),
                BTreeMap::new(),
                research_id,
            )
            .expect("switch to already-open space");
        assert_eq!(
            switch_dup,
            SwitchSpaceInPlaceOutcome::FocusExistingWindow(WindowId::new(2))
        );
    }

    #[test]
    fn snapshot_serde_roundtrip_and_tolerant_corrupted_page_recovery() {
        let ws = make_workspace(1, 100, 2);
        let mut mgr = WorkspaceSpaceManager::new(WindowId::new(1), &ws);
        let project_id = mgr
            .create_space_with_default_tab(
                "Corruptible",
                WorkspaceSpaceIcon::Code,
                TabGroupColor::Orange,
                ContentId::new(300),
                &WorkspacePolicy::default(),
            )
            .expect("create space");

        let default_id = mgr.default_space_id();
        let corrupt_slot = {
            let def = mgr.space(default_id).expect("default space");
            match &def.layout_tree {
                LayoutNode::TabGroup(g) => g.slots[1].id,
                LayoutNode::Split(_) => panic!("expected tab group"),
            }
        };
        if let Some(def_mut) = mgr.space_mut(default_id) {
            def_mut
                .content_snapshots
                .insert(corrupt_slot, "CORRUPT".to_owned());
        }

        let snapshot = mgr.to_snapshot(Some(default_id));
        let json = serde_json::to_string(&snapshot).expect("serialize snapshot");
        let decoded: WorkspaceSpacesSnapshot =
            serde_json::from_str(&json).expect("deserialize snapshot");
        assert_eq!(decoded.schema_version, WORKSPACE_SPACES_SCHEMA_VERSION);

        let restored = WorkspaceSpaceManager::from_snapshot_tolerant(
            &decoded,
            WindowId::new(1),
            &WorkspacePolicy::default(),
            |_space_id, _slot_id, _cid, payload| {
                if payload == Some("CORRUPT") {
                    Err("corrupted payload".to_owned())
                } else {
                    Ok(())
                }
            },
        )
        .expect("tolerant restore must succeed");

        assert_eq!(restored.skipped_pages.len(), 1);
        assert_eq!(restored.skipped_pages[0].slot_id, corrupt_slot);
        assert!(restored.dropped_spaces.is_empty());
        assert_eq!(
            restored
                .manager
                .space(default_id)
                .expect("default")
                .tab_count(),
            1
        );
        assert_eq!(
            restored
                .manager
                .space(project_id)
                .expect("project")
                .tab_count(),
            1
        );
    }

    #[test]
    fn domain_rename_aliases_preserve_window_layout_and_workspace_semantics() {
        let legacy_layout: crate::Workspace = make_workspace(1, 10, 2);
        let canonical_layout: WindowLayout = legacy_layout.clone();
        assert_eq!(canonical_layout.total_leaf_tab_count(), 2);

        let mgr: WorkspaceManager = WorkspaceManager::new(WindowId::new(1), &canonical_layout);
        let active_id: WorkspaceId = mgr.default_space_id();
        let active_ws: &Workspace = mgr.space(active_id).expect("default workspace");
        assert_eq!(active_ws.name, DEFAULT_WORKSPACE_SPACE_NAME);
        assert_eq!(
            mgr.hibernation_state(active_id),
            Some(WorkspaceHibernationState::Active(WindowId::new(1)))
        );
    }

    #[test]
    fn three_state_hibernation_enforces_lru_3_eviction_suspend_hook_and_lazy_hydration() {
        let ws = make_workspace(1, 100, 1);
        let mut mgr = WorkspaceManager::new(WindowId::new(1), &ws);
        let policy = WorkspacePolicy::default();
        assert_eq!(mgr.warm_lru_capacity(), DEFAULT_WARM_SUSPENDED_LRU_CAPACITY);
        assert_eq!(mgr.warm_lru_capacity(), 3);

        let s0 = mgr.default_space_id();
        let s1 = mgr
            .create_space_with_default_tab(
                "Alpha",
                WorkspaceIcon::Code,
                TabGroupColor::Blue,
                ContentId::new(201),
                &policy,
            )
            .expect("create s1");
        let s2 = mgr
            .create_space_with_default_tab(
                "Beta",
                WorkspaceIcon::Folder,
                TabGroupColor::Teal,
                ContentId::new(202),
                &policy,
            )
            .expect("create s2");
        let s3 = mgr
            .create_space_with_default_tab(
                "Gamma",
                WorkspaceIcon::Globe,
                TabGroupColor::Green,
                ContentId::new(203),
                &policy,
            )
            .expect("create s3");
        let s4 = mgr
            .create_space_with_default_tab(
                "Delta",
                WorkspaceIcon::Sparkles,
                TabGroupColor::Purple,
                ContentId::new(204),
                &policy,
            )
            .expect("create s4");

        assert_eq!(
            mgr.hibernation_state(s0),
            Some(WorkspaceHibernationState::Active(WindowId::new(1)))
        );
        for &cold_id in &[s1, s2, s3, s4] {
            assert_eq!(
                mgr.hibernation_state(cold_id),
                Some(WorkspaceHibernationState::ColdSnapshot)
            );
        }

        let mut cur_ws = ws;
        let mut cur_hist = ClosedTabHistory::new(16);
        let mut cur_snaps = BTreeMap::new();
        let mut hook_events = Vec::new();

        for target in [s1, s2, s3] {
            let out = mgr
                .switch_space_in_place_with_hook(&cur_ws, &cur_hist, cur_snaps, target, |ev| {
                    hook_events.push(ev);
                })
                .expect("switch");
            match out {
                SwitchSpaceInPlaceOutcome::Switched {
                    workspace,
                    closed_history,
                    content_snapshots,
                    ..
                } => {
                    cur_ws = workspace;
                    cur_hist = closed_history;
                    cur_snaps = content_snapshots;
                }
                SwitchSpaceInPlaceOutcome::FocusExistingWindow(w) => panic!("unexpected {w}"),
            }
        }

        assert_eq!(mgr.warm_suspended_count(), 3);
        assert_eq!(mgr.warm_suspended_lru_order(), vec![s0, s1, s2]);
        assert_eq!(
            mgr.hibernation_state(s3),
            Some(WorkspaceHibernationState::Active(WindowId::new(1)))
        );
        assert_eq!(
            mgr.hibernation_state(s0),
            Some(WorkspaceHibernationState::WarmSuspended)
        );
        assert_eq!(
            hook_events,
            vec![
                WorkspaceLifecycleTransition::Suspended {
                    space_id: s0,
                    previous_window_id: WindowId::new(1),
                },
                WorkspaceLifecycleTransition::ColdHydrated {
                    space_id: s1,
                    window_id: WindowId::new(1),
                },
                WorkspaceLifecycleTransition::Suspended {
                    space_id: s1,
                    previous_window_id: WindowId::new(1),
                },
                WorkspaceLifecycleTransition::ColdHydrated {
                    space_id: s2,
                    window_id: WindowId::new(1),
                },
                WorkspaceLifecycleTransition::Suspended {
                    space_id: s2,
                    previous_window_id: WindowId::new(1),
                },
                WorkspaceLifecycleTransition::ColdHydrated {
                    space_id: s3,
                    window_id: WindowId::new(1),
                },
            ]
        );

        hook_events.clear();
        let out_s4 = mgr
            .switch_space_in_place_with_hook(&cur_ws, &cur_hist, cur_snaps, s4, |ev| {
                hook_events.push(ev);
            })
            .expect("switch to s4");
        match out_s4 {
            SwitchSpaceInPlaceOutcome::Switched {
                workspace,
                closed_history,
                content_snapshots,
                ..
            } => {
                cur_ws = workspace;
                cur_hist = closed_history;
                cur_snaps = content_snapshots;
            }
            SwitchSpaceInPlaceOutcome::FocusExistingWindow(w) => panic!("unexpected {w}"),
        }
        assert_eq!(mgr.warm_suspended_count(), 3);
        assert_eq!(mgr.warm_suspended_lru_order(), vec![s1, s2, s3]);
        assert_eq!(
            mgr.hibernation_state(s0),
            Some(WorkspaceHibernationState::ColdSnapshot)
        );
        assert_eq!(
            hook_events,
            vec![
                WorkspaceLifecycleTransition::Suspended {
                    space_id: s3,
                    previous_window_id: WindowId::new(1),
                },
                WorkspaceLifecycleTransition::EvictedToColdSnapshot { space_id: s0 },
                WorkspaceLifecycleTransition::ColdHydrated {
                    space_id: s4,
                    window_id: WindowId::new(1),
                },
            ]
        );

        hook_events.clear();
        let out_s2 = mgr
            .switch_space_in_place_with_hook(&cur_ws, &cur_hist, cur_snaps, s2, |ev| {
                hook_events.push(ev);
            })
            .expect("warm resume s2");
        match out_s2 {
            SwitchSpaceInPlaceOutcome::Switched {
                workspace,
                closed_history,
                content_snapshots,
                ..
            } => {
                cur_ws = workspace;
                cur_hist = closed_history;
                cur_snaps = content_snapshots;
            }
            SwitchSpaceInPlaceOutcome::FocusExistingWindow(w) => panic!("unexpected {w}"),
        }
        assert_eq!(
            hook_events,
            vec![
                WorkspaceLifecycleTransition::Suspended {
                    space_id: s4,
                    previous_window_id: WindowId::new(1),
                },
                WorkspaceLifecycleTransition::EvictedToColdSnapshot { space_id: s1 },
                WorkspaceLifecycleTransition::WarmResumed {
                    space_id: s2,
                    window_id: WindowId::new(1),
                },
            ]
        );
        assert_eq!(mgr.warm_suspended_lru_order(), vec![s3, s4]);

        hook_events.clear();
        let _ = mgr
            .switch_space_in_place_with_hook(&cur_ws, &cur_hist, cur_snaps, s0, |ev| {
                hook_events.push(ev);
            })
            .expect("cold hydrate s0");
        assert_eq!(
            hook_events,
            vec![
                WorkspaceLifecycleTransition::Suspended {
                    space_id: s2,
                    previous_window_id: WindowId::new(1),
                },
                WorkspaceLifecycleTransition::ColdHydrated {
                    space_id: s0,
                    window_id: WindowId::new(1),
                },
            ]
        );
        assert_eq!(
            mgr.hibernation_state(s0),
            Some(WorkspaceHibernationState::Active(WindowId::new(1)))
        );
    }

    #[test]
    fn suspend_window_space_parks_secondary_window_and_restored_snapshot_starts_cold() {
        let ws = make_workspace(1, 100, 1);
        let mut mgr = WorkspaceManager::new(WindowId::new(1), &ws);
        let policy = WorkspacePolicy::default();
        let s1 = mgr
            .create_space_with_default_tab(
                "Docs",
                WorkspaceIcon::Bookmark,
                TabGroupColor::Orange,
                ContentId::new(301),
                &policy,
            )
            .expect("create docs");

        let opened = mgr
            .open_space_in_new_window(s1, WindowId::new(2), &policy)
            .expect("open in window 2");
        let (ws2, hist2, snaps2) = match opened {
            OpenSpaceInNewWindowOutcome::Opened {
                workspace,
                closed_history,
                content_snapshots,
                ..
            } => (workspace, closed_history, content_snapshots),
            OpenSpaceInNewWindowOutcome::FocusExistingWindow(w) => panic!("unexpected {w}"),
        };
        assert_eq!(
            mgr.hibernation_state(s1),
            Some(WorkspaceHibernationState::Active(WindowId::new(2)))
        );

        let _ = mgr.drain_lifecycle_transitions();
        let suspended_id = mgr
            .suspend_window_space(&ws2, &hist2, snaps2)
            .expect("suspend window 2");
        assert_eq!(suspended_id, s1);
        assert_eq!(mgr.active_window_for_space(s1), None);
        assert_eq!(
            mgr.hibernation_state(s1),
            Some(WorkspaceHibernationState::WarmSuspended)
        );
        assert_eq!(
            mgr.drain_lifecycle_transitions(),
            vec![WorkspaceLifecycleTransition::Suspended {
                space_id: s1,
                previous_window_id: WindowId::new(2),
            }]
        );

        let snapshot = mgr.to_snapshot(Some(mgr.default_space_id()));
        let restored = WorkspaceManager::from_snapshot_tolerant(
            &snapshot,
            WindowId::new(1),
            &policy,
            |_, _, _, _| Ok(()),
        )
        .expect("restore");
        assert_eq!(restored.manager.warm_suspended_count(), 0);
        assert_eq!(
            restored.manager.hibernation_state(s1),
            Some(WorkspaceHibernationState::ColdSnapshot)
        );
    }
}
