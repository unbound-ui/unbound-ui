//! 浮层栈帧级不变量审计器（`OverlayStackAudit`，ADR-0060 / ADR-0069 / ADR-0126 / #2199 / #2230）。
//!
//! 在每帧完成布局、图元收集与命中路由构建后，系统性校验七条浮层硬不变量：
//! 1. **原子 Z 包络**：浮层（含 `WindowContentOverlay`）内全部图元与文本严格收敛在 `[z_base, z_base + 63]`，文本高于所属容器背景，且命中热区 `min_hit_z >= min_surface_z`；
//! 2. **锚点压制**：带几何锚点的活跃浮层严格高于锚点宿主最高有效 Z（`surface_z > anchor_effective_z` 且 `hit_z > anchor_effective_z`）；
//! 3. **无幽灵透明底板**：经 `SurfaceChrome::overlay` 解析的主底板若 `resolved_fill_opacity < 0.5`，当且仅当同帧 `backdrops` 存在同节点或同矩形的有效 `BackdropRequest`；
//! 4. **展开态菜单项可点击性**：未被更高浮层遮挡的展开菜单启用选项中心点经 `router.pick(center)` 必须精确命中自身节点（或其内部子控件）；
//! 5. **跨层非穿透**：常规流与 `WindowContentOverlay` 的最高图元 Z 严格小于上层活跃 `FloatingSurface` / `Popup` / `Modal` / `TopMost` 的 `min_surface_z`，且不同 `ZBand` 浮层间不存在低层图元穿刺高层底板；
//! 6. **多段后景 `split_z` 预算与对齐**：同帧去重正值 `BackdropRequest.z` 数量严守 `<= MAX_BACKDROP_TIERS (4)`，且与所属 `SurfaceChrome::overlay` 主底板 `z` 严格一致；
//! 7. **常规流禁挂 `SurfaceChrome::overlay`**：任何主底板深度 `< PORTAL_Z_BASE (1000)` 的 `SurfaceChrome::overlay` 记录均触发硬违例。

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_abi::{NodeFlags, PORTAL_Z_BASE, ZBand};
use unbound_gpu::{MAX_BACKDROP_TIERS, PrimType};
use unbound_math::Rect;
use unbound_widgets::overlay::OverlayKind;
use unbound_world::NodeId;

use crate::{AppRuntime, Application};

/// 浮层栈审计违例类别。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverlayAuditKind {
    /// 不变量 1：浮层（含 `WindowContentOverlay`）原子 Z 包络违例（图元/文本越出 `[z_base, z_base + 63]`、文本被容器遮挡或热区低于底板）。
    AtomicZEnvelope,
    /// 不变量 2：带锚点浮层未高于锚点宿主有效 Z。
    AnchorSuppression,
    /// 不变量 3：浮层主底板原始填充不透明度 `< 0.5` 但同帧缺少配对 `BackdropRequest`。
    GhostTransparentSurface,
    /// 不变量 4：展开态菜单启用选项中心点未由 `router.pick` 精确命中自身。
    MenuItemClickability,
    /// 不变量 5：跨层深度穿透（常规流或 `WindowContentOverlay` 的 `max_z >=` 上层活跃浮层 `min_surface_z`，或低 ZBand 图元穿刺高 ZBand 底板）。
    CrossLayerPenetration,
    /// 不变量 6：多段后景 `split_z` 数量超出 `MAX_BACKDROP_TIERS` 上限，或与所属浮层主底板 `z` 错位。
    BackdropSplitAlignment,
    /// 不变量 7：常规流节点（`< PORTAL_Z_BASE`）违规挂载 `SurfaceChrome::overlay`。
    FlowSurfaceChromeOverlay,
}

/// 单条浮层栈帧审计违例记录。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayAuditViolation {
    /// 违例类别。
    pub kind: OverlayAuditKind,
    /// 所属浮层根节点键。
    pub overlay_key: u64,
    /// 触发违例的具体节点键（可能等于 `overlay_key`）。
    pub node_key: u64,
    /// 可读诊断说明（用于 `tracing::warn!` 与测试断言失败报告）。
    pub detail: String,
}

/// 单帧浮层栈审计报告。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OverlayStackAudit {
    violations: Vec<OverlayAuditViolation>,
}

impl OverlayStackAudit {
    /// 只读返回当帧捕获的全部违例列表。
    #[must_use]
    pub fn violations(&self) -> &[OverlayAuditViolation] {
        &self.violations
    }

    /// 当帧是否零违例。
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.violations.is_empty()
    }

    /// 硬断言当帧零违例，否则打印完整违例上下文并 panic。
    pub fn assert_clean(&self) {
        if !self.violations.is_empty() {
            panic!(
                "OverlayStackAudit failed with {} violation(s):\n{:#?}",
                self.violations.len(),
                self.violations
            );
        }
    }
}

/// 容器 `BoxSurface` 派生节点键哈希公式（与 `ViewBuilder::container` 保持单一真源一致）。
#[inline]
const fn container_box_surface_key(node_key: u64) -> u64 {
    node_key.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(1)
}

