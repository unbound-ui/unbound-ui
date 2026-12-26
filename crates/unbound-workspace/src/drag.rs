use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::id::{ColorGroupId, NodeId, SlotId, WindowId};

pub use crate::drag_guard::{
    DEFAULT_GUARD_CHAIN_WINDOW_MS, DEFAULT_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS,
    DEFAULT_GUARD_DESTRUCTIVE_HOLD_MS, DEFAULT_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP,
    DEFAULT_GUARD_DRAG_START_DP, DEFAULT_GUARD_EXTERNAL_MUTATING_DWELL_MS,
    DEFAULT_GUARD_EXTERNAL_REVERSIBLE_DWELL_MS, DEFAULT_GUARD_INTENT_DISTANCE_DP,
    DEFAULT_GUARD_INTENT_MS, DEFAULT_GUARD_MUTATING_CHAIN_DWELL_MS,
    DEFAULT_GUARD_MUTATING_DWELL_MS, DEFAULT_GUARD_ORIGIN_CANCEL_RADIUS_DP,
    DEFAULT_GUARD_REORDER_DRAG_START_DP, DEFAULT_GUARD_REORDER_INTENT_MS,
    DEFAULT_GUARD_REVERSIBLE_CHAIN_DWELL_MS, DEFAULT_GUARD_REVERSIBLE_DWELL_MS,
    DragGuardCancelReason, DragGuardConfig, DragGuardPhase, DragGuardPreset, DragGuardProfile,
    DragGuardSession, DragGuardVisualState, DropCommitGrant, DropCommitVerdict, DropTargetId,
    MIN_GUARD_DESTRUCTIVE_CHAIN_HOLD_MS, MIN_GUARD_DESTRUCTIVE_HOLD_MS,
    MIN_GUARD_DOUBLE_CLICK_EARLY_UNLOCK_DP, MIN_GUARD_DRAG_START_DP, MIN_GUARD_INTENT_DISTANCE_DP,
    MIN_GUARD_INTENT_MS, MIN_GUARD_ORIGIN_CANCEL_RADIUS_DP, MIN_GUARD_TARGET_DWELL_MS,
};

pub const DEFAULT_DRAG_START_THRESHOLD_DP: f64 = 5.0;

pub const DEFAULT_DOUBLE_CLICK_GUARD_MS: u64 = 280;

pub const DEFAULT_HOLD_GATE_INITIAL_MS: u64 = 500;

pub const DEFAULT_HOLD_GATE_CHAIN_WINDOW_MS: u64 = 3500;

pub const DEFAULT_HOLD_GATE_CHAIN_MS: u64 = 120;

pub const DEFAULT_TAB_HOVER_ACTIVATE_MS: u64 = 500;

pub const DEFAULT_SLOW_DRAG_GROUP_DWELL_MS: u64 = 400;

pub const DEFAULT_SLOW_DRAG_EDGE_REORDER_RATIO: f32 = 0.25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ActiveDragKind {
    #[default]
    None,
    DataDrag {
        source_window: Option<WindowId>,
        is_external: bool,
    },
    TabDrag {
        source_window: WindowId,
        slot_id: SlotId,
        duplicate: bool,
    },
    WindowDrag {
        source_window: WindowId,
        dockable: bool,
    },
    SplitResizeDrag {
        window_id: WindowId,
        split_id: NodeId,
        divider_index: usize,
    },
    MarqueeSelect {
        window_id: WindowId,
        region_id: u64,
    },
    ItemReorder {
        window_id: WindowId,
        list_id: u64,
        item_id: u64,
    },
}

impl ActiveDragKind {
    #[must_use]
    pub const fn is_active(self) -> bool {
        !matches!(self, Self::None)
    }

    #[must_use]
    pub const fn is_data_drag(self) -> bool {
        matches!(self, Self::DataDrag { .. })
    }

    #[must_use]
    pub const fn is_workspace_drag(self) -> bool {
        matches!(
            self,
            Self::TabDrag { .. } | Self::WindowDrag { .. } | Self::SplitResizeDrag { .. }
        )
    }

    #[must_use]
    pub const fn is_marquee_select(self) -> bool {
        matches!(self, Self::MarqueeSelect { .. })
    }

    #[must_use]
    pub const fn is_item_reorder(self) -> bool {
        matches!(self, Self::ItemReorder { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DragConflict {
    pub active: ActiveDragKind,
    pub requested: ActiveDragKind,
}

impl fmt::Display for DragConflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "drag session conflict: active={:?}, requested={:?}",
            self.active, self.requested
        )
    }
}

impl std::error::Error for DragConflict {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DragSessionArbitrator {
    active: ActiveDragKind,
    generation: u64,
}

impl DragSessionArbitrator {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            active: ActiveDragKind::None,
            generation: 0,
        }
    }

