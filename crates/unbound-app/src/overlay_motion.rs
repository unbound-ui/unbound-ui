//! 弹层与下拉菜单滑出入场动效运行时（[`OverlayMotionRuntime`]）与统一作用域包装。
//!
//! 严格遵循 ADR-0107（Tier 1 ZeroLayout）、ADR-0123（五分类动效策略）与 ADR-0126（统一浮层架构）：
//! - 按确定性 `panel_key: u64` 追踪全部活跃 `PopupSlide` 弹层的入场进度；
//! - 仅在 `panel_key` 从「未出现 → 首次出现」时以 `t = 0` 启动 [`PopupSlideMotion`]；
//!   同一 `panel_key` 连续帧保持出现期间，即使高度或内容变化（如实时过滤、懒加载回填）也绝不重播，
//!   仅平滑更新接入边 [`SlideEdge`]；
//! - 帧尾 [`OverlayMotionRuntime::end_frame`] 立即清理本帧未出现的旧键（关闭 0ms 瞬切、
//!   切换同级二级子菜单即刻清理旧键）；
//! - 每帧 [`OverlayMotionRuntime::tick`] 推进活跃状态机，调用方仅登记 [`crate::AnimationDemand::Continuous`]
//!   并标记 `DirtyFlags::PAINT`（严禁置 `force_rebuild = true` 或触发 Taffy 布局重排），
//!   全部收敛后精确满足 `has_active_animations() == false` 与 `DirtyFlags::NONE`；
//! - 动画过渡期间 `HitRegion` 与 `OverlayEntry.bounds` 恒定保持终态落位矩形不变。

use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::hash_map::Entry;
use unbound_anim::{MotionCategory, MotionPolicy, PopupSlideMotion, PopupSlideSample, SlideEdge};
use unbound_gpu::GpuTransform;
use unbound_gpu::data::GpuClipNode;
use unbound_math::{Affine2, Rect};
use unbound_widgets::{OverlayMotionKind, Placement, SceneCollector, WidgetOutput};

/// 弹层滑出作用域起始标记（`PopupSlideScopeBegin`，ASCII `"PSLB"`）键混入盐值。
pub(crate) const POPUP_SLIDE_SCOPE_BEGIN_SALT: u64 = 0x5053_4C42;

/// 弹层滑出作用域结束标记（`PopupSlideScopeEnd`，ASCII `"PSLE"`）键混入盐值。
pub(crate) const POPUP_SLIDE_SCOPE_END_SALT: u64 = 0x5053_4C45;

/// 单帧步进结果，供 [`crate::AppRuntime`] 决定是否标 `DirtyFlags::PAINT` 与维持动画保活。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct OverlayMotionTickResult {
    /// 步进后是否仍有未收敛的活跃滑出弹层。
    pub active: bool,
    /// 本帧是否有任意滑出状态机实际推进或发生终态吸附。
    pub any_changed: bool,
    /// 本帧是否有至少一个滑出弹层刚收敛至终态（需补绘一帧以取消裁剪与平移）。
    pub converged_this_frame: bool,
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

/// 窗口级唯一弹层滑出动效运行时（挂载于 [`crate::AppRuntime`]）。
#[derive(Clone, Debug, Default)]
pub(crate) struct OverlayMotionRuntime {
    /// 按确定性 `panel_key` 托管的活跃/已收敛在场弹层状态机表。
    entries: FxHashMap<u64, PopupSlideMotion>,
    /// 本帧在渲染管线中实际出现过的 `panel_key` 集合（用于帧尾清理已关闭旧键）。
    seen_this_frame: FxHashSet<u64>,
}

impl OverlayMotionRuntime {
    /// 构造空的弹层动效运行时。
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// 帧首重置在场键追踪集合（在 `layout_pending` 发射开始前调用）。
    pub(crate) fn begin_frame(&mut self) {
        self.seen_this_frame.clear();
    }

    /// 帧尾清理本帧未出现的旧 `panel_key`（关闭 0ms 瞬切、切换二级子菜单即刻释放旧键）。
    pub(crate) fn end_frame(&mut self) {
        self.entries
            .retain(|key, _| self.seen_this_frame.contains(key));
    }