/// 判定两个矩形在 2px 容差内是否重合（用于配对 `BackdropRequest`）。
#[inline]
fn rects_nearly_equal(a: Rect, b: Rect) -> bool {
    (a.origin.x - b.origin.x).abs() <= 2.0
        && (a.origin.y - b.origin.y).abs() <= 2.0
        && (a.width() - b.width()).abs() <= 2.0
        && (a.height() - b.height()).abs() <= 2.0
}

/// 判断 `candidate` 是否为 `ancestor` 的后代（含自身）。
fn is_node_descendant_of<A: Application>(
    rt: &AppRuntime<A>,
    candidate_key: u64,
    ancestor_key: u64,
) -> bool {
    if candidate_key == ancestor_key {
        return true;
    }
    let Some(&start) = rt.node_keys.get(&candidate_key) else {
        return false;
    };
    let Some(&target) = rt.node_keys.get(&ancestor_key) else {
        return false;
    };
    let mut cur = Some(start);
    for _ in 0..64 {
        let Some(id) = cur else {
            break;
        };
        if id == target {
            return true;
        }
        cur = rt
            .world
            .get(id)
            .and_then(|n| (!n.parent.is_none()).then_some(n.parent));
    }
    false
}

/// 判断世界树节点自身或任一祖先是否携带 `NodeFlags::PORTAL_ROOT`。
fn is_in_portal_subtree<A: Application>(rt: &AppRuntime<A>, start: NodeId) -> bool {
    let mut cur = Some(start);
    for _ in 0..64 {
        let Some(id) = cur else {
            break;
        };
        let Some(node) = rt.world.get(id) else {
            break;
        };
        if node.desc.has(NodeFlags::PORTAL_ROOT) {
            return true;
        }
        cur = (!node.parent.is_none()).then_some(node.parent);
    }
    false
}

/// `ZBand` 严格层级序号（用于跨层非穿透判定）。
#[inline]
const fn z_band_rank(band: ZBand) -> u8 {
    match band {
        ZBand::Flow => 0,
        ZBand::WindowOverlay => 1,
        ZBand::Popup => 2,
        ZBand::Modal => 3,
        ZBand::TopMost => 4,
    }
}

/// 归类浮层是否属于需要被低层严格让位的上层浮层（`FloatingSurface` / `Popup` / `Modal` / `TopMost`）。
#[inline]
const fn is_upper_overlay_kind(kind: OverlayKind) -> bool {
    matches!(
        kind,
        OverlayKind::FloatingChrome
            | OverlayKind::Popover
            | OverlayKind::Menu
            | OverlayKind::Modal
            | OverlayKind::Toast
            | OverlayKind::Tooltip
            | OverlayKind::HoverPreview
    )
}

/// 单浮层审计摘要（用于跨层非穿透交叉校验）。
#[derive(Copy, Clone, Debug)]
struct AuditedOverlayBounds {
    overlay_key: u64,
    kind: OverlayKind,
    min_surface_z: u16,
    max_prim_z: u16,
    max_prim_node: u64,
}

