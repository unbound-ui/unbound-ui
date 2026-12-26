use std::collections::{BTreeMap, HashMap};

use unbound_abi::{LayerOverflow, LayerTier, LocalSlot, PackedZ, pack_layer_z};
use unbound_gpu::MAX_BACKDROP_TIERS;
use unbound_math::Rect;

pub type OverlayNodeKey = u64;

pub const OWNED_POPUP_NEST_STRIDE: u16 = 160;
pub const TRANSIENT_POPUP_NEST_STRIDE: u16 = 32;
pub const STAGE_CHROME_NEST_STRIDE: u16 = 64;
pub const GLOBAL_ISLAND_NEST_STRIDE: u16 = 16;

#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct AllocationInput {
    pub(crate) tier: LayerTier,
    pub(crate) slot: LocalSlot,
    pub(crate) owner: Option<OverlayNodeKey>,
    pub(crate) bounds: Rect,
    pub(crate) wants_backdrop: bool,
    pub(crate) dismiss_group: u16,
}

impl AllocationInput {
    #[inline]
    #[must_use]
    pub(crate) const fn new(tier: LayerTier, slot: LocalSlot) -> Self {
        Self {
            tier,
            slot,
            owner: None,
            bounds: Rect::new(0.0, 0.0, 0.0, 0.0),
            wants_backdrop: false,
            dismiss_group: 0,
        }
    }

    #[inline]
    #[must_use]
    pub(crate) const fn with_owner(mut self, owner: Option<OverlayNodeKey>) -> Self {
        self.owner = owner;
        self
    }

    #[inline]
    #[must_use]
    pub(crate) const fn with_bounds(mut self, bounds: Rect) -> Self {
        self.bounds = bounds;
        self
    }