    #[must_use]
    pub const fn active(&self) -> ActiveDragKind {
        self.active
    }

    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active.is_active()
    }

    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    pub fn try_begin(&mut self, kind: ActiveDragKind) -> Result<(), DragConflict> {
        if self.active.is_active() {
            return Err(DragConflict {
                active: self.active,
                requested: kind,
            });
        }
        if kind.is_active() {
            self.active = kind;
            self.generation = self.generation.saturating_add(1);
        }
        Ok(())
    }

    pub fn end(&mut self, expected: ActiveDragKind) -> bool {
        if expected.is_active() && self.active == expected {
            self.active = ActiveDragKind::None;
            true
        } else {
            false
        }
    }

    pub fn begin_marquee_select(
        &mut self,
        window_id: WindowId,
        region_id: u64,
    ) -> Result<(), DragConflict> {
        self.try_begin(ActiveDragKind::MarqueeSelect {
            window_id,
            region_id,
        })
    }

    pub fn finish_marquee_select(&mut self, window_id: WindowId, region_id: u64) -> bool {
        self.end(ActiveDragKind::MarqueeSelect {
            window_id,
            region_id,
        })
    }

    pub fn cancel_marquee_select(&mut self) -> bool {
        if self.active.is_marquee_select() {
            self.active = ActiveDragKind::None;
            true
        } else {
            false
        }
    }

    pub fn begin_item_reorder(
        &mut self,
        window_id: WindowId,
        list_id: u64,
        item_id: u64,
    ) -> Result<(), DragConflict> {
        self.try_begin(ActiveDragKind::ItemReorder {
            window_id,
            list_id,
            item_id,
        })
    }

    pub fn finish_item_reorder(&mut self, window_id: WindowId, list_id: u64, item_id: u64) -> bool {
        self.end(ActiveDragKind::ItemReorder {
            window_id,
            list_id,
            item_id,
        })
    }

    pub fn cancel_item_reorder(&mut self) -> bool {
        if self.active.is_item_reorder() {
            self.active = ActiveDragKind::None;
            true
        } else {
            false
        }
    }

    pub fn force_cancel(&mut self) -> ActiveDragKind {
        let prev = self.active;
        self.active = ActiveDragKind::None;
        prev
    }

    #[must_use]
    pub const fn allows_file_drop_zone(&self) -> bool {
        matches!(
            self.active,
            ActiveDragKind::None | ActiveDragKind::DataDrag { .. }
        )
    }

    #[must_use]
    pub const fn allows_workspace_docking(&self) -> bool {
        !matches!(
            self.active,
            ActiveDragKind::DataDrag { .. }
                | ActiveDragKind::MarqueeSelect { .. }
                | ActiveDragKind::ItemReorder { .. }
        )
    }

    #[must_use]
    pub const fn allows_middle_auto_scroll(&self) -> bool {
        !matches!(
            self.active,
            ActiveDragKind::MarqueeSelect { .. } | ActiveDragKind::ItemReorder { .. }
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DragImageData {
    pub width: u32,
    pub height: u32,
    pub rgba_or_encoded_bytes: Vec<u8>,
    pub mime: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VirtualFileDesc {
    pub name: String,
    pub size_hint: Option<u64>,
    pub mime: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StandardPayload {
    Files(Vec<PathBuf>),
    Text(String),
    Url { url: String, title: Option<String> },
    Image(DragImageData),
    VirtualFiles(Vec<VirtualFileDesc>),
}

impl StandardPayload {
    #[must_use]
    pub const fn type_id(&self) -> DragTypeId {
        match self {
            Self::Files(_) => DragTypeId::Files,
            Self::Text(_) => DragTypeId::Text,
            Self::Url { .. } => DragTypeId::Url,
            Self::Image(_) => DragTypeId::Image,
            Self::VirtualFiles(_) => DragTypeId::VirtualFiles,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DragTypeId {
    Files,
    Text,
    Url,
    Image,
    VirtualFiles,
    CustomNamespace(String),
    CustomType(TypeId),
}

impl DragTypeId {
    #[must_use]
    pub fn custom_namespace(namespace: impl Into<String>) -> Self {
        Self::CustomNamespace(namespace.into())
    }

    #[must_use]
    pub fn of<T: Any + Send + Sync + 'static>() -> Self {
        Self::CustomType(TypeId::of::<T>())
    }

    #[must_use]
    pub const fn is_standard(&self) -> bool {
        matches!(
            self,
            Self::Files | Self::Text | Self::Url | Self::Image | Self::VirtualFiles
        )
    }
}

#[derive(Clone, Default)]
pub struct DragPayload {
    standards: HashMap<DragTypeId, StandardPayload>,
    customs: HashMap<DragTypeId, Arc<dyn Any + Send + Sync>>,
    host_overrides: HashMap<DragTypeId, Arc<dyn Any + Send + Sync>>,
}

impl fmt::Debug for DragPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DragPayload")
            .field("standard_types", &self.standards.keys().collect::<Vec<_>>())
            .field("custom_types", &self.customs.keys().collect::<Vec<_>>())
            .field(
                "host_overrides",
                &self.host_overrides.keys().collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl DragPayload {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn from_files(paths: Vec<PathBuf>) -> Self {
        Self::new().with_standard(StandardPayload::Files(paths))
    }

    #[must_use]
    pub fn from_text(text: impl Into<String>) -> Self {
        Self::new().with_standard(StandardPayload::Text(text.into()))
    }

    #[must_use]
    pub fn from_url(url: impl Into<String>, title: Option<String>) -> Self {
        Self::new().with_standard(StandardPayload::Url {
            url: url.into(),
            title,
        })
    }

    #[must_use]
    pub fn with_standard(mut self, payload: StandardPayload) -> Self {
        self.insert_standard(payload);
        self
    }

    pub fn insert_standard(&mut self, payload: StandardPayload) {
        let key = payload.type_id();
        self.standards.insert(key, payload);
    }

    #[must_use]
    pub fn with_custom<T: Any + Send + Sync + 'static>(mut self, value: T) -> Self {
        self.insert_custom(value);
        self
    }

    pub fn insert_custom<T: Any + Send + Sync + 'static>(&mut self, value: T) {
        self.customs.insert(DragTypeId::of::<T>(), Arc::new(value));
    }

    #[must_use]
    pub fn with_namespaced<T: Any + Send + Sync + 'static>(
        mut self,
        namespace: impl Into<String>,
        value: T,
    ) -> Self {
        self.insert_namespaced(namespace, value);
        self
    }

    pub fn insert_namespaced<T: Any + Send + Sync + 'static>(
        &mut self,
        namespace: impl Into<String>,
        value: T,
    ) {
        self.customs
            .insert(DragTypeId::custom_namespace(namespace), Arc::new(value));
    }

    pub fn set_host_override<T: Any + Send + Sync + 'static>(
        &mut self,
        target_type: DragTypeId,
        override_value: T,
    ) {
        self.host_overrides
            .insert(target_type, Arc::new(override_value));
    }

    #[must_use]
    pub fn get_host_override<T: Any + Send + Sync + 'static>(
        &self,
        target_type: &DragTypeId,
    ) -> Option<&T> {
        self.host_overrides
            .get(target_type)
            .and_then(|v| v.downcast_ref::<T>())
    }

    #[must_use]
    pub fn has_host_override(&self, target_type: &DragTypeId) -> bool {
        self.host_overrides.contains_key(target_type)
    }

    pub fn clear_host_override(&mut self, target_type: &DragTypeId) -> bool {
        self.host_overrides.remove(target_type).is_some()
    }

    #[must_use]
    pub fn contains(&self, ty: &DragTypeId) -> bool {
        self.standards.contains_key(ty) || self.customs.contains_key(ty)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.standards.is_empty() && self.customs.is_empty()
    }

    #[must_use]
    pub fn type_ids(&self) -> Vec<DragTypeId> {
        let mut out = Vec::with_capacity(self.standards.len() + self.customs.len());
        out.extend(self.standards.keys().cloned());
        out.extend(self.customs.keys().cloned());
        out
    }

    #[must_use]
    pub fn get_standard(&self, ty: &DragTypeId) -> Option<&StandardPayload> {
        self.standards.get(ty)
    }

    #[must_use]
    pub fn get_custom<T: Any + Send + Sync + 'static>(&self) -> Option<&T> {
        self.customs
            .get(&DragTypeId::of::<T>())
            .and_then(|v| v.downcast_ref::<T>())
    }

    #[must_use]
    pub fn get_namespaced<T: Any + Send + Sync + 'static>(&self, namespace: &str) -> Option<&T> {
        self.customs
            .get(&DragTypeId::CustomNamespace(namespace.to_owned()))
            .and_then(|v| v.downcast_ref::<T>())
    }

    #[must_use]
    pub fn files(&self) -> Option<&[PathBuf]> {
        match self.standards.get(&DragTypeId::Files) {
            Some(StandardPayload::Files(paths)) => Some(paths.as_slice()),
            _ => None,
        }
    }

    #[must_use]
    pub fn text(&self) -> Option<&str> {
        match self.standards.get(&DragTypeId::Text) {
            Some(StandardPayload::Text(s)) => Some(s.as_str()),
            _ => None,
        }
    }

    #[must_use]
    pub fn url(&self) -> Option<(&str, Option<&str>)> {
        match self.standards.get(&DragTypeId::Url) {
            Some(StandardPayload::Url { url, title }) => Some((url.as_str(), title.as_deref())),
            _ => None,
        }
    }

    #[must_use]
    pub fn image(&self) -> Option<&DragImageData> {
        match self.standards.get(&DragTypeId::Image) {
            Some(StandardPayload::Image(img)) => Some(img),
            _ => None,
        }
    }

    #[must_use]
    pub fn virtual_files(&self) -> Option<&[VirtualFileDesc]> {
        match self.standards.get(&DragTypeId::VirtualFiles) {
            Some(StandardPayload::VirtualFiles(files)) => Some(files.as_slice()),
            _ => None,
        }
    }

    #[must_use]
    pub fn extract_text_fallback(&self) -> Option<String> {
        if let Some(text) = self.text() {
            return Some(text.to_owned());
        }
        if let Some((url, _)) = self.url() {
            return Some(url.to_owned());
        }
        if let Some(files) = self.files().filter(|f| !f.is_empty()) {
            let joined = files
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("\n");
            return Some(joined);
        }
        if let Some(vfiles) = self.virtual_files().filter(|f| !f.is_empty()) {
            let joined = vfiles
                .iter()
                .map(|f| f.name.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            return Some(joined);
        }
        None
    }

    #[must_use]
    pub fn extract_url_fallback(&self) -> Option<String> {
        if let Some((url, _)) = self.url() {
            return Some(url.to_owned());
        }
        if let Some(files) = self.files() {
            if let Some(first) = files.first() {
                let normalized = first.to_string_lossy().replace('\\', "/");
                if normalized.starts_with('/') {
                    return Some(format!("file://{normalized}"));
                }
                return Some(format!("file:///{normalized}"));
            }
        }
        if let Some(text) = self.text() {
            let trimmed = text.trim();
            if trimmed.starts_with("http://")
                || trimmed.starts_with("https://")
                || trimmed.starts_with("file://")
            {
                return Some(trimmed.to_owned());
            }
        }
        None
    }

    #[must_use]
    pub fn extract_standard_with_fallback(&self, desired: &DragTypeId) -> Option<StandardPayload> {
        if let Some(exact) = self.standards.get(desired) {
            return Some(exact.clone());
        }
        match desired {
            DragTypeId::Text => self.extract_text_fallback().map(StandardPayload::Text),
            DragTypeId::Url => self
                .extract_url_fallback()
                .map(|url| StandardPayload::Url { url, title: None }),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DragStartSurface {
    #[default]
    DraggableItem,
    EmptySpace,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DragGatePhase {
    Idle,
    Pending {
        origin: [f64; 2],
        surface: DragStartSurface,
        pressed_at_ms: u64,
        click_count: u8,
    },
    Committed {
        origin: [f64; 2],
        current: [f64; 2],
    },
    MarqueeSelect {
        origin: [f64; 2],
        current: [f64; 2],
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DragMoveOutcome {
    Inactive,
    StillPending,
    CommittedDrag { origin: [f64; 2], current: [f64; 2] },
    Dragging { origin: [f64; 2], current: [f64; 2] },
    StartedMarquee { origin: [f64; 2], current: [f64; 2] },
    UpdatingMarquee { origin: [f64; 2], current: [f64; 2] },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DragReleaseOutcome {
    None,
    PreserveClick,
    FinishDrag { origin: [f64; 2], release: [f64; 2] },
    FinishMarquee { origin: [f64; 2], release: [f64; 2] },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DragSourceGate {
    threshold_dp: f64,
    double_click_guard_ms: u64,
    phase: DragGatePhase,
}

impl Default for DragSourceGate {
    fn default() -> Self {
        Self::new()
    }
}

impl DragSourceGate {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            threshold_dp: DEFAULT_DRAG_START_THRESHOLD_DP,
            double_click_guard_ms: DEFAULT_DOUBLE_CLICK_GUARD_MS,
            phase: DragGatePhase::Idle,
        }
    }

    #[must_use]
    pub fn with_config(threshold_dp: f64, double_click_guard_ms: u64) -> Self {
        let clamped_threshold = if threshold_dp.is_finite() && threshold_dp > 0.0 {
            threshold_dp
        } else {
            DEFAULT_DRAG_START_THRESHOLD_DP
        };
        Self {
            threshold_dp: clamped_threshold,
            double_click_guard_ms,
            phase: DragGatePhase::Idle,
        }
    }

    #[must_use]
    pub const fn threshold_dp(&self) -> f64 {
        self.threshold_dp
    }

    #[must_use]
    pub const fn double_click_guard_ms(&self) -> u64 {
        self.double_click_guard_ms
    }

    #[must_use]
    pub const fn phase(&self) -> DragGatePhase {
        self.phase
    }

    pub fn on_pointer_down(
        &mut self,
        origin: [f64; 2],
        surface: DragStartSurface,
        now_ms: u64,
        click_count: u8,
    ) {
        self.phase = DragGatePhase::Pending {
            origin,
            surface,
            pressed_at_ms: now_ms,
            click_count: click_count.max(1),
        };
    }

    pub fn on_pointer_move(&mut self, pos: [f64; 2], now_ms: u64) -> DragMoveOutcome {
        match self.phase {
            DragGatePhase::Idle => DragMoveOutcome::Inactive,
            DragGatePhase::Pending {
                origin,
                surface,
                pressed_at_ms,
                click_count,
            } => {
                if click_count >= 2
                    && now_ms.saturating_sub(pressed_at_ms) < self.double_click_guard_ms
                {
                    return DragMoveOutcome::StillPending;
                }
                let dx = pos[0] - origin[0];
                let dy = pos[1] - origin[1];
                let distance = dx.hypot(dy);
                if distance < self.threshold_dp {
                    return DragMoveOutcome::StillPending;
                }
                match surface {
                    DragStartSurface::DraggableItem => {
                        self.phase = DragGatePhase::Committed {
                            origin,
                            current: pos,
                        };
                        DragMoveOutcome::CommittedDrag {
                            origin,
                            current: pos,
                        }
                    }
                    DragStartSurface::EmptySpace => {
                        self.phase = DragGatePhase::MarqueeSelect {
                            origin,
                            current: pos,
                        };
                        DragMoveOutcome::StartedMarquee {
                            origin,
                            current: pos,
                        }
                    }
                }
            }
            DragGatePhase::Committed { origin, .. } => {
                self.phase = DragGatePhase::Committed {
                    origin,
                    current: pos,
                };
                DragMoveOutcome::Dragging {
                    origin,
                    current: pos,
                }
            }
            DragGatePhase::MarqueeSelect { origin, .. } => {
                self.phase = DragGatePhase::MarqueeSelect {
                    origin,
                    current: pos,
                };
                DragMoveOutcome::UpdatingMarquee {
                    origin,
                    current: pos,
                }
            }
        }
    }

    pub fn on_pointer_up(&mut self, pos: [f64; 2]) -> DragReleaseOutcome {
        let prev = self.phase;
        self.phase = DragGatePhase::Idle;
        match prev {
            DragGatePhase::Idle => DragReleaseOutcome::None,
            DragGatePhase::Pending { .. } => DragReleaseOutcome::PreserveClick,
            DragGatePhase::Committed { origin, .. } => DragReleaseOutcome::FinishDrag {
                origin,
                release: pos,
            },
            DragGatePhase::MarqueeSelect { origin, .. } => DragReleaseOutcome::FinishMarquee {
                origin,
                release: pos,
            },
        }
    }

    pub fn cancel(&mut self) {
        self.phase = DragGatePhase::Idle;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct DragModifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl DragModifiers {
    pub const NONE: Self = Self {
        ctrl: false,
        shift: false,
        alt: false,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DropEffect {
    #[default]
    None,
    Copy,
    Move,
    Link,
}

impl DropEffect {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Copy => "Copy",
            Self::Move => "Move",
            Self::Link => "Link",
        }
    }
}

#[must_use]
pub const fn resolve_file_drop_effect(modifiers: DragModifiers, same_volume: bool) -> DropEffect {
    if modifiers.alt || (modifiers.ctrl && modifiers.shift) {
        DropEffect::Link
    } else if modifiers.ctrl {
        DropEffect::Copy
    } else if modifiers.shift || same_volume {
        DropEffect::Move
    } else {
        DropEffect::Copy
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DropContext {
    pub pointer: [f32; 2],
    pub modifiers: DragModifiers,
    pub same_volume: bool,
    pub is_external: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DropSafetyClass {
    Destructive,
    Mutating,
    Reversible,
    InteractiveMenu,
}

#[must_use]
pub const fn resolve_effective_safety(
    declared: DropSafetyClass,
    effect: DropEffect,
) -> DropSafetyClass {
    match (declared, effect) {
        (DropSafetyClass::Mutating, DropEffect::Copy) => DropSafetyClass::Reversible,
        _ => declared,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum DropResponse {
    Ignore,
    Reject {
        reason: String,
    },
    Accept {
        effect: DropEffect,
        target_label: String,
        highlight_rect: Option<[f32; 4]>,
        safety: DropSafetyClass,
    },
}

pub trait DropTarget {
    fn accepted_types(&self) -> &[DragTypeId];

    fn negotiate(&self, payload: &DragPayload, ctx: &DropContext) -> DropResponse;
}

#[must_use]
pub fn negotiate_drop_target(
    target: &dyn DropTarget,
    payload: &DragPayload,
    ctx: &DropContext,
) -> DropResponse {
    let accepted = target.accepted_types();
    if accepted.is_empty() || !accepted.iter().any(|ty| payload.contains(ty)) {
        return DropResponse::Ignore;
    }
    target.negotiate(payload, ctx)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoldGate {
    initial_hold_ms: u64,
    chain_window_ms: u64,
    chain_hold_ms: u64,
    hold_started_at_ms: Option<u64>,
    last_move_completed_at_ms: Option<u64>,
    armed_immediately: bool,
    required_hold_ms: u64,
}

impl Default for HoldGate {
    fn default() -> Self {
        Self::new()
    }
}

impl HoldGate {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            initial_hold_ms: DEFAULT_HOLD_GATE_INITIAL_MS,
            chain_window_ms: DEFAULT_HOLD_GATE_CHAIN_WINDOW_MS,
            chain_hold_ms: DEFAULT_HOLD_GATE_CHAIN_MS,
            hold_started_at_ms: None,
            last_move_completed_at_ms: None,
            armed_immediately: false,
            required_hold_ms: DEFAULT_HOLD_GATE_INITIAL_MS,
        }
    }

    #[must_use]
    pub const fn with_durations(
        initial_hold_ms: u64,
        chain_window_ms: u64,
        chain_hold_ms: u64,
    ) -> Self {
        Self {
            initial_hold_ms,
            chain_window_ms,
            chain_hold_ms,
            hold_started_at_ms: None,
            last_move_completed_at_ms: None,
            armed_immediately: false,
            required_hold_ms: initial_hold_ms,
        }
    }

    pub fn begin_internal_move(&mut self, now_ms: u64) {
        let in_chain = self.in_fast_chain_window(now_ms);
        self.required_hold_ms = if in_chain {
            self.chain_hold_ms
        } else {
            self.initial_hold_ms
        };
        self.hold_started_at_ms = Some(now_ms);
        self.armed_immediately = false;
    }

    pub fn arm_immediately(&mut self) {
        self.armed_immediately = true;
        self.required_hold_ms = 0;
        self.hold_started_at_ms = None;
    }

    #[must_use]
    pub const fn in_fast_chain_window(&self, now_ms: u64) -> bool {
        match self.last_move_completed_at_ms {
            Some(last) => now_ms.saturating_sub(last) <= self.chain_window_ms,
            None => false,
        }
    }

    #[must_use]
    pub const fn required_duration_ms(&self) -> u64 {
        self.required_hold_ms
    }

    #[must_use]
    pub const fn is_armed(&self, now_ms: u64) -> bool {
        if self.armed_immediately {
            return true;
        }
        match self.hold_started_at_ms {
            Some(start) => now_ms.saturating_sub(start) >= self.required_hold_ms,
            None => false,
        }
    }

    #[must_use]
    pub fn progress(&self, now_ms: u64) -> f32 {
        if self.armed_immediately {
            return 1.0;
        }
        let Some(start) = self.hold_started_at_ms else {
            return 0.0;
        };
        if self.required_hold_ms == 0 {
            return 1.0;
        }
        let elapsed = now_ms.saturating_sub(start);
        (elapsed as f32 / self.required_hold_ms as f32).clamp(0.0, 1.0)
    }

    pub fn record_move_completed(&mut self, now_ms: u64) {
        self.last_move_completed_at_ms = Some(now_ms);
        self.hold_started_at_ms = None;
        self.armed_immediately = false;
    }

    pub fn reset_session(&mut self) {
        self.hold_started_at_ms = None;
        self.armed_immediately = false;
    }

    pub fn reset_all(&mut self) {
        self.hold_started_at_ms = None;
        self.last_move_completed_at_ms = None;
        self.armed_immediately = false;
        self.required_hold_ms = self.initial_hold_ms;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TabHoverTarget {
    pub window_id: WindowId,
    pub group_id: NodeId,
    pub slot_id: SlotId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TabHoverActivated {
    pub window_id: WindowId,
    pub group_id: NodeId,
    pub slot_id: SlotId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabHoverActivateTimer {
    delay_ms: u64,
    hovered: Option<TabHoverTarget>,
    entered_at_ms: Option<u64>,
    fired: bool,
}

impl Default for TabHoverActivateTimer {
    fn default() -> Self {
        Self::new()
    }
}

impl TabHoverActivateTimer {
    #[must_use]
    pub const fn new() -> Self {
        Self::with_delay_ms(DEFAULT_TAB_HOVER_ACTIVATE_MS)
    }

    #[must_use]
    pub const fn with_delay_ms(delay_ms: u64) -> Self {
        Self {
            delay_ms,
            hovered: None,
            entered_at_ms: None,
            fired: false,
        }
    }

    #[must_use]
    pub const fn delay_ms(&self) -> u64 {
        self.delay_ms
    }

    pub fn set_delay_ms(&mut self, delay_ms: u64) {
        self.delay_ms = delay_ms;
    }

    #[must_use]
    pub const fn current_target(&self) -> Option<TabHoverTarget> {
        self.hovered
    }

    pub fn update(
        &mut self,
        active_drag: ActiveDragKind,
        target: Option<TabHoverTarget>,
        is_target_already_active: bool,
        now_ms: u64,
    ) -> Option<TabHoverActivated> {
        if !active_drag.is_data_drag() || is_target_already_active {
            self.reset();
            return None;
        }
        let Some(target) = target else {
            self.reset();
            return None;
        };
        if self.hovered != Some(target) {
            self.hovered = Some(target);
            self.entered_at_ms = Some(now_ms);
            self.fired = false;
            if self.delay_ms == 0 {
                self.fired = true;
                return Some(TabHoverActivated {
                    window_id: target.window_id,
                    group_id: target.group_id,
                    slot_id: target.slot_id,
                });
            }
            return None;
        }
        if !self.fired
            && self
                .entered_at_ms
                .is_some_and(|entered| now_ms.saturating_sub(entered) >= self.delay_ms)
        {
            self.fired = true;
            return Some(TabHoverActivated {
                window_id: target.window_id,
                group_id: target.group_id,
                slot_id: target.slot_id,
            });
        }
        None
    }

    #[must_use]
    pub fn progress(&self, now_ms: u64) -> f32 {
        let Some(entered) = self.entered_at_ms else {
            return 0.0;
        };
        if self.fired || self.delay_ms == 0 {
            return 1.0;
        }
        let elapsed = now_ms.saturating_sub(entered);
        (elapsed as f32 / self.delay_ms as f32).clamp(0.0, 1.0)
    }

    pub fn reset(&mut self) {
        self.hovered = None;
        self.entered_at_ms = None;
        self.fired = false;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TabStripMainAxis {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SlowDragTabZone {
    ReorderBefore,
    GroupCenter,
    ReorderAfter,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SlowDragHoverTarget {
    pub slot_id: SlotId,
    pub pinned: bool,
    pub color_group_id: Option<ColorGroupId>,
    pub main_axis_start: f32,
    pub main_axis_extent: f32,
    pub slot_index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SlowDragGroupIntent {
    Reorder {
        target_index: usize,
    },
    GroupPreview {
        target_slot_id: SlotId,
        existing_color_group: Option<ColorGroupId>,
    },
    LeaveGroup {
        previous_color_group: ColorGroupId,
        target_index: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SlowDragDropOutcome {
    Reorder {
        dragged_slot_id: SlotId,
        target_index: usize,
    },
    FormNewColorGroup {
        dragged_slot_id: SlotId,
        target_slot_id: SlotId,
    },
    JoinColorGroup {
        dragged_slot_id: SlotId,
        color_group_id: ColorGroupId,
        target_index: usize,
    },
    LeaveColorGroup {
        dragged_slot_id: SlotId,
        previous_color_group: ColorGroupId,
        target_index: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlowDragGroupStateMachine {
    dragged_slot_id: SlotId,
    dragged_pinned: bool,
    dragged_color_group: Option<ColorGroupId>,
    axis: TabStripMainAxis,
    dwell_ms: u64,
    edge_ratio: f32,
    pending_target: Option<SlotId>,
    pending_since_ms: Option<u64>,
    last_target_index: usize,
    current_intent: Option<SlowDragGroupIntent>,
}

impl SlowDragGroupStateMachine {
    #[must_use]
    pub const fn new(
        dragged_slot_id: SlotId,
        dragged_pinned: bool,
        dragged_color_group: Option<ColorGroupId>,
        axis: TabStripMainAxis,
    ) -> Self {
        Self {
            dragged_slot_id,
            dragged_pinned,
            dragged_color_group,
            axis,
            dwell_ms: DEFAULT_SLOW_DRAG_GROUP_DWELL_MS,
            edge_ratio: DEFAULT_SLOW_DRAG_EDGE_REORDER_RATIO,
            pending_target: None,
            pending_since_ms: None,
            last_target_index: 0,
            current_intent: None,
        }
    }

    #[must_use]
    pub const fn dragged_slot_id(&self) -> SlotId {
        self.dragged_slot_id
    }

    #[must_use]
    pub const fn with_dwell_ms(mut self, dwell_ms: u64) -> Self {
        self.dwell_ms = dwell_ms;
        self
    }

    #[must_use]
    pub fn with_edge_ratio(mut self, edge_ratio: f32) -> Self {
        self.edge_ratio = if edge_ratio.is_finite() {
            edge_ratio.clamp(0.0, 0.49)
        } else {
            DEFAULT_SLOW_DRAG_EDGE_REORDER_RATIO
        };
        self
    }

    #[must_use]
    pub fn classify_main_axis_zone(
        cursor_main: f32,
        tab_start: f32,
        tab_extent: f32,
        edge_ratio: f32,
    ) -> SlowDragTabZone {
        if !tab_extent.is_finite() || tab_extent <= 0.0 {
            return if cursor_main <= tab_start {
                SlowDragTabZone::ReorderBefore
            } else {
                SlowDragTabZone::ReorderAfter
            };
        }
        let ratio = if edge_ratio.is_finite() {
            edge_ratio.clamp(0.0, 0.49)
        } else {
            DEFAULT_SLOW_DRAG_EDGE_REORDER_RATIO
        };
        let normalized = (cursor_main - tab_start) / tab_extent;
        if normalized < ratio {
            SlowDragTabZone::ReorderBefore
        } else if normalized > 1.0 - ratio {
            SlowDragTabZone::ReorderAfter
        } else {
            SlowDragTabZone::GroupCenter
        }
    }

    #[must_use]
    pub const fn current_intent(&self) -> Option<SlowDragGroupIntent> {
        self.current_intent
    }

    #[must_use]
    pub const fn is_group_preview_active(&self) -> bool {
        matches!(
            self.current_intent,
            Some(SlowDragGroupIntent::GroupPreview { .. })
        )
    }

    #[must_use]
    pub fn remaining_dwell_ms(&self, now_ms: u64) -> Option<u64> {
        let start = self.pending_since_ms?;
        let elapsed = now_ms.saturating_sub(start);
        Some(self.dwell_ms.saturating_sub(elapsed))
    }

    pub fn reset(&mut self) {
        self.pending_target = None;
        self.pending_since_ms = None;
        self.current_intent = None;
    }

    pub fn update(
        &mut self,
        cursor_x: f32,
        cursor_y: f32,
        hovered: Option<SlowDragHoverTarget>,
        now_ms: u64,
    ) -> Option<SlowDragGroupIntent> {
        let Some(target) = hovered else {
            self.reset();
            return None;
        };
        if target.slot_id == self.dragged_slot_id {
            self.reset();
            return None;
        }

        let cursor_main = match self.axis {
            TabStripMainAxis::Horizontal => cursor_x,
            TabStripMainAxis::Vertical => cursor_y,
        };
        let zone = Self::classify_main_axis_zone(
            cursor_main,
            target.main_axis_start,
            target.main_axis_extent,
            self.edge_ratio,
        );
        let reorder_index = match zone {
            SlowDragTabZone::ReorderBefore => target.slot_index,
            SlowDragTabZone::GroupCenter | SlowDragTabZone::ReorderAfter => {
                target.slot_index.saturating_add(1)
            }
        };
        self.last_target_index = reorder_index;

        if self.dragged_pinned || target.pinned {
            self.pending_target = None;
            self.pending_since_ms = None;
            let intent = SlowDragGroupIntent::Reorder {
                target_index: reorder_index,
            };
            self.current_intent = Some(intent);
            return self.current_intent;
        }

        if self.dragged_color_group.is_some() && self.dragged_color_group == target.color_group_id {
            self.pending_target = None;
            self.pending_since_ms = None;
            let intent = SlowDragGroupIntent::Reorder {
                target_index: reorder_index,
            };
            self.current_intent = Some(intent);
            return self.current_intent;
        }

        if let Some(existing_cg) = target.color_group_id {
            self.pending_target = None;
            self.pending_since_ms = None;
            let intent = SlowDragGroupIntent::GroupPreview {
                target_slot_id: target.slot_id,
                existing_color_group: Some(existing_cg),
            };
            self.current_intent = Some(intent);
            return self.current_intent;
        }

        if let Some(prev_cg) = self.dragged_color_group {
            self.pending_target = None;
            self.pending_since_ms = None;
            let intent = SlowDragGroupIntent::LeaveGroup {
                previous_color_group: prev_cg,
                target_index: reorder_index,
            };
            self.current_intent = Some(intent);
            return self.current_intent;
        }

        if zone != SlowDragTabZone::GroupCenter {
            self.pending_target = None;
            self.pending_since_ms = None;
            let intent = SlowDragGroupIntent::Reorder {
                target_index: reorder_index,
            };
            self.current_intent = Some(intent);
            return self.current_intent;
        }

        if self.pending_target != Some(target.slot_id) {
            self.pending_target = Some(target.slot_id);
            self.pending_since_ms = Some(now_ms);
        }

        let elapsed = now_ms.saturating_sub(self.pending_since_ms.unwrap_or(now_ms));
        let intent = if elapsed >= self.dwell_ms {
            SlowDragGroupIntent::GroupPreview {
                target_slot_id: target.slot_id,
                existing_color_group: None,
            }
        } else {
            SlowDragGroupIntent::Reorder {
                target_index: reorder_index,
            }
        };
        self.current_intent = Some(intent);
        self.current_intent
    }

    #[must_use]
    pub const fn resolve_drop(&self) -> Option<SlowDragDropOutcome> {
        let Some(intent) = self.current_intent else {
            return None;
        };
        Some(match intent {
            SlowDragGroupIntent::Reorder { target_index } => SlowDragDropOutcome::Reorder {
                dragged_slot_id: self.dragged_slot_id,
                target_index,
            },
            SlowDragGroupIntent::LeaveGroup {
                previous_color_group,
                target_index,
            } => SlowDragDropOutcome::LeaveColorGroup {
                dragged_slot_id: self.dragged_slot_id,
                previous_color_group,
                target_index,
            },
            SlowDragGroupIntent::GroupPreview {
                target_slot_id,
                existing_color_group: None,
            } => SlowDragDropOutcome::FormNewColorGroup {
                dragged_slot_id: self.dragged_slot_id,
                target_slot_id,
            },
            SlowDragGroupIntent::GroupPreview {
                existing_color_group: Some(color_group_id),
                ..
            } => SlowDragDropOutcome::JoinColorGroup {
                dragged_slot_id: self.dragged_slot_id,
                color_group_id,
                target_index: self.last_target_index,
            },
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DragEntryKind {
    Directory,
    File,
    Symlink,
    #[default]
    Unknown,
}

#[must_use]
fn extract_normalized_extension(path: &std::path::Path) -> Option<String> {
    let raw_name = path.to_str()?.rsplit(['/', '\\']).next()?;
    let ext = std::path::Path::new(raw_name).extension()?.to_str()?;
    let trimmed = ext.trim().trim_start_matches('.');
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_ascii_lowercase())
    }
}

#[must_use]
fn extract_path_label(path: &std::path::Path) -> Option<String> {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim().trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return None;
    }
    let last = trimmed
        .rsplit(['/', '\\'])
        .find(|segment| !segment.is_empty())
        .unwrap_or(trimmed);
    if last.is_empty() {
        None
    } else {
        Some(last.to_owned())
    }
}

#[must_use]
fn normalize_extension_token(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches('.');
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_ascii_lowercase())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DragPathEntry {
    pub path: PathBuf,
    pub kind: DragEntryKind,
    pub extension: Option<String>,
}

impl DragPathEntry {
    #[must_use]
    pub fn new(path: impl Into<PathBuf>, kind: DragEntryKind) -> Self {
        let path = path.into();
        let extension = if kind == DragEntryKind::Directory {
            None
        } else {
            extract_normalized_extension(&path)
        };
        Self {
            path,
            kind,
            extension,
        }
    }

    #[must_use]
    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self::new(path, DragEntryKind::File)
    }

    #[must_use]
    pub fn directory(path: impl Into<PathBuf>) -> Self {
        Self::new(path, DragEntryKind::Directory)
    }

    #[must_use]
    pub fn unknown(path: impl Into<PathBuf>) -> Self {
        Self::new(path, DragEntryKind::Unknown)
    }

    #[must_use]
    pub fn matches_extension<S: AsRef<str>>(&self, accept_extensions: &[S]) -> bool {
        if accept_extensions.is_empty() {
            return true;
        }
        let Some(ext) = self.extension.as_deref() else {
            return false;
        };
        accept_extensions.iter().any(|candidate| {
            normalize_extension_token(candidate.as_ref()).is_some_and(|norm| norm == ext)
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DropAcceptance {
    Compatible,
    Optimistic,
    Incompatible(String),
}

impl DropAcceptance {
    #[must_use]
    pub const fn is_compatible(&self) -> bool {
        matches!(self, Self::Compatible)
    }

    #[must_use]
    pub const fn is_optimistic(&self) -> bool {
        matches!(self, Self::Optimistic)
    }

    #[must_use]
    pub const fn allows_standby(&self) -> bool {
        matches!(self, Self::Compatible | Self::Optimistic)
    }

    #[must_use]
    pub const fn is_incompatible(&self) -> bool {
        matches!(self, Self::Incompatible(_))
    }

    #[must_use]
    pub fn incompatible_reason(&self) -> Option<&str> {
        match self {
            Self::Incompatible(reason) => Some(reason.as_str()),
            Self::Compatible | Self::Optimistic => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DragPayloadSummary {
    pub total_count: usize,
    pub files: Vec<DragPathEntry>,
    pub probe_pending: bool,
    pub elevated_mode: bool,
    pub has_text: bool,
    pub has_url: bool,
    pub has_image: bool,
    pub has_virtual_files: bool,
    pub mime_types: Vec<String>,
    pub custom_namespaces: Vec<String>,
    pub custom_type_ids: Vec<TypeId>,
    pub primary_label: Option<String>,
}

impl DragPayloadSummary {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn from_files(entries: impl IntoIterator<Item = DragPathEntry>) -> Self {
        let files: Vec<DragPathEntry> = entries.into_iter().collect();
        let total_count = files.len();
        let primary_label = files.first().and_then(|e| extract_path_label(&e.path));
        Self {
            total_count,
            files,
            primary_label,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn from_directory(path: impl Into<PathBuf>) -> Self {
        Self::from_files([DragPathEntry::directory(path)])
    }

    #[must_use]
    pub fn from_drag_payload(payload: &DragPayload) -> Self {
        let mut summary = Self::new();
        if let Some(paths) = payload.files() {
            summary.files = paths
                .iter()
                .map(|p| DragPathEntry::unknown(p.clone()))
                .collect();
            summary.total_count = summary.files.len();
            summary.primary_label = summary
                .files
                .first()
                .and_then(|entry| extract_path_label(&entry.path));
        }
        if let Some(text) = payload.text() {
            summary.has_text = true;
            if summary.primary_label.is_none() {
                let first_line = text.lines().next().unwrap_or(text).trim();
                if !first_line.is_empty() {
                    summary.primary_label = Some(first_line.to_owned());
                }
            }
        }
        if let Some((url, title)) = payload.url() {
            summary.has_url = true;
            if summary.primary_label.is_none() {
                let label = title.filter(|t| !t.trim().is_empty()).unwrap_or(url);
                if !label.trim().is_empty() {
                    summary.primary_label = Some(label.trim().to_owned());
                }
            }
        }
        if let Some(img) = payload.image() {
            summary.has_image = true;
            if !img.mime.trim().is_empty() {
                summary.mime_types.push(img.mime.clone());
            }
        }
        if let Some(vfs) = payload.virtual_files() {
            summary.has_virtual_files = !vfs.is_empty();
            if summary.total_count == 0 {
                summary.total_count = vfs.len();
            }
            if summary.primary_label.is_none() {
                summary.primary_label = vfs.first().map(|vf| vf.name.clone());
            }
            for vf in vfs {
                if let Some(mime) = vf.mime.as_deref().map(str::trim).filter(|m| !m.is_empty())
                    && !summary
                        .mime_types
                        .iter()
                        .any(|existing| existing.eq_ignore_ascii_case(mime))
                {
                    summary.mime_types.push(mime.to_owned());
                }
            }
        }
        for ty in payload.type_ids() {
            match ty {
                DragTypeId::CustomNamespace(ns) => {
                    if !summary
                        .custom_namespaces
                        .iter()
                        .any(|existing| existing == &ns)
                    {
                        summary.custom_namespaces.push(ns);
                    }
                }
                DragTypeId::CustomType(tid) => {
                    if !summary.custom_type_ids.contains(&tid) {
                        summary.custom_type_ids.push(tid);
                    }
                }
                DragTypeId::Files
                | DragTypeId::Text
                | DragTypeId::Url
                | DragTypeId::Image
                | DragTypeId::VirtualFiles => {}
            }
        }
        if summary.total_count == 0
            && (summary.has_text
                || summary.has_url
                || summary.has_image
                || summary.has_virtual_files
                || !summary.custom_namespaces.is_empty()
                || !summary.custom_type_ids.is_empty())
        {
            summary.total_count = 1;
        }
        summary
    }

    #[must_use]
    pub fn with_primary_label(mut self, label: impl Into<String>) -> Self {
        self.primary_label = Some(label.into());
        self
    }

    #[must_use]
    pub fn with_custom_namespace(mut self, namespace: impl Into<String>) -> Self {
        let ns = namespace.into();
        if !self
            .custom_namespaces
            .iter()
            .any(|existing| existing == &ns)
        {
            self.custom_namespaces.push(ns);
        }
        if self.total_count == 0 {
            self.total_count = 1;
        }
        self
    }

    #[must_use]
    pub fn with_custom_type<T: Any + Send + Sync + 'static>(mut self) -> Self {
        let tid = TypeId::of::<T>();
        if !self.custom_type_ids.contains(&tid) {
            self.custom_type_ids.push(tid);
        }
        if self.total_count == 0 {
            self.total_count = 1;
        }
        self
    }

    #[must_use]
    pub fn with_mime_type(mut self, mime: impl Into<String>) -> Self {
        let mime = mime.into();
        if !mime.trim().is_empty()
            && !self
                .mime_types
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(&mime))
        {
            self.mime_types.push(mime);
        }
        self
    }

    #[must_use]
    pub const fn with_probe_pending(mut self, pending: bool) -> Self {
        self.probe_pending = pending;
        self
    }

    #[must_use]
    pub const fn with_elevated_mode(mut self, elevated: bool) -> Self {
        self.elevated_mode = elevated;
        self
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.total_count == 0
            && self.files.is_empty()
            && !self.has_text
            && !self.has_url
            && !self.has_image
            && !self.has_virtual_files
            && self.custom_namespaces.is_empty()
            && self.custom_type_ids.is_empty()
    }

    #[must_use]
    pub fn has_files(&self) -> bool {
        !self.files.is_empty()
    }

    #[must_use]
    pub fn single_file(&self) -> Option<&DragPathEntry> {
        if self.files.len() == 1 && self.total_count <= 1 {
            self.files.first()
        } else {
            None
        }
    }

    #[must_use]
    pub fn has_custom_namespace(&self, namespace: &str) -> bool {
        self.custom_namespaces
            .iter()
            .any(|existing| existing == namespace)
    }

    #[must_use]
    pub fn has_custom_type<T: Any + Send + Sync + 'static>(&self) -> bool {
        let tid = TypeId::of::<T>();
        self.custom_type_ids.contains(&tid)
    }

    #[must_use]
    pub fn has_mime_type(&self, mime: &str) -> bool {
        self.mime_types
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(mime))
    }

    #[must_use]
    pub fn matches_extension<S: AsRef<str>>(&self, accept_extensions: &[S]) -> bool {
        if self.files.is_empty() {
            return false;
        }
        if accept_extensions.is_empty() {
            return true;
        }
        self.files
            .iter()
            .all(|entry| entry.matches_extension(accept_extensions))
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct GlobalDragState {
    pub kind: ActiveDragKind,
    pub generation: u64,
    pub payload: Option<DragPayloadSummary>,
    pub cursor: Option<[f32; 2]>,
    pub effect: DropEffect,
    pub guard_phase: DragGuardPhase,
    pub hovered_target: Option<u64>,
}

impl GlobalDragState {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            kind: ActiveDragKind::None,
            generation: 0,
            payload: None,
            cursor: None,
            effect: DropEffect::None,
            guard_phase: DragGuardPhase::Idle,
            hovered_target: None,
        }
    }

    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.kind.is_active()
    }

    #[must_use]
    pub const fn is_data_drag(&self) -> bool {
        self.kind.is_data_drag()
    }

    #[must_use]
    pub const fn is_external_drag(&self) -> bool {
        matches!(
            self.kind,
            ActiveDragKind::DataDrag {
                is_external: true,
                ..
            }
        )
    }

    #[must_use]
    pub const fn is_in_app_data_drag(&self) -> bool {
        matches!(
            self.kind,
            ActiveDragKind::DataDrag {
                is_external: false,
                ..
            }
        )
    }

    #[must_use]
    pub const fn is_workspace_drag(&self) -> bool {
        self.kind.is_workspace_drag()
    }

    #[must_use]
    pub const fn active_kind(&self) -> ActiveDragKind {
        self.kind
    }

    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    #[must_use]
    pub const fn payload(&self) -> Option<&DragPayloadSummary> {
        self.payload.as_ref()
    }

    #[must_use]
    pub const fn cursor(&self) -> Option<[f32; 2]> {
        self.cursor
    }

    #[must_use]
    pub const fn effect(&self) -> DropEffect {
        self.effect
    }

    #[must_use]
    pub const fn guard_phase(&self) -> DragGuardPhase {
        self.guard_phase
    }

    #[must_use]
    pub const fn hovered_target(&self) -> Option<u64> {
        self.hovered_target
    }

    #[must_use]
    pub const fn allows_data_drop_guidance(&self) -> bool {
        self.is_data_drag()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct CustomAssetToken {
        asset_id: u64,
        tag: String,
    }

    struct FileFolderTarget {
        accepted: Vec<DragTypeId>,
        read_only: bool,
        label: String,
    }

    impl DropTarget for FileFolderTarget {
        fn accepted_types(&self) -> &[DragTypeId] {
            &self.accepted
        }

        fn negotiate(&self, _payload: &DragPayload, ctx: &DropContext) -> DropResponse {
            if self.read_only {
                return DropResponse::Reject {
                    reason: "Target folder is read-only".to_owned(),
                };
            }
            let effect = resolve_file_drop_effect(ctx.modifiers, ctx.same_volume);
            DropResponse::Accept {
                effect,
                target_label: self.label.clone(),
                highlight_rect: Some([10.0, 20.0, 200.0, 120.0]),
                safety: if effect == DropEffect::Copy {
                    DropSafetyClass::Reversible
                } else {
                    DropSafetyClass::Mutating
                },
            }
        }
    }

    #[test]
    fn arbitrator_enforces_process_wide_mutex_and_channel_isolation() {
        let mut arb = DragSessionArbitrator::new();
        assert_eq!(arb.active(), ActiveDragKind::None);
        assert!(arb.allows_file_drop_zone());
        assert!(arb.allows_workspace_docking());

        let tab_drag = ActiveDragKind::TabDrag {
            source_window: WindowId::new(1),
            slot_id: SlotId::new(42),
            duplicate: false,
        };
        assert_eq!(arb.try_begin(tab_drag), Ok(()));
        assert_eq!(arb.generation(), 1);
        assert!(!arb.allows_file_drop_zone());
        assert!(arb.allows_workspace_docking());

        let data_drag = ActiveDragKind::DataDrag {
            source_window: None,
            is_external: true,
        };
        let err = arb.try_begin(data_drag).expect_err("must reject conflict");
        assert_eq!(err.active, tab_drag);
        assert_eq!(err.requested, data_drag);

        assert!(!arb.end(data_drag));
        assert_eq!(arb.active(), tab_drag);

        assert!(arb.end(tab_drag));
        assert_eq!(arb.try_begin(data_drag), Ok(()));
        assert_eq!(arb.generation(), 2);
        assert!(arb.allows_file_drop_zone());
        assert!(!arb.allows_workspace_docking());

        assert_eq!(arb.force_cancel(), data_drag);
        assert_eq!(arb.active(), ActiveDragKind::None);

        let split_drag = ActiveDragKind::SplitResizeDrag {
            window_id: WindowId::new(1),
            split_id: NodeId::new(7),
            divider_index: 0,
        };
        assert_eq!(arb.try_begin(split_drag), Ok(()));
        assert!(!arb.allows_file_drop_zone());
        assert!(arb.allows_workspace_docking());
        assert!(arb.end(split_drag));

        let win_drag = ActiveDragKind::WindowDrag {
            source_window: WindowId::new(2),
            dockable: true,
        };
        assert_eq!(arb.try_begin(win_drag), Ok(()));
        assert!(!arb.allows_file_drop_zone());
        assert!(arb.allows_workspace_docking());
        assert!(arb.allows_middle_auto_scroll());
    }

    #[test]
    fn arbitrator_marquee_select_blocks_drop_zone_docking_and_middle_autoscroll() {
        let mut arb = DragSessionArbitrator::new();
        assert!(arb.allows_file_drop_zone());
        assert!(arb.allows_workspace_docking());
        assert!(arb.allows_middle_auto_scroll());

        assert!(arb.begin_marquee_select(WindowId::new(1), 42).is_ok());
        assert_eq!(
            arb.active(),
            ActiveDragKind::MarqueeSelect {
                window_id: WindowId::new(1),
                region_id: 42,
            }
        );
        assert!(arb.active().is_marquee_select());
        assert!(!arb.allows_file_drop_zone());
        assert!(!arb.allows_workspace_docking());
        assert!(!arb.allows_middle_auto_scroll());

        let conflict = arb
            .try_begin(ActiveDragKind::DataDrag {
                source_window: None,
                is_external: true,
            })
            .unwrap_err();
        assert!(conflict.active.is_marquee_select());

        assert!(!arb.finish_marquee_select(WindowId::new(1), 99));
        assert!(arb.finish_marquee_select(WindowId::new(1), 42));
        assert_eq!(arb.active(), ActiveDragKind::None);
        assert!(arb.allows_file_drop_zone());
        assert!(arb.allows_workspace_docking());
        assert!(arb.allows_middle_auto_scroll());

        assert!(arb.begin_marquee_select(WindowId::new(2), 7).is_ok());
        assert!(arb.cancel_marquee_select());
        assert_eq!(arb.active(), ActiveDragKind::None);
        assert!(!arb.cancel_marquee_select());
    }

    #[test]
    fn polymorphic_payload_supports_mixed_types_fallbacks_and_host_overrides() {
        let mut payload = DragPayload::new()
            .with_standard(StandardPayload::Files(vec![
                PathBuf::from("/tmp/alpha.png"),
                PathBuf::from("/tmp/beta.png"),
            ]))
            .with_standard(StandardPayload::Image(DragImageData {
                width: 2,
                height: 2,
                rgba_or_encoded_bytes: vec![255; 16],
                mime: "image/rgba8".to_owned(),
            }))
            .with_standard(StandardPayload::VirtualFiles(vec![VirtualFileDesc {
                name: "archive_entry.txt".to_owned(),
                size_hint: Some(1024),
                mime: Some("text/plain".to_owned()),
            }]))
            .with_custom(CustomAssetToken {
                asset_id: 99,
                tag: "hero".to_owned(),
            })
            .with_namespaced("app.material/slot", 7_u32);

        assert!(payload.contains(&DragTypeId::Files));
        assert!(payload.contains(&DragTypeId::Image));
        assert!(payload.contains(&DragTypeId::VirtualFiles));
        assert!(payload.contains(&DragTypeId::of::<CustomAssetToken>()));
        assert!(payload.contains(&DragTypeId::custom_namespace("app.material/slot")));
        assert!(!payload.contains(&DragTypeId::Text));

        assert_eq!(payload.files().map(<[PathBuf]>::len), Some(2));
        assert_eq!(payload.image().map(|i| (i.width, i.height)), Some((2, 2)));
        assert_eq!(
            payload.get_custom::<CustomAssetToken>(),
            Some(&CustomAssetToken {
                asset_id: 99,
                tag: "hero".to_owned(),
            })
        );
        assert_eq!(
            payload.get_namespaced::<u32>("app.material/slot"),
            Some(&7_u32)
        );

        assert_eq!(
            payload.extract_text_fallback().as_deref(),
            Some("/tmp/alpha.png\n/tmp/beta.png")
        );
        assert_eq!(
            payload.extract_url_fallback().as_deref(),
            Some("file:///tmp/alpha.png")
        );
        assert_eq!(
            payload.extract_standard_with_fallback(&DragTypeId::Text),
            Some(StandardPayload::Text(
                "/tmp/alpha.png\n/tmp/beta.png".to_owned()
            ))
        );

        payload.insert_standard(StandardPayload::Url {
            url: "https://example.com/item".to_owned(),
            title: Some("Example Item".to_owned()),
        });
        assert_eq!(
            payload.extract_url_fallback().as_deref(),
            Some("https://example.com/item")
        );
        assert_eq!(
            payload.extract_text_fallback().as_deref(),
            Some("https://example.com/item")
        );

        payload.set_host_override(DragTypeId::Files, "custom-host-file-handler".to_owned());
        assert!(payload.has_host_override(&DragTypeId::Files));
        assert_eq!(
            payload
                .get_host_override::<String>(&DragTypeId::Files)
                .map(String::as_str),
            Some("custom-host-file-handler")
        );
        assert_eq!(payload.files().map(<[PathBuf]>::len), Some(2));
    }

    #[test]
    fn drag_source_gate_preserves_click_guards_double_click_and_separates_marquee() {
        let mut gate = DragSourceGate::new();
        assert_eq!(gate.threshold_dp(), 5.0);

        gate.on_pointer_down([100.0, 100.0], DragStartSurface::DraggableItem, 1000, 1);
        assert_eq!(
            gate.on_pointer_move([103.0, 103.0], 1016),
            DragMoveOutcome::StillPending
        );
        assert_eq!(
            gate.on_pointer_up([103.0, 103.0]),
            DragReleaseOutcome::PreserveClick
        );
        assert_eq!(gate.phase(), DragGatePhase::Idle);

        gate.on_pointer_down([100.0, 100.0], DragStartSurface::DraggableItem, 2000, 1);
        assert_eq!(
            gate.on_pointer_move([105.0, 100.0], 2016),
            DragMoveOutcome::CommittedDrag {
                origin: [100.0, 100.0],
                current: [105.0, 100.0],
            }
        );
        assert_eq!(
            gate.on_pointer_move([120.0, 110.0], 2032),
            DragMoveOutcome::Dragging {
                origin: [100.0, 100.0],
                current: [120.0, 110.0],
            }
        );
        assert_eq!(
            gate.on_pointer_up([120.0, 110.0]),
            DragReleaseOutcome::FinishDrag {
                origin: [100.0, 100.0],
                release: [120.0, 110.0],
            }
        );

        gate.on_pointer_down([50.0, 50.0], DragStartSurface::DraggableItem, 3000, 2);
        assert_eq!(
            gate.on_pointer_move([60.0, 50.0], 3100),
            DragMoveOutcome::StillPending
        );
        assert_eq!(
            gate.on_pointer_move([60.0, 50.0], 3300),
            DragMoveOutcome::CommittedDrag {
                origin: [50.0, 50.0],
                current: [60.0, 50.0],
            }
        );
        gate.cancel();

        gate.on_pointer_down([10.0, 10.0], DragStartSurface::EmptySpace, 4000, 1);
        assert_eq!(
            gate.on_pointer_move([20.0, 25.0], 4016),
            DragMoveOutcome::StartedMarquee {
                origin: [10.0, 10.0],
                current: [20.0, 25.0],
            }
        );
        assert_eq!(
            gate.on_pointer_up([40.0, 50.0]),
            DragReleaseOutcome::FinishMarquee {
                origin: [10.0, 10.0],
                release: [40.0, 50.0],
            }
        );
    }

    #[test]
    fn file_drop_effect_matrix_matches_desktop_semantics() {
        assert_eq!(
            resolve_file_drop_effect(DragModifiers::NONE, true),
            DropEffect::Move
        );
        assert_eq!(
            resolve_file_drop_effect(DragModifiers::NONE, false),
            DropEffect::Copy
        );
        assert_eq!(
            resolve_file_drop_effect(
                DragModifiers {
                    ctrl: true,
                    shift: false,
                    alt: false,
                },
                true,
            ),
            DropEffect::Copy
        );
        assert_eq!(
            resolve_file_drop_effect(
                DragModifiers {
                    ctrl: false,
                    shift: true,
                    alt: false,
                },
                false,
            ),
            DropEffect::Move
        );
        assert_eq!(
            resolve_file_drop_effect(
                DragModifiers {
                    ctrl: false,
                    shift: false,
                    alt: true,
                },
                true,
            ),
            DropEffect::Link
        );
    }

    #[test]
    fn drop_target_negotiate_isolates_mismatched_types_and_reports_reject_or_accept() {
        let folder = FileFolderTarget {
            accepted: vec![DragTypeId::Files],
            read_only: false,
            label: "Assets".to_owned(),
        };
        let ctx = DropContext {
            pointer: [30.0, 40.0],
            modifiers: DragModifiers::NONE,
            same_volume: true,
            is_external: false,
        };

        let text_payload = DragPayload::from_text("hello");
        assert_eq!(
            negotiate_drop_target(&folder, &text_payload, &ctx),
            DropResponse::Ignore
        );

        let file_payload = DragPayload::from_files(vec![PathBuf::from("photo.jpg")]);
        assert_eq!(
            negotiate_drop_target(&folder, &file_payload, &ctx),
            DropResponse::Accept {
                effect: DropEffect::Move,
                target_label: "Assets".to_owned(),
                highlight_rect: Some([10.0, 20.0, 200.0, 120.0]),
                safety: DropSafetyClass::Mutating,
            }
        );

        let readonly_folder = FileFolderTarget {
            accepted: vec![DragTypeId::Files],
            read_only: true,
            label: "System".to_owned(),
        };
        assert_eq!(
            negotiate_drop_target(&readonly_folder, &file_payload, &ctx),
            DropResponse::Reject {
                reason: "Target folder is read-only".to_owned(),
            }
        );
    }

    #[test]
    fn hold_gate_uses_monotonic_wall_clock_for_500ms_3500ms_120ms_and_immediate_arm() {
        let mut gate = HoldGate::new();

        gate.begin_internal_move(10_000);
        assert_eq!(gate.required_duration_ms(), 500);
        assert!(!gate.is_armed(10_250));
        assert!((gate.progress(10_250) - 0.5).abs() < 1e-5);
        assert!(!gate.is_armed(10_499));
        assert!(gate.is_armed(10_500));
        assert_eq!(gate.progress(10_600), 1.0);

        gate.record_move_completed(10_600);
        assert!(gate.in_fast_chain_window(12_000));
        gate.begin_internal_move(12_000);
        assert_eq!(gate.required_duration_ms(), 120);
        assert!(!gate.is_armed(12_119));
        assert!(gate.is_armed(12_120));

        gate.record_move_completed(12_200);
        assert!(!gate.in_fast_chain_window(15_701));
        gate.begin_internal_move(15_701);
        assert_eq!(gate.required_duration_ms(), 500);
        assert!(!gate.is_armed(16_200));
        assert!(gate.is_armed(16_201));

        gate.reset_session();
        gate.arm_immediately();
        assert!(gate.is_armed(16_201));
        assert_eq!(gate.progress(16_201), 1.0);
    }

    #[test]
    fn tab_hover_activate_timer_fires_at_500ms_only_for_inactive_tabs_during_data_drag() {
        let mut timer = TabHoverActivateTimer::new();
        let data_drag = ActiveDragKind::DataDrag {
            source_window: Some(WindowId::new(1)),
            is_external: false,
        };
        let tab_drag = ActiveDragKind::TabDrag {
            source_window: WindowId::new(1),
            slot_id: SlotId::new(1),
            duplicate: false,
        };
        let target = TabHoverTarget {
            window_id: WindowId::new(1),
            group_id: NodeId::new(10),
            slot_id: SlotId::new(2),
        };

        assert_eq!(
            timer.update(ActiveDragKind::None, Some(target), false, 1000),
            None
        );
        assert_eq!(timer.update(tab_drag, Some(target), false, 1600), None);
        assert_eq!(timer.current_target(), None);

        assert_eq!(timer.update(data_drag, Some(target), true, 2000), None);
        assert_eq!(timer.current_target(), None);

        assert_eq!(timer.update(data_drag, Some(target), false, 3000), None);
        assert_eq!(timer.update(data_drag, Some(target), false, 3499), None);
        assert_eq!(
            timer.update(data_drag, Some(target), false, 3500),
            Some(TabHoverActivated {
                window_id: WindowId::new(1),
                group_id: NodeId::new(10),
                slot_id: SlotId::new(2),
            })
        );
        assert_eq!(timer.update(data_drag, Some(target), false, 4000), None);

        let other = TabHoverTarget {
            window_id: WindowId::new(1),
            group_id: NodeId::new(10),
            slot_id: SlotId::new(3),
        };
        assert_eq!(timer.update(data_drag, Some(other), false, 4100), None);
        assert_eq!(
            timer.update(data_drag, Some(other), false, 4600),
            Some(TabHoverActivated {
                window_id: WindowId::new(1),
                group_id: NodeId::new(10),
                slot_id: SlotId::new(3),
            })
        );
    }

    #[test]
    fn slow_drag_zone_classification_splits_25_50_25_on_horizontal_and_vertical_axes() {
        assert_eq!(
            SlowDragGroupStateMachine::classify_main_axis_zone(124.9, 100.0, 100.0, 0.25),
            SlowDragTabZone::ReorderBefore
        );
        assert_eq!(
            SlowDragGroupStateMachine::classify_main_axis_zone(125.0, 100.0, 100.0, 0.25),
            SlowDragTabZone::GroupCenter
        );
        assert_eq!(
            SlowDragGroupStateMachine::classify_main_axis_zone(150.0, 100.0, 100.0, 0.25),
            SlowDragTabZone::GroupCenter
        );
        assert_eq!(
            SlowDragGroupStateMachine::classify_main_axis_zone(175.0, 100.0, 100.0, 0.25),
            SlowDragTabZone::GroupCenter
        );
        assert_eq!(
            SlowDragGroupStateMachine::classify_main_axis_zone(175.1, 100.0, 100.0, 0.25),
            SlowDragTabZone::ReorderAfter
        );
    }

    #[test]
    fn slow_drag_requires_400ms_center_dwell_and_prevents_fast_pass_accidental_grouping() {
        let mut sm = SlowDragGroupStateMachine::new(
            SlotId::new(1),
            false,
            None,
            TabStripMainAxis::Horizontal,
        );
        let target = SlowDragHoverTarget {
            slot_id: SlotId::new(2),
            pinned: false,
            color_group_id: None,
            main_axis_start: 100.0,
            main_axis_extent: 100.0,
            slot_index: 1,
        };

        assert_eq!(
            sm.update(110.0, 16.0, Some(target), 1_000),
            Some(SlowDragGroupIntent::Reorder { target_index: 1 })
        );
        assert_eq!(
            sm.update(110.0, 16.0, Some(target), 2_000),
            Some(SlowDragGroupIntent::Reorder { target_index: 1 })
        );
        assert!(!sm.is_group_preview_active());

        assert_eq!(
            sm.update(150.0, 16.0, Some(target), 2_100),
            Some(SlowDragGroupIntent::Reorder { target_index: 2 })
        );
        assert_eq!(sm.remaining_dwell_ms(2_499), Some(1));
        assert_eq!(
            sm.update(150.0, 16.0, Some(target), 2_499),
            Some(SlowDragGroupIntent::Reorder { target_index: 2 })
        );
        assert_eq!(
            sm.resolve_drop(),
            Some(SlowDragDropOutcome::Reorder {
                dragged_slot_id: SlotId::new(1),
                target_index: 2,
            })
        );

        assert_eq!(
            sm.update(150.0, 16.0, Some(target), 2_500),
            Some(SlowDragGroupIntent::GroupPreview {
                target_slot_id: SlotId::new(2),
                existing_color_group: None,
            })
        );
        assert!(sm.is_group_preview_active());
        assert_eq!(
            sm.resolve_drop(),
            Some(SlowDragDropOutcome::FormNewColorGroup {
                dragged_slot_id: SlotId::new(1),
                target_slot_id: SlotId::new(2),
            })
        );

        assert_eq!(
            sm.update(190.0, 16.0, Some(target), 2_550),
            Some(SlowDragGroupIntent::Reorder { target_index: 2 })
        );
        assert!(!sm.is_group_preview_active());
    }

    #[test]
    fn slow_drag_vertical_mirror_pinned_immunity_and_join_leave_group_transitions() {
        let mut vertical_sm = SlowDragGroupStateMachine::new(
            SlotId::new(10),
            false,
            None,
            TabStripMainAxis::Vertical,
        );
        let grouped_target = SlowDragHoverTarget {
            slot_id: SlotId::new(11),
            pinned: false,
            color_group_id: Some(ColorGroupId::new(7)),
            main_axis_start: 200.0,
            main_axis_extent: 40.0,
            slot_index: 3,
        };
        assert_eq!(
            vertical_sm.update(20.0, 202.0, Some(grouped_target), 500),
            Some(SlowDragGroupIntent::GroupPreview {
                target_slot_id: SlotId::new(11),
                existing_color_group: Some(ColorGroupId::new(7)),
            })
        );
        assert_eq!(vertical_sm.remaining_dwell_ms(500), None);
        assert_eq!(
            vertical_sm.resolve_drop(),
            Some(SlowDragDropOutcome::JoinColorGroup {
                dragged_slot_id: SlotId::new(10),
                color_group_id: ColorGroupId::new(7),
                target_index: 3,
            })
        );

        let mut cross_group_sm = SlowDragGroupStateMachine::new(
            SlotId::new(12),
            false,
            Some(ColorGroupId::new(3)),
            TabStripMainAxis::Horizontal,
        );
        assert_eq!(
            cross_group_sm.update(10.0, 220.0, Some(grouped_target), 500),
            Some(SlowDragGroupIntent::GroupPreview {
                target_slot_id: SlotId::new(11),
                existing_color_group: Some(ColorGroupId::new(7)),
            })
        );
        assert_eq!(cross_group_sm.remaining_dwell_ms(500), None);

        let mut same_group_sm = SlowDragGroupStateMachine::new(
            SlotId::new(13),
            false,
            Some(ColorGroupId::new(7)),
            TabStripMainAxis::Vertical,
        );
        assert_eq!(
            same_group_sm.update(20.0, 220.0, Some(grouped_target), 500),
            Some(SlowDragGroupIntent::Reorder { target_index: 4 })
        );
        assert_eq!(
            same_group_sm.update(20.0, 220.0, Some(grouped_target), 2_000),
            Some(SlowDragGroupIntent::Reorder { target_index: 4 })
        );
        assert!(!same_group_sm.is_group_preview_active());

        let mut pinned_source_sm = SlowDragGroupStateMachine::new(
            SlotId::new(1),
            true,
            None,
            TabStripMainAxis::Horizontal,
        );
        let ungrouped_target = SlowDragHoverTarget {
            slot_id: SlotId::new(2),
            pinned: false,
            color_group_id: None,
            main_axis_start: 0.0,
            main_axis_extent: 100.0,
            slot_index: 1,
        };
        let _ = pinned_source_sm.update(50.0, 10.0, Some(ungrouped_target), 0);
        assert_eq!(
            pinned_source_sm.update(50.0, 10.0, Some(ungrouped_target), 1_000),
            Some(SlowDragGroupIntent::Reorder { target_index: 2 })
        );
        assert!(!pinned_source_sm.is_group_preview_active());

        let mut regular_over_pinned = SlowDragGroupStateMachine::new(
            SlotId::new(3),
            false,
            None,
            TabStripMainAxis::Horizontal,
        );
        let pinned_target = SlowDragHoverTarget {
            slot_id: SlotId::new(1),
            pinned: true,
            color_group_id: None,
            main_axis_start: 0.0,
            main_axis_extent: 40.0,
            slot_index: 0,
        };
        let _ = regular_over_pinned.update(20.0, 10.0, Some(pinned_target), 0);
        assert_eq!(
            regular_over_pinned.update(20.0, 10.0, Some(pinned_target), 1_000),
            Some(SlowDragGroupIntent::Reorder { target_index: 1 })
        );
        assert!(!regular_over_pinned.is_group_preview_active());

        let mut leave_sm = SlowDragGroupStateMachine::new(
            SlotId::new(20),
            false,
            Some(ColorGroupId::new(5)),
            TabStripMainAxis::Horizontal,
        );
        assert_eq!(
            leave_sm.update(10.0, 10.0, Some(ungrouped_target), 100),
            Some(SlowDragGroupIntent::LeaveGroup {
                previous_color_group: ColorGroupId::new(5),
                target_index: 1,
            })
        );
        assert_eq!(leave_sm.remaining_dwell_ms(100), None);
        assert_eq!(
            leave_sm.update(50.0, 10.0, Some(ungrouped_target), 1_000),
            Some(SlowDragGroupIntent::LeaveGroup {
                previous_color_group: ColorGroupId::new(5),
                target_index: 2,
            })
        );
        assert_eq!(
            leave_sm.resolve_drop(),
            Some(SlowDragDropOutcome::LeaveColorGroup {
                dragged_slot_id: SlotId::new(20),
                previous_color_group: ColorGroupId::new(5),
                target_index: 2,
            })
        );
    }

    #[test]
    fn window_layout_commits_slow_drag_form_join_and_leave_color_group_outcomes() {
        let mut layout = crate::WindowLayout::new(
            WindowId::new(1),
            true,
            crate::ContentId::new(1),
            crate::WorkspacePolicy::default(),
        );
        let gid = layout.focused_group_id();
        let s1 = layout.root().find_group(gid).unwrap().slots[0].id;
        let s2 = layout
            .add_tab(gid, crate::ContentId::new(2), false)
            .unwrap();
        let s3 = layout
            .add_tab(gid, crate::ContentId::new(3), false)
            .unwrap();

        let cg_id = layout
            .apply_slow_drag_drop_outcome(
                gid,
                SlowDragDropOutcome::FormNewColorGroup {
                    dragged_slot_id: s1,
                    target_slot_id: s2,
                },
                "Focus",
                crate::TabGroupColor::Teal,
            )
            .unwrap()
            .expect("must create new color group");
        let g = layout.root().find_group(gid).unwrap();
        assert_eq!(g.find_slot(s1).unwrap().color_group_id, Some(cg_id));
        assert_eq!(g.find_slot(s2).unwrap().color_group_id, Some(cg_id));

        let joined = layout
            .apply_slow_drag_drop_outcome(
                gid,
                SlowDragDropOutcome::JoinColorGroup {
                    dragged_slot_id: s3,
                    color_group_id: cg_id,
                    target_index: 2,
                },
                "Unused",
                crate::TabGroupColor::Blue,
            )
            .unwrap();
        assert_eq!(joined, Some(cg_id));
        assert_eq!(
            layout
                .root()
                .find_group(gid)
                .unwrap()
                .find_slot(s3)
                .unwrap()
                .color_group_id,
            Some(cg_id)
        );

        let left = layout
            .apply_slow_drag_drop_outcome(
                gid,
                SlowDragDropOutcome::LeaveColorGroup {
                    dragged_slot_id: s3,
                    previous_color_group: cg_id,
                    target_index: 2,
                },
                "Unused",
                crate::TabGroupColor::Blue,
            )
            .unwrap();
        assert_eq!(left, None);
        assert_eq!(
            layout
                .root()
                .find_group(gid)
                .unwrap()
                .find_slot(s3)
                .unwrap()
                .color_group_id,
            None
        );
    }

    #[test]
    fn drag_path_entry_normalizes_extension_and_omits_directory_extension() {
        let img = DragPathEntry::file("/assets/Hero.PNG");
        assert_eq!(img.kind, DragEntryKind::File);
        assert_eq!(img.extension.as_deref(), Some("png"));
        assert!(img.matches_extension(&["png", "jpg"]));
        assert!(img.matches_extension(&[".PNG"]));
        assert!(!img.matches_extension(&["svg"]));
        assert!(img.matches_extension::<&str>(&[]));

        let dir = DragPathEntry::directory("C:\\Workspace\\v1.2");
        assert_eq!(dir.kind, DragEntryKind::Directory);
        assert_eq!(dir.extension, None);
        assert!(!dir.matches_extension(&["2"]));
        assert!(dir.matches_extension::<&str>(&[]));

        let win_no_ext = DragPathEntry::file(r"C:\Workspace\v1.2\README");
        assert_eq!(win_no_ext.kind, DragEntryKind::File);
        assert_eq!(win_no_ext.extension, None);

        let win_with_ext = DragPathEntry::file(r"C:\Workspace\v1.2\notes.MD");
        assert_eq!(win_with_ext.extension.as_deref(), Some("md"));

        let win_trailing_sep = DragPathEntry::unknown(r"C:\Workspace\v1.2\");
        assert_eq!(win_trailing_sep.extension, None);
    }

    #[test]
    fn drag_payload_summary_constructors_and_query_helpers_work() {
        let dir_summary = DragPayloadSummary::from_directory("Z:\\Assets\\references");
        assert_eq!(dir_summary.total_count, 1);
        assert_eq!(dir_summary.files.len(), 1);
        assert_eq!(dir_summary.primary_label.as_deref(), Some("references"));
        assert_eq!(
            dir_summary.single_file().map(|e| e.kind),
            Some(DragEntryKind::Directory)
        );
        assert!(!dir_summary.probe_pending);
        assert!(!dir_summary.elevated_mode);

        let files_summary = DragPayloadSummary::from_files([
            DragPathEntry::file("/tmp/a.png"),
            DragPathEntry::file("/tmp/b.JPG"),
        ])
        .with_custom_namespace("app.asset/image")
        .with_custom_type::<CustomAssetToken>()
        .with_mime_type("image/png");
        assert_eq!(files_summary.total_count, 2);
        assert!(files_summary.single_file().is_none());
        assert!(files_summary.has_files());
        assert!(files_summary.has_custom_namespace("app.asset/image"));
        assert!(!files_summary.has_custom_namespace("app.asset/audio"));
        assert!(files_summary.has_custom_type::<CustomAssetToken>());
        assert!(!files_summary.has_custom_type::<u32>());
        assert!(files_summary.has_mime_type("IMAGE/PNG"));
        assert!(files_summary.matches_extension(&["png", "jpg"]));
        assert!(!files_summary.matches_extension(&["png"]));
    }

    #[test]
    fn drag_payload_summary_from_drag_payload_extracts_standard_and_custom_metadata() {
        let payload = DragPayload::from_files(vec![PathBuf::from("/data/doc.pdf")])
            .with_standard(StandardPayload::Text("fallback text".to_owned()))
            .with_standard(StandardPayload::Url {
                url: "https://example.com".to_owned(),
                title: Some("Example".to_owned()),
            })
            .with_standard(StandardPayload::Image(DragImageData {
                width: 16,
                height: 16,
                rgba_or_encoded_bytes: vec![0; 4],
                mime: "image/png".to_owned(),
            }))
            .with_namespaced("app.doc/item", 42_u64)
            .with_custom(CustomAssetToken {
                asset_id: 7,
                tag: "hero".to_owned(),
            });

        let summary = DragPayloadSummary::from_drag_payload(&payload);
        assert_eq!(summary.total_count, 1);
        assert_eq!(summary.files.len(), 1);
        assert_eq!(summary.files[0].kind, DragEntryKind::Unknown);
        assert_eq!(summary.files[0].extension.as_deref(), Some("pdf"));
        assert_eq!(summary.primary_label.as_deref(), Some("doc.pdf"));
        assert!(summary.has_text);
        assert!(summary.has_url);
        assert!(summary.has_image);
        assert!(!summary.has_virtual_files);
        assert!(summary.has_mime_type("image/png"));
        assert!(summary.has_custom_namespace("app.doc/item"));
        assert!(summary.has_custom_type::<CustomAssetToken>());
        assert!(summary.matches_extension(&["pdf"]));
    }

    #[test]
    fn drop_acceptance_and_global_drag_state_helpers_enforce_invariants() {
        assert!(DropAcceptance::Compatible.is_compatible());
        assert!(DropAcceptance::Compatible.allows_standby());
        assert!(DropAcceptance::Optimistic.is_optimistic());
        assert!(DropAcceptance::Optimistic.allows_standby());
        let rej = DropAcceptance::Incompatible("requires directory".to_owned());
        assert!(rej.is_incompatible());
        assert!(!rej.allows_standby());
        assert_eq!(rej.incompatible_reason(), Some("requires directory"));

        let idle = GlobalDragState::new();
        assert!(!idle.is_active());
        assert!(!idle.is_data_drag());
        assert!(!idle.allows_data_drop_guidance());
        assert_eq!(idle.generation(), 0);

        let in_app = GlobalDragState {
            kind: ActiveDragKind::DataDrag {
                source_window: Some(WindowId::new(1)),
                is_external: false,
            },
            generation: 3,
            payload: Some(DragPayloadSummary::from_directory("/work/refs")),
            cursor: Some([120.0, 240.0]),
            effect: DropEffect::Copy,
            guard_phase: DragGuardPhase::Arming,
            hovered_target: Some(99),
        };
        assert!(in_app.is_active());
        assert!(in_app.is_data_drag());
        assert!(in_app.is_in_app_data_drag());
        assert!(!in_app.is_external_drag());
        assert!(in_app.allows_data_drop_guidance());
        assert_eq!(in_app.hovered_target(), Some(99));

        let tab_drag = GlobalDragState {
            kind: ActiveDragKind::TabDrag {
                source_window: WindowId::new(1),
                slot_id: SlotId::new(2),
                duplicate: false,
            },
            generation: 4,
            ..GlobalDragState::new()
        };
        assert!(tab_drag.is_active());
        assert!(tab_drag.is_workspace_drag());
        assert!(!tab_drag.is_data_drag());
        assert!(!tab_drag.allows_data_drop_guidance());
    }
}