/// 对 `AppRuntime` 当帧已完成的浮层栈、图元集合与命中路由执行 7 条硬不变量审计。
#[must_use]
pub fn audit_overlay_stack<A: Application>(rt: &AppRuntime<A>) -> OverlayStackAudit {
    let mut violations = Vec::new();
    let primitives = &rt.collector.primitives;
    let node_spans = &rt.collector.node_spans;
    let backdrops = &rt.collector.backdrops;
    let regions = rt.router.regions();
    let entries = rt.overlays.stack().entries();
    let active_wco = rt.window_content_overlay().active().copied();
    let portal_base = PORTAL_Z_BASE as u16;

    // 反向映射 `NodeId -> node_key` 与 `hit_node -> owner_overlay_key`，用于 O(1) 子树归属查询。
    let mut node_to_key: FxHashMap<NodeId, u64> = FxHashMap::default();
    for (&k, &id) in &rt.node_keys {
        node_to_key.insert(id, k);
    }
    let mut hit_owner_map: FxHashMap<u64, u64> = FxHashMap::default();
    for &(hit_key, owner_key) in &rt.collector.hit_owners {
        hit_owner_map.insert(hit_key, owner_key);
    }

    // ── 不变量 3 / 6 / 7：无幽灵透明底板、常规流禁挂 SurfaceChrome::overlay、Backdrop 对齐 ──
    for rec in &rt.collector.overlay_surface_audits {
        // 不变量 7：常规流（`< PORTAL_Z_BASE`）禁止挂载 `SurfaceChrome::overlay`。
        if rec.z < portal_base {
            violations.push(OverlayAuditViolation {
                kind: OverlayAuditKind::FlowSurfaceChromeOverlay,
                overlay_key: rec.node,
                node_key: rec.node,
                detail: format!(
                    "SurfaceChrome::overlay mounted in normal flow with z={} (< PORTAL_Z_BASE={portal_base}, rect={:?})",
                    rec.z, rec.rect
                ),
            });
        }

        // 查找配对的 BackdropRequest（优先精确 node 匹配，其次仅对无 node 标识的背板做矩形匹配）。
        let matched_backdrop = backdrops
            .iter()
            .find(|b| b.node == rec.node)
            .or_else(|| {
                backdrops
                    .iter()
                    .find(|b| b.node == 0 && rects_nearly_equal(b.rect, rec.rect))
            })
            .or_else(|| {
                backdrops
                    .iter()
                    .find(|b| rects_nearly_equal(b.rect, rec.rect))
            });

        // 不变量 3：无幽灵透明底板。
        if rec.resolved_fill_opacity < 0.5 && matched_backdrop.is_none() {
            violations.push(OverlayAuditViolation {
                kind: OverlayAuditKind::GhostTransparentSurface,
                overlay_key: rec.node,
                node_key: rec.node,
                detail: format!(
                    "overlay surface resolved fill_opacity={:.3} (< 0.5) without matching BackdropRequest in frame (rect={:?})",
                    rec.resolved_fill_opacity, rec.rect
                ),
            });
        }

        // 不变量 6（对齐部分）：存在配对 BackdropRequest 时，其 `split_z` 必须与主底板 `z` 严格一致。
        if let Some(bd) = backdrops.iter().find(|b| b.node == rec.node)
            && rec.z > 0
            && bd.z > 0
            && bd.z != rec.z
        {
            violations.push(OverlayAuditViolation {
                kind: OverlayAuditKind::BackdropSplitAlignment,
                overlay_key: rec.node,
                node_key: rec.node,
                detail: format!(
                    "BackdropRequest split_z ({}) != overlay primary surface z ({}) for node {:#x}",
                    bd.z, rec.z, rec.node
                ),
            });
        }
    }

    // 不变量 6（预算上限部分）：同帧去重正值 `BackdropRequest.z` 数量严守 `<= MAX_BACKDROP_TIERS`。
    let mut distinct_backdrop_z: Vec<u16> =
        backdrops.iter().map(|b| b.z).filter(|&z| z > 0).collect();
    distinct_backdrop_z.sort_unstable();
    distinct_backdrop_z.dedup();
    if distinct_backdrop_z.len() > MAX_BACKDROP_TIERS {
        violations.push(OverlayAuditViolation {
            kind: OverlayAuditKind::BackdropSplitAlignment,
            overlay_key: 0,
            node_key: 0,
            detail: format!(
                "distinct positive BackdropRequest split_z count ({}) exceeds MAX_BACKDROP_TIERS ({MAX_BACKDROP_TIERS}): {:?}",
                distinct_backdrop_z.len(),
                distinct_backdrop_z
            ),
        });
    }

    // 计算常规流（主内容树，非 Portal 子树）全部图元的最高 Z，供不变量 5 跨层非穿透校验。
    let mut flow_max_z: Option<(u16, u64)> = None;
    for (&k, &id) in &rt.node_keys {
        if is_in_portal_subtree(rt, id) {
            continue;
        }
        for span_key in [k, container_box_surface_key(k)] {
            if let Some(&(s, e)) = node_spans.get(&span_key)
                && let Some(slice) = primitives.get(s as usize..e as usize)
            {
                for prim in slice {
                    let z = prim.depth_u16();
                    if flow_max_z.is_none_or(|(cur, _)| z > cur) {
                        flow_max_z = Some((z, k));
                    }
                }
            }
        }
    }

    let viewport = Rect::new(0.0, 0.0, rt.ctx.viewport.x, rt.ctx.viewport.y);
    let mut audited_overlays: Vec<AuditedOverlayBounds> = Vec::with_capacity(entries.len());
    let mut wco_max_z: Option<(u16, u64)> = None;
    let mut wco_audited = false;

    for (entry_idx, entry) in entries.iter().enumerate() {
        let overlay_key = entry.node;
        let is_wco = active_wco.is_some_and(|wco| wco.key == overlay_key);
        if is_wco {
            wco_audited = true;
        }

        // 计算该浮层的底板基准 Z：
        // - `WindowContentOverlay` 优先采用其权威基准 `active.z_index`（根容器本身通常无填充）；
        // - 其余浮层优先取节点 span 最小图元 Z，次取容器派生 BoxSurface span，再取配对 backdrop Z。
        let mut min_surface_z = if is_wco {
            active_wco.map_or(u16::MAX, |wco| wco.z_index)
        } else {
            node_spans
                .get(&overlay_key)
                .and_then(|&(s, e)| {
                    primitives
                        .get(s as usize..e as usize)
                        .and_then(|sl| sl.iter().map(|p| p.depth_u16()).min())
                })
                .unwrap_or(u16::MAX)
        };
        if min_surface_z == u16::MAX
            && let Some(&(s, e)) = node_spans.get(&container_box_surface_key(overlay_key))
            && let Some(z) = primitives
                .get(s as usize..e as usize)
                .and_then(|sl| sl.iter().map(|p| p.depth_u16()).min())
        {
            min_surface_z = z;
        }
        if min_surface_z == u16::MAX
            && let Some(bd) = backdrops.iter().find(|b| b.node == overlay_key)
        {
            min_surface_z = bd.z;
        }

        // 收集该浮层直接拥有的子树节点（遇到嵌套 `PORTAL_ROOT` 停止，子浮层独立审计）。
        let mut subtree_nodes: Vec<NodeId> = Vec::new();
        let mut subtree_keys: FxHashSet<u64> = FxHashSet::default();
        subtree_keys.insert(overlay_key);
        if let Some(&root_id) = rt.node_keys.get(&overlay_key) {
            let mut stack = vec![root_id];
            while let Some(id) = stack.pop() {
                subtree_nodes.push(id);
                if let Some(&k) = node_to_key.get(&id) {
                    subtree_keys.insert(k);
                }
                for child in rt.world.children(id) {
                    let is_nested_portal = rt
                        .world
                        .get(child)
                        .is_some_and(|n| n.desc.has(NodeFlags::PORTAL_ROOT));
                    if !is_nested_portal {
                        stack.push(child);
                    }
                }
            }
        }

        // 收集归属该浮层的全部命中区域（含 `Menu` 的 `sub_hits` 子菜单项），计算 min_hit_z。
        let mut overlay_hits = Vec::new();
        let mut min_hit_z: Option<u32> = None;
        let mut max_hit_z: Option<(u32, u64)> = None;
        for region in regions {
            let owned = hit_owner_map.get(&region.node).copied() == Some(overlay_key)
                || subtree_keys.contains(&region.node)
                || (min_surface_z != u16::MAX
                    && !entry.bounds.is_empty()
                    && region.z >= u32::from(min_surface_z)
                    && region.z <= u32::from(min_surface_z.saturating_add(63))
                    && entry.bounds.contains_rect(&region.bounds));
            if owned {
                overlay_hits.push(region);
                min_hit_z = Some(min_hit_z.map_or(region.z, |cur| cur.min(region.z)));
                if max_hit_z.is_none_or(|(cur, _)| region.z > cur) {
                    max_hit_z = Some((region.z, region.node));
                }
            }
        }

        // ── 不变量 1：原子 Z 包络（涵盖所有已落地到浮层域的可见浮层及 WindowContentOverlay） ──
        if min_surface_z != u16::MAX && min_surface_z >= portal_base && !entry.bounds.is_empty() {
            let mut container_surface_z: FxHashMap<NodeId, u16> = FxHashMap::default();
            let mut min_prim_z: Option<(u16, u64)> = None;
            let mut max_prim_z: Option<(u16, u64)> = None;
            for &id in &subtree_nodes {
                if let Some(&k) = node_to_key.get(&id) {
                    let surf_key = container_box_surface_key(k);
                    if let Some(&(s, e)) = node_spans.get(&surf_key)
                        && let Some(slice) = primitives.get(s as usize..e as usize)
                    {
                        let mut node_max_box_z: Option<u16> = None;
                        for prim in slice {
                            let z = prim.depth_u16();
                            node_max_box_z = Some(node_max_box_z.map_or(z, |cur| cur.max(z)));
                            if min_prim_z.is_none_or(|(cur, _)| z < cur) {
                                min_prim_z = Some((z, k));
                            }
                            if max_prim_z.is_none_or(|(cur, _)| z > cur) {
                                max_prim_z = Some((z, k));
                            }
                        }
                        if let Some(max_z) = node_max_box_z {
                            container_surface_z.insert(id, max_z);
                        }
                    }
                }
            }

            let mut max_text_z: Option<(u16, u64)> = None;
            for &id in &subtree_nodes {
                let Some(&k) = node_to_key.get(&id) else {
                    continue;
                };
                let Some(&(s, e)) = node_spans.get(&k) else {
                    continue;
                };
                let Some(slice) = primitives.get(s as usize..e as usize) else {
                    continue;
                };
                let mut node_min_text_z: Option<u16> = None;
                for prim in slice {
                    let z = prim.depth_u16();
                    if min_prim_z.is_none_or(|(cur, _)| z < cur) {
                        min_prim_z = Some((z, k));
                    }
                    if max_prim_z.is_none_or(|(cur, _)| z > cur) {
                        max_prim_z = Some((z, k));
                    }
                    if matches!(prim.prim_type(), PrimType::Glyph | PrimType::GlyphColor) {
                        node_min_text_z = Some(node_min_text_z.map_or(z, |cur| cur.min(z)));
                        if max_text_z.is_none_or(|(cur, _)| z > cur) {
                            max_text_z = Some((z, k));
                        }
                    }
                }
                if let Some(text_z) = node_min_text_z
                    && let Some(parent_id) = rt
                        .world
                        .get(id)
                        .and_then(|n| (!n.parent.is_none()).then_some(n.parent))
                    && let Some(&parent_z) = container_surface_z.get(&parent_id)
                    && text_z <= parent_z
                {
                    violations.push(OverlayAuditViolation {
                        kind: OverlayAuditKind::AtomicZEnvelope,
                        overlay_key,
                        node_key: k,
                        detail: format!(
                            "text node {k:#x} z={text_z} is not strictly above parent container BoxSurface z={parent_z}"
                        ),
                    });
                }
            }

            if let Some((low_z, low_key)) = min_prim_z
                && low_z < min_surface_z
            {
                violations.push(OverlayAuditViolation {
                    kind: OverlayAuditKind::AtomicZEnvelope,
                    overlay_key,
                    node_key: low_key,
                    detail: format!(
                        "min_prim_z ({low_z}) < overlay z_base ({min_surface_z}) in subtree of {overlay_key:#x}"
                    ),
                });
            }

            if let Some((text_z, text_key)) = max_text_z
                && text_z.saturating_sub(min_surface_z) > 63
            {
                violations.push(OverlayAuditViolation {
                    kind: OverlayAuditKind::AtomicZEnvelope,
                    overlay_key,
                    node_key: text_key,
                    detail: format!(
                        "max_text_z ({text_z}) - min_surface_z ({min_surface_z}) = {} > 63",
                        text_z.saturating_sub(min_surface_z)
                    ),
                });
            }

            if let Some((prim_z, prim_key)) = max_prim_z
                && prim_z.saturating_sub(min_surface_z) > 63
            {
                violations.push(OverlayAuditViolation {
                    kind: OverlayAuditKind::AtomicZEnvelope,
                    overlay_key,
                    node_key: prim_key,
                    detail: format!(
                        "max_prim_z ({prim_z}) - min_surface_z ({min_surface_z}) = {} > 63",
                        prim_z.saturating_sub(min_surface_z)
                    ),
                });
            }

            if let Some(hit_z) = min_hit_z
                && hit_z < u32::from(min_surface_z)
            {
                violations.push(OverlayAuditViolation {
                    kind: OverlayAuditKind::AtomicZEnvelope,
                    overlay_key,
                    node_key: overlay_key,
                    detail: format!("min_hit_z ({hit_z}) < min_surface_z ({min_surface_z})"),
                });
            }

            if let Some((hit_z, hit_key)) = max_hit_z
                && hit_z > u32::from(min_surface_z.saturating_add(63))
            {
                violations.push(OverlayAuditViolation {
                    kind: OverlayAuditKind::AtomicZEnvelope,
                    overlay_key,
                    node_key: hit_key,
                    detail: format!(
                        "max_hit_z ({hit_z}) - min_surface_z ({min_surface_z}) = {} > 63",
                        hit_z.saturating_sub(u32::from(min_surface_z))
                    ),
                });
            }

            if is_wco {
                wco_max_z = max_prim_z;
            }
            if let Some((max_z, max_node)) = max_prim_z.or(Some((min_surface_z, overlay_key))) {
                audited_overlays.push(AuditedOverlayBounds {
                    overlay_key,
                    kind: entry.kind,
                    min_surface_z,
                    max_prim_z: max_z,
                    max_prim_node: max_node,
                });
            }
        }

        // ── 不变量 2：锚点压制 ──────────────────────────────────────────────────
        if let Some(anchor_key) = entry.geometry_anchor
            && anchor_key != 0
            && anchor_key != overlay_key
            && min_surface_z != u16::MAX
            && !entry.bounds.is_empty()
        {
            let anchor_z = resolve_runtime_anchor_effective_z(rt, anchor_key);
            if anchor_z > 0 {
                if min_surface_z <= anchor_z {
                    violations.push(OverlayAuditViolation {
                        kind: OverlayAuditKind::AnchorSuppression,
                        overlay_key,
                        node_key: anchor_key,
                        detail: format!(
                            "anchored overlay surface_z ({min_surface_z}) <= anchor_effective_z ({anchor_z})"
                        ),
                    });
                }
                if let Some(hit_z) = min_hit_z
                    && hit_z <= u32::from(anchor_z)
                {
                    violations.push(OverlayAuditViolation {
                        kind: OverlayAuditKind::AnchorSuppression,
                        overlay_key,
                        node_key: anchor_key,
                        detail: format!(
                            "anchored overlay min_hit_z ({hit_z}) <= anchor_effective_z ({anchor_z})"
                        ),
                    });
                }
            }
        }

        // ── 不变量 4：展开态菜单项可点击性 ──────────────────────────────────────
        if entry.kind == OverlayKind::Menu && !entry.bounds.is_empty() {
            for region in &overlay_hits {
                if region.node == overlay_key
                    || region.bounds.width() < 4.0
                    || region.bounds.height() < 4.0
                {
                    continue;
                }
                let center = region.bounds.center();
                if !viewport.contains_point(center) {
                    continue;
                }
                // 若存在更高层级浮层合法覆盖该点（例如二级子菜单或上层模态），跳过误报。
                let covered_by_higher_overlay = entries[entry_idx + 1..].iter().any(|higher| {
                    !higher.bounds.is_empty()
                        && higher.kind != OverlayKind::Tooltip
                        && higher.bounds.contains_point(center)
                });
                if covered_by_higher_overlay {
                    continue;
                }
                match rt.router.pick(center) {
                    Some(picked)
                        if picked.node == region.node
                            || hit_owner_map.get(&picked.node).copied() == Some(region.node)
                            || is_node_descendant_of(rt, picked.node, region.node)
                            || (picked.layer == region.layer
                                && picked.z > region.z
                                && region.bounds.contains_rect(&picked.bounds)
                                && entry.bounds.contains_rect(&picked.bounds)) => {}
                    other => {
                        violations.push(OverlayAuditViolation {
                            kind: OverlayAuditKind::MenuItemClickability,
                            overlay_key,
                            node_key: region.node,
                            detail: format!(
                                "menu item {:#x} center {:?} picked {:?} instead of self",
                                region.node,
                                center,
                                other.map(|r| (r.node, r.layer, r.z))
                            ),
                        });
                    }
                }
            }
        }
    }

    // 兜底：若 `WindowContentOverlay` 已激活但未出现在 `entries` 中，仍独立审计其子树包络与 `wco_max_z`。
    if !wco_audited
        && let Some(wco) = active_wco
        && wco.z_index >= portal_base
        && !wco.bounds.is_empty()
        && let Some(&root_id) = rt.node_keys.get(&wco.key)
    {
        let mut stack = vec![root_id];
        while let Some(id) = stack.pop() {
            if let Some(&k) = node_to_key.get(&id) {
                for span_key in [k, container_box_surface_key(k)] {
                    if let Some(&(s, e)) = node_spans.get(&span_key)
                        && let Some(slice) = primitives.get(s as usize..e as usize)
                    {
                        for prim in slice {
                            let z = prim.depth_u16();
                            if wco_max_z.is_none_or(|(cur, _)| z > cur) {
                                wco_max_z = Some((z, k));
                            }
                            if z < wco.z_index || z.saturating_sub(wco.z_index) > 63 {
                                violations.push(OverlayAuditViolation {
                                    kind: OverlayAuditKind::AtomicZEnvelope,
                                    overlay_key: wco.key,
                                    node_key: k,
                                    detail: format!(
                                        "WindowContentOverlay primitive z={z} outside [{}, {}]",
                                        wco.z_index,
                                        wco.z_index.saturating_add(63)
                                    ),
                                });
                            }
                        }
                    }
                }
            }
            for child in rt.world.children(id) {
                let is_nested_portal = rt
                    .world
                    .get(child)
                    .is_some_and(|n| n.desc.has(NodeFlags::PORTAL_ROOT));
                if !is_nested_portal {
                    stack.push(child);
                }
            }
        }
    }

    // ── 不变量 5：跨层非穿透 ──────────────────────────────────────────────────
    for upper in &audited_overlays {
        if !is_upper_overlay_kind(upper.kind) {
            continue;
        }
        if let Some((fz, fk)) = flow_max_z
            && fz >= upper.min_surface_z
        {
            violations.push(OverlayAuditViolation {
                kind: OverlayAuditKind::CrossLayerPenetration,
                overlay_key: upper.overlay_key,
                node_key: fk,
                detail: format!(
                    "normal flow max_z ({fz}, node={fk:#x}) >= active {:?} overlay {:#x} min_surface_z ({})",
                    upper.kind, upper.overlay_key, upper.min_surface_z
                ),
            });
        }
        if let Some((wz, wk)) = wco_max_z
            && wz >= upper.min_surface_z
        {
            violations.push(OverlayAuditViolation {
                kind: OverlayAuditKind::CrossLayerPenetration,
                overlay_key: upper.overlay_key,
                node_key: wk,
                detail: format!(
                    "WindowContentOverlay max_z ({wz}, node={wk:#x}) >= active {:?} overlay {:#x} min_surface_z ({})",
                    upper.kind, upper.overlay_key, upper.min_surface_z
                ),
            });
        }
    }

    for lower in &audited_overlays {
        let lower_rank = z_band_rank(ZBand::classify(lower.min_surface_z));
        for upper in &audited_overlays {
            if lower.overlay_key == upper.overlay_key {
                continue;
            }
            let upper_rank = z_band_rank(ZBand::classify(upper.min_surface_z));
            if lower_rank < upper_rank && lower.max_prim_z >= upper.min_surface_z {
                violations.push(OverlayAuditViolation {
                    kind: OverlayAuditKind::CrossLayerPenetration,
                    overlay_key: upper.overlay_key,
                    node_key: lower.max_prim_node,
                    detail: format!(
                        "lower {:?} overlay {:#x} max_z ({}, node={:#x}) >= higher {:?} overlay {:#x} min_surface_z ({})",
                        lower.kind,
                        lower.overlay_key,
                        lower.max_prim_z,
                        lower.max_prim_node,
                        upper.kind,
                        upper.overlay_key,
                        upper.min_surface_z
                    ),
                });
            }
        }
    }

    OverlayStackAudit { violations }
}

