//! lang-allow: 中文注释与文档
//! `AppRuntime` 的 `devtools` 域实现。

use crate::AppRuntime;
use crate::Application;
use crate::DirtyFlags;
use crate::render_capture_store::RenderCaptureStore;
use crate::snapshot_cache_pool::ActiveCaptureInput;
use crate::snapshot_cache_pool::ActivePreviewCaptureConfig;
use crate::snapshot_cache_pool::ActivePreviewCaptureScheduler;
use crate::snapshot_cache_pool::ActivePreviewCaptureTarget;
use crate::snapshot_cache_pool::PostFrameRoiCaptureTicket;
use crate::snapshot_cache_pool::SnapshotCacheKey;
use crate::snapshot_cache_pool::SnapshotEntryStatus;
use crate::snapshot_cache_pool::SnapshotInsertOutcome;
use unbound_widgets::SceneCollector;

impl<A: Application> AppRuntime<A> {
    /// 只读访问本窗口独占的 [`RenderCaptureStore`]（完全独立于 `TelemetryMode::Off`）。
    #[must_use]
    pub const fn render_captures(&self) -> &RenderCaptureStore {
        &self.render_captures
    }

    /// 可变访问本窗口独占的 [`RenderCaptureStore`]。
    pub fn render_captures_mut(&mut self) -> &mut RenderCaptureStore {
        &mut self.render_captures
    }

    /// 帧末同步 VRAM 检查器：严格守卫 ADR-0071 按需采集 L1/L2，并轮询异步 PNG 导出任务。
    pub fn sync_vram_inspector(
        &mut self,
        renderer: &mut unbound_gpu::Renderer,
        swapchain_meta: unbound_gpu::vram_inventory::SwapchainVramMeta,
    ) -> bool {
        let mut changed = self.poll_vram_export_tasks(renderer);

        if !self.inspector.enabled()
            || self.inspector.devtools().active_panel != unbound_devtools::DevToolsPanel::Vram
        {
            return changed;
        }

        let now_ms = self.ctx.time * 1000.0;
        if self.inspector.should_sample_vram(now_ms) {
            let snapshot = self.collect_vram_inventory_l1(renderer, swapchain_meta);
            self.inspector.set_vram_inventory(snapshot, now_ms);
            changed = true;
        }

        // L2 按需采集：仅针对当前选中或展开的单页资源收集 `Vec<VramSubItem>` 并缓存。
        let target_ids = self.collect_active_vram_l2_targets();
        if let Some(inventory) = self.inspector.vram_inventory().cloned() {
            for res_id in target_ids {
                if self.inspector.vram_sub_items_for(res_id).is_some() {
                    continue;
                }
                if let Some(res) = inventory.resources.iter().find(|r| r.id == res_id) {
                    let items = self.collect_vram_sub_items_l2(res);
                    self.inspector.insert_vram_sub_items(res_id, items);
                    changed = true;
                }
            }
        }

        if changed {
            // 帧末采样/L2 更新后立即标记 DevTools 重绘，确保下一帧刷新 `last_tree_content_height` 与 `last_scroll_areas`，
            // 避免停靠态切换至 VRAM 页签后滚轮因陈旧的 `0.0` 内容高度而被吞噬。
            let _ = self.mark_devtools_paint();
        }
        changed
    }

    /// 判断当前是否处于直接操纵控件的指针捕获/拖拽会话中（滑块、菜单滑块、滚动条、
    /// 分栏条、弹窗缩放、可拖拽/可刷选 `UiWidget` 等）。
    ///
    /// 此类会话由控件独占指针捕获；运行时在其激活期间必须抑制鼠标 `Hold` / `Drag`
    /// 快捷键抢占，避免拖住或按住不动时捕获被意外取消并导致值复原。
    pub(crate) fn has_active_direct_manipulation_capture(&self) -> bool {
        if self.active_context_menu_slider_drag.is_some()
            || self.active_split_drag.is_some()
            || self.popup_resize_session.is_dragging()
            || self.active_flyout_resize_drag.is_some()
            || self.active_modal_resize_drag
            || self.performance.is_dragging()
        {
            return true;
        }
        if !self.scroll_areas.is_empty() {
            let store = self.widget_state.borrow();
            if self.scroll_areas.iter().any(|area| {
                store
                    .get::<unbound_widgets::ScrollState>(area.id)
                    .is_some_and(|st| st.dragging().is_some())
            }) {
                return true;
            }
        }
        let Some(target) = self
            .router
            .pointer()
            .capture()
            .or_else(|| self.router.pointer().pressed())
        else {
            return false;
        };
        let Some(owner_key) = self.resolve_mounted_widget_key(target) else {
            return false;
        };
        self.mounted_widgets
            .get(&owner_key)
            .is_some_and(|(_, widget)| {
                widget.claims_pointer_drag_erased()
                    && self
                        .active_pointer_down_button
                        .is_none_or(|btn| widget.accepts_pointer_button_erased(btn))
            })
    }

