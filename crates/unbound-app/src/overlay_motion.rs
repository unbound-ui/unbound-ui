//! 弹层与下拉菜单滑出双向动效运行时（[`OverlayMotionRuntime`]）、只读 Ghost 退场队列与统一作用域包装。
//!
//! 严格遵循 ADR-0107（Tier 1 ZeroLayout）、ADR-0123（五分类动效策略）、ADR-0126（统一浮层架构）与 ADR-0161：
//! - 按确定性 `panel_key: u64` 追踪全部活跃 `PopupSlide` 弹层的入场、静息与退场进度；
//! - 仅在 `panel_key` 从「未出现 → 首次出现」时以 `t = 0` 启动 [`PopupSlideMotion`]；
//!   同一 `panel_key` 连续帧保持出现期间，即使高度或内容变化（如实时过滤、懒加载回填）也绝不重播，
//!   仅平滑更新接入边 [`SlideEdge`]；
//! - 关闭当帧立即由上层完成 `OverlayEntry`、`HitRegion` 与焦点释放，仅在退场启用、策略允许且非抑制态下
//!   采集关闭前最后有效渲染的只读图元快照（`primitives` / `canvas_primitives`，零 `BackdropRequest` / `split_z`）；
//! - 退场 Ghost 锁定关闭前快照 `z_base`，严守 `[z_base, z_base + 63]` 原子包络，并将阴影保护裁剪框
//!   （`POPUP_SLIDE_SHADOW_BLEED_DP = 32.0`）与关闭前父级 `clip_rect` 求交；
//! - 同 `panel_key` 在退场 Ghost 未收敛时重开：立即取消活跃 Ghost 并沿当前进度平滑反相切回入场，
//!   严格满足 `!(live_mounted && ghost_active)`；
//! - 位移/裁剪与透明度分别受 [`MotionCategory::Movement`] 与 [`MotionCategory::SurfaceFade`] 正交门控；
//! - 每帧 [`OverlayMotionRuntime::tick`] 仅驱动调用方登记 [`crate::AnimationDemand::Continuous`]
//!   并标记 `DirtyFlags::PAINT`（`CpuRedrawTier::Tier1ZeroLayout`，严禁置 `force_rebuild = true` 或触发 Taffy 重排），
//!   全部收敛或遭遇 Resize / `dataset_epoch` 等抑制条件时立即清空快照并精确停表为 `DirtyFlags::NONE`。

use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::hash_map::Entry;
use unbound_anim::{
    GhostPolicy, MotionCategory, MotionPolicy, PopupSlideMotion, PopupSlideSample,
    PresenceSuppressionReason, SlideEdge, satisfies_no_double_image, shadow_safe_clip_rect,
};
use unbound_gpu::GpuTransform;
use unbound_gpu::data::{CLIP_NONE, GpuClipNode, GpuPayload, GpuPrimitiveInstance};
use unbound_math::{Affine2, Rect, Vec2};
use unbound_widgets::{OverlayMotionKind, Placement, SceneCollector, WidgetOutput};

/// 弹层滑出作用域起始标记（`PopupSlideScopeBegin`，ASCII `"PSLB"`）键混入盐值。
pub(crate) const POPUP_SLIDE_SCOPE_BEGIN_SALT: u64 = 0x5053_4C42;

/// 弹层滑出作用域结束标记（`PopupSlideScopeEnd`，ASCII `"PSLE"`）键混入盐值。
pub(crate) const POPUP_SLIDE_SCOPE_END_SALT: u64 = 0x5053_4C45;

/// 单个弹层原子 Z 序包络宽度（`[z_base, z_base + 63]`）。
pub(crate) const OVERLAY_ATOMIC_Z_SPAN: u16 = 63;

/// 单帧步进结果，供 [`crate::AppRuntime`] 决定是否标 `DirtyFlags::PAINT` 与维持动画保活。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct OverlayMotionTickResult {
    /// 步进后是否仍有未收敛的活跃滑出弹层（含正在退场的 Ghost）。
    pub active: bool,
    /// 本帧是否有任意滑出状态机实际推进或发生终态吸附。
    pub any_changed: bool,
    /// 本帧是否有至少一个滑出弹层刚收敛至终态（需补绘一帧以取消裁剪与平移或释放退场 Ghost）。
    pub converged_this_frame: bool,
}

/// 弹层语义互斥分组标识（用于同树同深/更深级联分支的瞬时退场结案）。
///
/// - 根右键菜单传入 `depth = 0`，二级/三级子菜单依次传入 `depth = 1, 2, ...`；
/// - 当同 `root_key` 下有新成员在 `new_depth` 首次出现或从非活体恢复时，
///   立即结案同 `root_key` 且 `depth >= new_depth` 的旧退场 Ghost，
///   同时严格保护同树祖先（`depth < new_depth`）不被误杀。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct OverlayMotionGroup {
    /// 所属弹层树根节点的确定性键（例如根右键菜单的 `entry.key`）。
    pub root_key: u64,
    /// 当前弹层在该树中的层级深度（根为 `0`，二级子菜单为 `1`，依此类推）。
    pub depth: u16,
}

/// 单个弹层的只读纯视觉退场 Ghost 图元快照。
///
/// 严禁包含 `BackdropRequest`、`split_z`、`HitRegion` 或焦点节点，
/// 确保退场期零毛玻璃 tier 增长、零点击拦截、零焦点劫持。
#[derive(Clone, Debug, Default)]
pub(crate) struct OverlayGhostSnapshot {
    /// 剥离瞬态变换与裁剪索引并重映射载荷索引后的普通图元切片。
    pub primitives: Vec<GpuPrimitiveInstance>,
    /// 剥离瞬态变换与裁剪索引并重映射载荷索引后的画布图元切片。
    pub canvas_primitives: Vec<GpuPrimitiveInstance>,
    /// 快照图元引用的只读辅助载荷（字形图集 UV、图像、圆弧、曲线、渐变等），索引与快照内 `extra_payload_idx` 对齐。
    pub payloads: Vec<GpuPayload>,
    /// 关闭前终态面板矩形。
    pub panel_rect: Rect,
    /// 关闭前作用域外层父级裁剪矩形（与阴影保护裁剪框求交）。
    pub parent_clip_rect: Option<Rect>,
    /// 关闭前接入边方向。
    pub edge: SlideEdge,
    /// 关闭前锁定的原子 Z 序基址（重放期间严格钳制在 `[z_base, z_base + 63]`）。
    pub z_base: u16,
    /// 是否以安全壳层占位矩形淡出（`GhostPolicy::ShellPlaceholder`，零原始图元/外部纹理）。
    pub shell_placeholder: bool,
}

/// 活跃/已收敛弹层条目状态。
#[derive(Clone, Debug)]
struct OverlayMotionEntry {
    motion: PopupSlideMotion,
    /// 复用的只读退场图元快照缓冲（保留 `Vec` 容量以避免每帧重新堆分配）。
    ghost: Option<OverlayGhostSnapshot>,
    /// 当前 `ghost` 缓冲是否持有本轮活体期间采集的有效快照。
    ghost_captured: bool,
    /// 本帧是否在 `UiWorld` / `OverlayManager` 中作为活体挂载。
    live_mounted: bool,
    panel_rect: Rect,
    parent_clip_rect: Option<Rect>,
    edge: SlideEdge,
    z_base: u16,
    ghost_policy: GhostPolicy,
    /// 可选语义互斥分组（`None` 表示独立单层弹层）。
    group: Option<OverlayMotionGroup>,
}

impl OverlayMotionEntry {
    #[inline]
    fn has_active_ghost(&self) -> bool {
        !self.live_mounted && self.ghost_captured && self.ghost.is_some()
    }

    #[inline]
    fn active_ghost(&self) -> Option<&OverlayGhostSnapshot> {
        self.ghost_captured.then_some(self.ghost.as_ref()).flatten()
    }

    #[inline]
    fn assert_no_double_image(&self) {
        debug_assert!(
            satisfies_no_double_image(self.live_mounted, self.has_active_ghost()),
            "OverlayMotion invariant violated: live_mounted={} and ghost_active={} cannot both be true",
            self.live_mounted,
            self.has_active_ghost()
        );
    }
}

/// 判断单个归一化后的图元切片是否与已缓存快照完全一致（基于实际 `GpuPayload` 值逐项比对，
/// 严禁将原始 `collector.payloads` 索引直接与快照内重映射后的局部索引比对）。
fn ghost_slice_matches_cached(
    raw_slice: &[GpuPrimitiveInstance],
    cached_slice: &[GpuPrimitiveInstance],
    collector_payloads: &[GpuPayload],
    cached_payloads: &[GpuPayload],
    payload_cursor: &mut usize,
) -> bool {
    let mut cached_idx = 0usize;
    for &raw in raw_slice {
        let mut expected = raw;
        if WidgetOutput::primitive_uses_payload(&expected) {
            let Some(&raw_payload) = collector_payloads.get(expected.extra_payload_idx as usize)
            else {
                // `normalize` 会跳过越界载荷图元，此处保持完全一致。
                continue;
            };
            let Some(&cached_payload) = cached_payloads.get(*payload_cursor) else {
                return false;
            };
            if cached_payload != raw_payload {
                return false;
            }
            expected.extra_payload_idx = u32::try_from(*payload_cursor).unwrap_or(u32::MAX);
            *payload_cursor += 1;
        }
        expected.transform_idx = 0;
        expected.clip_idx = CLIP_NONE;
        let Some(&cached_prim) = cached_slice.get(cached_idx) else {
            return false;
        };
        if cached_prim != expected {
            return false;
        }
        cached_idx += 1;
    }
    cached_idx == cached_slice.len()
}

/// 将自适应弹层落位方向映射为滑出接入锚点边。
///
/// 当弹层贴近视口底部翻转至锚点上方（`Placement::Top*`）时镜像为 [`SlideEdge::FromBottom`]，
/// 其余方向一律保持 [`SlideEdge::FromTop`]。
#[inline]
#[must_use]
pub(crate) const fn slide_edge_from_placement(placement: Option<Placement>) -> SlideEdge {
    match placement {
        Some(Placement::Top | Placement::TopStart | Placement::TopEnd) => SlideEdge::FromBottom,
        _ => SlideEdge::FromTop,
    }
}

/// 解析正交的 `Movement` 与 `SurfaceFade` 通道开关状态。
#[inline]
#[must_use]
pub(crate) const fn resolve_overlay_channels(policy: MotionPolicy) -> (bool, bool) {
    let move_enabled = !policy.should_snap_for(MotionCategory::Movement, false);
    let fade_enabled = !policy.should_snap_for(MotionCategory::SurfaceFade, false);
    (move_enabled, fade_enabled)
}

/// 返回用于驱动 `PopupSlideMotion` 时间轴步进的主分类；若双关或 `reduced_motion` 则返回 `None`。
#[inline]
#[must_use]
pub(crate) const fn driving_category(policy: MotionPolicy) -> Option<MotionCategory> {
    let (move_enabled, fade_enabled) = resolve_overlay_channels(policy);
    if move_enabled {
        Some(MotionCategory::Movement)
    } else if fade_enabled {
        Some(MotionCategory::SurfaceFade)
    } else {
        None
    }
}

/// 计算两个矩形的交集；无交集或退化时返回 `None`。
#[inline]
#[must_use]
pub(crate) fn intersect_rect(a: Rect, b: Rect) -> Option<Rect> {
    let min_x = a.origin.x.max(b.origin.x);
    let min_y = a.origin.y.max(b.origin.y);
    let max_x = a.max().x.min(b.max().x);
    let max_y = a.max().y.min(b.max().y);
    (max_x > min_x && max_y > min_y).then(|| Rect::new(min_x, min_y, max_x - min_x, max_y - min_y))
}