/// 求解帧尾已渲染锚点节点的最高有效 Z（综合图元、命中区域与祖先 `z_index`）。
fn resolve_runtime_anchor_effective_z<A: Application>(rt: &AppRuntime<A>, anchor_key: u64) -> u16 {
    let mut max_z: u16 = 0;

    if let Some(&(s, e)) = rt.collector.node_spans.get(&anchor_key)
        && let Some(slice) = rt.collector.primitives.get(s as usize..e as usize)
    {
        for p in slice {
            max_z = max_z.max(p.depth_u16());
        }
    }

    for region in rt.router.regions() {
        if region.node == anchor_key {
            let rz = u16::try_from(region.z).unwrap_or(u16::MAX);
            max_z = max_z.max(rz);
        }
    }

    if let Some(&anchor_id) = rt.node_keys.get(&anchor_key) {
        let mut cur = Some(anchor_id);
        for _ in 0..64 {
            let Some(id) = cur else {
                break;
            };
            if let Some(node) = rt.world.get(id) {
                if node.desc.z_index > 0 {
                    let nz = u16::try_from(node.desc.z_index).unwrap_or(u16::MAX);
                    max_z = max_z.max(nz);
                }
                cur = (!node.parent.is_none()).then_some(node.parent);
            } else {
                break;
            }
        }
    }

    max_z
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AppContext, AppEvent, DirtyFlags, EventOutcome, FloatingSurfaceDesc, FlyoutExtent,
        ViewBuilder, WindowContentOverlayDesc,
    };
    use unbound_abi::RawNodeDesc;
    use unbound_gpu::data::GpuPrimitiveInstance;
    use unbound_math::Vec2;
    use unbound_theme::{SurfaceStyle, ThemeKind, Token};
    use unbound_widgets::{OverlaySurfaceAuditRecord, SurfaceChrome, SurfaceContext};

    struct EmptyAuditApp;

    impl Application for EmptyAuditApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, _ui: &mut ViewBuilder<'_>) {}
    }

    #[test]
    fn ghost_transparent_surface_without_backdrop_is_flagged_and_paired_backdrop_passes() {
        let mut rt = AppRuntime::new(EmptyAuditApp, Vec2::new(400.0, 300.0));
        rt.frame(1.0 / 60.0);
        assert!(rt.last_frame_overlay_audit().is_clean());

        let ghost_node = 0x2199_0001;
        let rect = Rect::new(20.0, 20.0, 160.0, 90.0);
        rt.collector
            .overlay_surface_audits
            .push(OverlaySurfaceAuditRecord {
                node: ghost_node,
                rect,
                resolved_fill_opacity: 0.08,
                z: 10_000,
            });

        let bad_audit = audit_overlay_stack(&rt);
        assert!(
            bad_audit
                .violations()
                .iter()
                .any(|v| v.kind == OverlayAuditKind::GhostTransparentSurface
                    && v.node_key == ghost_node),
            "expected GhostTransparentSurface violation without BackdropRequest, got {:?}",
            bad_audit.violations()
        );

        let bd = SurfaceChrome::overlay(rect, 10_000)
            .with_node(ghost_node)
            .resolve(SurfaceContext {
                theme: ThemeKind::Dark,
                style: SurfaceStyle::Acrylic,
                supports_backdrop: true,
                ..SurfaceContext::default()
            })
            .backdrop
            .expect("valid backdrop");
        rt.collector.backdrops.push(bd);
        let clean_audit = audit_overlay_stack(&rt);
        assert!(
            clean_audit.is_clean(),
            "paired BackdropRequest must clear GhostTransparentSurface, got {:?}",
            clean_audit.violations()
        );
    }

    #[test]
    fn normal_flow_surface_chrome_overlay_is_flagged() {
        let mut rt = AppRuntime::new(EmptyAuditApp, Vec2::new(400.0, 300.0));
        rt.frame(1.0 / 60.0);

        let flow_node = 0x2230_0001;
        let rect = Rect::new(16.0, 16.0, 180.0, 80.0);
        rt.collector
            .overlay_surface_audits
            .push(OverlaySurfaceAuditRecord {
                node: flow_node,
                rect,
                resolved_fill_opacity: 1.0,
                z: 300,
            });

        let audit = audit_overlay_stack(&rt);
        assert!(
            audit
                .violations()
                .iter()
                .any(|v| v.kind == OverlayAuditKind::FlowSurfaceChromeOverlay
                    && v.node_key == flow_node),
            "expected FlowSurfaceChromeOverlay for z=300 (< PORTAL_Z_BASE), got {:?}",
            audit.violations()
        );
    }

    #[test]
    fn backdrop_split_z_budget_overflow_and_misalignment_are_flagged() {
        let mut rt = AppRuntime::new(EmptyAuditApp, Vec2::new(500.0, 400.0));
        rt.frame(1.0 / 60.0);

        let ctx = SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            supports_backdrop: true,
            ..SurfaceContext::default()
        };

        // 1. 注入与主底板 z=10_000 错位的 split_z=10_200。
        let mis_node = 0x2230_0010;
        let rect = Rect::new(20.0, 20.0, 140.0, 80.0);
        rt.collector
            .overlay_surface_audits
            .push(OverlaySurfaceAuditRecord {
                node: mis_node,
                rect,
                resolved_fill_opacity: 0.1,
                z: 10_000,
            });
        let bd = SurfaceChrome::overlay(rect, 10_200)
            .with_node(mis_node)
            .resolve(ctx)
            .backdrop
            .expect("backdrop");
        rt.collector.backdrops.push(bd);

        let mis_audit = audit_overlay_stack(&rt);
        assert!(
            mis_audit
                .violations()
                .iter()
                .any(|v| v.kind == OverlayAuditKind::BackdropSplitAlignment
                    && v.node_key == mis_node),
            "expected BackdropSplitAlignment for mismatched split_z, got {:?}",
            mis_audit.violations()
        );

        // 2. 注入 5 个不同正值 split_z，超过 MAX_BACKDROP_TIERS (4)。
        rt.collector.overlay_surface_audits.clear();
        rt.collector.backdrops.clear();
        for (i, z) in [1_200u16, 1_400, 10_000, 10_200, 50_000]
            .into_iter()
            .enumerate()
        {
            let node = 0x2230_0100 + i as u64;
            let r = Rect::new(20.0 + i as f32 * 10.0, 20.0, 120.0, 70.0);
            let req = SurfaceChrome::overlay(r, z)
                .with_node(node)
                .resolve(ctx)
                .backdrop
                .expect("backdrop");
            rt.collector.backdrops.push(req);
        }

        let overflow_audit = audit_overlay_stack(&rt);
        assert!(
            overflow_audit
                .violations()
                .iter()
                .any(|v| v.kind == OverlayAuditKind::BackdropSplitAlignment && v.node_key == 0),
            "expected BackdropSplitAlignment for 5 distinct split_z tiers (> MAX_BACKDROP_TIERS), got {:?}",
            overflow_audit.violations()
        );
    }

    #[test]
    fn window_content_overlay_envelope_and_cross_layer_penetration_are_flagged() {
        const WCO_KEY: u64 = 0x2230_1001;
        const WCO_BODY: u64 = 0x2230_1002;
        const FLOAT_KEY: u64 = 0x2230_1010;
        const FLOAT_TEXT: u64 = 0x2230_1011;

        struct WcoAndFloatApp;

        impl Application for WcoAndFloatApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let wco = WindowContentOverlayDesc::new(WCO_KEY)
                    .full_window()
                    .opaque_occludes_background(true);
                let _ = ui.window_content_overlay(wco, |ov, bounds| {
                    let body = RawNodeDesc::container()
                        .bounds(0.0, 0.0, bounds.width().max(1.0), bounds.height().max(1.0))
                        .fill_token(u32::from(Token::SURFACE.raw()));
                    ov.container(WCO_BODY, body, |_| {});
                });

                let float_desc = FloatingSurfaceDesc::new(Vec2::new(60.0, 60.0))
                    .with_width(FlyoutExtent::fixed(200.0))
                    .with_height(FlyoutExtent::fixed(100.0));
                ui.floating_surface(FLOAT_KEY, float_desc, |fs| {
                    fs.text_primary(FLOAT_TEXT, "Floating Surface", 14.0, 500);
                });
            }
        }

        let mut rt = AppRuntime::new(WcoAndFloatApp, Vec2::new(640.0, 400.0));
        rt.frame(1.0 / 60.0);
        assert!(
            rt.last_frame_overlay_audit().is_clean(),
            "healthy WindowContentOverlay + FloatingSurface must pass cleanly, got {:?}",
            rt.last_frame_overlay_audit().violations()
        );

        // 模拟回归：将 WindowContentOverlay 内节点图元深度篡改为 1710（越出 [1020, 1083] 且穿刺 FloatingSurface）。
        let body_surf_key = container_box_surface_key(WCO_BODY);
        let (s, e) = rt
            .collector
            .node_spans
            .get(&body_surf_key)
            .copied()
            .expect("WCO_BODY BoxSurface span");
        for prim in &mut rt.collector.primitives[s as usize..e as usize] {
            prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(1710, prim.opacity());
        }

        let audit = audit_overlay_stack(&rt);
        assert!(
            audit
                .violations()
                .iter()
                .any(|v| v.kind == OverlayAuditKind::AtomicZEnvelope && v.overlay_key == WCO_KEY),
            "expected AtomicZEnvelope violation on WindowContentOverlay subtree, got {:?}",
            audit.violations()
        );
        assert!(
            audit
                .violations()
                .iter()
                .any(|v| v.kind == OverlayAuditKind::CrossLayerPenetration
                    && v.overlay_key == FLOAT_KEY),
            "expected CrossLayerPenetration violation against FloatingSurface, got {:?}",
            audit.violations()
        );
    }
}