    /// Captures a self-contained primitive snapshot of `key` and its entire subtree
    /// normalized to `(0, 0)`, stripping ancestor scroll-container clipping while
    /// preserving internal subtree rounded clips. Zero synchronous I/O.
    #[must_use]
    pub fn capture_element_snapshot(
        &self,
        key: u64,
    ) -> Option<unbound_widgets::ElementPrimitiveSnapshot> {
        if key == 0 {
            return None;
        }
        let mut subtree_keys = Vec::new();
        fn push_with_derived(out: &mut Vec<u64>, k: u64) {
            if k == 0 {
                return;
            }
            let surface_k = k.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(1);
            let outline_k = k.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(2);
            out.push(k);
            out.push(surface_k);
            out.push(outline_k);
        }
        if let Some(root_id) = self.world.find_key(key) {
            let mut stack = vec![root_id];
            while let Some(node_id) = stack.pop() {
                if let Some(node) = self.world.get(node_id) {
                    push_with_derived(&mut subtree_keys, node.desc.key);
                    for child in self.world.children(node_id) {
                        stack.push(child);
                    }
                }
            }
        }
        if !subtree_keys.contains(&key) {
            push_with_derived(&mut subtree_keys, key);
        }
        self.collector.extract_subtree_snapshot(key, &subtree_keys)
    }

    /// Captures a `K = 3` multi-selection drag snapshot composite (`primary_key` +
    /// up to 2 visible `secondary_keys`, synthesizing congruent rounded theme
    /// backplates for off-viewport selections) within the configured safe envelope.
    #[must_use]
    pub fn capture_drag_snapshot_composite(
        &self,
        primary_key: u64,
        secondary_keys: &[u64],
        total_selected: usize,
        config: &unbound_widgets::DragSnapshotCompositeConfig,
    ) -> Option<unbound_widgets::DragSnapshotComposite> {
        let primary = self.capture_element_snapshot(primary_key)?;
        let max_secondaries = config.max_samples.clamp(1, 3).saturating_sub(1);
        let mut secondaries = Vec::with_capacity(max_secondaries);
        for &sec_key in secondary_keys {
            if sec_key == primary_key || sec_key == 0 {
                continue;
            }
            if secondaries.len() >= max_secondaries {
                break;
            }
            if let Some(snap) = self.capture_element_snapshot(sec_key) {
                secondaries.push(snap);
            }
        }
        Some(unbound_widgets::compose_drag_snapshot(
            &primary,
            &secondaries,
            total_selected,
            config,
        ))
    }

    /// 设置或更新运行时内置托管实时悬停预览的多目标声明式捕获列表（ADR-0133）。
    ///
    /// 支持同窗口多窗格分屏同时托管多个可见激活标签组；按 `active_key` 去重并自动清理
    /// 调度器中已移出的旧键尾帧状态，防止已关闭或切离分屏泄漏定时唤醒。传入空迭代器时立即停表。
    pub fn set_active_preview_capture_targets(
        &mut self,
        targets: impl IntoIterator<Item = ActivePreviewCaptureTarget>,
    ) {
        let mut deduped: Vec<ActivePreviewCaptureTarget> = Vec::new();
        for target in targets {
            if let Some(existing) = deduped
                .iter_mut()
                .find(|item| item.active_key == target.active_key)
            {
                *existing = target;
            } else {
                deduped.push(target);
            }
        }
        if deduped.is_empty() {
            self.active_preview_scheduler.retain_active_keys(&[]);
            self.pending_post_frame_roi_capture = None;
        } else {
            let active_keys: Vec<SnapshotCacheKey> =
                deduped.iter().map(|target| target.active_key).collect();
            self.active_preview_scheduler
                .retain_active_keys(&active_keys);
        }
        self.active_preview_capture_targets = deduped;
        self.preview_targets_stale_this_frame = false;
    }

    /// 设置或清除运行时内置托管实时悬停预览的声明式捕获目标（单目标兼容入口，ADR-0133）。
    ///
    /// 薄委托至 [`Self::set_active_preview_capture_targets`]，保持既有单目标调用方零破坏兼容。
    pub fn set_active_preview_capture_target(
        &mut self,
        target: Option<ActivePreviewCaptureTarget>,
    ) {
        self.set_active_preview_capture_targets(target);
    }