/// 计算阴影保护裁剪框（`POPUP_SLIDE_SHADOW_BLEED_DP = 32.0`）与父级裁剪框的交集。
///
/// - 若存在父级裁剪框且二者无交集，返回 `Some(Rect::ZERO)` 指示调用方完全跳过重放；
/// - 若不存在父级裁剪框，直接返回 `shadow_safe_clip_rect(panel_rect, edge)`。
#[inline]
#[must_use]
pub(crate) fn resolve_shadow_safe_clip_with_parent(
    panel_rect: Rect,
    edge: SlideEdge,
    parent_clip_rect: Option<Rect>,
) -> Option<Rect> {
    let safe_clip = shadow_safe_clip_rect(panel_rect, edge);
    match parent_clip_rect {
        Some(parent) => intersect_rect(safe_clip, parent),
        None => Some(safe_clip),
    }
}

/// 从 `SceneCollector` 读取当前活跃的有限父级 AABB 裁剪框。
#[inline]
#[must_use]
pub(crate) fn current_parent_clip_rect(collector: &SceneCollector) -> Option<Rect> {
    let idx = collector.active_clip_index();
    if idx == CLIP_NONE {
        return None;
    }
    let node = collector.clips.get(idx as usize)?;
    let [min_x, min_y, max_x, max_y] = node.aabb_clip;
    if !min_x.is_finite()
        || !min_y.is_finite()
        || !max_x.is_finite()
        || !max_y.is_finite()
        || max_x <= min_x
        || max_y <= min_y
        || (max_x - min_x) > 1.0e7
        || (max_y - min_y) > 1.0e7
    {
        return None;
    }
    Some(Rect::new(min_x, min_y, max_x - min_x, max_y - min_y))
}

/// 按正交的 `Movement` 与 `SurfaceFade` 策略对 `PopupSlideMotion` 进行采样，并结合父级裁剪框求交。
#[inline]
#[must_use]
fn sample_orthogonal(
    motion: &PopupSlideMotion,
    panel_rect: Rect,
    edge: SlideEdge,
    parent_clip_rect: Option<Rect>,
    policy: MotionPolicy,
) -> Option<(PopupSlideSample, bool)> {
    let (move_enabled, fade_enabled) = resolve_overlay_channels(policy);
    if !motion.is_active() || (!move_enabled && !fade_enabled) {
        return None;
    }
    let raw = motion.sample(panel_rect);
    let (offset, clip_rect, fully_clipped) = if move_enabled {
        match resolve_shadow_safe_clip_with_parent(panel_rect, edge, parent_clip_rect) {
            Some(c) => (raw.offset, Some(c), false),
            None => (raw.offset, None, true),
        }
    } else {
        (Vec2::ZERO, parent_clip_rect, false)
    };
    let opacity = if fade_enabled { raw.opacity } else { 1.0 };
    Some((
        PopupSlideSample {
            progress: raw.progress,
            offset,
            opacity,
            clip_rect,
        },
        fully_clipped,
    ))
}

/// 将图元深度严格钳制在原子包络 `[z_base, z_base + 63]` 内，保持相对 Z 序并应用淡出透明度倍率。
#[inline]
fn clamp_ghost_primitive_z_and_opacity(
    raw: GpuPrimitiveInstance,
    z_base: u16,
    opacity_scale: f32,
) -> GpuPrimitiveInstance {
    let mut p = raw;
    let z_max = z_base.saturating_add(OVERLAY_ATOMIC_Z_SPAN);
    let clamped_z = p.depth_u16().clamp(z_base, z_max);
    let new_op = (p.opacity() * opacity_scale).clamp(0.0, 1.0);
    p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(clamped_z, new_op);
    p
}

/// 窗口级唯一弹层滑出动效运行时（挂载于 [`crate::AppRuntime`]）。
#[derive(Clone, Debug, Default)]
pub(crate) struct OverlayMotionRuntime {
    /// 按确定性 `panel_key` 托管的活跃/已收敛/退场 Ghost 弹层状态表。
    entries: FxHashMap<u64, OverlayMotionEntry>,
    /// 本帧在渲染管线中实际出现过的 `panel_key` 集合（用于帧尾触发退场或回收）。
    seen_this_frame: FxHashSet<u64>,
    /// 复用暂存键缓冲，消除 `end_frame_and_replay` / `reconcile_end_frame` / `tick` 每帧堆分配。
    scratch_keys: Vec<u64>,
    /// 本帧首次出现或从非活体恢复的新成员列表 `(panel_key, panel_rect, group)`，
    /// 用于在帧尾同帧切换时立即结案旧兄弟或空间碰撞的退场 Ghost。
    frame_newly_started: Vec<(u64, Rect, Option<OverlayMotionGroup>)>,
    /// 当前尚未收敛的活跃弹层状态机总数（含入场与退场，O(1) 短路依据）。
    active_count: usize,
    /// 当前处于活跃退场态的 Ghost 总数（O(1) 跳过碰撞检测与退场重放依据）。
    active_exiting_count: usize,
    /// 上一帧宿主视口尺寸（用于检测 Resize 立即清空退场 Ghost）。
    last_viewport: Option<Vec2>,
    /// 本帧累积的抑制位掩码（如 `RESIZE`、`DATASET_EPOCH_CHANGE` 等）。
    frame_suppression: PresenceSuppressionReason,
    /// 最近一帧实际重放的退场 Ghost 总数（用于诊断与测试断言）。
    last_replayed_ghost_count: usize,
    /// 最近一帧退场 Ghost 实际使用的裁剪框记录（仅测试读取）。
    #[cfg(test)]
    last_replayed_clips: FxHashMap<u64, Option<Rect>>,
    /// 累计实际执行快照归一化重建的次数（用于验证静息帧零重映射跳过）。
    #[cfg(test)]
    ghost_snapshot_rebuilds: usize,
}

impl OverlayMotionRuntime {
    /// 构造空的弹层动效运行时。
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    #[inline]
    fn is_entry_active_exiting(entry: &OverlayMotionEntry) -> bool {
        entry.has_active_ghost() && entry.motion.is_active()
    }

    #[inline]
    fn update_counters_delta(
        &mut self,
        was_active: bool,
        now_active: bool,
        was_exiting: bool,
        now_exiting: bool,
    ) {
        match (was_active, now_active) {
            (false, true) => self.active_count += 1,
            (true, false) => self.active_count -= 1,
            _ => {}
        }
        match (was_exiting, now_exiting) {
            (false, true) => self.active_exiting_count += 1,
            (true, false) => self.active_exiting_count -= 1,
            _ => {}
        }
    }

    #[inline]
    fn remove_entry_and_update_counters(&mut self, key: u64) {
        if let Some(removed) = self.entries.remove(&key) {
            if removed.motion.is_active() {
                self.active_count -= 1;
            }
            if Self::is_entry_active_exiting(&removed) {
                self.active_exiting_count -= 1;
            }
        }
    }

    #[inline]
    fn assert_counters_sync(&self) {
        #[cfg(debug_assertions)]
        {
            let actual_active = self
                .entries
                .values()
                .filter(|e| e.motion.is_active())
                .count();
            let actual_exiting = self
                .entries
                .values()
                .filter(|e| Self::is_entry_active_exiting(e))
                .count();
            debug_assert_eq!(
                self.active_count, actual_active,
                "OverlayMotionRuntime active_count out of sync"
            );
            debug_assert_eq!(
                self.active_exiting_count, actual_exiting,
                "OverlayMotionRuntime active_exiting_count out of sync"
            );
        }
    }

    /// 判断新启动/恢复的弹层是否应瞬时结案指定的退场弹层。
    ///
    /// - 同键绝不自杀（同键重开由 `reverse_to_enter` 优先处理）；
    /// - 同树语义组：结案同 `root_key` 且 `exiting.depth >= new.depth`，严禁误杀同树祖先（`exiting.depth < new.depth`）；
    /// - 异组（含任意一方 `group == None`）：基于终态 `panel_rect` 做 AABB 空间碰撞兜底。
    #[inline]
    fn should_cancel_exiting_overlay(
        new_key: u64,
        new_rect: Rect,
        new_group: Option<OverlayMotionGroup>,
        exiting_key: u64,
        exiting_rect: Rect,
        exiting_group: Option<OverlayMotionGroup>,
    ) -> bool {
        if exiting_key == new_key {
            return false;
        }
        if let (Some(ng), Some(eg)) = (new_group, exiting_group) {
            if ng.root_key == eg.root_key {
                return eg.depth >= ng.depth;
            }
        }
        intersect_rect(new_rect, exiting_rect).is_some()
    }

    /// 帧首重置在场键追踪集合（在 `layout_pending` 发射开始前调用）。
    #[cfg(test)]
    pub(crate) fn begin_frame(&mut self) {
        self.begin_frame_with_context(None, PresenceSuppressionReason::NONE);
    }

    /// 帧首重置在场键追踪集合，并传入当帧视口尺寸与外部抑制位掩码。
    ///
    /// 若检测到视口 Resize 或任意退场抑制位命中，则立即清空全部活跃退场 Ghost 快照。
    pub(crate) fn begin_frame_with_context(
        &mut self,
        viewport: Option<Vec2>,
        suppression: PresenceSuppressionReason,
    ) {
        self.seen_this_frame.clear();
        self.frame_newly_started.clear();
        self.last_replayed_ghost_count = 0;
        #[cfg(test)]
        self.last_replayed_clips.clear();

        let mut effective = suppression;
        if let Some(vp) = viewport {
            if let Some(prev) = self.last_viewport {
                if (prev.x - vp.x).abs() > 0.5 || (prev.y - vp.y).abs() > 0.5 {
                    effective |= PresenceSuppressionReason::RESIZE;
                }
            }
            self.last_viewport = Some(vp);
        }
        self.frame_suppression = effective;
        if effective.suppresses_exit() {
            self.invalidate_exiting_ghosts(effective);
        }
    }

    /// 因宿主 Resize、`dataset_epoch` 变更或显式抑制，立即丢弃所有活跃退场 Ghost 快照。
    pub(crate) fn invalidate_exiting_ghosts(&mut self, reason: PresenceSuppressionReason) {
        if !reason.suppresses_exit() {
            return;
        }
        let mut removed_active = 0usize;
        let mut removed_exiting = 0usize;
        self.entries.retain(|_, entry| {
            if entry.live_mounted {
                entry.ghost_captured = false;
                true
            } else {
                if entry.motion.is_active() {
                    removed_active += 1;
                }
                if Self::is_entry_active_exiting(entry) {
                    removed_exiting += 1;
                }
                false
            }
        });
        self.active_count -= removed_active;
        self.active_exiting_count -= removed_exiting;
        self.assert_counters_sync();
    }

    /// 帧尾清理本帧未出现的旧 `panel_key`（无 Ghost 快照或受抑制时 0ms 瞬切，
    /// 有 Ghost 快照且允许退场时切入 `Exiting` 态）。
    #[cfg(test)]
    pub(crate) fn end_frame(&mut self) {
        let policy = MotionPolicy::normal();
        let suppression = self.frame_suppression;
        self.reconcile_end_frame(policy, suppression);
    }