    #[inline]
    #[must_use]
    pub(crate) const fn with_backdrop(mut self, wants_backdrop: bool) -> Self {
        self.wants_backdrop = wants_backdrop;
        self
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct LayerEntryPlan {
    pub packed_z: PackedZ,
    pub backdrop_split_z: Option<u16>,
    pub hit_z: u16,
    pub dismiss_rank: u16,
    pub backdrop_degraded: bool,
    pub tier: LayerTier,
    pub slot: LocalSlot,
    pub generation: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackdropDegradationRecord {
    pub key: OverlayNodeKey,
    pub tier: LayerTier,
    pub slot: LocalSlot,
    pub attempted_split_z: u16,
    pub reason: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayerPlan {
    allocations: BTreeMap<OverlayNodeKey, LayerEntryPlan>,
    split_tiers: Vec<u16>,
    degradations: Vec<BackdropDegradationRecord>,
}

impl LayerPlan {
    #[inline]
    #[must_use]
    pub fn get(&self, key: OverlayNodeKey) -> Option<&LayerEntryPlan> {
        self.allocations.get(&key)
    }

    #[inline]
    #[must_use]
    pub fn packed_z(&self, key: OverlayNodeKey) -> Option<PackedZ> {
        self.allocations.get(&key).map(|e| e.packed_z)
    }

    #[inline]
    #[must_use]
    pub fn z_base(&self, key: OverlayNodeKey) -> Option<u16> {
        self.allocations.get(&key).map(|e| e.packed_z.raw())
    }

    #[inline]
    #[must_use]
    pub fn backdrop_split_z(&self, key: OverlayNodeKey) -> Option<u16> {
        self.allocations.get(&key).and_then(|e| e.backdrop_split_z)
    }

    #[inline]
    #[must_use]
    pub fn hit_z(&self, key: OverlayNodeKey) -> Option<u16> {
        self.allocations.get(&key).map(|e| e.hit_z)
    }

    #[inline]
    #[must_use]
    pub fn dismiss_rank(&self, key: OverlayNodeKey) -> Option<u16> {
        self.allocations.get(&key).map(|e| e.dismiss_rank)
    }

    #[inline]
    #[must_use]
    pub fn is_backdrop_degraded(&self, key: OverlayNodeKey) -> bool {
        self.allocations
            .get(&key)
            .is_some_and(|e| e.backdrop_degraded)
    }

    #[inline]
    #[must_use]
    pub fn split_tiers(&self) -> &[u16] {
        &self.split_tiers
    }

    #[inline]
    #[must_use]
    pub fn degradations(&self) -> &[BackdropDegradationRecord] {
        &self.degradations
    }

    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.allocations.len()
    }

    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.allocations.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&OverlayNodeKey, &LayerEntryPlan)> {
        self.allocations.iter()
    }
}

#[derive(Copy, Clone, Debug)]
struct ResolvedCoords {
    tier: LayerTier,
    generation: u8,
    slot: LocalSlot,
    local_offset: u16,
    packed_z: PackedZ,
    is_leaf_popup: bool,
}

#[derive(Copy, Clone, Debug)]
struct Registration {
    key: OverlayNodeKey,
    spec: AllocationInput,
    order: usize,
}

#[derive(Clone, Debug, Default)]
pub struct LayerAllocator {
    entries: Vec<Registration>,
    index_by_key: HashMap<OverlayNodeKey, usize>,
}

impl LayerAllocator {
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    #[must_use]
    pub const fn tier_and_slot_for_overlay_kind(
        kind: unbound_widgets::overlay::OverlayKind,
        z_band_override: Option<LayerTier>,
    ) -> (LayerTier, LocalSlot) {
        if matches!(z_band_override, Some(LayerTier::TopMost)) {
            return (LayerTier::TopMost, LocalSlot::DragProxy);
        }
        let tier = kind.default_layer_tier();
        let slot = match tier {
            LayerTier::ModalStack => LocalSlot::Backdrop,
            LayerTier::GlobalNotice => LocalSlot::NoticeHost,
            LayerTier::TopMost => LocalSlot::Tooltip,
            LayerTier::Flow
            | LayerTier::PageChrome
            | LayerTier::ImmersiveStage
            | LayerTier::GlobalIsland
            | LayerTier::TransientPopup => LocalSlot::Body,
        };
        (tier, slot)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.index_by_key.clear();
    }

    pub(crate) fn register(&mut self, key: OverlayNodeKey, spec: AllocationInput) {
        if let Some(&idx) = self.index_by_key.get(&key) {
            self.entries[idx].spec = spec;
        } else {
            let order = self.entries.len();
            self.index_by_key.insert(key, order);
            self.entries.push(Registration { key, spec, order });
        }
    }

    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn allocate(self) -> Result<LayerPlan, LayerOverflow> {
        let count = self.entries.len();
        if count == 0 {
            return Ok(LayerPlan::default());
        }

        let mut has_child = vec![false; count];
        for entry in &self.entries {
            if let Some(owner_key) = entry.spec.owner {
                if let Some(&owner_idx) = self.index_by_key.get(&owner_key) {
                    if owner_idx != entry.order {
                        has_child[owner_idx] = true;
                    }
                }
            }
        }

        let mut next_gen: [u8; 8] = [0; 8];
        let mut next_notice_offset: u16 = 0;
        let mut next_drag_proxy_offset: u16 = 0;
        let mut next_global_tooltip_offset: u16 = 0;
        let mut next_flow_offset: u16 = 0;

        let mut resolved: Vec<Option<ResolvedCoords>> = vec![None; count];
        let mut visiting = vec![false; count];

        for idx in 0..count {
            self.resolve_node(
                idx,
                &has_child,
                &mut next_gen,
                &mut next_notice_offset,
                &mut next_drag_proxy_offset,
                &mut next_global_tooltip_offset,
                &mut next_flow_offset,
                &mut resolved,
                &mut visiting,
            )?;
        }

        let coords: Vec<ResolvedCoords> = resolved.into_iter().flatten().collect();

        let mut dismiss_order: Vec<usize> = (0..count).collect();
        dismiss_order.sort_by_key(|&i| (coords[i].packed_z, self.entries[i].order));
        let mut dismiss_ranks = vec![0u16; count];
        for (rank, &i) in dismiss_order.iter().enumerate() {
            dismiss_ranks[i] = u16::try_from(rank + 1).unwrap_or(u16::MAX);
        }

        let (split_z_per_entry, degraded_per_entry, split_tiers, degradations) =
            arbitrate_backdrop_tiers(&self.entries, &coords);

        let mut allocations = BTreeMap::new();
        for i in 0..count {
            let entry = self.entries[i];
            let c = coords[i];
            allocations.insert(
                entry.key,
                LayerEntryPlan {
                    packed_z: c.packed_z,
                    backdrop_split_z: split_z_per_entry[i],
                    hit_z: c.packed_z.raw(),
                    dismiss_rank: dismiss_ranks[i],
                    backdrop_degraded: degraded_per_entry[i],
                    tier: c.tier,
                    slot: c.slot,
                    generation: c.generation,
                },
            );
        }

        Ok(LayerPlan {
            allocations,
            split_tiers,
            degradations,
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "internal allocator recursion passes mutable tier cursors"
    )]
    fn resolve_node(
        &self,
        idx: usize,
        has_child: &[bool],
        next_gen: &mut [u8; 8],
        next_notice_offset: &mut u16,
        next_drag_proxy_offset: &mut u16,
        next_global_tooltip_offset: &mut u16,
        next_flow_offset: &mut u16,
        resolved: &mut [Option<ResolvedCoords>],
        visiting: &mut [bool],
    ) -> Result<ResolvedCoords, LayerOverflow> {
        if let Some(existing) = resolved[idx] {
            return Ok(existing);
        }
        if visiting[idx] {
            let entry = self.entries[idx];
            return Self::allocate_root_coords(
                entry.spec,
                has_child[idx],
                next_gen,
                next_notice_offset,
                next_drag_proxy_offset,
                next_global_tooltip_offset,
                next_flow_offset,
            );
        }
        visiting[idx] = true;

        let entry = self.entries[idx];
        let parent_coords = if let Some(owner_key) = entry.spec.owner {
            if let Some(&owner_idx) = self.index_by_key.get(&owner_key) {
                if owner_idx != idx && !visiting[owner_idx] {
                    Some(self.resolve_node(
                        owner_idx,
                        has_child,
                        next_gen,
                        next_notice_offset,
                        next_drag_proxy_offset,
                        next_global_tooltip_offset,
                        next_flow_offset,
                        resolved,
                        visiting,
                    )?)
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        visiting[idx] = false;

        let coords = if let Some(parent) = parent_coords {
            Self::allocate_child_coords(
                entry.spec,
                parent,
                has_child[idx],
                next_gen,
                next_notice_offset,
                next_drag_proxy_offset,
                next_global_tooltip_offset,
                next_flow_offset,
            )?
        } else {
            Self::allocate_root_coords(
                entry.spec,
                has_child[idx],
                next_gen,
                next_notice_offset,
                next_drag_proxy_offset,
                next_global_tooltip_offset,
                next_flow_offset,
            )?
        };

        resolved[idx] = Some(coords);
        Ok(coords)
    }

    fn allocate_root_coords(
        spec: AllocationInput,
        node_has_child: bool,
        next_gen: &mut [u8; 8],
        next_notice_offset: &mut u16,
        next_drag_proxy_offset: &mut u16,
        next_global_tooltip_offset: &mut u16,
        next_flow_offset: &mut u16,
    ) -> Result<ResolvedCoords, LayerOverflow> {
        let tier_idx = spec.tier as usize;
        let (generation, slot, local_offset) = match spec.tier {
            LayerTier::Flow => {
                let off = *next_flow_offset;
                *next_flow_offset = next_flow_offset.saturating_add(1);
                (0, spec.slot, off)
            }
            LayerTier::PageChrome => {
                let g = next_gen[tier_idx];
                next_gen[tier_idx] = next_gen[tier_idx].saturating_add(1);
                (g, spec.slot, 0)
            }
            LayerTier::ImmersiveStage => {
                let g = next_gen[tier_idx];
                next_gen[tier_idx] = next_gen[tier_idx].saturating_add(1);
                (g, spec.slot, 0)
            }
            LayerTier::GlobalIsland => {
                let g = next_gen[tier_idx];
                next_gen[tier_idx] = next_gen[tier_idx].saturating_add(1);
                (g, spec.slot, 0)
            }
            LayerTier::TransientPopup => {
                let g = next_gen[tier_idx];
                next_gen[tier_idx] = next_gen[tier_idx].saturating_add(1);
                (g, spec.slot, 0)
            }
            LayerTier::GlobalNotice => {
                let off = *next_notice_offset;
                *next_notice_offset =
                    next_notice_offset.saturating_add(LayerTier::GLOBAL_NOTICE_STRIDE);
                (0, LocalSlot::NoticeHost, off)
            }
            LayerTier::ModalStack => {
                let g = next_gen[tier_idx];
                next_gen[tier_idx] = next_gen[tier_idx].saturating_add(1);
                (g, spec.slot, 0)
            }
            LayerTier::TopMost => match spec.slot {
                LocalSlot::DragProxy => {
                    let off = *next_drag_proxy_offset;
                    *next_drag_proxy_offset = next_drag_proxy_offset.saturating_add(1);
                    (0, LocalSlot::DragProxy, off)
                }
                LocalSlot::Tooltip => {
                    let off = *next_global_tooltip_offset;
                    *next_global_tooltip_offset =
                        next_global_tooltip_offset.saturating_add(LayerTier::TOP_MOST_STRIDE);
                    (0, LocalSlot::Tooltip, off)
                }
                other => {
                    return Err(LayerOverflow {
                        tier: LayerTier::TopMost,
                        slot: other,
                        generation: 0,
                        requested_offset: 0,
                        max_offset: 0,
                    });
                }
            },
        };

        let packed_z = pack_layer_z(spec.tier, generation, slot, local_offset)?;
        Ok(ResolvedCoords {
            tier: spec.tier,
            generation,
            slot,
            local_offset,
            packed_z,
            is_leaf_popup: !node_has_child,
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "internal allocator recursion passes mutable tier cursors"
    )]
    fn allocate_child_coords(
        spec: AllocationInput,
        parent: ResolvedCoords,
        node_has_child: bool,
        next_gen: &mut [u8; 8],
        next_notice_offset: &mut u16,
        next_drag_proxy_offset: &mut u16,
        next_global_tooltip_offset: &mut u16,
        next_flow_offset: &mut u16,
    ) -> Result<ResolvedCoords, LayerOverflow> {
        if parent.tier == LayerTier::ModalStack {
            if spec.tier == LayerTier::ModalStack
                && matches!(spec.slot, LocalSlot::Backdrop | LocalSlot::Body)
                && parent.slot != LocalSlot::Backdrop
            {
                let mut coords = Self::allocate_root_coords(
                    spec,
                    node_has_child,
                    next_gen,
                    next_notice_offset,
                    next_drag_proxy_offset,
                    next_global_tooltip_offset,
                    next_flow_offset,
                )?;
                if coords.packed_z <= parent.packed_z {
                    let g = parent.generation.saturating_add(1);
                    coords.generation = g;
                    coords.packed_z = pack_layer_z(LayerTier::ModalStack, g, spec.slot, 0)?;
                }
                return Ok(coords);
            }

            let target_slot = match spec.slot {
                LocalSlot::OwnedTooltip | LocalSlot::Tooltip => LocalSlot::OwnedTooltip,
                LocalSlot::OwnedHover => LocalSlot::OwnedHover,
                LocalSlot::Body
                    if spec.tier == LayerTier::ModalStack && parent.slot == LocalSlot::Backdrop =>
                {
                    LocalSlot::Body
                }
                _ => LocalSlot::OwnedPopup,
            };

            let local_offset = if parent.slot == target_slot {
                match target_slot {
                    LocalSlot::OwnedPopup => {
                        parent.local_offset.saturating_add(OWNED_POPUP_NEST_STRIDE)
                    }
                    _ => parent.local_offset.saturating_add(1),
                }
            } else {
                0
            };

            let packed_z = pack_layer_z(
                LayerTier::ModalStack,
                parent.generation,
                target_slot,
                local_offset,
            )?;
            return Ok(ResolvedCoords {
                tier: LayerTier::ModalStack,
                generation: parent.generation,
                slot: target_slot,
                local_offset,
                packed_z,
                is_leaf_popup: !node_has_child,
            });
        }

        if parent.tier == LayerTier::TransientPopup && spec.tier <= LayerTier::TransientPopup {
            let tier_idx = LayerTier::TransientPopup as usize;
            let cand_gen = next_gen[tier_idx].max(parent.generation.saturating_add(1));
            if cand_gen < LayerTier::TRANSIENT_POPUP_MAX_GENERATIONS {
                next_gen[tier_idx] = cand_gen.saturating_add(1);
                let packed_z = pack_layer_z(LayerTier::TransientPopup, cand_gen, spec.slot, 0)?;
                return Ok(ResolvedCoords {
                    tier: LayerTier::TransientPopup,
                    generation: cand_gen,
                    slot: spec.slot,
                    local_offset: 0,
                    packed_z,
                    is_leaf_popup: !node_has_child,
                });
            }
            let local_offset = parent
                .local_offset
                .saturating_add(TRANSIENT_POPUP_NEST_STRIDE);
            let packed_z = pack_layer_z(
                LayerTier::TransientPopup,
                parent.generation,
                spec.slot,
                local_offset,
            )?;
            return Ok(ResolvedCoords {
                tier: LayerTier::TransientPopup,
                generation: parent.generation,
                slot: spec.slot,
                local_offset,
                packed_z,
                is_leaf_popup: !node_has_child,
            });
        }

        if parent.tier == LayerTier::ImmersiveStage && spec.tier == LayerTier::ImmersiveStage {
            let target_slot = match (parent.slot, spec.slot) {
                (LocalSlot::Scrim, LocalSlot::Body) => LocalSlot::Body,
                (LocalSlot::Scrim, LocalSlot::Chrome) | (LocalSlot::Body, LocalSlot::Chrome) => {
                    LocalSlot::Chrome
                }
                (_, LocalSlot::Chrome) => LocalSlot::Chrome,
                _ => parent.slot,
            };
            let local_offset = if parent.slot == target_slot {
                let stride = if target_slot == LocalSlot::Chrome {
                    STAGE_CHROME_NEST_STRIDE
                } else {
                    1
                };
                parent.local_offset.saturating_add(stride)
            } else {
                0
            };
            let packed_z = pack_layer_z(
                LayerTier::ImmersiveStage,
                parent.generation,
                target_slot,
                local_offset,
            )?;
            return Ok(ResolvedCoords {
                tier: LayerTier::ImmersiveStage,
                generation: parent.generation,
                slot: target_slot,
                local_offset,
                packed_z,
                is_leaf_popup: !node_has_child,
            });
        }

        if parent.tier == LayerTier::GlobalIsland && spec.tier == LayerTier::GlobalIsland {
            let local_offset = parent
                .local_offset
                .saturating_add(GLOBAL_ISLAND_NEST_STRIDE);
            let packed_z = pack_layer_z(
                LayerTier::GlobalIsland,
                parent.generation,
                spec.slot,
                local_offset,
            )?;
            return Ok(ResolvedCoords {
                tier: LayerTier::GlobalIsland,
                generation: parent.generation,
                slot: spec.slot,
                local_offset,
                packed_z,
                is_leaf_popup: !node_has_child,
            });
        }

        let coords = Self::allocate_root_coords(
            spec,
            node_has_child,
            next_gen,
            next_notice_offset,
            next_drag_proxy_offset,
            next_global_tooltip_offset,
            next_flow_offset,
        )?;
        if coords.packed_z <= parent.packed_z {
            let bumped = parent.local_offset.saturating_add(1);
            let packed_z = pack_layer_z(parent.tier, parent.generation, parent.slot, bumped)?;
            return Ok(ResolvedCoords {
                tier: parent.tier,
                generation: parent.generation,
                slot: parent.slot,
                local_offset: bumped,
                packed_z,
                is_leaf_popup: !node_has_child,
            });
        }
        Ok(coords)
    }
}

#[inline]
const fn backdrop_priority(tier: LayerTier, is_leaf_popup: bool) -> u8 {
    match tier {
        LayerTier::ModalStack => 50,
        LayerTier::TransientPopup if is_leaf_popup => 40,
        LayerTier::TransientPopup => 30,
        LayerTier::GlobalNotice => 20,
        LayerTier::ImmersiveStage => 10,
        LayerTier::GlobalIsland => 8,
        LayerTier::PageChrome => 5,
        LayerTier::TopMost => 4,
        LayerTier::Flow => 1,
    }
}

#[inline]
fn rects_overlap(a: Rect, b: Rect) -> bool {
    if a.size.x <= 0.0 || a.size.y <= 0.0 || b.size.x <= 0.0 || b.size.y <= 0.0 {
        return false;
    }
    a.origin.x < b.origin.x + b.size.x
        && a.origin.x + a.size.x > b.origin.x
        && a.origin.y < b.origin.y + b.size.y
        && a.origin.y + a.size.y > b.origin.y
}

struct BackdropGroup {
    split_z: u16,
    priority: u8,
    max_packed_z: u16,
    tier: LayerTier,
    member_indices: Vec<usize>,
}

fn arbitrate_backdrop_tiers(
    entries: &[Registration],
    coords: &[ResolvedCoords],
) -> (
    Vec<Option<u16>>,
    Vec<bool>,
    Vec<u16>,
    Vec<BackdropDegradationRecord>,
) {
    let count = entries.len();
    let mut split_z_per_entry = vec![None; count];
    let mut degraded_per_entry = vec![false; count];
    let mut degradations = Vec::new();

    let mut candidates: Vec<usize> = (0..count)
        .filter(|&i| entries[i].spec.wants_backdrop && coords[i].packed_z.raw() > 0)
        .collect();
    candidates.sort_by_key(|&i| (coords[i].packed_z, entries[i].order));

    let mut groups: Vec<BackdropGroup> = Vec::new();

    for idx in candidates {
        let c = coords[idx];
        let bounds = entries[idx].spec.bounds;
        let prio = backdrop_priority(c.tier, c.is_leaf_popup);

        let mut matched_group: Option<usize> = None;
        for (g_idx, group) in groups.iter().enumerate() {
            if group.tier != c.tier {
                continue;
            }
            let first_slot = coords[group.member_indices[0]].slot;
            if first_slot != c.slot {
                continue;
            }
            let overlaps_any = group
                .member_indices
                .iter()
                .any(|&m| rects_overlap(entries[m].spec.bounds, bounds));
            if !overlaps_any {
                matched_group = Some(g_idx);
                break;
            }
        }

        if let Some(g_idx) = matched_group {
            let group = &mut groups[g_idx];
            group.priority = group.priority.max(prio);
            group.max_packed_z = group.max_packed_z.max(c.packed_z.raw());
            group.member_indices.push(idx);
        } else {
            groups.push(BackdropGroup {
                split_z: c.packed_z.raw(),
                priority: prio,
                max_packed_z: c.packed_z.raw(),
                tier: c.tier,
                member_indices: vec![idx],
            });
        }
    }

    let mut group_order: Vec<usize> = (0..groups.len()).collect();
    group_order.sort_by(|&a, &b| {
        groups[b]
            .priority
            .cmp(&groups[a].priority)
            .then_with(|| groups[b].max_packed_z.cmp(&groups[a].max_packed_z))
            .then_with(|| groups[a].split_z.cmp(&groups[b].split_z))
    });

    let mut active_split_tiers = Vec::new();
    for (rank, &g_idx) in group_order.iter().enumerate() {
        let group = &groups[g_idx];
        if rank < MAX_BACKDROP_TIERS {
            active_split_tiers.push(group.split_z);
            for &m in &group.member_indices {
                split_z_per_entry[m] = Some(group.split_z);
            }
        } else {
            for &m in &group.member_indices {
                degraded_per_entry[m] = true;
                degradations.push(BackdropDegradationRecord {
                    key: entries[m].key,
                    tier: coords[m].tier,
                    slot: coords[m].slot,
                    attempted_split_z: group.split_z,
                    reason: "exceeded MAX_BACKDROP_TIERS (4) budget; degraded to Solid",
                });
            }
        }
    }

    active_split_tiers.sort_unstable();
    active_split_tiers.dedup();

    (
        split_z_per_entry,
        degraded_per_entry,
        active_split_tiers,
        degradations,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, w, h)
    }

    #[test]
    fn full_chain_monotonicity_across_all_tiers() {
        let mut alloc = LayerAllocator::new();
        alloc.register(1, AllocationInput::new(LayerTier::Flow, LocalSlot::Body));
        alloc.register(
            2,
            AllocationInput::new(LayerTier::PageChrome, LocalSlot::Body),
        );
        alloc.register(
            3,
            AllocationInput::new(LayerTier::ImmersiveStage, LocalSlot::Scrim),
        );
        alloc.register(
            4,
            AllocationInput::new(LayerTier::ImmersiveStage, LocalSlot::Body).with_owner(Some(3)),
        );
        alloc.register(
            5,
            AllocationInput::new(LayerTier::ImmersiveStage, LocalSlot::Chrome).with_owner(Some(4)),
        );
        alloc.register(
            6,
            AllocationInput::new(LayerTier::GlobalIsland, LocalSlot::Body),
        );
        alloc.register(
            7,
            AllocationInput::new(LayerTier::TransientPopup, LocalSlot::Body),
        );
        alloc.register(
            8,
            AllocationInput::new(LayerTier::GlobalNotice, LocalSlot::NoticeHost),
        );
        alloc.register(
            9,
            AllocationInput::new(LayerTier::ModalStack, LocalSlot::Backdrop),
        );
        alloc.register(
            10,
            AllocationInput::new(LayerTier::ModalStack, LocalSlot::Body).with_owner(Some(9)),
        );
        alloc.register(
            11,
            AllocationInput::new(LayerTier::TransientPopup, LocalSlot::Body).with_owner(Some(10)),
        );
        alloc.register(
            12,
            AllocationInput::new(LayerTier::TransientPopup, LocalSlot::OwnedHover)
                .with_owner(Some(11)),
        );
        alloc.register(
            13,
            AllocationInput::new(LayerTier::TransientPopup, LocalSlot::Tooltip)
                .with_owner(Some(11)),
        );
        alloc.register(
            14,
            AllocationInput::new(LayerTier::TopMost, LocalSlot::DragProxy),
        );
        alloc.register(
            15,
            AllocationInput::new(LayerTier::TopMost, LocalSlot::Tooltip),
        );

        let plan = alloc.allocate().expect("full chain must fit in u16");
        let zs: Vec<u16> = (1u64..=15)
            .map(|k| plan.packed_z(k).expect("key exists").raw())
            .collect();
        for pair in zs.windows(2) {
            assert!(
                pair[0] < pair[1],
                "expected strict monotonicity, got {} >= {}",
                pair[0],
                pair[1]
            );
        }

        let modal_child = plan.get(11).expect("modal child");
        assert_eq!(modal_child.tier, LayerTier::ModalStack);
        assert_eq!(modal_child.slot, LocalSlot::OwnedPopup);
        assert_eq!(modal_child.generation, 0);

        let modal_tip = plan.get(13).expect("modal tip");
        assert_eq!(modal_tip.tier, LayerTier::ModalStack);
        assert_eq!(modal_tip.slot, LocalSlot::OwnedTooltip);
        assert_eq!(modal_tip.generation, 0);

        let mut prev_rank = 0u16;
        for k in 1u64..=15 {
            let entry = plan.get(k).expect("entry");
            assert_eq!(entry.hit_z, entry.packed_z.raw());
            assert!(entry.dismiss_rank > prev_rank);
            prev_rank = entry.dismiss_rank;
        }
    }

    #[test]
    fn nested_transient_popups_and_modal_owned_popups_strictly_stack() {
        let mut alloc = LayerAllocator::new();
        alloc.register(
            100,
            AllocationInput::new(LayerTier::TransientPopup, LocalSlot::Body),
        );
        alloc.register(
            101,
            AllocationInput::new(LayerTier::TransientPopup, LocalSlot::Body).with_owner(Some(100)),
        );
        alloc.register(
            102,
            AllocationInput::new(LayerTier::TransientPopup, LocalSlot::Body).with_owner(Some(101)),
        );
        alloc.register(
            200,
            AllocationInput::new(LayerTier::ModalStack, LocalSlot::Backdrop),
        );
        alloc.register(
            201,
            AllocationInput::new(LayerTier::TransientPopup, LocalSlot::Body).with_owner(Some(200)),
        );
        alloc.register(
            202,
            AllocationInput::new(LayerTier::TransientPopup, LocalSlot::Body).with_owner(Some(201)),
        );
        alloc.register(
            300,
            AllocationInput::new(LayerTier::ModalStack, LocalSlot::Backdrop),
        );

        let plan = alloc.allocate().expect("nested popups must allocate");
        assert!(plan.packed_z(100) < plan.packed_z(101));
        assert!(plan.packed_z(101) < plan.packed_z(102));
        assert!(plan.packed_z(200) < plan.packed_z(201));
        assert!(plan.packed_z(201) < plan.packed_z(202));
        assert!(plan.packed_z(202) < plan.packed_z(300));
        assert_eq!(plan.get(201).expect("201").generation, 0);
        assert_eq!(plan.get(202).expect("202").generation, 0);
        assert_eq!(plan.get(300).expect("300").generation, 1);
    }

    #[test]
    fn overflow_returns_err_instead_of_clamping() {
        let mut alloc = LayerAllocator::new();
        for i in 0..(u16::from(LayerTier::MODAL_STACK_MAX_GENERATIONS) + 1) {
            alloc.register(
                u64::from(i) + 1,
                AllocationInput::new(LayerTier::ModalStack, LocalSlot::Backdrop),
            );
        }
        let err = alloc
            .allocate()
            .expect_err("exceeding max modal generations must return Err(LayerOverflow)");
        assert_eq!(err.tier, LayerTier::ModalStack);
    }

    #[test]
    fn non_overlapping_sibling_backdrops_share_split_z() {
        let mut alloc = LayerAllocator::new();
        alloc.register(
            1,
            AllocationInput::new(LayerTier::TransientPopup, LocalSlot::Body)
                .with_bounds(rect(0.0, 0.0, 100.0, 100.0))
                .with_backdrop(true),
        );
        alloc.register(
            2,
            AllocationInput::new(LayerTier::TransientPopup, LocalSlot::Body)
                .with_bounds(rect(200.0, 0.0, 100.0, 100.0))
                .with_backdrop(true),
        );
        let plan = alloc.allocate().expect("allocate");
        assert_eq!(plan.backdrop_split_z(1), plan.backdrop_split_z(2));
        assert_eq!(plan.split_tiers().len(), 1);
        assert!(plan.degradations().is_empty());
        assert_ne!(plan.packed_z(1), plan.packed_z(2));
    }

    #[test]
    fn overlapping_backdrops_over_budget_degrade_by_semantic_priority() {
        let overlap = rect(50.0, 50.0, 200.0, 200.0);
        let mut alloc = LayerAllocator::new();
        alloc.register(
            1,
            AllocationInput::new(LayerTier::ImmersiveStage, LocalSlot::Body)
                .with_bounds(overlap)
                .with_backdrop(true),
        );
        alloc.register(
            2,
            AllocationInput::new(LayerTier::GlobalNotice, LocalSlot::NoticeHost)
                .with_bounds(overlap)
                .with_backdrop(true),
        );
        alloc.register(
            3,
            AllocationInput::new(LayerTier::TransientPopup, LocalSlot::Body)
                .with_bounds(overlap)
                .with_backdrop(true),
        );
        alloc.register(
            4,
            AllocationInput::new(LayerTier::TransientPopup, LocalSlot::Body)
                .with_owner(Some(3))
                .with_bounds(overlap)
                .with_backdrop(true),
        );
        alloc.register(
            5,
            AllocationInput::new(LayerTier::ModalStack, LocalSlot::Backdrop)
                .with_bounds(overlap)
                .with_backdrop(true),
        );

        let plan = alloc.allocate().expect("allocate");
        assert_eq!(plan.split_tiers().len(), MAX_BACKDROP_TIERS);
        assert!(plan.is_backdrop_degraded(1));
        assert_eq!(plan.backdrop_split_z(1), None);
        assert_eq!(
            plan.packed_z(1).expect("1").decode().tier,
            LayerTier::ImmersiveStage
        );
        assert_eq!(plan.degradations().len(), 1);
        assert_eq!(plan.degradations()[0].key, 1);

        for k in 2u64..=5 {
            assert!(!plan.is_backdrop_degraded(k));
            assert!(plan.backdrop_split_z(k).is_some());
        }
    }

    #[test]
    fn owner_cycle_does_not_stack_overflow() {
        let mut alloc = LayerAllocator::new();
        alloc.register(
            1,
            AllocationInput::new(LayerTier::TransientPopup, LocalSlot::Body).with_owner(Some(2)),
        );
        alloc.register(
            2,
            AllocationInput::new(LayerTier::TransientPopup, LocalSlot::Body).with_owner(Some(1)),
        );
        let plan = alloc.allocate().expect("cycle must terminate safely");
        assert_eq!(plan.len(), 2);
    }

    #[test]
    fn full_chain_six_layer_monotonic_packed_z_and_child_above_parent() {
        use unbound_abi::LAYER_Z_BUSINESS_MAX;
        use unbound_widgets::layer_contract::is_node_inert_for_barrier;

        const STAGE_SCRIM_KEY: u64 = 0x2336_0001;
        const STAGE_BODY_KEY: u64 = 0x2336_0002;
        const STAGE_CHROME_KEY: u64 = 0x2336_0003;
        const FLYOUT_KEY: u64 = 0x2336_0004;
        const FLYOUT_SELECT_KEY: u64 = 0x2336_0005;
        const NOTICE_KEY: u64 = 0x2336_0006;
        const MODAL_BACKDROP_KEY: u64 = 0x2336_0007;
        const MODAL_BODY_KEY: u64 = 0x2336_0008;
        const MODAL_SELECT_KEY: u64 = 0x2336_0009;

        let mut alloc = LayerAllocator::new();
        let vp = rect(0.0, 0.0, 1280.0, 720.0);

        alloc.register(
            STAGE_SCRIM_KEY,
            AllocationInput::new(LayerTier::ImmersiveStage, LocalSlot::Scrim).with_bounds(vp),
        );
        alloc.register(
            STAGE_BODY_KEY,
            AllocationInput::new(LayerTier::ImmersiveStage, LocalSlot::Body)
                .with_owner(Some(STAGE_SCRIM_KEY))
                .with_bounds(rect(60.0, 40.0, 1160.0, 640.0)),
        );
        alloc.register(
            STAGE_CHROME_KEY,
            AllocationInput::new(LayerTier::ImmersiveStage, LocalSlot::Chrome)
                .with_owner(Some(STAGE_BODY_KEY))
                .with_bounds(rect(80.0, 56.0, 400.0, 48.0))
                .with_backdrop(true),
        );
        alloc.register(
            FLYOUT_KEY,
            AllocationInput::new(LayerTier::TransientPopup, LocalSlot::Body)
                .with_owner(Some(STAGE_CHROME_KEY))
                .with_bounds(rect(120.0, 110.0, 260.0, 220.0))
                .with_backdrop(true),
        );
        alloc.register(
            FLYOUT_SELECT_KEY,
            AllocationInput::new(LayerTier::TransientPopup, LocalSlot::Body)
                .with_owner(Some(FLYOUT_KEY))
                .with_bounds(rect(140.0, 160.0, 200.0, 120.0))
                .with_backdrop(true),
        );
        alloc.register(
            NOTICE_KEY,
            AllocationInput::new(LayerTier::GlobalNotice, LocalSlot::NoticeHost)
                .with_bounds(rect(900.0, 24.0, 340.0, 88.0))
                .with_backdrop(true),
        );
        alloc.register(
            MODAL_BACKDROP_KEY,
            AllocationInput::new(LayerTier::ModalStack, LocalSlot::Backdrop).with_bounds(vp),
        );
        alloc.register(
            MODAL_BODY_KEY,
            AllocationInput::new(LayerTier::ModalStack, LocalSlot::Body)
                .with_owner(Some(MODAL_BACKDROP_KEY))
                .with_bounds(rect(400.0, 180.0, 480.0, 320.0))
                .with_backdrop(true),
        );
        alloc.register(
            MODAL_SELECT_KEY,
            AllocationInput::new(LayerTier::ModalStack, LocalSlot::OwnedPopup)
                .with_owner(Some(MODAL_BODY_KEY))
                .with_bounds(rect(440.0, 260.0, 220.0, 140.0))
                .with_backdrop(true),
        );

        let plan = alloc.allocate().expect("6-layer chain must not overflow");

        let stage_scrim = plan.packed_z(STAGE_SCRIM_KEY).expect("stage scrim");
        let stage_body = plan.packed_z(STAGE_BODY_KEY).expect("stage body");
        let stage_chrome = plan.packed_z(STAGE_CHROME_KEY).expect("stage chrome");
        let flyout = plan.packed_z(FLYOUT_KEY).expect("flyout");
        let flyout_select = plan.packed_z(FLYOUT_SELECT_KEY).expect("flyout select");
        let notice = plan.packed_z(NOTICE_KEY).expect("global notice");
        let modal_backdrop = plan.packed_z(MODAL_BACKDROP_KEY).expect("modal backdrop");
        let modal_body = plan.packed_z(MODAL_BODY_KEY).expect("modal body");
        let modal_select = plan.packed_z(MODAL_SELECT_KEY).expect("modal select");

        let ordered = [
            stage_scrim,
            stage_body,
            stage_chrome,
            flyout,
            flyout_select,
            notice,
            modal_backdrop,
            modal_body,
            modal_select,
        ];
        for pair in ordered.windows(2) {
            assert!(
                pair[0] < pair[1],
                "expected strict monotonic PackedZ: {:?} < {:?}",
                pair[0],
                pair[1]
            );
        }
        assert!(modal_select.raw() <= LAYER_Z_BUSINESS_MAX);

        for key in [
            STAGE_SCRIM_KEY,
            STAGE_BODY_KEY,
            STAGE_CHROME_KEY,
            FLYOUT_KEY,
            FLYOUT_SELECT_KEY,
            NOTICE_KEY,
            MODAL_BACKDROP_KEY,
            MODAL_BODY_KEY,
            MODAL_SELECT_KEY,
        ] {
            let entry = plan.get(key).expect("entry plan must exist");
            assert_eq!(entry.hit_z, entry.packed_z.raw());
        }

        assert!(is_node_inert_for_barrier(notice, Some(modal_backdrop)));
        assert!(is_node_inert_for_barrier(flyout, Some(modal_backdrop)));
        assert!(is_node_inert_for_barrier(
            flyout_select,
            Some(modal_backdrop)
        ));
        assert!(!is_node_inert_for_barrier(modal_body, Some(modal_backdrop)));
        assert!(!is_node_inert_for_barrier(
            modal_select,
            Some(modal_backdrop)
        ));

        let r_flyout = plan.dismiss_rank(FLYOUT_KEY).expect("flyout dismiss rank");
        let r_flyout_sel = plan
            .dismiss_rank(FLYOUT_SELECT_KEY)
            .expect("flyout select dismiss rank");
        let r_modal = plan
            .dismiss_rank(MODAL_BODY_KEY)
            .expect("modal dismiss rank");
        let r_modal_sel = plan
            .dismiss_rank(MODAL_SELECT_KEY)
            .expect("modal select dismiss rank");
        assert!(r_flyout < r_flyout_sel);
        assert!(r_flyout_sel < r_modal);
        assert!(r_modal < r_modal_sel);
    }

    #[test]
    fn full_chain_backdrop_four_tier_budget_and_priority_degradation() {
        const STAGE_CHROME_KEY: u64 = 0x2336_0101;
        const FLYOUT_KEY: u64 = 0x2336_0102;
        const FLYOUT_SELECT_KEY: u64 = 0x2336_0103;
        const NOTICE_KEY: u64 = 0x2336_0104;
        const MODAL_BODY_KEY: u64 = 0x2336_0105;
        const MODAL_SELECT_KEY: u64 = 0x2336_0106;

        let shared = rect(100.0, 100.0, 320.0, 240.0);
        let mut alloc = LayerAllocator::new();
        alloc.register(
            STAGE_CHROME_KEY,
            AllocationInput::new(LayerTier::ImmersiveStage, LocalSlot::Chrome)
                .with_bounds(shared)
                .with_backdrop(true),
        );
        alloc.register(
            FLYOUT_KEY,
            AllocationInput::new(LayerTier::TransientPopup, LocalSlot::Body)
                .with_bounds(shared)
                .with_backdrop(true),
        );
        alloc.register(
            FLYOUT_SELECT_KEY,
            AllocationInput::new(LayerTier::TransientPopup, LocalSlot::Body)
                .with_owner(Some(FLYOUT_KEY))
                .with_bounds(shared)
                .with_backdrop(true),
        );
        alloc.register(
            NOTICE_KEY,
            AllocationInput::new(LayerTier::GlobalNotice, LocalSlot::NoticeHost)
                .with_bounds(shared)
                .with_backdrop(true),
        );
        alloc.register(
            MODAL_BODY_KEY,
            AllocationInput::new(LayerTier::ModalStack, LocalSlot::Body)
                .with_bounds(shared)
                .with_backdrop(true),
        );
        alloc.register(
            MODAL_SELECT_KEY,
            AllocationInput::new(LayerTier::ModalStack, LocalSlot::OwnedPopup)
                .with_owner(Some(MODAL_BODY_KEY))
                .with_bounds(shared)
                .with_backdrop(true),
        );

        let plan = alloc
            .allocate()
            .expect("allocation must succeed even over backdrop budget");

        assert!(
            plan.split_tiers().len() <= MAX_BACKDROP_TIERS,
            "split tiers exceeded budget: {:?} > {}",
            plan.split_tiers(),
            MAX_BACKDROP_TIERS
        );
        assert!(plan.split_tiers().iter().all(|&z| z > 0));

        assert!(plan.backdrop_split_z(MODAL_SELECT_KEY).is_some());
        assert!(!plan.is_backdrop_degraded(MODAL_SELECT_KEY));
        assert!(plan.backdrop_split_z(MODAL_BODY_KEY).is_some());
        assert!(!plan.is_backdrop_degraded(MODAL_BODY_KEY));
        assert!(plan.backdrop_split_z(FLYOUT_SELECT_KEY).is_some());
        assert!(!plan.is_backdrop_degraded(FLYOUT_SELECT_KEY));

        assert!(!plan.degradations().is_empty());
        assert!(plan.is_backdrop_degraded(STAGE_CHROME_KEY));
        assert!(plan.backdrop_split_z(STAGE_CHROME_KEY).is_none());
        assert!(plan.is_backdrop_degraded(NOTICE_KEY));
        assert!(plan.backdrop_split_z(NOTICE_KEY).is_none());

        assert!(plan.packed_z(STAGE_CHROME_KEY).unwrap() < plan.packed_z(FLYOUT_KEY).unwrap());
        assert!(plan.packed_z(FLYOUT_KEY).unwrap() < plan.packed_z(FLYOUT_SELECT_KEY).unwrap());
        assert!(plan.packed_z(FLYOUT_SELECT_KEY).unwrap() < plan.packed_z(NOTICE_KEY).unwrap());
        assert!(plan.packed_z(NOTICE_KEY).unwrap() < plan.packed_z(MODAL_BODY_KEY).unwrap());
        assert!(plan.packed_z(MODAL_BODY_KEY).unwrap() < plan.packed_z(MODAL_SELECT_KEY).unwrap());
    }

    #[test]
    fn overlay_kind_mapping_covers_all_kinds_and_respects_tier_bounds() {
        use unbound_widgets::overlay::OverlayKind;

        let cases = [
            (
                OverlayKind::FloatingChrome,
                None,
                LayerTier::GlobalIsland,
                LocalSlot::Body,
            ),
            (
                OverlayKind::WindowOverlay,
                None,
                LayerTier::GlobalIsland,
                LocalSlot::Body,
            ),
            (
                OverlayKind::Popover,
                None,
                LayerTier::TransientPopup,
                LocalSlot::Body,
            ),
            (
                OverlayKind::Menu,
                None,
                LayerTier::TransientPopup,
                LocalSlot::Body,
            ),
            (
                OverlayKind::Toast,
                None,
                LayerTier::GlobalNotice,
                LocalSlot::NoticeHost,
            ),
            (
                OverlayKind::HoverPreview,
                None,
                LayerTier::GlobalIsland,
                LocalSlot::Body,
            ),
            (
                OverlayKind::Modal,
                None,
                LayerTier::ModalStack,
                LocalSlot::Backdrop,
            ),
            (
                OverlayKind::Tooltip,
                None,
                LayerTier::TopMost,
                LocalSlot::Tooltip,
            ),
            (
                OverlayKind::FloatingChrome,
                Some(LayerTier::TopMost),
                LayerTier::TopMost,
                LocalSlot::DragProxy,
            ),
        ];

        for (kind, z_override, expected_tier, expected_slot) in cases {
            let (tier, slot) = LayerAllocator::tier_and_slot_for_overlay_kind(kind, z_override);
            assert_eq!(
                tier, expected_tier,
                "kind={kind:?}, override={z_override:?}"
            );
            assert_eq!(
                slot, expected_slot,
                "kind={kind:?}, override={z_override:?}"
            );
            let packed = pack_layer_z(tier, 0, slot, 0).expect("must fit in tier bounds");
            assert_eq!(packed.decode().tier, expected_tier);
        }

        let overflow = pack_layer_z(
            LayerTier::TransientPopup,
            LayerTier::TRANSIENT_POPUP_MAX_GENERATIONS,
            LocalSlot::Body,
            0,
        );
        assert!(overflow.is_err());
    }
}