    /// 返回当前已登记的全部声明式实时悬停预览捕获目标切片。
    #[must_use]
    pub fn active_preview_capture_targets(&self) -> &[ActivePreviewCaptureTarget] {
        &self.active_preview_capture_targets
    }

    /// 返回当前已登记的首个声明式实时悬停预览捕获目标（单目标兼容查询）。
    #[must_use]
    pub fn active_preview_capture_target(&self) -> Option<ActivePreviewCaptureTarget> {
        self.active_preview_capture_targets.first().copied()
    }

    /// 只读访问内置托管 [`ActivePreviewCaptureScheduler`]。
    #[must_use]
    pub const fn active_preview_capture_scheduler(&self) -> &ActivePreviewCaptureScheduler {
        &self.active_preview_scheduler
    }

    /// 可变访问内置托管 [`ActivePreviewCaptureScheduler`]。
    pub fn active_preview_capture_scheduler_mut(&mut self) -> &mut ActivePreviewCaptureScheduler {
        &mut self.active_preview_scheduler
    }

    /// 更新内置托管 [`ActivePreviewCaptureScheduler`] 的节流与实时捕获配置。
    pub fn set_active_preview_capture_config(&mut self, config: ActivePreviewCaptureConfig) {
        self.active_preview_scheduler.set_config(config);
    }

    /// 排入本帧主帧后 ROI GPU Blit 捕获票据（由宿主在主帧渲染提交前转交渲染器）。
    pub fn request_post_frame_roi_capture(&mut self, ticket: PostFrameRoiCaptureTicket) {
        self.pending_post_frame_roi_capture = Some(ticket);
    }

    /// 取消尚未提交至渲染器的主帧后 ROI Blit 捕获票据。
    pub fn cancel_post_frame_roi_capture(&mut self) {
        self.pending_post_frame_roi_capture = None;
    }

    /// 清除本帧在短路跳过渲染时未消费的自动捕获抑制标记。
    #[inline]
    pub(crate) fn clear_snapshot_pool_suppress_auto_capture_this_frame(&mut self) {
        self.snapshot_pool_suppress_auto_capture_this_frame = false;
    }

    /// 查询当前帧是否存在待执行的主帧后 ROI 捕获工作（手动请求、到期尾帧或缺失/`Stale`/变更条目）。
    ///
    /// 宿主必须将此结果纳入 [`should_short_circuit_identical_present`]，防止静态收敛帧上的
    /// 尾帧补捕或手动 ROI 捕获被短路跳过并导致 `trailing_deadline_ms` 持续空转唤醒。
    #[must_use]
    pub fn has_pending_post_frame_roi_capture_work(&self) -> bool {
        if self.pending_post_frame_roi_capture.is_some() {
            return true;
        }
        if self.snapshot_pool_suppress_auto_capture_this_frame
            || self.preview_targets_stale_this_frame
            || self.active_preview_capture_targets.is_empty()
        {
            return false;
        }
        let Some(binding) = self.snapshot_cache_pool.as_ref() else {
            return false;
        };
        let pool = binding.pool();
        if pool.is_recovering_from_device_lost()
            || pool.effective_max_bytes()
                < crate::snapshot_cache_pool::SNAPSHOT_RGBA8_BYTES_PER_PIXEL
            || pool.max_slots() == 0
        {
            return false;
        }
        let now_ms = self.time * 1000.0;
        self.active_preview_capture_targets.iter().any(|target| {
            if !pool.is_capture_allowed(target.active_key)
                || !target.roi_logical.iter().all(|v| v.is_finite())
                || target.roi_logical[2] < 1.0
                || target.roi_logical[3] < 1.0
                || self.has_animating_content_transition_overlapping_roi(target.roi_logical)
            {
                return false;
            }
            if let Some(deadline_ms) = self
                .active_preview_scheduler
                .next_deadline_ms_for_key(target.active_key)
            {
                return now_ms >= deadline_ms;
            }
            match pool.entry_status_and_revision(target.active_key) {
                None | Some((SnapshotEntryStatus::Stale, _)) => true,
                Some((SnapshotEntryStatus::Fresh, cached_rev)) => {
                    target.active_playback
                        || cached_rev != self.compute_active_preview_content_revision(target)
                }
            }
        })
    }