    /// 帧尾对账全部本帧未出现的弹层并向 [`SceneCollector`] 重放所有活跃退场 Ghost 图元快照。
    ///
    /// - 关闭当帧即已由上层完成 `OverlayEntry`、`HitRegion` 与焦点释放；
    /// - 本方法仅追加纯视觉只读图元（零 `HitRegion`、零焦点、零 `BackdropRequest` / `split_z`）；
    /// - 所有重放图元严格钳制在关闭前快照的原子包络 `[z_base, z_base + 63]` 内，
    ///   且阴影保护裁剪框与父级 `clip_rect` 求交。
    pub(crate) fn end_frame_and_replay(
        &mut self,
        collector: &mut SceneCollector,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
    ) -> usize {
        let combined_suppression = self.frame_suppression | suppression;
        self.reconcile_end_frame(policy, combined_suppression);
        if combined_suppression.suppresses_exit() || driving_category(policy).is_none() {
            self.invalidate_exiting_ghosts(PresenceSuppressionReason::POLICY_DISABLED);
            self.last_replayed_ghost_count = 0;
            return 0;
        }
        // O(1) 短路：无活跃退场 Ghost 时直接跳过全表遍历与重放。
        if self.active_exiting_count == 0 {
            self.last_replayed_ghost_count = 0;
            self.assert_counters_sync();
            return 0;
        }

        let saved_z_guard = collector.active_z_guard();
        let mut replayed = 0usize;
        self.scratch_keys.clear();
        for (&key, entry) in &self.entries {
            entry.assert_no_double_image();
            if entry.live_mounted {
                continue;
            }
            let Some(ghost) = entry.active_ghost() else {
                self.scratch_keys.push(key);
                continue;
            };
            if !entry.motion.is_active() {
                self.scratch_keys.push(key);
                continue;
            }
            let Some((sample, fully_clipped)) = sample_orthogonal(
                &entry.motion,
                ghost.panel_rect,
                ghost.edge,
                ghost.parent_clip_rect,
                policy,
            ) else {
                self.scratch_keys.push(key);
                continue;
            };
            #[cfg(test)]
            self.last_replayed_clips.insert(key, sample.clip_rect);
            if fully_clipped {
                continue;
            }
            if !ghost.shell_placeholder
                && ghost.primitives.is_empty()
                && ghost.canvas_primitives.is_empty()
            {
                continue;
            }
            Self::replay_ghost_into_collector(collector, ghost, sample);
            replayed += 1;
        }
        collector.set_active_z_guard(saved_z_guard);
        while let Some(key) = self.scratch_keys.pop() {
            self.remove_entry_and_update_counters(key);
        }
        self.last_replayed_ghost_count = replayed;
        self.assert_counters_sync();
        replayed
    }

    fn reconcile_end_frame(
        &mut self,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
    ) {
        let drive_cat = driving_category(policy);
        let suppress_exit = suppression.suppresses_exit() || drive_cat.is_none();
        self.scratch_keys.clear();

        let mut active_delta: isize = 0;
        let mut exiting_delta: isize = 0;

        for (&key, entry) in &mut self.entries {
            if self.seen_this_frame.contains(&key) {
                let was_exiting = Self::is_entry_active_exiting(entry);
                entry.live_mounted = true;
                let now_exiting = Self::is_entry_active_exiting(entry);
                if was_exiting && !now_exiting {
                    exiting_delta -= 1;
                }
                continue;
            }
            let was_active = entry.motion.is_active();
            let was_exiting = Self::is_entry_active_exiting(entry);

            // 本帧未出现（浮层已关闭）。
            if suppress_exit || !entry.ghost_policy.allows_ghost() {
                entry.ghost_captured = false;
                self.scratch_keys.push(key);
            } else if entry.live_mounted {
                entry.live_mounted = false;
                let exiting_rect = entry
                    .active_ghost()
                    .map_or(entry.panel_rect, |g| g.panel_rect);
                let cancelled_by_new =
                    self.frame_newly_started
                        .iter()
                        .any(|&(new_key, new_rect, new_group)| {
                            Self::should_cancel_exiting_overlay(
                                new_key,
                                new_rect,
                                new_group,
                                key,
                                exiting_rect,
                                entry.group,
                            )
                        });
                if cancelled_by_new || !entry.ghost_captured || entry.ghost.is_none() {
                    // 被同帧新兄弟/空间碰撞弹层接替，或无可用只读快照：直接瞬时结案释放。
                    entry.ghost_captured = false;
                    self.scratch_keys.push(key);
                } else {
                    let cat = drive_cat.unwrap_or(MotionCategory::Movement);
                    let exiting = entry.motion.reverse_to_exit(cat, policy);
                    if !exiting {
                        entry.ghost_captured = false;
                        self.scratch_keys.push(key);
                    }
                }
            } else if !entry.motion.is_active() || !entry.ghost_captured || entry.ghost.is_none() {
                entry.ghost_captured = false;
                self.scratch_keys.push(key);
            }

            let now_active = entry.motion.is_active();
            let now_exiting = Self::is_entry_active_exiting(entry);
            active_delta += (now_active as isize) - (was_active as isize);
            exiting_delta += (now_exiting as isize) - (was_exiting as isize);
        }

        self.active_count = self
            .active_count
            .checked_add_signed(active_delta)
            .expect("OverlayMotionRuntime active_count underflow/overflow");
        self.active_exiting_count = self
            .active_exiting_count
            .checked_add_signed(exiting_delta)
            .expect("OverlayMotionRuntime active_exiting_count underflow/overflow");

        while let Some(key) = self.scratch_keys.pop() {
            self.remove_entry_and_update_counters(key);
        }
        self.assert_counters_sync();
    }

    fn replay_ghost_into_collector(
        collector: &mut SceneCollector,
        ghost: &OverlayGhostSnapshot,
        sample: PopupSlideSample,
    ) {
        let z_band = crate::z_band_for_base(ghost.z_base);
        collector.set_active_z_guard(Some((ghost.z_base, z_band)));

        let clip_idx = if let Some(clip_rect) = sample.clip_rect {
            collector.push_visual_clip(
                GpuClipNode::from_aabb(clip_rect.to_min_max_array()),
                clip_rect,
            );
            collector.active_clip_index()
        } else {
            CLIP_NONE
        };

        let tx_idx = if sample.offset.x.abs() > 1e-4 || sample.offset.y.abs() > 1e-4 {
            collector.push_visual_transform(GpuTransform::from_affine(Affine2::translation(
                sample.offset,
            )));
            collector.active_transform_index()
        } else {
            0
        };

        let opacity_scale = sample.opacity.clamp(0.0, 1.0);
        if opacity_scale > 1e-4 {
            if ghost.shell_placeholder {
                if ghost.panel_rect.size.x > 0.0 && ghost.panel_rect.size.y > 0.0 {
                    let mut p = crate::presence::make_shell_placeholder_prim(
                        ghost.panel_rect,
                        ghost.z_base,
                        opacity_scale,
                    );
                    p.clip_idx = clip_idx;
                    p.transform_idx = tx_idx;
                    collector.primitives.push(p);
                }
            } else {
                let payload_base = u32::try_from(collector.payloads.len()).unwrap_or(u32::MAX);
                if !ghost.payloads.is_empty() {
                    collector.payloads.extend_from_slice(&ghost.payloads);
                }
                for &raw in &ghost.primitives {
                    let mut p =
                        clamp_ghost_primitive_z_and_opacity(raw, ghost.z_base, opacity_scale);
                    p.clip_idx = clip_idx;
                    p.transform_idx = tx_idx;
                    if WidgetOutput::primitive_uses_payload(&p) {
                        p.extra_payload_idx = p.extra_payload_idx.saturating_add(payload_base);
                    }
                    collector.primitives.push(p);
                }
                for &raw in &ghost.canvas_primitives {
                    let mut p =
                        clamp_ghost_primitive_z_and_opacity(raw, ghost.z_base, opacity_scale);
                    p.clip_idx = clip_idx;
                    p.transform_idx = tx_idx;
                    if WidgetOutput::primitive_uses_payload(&p) {
                        p.extra_payload_idx = p.extra_payload_idx.saturating_add(payload_base);
                    }
                    collector.canvas_primitives.push(p);
                }
            }
        }

        if tx_idx != 0 {
            collector.pop_transform();
        }
        if clip_idx != CLIP_NONE {
            collector.pop_clip();
        }
    }

    /// 按 `panel_key` 采样或首次启动弹层滑出入场状态机（兼容既有调用方）。
    ///
    /// - 首次出现：以 `t = 0` 启动 [`PopupSlideMotion`]；若当前 `policy` 双关或 `reduced_motion`，
    ///   则首帧即落入已收敛态并返 `None`。
    /// - 同 `panel_key` 退场中重开：立即清空活跃 Ghost 并沿当前进度平滑反相切回 `Entering`。
    /// - 连续帧保持出现：绝不重播动画，仅更新 `edge` 与几何元数据。
    /// - 已收敛至终态时返回 `None`，零变换、零裁剪、零透明度衰减。
    pub(crate) fn sample_or_start(
        &mut self,
        panel_key: u64,
        panel_rect: Rect,
        edge: SlideEdge,
        policy: MotionPolicy,
    ) -> Option<PopupSlideSample> {
        self.sample_or_start_with_meta(
            panel_key,
            panel_rect,
            edge,
            0,
            None,
            GhostPolicy::Snapshot,
            policy,
        )
    }

    /// 带完整原子 `z_base`、父级裁剪框与 `GhostPolicy` 的采样/启动/反相重开入口（默认独立无分组）。
    #[expect(clippy::too_many_arguments)]
    pub(crate) fn sample_or_start_with_meta(
        &mut self,
        panel_key: u64,
        panel_rect: Rect,
        edge: SlideEdge,
        z_base: u16,
        parent_clip_rect: Option<Rect>,
        ghost_policy: GhostPolicy,
        policy: MotionPolicy,
    ) -> Option<PopupSlideSample> {
        self.sample_or_start_with_group(
            panel_key,
            panel_rect,
            edge,
            z_base,
            parent_clip_rect,
            ghost_policy,
            None,
            policy,
        )
    }

