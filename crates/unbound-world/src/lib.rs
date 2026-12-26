#![forbid(unsafe_op_in_unsafe_fn)]

use std::borrow::Cow;

use rustc_hash::{FxHashMap, FxHashSet};
use slotmap::{Key, SlotMap, new_key_type};
use unbound_abi::{NodeFlags, NodeTag, RawAction, RawNodeDesc, bitflags_like};
use unbound_math::{
    Affine2, CORNER_N_ROUND, Rect, Vec2, canonicalize_corner_n, project_rounded_radii,
};

pub mod render_transform;
pub mod virtualize;

pub use render_transform::RenderTransform;
pub use virtualize::{TreeRow, VirtualGrid, VirtualList, VirtualTree, WindowUpdate};

new_key_type! {
    pub struct NodeId;
}

impl NodeId {
    #[inline]
    #[must_use]
    pub fn is_none(self) -> bool {
        Key::is_null(&self)
    }
}

#[inline]
#[must_use]
pub fn no_node() -> NodeId {
    NodeId::null()
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum DirtyLevel {
    #[default]
    Clean = 0,
    Paint = 1,
    Layout = 2,
    Topology = 3,
}

impl DirtyLevel {
    #[must_use]
    pub fn max(self, other: Self) -> Self {
        if other as u8 > self as u8 {
            other
        } else {
            self
        }
    }
}

bitflags_like! {
    pub struct DirtyFlags: u8 {
        const PAINT  = 1 << 0;
        const LAYOUT = 1 << 1;
        const CHILD  = 1 << 2;
    }
}

bitflags_like! {
    pub struct NodeState: u32 {
        const RELAYOUT_BOUNDARY = 1 << 0;
        const CLIPS_CHILDREN    = 1 << 1;
        const SCROLLABLE        = 1 << 2;
        const ANIMATING         = 1 << 3;
        const HIDDEN            = 1 << 4;
        const PORTAL            = 1 << 5;
        const LAID_OUT          = 1 << 6;
        const VIRTUALIZED       = 1 << 7;
        const INTERACTIVE       = 1 << 8;
        const VOLATILE          = 1 << 9;
    }
}

#[derive(Clone, Debug)]
pub struct NodeData {
    pub desc: RawNodeDesc,
    pub parent: NodeId,
    pub first_child: NodeId,
    pub last_child: NodeId,
    pub next_sibling: NodeId,
    pub prev_sibling: NodeId,
    pub depth: u16,
    pub state: NodeState,
    pub rect: Rect,
    pub world_rect: Rect,
    pub clip: Option<Rect>,
    pub rounded_clips: [Option<RoundedClip>; 2],
    pub measure: Option<Vec2>,
    pub measure_fingerprint: u64,
    pub scroll_offset: Vec2,
    pub content_size: Vec2,
    pub state_generation: u64,
    pub source: &'static core::panic::Location<'static>,
    pub action: Option<RawAction>,
}

impl NodeData {
    #[must_use]
    pub fn new(desc: RawNodeDesc, source: &'static core::panic::Location<'static>) -> Self {
        let interactive = desc.has(NodeFlags::INTERACTIVE);
        let mut state = NodeState::EMPTY;
        if interactive {
            state |= NodeState::INTERACTIVE;
        }
        Self {
            desc,
            parent: no_node(),
            first_child: no_node(),
            last_child: no_node(),
            next_sibling: no_node(),
            prev_sibling: no_node(),
            depth: 0,
            state,
            rect: Rect::ZERO,
            world_rect: Rect::ZERO,
            clip: None,
            rounded_clips: [None, None],
            measure: None,
            measure_fingerprint: 0,
            scroll_offset: Vec2::ZERO,
            content_size: Vec2::ZERO,
            state_generation: 0,
            source,
            action: None,
        }
    }

    #[must_use]
    pub fn is_visible(&self) -> bool {
        !self.state.contains(NodeState::HIDDEN) && self.desc.opacity > 0.001
    }

    #[must_use]
    pub fn is_relayout_boundary(&self) -> bool {
        self.state.contains(NodeState::RELAYOUT_BOUNDARY)
    }

    #[must_use]
    pub fn is_volatile(&self) -> bool {
        self.state.contains(NodeState::VOLATILE)
    }

    #[must_use]
    pub fn tag(&self) -> NodeTag {
        self.desc.kind()
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct RoundedClip {
    pub rect: Rect,
    pub radii: [f32; 4],
    pub corner_n: f32,
}

impl Default for RoundedClip {
    fn default() -> Self {
        Self {
            rect: Rect::ZERO,
            radii: [0.0; 4],
            corner_n: CORNER_N_ROUND,
        }
    }
}

impl RoundedClip {
    #[must_use]
    pub fn new(rect: Rect, radii: [f32; 4], corner_n: f32) -> Self {
        Self {
            rect,
            radii,
            corner_n: canonicalize_corner_n(corner_n),
        }
    }
}

#[derive(Copy, Clone, Debug)]
pub struct ChildIter<'a> {
    world: &'a UiWorld,
    next: NodeId,
}

impl<'a> Iterator for ChildIter<'a> {
    type Item = NodeId;

    fn next(&mut self) -> Option<Self::Item> {
        if self.next.is_null() {
            return None;
        }
        let current = self.next;
        let Some(node) = self.world.nodes.get(current) else {
            self.next = no_node();
            return None;
        };
        self.next = node.next_sibling;
        Some(current)
    }
}

#[derive(Copy, Clone, Debug)]
pub struct AncestorIter<'a> {
    world: &'a UiWorld,
    next: NodeId,
}

impl<'a> Iterator for AncestorIter<'a> {
    type Item = NodeId;

    fn next(&mut self) -> Option<Self::Item> {
        if self.next.is_null() {
            return None;
        }
        let current = self.next;
        let Some(node) = self.world.nodes.get(current) else {
            self.next = no_node();
            return None;
        };
        self.next = node.parent;
        Some(current)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NodeDebugMeta {
    pub semantic_id: Option<Cow<'static, str>>,
    pub i18n_key: Option<Cow<'static, str>>,
    pub display_name: Option<Cow<'static, str>>,
    pub role_name: Option<Cow<'static, str>>,
}

impl NodeDebugMeta {
    #[must_use]
    pub fn new(semantic_id: impl Into<Cow<'static, str>>) -> Self {
        Self {
            semantic_id: Some(semantic_id.into()),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn with_i18n_key(mut self, i18n_key: impl Into<Cow<'static, str>>) -> Self {
        self.i18n_key = Some(i18n_key.into());
        self
    }

    #[must_use]
    pub fn with_display_name(mut self, display_name: impl Into<Cow<'static, str>>) -> Self {
        self.display_name = Some(display_name.into());
        self
    }

    #[must_use]
    pub fn with_role_name(mut self, role_name: impl Into<Cow<'static, str>>) -> Self {
        self.role_name = Some(role_name.into());
        self
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct WorldStats {
    pub nodes: u32,
    pub paint_dirty: u32,
    pub transform_dirty: u32,
    pub layout_dirty: u32,
    pub child_dirty: u32,
    pub volatile_nodes: u32,
    pub topology_dirty: bool,
    pub relayout_boundaries: u32,
    pub nodes_visited: u32,
}

impl WorldStats {
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.paint_dirty == 0
            && self.transform_dirty == 0
            && self.layout_dirty == 0
            && self.child_dirty == 0
            && !self.topology_dirty
    }
}

pub struct UiWorld {
    nodes: SlotMap<NodeId, NodeData>,
    texts: FxHashMap<NodeId, String>,
    debug_metas: FxHashMap<NodeId, NodeDebugMeta>,
    render_transforms: FxHashMap<NodeId, RenderTransform>,
    paint_dirty: FxHashSet<NodeId>,
    transform_dirty: FxHashSet<NodeId>,
    layout_dirty: FxHashSet<NodeId>,
    child_dirty: FxHashSet<NodeId>,
    volatile_nodes: FxHashSet<NodeId>,
    topology_dirty: bool,
    root: NodeId,
    visited: u32,
}

impl Default for UiWorld {
    fn default() -> Self {
        Self::new()
    }
}

impl core::fmt::Debug for UiWorld {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("UiWorld")
            .field("nodes", &self.nodes.len())
            .field("paint_dirty", &self.paint_dirty.len())
            .field("transform_dirty", &self.transform_dirty.len())
            .field("layout_dirty", &self.layout_dirty.len())
            .field("child_dirty", &self.child_dirty.len())
            .field("volatile_nodes", &self.volatile_nodes.len())
            .field("topology_dirty", &self.topology_dirty)
            .finish_non_exhaustive()
    }
}

impl UiWorld {
    #[must_use]
    pub fn new() -> Self {
        let mut nodes = SlotMap::with_key();
        let mut root_data = NodeData::new(
            RawNodeDesc::container()
                .size(0.0, 0.0)
                .flags(NodeFlags::CLIP),
            core::panic::Location::caller(),
        );
        root_data.state |= NodeState::RELAYOUT_BOUNDARY | NodeState::CLIPS_CHILDREN;
        let root = nodes.insert(root_data);
        Self {
            nodes,
            texts: FxHashMap::default(),
            debug_metas: FxHashMap::default(),
            render_transforms: FxHashMap::default(),
            paint_dirty: FxHashSet::default(),
            transform_dirty: FxHashSet::default(),
            layout_dirty: FxHashSet::default(),
            child_dirty: FxHashSet::default(),
            volatile_nodes: FxHashSet::default(),
            topology_dirty: true,
            root,
            visited: 0,
        }
    }

    #[must_use]
    pub fn root(&self) -> NodeId {
        self.root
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
    pub fn contains(&self, id: NodeId) -> bool {
        self.nodes.contains_key(id)
    }

    #[must_use]
    pub fn get(&self, id: NodeId) -> Option<&NodeData> {
        self.nodes.get(id)
    }

    #[must_use]
    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut NodeData> {
        self.nodes.get_mut(id)
    }

    #[must_use]
    #[track_caller]
    pub fn node(&self, id: NodeId) -> &NodeData {
        let active_nodes = self.nodes.len();
        let Some(node) = self.nodes.get(id) else {
            panic!(
                "invalid NodeId {id:?} (stale or removed SlotMap key; active_nodes={active_nodes})"
            );
        };
        node
    }

    #[track_caller]
    pub fn node_mut(&mut self, id: NodeId) -> &mut NodeData {
        let active_nodes = self.nodes.len();
        let Some(node) = self.nodes.get_mut(id) else {
            panic!(
                "invalid NodeId {id:?} (stale or removed SlotMap key; active_nodes={active_nodes})"
            );
        };
        node
    }

    pub fn insert(
        &mut self,
        parent: NodeId,
        desc: RawNodeDesc,
        source: &'static core::panic::Location<'static>,
    ) -> NodeId {
        let valid_parent = if parent.is_null() {
            None
        } else {
            self.nodes.get(parent).map(|p| p.depth.saturating_add(1))
        };
        let depth = valid_parent.unwrap_or(0);
        let mut data = NodeData::new(desc, source);
        data.parent = if valid_parent.is_some() {
            parent
        } else {
            no_node()
        };
        data.depth = depth;
        data.state = state_from_desc(&desc);

        let id = self.nodes.insert(data);
        if valid_parent.is_some() {
            self.link_last(parent, id);
            if let Some(p) = self.nodes.get_mut(parent) {
                p.state.remove(NodeState::LAID_OUT);
            }
        } else if parent.is_null() {
            self.root = id;
        }
        self.topology_dirty = true;
        id
    }

    fn link_last(&mut self, parent: NodeId, child: NodeId) {
        let last = self.nodes[parent].last_child;
        {
            let p = &mut self.nodes[parent];
            p.last_child = child;
            if p.first_child.is_null() {
                p.first_child = child;
            }
        }
        {
            let c = &mut self.nodes[child];
            c.parent = parent;
            c.prev_sibling = last;
            c.next_sibling = no_node();
        }
        if !last.is_null() {
            self.nodes[last].next_sibling = child;
        }
    }

    fn unlink(&mut self, id: NodeId) {
        let (parent, prev, next) = {
            let n = &self.nodes[id];
            (n.parent, n.prev_sibling, n.next_sibling)
        };
        if !prev.is_null() {
            self.nodes[prev].next_sibling = next;
        } else if !parent.is_null() {
            self.nodes[parent].first_child = next;
        }
        if !next.is_null() {
            self.nodes[next].prev_sibling = prev;
        } else if !parent.is_null() {
            self.nodes[parent].last_child = prev;
        }
        {
            let n = &mut self.nodes[id];
            n.prev_sibling = no_node();
            n.next_sibling = no_node();
            n.parent = no_node();
        }
    }

    pub fn remove(&mut self, id: NodeId) {
        if !self.nodes.contains_key(id) || id == self.root {
            return;
        }
        self.unlink(id);
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            let Some(node) = self.nodes.remove(current) else {
                continue;
            };
            let mut child = node.first_child;
            while !child.is_null() {
                stack.push(child);
                child = self
                    .nodes
                    .get(child)
                    .map_or_else(no_node, |n| n.next_sibling);
            }
            self.texts.remove(&current);
            self.debug_metas.remove(&current);
            self.render_transforms.remove(&current);
            self.paint_dirty.remove(&current);
            self.transform_dirty.remove(&current);
            self.layout_dirty.remove(&current);
            self.child_dirty.remove(&current);
            self.volatile_nodes.remove(&current);
        }
        self.topology_dirty = true;
    }

    pub fn detach(&mut self, id: NodeId) {
        let Some(old_parent) = self.nodes.get(id).map(|n| n.parent) else {
            return;
        };
        self.unlink(id);
        if let Some(p) = self.nodes.get_mut(old_parent) {
            p.state.remove(NodeState::LAID_OUT);
        }
        if !old_parent.is_null() {
            self.mark_layout_dirty(old_parent);
        }
        self.refresh_depth(id);
        self.topology_dirty = true;
    }

    pub fn sync_children_order(&mut self, parent: NodeId, desired: &[NodeId]) -> bool {
        let Some(parent_node) = self.nodes.get(parent) else {
            return false;
        };
        let mut cur = parent_node.first_child;
        let mut exact_match = true;
        for &want in desired {
            if cur != want {
                exact_match = false;
                break;
            }
            cur = self.nodes[cur].next_sibling;
        }
        if exact_match && cur.is_null() {
            return false;
        }

        let mut current_children = Vec::new();
        let mut walk = self.nodes[parent].first_child;
        while !walk.is_null() {
            current_children.push(walk);
            walk = self.nodes[walk].next_sibling;
        }
        if current_children.len() <= 1 {
            return false;
        }

        let mut final_order = Vec::with_capacity(current_children.len());
        let mut seen =
            FxHashSet::with_capacity_and_hasher(current_children.len(), Default::default());
        for &want in desired {
            if self.nodes.get(want).is_some_and(|n| n.parent == parent) && seen.insert(want) {
                final_order.push(want);
            }
        }
        for &existing in &current_children {
            if seen.insert(existing) {
                final_order.push(existing);
            }
        }

        if final_order == current_children {
            return false;
        }

        let first = final_order[0];
        let last = final_order[final_order.len() - 1];
        {
            let p = &mut self.nodes[parent];
            p.first_child = first;
            p.last_child = last;
            p.state.remove(NodeState::LAID_OUT);
        }
        for i in 0..final_order.len() {
            let id = final_order[i];
            let prev = if i == 0 {
                no_node()
            } else {
                final_order[i - 1]
            };
            let next = if i + 1 == final_order.len() {
                no_node()
            } else {
                final_order[i + 1]
            };
            let n = &mut self.nodes[id];
            n.prev_sibling = prev;
            n.next_sibling = next;
        }

        self.mark_layout_dirty(parent);
        self.mark_paint_dirty(parent);
        self.topology_dirty = true;
        true
    }

    pub fn reparent(&mut self, id: NodeId, new_parent: NodeId) {
        if id == new_parent || !self.nodes.contains_key(id) || !self.nodes.contains_key(new_parent)
        {
            return;
        }
        if self.ancestors(new_parent).any(|a| a == id) {
            return;
        }
        self.unlink(id);
        self.link_last(new_parent, id);
        self.refresh_depth(id);
        self.topology_dirty = true;
    }

    fn refresh_depth(&mut self, id: NodeId) {
        let Some(parent) = self.nodes.get(id).map(|n| n.parent) else {
            return;
        };
        let base = if parent.is_null() {
            0
        } else {
            self.nodes
                .get(parent)
                .map_or(0, |p| p.depth.saturating_add(1))
        };
        let mut stack = vec![(id, base)];
        while let Some((current, d)) = stack.pop() {
            let Some(node) = self.nodes.get_mut(current) else {
                continue;
            };
            node.depth = d;
            let mut child = node.first_child;
            let next_d = d.saturating_add(1);
            while !child.is_null() {
                stack.push((child, next_d));
                child = self
                    .nodes
                    .get(child)
                    .map_or_else(no_node, |n| n.next_sibling);
            }
        }
    }

    #[must_use]
    pub fn children(&self, id: NodeId) -> ChildIter<'_> {
        ChildIter {
            world: self,
            next: if self.nodes.contains_key(id) {
                self.nodes[id].first_child
            } else {
                no_node()
            },
        }
    }

    #[must_use]
    pub fn ancestors(&self, id: NodeId) -> AncestorIter<'_> {
        AncestorIter {
            world: self,
            next: id,
        }
    }

    pub fn walk(&self, root: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let mut stack = vec![root];
        core::iter::from_fn(move || {
            while let Some(id) = stack.pop() {
                let Some(node) = self.nodes.get(id) else {
                    continue;
                };
                let mut child = node.last_child;
                while !child.is_null() {
                    stack.push(child);
                    child = self
                        .nodes
                        .get(child)
                        .map_or_else(no_node, |n| n.prev_sibling);
                }
                return Some(id);
            }
            None
        })
    }

    #[must_use]
    pub fn child_count(&self, id: NodeId) -> usize {
        self.children(id).count()
    }

    #[must_use]
    pub fn find_key(&self, key: u64) -> Option<NodeId> {
        if key == 0 {
            return None;
        }
        self.walk(self.root())
            .find(|id| self.node(*id).desc.key == key)
    }

    pub fn set_desc(&mut self, id: NodeId, desc: RawNodeDesc) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        if node.desc == desc {
            return;
        }
        let parent = node.parent;
        let outer_geometry_changed = node.desc.width != desc.width
            || node.desc.height != desc.height
            || node.desc.min_width != desc.min_width
            || node.desc.min_height != desc.min_height
            || node.desc.max_width != desc.max_width
            || node.desc.max_height != desc.max_height
            || node.desc.margin != desc.margin
            || node.desc.inset != desc.inset
            || node.desc.flex_grow.to_bits() != desc.flex_grow.to_bits()
            || node.desc.flex_shrink.to_bits() != desc.flex_shrink.to_bits()
            || node.desc.flex_basis != desc.flex_basis
            || node.desc.aspect_ratio.to_bits() != desc.aspect_ratio.to_bits()
            || node.desc.align_self != desc.align_self
            || node.desc.position != desc.position
            || node.desc.display != desc.display
            || node.desc.grid_col_start != desc.grid_col_start
            || node.desc.grid_col_span != desc.grid_col_span
            || node.desc.grid_row_start != desc.grid_row_start
            || node.desc.grid_row_span != desc.grid_row_span;
        let layout_changed =
            outer_geometry_changed || layout_inner_or_grid_changed(&node.desc, &desc);
        let radius_changed = node.desc.radius != desc.radius;
        let was_boundary = node.is_relayout_boundary();
        let preserved =
            node.state & (NodeState::LAID_OUT | NodeState::VIRTUALIZED | NodeState::VOLATILE);
        node.desc = desc;
        node.state = state_from_desc(&node.desc) | preserved;
        let is_boundary = node.is_relayout_boundary();
        let is_volatile = node.is_volatile();
        let clips_children = node.state.contains(NodeState::CLIPS_CHILDREN);
        if was_boundary != is_boundary {
            self.mark_topology_dirty();
        } else if layout_changed {
            if is_volatile {
                self.mark_paint_dirty(id);
            } else {
                self.mark_layout_dirty(id);
                if outer_geometry_changed && is_boundary && parent != id {
                    self.mark_layout_dirty(parent);
                }
            }
        } else {
            if radius_changed && clips_children {
                self.fold_clips(id);
            }
            self.mark_paint_dirty(id);
        }
    }

    pub fn set_text(&mut self, id: NodeId, text: impl Into<String>) {
        if !self.nodes.contains_key(id) {
            return;
        }
        let text = text.into();
        if self.texts.get(&id) == Some(&text) {
            return;
        }
        self.texts.insert(id, text);
        self.mark_layout_dirty(id);
    }

    #[must_use]
    pub fn text(&self, id: NodeId) -> Option<&str> {
        self.texts.get(&id).map(String::as_str)
    }

    pub fn set_measure_fingerprint(&mut self, id: NodeId, fingerprint: u64) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        if node.measure_fingerprint == fingerprint {
            return;
        }
        node.measure_fingerprint = fingerprint;
        self.mark_layout_dirty(id);
    }

    #[must_use]
    pub fn measure_fingerprint(&self, id: NodeId) -> u64 {
        self.nodes.get(id).map_or(0, |n| n.measure_fingerprint)
    }

    pub fn set_debug_meta(&mut self, id: NodeId, meta: NodeDebugMeta) {
        if !self.nodes.contains_key(id) {
            return;
        }
        self.debug_metas.insert(id, meta);
    }

    pub fn set_debug_meta_if_absent(&mut self, id: NodeId, meta: NodeDebugMeta) {
        if !self.nodes.contains_key(id) || self.debug_metas.contains_key(&id) {
            return;
        }
        self.debug_metas.insert(id, meta);
    }

    #[must_use]
    pub fn debug_meta(&self, id: NodeId) -> Option<&NodeDebugMeta> {
        self.debug_metas.get(&id)
    }

    pub fn clear_debug_meta(&mut self, id: NodeId) {
        self.debug_metas.remove(&id);
    }

    pub fn bind_action(&mut self, id: NodeId, action: RawAction) {
        if let Some(n) = self.nodes.get_mut(id) {
            n.action = Some(action);
            n.state |= NodeState::INTERACTIVE;
        }
        self.mark_paint_dirty(id);
    }

    #[must_use]
    pub fn render_transform(&self, id: NodeId) -> RenderTransform {
        self.render_transforms
            .get(&id)
            .copied()
            .unwrap_or(RenderTransform::IDENTITY)
    }

    pub fn set_render_transform(&mut self, id: NodeId, transform: RenderTransform) -> bool {
        if !self.nodes.contains_key(id) {
            return false;
        }
        let clean = transform.sanitized();
        let current = self.render_transform(id);
        if current.eq_bits(&clean) {
            return false;
        }
        if clean.is_identity() {
            self.render_transforms.remove(&id);
        } else {
            self.render_transforms.insert(id, clean);
        }
        self.paint_dirty.insert(id);
        self.transform_dirty.insert(id);
        true
    }

    pub fn clear_render_transform(&mut self, id: NodeId) -> bool {
        self.set_render_transform(id, RenderTransform::IDENTITY)
    }

    #[must_use]
    pub fn render_transform_affine(&self, id: NodeId) -> Affine2 {
        let Some(node) = self.nodes.get(id) else {
            return Affine2::IDENTITY;
        };
        self.render_transform(id).to_affine(node.world_rect)
    }

    pub fn take_transform_dirty(&mut self) -> FxHashSet<NodeId> {
        core::mem::take(&mut self.transform_dirty)
    }

    #[must_use]
    pub fn has_transform_dirty(&self, id: NodeId) -> bool {
        self.transform_dirty.contains(&id)
    }

    pub fn set_volatile(&mut self, id: NodeId, volatile: bool) -> bool {
        let Some(node) = self.nodes.get_mut(id) else {
            return false;
        };
        let was_volatile = node.is_volatile();
        if was_volatile == volatile {
            return false;
        }
        if volatile {
            node.state |= NodeState::VOLATILE;
            self.volatile_nodes.insert(id);
        } else {
            node.state.remove(NodeState::VOLATILE);
            self.volatile_nodes.remove(&id);
        }
        true
    }

    #[must_use]
    pub fn is_volatile(&self, id: NodeId) -> bool {
        self.nodes.get(id).is_some_and(NodeData::is_volatile)
    }

    pub fn volatile_nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.volatile_nodes.iter().copied()
    }

    #[must_use]
    pub fn volatile_count(&self) -> usize {
        self.volatile_nodes.len()
    }

    pub fn flush_volatile_paint(&mut self) -> usize {
        let mut count = 0usize;
        for &id in &self.volatile_nodes {
            if self.nodes.contains_key(id) {
                self.paint_dirty.insert(id);
                count += 1;
            }
        }
        count
    }

    pub fn mark_paint_dirty(&mut self, id: NodeId) {
        if self.nodes.contains_key(id) {
            self.paint_dirty.insert(id);
        }
    }

    pub fn mark_child_dirty(&mut self, id: NodeId) {
        if !self.nodes.contains_key(id) {
            return;
        }
        self.propagate_child_dirty_from(id);
    }

    fn propagate_child_dirty_from(&mut self, start: NodeId) {
        let mut current = start;
        while !current.is_null() {
            let Some(node) = self.nodes.get(current) else {
                break;
            };
            if !self.child_dirty.insert(current) {
                break;
            }
            current = node.parent;
        }
    }

    #[must_use]
    pub fn dirty_flags(&self, id: NodeId) -> DirtyFlags {
        let mut flags = DirtyFlags::EMPTY;
        if self.paint_dirty.contains(&id) {
            flags |= DirtyFlags::PAINT;
        }
        if self.layout_dirty.contains(&id) {
            flags |= DirtyFlags::LAYOUT;
        }
        if self.child_dirty.contains(&id) {
            flags |= DirtyFlags::CHILD;
        }
        flags
    }

    #[must_use]
    pub fn has_child_dirty(&self, id: NodeId) -> bool {
        self.child_dirty.contains(&id)
    }

    #[must_use]
    pub fn child_dirty_snapshot(&self) -> Vec<NodeId> {
        let mut list: Vec<NodeId> = self.child_dirty.iter().copied().collect();
        list.sort_by_key(|id| (self.nodes.get(*id).map_or(0, |n| n.depth), *id));
        list
    }

    pub fn take_child_dirty(&mut self) -> FxHashSet<NodeId> {
        core::mem::take(&mut self.child_dirty)
    }

    pub fn mark_layout_dirty(&mut self, id: NodeId) {
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        self.visited = 0;
        if node.is_volatile() {
            self.paint_dirty.insert(id);
            return;
        }
        let parent_id = node.parent;
        let is_boundary = node.is_relayout_boundary();
        if !self.layout_dirty.insert(id) {
            return;
        }
        if !is_boundary {
            let mut current = parent_id;
            while !current.is_null() {
                self.visited = self.visited.saturating_add(1);
                let Some(parent) = self.nodes.get(current) else {
                    break;
                };
                if !self.layout_dirty.insert(current) || parent.is_relayout_boundary() {
                    break;
                }
                current = parent.parent;
            }
        }
        if !parent_id.is_null() {
            self.propagate_child_dirty_from(parent_id);
        }
    }

    pub fn mark_topology_dirty(&mut self) {
        self.topology_dirty = true;
    }

    #[must_use]
    pub fn topology_dirty(&self) -> bool {
        self.topology_dirty
    }

    pub fn take_paint_dirty(&mut self) -> FxHashSet<NodeId> {
        core::mem::take(&mut self.paint_dirty)
    }

    #[must_use]
    pub fn layout_dirty_sorted(&mut self) -> Vec<NodeId> {
        let mut list: Vec<NodeId> = self.layout_dirty.drain().collect();
        list.sort_by_key(|id| self.nodes.get(*id).map_or(0, |n| n.depth));
        list
    }

    #[must_use]
    pub fn layout_dirty_snapshot(&self) -> Vec<NodeId> {
        let mut list: Vec<NodeId> = self.layout_dirty.iter().copied().collect();
        list.sort_by_key(|id| self.nodes.get(*id).map_or(0, |n| n.depth));
        list
    }

    #[must_use]
    pub fn dirty_boundaries(&mut self) -> Vec<NodeId> {
        if self.layout_dirty.is_empty() {
            return Vec::new();
        }
        let mut boundaries = Vec::new();
        for &id in &self.layout_dirty {
            let Some(node) = self.nodes.get(id) else {
                continue;
            };
            if node.is_relayout_boundary() {
                boundaries.push(id);
                continue;
            }
            if node.parent.is_null() {
                boundaries.push(self.root);
                continue;
            }
            if self.layout_dirty.contains(&node.parent) {
                continue;
            }
            let mut current = node.parent;
            let mut found = no_node();
            while !current.is_null() {
                let Some(p) = self.nodes.get(current) else {
                    break;
                };
                if p.is_relayout_boundary() {
                    found = current;
                    break;
                }
                current = p.parent;
            }
            boundaries.push(if found.is_null() { self.root } else { found });
        }
        self.layout_dirty.clear();
        boundaries.sort_by_key(|id| (self.nodes.get(*id).map_or(0, |n| n.depth), *id));
        boundaries.dedup();
        boundaries
    }

    #[must_use]
    pub fn relayout_boundary_count(&self) -> usize {
        self.nodes
            .values()
            .filter(|n| n.is_relayout_boundary())
            .count()
    }

    #[must_use]
    pub fn stats(&self) -> WorldStats {
        WorldStats {
            nodes: u32::try_from(self.nodes.len()).unwrap_or(u32::MAX),
            paint_dirty: u32::try_from(self.paint_dirty.len()).unwrap_or(u32::MAX),
            transform_dirty: u32::try_from(self.transform_dirty.len()).unwrap_or(u32::MAX),
            layout_dirty: u32::try_from(self.layout_dirty.len()).unwrap_or(u32::MAX),
            child_dirty: u32::try_from(self.child_dirty.len()).unwrap_or(u32::MAX),
            volatile_nodes: u32::try_from(self.volatile_nodes.len()).unwrap_or(u32::MAX),
            topology_dirty: self.topology_dirty,
            relayout_boundaries: u32::try_from(self.relayout_boundary_count()).unwrap_or(u32::MAX),
            nodes_visited: self.visited,
        }
    }

    pub fn clear_dirty(&mut self) {
        self.paint_dirty.clear();
        self.transform_dirty.clear();
        self.layout_dirty.clear();
        self.child_dirty.clear();
        self.topology_dirty = false;
        self.visited = 0;
    }

    pub fn apply_rects(&mut self, rects: &FxHashMap<NodeId, Rect>) {
        for (id, rect) in rects {
            if let Some(node) = self.nodes.get_mut(*id) {
                node.rect = *rect;
                node.state |= NodeState::LAID_OUT;
            }
        }
        let root = self.root;
        self.fold_clips(root);
    }

    pub fn apply_rects_from(
        &mut self,
        rects: &FxHashMap<NodeId, Rect>,
        changed: &[NodeId],
        start: NodeId,
    ) {
        for id in changed {
            if let Some(rect) = rects.get(id) {
                if let Some(node) = self.nodes.get_mut(*id) {
                    node.rect = *rect;
                    node.state |= NodeState::LAID_OUT;
                }
            }
        }
        self.fold_clips(start);
    }

    fn fold_clips(&mut self, start: NodeId) {
        let (inherited_clip, inherited_rounded) = match self.nodes.get(start) {
            Some(node) if !node.parent.is_null() => match self.nodes.get(node.parent) {
                Some(parent) => (parent.clip, parent.rounded_clips),
                None => (None, [None; 2]),
            },
            _ => (None, [None; 2]),
        };
        let mut stack = vec![(start, inherited_clip, inherited_rounded)];
        while let Some((id, inherited_clip, inherited_rounded)) = stack.pop() {
            let Some(node) = self.nodes.get(id) else {
                continue;
            };
            let world = if node.parent.is_null() {
                node.rect
            } else {
                let (parent_origin, parent_scroll) = self
                    .nodes
                    .get(node.parent)
                    .map_or((Rect::ZERO, Vec2::ZERO), |p| {
                        (p.world_rect, p.scroll_offset)
                    });
                node.rect.translate(parent_origin.origin - parent_scroll)
            };
            let mut clip = inherited_clip;
            let mut rounded = inherited_rounded;

            if node.state.contains(NodeState::PORTAL) {
                clip = None;
                rounded = [None; 2];
            }

            if node.state.contains(NodeState::CLIPS_CHILDREN)
                && !node.state.contains(NodeState::PORTAL)
            {
                let own = world;
                clip = Some(match clip {
                    Some(c) => c.intersect(&own),
                    None => own,
                });
                if node.desc.radius.iter().any(|r| *r > 0.0) {
                    let own = RoundedClip::new(world, node.desc.radius, CORNER_N_ROUND);
                    rounded = match (rounded[0], rounded[1]) {
                        (Some(mut kept), Some(dropped)) => {
                            kept.radii = project_rounded_radii(
                                kept.rect,
                                kept.radii,
                                dropped.rect,
                                dropped.radii,
                            );
                            [Some(own), Some(kept)]
                        }
                        (Some(kept), None) => [Some(own), Some(kept)],
                        (None, _) => [Some(own), None],
                    };
                }
            }

            let mut child = node.last_child;
            let mut content = Vec2::ZERO;
            while !child.is_null() {
                stack.push((child, clip, rounded));
                if let Some(kid) = self.nodes.get(child) {
                    let participates = !kid.state.contains(NodeState::PORTAL)
                        && !kid.state.contains(NodeState::HIDDEN)
                        && kid.desc.display_kind() != unbound_abi::Display::None;
                    if participates {
                        content = content.max(kid.rect.max().max(Vec2::ZERO));
                    }
                    child = kid.prev_sibling;
                } else {
                    break;
                }
            }

            let node = self.nodes.get_mut(id).expect("checked above");
            node.world_rect = world;
            node.clip = clip;
            node.rounded_clips = rounded;
            node.content_size = content;
            if node.state.contains(NodeState::SCROLLABLE) {
                let max_x = sanitize_scroll_bound(content.x - node.rect.size.x);
                let max_y = sanitize_scroll_bound(content.y - node.rect.size.y);
                node.scroll_offset = Vec2::new(
                    clamp_finite_scroll(node.scroll_offset.x, max_x),
                    clamp_finite_scroll(node.scroll_offset.y, max_y),
                );
            }
        }
    }

    pub fn set_scroll(&mut self, id: NodeId, offset: Vec2) -> bool {
        let Some(node) = self.nodes.get_mut(id) else {
            return false;
        };
        if !node.state.contains(NodeState::SCROLLABLE) {
            return false;
        }
        let max_x = sanitize_scroll_bound(node.content_size.x - node.rect.size.x);
        let max_y = sanitize_scroll_bound(node.content_size.y - node.rect.size.y);
        let clamped = Vec2::new(
            clamp_finite_scroll(offset.x, max_x),
            clamp_finite_scroll(offset.y, max_y),
        );
        if (node.scroll_offset - clamped).length_squared() < 1e-4 {
            return false;
        }
        node.scroll_offset = clamped;
        self.fold_clips(id);
        self.mark_paint_dirty(id);
        true
    }

    pub fn scroll_by(&mut self, id: NodeId, delta: Vec2) -> bool {
        let Some(node) = self.nodes.get(id) else {
            return false;
        };
        let target = node.scroll_offset + delta;
        self.set_scroll(id, target)
    }

    #[must_use]
    pub fn full_layout_cost(&self) -> usize {
        self.nodes.len()
    }
}