    /// 宿主渲染提交前统一执行快照池退役刷新、回收池归零联动与托管实时调度评估（ADR-0133）。
    pub(crate) fn prepare_post_frame_roi_capture(
        &mut self,
        renderer: &mut unbound_gpu::Renderer,
    ) -> Option<PostFrameRoiCaptureTicket> {
        self.maintain_snapshot_cache_pool_before_present(renderer);
        let suppress_auto_capture_this_frame =
            core::mem::take(&mut self.snapshot_pool_suppress_auto_capture_this_frame);
        let targets_stale_this_frame = core::mem::take(&mut self.preview_targets_stale_this_frame);
        let pool_opt = self.snapshot_cache_pool.as_ref().map(|b| b.pool().clone());

        let ticket = if let Some(manual) = self.pending_post_frame_roi_capture.take() {
            Some(manual)
        } else if suppress_auto_capture_this_frame {
            None
        } else if targets_stale_this_frame {
            // 当帧 `reduce` 在 `on_before_render` 之后产生了布局/切页变更，声明式目标键可能仍指向旧标签：
            // 跳过本帧自动捕获并补发一帧纯 PAINT 重绘，由下一帧刷新目标后再捕获，杜绝跨标签覆写。
            self.dirty |= DirtyFlags::PAINT;
            None
        } else if !self.active_preview_capture_targets.is_empty()
            && let Some(pool) = pool_opt.as_ref()
        {
            let viewport_logical = [self.full_viewport.x, self.full_viewport.y];
            let dpi_scale = self.ctx.effective_scale();
            let theme_generation = self.snapshot_theme_generation;
            let now_ms = self.time * 1000.0;
            let inputs: Vec<ActiveCaptureInput> = self
                .active_preview_capture_targets
                .iter()
                .filter(|target| {
                    !self.has_animating_content_transition_overlapping_roi(target.roi_logical)
                })
                .map(|target| {
                    let content_revision = self.compute_active_preview_content_revision(target);
                    ActiveCaptureInput {
                        active_key: target.active_key,
                        content_revision,
                        roi_logical: target.roi_logical,
                        viewport_logical,
                        dpi_scale,
                        theme_generation,
                        hovering_active_tab: target.hovering_active_tab,
                        active_playback: target.active_playback,
                        now_ms,
                        max_target_size: target.max_target_size,
                        max_z_cutoff: target.max_z_cutoff,
                    }
                })
                .collect();
            if inputs.is_empty() {
                None
            } else {
                self.active_preview_scheduler.evaluate_many(pool, &inputs)
            }
        } else {
            None
        };

        if let Some(ticket) = ticket {
            renderer.request_post_frame_roi_capture(ticket.request);
        }
        ticket
    }

    /// 宿主在主帧渲染提交并取得 ROI Blit 结果后调用：若挂接了 [`SnapshotCachePool`] 则经由
    /// 内置 [`ActivePreviewCaptureScheduler::commit_capture`] 统一入池并更新节流时间戳与尾帧状态，
    /// 否则暂存供上层通过 [`Self::take_completed_post_frame_roi_capture`] 读取。
    pub(crate) fn finish_post_frame_roi_capture(
        &mut self,
        ticket: PostFrameRoiCaptureTicket,
        result: unbound_gpu::PostFrameRoiCaptureResult,
        renderer: &mut unbound_gpu::Renderer,
    ) -> Option<SnapshotInsertOutcome> {
        if let Some(binding) = self.snapshot_cache_pool.as_ref() {
            let pool = binding.pool().clone();
            let now_ms = self.time * 1000.0;
            let outcome = self
                .active_preview_scheduler
                .commit_capture(&pool, ticket, result, now_ms);
            pool.flush_retired_to_renderer(renderer);
            return Some(outcome);
        }
        if let Some((_, old)) = self.completed_post_frame_roi_capture.take() {
            renderer.retire_shared_snapshot_texture(old.texture);
        }
        self.completed_post_frame_roi_capture = Some((ticket, result));
        None
    }

    /// 取出未挂接快照池时暂存的主帧后 ROI Blit 捕获产物。
    pub fn take_completed_post_frame_roi_capture(
        &mut self,
    ) -> Option<(
        PostFrameRoiCaptureTicket,
        unbound_gpu::PostFrameRoiCaptureResult,
    )> {
        self.completed_post_frame_roi_capture.take()
    }

    /// 拆借只读场景收集器与可变渲染捕获仓库，供渲染主循环在零拷贝构造 `SceneUpload` 的同时驱动状态机。
    pub fn scene_and_render_captures_mut(&mut self) -> (&SceneCollector, &mut RenderCaptureStore) {
        (&self.collector, &mut self.render_captures)
    }
}