    /// 带语义互斥分组 [`OverlayMotionGroup`]、原子 `z_base`、父级裁剪框与 `GhostPolicy` 的采样/启动/反相重开入口。
    ///
    /// - 同 `panel_key` 退场中重开：优先执行 `reverse_to_enter` 平滑反相，绝不自杀；
    /// - 新成员首次出现或从非活体恢复时：
    ///   1. 记录到 `frame_newly_started` 供帧尾结案同帧关闭的旧兄弟/碰撞弹层；
    ///   2. 若当前已有活跃退场 Ghost（`active_exiting_count > 0`），立即瞬时结案同树 `depth >= new_depth`
    ///      或异组 AABB 空间碰撞的旧退场 Ghost（严禁误杀同树祖先 `depth < new_depth`）。
    #[expect(clippy::too_many_arguments)]
    pub(crate) fn sample_or_start_with_group(
        &mut self,
        panel_key: u64,
        panel_rect: Rect,
        edge: SlideEdge,
        z_base: u16,
        parent_clip_rect: Option<Rect>,
        ghost_policy: GhostPolicy,
        group: Option<OverlayMotionGroup>,
        policy: MotionPolicy,
    ) -> Option<PopupSlideSample> {
        self.seen_this_frame.insert(panel_key);
        let drive_cat = driving_category(policy);
        let mut newly_started_or_recovered = false;

        let sample = match self.entries.entry(panel_key) {
            Entry::Vacant(slot) => {
                newly_started_or_recovered = true;
                let motion = if let Some(cat) = drive_cat {
                    PopupSlideMotion::start(edge, cat, policy)
                } else {
                    PopupSlideMotion::settled(edge, true, MotionCategory::Movement)
                };
                let is_active = motion.is_active();
                let sample = sample_orthogonal(&motion, panel_rect, edge, parent_clip_rect, policy)
                    .map(|(s, _)| s);
                slot.insert(OverlayMotionEntry {
                    motion,
                    ghost: None,
                    ghost_captured: false,
                    live_mounted: true,
                    panel_rect,
                    parent_clip_rect,
                    edge,
                    z_base,
                    ghost_policy,
                    group,
                });
                if is_active {
                    self.active_count += 1;
                }
                sample
            }
            Entry::Occupied(mut slot) => {
                let entry = slot.get_mut();
                let was_active = entry.motion.is_active();
                let was_exiting_counted = Self::is_entry_active_exiting(entry);
                let was_non_live = !entry.live_mounted;
                let was_exiting = was_non_live || entry.motion.phase().is_exiting();
                if was_non_live {
                    newly_started_or_recovered = true;
                }
                entry.live_mounted = true;
                if was_non_live || was_exiting {
                    entry.ghost_captured = false;
                }
                entry.panel_rect = panel_rect;
                entry.parent_clip_rect = parent_clip_rect;
                entry.edge = edge;
                if z_base > 0 {
                    entry.z_base = z_base;
                }
                entry.ghost_policy = ghost_policy;
                entry.group = group;
                entry.motion.set_edge(edge);

                if was_exiting {
                    if let Some(cat) = drive_cat {
                        let _ = entry.motion.reverse_to_enter(cat, policy);
                    } else {
                        entry.motion.snap_to_end();
                    }
                } else if entry.motion.is_active() && drive_cat.is_none() {
                    entry.motion.snap_to_end();
                }

                let now_active = entry.motion.is_active();
                let now_exiting_counted = Self::is_entry_active_exiting(entry);
                entry.assert_no_double_image();
                let s =
                    sample_orthogonal(&entry.motion, panel_rect, edge, parent_clip_rect, policy)
                        .map(|(s, _)| s);
                self.update_counters_delta(
                    was_active,
                    now_active,
                    was_exiting_counted,
                    now_exiting_counted,
                );
                s
            }
        };

        if newly_started_or_recovered {
            self.frame_newly_started
                .push((panel_key, panel_rect, group));
            // O(1) 短路：仅当存在活跃退场 Ghost 时才扫描结案冲突退场成员。
            if self.active_exiting_count > 0 {
                self.scratch_keys.clear();
                for (&key, entry) in &self.entries {
                    if !Self::is_entry_active_exiting(entry) {
                        continue;
                    }
                    let exiting_rect = entry
                        .active_ghost()
                        .map_or(entry.panel_rect, |g| g.panel_rect);
                    if Self::should_cancel_exiting_overlay(
                        panel_key,
                        panel_rect,
                        group,
                        key,
                        exiting_rect,
                        entry.group,
                    ) {
                        self.scratch_keys.push(key);
                    }
                }
                while let Some(key) = self.scratch_keys.pop() {
                    self.remove_entry_and_update_counters(key);
                }
            }
        }

        self.assert_counters_sync();
        sample
    }

    /// 在弹层作用域结束时采集关闭前最后有效渲染的只读图元快照（零 `BackdropRequest` / `split_z`）。
    ///
    /// - 若策略双关、`reduced_motion`、`GhostPolicy::Suppress` 或处于退场抑制态，直接短路零克隆；
    /// - 当 `restore_opacity == false` 且图元、载荷与元数据与已缓存快照完全一致时，跳过重映射与克隆；
    /// - 需要重建时原地复用 `entry.ghost` 内 `Vec` 容量，消除静息帧与切换帧的重复堆分配。
    #[expect(clippy::too_many_arguments)]
    pub(crate) fn capture_ghost_snapshot(
        &mut self,
        panel_key: u64,
        panel_rect: Rect,
        edge: SlideEdge,
        z_base: u16,
        parent_clip_rect: Option<Rect>,
        ghost_policy: GhostPolicy,
        primitives: &[GpuPrimitiveInstance],
        canvas_primitives: &[GpuPrimitiveInstance],
        collector_payloads: &[GpuPayload],
        pushed_opacity: f32,
        policy: MotionPolicy,
    ) {
        if driving_category(policy).is_none()
            || !ghost_policy.allows_ghost()
            || self.frame_suppression.suppresses_exit()
        {
            if let Some(entry) = self.entries.get_mut(&panel_key) {
                let was_exiting = Self::is_entry_active_exiting(entry);
                entry.ghost_captured = false;
                if was_exiting {
                    self.active_exiting_count -= 1;
                }
            }
            self.assert_counters_sync();
            return;
        }
        let Some(entry) = self.entries.get_mut(&panel_key) else {
            return;
        };
        if !entry.live_mounted {
            return;
        }
        let is_shell_placeholder = ghost_policy == GhostPolicy::ShellPlaceholder;
        let restore_opacity = pushed_opacity.is_finite()
            && pushed_opacity > 0.01
            && (pushed_opacity - 1.0).abs() > 1e-4;

        // 一致性快速跳过：未施加透明度还原且元数据、图元、实际载荷值完全一致时，直接复用旧快照。
        if !restore_opacity && entry.ghost_captured {
            if let Some(cached) = entry.ghost.as_ref() {
                let meta_matches = cached.panel_rect == panel_rect
                    && cached.parent_clip_rect == parent_clip_rect
                    && cached.edge == edge
                    && cached.z_base == z_base
                    && cached.shell_placeholder == is_shell_placeholder;
                if meta_matches {
                    let content_matches = if is_shell_placeholder {
                        true
                    } else {
                        let mut payload_cursor = 0usize;
                        ghost_slice_matches_cached(
                            primitives,
                            &cached.primitives,
                            collector_payloads,
                            &cached.payloads,
                            &mut payload_cursor,
                        ) && ghost_slice_matches_cached(
                            canvas_primitives,
                            &cached.canvas_primitives,
                            collector_payloads,
                            &cached.payloads,
                            &mut payload_cursor,
                        ) && payload_cursor == cached.payloads.len()
                    };
                    if content_matches {
                        entry.panel_rect = panel_rect;
                        entry.parent_clip_rect = parent_clip_rect;
                        entry.edge = edge;
                        if z_base > 0 {
                            entry.z_base = z_base;
                        }
                        entry.ghost_policy = ghost_policy;
                        return;
                    }
                }
            }
        }

        let normalize = |slice: &[GpuPrimitiveInstance],
                         out: &mut Vec<GpuPrimitiveInstance>,
                         out_payloads: &mut Vec<GpuPayload>| {
            out.clear();
            if out.capacity() < slice.len() {
                out.reserve(slice.len() - out.capacity());
            }
            for &raw in slice {
                let mut p = raw;
                if WidgetOutput::primitive_uses_payload(&p) {
                    let Some(&payload) = collector_payloads.get(p.extra_payload_idx as usize)
                    else {
                        continue;
                    };
                    let local_idx = u32::try_from(out_payloads.len()).unwrap_or(u32::MAX);
                    out_payloads.push(payload);
                    p.extra_payload_idx = local_idx;
                }
                p.transform_idx = 0;
                p.clip_idx = CLIP_NONE;
                if restore_opacity {
                    let base_op = (p.opacity() / pushed_opacity).clamp(0.0, 1.0);
                    p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(p.depth_u16(), base_op);
                }
                out.push(p);
            }
        };

        let ghost = entry
            .ghost
            .get_or_insert_with(OverlayGhostSnapshot::default);
        ghost.panel_rect = panel_rect;
        ghost.parent_clip_rect = parent_clip_rect;
        ghost.edge = edge;
        ghost.z_base = z_base;
        ghost.shell_placeholder = is_shell_placeholder;
        ghost.primitives.clear();
        ghost.canvas_primitives.clear();
        ghost.payloads.clear();
        if !is_shell_placeholder {
            normalize(primitives, &mut ghost.primitives, &mut ghost.payloads);
            normalize(
                canvas_primitives,
                &mut ghost.canvas_primitives,
                &mut ghost.payloads,
            );
        }

        entry.panel_rect = panel_rect;
        entry.parent_clip_rect = parent_clip_rect;
        entry.edge = edge;
        if z_base > 0 {
            entry.z_base = z_base;
        }
        entry.ghost_policy = ghost_policy;
        // 注意：活体在场期 `entry.ghost` 暂存为关闭后只读快照时，仅在退场转换后才视为 `ghost_active`；
        // 因此保持 `satisfies_no_double_image(live_mounted, ghost_active)`：
        // 活体在场期间不会重放此快照，只在下帧消失后 `live_mounted = false` 时重放。
        entry.ghost_captured = true;
        #[cfg(test)]
        {
            self.ghost_snapshot_rebuilds += 1;
        }
        self.assert_counters_sync();
    }

    /// 推进所有活跃弹层滑出状态机（含退场 Ghost）`dt_secs` 秒。
    ///
    /// 收敛后精确停表并释放退场 Ghost 快照，后续调用在全部收敛状态下返回全 `false`（O(1) 短路零唤醒）。
    pub(crate) fn tick(&mut self, dt_secs: f32, policy: MotionPolicy) -> OverlayMotionTickResult {
        let mut res = OverlayMotionTickResult::default();
        if self.active_count == 0 {
            self.assert_counters_sync();
            return res;
        }
        if !dt_secs.is_finite() || dt_secs <= 0.0 {
            res.active = self.has_active_animations();
            return res;
        }
        let drive_cat = driving_category(policy);
        self.scratch_keys.clear();
        let mut finished_active = 0usize;
        let mut finished_exiting = 0usize;

        for (&key, entry) in &mut self.entries {
            if !entry.motion.is_active() {
                continue;
            }
            let was_exiting = Self::is_entry_active_exiting(entry);
            let still_active = if let Some(cat) = drive_cat {
                entry.motion.step(dt_secs, cat, policy)
            } else {
                if entry.live_mounted {
                    entry.motion.snap_to_end();
                } else {
                    entry.motion.snap_to_hidden();
                }
                false
            };
            res.any_changed = true;
            if still_active {
                res.active = true;
            } else {
                res.converged_this_frame = true;
                finished_active += 1;
                if was_exiting {
                    finished_exiting += 1;
                }
                if !entry.live_mounted {
                    self.scratch_keys.push(key);
                }
            }
        }
        self.active_count -= finished_active;
        self.active_exiting_count -= finished_exiting;
        while let Some(key) = self.scratch_keys.pop() {
            self.entries.remove(&key);
        }
        self.assert_counters_sync();
        res
    }

    /// 返回当前是否存在任意尚未收敛的活跃弹层滑出动画（含退场 Ghost，O(1) 短路）。
    #[inline]
    #[must_use]
    pub(crate) fn has_active_animations(&self) -> bool {
        self.assert_counters_sync();
        self.active_count > 0
    }

    /// 返回累计执行快照归一化重建的次数（仅测试读取）。
    #[cfg(test)]
    #[must_use]
    pub(crate) fn ghost_snapshot_rebuilds(&self) -> usize {
        self.ghost_snapshot_rebuilds
    }

    /// 返回当前处于退场重放态的活跃 Ghost 数量。
    #[cfg(test)]
    #[must_use]
    pub(crate) fn active_ghost_count(&self) -> usize {
        self.entries
            .values()
            .filter(|e| e.has_active_ghost())
            .count()
    }