#[inline]
fn sanitize_scroll_bound(raw: f32) -> f32 {
    if raw.is_finite() && raw > 0.0 {
        raw
    } else {
        0.0
    }
}

#[inline]
fn clamp_finite_scroll(value: f32, max_bound: f32) -> f32 {
    if !value.is_finite() || value <= 0.0 {
        0.0
    } else {
        value.min(max_bound)
    }
}

fn layout_inner_or_grid_changed(old: &RawNodeDesc, new: &RawNodeDesc) -> bool {
    const LAYOUT_FLAGS: u32 = NodeFlags::CLIP.bits()
        | NodeFlags::SCROLL_X.bits()
        | NodeFlags::SCROLL_Y.bits()
        | NodeFlags::HIDDEN.bits()
        | NodeFlags::WRAP.bits()
        | NodeFlags::RELAYOUT_BOUNDARY.bits()
        | NodeFlags::MEASURE_TEXT.bits()
        | NodeFlags::VIRTUALIZED.bits()
        | NodeFlags::PORTAL_ROOT.bits();
    old.padding != new.padding
        || old.gap_row.to_bits() != new.gap_row.to_bits()
        || old.gap_column.to_bits() != new.gap_column.to_bits()
        || old.border_width.to_bits() != new.border_width.to_bits()
        || old.font_size.to_bits() != new.font_size.to_bits()
        || old.line_height.to_bits() != new.line_height.to_bits()
        || old.tag != new.tag
        || old.direction != new.direction
        || old.align_items != new.align_items
        || old.justify != new.justify
        || (old.flags & LAYOUT_FLAGS) != (new.flags & LAYOUT_FLAGS)
        || old.grid_cols != new.grid_cols
        || old.grid_rows != new.grid_rows
        || old.grid_col_count != new.grid_col_count
        || old.grid_row_count != new.grid_row_count
}