    /// 按 `panel_key` 采样或首次启动弹层滑出入场状态机。
    ///
    /// - 首次出现：以 `t = 0` 启动 [`PopupSlideMotion`]；若当前 `policy` 要求瞬切，则首帧即落入已收敛态并返 `None`。
    /// - 连续帧保持出现：绝不重播动画，仅更新 `edge`（响应位置翻转）并在策略切换为瞬切时立即吸附终态。
    /// - 已收敛至终态时返回 `None`，零变换、零裁剪、零透明度衰减。
    pub(crate) fn sample_or_start(
        &mut self,
        panel_key: u64,
        panel_rect: Rect,
        edge: SlideEdge,
        policy: MotionPolicy,
    ) -> Option<PopupSlideSample> {
        self.seen_this_frame.insert(panel_key);
        match self.entries.entry(panel_key) {
            Entry::Vacant(slot) => {
                let motion = PopupSlideMotion::start(edge, MotionCategory::Movement, policy);
                let sample = motion.is_active().then(|| motion.sample(panel_rect));
                slot.insert(motion);
                sample
            }
            Entry::Occupied(mut slot) => {
                let motion = slot.get_mut();
                motion.set_edge(edge);
                if motion.is_active() && policy.should_snap_for(MotionCategory::Movement, false) {
                    motion.snap_to_end();
                }
                motion.is_active().then(|| motion.sample(panel_rect))
            }
        }
    }

    /// 推进所有活跃弹层滑出状态机 `dt_secs` 秒。
    ///
    /// 收敛后精确停表，后续调用在全部收敛状态下返回全 `false`（零唤醒）。
    pub(crate) fn tick(&mut self, dt_secs: f32, policy: MotionPolicy) -> OverlayMotionTickResult {
        let mut res = OverlayMotionTickResult::default();
        if !dt_secs.is_finite() || dt_secs <= 0.0 {
            res.active = self.has_active_animations();
            return res;
        }
        for motion in self.entries.values_mut() {
            if !motion.is_active() {
                continue;
            }
            let still_active = motion.step(dt_secs, MotionCategory::Movement, policy);
            res.any_changed = true;
            if still_active {
                res.active = true;
            } else {
                res.converged_this_frame = true;
            }
        }
        res
    }

    /// 返回当前是否存在任意尚未收敛的活跃弹层滑出动画。
    #[must_use]
    pub(crate) fn has_active_animations(&self) -> bool {
        self.entries.values().any(PopupSlideMotion::is_active)
    }

    /// 返回当前被追踪的在场弹层总数（含已收敛但仍在场的弹层，用于测试与诊断）。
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
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PopupSlideScopeGuard {
    pushed_clip: bool,
    pushed_transform: bool,
    pushed_opacity: bool,
}

impl PopupSlideScopeGuard {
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
    }
    guard
}

/// 统一弹层滑出作用域包装：按确定性 `panel_key` 采样入场进度，并在活跃期间向 `SceneCollector`
/// 注入阴影保护裁剪 + 平移 + 淡入作用域，收敛后零开销直通。
pub(crate) fn with_popup_slide_scope<R>(
    runtime: &mut OverlayMotionRuntime,
    collector: &mut SceneCollector,
    policy: MotionPolicy,
    panel_key: u64,
    panel_rect: Rect,
    edge: SlideEdge,
    emit: impl FnOnce(&mut SceneCollector) -> R,
) -> R {
    if let Some(sample) = runtime.sample_or_start(panel_key, panel_rect, edge, policy) {
        let guard = push_popup_slide_scope(collector, sample);
        let result = emit(collector);
        guard.pop(collector);
        result
    } else {
        emit(collector)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_anim::{CategoryMotionPolicy, shadow_safe_clip_rect};
    use unbound_math::Vec2;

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
    fn end_frame_clears_absent_keys_for_instant_close_and_submenu_switch() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let rect = Rect::new(200.0, 120.0, 180.0, 140.0);
        let sub_a = 0x2001;
        let sub_b = 0x2002;

        // 帧 1：打开二级子菜单 A。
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

        // 帧 3：全部关闭 -> 帧尾清空，0ms 瞬切且立即停表。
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

        // Movement 分类关闭 -> 首帧即瞬切（零变换、零裁剪、零活跃动画）。
        let no_move = MotionPolicy::normal().with_category(
            MotionCategory::Movement,
            CategoryMotionPolicy::new(false, 1.0),
        );
        rt.begin_frame();
        with_popup_slide_scope(
            &mut rt,
            &mut collector,
            no_move,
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
                    hit: Some(unbound_input::HitRegion::new(0x3002, 1, 100, panel_rect)),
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
}