    /// 查询指定 `panel_key` 是否正在以只读 Ghost 退场。
    #[cfg(test)]
    #[must_use]
    pub(crate) fn is_ghost_active(&self, panel_key: u64) -> bool {
        self.entries
            .get(&panel_key)
            .is_some_and(OverlayMotionEntry::has_active_ghost)
    }

    /// 查询指定 `panel_key` 是否作为活体挂载。
    #[cfg(test)]
    #[must_use]
    pub(crate) fn is_live_mounted(&self, panel_key: u64) -> bool {
        self.entries.get(&panel_key).is_some_and(|e| e.live_mounted)
    }

    /// 查询指定 `panel_key` 当前生命周期阶段。
    #[cfg(test)]
    #[must_use]
    pub(crate) fn phase_of(&self, panel_key: u64) -> Option<unbound_anim::PresencePhase> {
        self.entries.get(&panel_key).map(|e| e.motion.phase())
    }

    /// 查询指定 `panel_key` 当前归一化可见进度。
    #[cfg(test)]
    #[must_use]
    pub(crate) fn progress_of(&self, panel_key: u64) -> Option<f32> {
        self.entries
            .get(&panel_key)
            .map(|e| e.motion.eased_progress())
    }

    /// 查询指定 `panel_key` 退场 Ghost 锁定的原子 `z_base`。
    #[cfg(test)]
    #[must_use]
    pub(crate) fn ghost_z_base(&self, panel_key: u64) -> Option<u16> {
        self.entries
            .get(&panel_key)
            .and_then(|e| e.active_ghost().map(|g| g.z_base))
    }

    /// 查询指定 `panel_key` 最近一帧重放退场 Ghost 时使用的裁剪框。
    #[cfg(test)]
    #[must_use]
    pub(crate) fn last_replayed_clip(&self, panel_key: u64) -> Option<Option<Rect>> {
        self.last_replayed_clips.get(&panel_key).copied()
    }

    /// 返回当前被追踪的在场弹层总数（含已收敛与正在退场的弹层，用于测试与诊断）。
    #[cfg(test)]
    #[must_use]
    pub(crate) fn tracked_panel_count(&self) -> usize {
        self.entries.len()
    }

    /// 为 [`WidgetOutput::overlays`] 中声明了 [`OverlayMotionKind::PopupSlide`] 的浮层表面统一注入当帧滑出采样。
    pub(crate) fn apply_to_widget_overlays(
        &mut self,
        output: &mut WidgetOutput,
        policy: MotionPolicy,
    ) {
        for overlay in &mut output.overlays {
            if overlay.motion == OverlayMotionKind::PopupSlide && overlay.key != 0 {
                let edge = slide_edge_from_placement(overlay.placement);
                overlay.slide_sample =
                    self.sample_or_start(overlay.key, overlay.bounds, edge, policy);
            }
        }
    }
}

/// 弹层滑出作用域的栈平衡守卫（确保 `pop_opacity` → `pop_transform` → `pop_clip` 严格逆序出栈）。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct PopupSlideScopeGuard {
    pushed_clip: bool,
    pushed_transform: bool,
    pushed_opacity: bool,
    pushed_opacity_value: Option<f32>,
}

impl PopupSlideScopeGuard {
    /// 返回作用域压栈的透明度倍率（未压栈时为 `1.0`）。
    #[inline]
    #[must_use]
    pub(crate) const fn pushed_opacity(&self) -> f32 {
        match self.pushed_opacity_value {
            Some(v) => v,
            None => 1.0,
        }
    }

    /// 按与入栈严格相反的顺序弹出作用域状态。
    pub(crate) fn pop(self, collector: &mut SceneCollector) {
        if self.pushed_opacity {
            collector.pop_opacity();
        }
        if self.pushed_transform {
            collector.pop_transform();
        }
        if self.pushed_clip {
            collector.pop_clip();
        }
    }
}

/// 向 [`SceneCollector`] 压入单帧滑出视觉作用域（先压世界空间阴影保护裁剪框，再压平移变换，最后压淡入透明度）。
///
/// 该顺序确保：
/// 1. 阴影保护裁剪框锚定在终态落位边缘不动；
/// 2. 面板图元与毛玻璃背板在裁剪框内从锚点边平滑滑入；
/// 3. `HitRegion` 与 `OverlayEntry.bounds` 保持终态落位矩形不变。
#[must_use]
pub(crate) fn push_popup_slide_scope(
    collector: &mut SceneCollector,
    sample: PopupSlideSample,
) -> PopupSlideScopeGuard {
    let mut guard = PopupSlideScopeGuard::default();
    if let Some(clip_rect) = sample.clip_rect {
        collector.push_visual_clip(
            GpuClipNode::from_aabb(clip_rect.to_min_max_array()),
            clip_rect,
        );
        guard.pushed_clip = true;
    }
    if sample.offset.x.abs() > 1e-4 || sample.offset.y.abs() > 1e-4 {
        collector.push_visual_transform(GpuTransform::from_affine(Affine2::translation(
            sample.offset,
        )));
        guard.pushed_transform = true;
    }
    if sample.opacity < 0.9999 {
        collector.push_opacity(sample.opacity);
        guard.pushed_opacity = true;
        guard.pushed_opacity_value = Some(sample.opacity);
    }
    guard
}

/// 统一弹层滑出作用域包装：按确定性 `panel_key` 采样入场进度，并在活跃期间向 `SceneCollector`
/// 注入阴影保护裁剪 + 平移 + 淡入作用域，收敛后零开销直通；同时在作用域尾采集只读退场 Ghost 快照。
#[cfg(test)]
pub(crate) fn with_popup_slide_scope<R>(
    runtime: &mut OverlayMotionRuntime,
    collector: &mut SceneCollector,
    policy: MotionPolicy,
    panel_key: u64,
    panel_rect: Rect,
    edge: SlideEdge,
    emit: impl FnOnce(&mut SceneCollector) -> R,
) -> R {
    with_popup_slide_scope_with_z(
        runtime,
        collector,
        policy,
        panel_key,
        panel_rect,
        edge,
        0,
        GhostPolicy::Snapshot,
        emit,
    )
}

/// 带原子 `z_base` 锁定与 `GhostPolicy` 的统一弹层滑出作用域包装（默认独立无分组）。
#[cfg(test)]
#[expect(clippy::too_many_arguments)]
pub(crate) fn with_popup_slide_scope_with_z<R>(
    runtime: &mut OverlayMotionRuntime,
    collector: &mut SceneCollector,
    policy: MotionPolicy,
    panel_key: u64,
    panel_rect: Rect,
    edge: SlideEdge,
    z_base: u16,
    ghost_policy: GhostPolicy,
    emit: impl FnOnce(&mut SceneCollector) -> R,
) -> R {
    with_popup_slide_scope_with_group(
        runtime,
        collector,
        policy,
        panel_key,
        panel_rect,
        edge,
        z_base,
        ghost_policy,
        None,
        emit,
    )
}