fn state_from_desc(desc: &RawNodeDesc) -> NodeState {
    let mut state = NodeState::EMPTY;
    let fixed = matches!(desc.width.kind(), unbound_abi::DimUnit::Px)
        && matches!(desc.height.kind(), unbound_abi::DimUnit::Px);
    if fixed && desc.is_clipping() {
        state |= NodeState::RELAYOUT_BOUNDARY;
    }
    if desc.is_clipping() {
        state |= NodeState::CLIPS_CHILDREN;
    }
    if desc.has(NodeFlags::SCROLL_Y) || desc.has(NodeFlags::SCROLL_X) {
        state |= NodeState::SCROLLABLE;
    }
    if desc.kind() == NodeTag::Portal || desc.has(NodeFlags::PORTAL_ROOT) {
        state |= NodeState::PORTAL;
    }
    if desc.has(NodeFlags::HIDDEN) || desc.display_kind() == unbound_abi::Display::None {
        state |= NodeState::HIDDEN;
    }
    if desc.has(NodeFlags::ANIMATED) {
        state |= NodeState::ANIMATING;
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_abi::{Dim, Edges};

    fn loc() -> &'static core::panic::Location<'static> {
        core::panic::Location::caller()
    }

    fn world() -> (UiWorld, NodeId) {
        let w = UiWorld::new();
        let root = w.root();
        (w, root)
    }

    #[test]
    fn children_are_linked_in_insertion_order() {
        let (mut w, root) = world();
        let a = w.insert(root, RawNodeDesc::container(), loc());
        let b = w.insert(root, RawNodeDesc::container(), loc());
        let c = w.insert(root, RawNodeDesc::container(), loc());
        assert_eq!(w.children(root).collect::<Vec<_>>(), vec![a, b, c]);
        assert_eq!(w.node(a).next_sibling, b);
        assert_eq!(w.node(b).prev_sibling, a);
        assert_eq!(w.node(c).prev_sibling, b);
        assert_eq!(w.node(root).first_child, a);
        assert_eq!(w.node(root).last_child, c);
        assert_eq!(w.node(a).depth, 1);
        assert_eq!(w.node(c).depth, 1);
    }

    #[test]
    fn removing_a_middle_child_repairs_the_links() {
        let (mut w, root) = world();
        let a = w.insert(root, RawNodeDesc::container(), loc());
        let b = w.insert(root, RawNodeDesc::container(), loc());
        let c = w.insert(root, RawNodeDesc::container(), loc());
        w.remove(b);
        assert_eq!(w.children(root).collect::<Vec<_>>(), vec![a, c]);
        assert_eq!(w.node(a).next_sibling, c);
        assert_eq!(w.node(c).prev_sibling, a);
        assert_eq!(w.len(), 3, "root + a + c");
        assert!(!w.contains(b));
    }

    #[test]
    fn removing_a_subtree_frees_every_descendant() {
        let (mut w, root) = world();
        let a = w.insert(root, RawNodeDesc::container(), loc());
        let a1 = w.insert(a, RawNodeDesc::container(), loc());
        let a2 = w.insert(a, RawNodeDesc::container(), loc());
        let a21 = w.insert(a2, RawNodeDesc::container(), loc());
        assert_eq!(w.len(), 5);
        w.remove(a);
        assert_eq!(w.len(), 1);
        for id in [a, a1, a2, a21] {
            assert!(!w.contains(id));
        }
    }

    #[test]
    fn scrolling_a_container_translates_its_children_and_clamps() {
        let (mut w, root) = world();
        let container = w.insert(root, RawNodeDesc::container(), loc());
        let child = w.insert(container, RawNodeDesc::container(), loc());
        if let Some(node) = w.get_mut(container) {
            node.state |= NodeState::SCROLLABLE;
            node.rect = Rect::new(0.0, 0.0, 100.0, 100.0);
        }
        if let Some(node) = w.get_mut(child) {
            node.rect = Rect::new(0.0, 0.0, 80.0, 400.0);
        }
        w.apply_rects_from(&FxHashMap::default(), &[container, child], root);

        let before = w.get(child).expect("child").world_rect;
        assert_eq!(before.origin.y, 0.0);

        assert_eq!(w.get(container).expect("container").content_size.y, 400.0);
        assert!(w.set_scroll(container, Vec2::new(0.0, 120.0)));
        let after = w.get(child).expect("child").world_rect;
        assert_eq!(after.origin.y, -120.0, "the content follows the scroll");

        assert!(w.set_scroll(container, Vec2::new(0.0, 9999.0)));
        assert_eq!(w.get(container).expect("container").scroll_offset.y, 300.0);
        let clamped = w.get(child).expect("child").world_rect;
        assert_eq!(clamped.origin.y, -300.0);

        assert!(!w.set_scroll(child, Vec2::new(0.0, 10.0)));
    }

    #[test]
    fn scrolling_by_a_delta_moves_the_content() {
        let (mut w, root) = world();
        let container = w.insert(root, RawNodeDesc::container(), loc());
        let child = w.insert(container, RawNodeDesc::container(), loc());
        if let Some(node) = w.get_mut(container) {
            node.state |= NodeState::SCROLLABLE;
            node.rect = Rect::new(0.0, 0.0, 100.0, 100.0);
        }
        if let Some(node) = w.get_mut(child) {
            node.rect = Rect::new(0.0, 0.0, 80.0, 400.0);
        }
        w.apply_rects_from(&FxHashMap::default(), &[container, child], root);
        assert!(w.scroll_by(container, Vec2::new(0.0, 50.0)));
        assert_eq!(w.get(container).expect("container").scroll_offset.y, 50.0);
        assert_eq!(w.get(child).expect("child").world_rect.origin.y, -50.0);
    }

    #[test]
    fn generations_are_bumped_on_slot_reuse() {
        let (mut w, root) = world();
        let a = w.insert(root, RawNodeDesc::container(), loc());
        w.remove(a);
        let b = w.insert(root, RawNodeDesc::container(), loc());
        assert_ne!(a, b, "a reused slot must get a new generation");
        assert!(!w.contains(a));
        assert!(w.contains(b));
    }

    #[test]
    fn reparenting_preserves_order_and_updates_depth() {
        let (mut w, root) = world();
        let a = w.insert(root, RawNodeDesc::container(), loc());
        let b = w.insert(root, RawNodeDesc::container(), loc());
        let a1 = w.insert(a, RawNodeDesc::container(), loc());
        assert_eq!(w.node(a1).depth, 2);
        w.reparent(a1, b);
        assert_eq!(w.children(root).collect::<Vec<_>>(), vec![a, b]);
        assert_eq!(w.children(b).collect::<Vec<_>>(), vec![a1]);
        assert_eq!(w.node(a1).parent, b);
        assert_eq!(w.node(a1).depth, 2);
    }

    #[test]
    fn reparenting_refuses_to_create_a_cycle() {
        let (mut w, root) = world();
        let a = w.insert(root, RawNodeDesc::container(), loc());
        let b = w.insert(a, RawNodeDesc::container(), loc());
        w.reparent(a, b);
        assert_eq!(w.node(a).parent, root, "cycle must be refused");
        assert_eq!(w.node(b).parent, a);
    }

    #[test]
    fn a_fixed_clipping_container_becomes_a_relayout_boundary() {
        let (mut w, root) = world();
        let card = w.insert(
            root,
            RawNodeDesc::container()
                .size(320.0, 200.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        assert!(w.node(card).is_relayout_boundary());
        let free = w.insert(root, RawNodeDesc::container(), loc());
        assert!(!w.node(free).is_relayout_boundary());
    }

    #[test]
    fn layout_dirt_stops_at_the_nearest_boundary() {
        let (mut w, root) = world();
        let card = w.insert(
            root,
            RawNodeDesc::container()
                .size(320.0, 200.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let inner = w.insert(card, RawNodeDesc::container(), loc());
        let label = w.insert(inner, RawNodeDesc::text(), loc());
        w.clear_dirty();

        w.mark_layout_dirty(label);
        let dirty = w.layout_dirty_snapshot();
        assert!(dirty.contains(&label));
        assert!(dirty.contains(&inner));
        assert!(dirty.contains(&card));
        assert!(!dirty.contains(&root), "root must not be dirtied");
        assert!(w.stats().nodes_visited <= 4);

        let boundaries = w.dirty_boundaries();
        assert_eq!(boundaries, vec![card]);
        assert!(w.layout_dirty_snapshot().is_empty());
    }

    #[test]
    fn paint_dirt_never_propagates() {
        let (mut w, root) = world();
        let card = w.insert(
            root,
            RawNodeDesc::container()
                .size(100.0, 100.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let label = w.insert(card, RawNodeDesc::text(), loc());
        w.clear_dirty();
        w.mark_paint_dirty(label);
        let stats = w.stats();
        assert_eq!(stats.paint_dirty, 1);
        assert_eq!(stats.layout_dirty, 0);
        assert!(!stats.topology_dirty);
    }

    #[test]
    fn clips_fold_through_the_ancestor_chain() {
        let (mut w, root) = world();
        let outer = w.insert(
            root,
            RawNodeDesc::container()
                .size(400.0, 400.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let inner = w.insert(
            outer,
            RawNodeDesc::container()
                .size(200.0, 200.0)
                .radius(12.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let leaf = w.insert(inner, RawNodeDesc::container(), loc());

        let mut rects = FxHashMap::default();
        rects.insert(root, Rect::new(0.0, 0.0, 800.0, 600.0));
        rects.insert(outer, Rect::new(10.0, 10.0, 400.0, 400.0));
        rects.insert(inner, Rect::new(20.0, 20.0, 200.0, 200.0));
        rects.insert(leaf, Rect::new(5.0, 5.0, 50.0, 50.0));
        w.apply_rects(&rects);

        let leaf_node = w.node(leaf);
        assert_eq!(leaf_node.world_rect, Rect::new(35.0, 35.0, 50.0, 50.0));
        let clip = leaf_node.clip.expect("clipped");
        assert_eq!(clip, Rect::new(30.0, 30.0, 200.0, 200.0));
        let rounded = leaf_node.rounded_clips[0].expect("rounded clip");
        assert_eq!(rounded.radii, [12.0; 4]);
        assert_eq!(rounded.rect, Rect::new(30.0, 30.0, 200.0, 200.0));
    }

    #[test]
    fn a_third_nested_rounded_clip_is_folded_into_the_second_slot() {
        let (mut w, root) = world();
        let build = |w: &mut UiWorld, parent, size: f32, radius: f32| {
            w.insert(
                parent,
                RawNodeDesc::container()
                    .size(size, size)
                    .radius(radius)
                    .flags(NodeFlags::CLIP),
                loc(),
            )
        };
        let outer = build(&mut w, root, 400.0, 40.0);
        let middle = build(&mut w, outer, 380.0, 16.0);
        let inner = build(&mut w, middle, 360.0, 8.0);
        let leaf = w.insert(inner, RawNodeDesc::container(), loc());

        let mut rects = FxHashMap::default();
        rects.insert(root, Rect::new(0.0, 0.0, 800.0, 600.0));
        rects.insert(outer, Rect::new(0.0, 0.0, 400.0, 400.0));
        rects.insert(middle, Rect::new(10.0, 10.0, 380.0, 380.0));
        rects.insert(inner, Rect::new(20.0, 20.0, 360.0, 360.0));
        rects.insert(leaf, Rect::new(0.0, 0.0, 10.0, 10.0));
        w.apply_rects(&rects);

        let slots = w.node(leaf).rounded_clips;
        assert_eq!(slots[0].expect("inner").radii, [8.0; 4]);
        let folded = slots[1].expect("middle slot kept");
        assert_eq!(folded.rect, Rect::new(10.0, 10.0, 380.0, 380.0));
        assert_eq!(folded.radii, [30.0; 4]);
    }

    #[test]
    fn portals_escape_ancestor_clips() {
        let (mut w, root) = world();
        let panel = w.insert(
            root,
            RawNodeDesc::container()
                .size(100.0, 100.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let portal = w.insert(panel, RawNodeDesc::container().tag(NodeTag::Portal), loc());
        let mut rects = FxHashMap::default();
        rects.insert(root, Rect::new(0.0, 0.0, 800.0, 600.0));
        rects.insert(panel, Rect::new(0.0, 0.0, 100.0, 100.0));
        rects.insert(portal, Rect::new(500.0, 500.0, 80.0, 80.0));
        w.apply_rects(&rects);
        assert!(
            w.node(portal).clip.is_none(),
            "a portal must not be clipped"
        );
    }

    #[test]
    fn text_is_stored_once_and_dedups() {
        let (mut w, root) = world();
        let label = w.insert(root, RawNodeDesc::text(), loc());
        w.set_text(label, "hello");
        w.clear_dirty();
        w.set_text(label, "hello");
        let stats = w.stats();
        assert_eq!(stats.layout_dirty, 0);
        assert_eq!(w.text(label), Some("hello"));
    }

    #[test]
    fn walk_visits_every_node_once_in_pre_order() {
        let (mut w, root) = world();
        let a = w.insert(root, RawNodeDesc::container(), loc());
        let a1 = w.insert(a, RawNodeDesc::container(), loc());
        let b = w.insert(root, RawNodeDesc::container(), loc());
        let visited: Vec<NodeId> = w.walk(root).collect();
        assert_eq!(visited.len(), 4);
        assert_eq!(visited[0], root);
        assert!(visited.contains(&a1));
        assert!(visited.contains(&b));
    }

    #[test]
    fn walk_yields_siblings_in_insertion_order() {
        let (mut w, root) = world();
        let a = w.insert(root, RawNodeDesc::container(), loc());
        let b = w.insert(root, RawNodeDesc::container(), loc());
        let c = w.insert(root, RawNodeDesc::container(), loc());
        let visited: Vec<NodeId> = w.walk(root).collect();
        assert_eq!(
            visited,
            vec![root, a, b, c],
            "siblings must be visited left-to-right"
        );
    }

    #[test]
    fn walk_yields_a_whole_subtree_before_the_next_sibling() {
        let (mut w, root) = world();
        let a = w.insert(root, RawNodeDesc::container(), loc());
        let a1 = w.insert(a, RawNodeDesc::container(), loc());
        let a2 = w.insert(a, RawNodeDesc::container(), loc());
        let b = w.insert(root, RawNodeDesc::container(), loc());
        let visited: Vec<NodeId> = w.walk(root).collect();
        assert_eq!(visited, vec![root, a, a1, a2, b]);
    }

    #[test]
    fn an_incremental_refold_keeps_the_ancestor_clip_chain() {
        let (mut w, root) = world();
        let outer = w.insert(
            root,
            RawNodeDesc::container()
                .size(100.0, 100.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let inner = w.insert(
            outer,
            RawNodeDesc::container()
                .size(400.0, 400.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let leaf = w.insert(inner, RawNodeDesc::container(), loc());

        let mut rects = FxHashMap::default();
        rects.insert(root, Rect::new(0.0, 0.0, 800.0, 600.0));
        rects.insert(outer, Rect::new(10.0, 10.0, 100.0, 100.0));
        rects.insert(inner, Rect::new(0.0, 0.0, 400.0, 400.0));
        rects.insert(leaf, Rect::new(0.0, 0.0, 50.0, 50.0));
        w.apply_rects(&rects);

        let full = w.node(leaf).clip.expect("clipped");
        assert_eq!(full, Rect::new(10.0, 10.0, 100.0, 100.0));

        let mut changed = FxHashMap::default();
        changed.insert(inner, Rect::new(0.0, 0.0, 400.0, 400.0));
        changed.insert(leaf, Rect::new(0.0, 0.0, 50.0, 50.0));
        w.apply_rects_from(&changed, &[inner, leaf], inner);

        let incremental = w.node(leaf).clip.expect("still clipped");
        assert_eq!(
            incremental, full,
            "the incremental refold dropped the ancestor clip chain"
        );
    }

    #[test]
    fn an_incremental_refold_keeps_the_ancestor_rounded_clips() {
        let (mut w, root) = world();
        let outer = w.insert(
            root,
            RawNodeDesc::container()
                .size(400.0, 400.0)
                .radius(12.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let inner = w.insert(
            outer,
            RawNodeDesc::container()
                .size(200.0, 200.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let leaf = w.insert(inner, RawNodeDesc::container(), loc());

        let mut rects = FxHashMap::default();
        rects.insert(root, Rect::new(0.0, 0.0, 800.0, 600.0));
        rects.insert(outer, Rect::new(10.0, 10.0, 400.0, 400.0));
        rects.insert(inner, Rect::new(0.0, 0.0, 200.0, 200.0));
        rects.insert(leaf, Rect::new(0.0, 0.0, 50.0, 50.0));
        w.apply_rects(&rects);
        assert_eq!(
            w.node(leaf).rounded_clips[0].expect("rounded").radii,
            [12.0; 4]
        );

        let mut changed = FxHashMap::default();
        changed.insert(inner, Rect::new(0.0, 0.0, 200.0, 200.0));
        changed.insert(leaf, Rect::new(0.0, 0.0, 50.0, 50.0));
        w.apply_rects_from(&changed, &[inner, leaf], inner);

        assert_eq!(
            w.node(leaf).rounded_clips[0].expect("rounded").radii,
            [12.0; 4],
            "the incremental refold dropped the ancestor rounded clip"
        );
    }

    #[test]
    fn dirty_boundaries_never_repeat_a_boundary() {
        let (mut w, root) = world();
        let a = w.insert(
            root,
            RawNodeDesc::container()
                .size(100.0, 100.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let b = w.insert(
            root,
            RawNodeDesc::container()
                .size(100.0, 100.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let a_leaf = w.insert(a, RawNodeDesc::text(), loc());
        let a_leaf2 = w.insert(a, RawNodeDesc::text(), loc());
        let b_leaf = w.insert(b, RawNodeDesc::text(), loc());

        w.mark_layout_dirty(a_leaf);
        w.mark_layout_dirty(a_leaf2);
        w.mark_layout_dirty(b_leaf);

        let boundaries = w.dirty_boundaries();
        let mut unique = boundaries.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(
            boundaries.len(),
            unique.len(),
            "the same boundary was listed twice: {boundaries:?}"
        );
        assert!(boundaries.contains(&a));
        assert!(boundaries.contains(&b));
    }

    #[test]
    fn dirty_levels_are_ordered() {
        assert!(DirtyLevel::Topology > DirtyLevel::Layout);
        assert!(DirtyLevel::Layout > DirtyLevel::Paint);
        assert_eq!(
            DirtyLevel::Clean.max(DirtyLevel::Layout),
            DirtyLevel::Layout
        );
        assert_eq!(
            DirtyLevel::Topology.max(DirtyLevel::Paint),
            DirtyLevel::Topology
        );
    }

    #[test]
    fn edge_values_do_not_leak_into_the_tree() {
        let (mut w, root) = world();
        let a = w.insert(
            root,
            RawNodeDesc::container()
                .padding(Edges::all(4.0))
                .width(Dim::percent(50.0)),
            loc(),
        );
        assert_eq!(w.children(root).count(), 1);
        assert!(w.contains(a));
        assert_eq!(w.node(a).desc.padding.left, 4.0);
    }

    #[test]
    fn set_desc_synchronizes_all_runtime_state_flags() {
        let (mut w, root) = world();
        let a = w.insert(root, RawNodeDesc::container(), loc());
        assert!(!w.node(a).state.contains(NodeState::CLIPS_CHILDREN));
        assert!(!w.node(a).state.contains(NodeState::RELAYOUT_BOUNDARY));

        w.set_desc(
            a,
            RawNodeDesc::container()
                .size(120.0, 80.0)
                .flags(NodeFlags::CLIP | NodeFlags::SCROLL_Y),
        );
        let state = w.node(a).state;
        assert!(state.contains(NodeState::CLIPS_CHILDREN));
        assert!(state.contains(NodeState::SCROLLABLE));
        assert!(state.contains(NodeState::RELAYOUT_BOUNDARY));
    }

    #[test]
    fn fold_clips_ignores_hidden_children_and_clamps_scroll_offset() {
        let (mut w, root) = world();
        let scroller = w.insert(
            root,
            RawNodeDesc::container()
                .size(100.0, 100.0)
                .flags(NodeFlags::CLIP | NodeFlags::SCROLL_Y),
            loc(),
        );
        let visible_child = w.insert(scroller, RawNodeDesc::container().size(100.0, 150.0), loc());
        let hidden_child = w.insert(
            scroller,
            RawNodeDesc::container()
                .size(100.0, 900.0)
                .flags(NodeFlags::HIDDEN),
            loc(),
        );
        w.node_mut(scroller).scroll_offset = Vec2::new(0.0, 400.0);

        let mut rects = FxHashMap::default();
        rects.insert(root, Rect::new(0.0, 0.0, 200.0, 200.0));
        rects.insert(scroller, Rect::new(0.0, 0.0, 100.0, 100.0));
        rects.insert(visible_child, Rect::new(0.0, 0.0, 100.0, 150.0));
        rects.insert(hidden_child, Rect::new(0.0, 0.0, 100.0, 900.0));
        w.apply_rects(&rects);

        assert_eq!(w.node(scroller).content_size, Vec2::new(100.0, 150.0));
        assert_eq!(w.node(scroller).scroll_offset, Vec2::new(0.0, 50.0));
    }

    #[test]
    fn sync_children_order_reorders_and_stays_clean_when_unchanged() {
        let (mut w, root) = world();
        let a = w.insert(root, RawNodeDesc::container(), loc());
        let b = w.insert(root, RawNodeDesc::container(), loc());
        let c = w.insert(root, RawNodeDesc::container(), loc());
        w.clear_dirty();

        assert!(!w.sync_children_order(root, &[a, b, c]));
        assert!(!w.topology_dirty());
        assert!(w.layout_dirty.is_empty());
        assert!(w.paint_dirty.is_empty());

        assert!(w.sync_children_order(root, &[c, a, b]));
        assert!(w.topology_dirty());
        assert!(!w.layout_dirty.is_empty());
        assert!(!w.paint_dirty.is_empty());
        let children: Vec<NodeId> = w.children(root).collect();
        assert_eq!(children, vec![c, a, b]);
        assert_eq!(w.node(root).first_child, c);
        assert_eq!(w.node(root).last_child, b);
        assert!(w.node(c).prev_sibling.is_null());
        assert_eq!(w.node(c).next_sibling, a);
        assert_eq!(w.node(a).prev_sibling, c);
        assert_eq!(w.node(a).next_sibling, b);
        assert_eq!(w.node(b).prev_sibling, a);
        assert!(w.node(b).next_sibling.is_null());

        w.clear_dirty();
        assert!(!w.sync_children_order(root, &[c, a, b]));
        assert!(!w.topology_dirty());
        assert!(w.layout_dirty.is_empty());
    }

    #[test]
    #[should_panic(expected = "stale or removed SlotMap key")]
    fn node_panics_with_stale_id_context() {
        let (mut w, root) = world();
        let child = w.insert(root, RawNodeDesc::container().size(10.0, 10.0), loc());
        w.remove(child);
        let _ = w.node(child);
    }

    #[test]
    #[should_panic(expected = "stale or removed SlotMap key")]
    fn node_mut_panics_with_stale_id_context() {
        let (mut w, root) = world();
        let child = w.insert(root, RawNodeDesc::container().size(10.0, 10.0), loc());
        w.remove(child);
        let _ = w.node_mut(child);
    }

    #[test]
    fn set_desc_paint_only_changes_mark_paint_dirty_without_layout_dirty() {
        let (mut w, root) = world();
        let base = RawNodeDesc::container()
            .size(160.0, 90.0)
            .flags(NodeFlags::CLIP);
        let card = w.insert(root, base, loc());
        w.clear_dirty();

        let mut paint_updated = base;
        paint_updated.fill = unbound_abi::pack_rgba8([32, 64, 96, 255]);
        paint_updated.border_color = unbound_abi::pack_rgba8([255, 255, 255, 128]);
        paint_updated.opacity = 0.75;
        paint_updated.flags |= NodeFlags::FILL_RGBA.bits() | NodeFlags::BORDER_RGBA.bits();
        w.set_desc(card, paint_updated);

        let stats = w.stats();
        assert_eq!(
            stats.paint_dirty, 1,
            "paint-only update must mark paint_dirty"
        );
        assert_eq!(
            stats.layout_dirty, 0,
            "paint-only update must not mark layout_dirty"
        );
        assert!(!stats.topology_dirty);

        w.clear_dirty();
        let mut padding_updated = paint_updated;
        padding_updated.padding = Edges::all(12.0);
        w.set_desc(card, padding_updated);
        assert!(
            w.stats().layout_dirty > 0,
            "padding change must mark layout_dirty"
        );

        w.clear_dirty();
        let mut font_updated = padding_updated;
        font_updated.font_size = 18.0;
        w.set_desc(card, font_updated);
        assert!(
            w.stats().layout_dirty > 0,
            "font_size change must mark layout_dirty"
        );

        w.clear_dirty();
        let mut border_updated = font_updated;
        border_updated.border_width = 2.0;
        w.set_desc(card, border_updated);
        assert!(
            w.stats().layout_dirty > 0,
            "border_width change must mark layout_dirty"
        );
    }

    #[test]
    fn set_desc_outline_fields_mark_paint_dirty_without_layout_dirty() {
        let (mut w, root) = world();
        let base = RawNodeDesc::container()
            .size(160.0, 90.0)
            .flags(NodeFlags::CLIP);
        let card = w.insert(root, base, loc());

        w.clear_dirty();
        let mut color_updated = base;
        color_updated.outline_color = unbound_abi::pack_rgba8([0, 120, 212, 255]);
        color_updated.flags |= NodeFlags::OUTLINE_RGBA.bits();
        w.set_desc(card, color_updated);
        let stats = w.stats();
        assert_eq!(
            stats.layout_dirty, 0,
            "outline_color change must not mark layout_dirty"
        );
        assert!(
            !stats.topology_dirty,
            "outline_color change must not mark topology_dirty"
        );
        assert_eq!(
            stats.paint_dirty, 1,
            "outline_color change must mark paint_dirty"
        );

        w.clear_dirty();
        let mut width_updated = color_updated;
        width_updated.outline_width = 2.0;
        w.set_desc(card, width_updated);
        let stats = w.stats();
        assert_eq!(
            stats.layout_dirty, 0,
            "outline_width change must not mark layout_dirty"
        );
        assert!(
            !stats.topology_dirty,
            "outline_width change must not mark topology_dirty"
        );
        assert_eq!(
            stats.paint_dirty, 1,
            "outline_width change must mark paint_dirty"
        );

        w.clear_dirty();
        let mut offset_updated = width_updated;
        offset_updated.outline_offset = 1.5;
        w.set_desc(card, offset_updated);
        let stats = w.stats();
        assert_eq!(
            stats.layout_dirty, 0,
            "outline_offset change must not mark layout_dirty"
        );
        assert!(
            !stats.topology_dirty,
            "outline_offset change must not mark topology_dirty"
        );
        assert_eq!(
            stats.paint_dirty, 1,
            "outline_offset change must mark paint_dirty"
        );

        w.clear_dirty();
        let mut z_updated = offset_updated;
        z_updated.outline_z_offset = unbound_abi::OUTLINE_Z_ELEVATED.as_u16_clamped();
        w.set_desc(card, z_updated);
        let stats = w.stats();
        assert_eq!(
            stats.layout_dirty, 0,
            "outline_z_offset change must not mark layout_dirty"
        );
        assert!(
            !stats.topology_dirty,
            "outline_z_offset change must not mark topology_dirty"
        );
        assert_eq!(
            stats.paint_dirty, 1,
            "outline_z_offset change must mark paint_dirty"
        );
    }

    #[test]
    fn mark_layout_dirty_short_circuits_at_already_dirty_ancestor() {
        let (mut w, root) = world();
        let card = w.insert(
            root,
            RawNodeDesc::container()
                .size(320.0, 200.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let level1 = w.insert(card, RawNodeDesc::container(), loc());
        let level2 = w.insert(level1, RawNodeDesc::container(), loc());
        let level3 = w.insert(level2, RawNodeDesc::container(), loc());
        let leaf_a = w.insert(level3, RawNodeDesc::text(), loc());
        let leaf_b = w.insert(level3, RawNodeDesc::text(), loc());
        w.clear_dirty();

        w.mark_layout_dirty(leaf_a);
        assert_eq!(w.stats().nodes_visited, 4);

        w.mark_layout_dirty(leaf_a);
        assert_eq!(w.stats().nodes_visited, 0);

        w.mark_layout_dirty(leaf_b);
        assert_eq!(w.stats().nodes_visited, 1);

        let boundaries = w.dirty_boundaries();
        assert_eq!(boundaries, vec![card]);
        assert!(w.dirty_boundaries().is_empty());
    }

    #[test]
    fn dirty_boundaries_handles_reparented_dirty_node_without_missing_new_boundary() {
        let (mut w, root) = world();
        let boundary_a = w.insert(
            root,
            RawNodeDesc::container()
                .size(200.0, 200.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let boundary_b = w.insert(
            root,
            RawNodeDesc::container()
                .size(200.0, 200.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let leaf = w.insert(boundary_a, RawNodeDesc::text(), loc());
        w.clear_dirty();

        w.mark_layout_dirty(leaf);
        w.reparent(leaf, boundary_b);

        let boundaries = w.dirty_boundaries();
        assert!(boundaries.contains(&boundary_a));
        assert!(boundaries.contains(&boundary_b));
        assert_eq!(boundaries.len(), 2);
    }

    #[test]
    fn rounded_clip_canonicalizes_and_preserves_corner_n() {
        let default_clip = RoundedClip::default();
        assert!((default_clip.corner_n - CORNER_N_ROUND).abs() < 1e-6);

        let ios_clip = RoundedClip::new(Rect::new(0.0, 0.0, 100.0, 100.0), [12.0; 4], 4.5);
        assert!((ios_clip.corner_n - 4.5).abs() < 1e-6);

        let nan_clip = RoundedClip::new(Rect::new(0.0, 0.0, 100.0, 100.0), [12.0; 4], f32::NAN);
        assert!((nan_clip.corner_n - CORNER_N_ROUND).abs() < 1e-6);
    }

    #[test]
    fn wave40_stale_node_ids_and_non_finite_scroll_do_not_panic_or_leak() {
        let (mut w, root) = world();
        let child = w.insert(root, RawNodeDesc::container(), loc());
        w.remove(child);

        assert_eq!(w.ancestors(child).count(), 0);
        assert_eq!(w.walk(child).count(), 0);
        w.set_text(child, "stale text");
        assert!(w.text(child).is_none());

        let detached = w.insert(child, RawNodeDesc::container(), loc());
        assert_eq!(w.root(), root, "stale parent must not overwrite root");
        assert!(w.node(detached).parent.is_null());

        let scroller = w.insert(
            root,
            RawNodeDesc::container()
                .size(100.0, 100.0)
                .flags(NodeFlags::SCROLL_Y | NodeFlags::CLIP),
            loc(),
        );
        let content = w.insert(scroller, RawNodeDesc::container().size(100.0, 500.0), loc());
        let mut rects = FxHashMap::default();
        rects.insert(root, Rect::new(0.0, 0.0, 400.0, 400.0));
        rects.insert(scroller, Rect::new(0.0, 0.0, 100.0, 100.0));
        rects.insert(content, Rect::new(0.0, 0.0, 100.0, 500.0));
        w.apply_rects(&rects);

        assert!(!w.set_scroll(scroller, Vec2::new(f32::NAN, f32::NAN)));
        assert!(w.set_scroll(scroller, Vec2::new(0.0, 120.0)));
        assert!((w.node(scroller).scroll_offset.y - 120.0).abs() < 1e-4);
        assert!(w.set_scroll(scroller, Vec2::new(f32::NEG_INFINITY, f32::INFINITY)));
        assert!((w.node(scroller).scroll_offset.y - 0.0).abs() < 1e-4);
    }

    #[test]
    fn render_transform_updates_only_paint_and_transform_without_layout() {
        let (mut w, root) = world();
        let hud = w.insert(
            root,
            RawNodeDesc::container()
                .size(400.0, 200.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let badge = w.insert(hud, RawNodeDesc::container().size(80.0, 24.0), loc());

        let mut rects = FxHashMap::default();
        rects.insert(root, Rect::new(0.0, 0.0, 1280.0, 720.0));
        rects.insert(hud, Rect::new(20.0, 20.0, 400.0, 200.0));
        rects.insert(badge, Rect::new(10.0, 10.0, 80.0, 24.0));
        w.apply_rects(&rects);
        w.clear_dirty();

        let mut taffy_layout_runs = 0u32;
        for frame in 1..=60 {
            let transform = RenderTransform::IDENTITY
                .with_translation(Vec2::new(frame as f32 * 2.0, -(frame as f32)))
                .with_scale(Vec2::new(1.0 + frame as f32 * 0.01, 1.0))
                .with_rotation(frame as f32 * 0.05)
                .with_anchor(Vec2::new(0.5, 0.5));
            assert!(w.set_render_transform(badge, transform));

            let stats = w.stats();
            assert_eq!(stats.paint_dirty, 1);
            assert_eq!(stats.transform_dirty, 1);
            assert_eq!(stats.layout_dirty, 0);
            assert_eq!(stats.child_dirty, 0);
            assert!(!stats.topology_dirty);
            assert_eq!(w.dirty_flags(badge), DirtyFlags::PAINT);
            assert_eq!(w.dirty_flags(hud), DirtyFlags::EMPTY);
            assert_eq!(w.dirty_flags(root), DirtyFlags::EMPTY);
            assert!(w.has_transform_dirty(badge));

            if w.topology_dirty() || !w.dirty_boundaries().is_empty() {
                taffy_layout_runs += 1;
            }

            let expected_affine = transform.to_affine(w.node(badge).world_rect);
            assert_eq!(w.render_transform_affine(badge), expected_affine);
            assert!(w.take_transform_dirty().contains(&badge));
            assert!(w.take_paint_dirty().contains(&badge));
            assert!(w.stats().is_idle());
        }

        assert_eq!(
            taffy_layout_runs, 0,
            "RenderTransform updates must never trigger taffy Flexbox layout"
        );

        let current = w.render_transform(badge);
        assert!(!w.set_render_transform(badge, current));
        assert!(w.stats().is_idle());

        assert!(w.clear_render_transform(badge));
        assert_eq!(w.render_transform(badge), RenderTransform::IDENTITY);
        assert_eq!(w.render_transform_affine(badge), Affine2::IDENTITY);
        assert_eq!(w.stats().layout_dirty, 0);
    }

    #[test]
    fn three_level_dirty_flags_paint_layout_child_propagation() {
        let (mut w, root) = world();
        let left_panel = w.insert(
            root,
            RawNodeDesc::container()
                .size(320.0, 200.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let right_panel = w.insert(
            root,
            RawNodeDesc::container()
                .size(320.0, 200.0)
                .flags(NodeFlags::CLIP),
            loc(),
        );
        let inner = w.insert(left_panel, RawNodeDesc::container(), loc());
        let label = w.insert(inner, RawNodeDesc::text(), loc());
        w.clear_dirty();

        w.mark_paint_dirty(label);
        assert_eq!(w.dirty_flags(label), DirtyFlags::PAINT);
        assert_eq!(w.dirty_flags(inner), DirtyFlags::EMPTY);
        assert_eq!(w.dirty_flags(left_panel), DirtyFlags::EMPTY);
        assert_eq!(w.dirty_flags(root), DirtyFlags::EMPTY);
        w.clear_dirty();

        w.mark_layout_dirty(label);
        assert_eq!(w.dirty_flags(label), DirtyFlags::LAYOUT);
        assert_eq!(w.dirty_flags(inner), DirtyFlags::LAYOUT | DirtyFlags::CHILD);
        assert_eq!(
            w.dirty_flags(left_panel),
            DirtyFlags::LAYOUT | DirtyFlags::CHILD
        );
        assert_eq!(w.dirty_flags(root), DirtyFlags::CHILD);
        assert_eq!(w.dirty_flags(right_panel), DirtyFlags::EMPTY);
        assert_eq!(w.child_dirty_snapshot(), vec![root, left_panel, inner]);
        assert_eq!(w.dirty_boundaries(), vec![left_panel]);
        w.clear_dirty();

        w.mark_child_dirty(inner);
        assert_eq!(w.dirty_flags(inner), DirtyFlags::CHILD);
        assert_eq!(w.dirty_flags(left_panel), DirtyFlags::CHILD);
        assert_eq!(w.dirty_flags(root), DirtyFlags::CHILD);
        assert_eq!(w.stats().layout_dirty, 0);
        assert_eq!(w.stats().paint_dirty, 0);
        assert!(w.take_child_dirty().contains(&root));
        assert!(w.stats().is_idle());
    }

    #[test]
    fn volatile_node_bypasses_parent_layout_cache_on_every_frame() {
        let (mut w, root) = world();
        let hud_layer = w.insert(root, RawNodeDesc::container(), loc());
        let hp_bar = w.insert(hud_layer, RawNodeDesc::container().size(180.0, 16.0), loc());
        let damage_text = w.insert(hud_layer, RawNodeDesc::text(), loc());
        w.clear_dirty();

        assert!(w.set_volatile(hp_bar, true));
        assert!(w.set_volatile(damage_text, true));
        assert!(!w.set_volatile(hp_bar, true));
        assert!(w.is_volatile(hp_bar));
        assert_eq!(w.volatile_count(), 2);

        for frame in 1..=10 {
            assert_eq!(w.flush_volatile_paint(), 2);
            w.set_text(damage_text, format!("-{}", frame * 42));
            w.mark_layout_dirty(hp_bar);
            let _ = w.set_render_transform(
                damage_text,
                RenderTransform::from_translation(Vec2::new(0.0, -(frame as f32) * 3.0)),
            );

            assert_eq!(w.stats().layout_dirty, 0);
            assert_eq!(w.stats().child_dirty, 0);
            assert!(w.dirty_boundaries().is_empty());
            assert_eq!(w.dirty_flags(hud_layer), DirtyFlags::EMPTY);
            assert_eq!(w.dirty_flags(root), DirtyFlags::EMPTY);

            let paint = w.take_paint_dirty();
            assert!(paint.contains(&hp_bar));
            assert!(paint.contains(&damage_text));
            let _ = w.take_transform_dirty();
            assert!(w.stats().is_idle());
        }

        w.remove(damage_text);
        assert_eq!(w.volatile_count(), 1);
        assert!(w.set_volatile(hp_bar, false));
        assert_eq!(w.volatile_count(), 0);
        w.clear_dirty();
        w.mark_layout_dirty(hp_bar);
        assert!(w.dirty_flags(hud_layer).contains(DirtyFlags::LAYOUT));
        assert!(w.dirty_flags(root).contains(DirtyFlags::CHILD));
    }
}