/// 带语义互斥分组 [`OverlayMotionGroup`]、原子 `z_base` 锁定与 `GhostPolicy` 的统一弹层滑出作用域包装。
#[expect(clippy::too_many_arguments)]
pub(crate) fn with_popup_slide_scope_with_group<R>(
    runtime: &mut OverlayMotionRuntime,
    collector: &mut SceneCollector,
    policy: MotionPolicy,
    panel_key: u64,
    panel_rect: Rect,
    edge: SlideEdge,
    z_base: u16,
    ghost_policy: GhostPolicy,
    group: Option<OverlayMotionGroup>,
    emit: impl FnOnce(&mut SceneCollector) -> R,
) -> R {
    let parent_clip_rect = current_parent_clip_rect(collector);
    let prims_before = collector.primitives.len();
    let canvas_before = collector.canvas_primitives.len();
    let (result, pushed_opacity) = if let Some(sample) = runtime.sample_or_start_with_group(
        panel_key,
        panel_rect,
        edge,
        z_base,
        parent_clip_rect,
        ghost_policy,
        group,
        policy,
    ) {
        let guard = push_popup_slide_scope(collector, sample);
        let op = guard.pushed_opacity();
        let res = emit(collector);
        guard.pop(collector);
        (res, op)
    } else {
        (emit(collector), 1.0)
    };
    runtime.capture_ghost_snapshot(
        panel_key,
        panel_rect,
        edge,
        z_base,
        parent_clip_rect,
        ghost_policy,
        &collector.primitives[prims_before..],
        &collector.canvas_primitives[canvas_before..],
        &collector.payloads,
        pushed_opacity,
        policy,
    );
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_anim::{CategoryMotionPolicy, PresencePhase, shadow_safe_clip_rect};

    fn make_test_prim(z: u16, opacity: f32) -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, opacity),
            ..Default::default()
        }
    }

    #[test]
    fn first_appearance_starts_at_t0_and_height_change_never_replays() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let key = 0x1001;
        let rect_v1 = Rect::new(100.0, 200.0, 220.0, 160.0);

        // 第 0 帧：首次出现 -> t = 0，位移 -12dp，透明度 0.0，裁剪框顶边紧贴 y = 200。
        rt.begin_frame();
        let s0 = rt
            .sample_or_start(key, rect_v1, SlideEdge::FromTop, policy)
            .expect("first frame must be active");
        rt.end_frame();
        assert_eq!(s0.progress, 0.0);
        assert_eq!(s0.offset, Vec2::new(0.0, -12.0));
        assert_eq!(s0.opacity, 0.0);
        assert_eq!(
            s0.clip_rect,
            Some(shadow_safe_clip_rect(rect_v1, SlideEdge::FromTop))
        );
        assert!(rt.has_active_animations());

        // 推进 75ms，并在第 1 帧改变面板高度（模拟实时过滤或懒加载回填）-> 不重播，继续沿当前进度采样。
        let tick1 = rt.tick(0.075, policy);
        assert!(tick1.active);
        assert!(tick1.any_changed);
        assert!(!tick1.converged_this_frame);

        let rect_v2 = Rect::new(100.0, 200.0, 220.0, 80.0);
        rt.begin_frame();
        let s1 = rt
            .sample_or_start(key, rect_v2, SlideEdge::FromTop, policy)
            .expect("mid frame must remain active");
        rt.end_frame();
        assert!(s1.progress > 0.5 && s1.progress < 1.0);
        assert!(s1.offset.y > -12.0 && s1.offset.y < 0.0);
        assert_eq!(
            s1.clip_rect,
            Some(shadow_safe_clip_rect(rect_v2, SlideEdge::FromTop))
        );

        // 再推进 75ms -> 精确收敛停表。
        let tick2 = rt.tick(0.075, policy);
        assert!(!tick2.active);
        assert!(tick2.any_changed);
        assert!(tick2.converged_this_frame);
        assert!(!rt.has_active_animations());

        // 收敛后再次改变面板高度 -> 绝不重播（返回 None）。
        let rect_v3 = Rect::new(100.0, 200.0, 220.0, 300.0);
        rt.begin_frame();
        assert!(
            rt.sample_or_start(key, rect_v3, SlideEdge::FromTop, policy)
                .is_none()
        );
        rt.end_frame();
        assert!(!rt.has_active_animations());

        // 静止帧继续 tick -> 全 false，零唤醒。
        let idle = rt.tick(0.016, policy);
        assert_eq!(idle, OverlayMotionTickResult::default());
    }

    #[test]
    fn end_frame_clears_absent_keys_without_ghost_snapshot() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let rect = Rect::new(200.0, 120.0, 180.0, 140.0);
        let sub_a = 0x2001;
        let sub_b = 0x2002;

        // 帧 1：打开二级子菜单 A（未采集 Ghost 快照）。
        rt.begin_frame();
        assert!(
            rt.sample_or_start(sub_a, rect, SlideEdge::FromTop, policy)
                .is_some()
        );
        rt.end_frame();
        assert_eq!(rt.tracked_panel_count(), 1);
        let _ = rt.tick(0.08, policy);

        // 帧 2：快速切换至同级二级子菜单 B -> B 从 t = 0 起播，A 在帧尾立即清理。
        rt.begin_frame();
        let sb = rt
            .sample_or_start(sub_b, rect, SlideEdge::FromTop, policy)
            .expect("new submenu must start at t = 0");
        rt.end_frame();
        assert_eq!(sb.progress, 0.0);
        assert_eq!(rt.tracked_panel_count(), 1);

        // 帧 3：全部关闭 -> 无快照时帧尾清空，0ms 瞬切且立即停表。
        rt.begin_frame();
        rt.end_frame();
        assert_eq!(rt.tracked_panel_count(), 0);
        assert!(!rt.has_active_animations());

        // 帧 4：重新打开 A -> 重新从 t = 0 播放。
        rt.begin_frame();
        let sa_reopen = rt
            .sample_or_start(sub_a, rect, SlideEdge::FromTop, policy)
            .expect("reopened panel must start fresh");
        rt.end_frame();
        assert_eq!(sa_reopen.progress, 0.0);
    }

    #[test]
    fn closing_replays_readonly_ghost_locked_to_atomic_z_base_and_frees_on_converge() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let mut collector = SceneCollector::new(1);
        let panel_key = 0x4001;
        let panel_rect = Rect::new(100.0, 100.0, 200.0, 160.0);
        let z_base: u16 = 4096;

        // 帧 1：打开并采集带图元（含超出 z_base+63 的异常测试图元与正常图元）与毛玻璃背板的弹层。
        rt.begin_frame_with_context(
            Some(Vec2::new(1280.0, 720.0)),
            PresenceSuppressionReason::NONE,
        );
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut collector,
            policy,
            panel_key,
            panel_rect,
            SlideEdge::FromTop,
            z_base,
            GhostPolicy::Snapshot,
            |c| {
                c.primitives.push(make_test_prim(z_base + 5, 1.0));
                c.primitives.push(make_test_prim(z_base + 200, 1.0));
                c.primitives
                    .push(make_test_prim(z_base.saturating_sub(50), 1.0));
            },
        );
        rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        let _ = rt.tick(0.20, policy);
        assert!(!rt.has_active_animations());
        assert_eq!(rt.ghost_z_base(panel_key), Some(z_base));

        // 帧 2：弹层关闭 -> 本帧不再发射活体，end_frame_and_replay 启动退场并重放只读 Ghost。
        collector.primitives.clear();
        collector.canvas_primitives.clear();
        collector.regions.clear();
        collector.backdrops.clear();

        rt.begin_frame_with_context(
            Some(Vec2::new(1280.0, 720.0)),
            PresenceSuppressionReason::NONE,
        );
        let replayed =
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed, 1);
        assert!(rt.is_ghost_active(panel_key));
        assert!(!rt.is_live_mounted(panel_key));
        assert!(rt.has_active_animations());
        assert!(
            collector.regions.is_empty(),
            "exit ghost must emit zero HitRegions"
        );
        assert!(
            collector.backdrops.is_empty(),
            "exit ghost must emit zero BackdropRequests"
        );
        assert_eq!(collector.primitives.len(), 3);
        for p in &collector.primitives {
            let z = p.depth_u16();
            assert!(
                z >= z_base && z <= z_base + OVERLAY_ATOMIC_Z_SPAN,
                "ghost z {z} escaped atomic envelope [{z_base}, {}]",
                z_base + OVERLAY_ATOMIC_Z_SPAN
            );
        }

        // 推进 60ms（半程）：仍在退场且透明度衰减至 (0, 1)。
        let mid = rt.tick(0.060, policy);
        assert!(mid.active);
        collector.primitives.clear();
        rt.begin_frame_with_context(
            Some(Vec2::new(1280.0, 720.0)),
            PresenceSuppressionReason::NONE,
        );
        let replayed_mid =
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed_mid, 1);
        assert!(collector.primitives[0].opacity() > 0.0 && collector.primitives[0].opacity() < 1.0);

        // 再推进 100ms -> 退场精确收敛并彻底释放快照。
        let done = rt.tick(0.100, policy);
        assert!(!done.active);
        assert!(done.converged_this_frame);
        assert!(!rt.has_active_animations());
        assert_eq!(rt.active_ghost_count(), 0);
        assert_eq!(rt.tracked_panel_count(), 0);
    }

    #[test]
    fn rapid_reopen_during_exit_cancels_ghost_and_reverses_continuously() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let mut collector = SceneCollector::new(1);
        let key = 0x5001;
        let rect = Rect::new(50.0, 60.0, 180.0, 120.0);

        // 打开并收敛。
        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut collector,
            policy,
            key,
            rect,
            SlideEdge::FromTop,
            1024,
            GhostPolicy::Snapshot,
            |c| c.primitives.push(make_test_prim(1024, 1.0)),
        );
        rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        let _ = rt.tick(0.20, policy);

        // 关闭并推进一半退场（约 60ms / 120ms）。
        rt.begin_frame();
        assert_eq!(
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE),
            1
        );
        assert!(rt.is_ghost_active(key));
        let _ = rt.tick(0.06, policy);
        let progress_before_reopen = rt.progress_of(key).expect("exiting entry exists");
        assert!(progress_before_reopen > 0.1 && progress_before_reopen < 0.9);

        // 退场未结束时快速重开同一 panel_key -> 取消 Ghost，从当前 progress 反相切回 Entering（无闪回 0）。
        rt.begin_frame();
        let s_reopen = rt
            .sample_or_start_with_meta(
                key,
                rect,
                SlideEdge::FromTop,
                1024,
                None,
                GhostPolicy::Snapshot,
                policy,
            )
            .expect("reopen mid-exit must remain active");
        assert!((s_reopen.progress - progress_before_reopen).abs() < 1e-5);
        assert!(rt.is_live_mounted(key));
        assert!(!rt.is_ghost_active(key));
        assert_eq!(rt.phase_of(key), Some(PresencePhase::Entering));
        rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(rt.active_ghost_count(), 0);
    }

    #[test]
    fn shadow_safe_clip_intersects_with_parent_clip_rect() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let mut collector = SceneCollector::new(1);
        let key = 0x6001;
        let panel_rect = Rect::new(100.0, 100.0, 200.0, 160.0);
        let parent_clip = Rect::new(120.0, 110.0, 140.0, 120.0);

        collector.push_visual_clip(
            GpuClipNode::from_aabb(parent_clip.to_min_max_array()),
            parent_clip,
        );
        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut collector,
            policy,
            key,
            panel_rect,
            SlideEdge::FromTop,
            2048,
            GhostPolicy::Snapshot,
            |c| c.primitives.push(make_test_prim(2048, 1.0)),
        );
        rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        collector.pop_clip();
        let _ = rt.tick(0.20, policy);

        // 关闭并重放 -> 裁剪框必须为 shadow_safe_clip_rect ∩ parent_clip。
        collector.primitives.clear();
        rt.begin_frame();
        let replayed =
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed, 1);
        let expected = intersect_rect(
            shadow_safe_clip_rect(panel_rect, SlideEdge::FromTop),
            parent_clip,
        )
        .expect("must intersect");
        assert_eq!(rt.last_replayed_clip(key), Some(Some(expected)));

        // 父级裁剪完全不相交时跳过重放。
        let disjoint_key = 0x6002;
        let far_parent = Rect::new(900.0, 900.0, 50.0, 50.0);
        collector.push_visual_clip(
            GpuClipNode::from_aabb(far_parent.to_min_max_array()),
            far_parent,
        );
        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut collector,
            policy,
            disjoint_key,
            panel_rect,
            SlideEdge::FromTop,
            2048,
            GhostPolicy::Snapshot,
            |c| c.primitives.push(make_test_prim(2048, 1.0)),
        );
        rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        collector.pop_clip();
        let _ = rt.tick(0.20, policy);

        collector.primitives.clear();
        rt.begin_frame();
        let replayed_disjoint =
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed_disjoint, 0);
        assert!(collector.primitives.is_empty());
    }

    #[test]
    fn orthogonal_movement_and_surface_fade_categories_and_suppression() {
        let panel_rect = Rect::new(80.0, 120.0, 200.0, 160.0);

        // 1. 仅关闭 Movement，保留 SurfaceFade -> 零位移，仅淡入淡出。
        let fade_only = MotionPolicy::normal().with_category(
            MotionCategory::Movement,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let mut rt = OverlayMotionRuntime::new();
        rt.begin_frame();
        let s = rt
            .sample_or_start(0x7001, panel_rect, SlideEdge::FromTop, fade_only)
            .expect("SurfaceFade alone must keep animation active");
        assert_eq!(s.offset, Vec2::ZERO);
        assert_eq!(s.clip_rect, None);
        assert_eq!(s.opacity, 0.0);
        rt.end_frame();

        // 2. 仅关闭 SurfaceFade，保留 Movement -> 透明度恒 1.0，仅位移与裁剪。
        let move_only = MotionPolicy::normal().with_category(
            MotionCategory::SurfaceFade,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let mut rt2 = OverlayMotionRuntime::new();
        rt2.begin_frame();
        let s2 = rt2
            .sample_or_start(0x7002, panel_rect, SlideEdge::FromTop, move_only)
            .expect("Movement alone must keep animation active");
        assert_eq!(s2.opacity, 1.0);
        assert!(s2.offset.y < 0.0);
        assert!(s2.clip_rect.is_some());
        rt2.end_frame();

        // 3. 双关 -> 0ms 瞬切且零 Ghost 采集。
        let both_off = MotionPolicy::normal()
            .with_category(
                MotionCategory::Movement,
                CategoryMotionPolicy::new(false, 1.0),
            )
            .with_category(
                MotionCategory::SurfaceFade,
                CategoryMotionPolicy::new(false, 1.0),
            );
        let mut rt3 = OverlayMotionRuntime::new();
        let mut collector = SceneCollector::new(1);
        rt3.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt3,
            &mut collector,
            both_off,
            0x7003,
            panel_rect,
            SlideEdge::FromTop,
            1024,
            GhostPolicy::Snapshot,
            |c| c.primitives.push(make_test_prim(1024, 1.0)),
        );
        rt3.end_frame_and_replay(&mut collector, both_off, PresenceSuppressionReason::NONE);
        assert!(!rt3.has_active_animations());
        assert_eq!(rt3.ghost_z_base(0x7003), None);

        // 4. Resize 或 DATASET_EPOCH_CHANGE 立即清空退场 Ghost。
        let normal = MotionPolicy::normal();
        let mut rt4 = OverlayMotionRuntime::new();
        rt4.begin_frame_with_context(
            Some(Vec2::new(1000.0, 700.0)),
            PresenceSuppressionReason::NONE,
        );
        with_popup_slide_scope_with_z(
            &mut rt4,
            &mut collector,
            normal,
            0x7004,
            panel_rect,
            SlideEdge::FromTop,
            1024,
            GhostPolicy::Snapshot,
            |c| c.primitives.push(make_test_prim(1024, 1.0)),
        );
        rt4.end_frame_and_replay(&mut collector, normal, PresenceSuppressionReason::NONE);
        let _ = rt4.tick(0.20, normal);

        rt4.begin_frame_with_context(
            Some(Vec2::new(1000.0, 700.0)),
            PresenceSuppressionReason::NONE,
        );
        assert_eq!(
            rt4.end_frame_and_replay(&mut collector, normal, PresenceSuppressionReason::NONE),
            1
        );
        assert!(rt4.is_ghost_active(0x7004));

        // 触发视口 Resize -> Ghost 立即清空。
        rt4.begin_frame_with_context(
            Some(Vec2::new(1280.0, 720.0)),
            PresenceSuppressionReason::NONE,
        );
        assert_eq!(rt4.active_ghost_count(), 0);
        assert!(!rt4.has_active_animations());
    }

    #[test]
    fn placement_mapping_mirrors_top_variants_to_from_bottom() {
        assert_eq!(
            slide_edge_from_placement(Some(Placement::Top)),
            SlideEdge::FromBottom
        );
        assert_eq!(
            slide_edge_from_placement(Some(Placement::TopStart)),
            SlideEdge::FromBottom
        );
        assert_eq!(
            slide_edge_from_placement(Some(Placement::TopEnd)),
            SlideEdge::FromBottom
        );
        assert_eq!(
            slide_edge_from_placement(Some(Placement::Bottom)),
            SlideEdge::FromTop
        );
        assert_eq!(
            slide_edge_from_placement(Some(Placement::BottomStart)),
            SlideEdge::FromTop
        );
        assert_eq!(
            slide_edge_from_placement(Some(Placement::BottomEnd)),
            SlideEdge::FromTop
        );
        assert_eq!(
            slide_edge_from_placement(Some(Placement::RightStart)),
            SlideEdge::FromTop
        );
        assert_eq!(slide_edge_from_placement(None), SlideEdge::FromTop);
    }

    #[test]
    fn motion_policy_snap_and_scope_preserves_settled_hit_region() {
        let mut rt = OverlayMotionRuntime::new();
        let mut collector = SceneCollector::new(1);
        let panel_rect = Rect::new(80.0, 120.0, 200.0, 160.0);

        // reduced_motion == true -> 首帧即瞬切（零变换、零裁剪、零活跃动画）。
        let reduced = MotionPolicy::reduced();
        rt.begin_frame();
        with_popup_slide_scope(
            &mut rt,
            &mut collector,
            reduced,
            0x3001,
            panel_rect,
            SlideEdge::FromTop,
            |c| {
                assert!(c.transforms.is_empty());
                assert!(c.clips.is_empty());
                assert_eq!(c.active_opacity(), 1.0);
            },
        );
        rt.end_frame();
        assert!(!rt.has_active_animations());

        // 正常策略下，活跃中帧压入裁剪+平移+透明度，且 HitRegion 仍保持终态矩形、毛玻璃背板同步平移裁剪。
        let policy = MotionPolicy::normal();
        rt.begin_frame();
        let _ = rt.sample_or_start(0x3002, panel_rect, SlideEdge::FromTop, policy);
        rt.end_frame();
        let _ = rt.tick(0.05, policy);

        rt.begin_frame();
        with_popup_slide_scope(
            &mut rt,
            &mut collector,
            policy,
            0x3002,
            panel_rect,
            SlideEdge::FromTop,
            |c| {
                let out = WidgetOutput {
                    hit: Some(unbound_input::HitRegion::new(
                        0x3002,
                        unbound_input::HitLayer::Flow,
                        100,
                        panel_rect,
                    )),
                    ..Default::default()
                };
                c.push(0x3002, out);
                let req = unbound_widgets::SurfaceChrome::overlay(panel_rect, 0)
                    .with_node(0x3002)
                    .resolve(
                        unbound_widgets::SurfaceContext::default().with_supports_backdrop(true),
                    )
                    .backdrop
                    .expect("valid");
                c.push_backdrop(req);
            },
        );
        rt.end_frame();

        assert_eq!(collector.regions.len(), 1);
        assert_eq!(collector.regions[0].bounds, panel_rect);
        assert_eq!(collector.backdrops.len(), 1);
        // 顶边被锚定裁剪在 panel_rect.origin.y（120.0），且高度因向上偏移被截去一部分。
        assert_eq!(collector.backdrops[0].rect.origin.y, panel_rect.origin.y);
        assert!(collector.backdrops[0].rect.height() < panel_rect.height());
        assert!(collector.backdrops[0].opacity > 0.0 && collector.backdrops[0].opacity < 1.0);
    }

    #[test]
    fn shell_placeholder_ghost_fades_out_without_capturing_raw_primitives() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let mut collector = SceneCollector::new(1);
        let key = 0x7001;
        let rect = Rect::new(40.0, 60.0, 180.0, 120.0);

        // 帧 1：ShellPlaceholder 策略弹层挂载并产生原始图元。
        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut collector,
            policy,
            key,
            rect,
            SlideEdge::FromTop,
            3072,
            GhostPolicy::ShellPlaceholder,
            |c| c.primitives.push(make_test_prim(3075, 1.0)),
        );
        rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        let _ = rt.tick(0.20, policy);

        // 帧 2：弹层关闭 -> 不得退化为 0ms 瞬切，必须以单张安全壳层占位图元淡出（不含原始图元）。
        collector.primitives.clear();
        rt.begin_frame();
        let replayed =
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed, 1);
        assert!(rt.is_ghost_active(key));
        assert_eq!(collector.primitives.len(), 1);
        assert_eq!(
            collector.primitives[0].local_pos,
            [rect.origin.x, rect.origin.y]
        );
        assert_eq!(collector.primitives[0].size, [rect.size.x, rect.size.y]);
        assert_eq!(collector.primitives[0].depth_u16(), 3072);

        // 推进至收敛 -> 占位 Ghost 自动释放并停表。
        let _ = rt.tick(0.25, policy);
        assert!(!rt.has_active_animations());
        assert_eq!(rt.active_ghost_count(), 0);
    }

    #[test]
    fn exit_ghost_preserves_and_relocates_glyph_payloads_across_frames() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let key = 0x9001;
        let rect = Rect::new(100.0, 120.0, 200.0, 140.0);

        // 帧 1：弹层前存在若干无关载荷，弹层内发射携带高索引 UV 载荷的 Glyph 图元。
        rt.begin_frame();
        let mut col1 = SceneCollector::new(0);
        for i in 0..10u32 {
            col1.payloads.push(GpuPayload {
                p0: [i as f32, i as f32],
                p1: [i as f32 + 0.5, i as f32 + 0.5],
                ..Default::default()
            });
        }
        let expected_uv_a = GpuPayload {
            p0: [0.125, 0.25],
            p1: [0.1875, 0.3125],
            ..Default::default()
        };
        let expected_uv_b = GpuPayload {
            p0: [0.5, 0.625],
            p1: [0.5625, 0.6875],
            ..Default::default()
        };
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut col1,
            policy,
            key,
            rect,
            SlideEdge::FromTop,
            400,
            GhostPolicy::Snapshot,
            |c| {
                let idx_a = c.payloads.len() as u32;
                c.payloads.push(expected_uv_a);
                let mut g_a = make_test_prim(405, 1.0);
                g_a.prim_type_and_flags = u32::from(unbound_gpu::data::PrimType::Glyph as u8);
                g_a.extra_payload_idx = idx_a;
                c.primitives.push(g_a);

                let idx_b = c.payloads.len() as u32;
                c.payloads.push(expected_uv_b);
                let mut g_b = make_test_prim(406, 1.0);
                g_b.prim_type_and_flags = u32::from(unbound_gpu::data::PrimType::GlyphColor as u8);
                g_b.extra_payload_idx = idx_b;
                c.primitives.push(g_b);
            },
        );
        rt.end_frame_and_replay(&mut col1, policy, PresenceSuppressionReason::NONE);
        let _ = rt.tick(0.20, policy);

        // 帧 2：弹层关闭，新帧仅含 2 个无关载荷（长度远小于原索引 10/11）。
        rt.begin_frame();
        let mut col2 = SceneCollector::new(0);
        col2.payloads.push(GpuPayload {
            p0: [99.0, 99.0],
            p1: [100.0, 100.0],
            ..Default::default()
        });
        col2.payloads.push(GpuPayload {
            p0: [88.0, 88.0],
            p1: [89.0, 89.0],
            ..Default::default()
        });
        let replayed = rt.end_frame_and_replay(&mut col2, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed, 1);
        assert_eq!(col2.primitives.len(), 2);
        let got_a = col2.payloads[col2.primitives[0].extra_payload_idx as usize];
        let got_b = col2.payloads[col2.primitives[1].extra_payload_idx as usize];
        assert_eq!((got_a.p0, got_a.p1), (expected_uv_a.p0, expected_uv_a.p1));
        assert_eq!((got_b.p0, got_b.p1), (expected_uv_b.p0, expected_uv_b.p1));

        // 帧 3：连续退场帧在新载荷基址（0）下仍须准确重映射，不可污染快照内部局部索引。
        let _ = rt.tick(0.03, policy);
        rt.begin_frame();
        let mut col3 = SceneCollector::new(0);
        let replayed3 = rt.end_frame_and_replay(&mut col3, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed3, 1);
        assert_eq!(col3.primitives.len(), 2);
        let got_a3 = col3.payloads[col3.primitives[0].extra_payload_idx as usize];
        let got_b3 = col3.payloads[col3.primitives[1].extra_payload_idx as usize];
        assert_eq!((got_a3.p0, got_a3.p1), (expected_uv_a.p0, expected_uv_a.p1));
        assert_eq!((got_b3.p0, got_b3.p1), (expected_uv_b.p0, expected_uv_b.p1));
    }

    #[test]
    fn same_tree_sibling_and_deeper_branch_cancel_ghost_while_preserving_root() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let mut collector = SceneCollector::new(1);

        let root_key = 0xA000;
        let sub_a1 = 0xA001;
        let sub_a2 = 0xA002;
        let sub_b1 = 0xA003;

        let root_rect = Rect::new(40.0, 40.0, 180.0, 200.0);
        let sub_a1_rect = Rect::new(220.0, 40.0, 160.0, 120.0);
        let sub_a2_rect = Rect::new(380.0, 40.0, 160.0, 100.0);
        // 与 A1/A2 在空间上完全不重叠，纯靠同树语义组触发瞬时结案。
        let sub_b1_rect = Rect::new(220.0, 300.0, 160.0, 120.0);

        // 帧 1：打开根菜单(d=0) + 二级 A1(d=1) + 三级 A2(d=2)，并收敛。
        rt.begin_frame();
        with_popup_slide_scope_with_group(
            &mut rt,
            &mut collector,
            policy,
            root_key,
            root_rect,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 0 }),
            |c| c.primitives.push(make_test_prim(4096, 1.0)),
        );
        with_popup_slide_scope_with_group(
            &mut rt,
            &mut collector,
            policy,
            sub_a1,
            sub_a1_rect,
            SlideEdge::FromTop,
            4160,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 1 }),
            |c| c.primitives.push(make_test_prim(4160, 1.0)),
        );
        with_popup_slide_scope_with_group(
            &mut rt,
            &mut collector,
            policy,
            sub_a2,
            sub_a2_rect,
            SlideEdge::FromTop,
            4224,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 2 }),
            |c| c.primitives.push(make_test_prim(4224, 1.0)),
        );
        assert_eq!(
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE),
            0
        );
        let _ = rt.tick(0.20, policy);
        assert!(!rt.has_active_animations());

        // 帧 2：同帧从 A1→A2 切换至兄弟分支 B1(d=1) -> A1(d=1) 与 A2(d=2) 立即结案，零退场 Ghost，根菜单 d=0 不受影响。
        collector.primitives.clear();
        rt.begin_frame();
        with_popup_slide_scope_with_group(
            &mut rt,
            &mut collector,
            policy,
            root_key,
            root_rect,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 0 }),
            |c| c.primitives.push(make_test_prim(4096, 1.0)),
        );
        with_popup_slide_scope_with_group(
            &mut rt,
            &mut collector,
            policy,
            sub_b1,
            sub_b1_rect,
            SlideEdge::FromTop,
            4160,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 1 }),
            |c| c.primitives.push(make_test_prim(4160, 1.0)),
        );
        let replayed =
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed, 0, "sibling switch must cancel old branch ghosts");
        assert!(!rt.is_ghost_active(sub_a1));
        assert!(!rt.is_ghost_active(sub_a2));
        assert!(rt.is_live_mounted(root_key));
        assert!(rt.is_live_mounted(sub_b1));
        assert_eq!(rt.active_ghost_count(), 0);
        assert_eq!(rt.tracked_panel_count(), 2);

        // 帧 3：鼠标滑回根菜单普通项（无新兄弟接替）-> B1 保留 120ms 正常退场 Ghost。
        let _ = rt.tick(0.20, policy);
        collector.primitives.clear();
        rt.begin_frame();
        with_popup_slide_scope_with_group(
            &mut rt,
            &mut collector,
            policy,
            root_key,
            root_rect,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 0 }),
            |c| c.primitives.push(make_test_prim(4096, 1.0)),
        );
        let replayed_plain_close =
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(
            replayed_plain_close, 1,
            "plain submenu close without sibling must keep 120ms exit ghost"
        );
        assert!(rt.is_ghost_active(sub_b1));

        // 帧 4：B1 退场半程时，同树新兄弟 A1(d=1) 打开 -> 跨帧也必须瞬时结案已在退场中的 B1 Ghost。
        let _ = rt.tick(0.05, policy);
        collector.primitives.clear();
        rt.begin_frame();
        with_popup_slide_scope_with_group(
            &mut rt,
            &mut collector,
            policy,
            root_key,
            root_rect,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 0 }),
            |c| c.primitives.push(make_test_prim(4096, 1.0)),
        );
        with_popup_slide_scope_with_group(
            &mut rt,
            &mut collector,
            policy,
            sub_a1,
            sub_a1_rect,
            SlideEdge::FromTop,
            4160,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 1 }),
            |c| c.primitives.push(make_test_prim(4160, 1.0)),
        );
        let replayed_cross_frame =
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed_cross_frame, 0);
        assert!(!rt.is_ghost_active(sub_b1));
        assert_eq!(rt.active_ghost_count(), 0);
    }

    #[test]
    fn cross_group_aabb_collision_cancels_ghost_without_killing_same_tree_ancestor() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let mut collector = SceneCollector::new(1);

        let key_left = 0xB001;
        let key_far = 0xB002;
        let key_overlap = 0xB003;

        let rect_left = Rect::new(100.0, 100.0, 160.0, 120.0);
        let rect_far = Rect::new(600.0, 100.0, 160.0, 120.0);
        let rect_overlap = Rect::new(180.0, 140.0, 160.0, 120.0);

        // 打开两个独立弹层（group == None）并收敛。
        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut collector,
            policy,
            key_left,
            rect_left,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            |c| c.primitives.push(make_test_prim(4096, 1.0)),
        );
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut collector,
            policy,
            key_far,
            rect_far,
            SlideEdge::FromTop,
            4160,
            GhostPolicy::Snapshot,
            |c| c.primitives.push(make_test_prim(4160, 1.0)),
        );
        rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        let _ = rt.tick(0.20, policy);

        // 同时关闭两者 -> 二者进入退场 Ghost。
        collector.primitives.clear();
        rt.begin_frame();
        assert_eq!(
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE),
            2
        );
        assert_eq!(rt.active_ghost_count(), 2);

        // 新独立弹层与 key_left 终态矩形重叠，与 key_far 不重叠 -> 仅结案 key_left，保留 key_far。
        let _ = rt.tick(0.04, policy);
        collector.primitives.clear();
        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut collector,
            policy,
            key_overlap,
            rect_overlap,
            SlideEdge::FromTop,
            4224,
            GhostPolicy::Snapshot,
            |c| c.primitives.push(make_test_prim(4224, 1.0)),
        );
        let replayed =
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed, 1);
        assert!(!rt.is_ghost_active(key_left));
        assert!(rt.is_ghost_active(key_far));

        // 严禁误杀同树祖先（depth < new_depth）：即使空间重叠也不得结案祖先退场 Ghost。
        let root_key = 0xC000;
        let child_key = 0xC001;
        let overlap_rect = Rect::new(100.0, 100.0, 200.0, 200.0);
        let mut rt2 = OverlayMotionRuntime::new();
        collector.primitives.clear();
        rt2.begin_frame();
        with_popup_slide_scope_with_group(
            &mut rt2,
            &mut collector,
            policy,
            root_key,
            overlap_rect,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 0 }),
            |c| c.primitives.push(make_test_prim(4096, 1.0)),
        );
        rt2.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        let _ = rt2.tick(0.20, policy);

        // 根菜单退场中，子节点（depth=1）在同矩形出现 -> 不得误杀 depth=0 的祖先 Ghost。
        collector.primitives.clear();
        rt2.begin_frame();
        assert_eq!(
            rt2.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE),
            1
        );
        let _ = rt2.tick(0.03, policy);
        collector.primitives.clear();
        rt2.begin_frame();
        with_popup_slide_scope_with_group(
            &mut rt2,
            &mut collector,
            policy,
            child_key,
            overlap_rect,
            SlideEdge::FromTop,
            4160,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 1 }),
            |c| c.primitives.push(make_test_prim(4160, 1.0)),
        );
        assert_eq!(
            rt2.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE),
            1
        );
        assert!(rt2.is_ghost_active(root_key));
    }

    #[test]
    fn capture_ghost_snapshot_skips_unchanged_steady_frames_and_rebuilds_on_payload_change() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let key = 0xD001;
        let rect = Rect::new(40.0, 40.0, 180.0, 120.0);
        let payload_v1 = GpuPayload {
            p0: [0.1, 0.2],
            p1: [0.3, 0.4],
            ..Default::default()
        };
        let payload_v2 = GpuPayload {
            p0: [0.5, 0.6],
            p1: [0.7, 0.8],
            ..Default::default()
        };

        // 帧 1：首次打开并收敛。
        let mut col1 = SceneCollector::new(0);
        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut col1,
            policy,
            key,
            rect,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            |c| {
                // 故意先插入无关前置载荷，测试原始索引 != 快照局部索引的场景。
                c.payloads.push(GpuPayload::default());
                let idx = c.payloads.len() as u32;
                c.payloads.push(payload_v1);
                let mut g = make_test_prim(4096, 1.0);
                g.prim_type_and_flags = u32::from(unbound_gpu::data::PrimType::GlyphColor as u8);
                g.extra_payload_idx = idx;
                c.primitives.push(g);
            },
        );
        rt.end_frame_and_replay(&mut col1, policy, PresenceSuppressionReason::NONE);
        let _ = rt.tick(0.20, policy);
        let builds_after_enter = rt.ghost_snapshot_rebuilds();

        // 帧 2（静息首帧）：pushed_opacity == 1.0，执行一次完整稳定快照采集。
        let mut col2 = SceneCollector::new(0);
        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut col2,
            policy,
            key,
            rect,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            |c| {
                c.payloads.push(GpuPayload::default());
                c.payloads.push(GpuPayload::default());
                let idx = c.payloads.len() as u32;
                c.payloads.push(payload_v1);
                let mut g = make_test_prim(4096, 1.0);
                g.prim_type_and_flags = u32::from(unbound_gpu::data::PrimType::GlyphColor as u8);
                g.extra_payload_idx = idx;
                c.primitives.push(g);
            },
        );
        rt.end_frame_and_replay(&mut col2, policy, PresenceSuppressionReason::NONE);
        let builds_steady = rt.ghost_snapshot_rebuilds();
        assert!(builds_steady >= builds_after_enter);

        // 帧 3（静息续帧）：即使 collector.payloads 前置偏移变化，但实际 payload_v1 未变 -> 零重建跳过。
        let mut col3 = SceneCollector::new(0);
        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut col3,
            policy,
            key,
            rect,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            |c| {
                for _ in 0..5 {
                    c.payloads.push(GpuPayload::default());
                }
                let idx = c.payloads.len() as u32;
                c.payloads.push(payload_v1);
                let mut g = make_test_prim(4096, 1.0);
                g.prim_type_and_flags = u32::from(unbound_gpu::data::PrimType::GlyphColor as u8);
                g.extra_payload_idx = idx;
                c.primitives.push(g);
            },
        );
        rt.end_frame_and_replay(&mut col3, policy, PresenceSuppressionReason::NONE);
        assert_eq!(
            rt.ghost_snapshot_rebuilds(),
            builds_steady,
            "unchanged steady frame must skip snapshot remapping and cloning"
        );

        // 帧 4：实际载荷内容变为 payload_v2 -> 必须重建快照，严禁陈旧。
        let mut col4 = SceneCollector::new(0);
        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut col4,
            policy,
            key,
            rect,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            |c| {
                let idx = c.payloads.len() as u32;
                c.payloads.push(payload_v2);
                let mut g = make_test_prim(4096, 1.0);
                g.prim_type_and_flags = u32::from(unbound_gpu::data::PrimType::GlyphColor as u8);
                g.extra_payload_idx = idx;
                c.primitives.push(g);
            },
        );
        rt.end_frame_and_replay(&mut col4, policy, PresenceSuppressionReason::NONE);
        assert_eq!(
            rt.ghost_snapshot_rebuilds(),
            builds_steady + 1,
            "payload value change must trigger exact snapshot rebuild"
        );

        // 关闭并验证重放的 Ghost 携带的是最新 payload_v2。
        let mut col5 = SceneCollector::new(0);
        rt.begin_frame();
        assert_eq!(
            rt.end_frame_and_replay(&mut col5, policy, PresenceSuppressionReason::NONE),
            1
        );
        let got = col5.payloads[col5.primitives[0].extra_payload_idx as usize];
        assert_eq!((got.p0, got.p1), (payload_v2.p0, payload_v2.p1));
    }

    #[test]
    fn reduced_motion_and_rapid_keyboard_switching_leave_zero_residual_ghosts() {
        let mut rt = OverlayMotionRuntime::new();
        let reduced = MotionPolicy::reduced();
        let mut collector = SceneCollector::new(1);
        let root_key = 0xE000;

        for idx in 1..=5u64 {
            collector.primitives.clear();
            rt.begin_frame();
            with_popup_slide_scope_with_group(
                &mut rt,
                &mut collector,
                reduced,
                root_key + idx,
                Rect::new(200.0, 40.0 + idx as f32 * 24.0, 160.0, 100.0),
                SlideEdge::FromTop,
                4160,
                GhostPolicy::Snapshot,
                Some(OverlayMotionGroup { root_key, depth: 1 }),
                |c| c.primitives.push(make_test_prim(4160, 1.0)),
            );
            let replayed =
                rt.end_frame_and_replay(&mut collector, reduced, PresenceSuppressionReason::NONE);
            assert_eq!(replayed, 0);
            assert_eq!(rt.active_ghost_count(), 0);
            assert!(!rt.has_active_animations());
        }
    }
}
