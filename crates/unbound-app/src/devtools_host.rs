//! 内置 UI DevTools 宿主集成（[`AppRuntime`] 的 DevTools / Inspector 面板与独立窗口路由）。
//!
//! 将停靠/独立 DevTools 面板的生命周期、视口切分、热区命中、指针/滚轮/键盘/文本输入拦截、
//! 右键上下文菜单动作、独立窗口帧发射与按键转译收敛为独立子模块，减轻 `lib.rs` 体积并支持
//! 纯 CPU 单元测试覆盖。

use unbound_gpu::atlas::AtlasUpload;
use unbound_gpu::data::{CLIP_NONE, GpuClipNode, GpuPrimitiveInstance};
use unbound_input::{CursorKind, PointerButton};
use unbound_math::{Rect, Vec2};
use unbound_text::{GlyphCache, TextEngine};
use unbound_widgets::ControlState;

use crate::performance::TelemetryConsumer;
use rustc_hash::FxHashSet;
use unbound_input::FocusId;

use crate::{
    A11yAction, A11yActions, AppKey, AppRuntime, Application, DevToolsUndockedFrame, DirtyFlags,
    Inspector, Modifiers, ROOT, Role, WindowCommand,
};
use unbound_input::FocusCause;

pub(crate) use unbound_devtools::{
    DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID, DEVTOOLS_PANEL_FOCUS_ID, DEVTOOLS_SEARCH_FOCUS_ID,
    DEVTOOLS_STYLE_FILTER_FOCUS_ID, DEVTOOLS_VRAM_SEARCH_FOCUS_ID,
};

/// DevTools 聚焦分割条的规范导航键语义（由 `devtools_input_host` 从输入层转译而来）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DevToolsSplitterKey {
    /// 复位默认尺寸或分割比（`Home` / `Enter` 且未按 `Shift`）。
    Reset,
    /// 向左调节。
    Left,
    /// 向右调节。
    Right,
    /// 向上调节。
    Up,
    /// 向下调节。
    Down,
}

impl<A: Application> AppRuntime<A> {
    /// 独立 DevTools 窗口当前是否允许启用平台 IME。
    #[must_use]
    pub fn is_devtools_undocked_ime_allowed(&self) -> bool {
        self.devtools_undocked_focus.window_active()
            && self
                .devtools_undocked_focus
                .is_ime_allowed(&self.devtools_undocked_focus_tree)
    }

    /// 同步独立 DevTools 窗口的激活态（保留逻辑焦点，绝不 `blur()`）。
    pub fn set_devtools_undocked_window_focused(&mut self, focused: bool) {
        let _ = self.devtools_undocked_focus.set_window_active(focused);
        if !focused {
            self.devtools_undocked_modifiers = Modifiers::default();
            self.devtools_undocked_viewport = None;
        }
        self.sync_devtools_focus_mirrors();
    }

    /// 返回当前 DevTools（停靠或独立窗）在 `FocusManager` 中登记的聚焦节点。
    #[must_use]
    pub(crate) fn devtools_focus_target(&self) -> Option<unbound_input::FocusId> {
        if !self.inspector.enabled() {
            return None;
        }
        let focused = if self.inspector.devtools().dock.is_docked() {
            self.focus.focused()
        } else {
            self.devtools_undocked_focus.focused()
        };
        focused.filter(|id| unbound_devtools::is_devtools_focus_id(*id))
    }

    /// 判断 DevTools 面板或任一子输入框当前是否持有焦点。
    #[must_use]
    pub(crate) fn devtools_panel_has_focus(&self) -> bool {
        self.devtools_focus_target().is_some()
    }

    /// 判断 DevTools 的任一搜索/过滤文本框当前是否聚焦。
    #[must_use]
    pub(crate) fn is_devtools_text_input_focused(&self) -> bool {
        self.devtools_focus_target()
            .is_some_and(unbound_devtools::is_devtools_text_input_focus_id)
    }

    /// 通过 `FocusManager` 统一更新 DevTools 焦点，并单向镜像到 `DevToolsState` 渲染字段。
    pub(crate) fn set_devtools_focus(
        &mut self,
        target: Option<unbound_input::FocusId>,
        cause: FocusCause,
    ) {
        let docked = self.inspector.devtools().dock.is_docked();
        if docked {
            match target {
                Some(id) => {
                    if self.collector.focus_tree().is_focusable(id) {
                        let _ = self.focus.request_focus_in_tree(
                            self.collector.focus_tree(),
                            id,
                            cause,
                        );
                    } else {
                        // 目标节点尚未写入当前帧 `FocusTree`（例如首次开启停靠面板）：
                        // 仅登记 `PendingFocus`，交由本帧 `merge_devtools_panel_output` 回放
                        // `FocusPayload` 后统一 `reconcile` 兑现。
                        self.focus.request_focus(id, cause);
                    }
                }
                None => {
                    if self.devtools_panel_has_focus() {
                        let _ = self.focus.blur();
                    }
                }
            }
            self.sync_focus_context();
        } else {
            match target {
                Some(id) => {
                    if self.devtools_undocked_focus_tree.is_focusable(id) {
                        let _ = self.devtools_undocked_focus.request_focus_in_tree(
                            &self.devtools_undocked_focus_tree,
                            id,
                            cause,
                        );
                    } else {
                        self.devtools_undocked_focus.request_focus(id, cause);
                    }
                }
                None => {
                    let _ = self.devtools_undocked_focus.blur();
                }
            }
        }
        self.sync_devtools_focus_mirrors();
    }

    /// 将 `FocusManager` 中的单一焦点真相源单向同步至 `DevToolsState` 渲染字段（仅用于面板绘制）。
    pub(crate) fn sync_devtools_focus_mirrors(&mut self) {
        let target = self.devtools_focus_target();
        let dt = self.inspector.devtools_mut();
        dt.panel_has_focus = target.is_some();
        dt.search_focused = target == Some(DEVTOOLS_SEARCH_FOCUS_ID);
        dt.style_filter_focused = target == Some(DEVTOOLS_STYLE_FILTER_FOCUS_ID);
        dt.console_search_focused = target == Some(DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID);
        dt.vram.search_focused = target == Some(DEVTOOLS_VRAM_SEARCH_FOCUS_ID);
        dt.frame.search_focused = target == Some(unbound_devtools::DEVTOOLS_FRAME_SEARCH_FOCUS_ID);
        self.sync_vram_active_descendant();
        if self.inspector.devtools().has_active_layout_transitions() {
            self.dirty |= DirtyFlags::PAINT;
        }
    }
}

impl<A: Application> AppRuntime<A> {
    /// DevTools 检查器状态。
    #[must_use]
    pub const fn inspector(&self) -> &Inspector {
        &self.inspector
    }

    /// 可变访问检查器，供外壳侧接线使用（例如菜单项）。
    pub fn inspector_mut(&mut self) -> &mut Inspector {
        self.mark(DirtyFlags::PAINT);
        &mut self.inspector
    }

    /// 返回当前生效的 UI DevTools 内置策略。
    #[must_use]
    pub const fn devtools_policy(&self) -> unbound_devtools::DevToolsPolicy {
        self.devtools_policy
    }

    /// 设置 UI DevTools 内置策略；受 `host_capabilities.devtools` 硬门控，切为 `Disabled` 时自动关闭面板、审查拦截锁与爆炸视图。
    pub fn set_devtools_policy(&mut self, policy: unbound_devtools::DevToolsPolicy) {
        let effective = if self.host_capabilities.devtools {
            policy
        } else {
            unbound_devtools::DevToolsPolicy::Disabled
        };
        let changed = self.devtools_policy != effective;
        self.devtools_policy = effective;
        self.ctx.devtools_policy = effective;
        if effective.is_disabled() {
            if self.exploded_view.is_active() {
                self.set_exploded_view_enabled(false);
            }
            if self.inspector.enabled() || self.inspector.devtools().inspect_intercept_mode {
                self.cleanup_devtools_on_close();
                self.inspector.set_enabled(false);
                self.ctx.devtools_open = false;
                self.sync_devtools_perf_consumer();
                self.sync_devtools_content_viewport();
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
            } else if changed {
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
            }
        } else if changed {
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
        }
    }

    /// 统一处理 DevTools 发起的节点区域截图与失败 Toast 反馈。
    ///
    /// 保留 `world.find_key(key)` 为第一优先级；对非 `UiWorld` 回退投影树节点（ADR-0074 §3），
    /// 回退从当前 `DevToolsSnapshot` / `selected_detail` / `Semantics` 提取 `border_rect` 与
    /// `clip_rect` 并复用 `request_region_screenshot_with_clip_state(...)`。
    fn trigger_devtools_node_screenshot(
        &mut self,
        target_key: Option<u64>,
        missing_detail: String,
        viewport: Vec2,
    ) {
        let result = if let Some(node_id) = target_key.and_then(|key| self.world.find_key(key)) {
            self.request_node_screenshot(node_id)
        } else if let Some((screen_rect, visible_clip, clipped_out)) =
            target_key.and_then(|key| self.resolve_projected_node_screenshot_geometry(key))
        {
            self.request_region_screenshot_with_clip_state(screen_rect, visible_clip, clipped_out)
        } else {
            let err = crate::ClipboardScreenshotError::NodeNotFound(missing_detail);
            self.record_clipboard_screenshot_feedback(Err(err.clone()));
            Err(err)
        };
        if let Err(err) = result {
            let strings =
                unbound_devtools::DevToolsStrings::for_locale(self.inspector.devtools().locale);
            self.inspector.devtools_mut().apply_action(
                unbound_devtools::DevToolsAction::FrameShowToast(format!(
                    "{}: {err}",
                    strings.copy_screenshot
                )),
                viewport,
            );
        }
    }

    /// 按当前 DevTools 开关与顶层面板同步 `TelemetryConsumer::DevToolsPerf` 消费者与控制台订阅守卫。
    ///
    /// 严守 ADR-0103：切入 `DevToolsPanel::Frame` 绝不激活 `TelemetryConsumer::DevToolsPerf`。
    pub(super) fn sync_devtools_perf_consumer(&mut self) {
        let active = self.inspector.enabled()
            && self.inspector.devtools().active_panel
                == unbound_devtools::DevToolsPanel::Performance;
        self.performance
            .set_consumer_active(TelemetryConsumer::DevToolsPerf, active);
        self.sync_devtools_console_subscriber();
    }

    /// 独立 `Frame` 面板激活守卫（与 `TelemetryConsumer::DevToolsPerf` 严格解耦，ADR-0103）。
    #[must_use]
    pub const fn is_frame_panel_active(&self) -> bool {
        self.inspector.enabled()
            && matches!(
                self.inspector.devtools().active_panel,
                unbound_devtools::DevToolsPanel::Frame
            )
    }

    /// 设置或清除控制面 `render_set_diagnostic_mode` 驱动的主视口实时诊断模式覆盖。
    pub fn set_mcp_live_diagnostic_mode(&mut self, mode: Option<unbound_gpu::DiagnosticViewMode>) {
        self.mcp_live_diagnostic_mode = mode;
    }

    /// 计算当前应作用于实时主视口的诊断叠加视图模式：
    /// 优先尊重控制面显式下发的非 `Normal` 实时覆盖；否则仅在 DevTools 开启、`Frame` 面板激活且显式选择
    /// `LiveViewport` 时生效，关闭 DevTools、切回 `Normal`、切离 `Frame` 或切回冻结画布时自动归零。
    #[must_use]
    pub const fn desired_live_diagnostic_mode(&self) -> unbound_gpu::DiagnosticViewMode {
        if let Some(mode) = self.mcp_live_diagnostic_mode {
            return mode;
        }
        if self.is_frame_panel_active()
            && matches!(
                self.inspector.devtools().frame.texture.diagnostic_surface,
                unbound_gpu::DiagnosticSurface::LiveViewport
            )
        {
            self.inspector.devtools().frame.texture.diagnostic_mode
        } else {
            unbound_gpu::DiagnosticViewMode::Normal
        }
    }

    /// 按独立 `frame_panel_active` 守卫将 `RenderCaptureStore` 投影挂载进 [`unbound_devtools::DevToolsSnapshot`]。
    pub(crate) fn populate_frame_snapshot(
        &mut self,
        snapshot: &mut unbound_devtools::DevToolsSnapshot,
    ) {
        let dt_secs = self.inspector.devtools_mut().take_host_frame_dt(self.time);
        self.inspector
            .devtools_mut()
            .set_frame_motion_context(dt_secs, self.ctx.motion_policy);
        if !self.is_frame_panel_active() {
            snapshot.active_capture_id = None;
            snapshot.active_frame_capture = None;
            snapshot.frame_history.clear();
            snapshot.active_pixel_history.clear();
            snapshot.frame_preview_slots = [None, None];
            return;
        }
        let now = std::time::Instant::now();
        let entries = self.render_captures.list_captures(now, None);
        let requested_id = self.inspector.devtools().frame.selected_capture_id;
        let active_id = requested_id
            .filter(|id| self.render_captures.peek(*id).is_some())
            .or_else(|| self.render_captures.latest_capture_id());
        if self.inspector.devtools().frame.selected_capture_id != active_id {
            self.inspector.devtools_mut().frame.selected_capture_id = active_id;
        }
        for entry in &entries {
            let should_pin = active_id == Some(entry.capture_id);
            if entry.pinned != should_pin {
                let _ = self
                    .render_captures
                    .set_pinned(entry.capture_id, should_pin, now, None);
            }
        }
        snapshot.frame_history = entries
            .iter()
            .map(|entry| unbound_devtools::FrameHistorySummary {
                capture_id: entry.capture_id,
                frame_index: entry.frame_index,
                viewport_extent: entry.viewport_extent,
                total_gpu_ms: self
                    .render_captures
                    .peek(entry.capture_id)
                    .and_then(|s| s.result.capture.total_gpu_ms),
                pinned: active_id == Some(entry.capture_id),
                mode: entry.mode,
            })
            .collect();

        if let Some(cid) = active_id {
            if let Some(stored) = self.render_captures.peek(cid) {
                snapshot.active_capture_id = Some(cid);
                snapshot.active_frame_capture = Some(stored.result.capture.clone());
            }
            if let Some(pixel) = self.inspector.devtools().frame.selected_pixel {
                if let Some((cached_cid, cached_px, ref hist)) = self.frame_pixel_history_cache
                    && cached_cid == cid
                    && cached_px == pixel
                {
                    snapshot.active_pixel_history = hist.clone();
                } else {
                    snapshot.active_pixel_history.clear();
                    self.pending_frame_pixel_history = Some((cid, pixel));
                }
            } else {
                snapshot.active_pixel_history.clear();
            }
        } else {
            snapshot.active_capture_id = None;
            snapshot.active_frame_capture = None;
            snapshot.active_pixel_history.clear();
        }
        snapshot.frame_preview_slots = self.last_bound_frame_preview_slots;
    }

    /// 统一解析单个预览槽位逻辑绑定对应的宿主 `vk::ImageView` 与目标标识键（Docked 与 Undocked 双路径共享）。
    fn resolve_preview_slot_view(
        &mut self,
        renderer: &mut unbound_gpu::Renderer,
        binding: &unbound_gpu::PreviewSlotBinding,
        slot_index: usize,
    ) -> Option<(
        crate::devtools_window::PreviewSlotTargetKey,
        unbound_gpu::vk::ImageView,
    )> {
        use unbound_gpu::vk::Handle as _;
        match binding.source {
            unbound_gpu::PreviewSlotSource::VramResource { resource_id } => {
                let vram_binding = self.inspector.vram_inventory().and_then(|inv| {
                    inv.resources.iter().find(|r| r.id == resource_id).map(|r| {
                        unbound_devtools::VramPreviewBinding {
                            kind: r.kind,
                            resource_id: r.id,
                            bindless_slot: r.bindless_slot,
                            layer_index: r.layer_index,
                            dest_rect: Rect::ZERO,
                            uv_min: [0.0, 0.0],
                            uv_max: [1.0, 1.0],
                            channel: unbound_devtools::VramChannelFilter::Rgba,
                            filter: unbound_gpu::ExternalTextureFilter::Linear,
                            linear_source: false,
                        }
                    })
                })?;
                let (key, view) =
                    self.resolve_undocked_vram_preview(renderer, Some(vram_binding))?;
                Some((
                    crate::devtools_window::PreviewSlotTargetKey::Vram(key),
                    view,
                ))
            }
            unbound_gpu::PreviewSlotSource::CapturedRt {
                capture_id,
                snapshot_index,
            } => {
                // 冻结画布诊断叠加视图（非 Normal）：主槽按需走冻结场景离屏重放缓存。
                let diag_mode = self.inspector.devtools().frame.texture.diagnostic_mode;
                let frozen_diag_active = slot_index == 0
                    && diag_mode != unbound_gpu::DiagnosticViewMode::Normal
                    && matches!(
                        self.inspector.devtools().frame.texture.diagnostic_surface,
                        unbound_gpu::DiagnosticSurface::FrozenCanvas
                    );
                if frozen_diag_active
                    && let Some(stored) = self.render_captures.peek(capture_id)
                    && let Some(frozen) = stored.result.capture.frozen_scene.as_ref()
                {
                    let req = unbound_gpu::ReplayRequest {
                        target: unbound_gpu::ReplayTarget::FullFrame,
                        diagnostic_mode: diag_mode,
                        extent_override: None,
                    };
                    if let Ok(entry) = renderer.replay_frozen_scene_cached(
                        stored.result.capture.frame_index,
                        frozen,
                        req,
                    ) {
                        let view = entry.texture.view;
                        return Some((
                            crate::devtools_window::PreviewSlotTargetKey::ReplayedTarget {
                                capture_id,
                                event_id: u32::MAX,
                                view_raw: view.as_raw(),
                            },
                            view,
                        ));
                    }
                }
                let stored = self.render_captures.peek(capture_id)?;
                let tex = stored.result.rt_textures.get(snapshot_index)?;
                let view = tex.view;
                Some((
                    crate::devtools_window::PreviewSlotTargetKey::CapturedRt {
                        capture_id,
                        snapshot_index,
                        view_raw: view.as_raw(),
                    },
                    view,
                ))
            }
            unbound_gpu::PreviewSlotSource::ReplayedTarget {
                capture_id,
                event_id,
            } => {
                let stored = self.render_captures.peek(capture_id)?;
                let frozen = stored.result.capture.frozen_scene.as_ref()?;
                let diag_mode = if slot_index == 0
                    && matches!(
                        self.inspector.devtools().frame.texture.diagnostic_surface,
                        unbound_gpu::DiagnosticSurface::FrozenCanvas
                    ) {
                    self.inspector.devtools().frame.texture.diagnostic_mode
                } else {
                    unbound_gpu::DiagnosticViewMode::Normal
                };
                let target = stored
                    .result
                    .capture
                    .events
                    .iter()
                    .find(|e| e.event_id == event_id)
                    .map_or(
                        unbound_gpu::ReplayTarget::FullFrame,
                        resolve_replay_target_for_event,
                    );
                let req = unbound_gpu::ReplayRequest {
                    target,
                    diagnostic_mode: diag_mode,
                    extent_override: None,
                };
                let entry = renderer
                    .replay_frozen_scene_cached(stored.result.capture.frame_index, frozen, req)
                    .ok()?;
                let view = entry.texture.view;
                Some((
                    crate::devtools_window::PreviewSlotTargetKey::ReplayedTarget {
                        capture_id,
                        event_id,
                        view_raw: view.as_raw(),
                    },
                    view,
                ))
            }
        }
    }

    /// 停靠模式下为当前帧发射的双预览槽位 `[0..2]` 绑定瞬态外部纹理槽位并回填图元；
    /// 失活或解绑时严格走 `wait_all_in_flight_and_unbind_preview`（严禁 `vkDeviceWaitIdle`）。
    pub fn prepare_docked_preview_slots(
        &mut self,
        renderer: &mut unbound_gpu::Renderer,
    ) -> [Option<u32>; 2] {
        let pending = self.pending_docked_preview_slots.clone();
        if pending[0].is_none() && pending[1].is_none() {
            if self.last_bound_frame_preview_slots[0].is_some()
                || self.last_bound_frame_preview_slots[1].is_some()
            {
                let _ = renderer.wait_all_in_flight_and_unbind_preview();
                self.last_bound_frame_preview_slots = [None, None];
            }
            return [None, None];
        }
        let mut bound = [None; 2];
        for (slot_idx, entry) in pending.into_iter().enumerate() {
            let Some((prim_idx, binding)) = entry else {
                if self.last_bound_frame_preview_slots[slot_idx].is_some() {
                    let _ = renderer.wait_all_in_flight_and_unbind_preview();
                }
                continue;
            };
            if let Some((_, view)) = self.resolve_preview_slot_view(renderer, &binding, slot_idx)
                && let Ok(slot) = renderer.bind_preview_slot(slot_idx, view)
                && let Some(prim) = self.collector.primitives.get_mut(prim_idx)
            {
                prim.border_token_or_tex = slot;
                bound[slot_idx] = Some(slot);
            } else if let Some(prim) = self.collector.primitives.get_mut(prim_idx) {
                prim.size = [0.0; 2];
            }
        }
        self.last_bound_frame_preview_slots = bound;
        bound
    }

    /// 独立窗口模式下解析双预览槽位 `[0..2]` 的宿主 `vk::ImageView`（与停靠路径 100% 行为对称）。
    pub fn resolve_undocked_preview_slots(
        &mut self,
        renderer: &mut unbound_gpu::Renderer,
        bindings: &[Option<unbound_gpu::PreviewSlotBinding>; 2],
    ) -> [Option<(
        crate::devtools_window::PreviewSlotTargetKey,
        unbound_gpu::vk::ImageView,
    )>; 2] {
        let s0 = bindings[0]
            .as_ref()
            .and_then(|b| self.resolve_preview_slot_view(renderer, b, 0));
        let s1 = bindings[1]
            .as_ref()
            .and_then(|b| self.resolve_preview_slot_view(renderer, b, 1));
        [s0, s1]
    }

    /// 重置宿主侧已绑定的 Frame 双预览槽缓存（在 `wait_all_in_flight_and_unbind_preview` 后调用）。
    pub fn clear_bound_frame_preview_slots(&mut self) {
        self.last_bound_frame_preview_slots = [None, None];
    }

    /// 返回最近一帧记录的活跃自定义 3D 视口条目切片（供抓帧落库快照 Pixel History 元数据）。
    #[must_use]
    pub fn last_custom_viewports(&self) -> &[crate::CustomViewportFrameEntry] {
        &self.custom_viewport_last_entries
    }

    /// 轮询并执行排队的 `Frame` 像素历史查询，更新缓存并触发 DevTools 重绘。
    pub fn poll_pending_frame_pixel_history(
        &mut self,
        renderer: &mut unbound_gpu::Renderer,
    ) -> bool {
        let Some((capture_id, pixel)) = self.pending_frame_pixel_history.take() else {
            return false;
        };
        let Some(stored) = self.render_captures.peek(capture_id) else {
            return false;
        };
        let query = unbound_gpu::PixelHistoryQuery {
            x: pixel[0],
            y: pixel[1],
            node_spans: stored.node_spans.clone(),
            custom_viewports: stored.custom_viewports.clone(),
        };
        if let Ok(result) = renderer.query_pixel_history(&stored.result, &query) {
            self.frame_pixel_history_cache = Some((capture_id, pixel, result.entries));
            let _ = self.mark_devtools_paint();
            return true;
        }
        false
    }

    /// 轮询并执行待处理的 `FrameExportPng` 私有目录落盘（`<runtime_base>/render-captures/<pid>/`，`0700`/`0600`）。
    pub fn poll_pending_frame_export(&mut self, renderer: &mut unbound_gpu::Renderer) -> bool {
        if !self.pending_frame_export {
            return false;
        }
        self.pending_frame_export = false;
        let strings =
            unbound_devtools::DevToolsStrings::for_locale(self.inspector.devtools().locale);
        let active_cid = self
            .inspector
            .devtools()
            .frame
            .selected_capture_id
            .or_else(|| self.render_captures.latest_capture_id());
        let Some(cid) = active_cid else {
            let msg = format!("{}: {}", strings.tex_export_png, strings.frame_empty_hint);
            self.inspector.devtools_mut().frame.toast = Some((msg, 180));
            let _ = self.mark_devtools_paint();
            return true;
        };
        let Some(stored) = self.render_captures.peek(cid) else {
            let msg = format!("{}: {}", strings.tex_export_png, strings.frame_empty_hint);
            self.inspector.devtools_mut().frame.toast = Some((msg, 180));
            let _ = self.mark_devtools_paint();
            return true;
        };

        let selected_rt = self.inspector.devtools().frame.selected_rt_snapshot;
        let selected_ev = self.inspector.devtools().frame.selected_event_id;
        let replay_before = self.inspector.devtools().frame.replay_before_event;
        let diag_mode = if matches!(
            self.inspector.devtools().frame.texture.diagnostic_surface,
            unbound_gpu::DiagnosticSurface::FrozenCanvas
        ) {
            self.inspector.devtools().frame.texture.diagnostic_mode
        } else {
            unbound_gpu::DiagnosticViewMode::Normal
        };

        let (tag, readback_res) = if let Some(rt_idx) = selected_rt
            && let Some(tex) = stored.result.rt_textures.get(rt_idx)
        {
            (
                format!("snap-{rt_idx}"),
                readback_captured_texture_to_rgba8(&renderer.gpu, tex),
            )
        } else if stored.result.capture.mode == unbound_gpu::CaptureMode::Inspect
            && let Some(ev_id) = selected_ev
            && let Some(frozen) = stored.result.capture.frozen_scene.as_ref()
        {
            let target = stored
                .result
                .capture
                .events
                .iter()
                .position(|e| e.event_id == ev_id)
                .and_then(|pos| {
                    if replay_before {
                        pos.checked_sub(1)
                            .and_then(|p| stored.result.capture.events.get(p))
                    } else {
                        stored.result.capture.events.get(pos)
                    }
                })
                .map_or(
                    unbound_gpu::ReplayTarget::FullFrame,
                    resolve_replay_target_for_event,
                );
            let req = unbound_gpu::ReplayRequest {
                target,
                diagnostic_mode: diag_mode,
                extent_override: None,
            };
            let gpu = renderer.shared_gpu();
            let res = renderer
                .replay_frozen_scene_cached(stored.result.capture.frame_index, frozen, req)
                .map_err(|err| err.to_string())
                .and_then(|entry| readback_captured_texture_to_rgba8(&gpu, &entry.texture));
            (format!("event-{ev_id}"), res)
        } else if let Some(tex) = stored.result.rt_textures.first() {
            (
                "color".to_owned(),
                readback_captured_texture_to_rgba8(&renderer.gpu, tex),
            )
        } else {
            (
                "empty".to_owned(),
                Err("no captured render target available".to_owned()),
            )
        };

        let toast = match readback_res.and_then(|(w, h, rgba)| {
            let png_bytes = crate::control_plane::encode_rgba_png(w, h, &rgba)?;
            let file_name = format!("capture-{cid}-{tag}.png");
            self.render_captures
                .write_private_export_for_capture(
                    cid,
                    &file_name,
                    &png_bytes,
                    std::time::Instant::now(),
                    None,
                )
                .map_err(|err| err.to_string())
        }) {
            Ok(path) => format!("{}: {}", strings.tex_export_png, path.display()),
            Err(err) => format!("{}: {err}", strings.tex_export_failed),
        };
        self.inspector.devtools_mut().frame.toast = Some((toast, 240));
        let _ = self.mark_devtools_paint();
        true
    }

    /// 同步 `ConsoleLogStore` 订阅守卫生命周期：DevTools 打开时持有守卫，关闭时立即释放恢复零唤醒。
    pub(crate) fn sync_devtools_console_subscriber(&mut self) {
        if self.inspector.enabled() {
            let store = crate::console_capture::ConsoleLogStore::global();
            if self.console_subscription.is_none() {
                self.console_subscription = Some(store.subscribe());
            }
            if self.inspector.devtools().active_panel == unbound_devtools::DevToolsPanel::Console {
                self.inspector.devtools_mut().console_last_seen_seq = store.latest_seq();
            }
        } else {
            self.console_subscription = None;
        }
    }

    /// 检查控制台日志仓库是否有新日志到达：
    /// - 停靠且 DevTools 开启时仅标记 `mark_devtools_paint()`（零宿主布局/重建，ADR-0080）；
    /// - 返回 `true` 表示有新日志（供独立 DevTools 窗口仅标脏自身，宿主零渲染）。
    pub fn poll_console_updates(&mut self) -> bool {
        if !self.inspector.enabled() {
            return false;
        }
        let store = crate::console_capture::ConsoleLogStore::global();
        let rev = store.revision();
        if rev == self.last_observed_console_revision {
            return false;
        }
        self.last_observed_console_revision = rev;
        if self.inspector.devtools().active_panel == unbound_devtools::DevToolsPanel::Console {
            self.inspector.devtools_mut().console_last_seen_seq = store.latest_seq();
        }
        if self.inspector.devtools().dock != unbound_devtools::DevToolsDockSide::Undocked {
            let _ = self.mark_devtools_paint();
        }
        true
    }

    /// 切换检查器 / UI DevTools 面板；返回新状态。若当前能力关闭或策略为 `Disabled`，保持关闭。
    pub fn toggle_inspector(&mut self) -> bool {
        if !self.host_capabilities.devtools || self.devtools_policy.is_disabled() {
            if self.inspector.enabled() {
                self.cleanup_devtools_on_close();
                self.inspector.set_enabled(false);
                self.sync_devtools_perf_consumer();
                self.sync_devtools_content_viewport();
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
            }
            self.ctx.devtools_open = false;
            return false;
        }
        let enabled = self.inspector.toggle();
        if !enabled {
            self.cleanup_devtools_on_close();
        }
        self.ctx.devtools_open = enabled;
        self.sync_devtools_perf_consumer();
        self.sync_devtools_content_viewport();
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
        enabled
    }

    /// 切换 UI DevTools 面板（[`Self::toggle_inspector`] 的语义别名）。
    pub fn toggle_devtools(&mut self) -> bool {
        self.toggle_inspector()
    }

    /// 切换 DevTools Pick Element 拾取模式；若 DevTools 未开启则先开启并进入拾取态。
    pub fn toggle_devtools_pick(&mut self) -> bool {
        if !self.host_capabilities.devtools || self.devtools_policy.is_disabled() {
            return false;
        }
        let was_open = self.inspector.enabled();
        if !was_open {
            self.inspector.set_enabled(true);
            self.inspector.devtools_mut().pick_mode = unbound_devtools::DevToolsPickMode::Element;
        } else {
            let pick = &mut self.inspector.devtools_mut().pick_mode;
            *pick = if pick.is_element() {
                unbound_devtools::DevToolsPickMode::Off
            } else {
                unbound_devtools::DevToolsPickMode::Element
            };
        }
        if !self.inspector.devtools().pick_mode.is_element() {
            let _ = self.inspector.clear_pick();
        }
        if !self.inspector.devtools().pick_mode.is_pixel() {
            let _ = self.inspector.set_hovered_pick_pixel(None);
        }
        self.ctx.devtools_open = self.inspector.enabled();
        if !was_open {
            self.sync_devtools_content_viewport();
            self.dirty |= DirtyFlags::LAYOUT;
        }
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::PAINT;
        self.inspector.devtools().pick_mode.is_active()
    }

    /// 查询 DevTools 审查拦截锁模式是否处于激活态。
    #[must_use]
    pub fn is_inspect_intercept_active(&self) -> bool {
        self.inspector.enabled() && self.inspector.devtools().inspect_intercept_mode
    }

    /// 显式开启或关闭 DevTools 审查拦截锁模式；开启时自动打开 DevTools 面板并进入持续审查态，
    /// 关闭时立即释放拦截锁、关闭调试右键菜单并恢复 100% 宿主透传。
    pub fn set_inspect_intercept_enabled(&mut self, enabled: bool) -> bool {
        if enabled {
            if !self.host_capabilities.devtools || self.devtools_policy.is_disabled() {
                return false;
            }
            let was_open = self.inspector.enabled();
            if !was_open {
                self.inspector.set_enabled(true);
                self.ctx.devtools_open = true;
                self.sync_devtools_perf_consumer();
                self.sync_devtools_content_viewport();
                self.dirty |= DirtyFlags::LAYOUT;
            }
            let dt = self.inspector.devtools_mut();
            dt.inspect_intercept_mode = true;
            dt.pick_mode = unbound_devtools::DevToolsPickMode::Element;
            dt.dock_menu_open = false;
            dt.target_menu_open = false;
            dt.panel_add_menu_open = false;
            dt.close_context_menu();
            self.sync_devtools_overlay_session();
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::PAINT;
            true
        } else {
            let dt = self.inspector.devtools_mut();
            let was_active = dt.inspect_intercept_mode;
            dt.inspect_intercept_mode = false;
            dt.pick_mode = unbound_devtools::DevToolsPickMode::Off;
            dt.close_context_menu();
            let _ = self.inspector.clear_pick();
            let _ = self.inspector.set_hovered_pick_pixel(None);
            self.sync_devtools_overlay_session();
            if was_active {
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
            }
            false
        }
    }

    /// 切换 DevTools 审查拦截锁模式并返回切换后的激活状态。
    pub fn toggle_inspect_intercept_mode(&mut self) -> bool {
        let next = !self.is_inspect_intercept_active();
        self.set_inspect_intercept_enabled(next)
    }

    /// 开启 UI DevTools 并立即检查逻辑坐标 `pos` 处的页面元素（展开祖先链并锁定选中）。
    ///
    /// 若当前策略为 [`unbound_devtools::DevToolsPolicy::Disabled`]，返回 `None` 且不开启面板。
    pub fn inspect_at(&mut self, pos: Vec2) -> Option<u64> {
        if !self.host_capabilities.devtools || self.devtools_policy.is_disabled() {
            return None;
        }
        let was_open = self.inspector.enabled();
        self.inspector.set_enabled(true);
        self.inspector.devtools_mut().active_panel = unbound_devtools::DevToolsPanel::Elements;
        self.ctx.devtools_open = true;
        self.sync_devtools_perf_consumer();
        let host_offset = self.last_host_offset;
        let scroll_offsets = self.collect_scroll_offsets();
        let geometry = crate::inspector::NodeScreenGeometry::compute(&self.world, &scroll_offsets);
        self.inspector.update(
            &self.world,
            self.router.regions(),
            pos,
            host_offset,
            &geometry,
        );
        let picked = if self.exploded_view.is_active() {
            self.pick_exploded_inspector_node(pos, true).map(|(k, _)| k)
        } else {
            self.inspector.pick_page_node_key(
                &self.world,
                self.router.regions(),
                pos,
                host_offset,
                &geometry,
            )
        };
        let viewport = self.full_viewport;
        if let Some(target_key) = picked {
            self.inspector.select_node_and_expand(target_key, viewport);
        } else {
            self.inspector.devtools_mut().pick_mode = unbound_devtools::DevToolsPickMode::Off;
        }
        let _ = self.inspector.clear_pick();
        if !was_open {
            self.sync_devtools_content_viewport();
            self.dirty |= DirtyFlags::LAYOUT;
        }
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::PAINT;
        picked
    }

    /// 只读访问 UI DevTools 状态机。
    #[must_use]
    pub const fn devtools_state(&self) -> &unbound_devtools::DevToolsState {
        self.inspector.devtools()
    }

    /// 可变访问 UI DevTools 状态机。
    pub fn devtools_state_mut(&mut self) -> &mut unbound_devtools::DevToolsState {
        self.mark(DirtyFlags::PAINT);
        &mut *self.inspector.devtools_mut()
    }

    /// 导出当前 UI DevTools 的可持久化布局与诊断叠层快照。
    #[must_use]
    pub fn devtools_layout_snapshot(&self) -> unbound_devtools::DevToolsLayoutSnapshot {
        self.inspector.devtools().layout_snapshot()
    }

    /// 应用持久化 UI DevTools 布局与诊断叠层快照（在当前完整视口尺寸下安全钳制并触发重排）。
    pub fn apply_devtools_layout_snapshot(
        &mut self,
        snapshot: &unbound_devtools::DevToolsLayoutSnapshot,
    ) {
        let full_vp = self.full_viewport;
        self.inspector
            .devtools_mut()
            .apply_layout_snapshot(snapshot, full_vp);
        self.ctx.devtools_layout_snapshot = self.inspector.devtools().layout_snapshot();
        self.sync_devtools_content_viewport();
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
    }

    /// 返回当前帧宿主应用的内容视口矩形（顶层视口切分结果）。
    #[must_use]
    pub fn devtools_content_viewport(&self) -> Rect {
        if self.inspector.is_open() && self.inspector.devtools().dock.is_docked() {
            self.inspector
                .devtools()
                .content_viewport(self.full_viewport)
        } else {
            Rect::new(0.0, 0.0, self.full_viewport.x, self.full_viewport.y)
        }
    }

    /// 将完整窗口逻辑指针坐标转换为宿主应用内容视口内的局部坐标（左侧停靠时减去面板宽度）。
    #[must_use]
    pub(super) fn to_host_pointer(&self, window_pos: Vec2) -> Vec2 {
        let origin = self.devtools_content_viewport().origin;
        window_pos - origin
    }

    /// 同步顶层视口切分结果至 `self.ctx.viewport`；若内容视口变化则返回 `true` 并标记重排。
    pub(super) fn sync_devtools_content_viewport(&mut self) -> bool {
        let content_vp = self.devtools_content_viewport();
        self.ctx.viewport = content_vp.size;
        let changed = (content_vp.origin - self.last_devtools_content_viewport.origin).length()
            > 0.01
            || (content_vp.size - self.last_devtools_content_viewport.size).length() > 0.01;
        if changed {
            self.last_devtools_content_viewport = content_vp;
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
        }
        changed
    }

    /// 返回当前节点在叠加 DevTools 强制伪状态覆写后的有效 [`ControlState`]。
    #[must_use]
    pub fn effective_control_state(
        &self,
        key: u64,
        disabled: bool,
        selected: bool,
    ) -> ControlState {
        let forced = if self.inspector.enabled() {
            self.inspector.devtools().forced_state_for(key)
        } else {
            unbound_devtools::ForcedPseudoStates::default()
        };
        let eff_disabled = disabled || forced.disabled;
        let phase = if eff_disabled {
            unbound_widgets::PointerPhase::Idle
        } else if forced.active || self.ctx.pressed == Some(key) {
            unbound_widgets::PointerPhase::Pressed
        } else if forced.hover || self.ctx.is_hovered(key) {
            unbound_widgets::PointerPhase::Hovered
        } else {
            unbound_widgets::PointerPhase::Idle
        };
        let focus_state = self.ctx.focus_visual(key);
        ControlState {
            phase,
            focused: forced.focus || focus_state.focused,
            focus_visible: forced.focus || focus_state.show_focus_ring,
            disabled: eff_disabled,
            selected,
        }
    }

    /// 返回当前 DevTools 是否处于 `Undocked` 独立窗口模式并需要宿主维持独立原生窗口。
    #[must_use]
    pub fn devtools_wants_undocked_window(&self) -> bool {
        self.inspector.enabled()
            && self.inspector.devtools().dock == unbound_devtools::DevToolsDockSide::Undocked
    }

    /// 取出独立 DevTools 窗口发起的目标窗口切换请求（供多窗协调器平滑迁移绑定）。
    pub fn take_devtools_target_switch_request(&mut self) -> Option<u64> {
        self.devtools_pending_target_switch.take()
    }

    /// 同步多窗口宿主的可检查目标窗口列表与当前活跃目标窗口 ID。
    pub fn set_devtools_target_windows(
        &mut self,
        windows: Vec<unbound_devtools::DevToolsTargetWindow>,
        active_id: u64,
    ) {
        let dt = self.inspector.devtools_mut();
        let changed = dt.target_windows != windows || dt.selected_target_window != Some(active_id);
        if changed {
            dt.target_windows = windows;
            dt.selected_target_window = Some(active_id);
            if self.inspector.enabled() {
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
            }
        }
    }

    /// 历史兼容方法：顶层视口切分实施后停靠面板始终从 `y = 0.0` 全高切分，本方法仅做兼容记录。
    pub fn set_devtools_top_inset(&mut self, inset: f32) {
        let clamped = if inset.is_finite() {
            inset.max(0.0)
        } else {
            0.0
        };
        self.devtools_top_inset_override = Some(clamped);
        self.inspector.devtools_mut().top_inset = clamped;
    }

    /// 标记 DevTools 覆盖层需要重绘（仅标 `PAINT` 并强制重建帧末叠加层，不触发应用重排）。
    pub(super) fn mark_devtools_paint(&mut self) -> DirtyFlags {
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::PAINT;
        DirtyFlags::PAINT
    }

    /// 计算当前完整窗口视口下的 DevTools 面板确定性布局矩形。
    pub(super) fn devtools_layout(&self) -> unbound_devtools::DevToolsPanelLayout {
        unbound_devtools::compute_panel_layout(self.inspector.devtools(), self.full_viewport)
    }

    /// 检查 `pos` 处顶层命中热区是否归属 DevTools 调试层或高位保留键命名空间。
    pub(super) fn devtools_hit_at(&self, pos: Vec2) -> Option<(u64, CursorKind)> {
        self.router.pick(pos).and_then(|region| {
            if region.layer == unbound_input::DEBUG_LAYER
                || unbound_devtools::is_devtools_key(region.node)
            {
                Some((region.node, region.cursor.unwrap_or(CursorKind::Default)))
            } else {
                None
            }
        })
    }

    /// 处理 DevTools 拖拽缩放、分隔条拖拽、面板内树行悬停反向高亮与 Pick 模式页面悬停拾取。
    ///
    /// 返回 `Some(flags)` 表示事件已被 DevTools 消费并应立即短路，绝不传递给底层应用。
    pub(super) fn handle_devtools_pointer_move(&mut self, pos: Vec2) -> Option<DirtyFlags> {
        if !self.inspector.enabled() {
            if self.exploded_view.is_active() && self.inspector.devtools().pick_mode.is_element() {
                let pick_changed = self.update_exploded_3d_hover(pos);
                self.ctx.hovered = None;
                self.ctx.hovered_ancestors.clear();
                self.ctx.cursor = CursorKind::Crosshair;
                return Some(if pick_changed {
                    self.mark_devtools_paint()
                } else {
                    DirtyFlags::NONE
                });
            }
            return None;
        }
        let docked = self.inspector.devtools().dock.is_docked();

        // 1. 正在拖拽面板外边缘调整抽屉宽度（Right/Left）或高度（Bottom）。
        if docked && self.inspector.devtools().resizing {
            if let Some((origin, start_size)) = self.inspector.resize_drag_origin() {
                let delta = pos - origin;
                let viewport = self.full_viewport;
                let dock = self.inspector.devtools().dock;
                let next_size = match dock {
                    unbound_devtools::DevToolsDockSide::Right => start_size - delta.x,
                    unbound_devtools::DevToolsDockSide::Left => start_size + delta.x,
                    unbound_devtools::DevToolsDockSide::Bottom => start_size - delta.y,
                    unbound_devtools::DevToolsDockSide::Undocked => start_size,
                };
                let dt = self.inspector.devtools_mut();
                dt.panel_size = next_size;
                dt.panel_size = dt.clamped_panel_size(viewport);
                self.ctx.cursor = match dock {
                    unbound_devtools::DevToolsDockSide::Right
                    | unbound_devtools::DevToolsDockSide::Left => {
                        unbound_widgets::splitter_cursor(unbound_widgets::ScrollAxis::Horizontal)
                    }
                    unbound_devtools::DevToolsDockSide::Bottom => {
                        unbound_widgets::splitter_cursor(unbound_widgets::ScrollAxis::Vertical)
                    }
                    unbound_devtools::DevToolsDockSide::Undocked => CursorKind::Default,
                };
                let _ = self.sync_devtools_content_viewport();
                return Some(self.mark_devtools_paint() | DirtyFlags::LAYOUT);
            }
        }

        // 2. 正在拖拽 Elements（树/详情）或 VRAM（列表/预览）内部分割条调整分割比（钳制在 0.2..=0.8）。
        if docked {
            if let Some((origin, start_ratio)) = self.inspector.splitter_drag_origin() {
                let layout = self.devtools_layout();
                let active_panel = self.inspector.devtools().active_panel;
                if active_panel == unbound_devtools::DevToolsPanel::Vram {
                    let horizontal_split =
                        layout.splitter_rect.size.x <= layout.splitter_rect.size.y;
                    let next_ratio = if horizontal_split {
                        let avail_w =
                            (layout.tree_rect.size.x + layout.detail_rect.size.x).max(1.0);
                        start_ratio + (pos.x - origin.x) / avail_w
                    } else {
                        let avail_h =
                            (layout.tree_rect.size.y + layout.detail_rect.size.y).max(1.0);
                        start_ratio + (pos.y - origin.y) / avail_h
                    };
                    self.inspector
                        .devtools_mut()
                        .set_vram_split_ratio(next_ratio);
                    self.ctx.cursor = unbound_widgets::splitter_cursor(if horizontal_split {
                        unbound_widgets::ScrollAxis::Horizontal
                    } else {
                        unbound_widgets::ScrollAxis::Vertical
                    });
                } else {
                    let dock = self.inspector.devtools().dock;
                    let next_ratio = if dock.is_horizontal_split() {
                        let avail_w =
                            (layout.tree_rect.size.x + layout.detail_rect.size.x).max(1.0);
                        start_ratio + (pos.x - origin.x) / avail_w
                    } else {
                        let avail_h = (layout.tree_rect.size.y
                            + layout.tab_bar_rect.size.y
                            + layout.detail_rect.size.y)
                            .max(1.0);
                        start_ratio + (pos.y - origin.y) / avail_h
                    };
                    self.inspector.devtools_mut().set_split_ratio(next_ratio);
                    self.ctx.cursor =
                        unbound_widgets::splitter_cursor(if dock.is_horizontal_split() {
                            unbound_widgets::ScrollAxis::Horizontal
                        } else {
                            unbound_widgets::ScrollAxis::Vertical
                        });
                }
                return Some(self.mark_devtools_paint());
            }
        }

        // 2.2 正在拖拽 DevTools 原生滚动条滑块（6 个可滚动区统一内核）。
        if docked && self.inspector.is_dragging_scrollbar() {
            let changed = self.update_devtools_scrollbar_drag(pos);
            self.ctx.cursor = CursorKind::Default;
            return Some(if changed {
                self.mark_devtools_paint()
            } else {
                DirtyFlags::NONE
            });
        }

        // 2.5 正在拖选 DevTools 文本跨度：实时更新选区焦点索引并保持 I-beam 光标。
        if docked
            && self
                .inspector
                .devtools()
                .text_selection
                .is_some_and(|sel| sel.dragging)
        {
            let changed = self.update_devtools_text_selection_drag(pos.x);
            self.ctx.cursor = CursorKind::Text;
            return Some(if changed {
                self.mark_devtools_paint()
            } else {
                DirtyFlags::NONE
            });
        }

        // 2.6 DevTools 独立级联右键菜单打开期间：更新根菜单/二级子菜单悬停高亮与展开态并严格消费移动事件。
        if docked && self.inspector.devtools().context_menu.open {
            let hit_key = self.devtools_hit_at(pos).map(|(key, _)| key);
            let (hover_changed, pointer_over_item) =
                self.update_devtools_context_menu_hover(hit_key);
            self.ctx.hovered = None;
            self.ctx.hovered_ancestors.clear();
            self.ctx.cursor = if pointer_over_item {
                CursorKind::Pointer
            } else {
                CursorKind::Default
            };
            return Some(if hover_changed {
                self.mark_devtools_paint()
            } else {
                DirtyFlags::NONE
            });
        }

        if docked {
            if let Some((origin, start_ratio)) = self.inspector.frame_left_splitter_drag() {
                if let Some(fl) = self.inspector.last_frame_layout().cloned() {
                    let total_w = (fl.events_rect.size.x
                        + fl.canvas_pane_rect.size.x
                        + fl.inspector_body_rect.size.x)
                        .max(1.0);
                    let next_ratio = start_ratio + (pos.x - origin.x) / total_w;
                    let viewport = self.full_viewport;
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::FrameSetLeftSplitRatio(next_ratio),
                        viewport,
                    );
                    self.ctx.cursor =
                        unbound_widgets::splitter_cursor(unbound_widgets::ScrollAxis::Horizontal);
                    return Some(self.mark_devtools_paint());
                }
            }
            if let Some((origin, start_ratio)) = self.inspector.frame_right_splitter_drag() {
                if let Some(fl) = self.inspector.last_frame_layout().cloned() {
                    let total_w = (fl.events_rect.size.x
                        + fl.canvas_pane_rect.size.x
                        + fl.inspector_body_rect.size.x)
                        .max(1.0);
                    let next_ratio = start_ratio - (pos.x - origin.x) / total_w;
                    let viewport = self.full_viewport;
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::FrameSetRightSplitRatio(next_ratio),
                        viewport,
                    );
                    self.ctx.cursor =
                        unbound_widgets::splitter_cursor(unbound_widgets::ScrollAxis::Horizontal);
                    return Some(self.mark_devtools_paint());
                }
            }
            if self.inspector.is_frame_wipe_dragging() {
                if let Some(fl) = self.inspector.last_frame_layout().cloned() {
                    let ratio = normalize_compare_wipe_x(&fl, pos.x);
                    let viewport = self.full_viewport;
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::FrameTexSetCompareWipe(ratio),
                        viewport,
                    );
                    self.ctx.cursor = CursorKind::ResizeEastWest;
                    return Some(self.mark_devtools_paint());
                }
            }
            if let Some(last_pos) = self.inspector.frame_pan_last_pos() {
                let delta = pos - last_pos;
                self.inspector.set_frame_pan_last_pos(Some(pos));
                let viewport = self.full_viewport;
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::FrameTexPanDelta(delta),
                    viewport,
                );
                self.ctx.hovered = None;
                self.ctx.hovered_ancestors.clear();
                self.ctx.cursor = CursorKind::Move;
                return Some(self.mark_devtools_paint());
            }
            if let Some(last_pos) = self.vram_pan_last_pos {
                let delta = pos - last_pos;
                self.vram_pan_last_pos = Some(pos);
                let viewport = self.full_viewport;
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::VramPreviewPanDelta(delta),
                    viewport,
                );
                self.ctx.hovered = None;
                self.ctx.hovered_ancestors.clear();
                self.ctx.cursor = CursorKind::Move;
                return Some(self.mark_devtools_paint());
            }

            let layout = self.devtools_layout();
            let hit_devtools = self.devtools_hit_at(pos);
            let in_panel = hit_devtools.is_some() || layout.panel_rect.contains_point(pos);

            // 3. 指针位于 DevTools 面板内：零自拾取、消费移动防穿透、树行悬停反向高亮画布。
            if in_panel {
                let pick_cleared = self.inspector.clear_pick();
                self.ctx.hovered = None;
                self.ctx.hovered_ancestors.clear();
                self.ctx.cursor = hit_devtools.map_or(CursorKind::Default, |(_, cursor)| cursor);

                let next_tree_hover = hit_devtools.and_then(|(key, _)| {
                    let unbound_devtools::DevToolsHitTarget::TreeRow(node_idx) =
                        unbound_devtools::decode_devtools_key(key)?
                    else {
                        return None;
                    };
                    self.inspector
                        .last_snapshot()
                        .and_then(|snap| snap.nodes.get(node_idx).map(|n| n.key))
                });
                let next_hover_key = hit_devtools.map(|(key, _)| key);
                let ctrl_hover_changed = self.inspector.devtools().hovered_key != next_hover_key;
                if ctrl_hover_changed {
                    self.inspector.devtools_mut().hovered_key = next_hover_key;
                }
                let hover_changed = self.inspector.devtools().hovered_tree_key != next_tree_hover;
                if hover_changed {
                    let viewport = self.full_viewport;
                    self.inspector.devtools_mut().apply_action(
                        unbound_devtools::DevToolsAction::HoverNode(next_tree_hover),
                        viewport,
                    );
                }
                let vram_hover_changed = self.update_vram_hover_from_hit(next_hover_key);
                return Some(
                    if hover_changed || ctrl_hover_changed || pick_cleared || vram_hover_changed {
                        self.mark_devtools_paint()
                    } else {
                        DirtyFlags::NONE
                    },
                );
            }
        }

        // 4. 指针离开面板区域（或处于独立窗口模式）：清空树行与通用控件悬停高亮；若处于 Pick 模式则执行页面拾取并短路。
        let tree_hover_cleared = docked && self.inspector.devtools().hovered_tree_key.is_some();
        if tree_hover_cleared {
            self.inspector.devtools_mut().hovered_tree_key = None;
        }
        let ctrl_hover_cleared = docked && self.inspector.devtools().hovered_key.is_some();
        if ctrl_hover_cleared {
            self.inspector.devtools_mut().hovered_key = None;
        }
        let any_hover_cleared = tree_hover_cleared || ctrl_hover_cleared;
        match self.inspector.devtools().pick_mode {
            unbound_devtools::DevToolsPickMode::Element => {
                let pixel_cleared = self.inspector.set_hovered_pick_pixel(None);
                let pick_changed = if self.exploded_view.is_active() {
                    self.update_exploded_3d_hover(pos)
                } else {
                    let host_offset = self.last_host_offset;
                    let scroll_offsets = self.collect_scroll_offsets();
                    let geometry =
                        crate::inspector::NodeScreenGeometry::compute(&self.world, &scroll_offsets);
                    self.inspector.update_for_page_pick(
                        &self.world,
                        self.router.regions(),
                        pos,
                        host_offset,
                        &geometry,
                    )
                };
                self.ctx.hovered = None;
                self.ctx.hovered_ancestors.clear();
                self.ctx.cursor = CursorKind::Crosshair;
                return Some(if pick_changed || pixel_cleared || any_hover_cleared {
                    self.mark_devtools_paint()
                } else {
                    DirtyFlags::NONE
                });
            }
            unbound_devtools::DevToolsPickMode::Pixel => {
                let elem_cleared = self.inspector.clear_pick();
                let host_pos = self.to_host_pointer(pos);
                let scale = self.ctx.effective_scale().max(0.5);
                let px = (host_pos.x.max(0.0) * scale).floor() as u32;
                let py = (host_pos.y.max(0.0) * scale).floor() as u32;
                let pixel_changed = self.inspector.set_hovered_pick_pixel(Some([px, py]));
                self.ctx.hovered = None;
                self.ctx.hovered_ancestors.clear();
                self.ctx.cursor = CursorKind::Crosshair;
                return Some(if pixel_changed || elem_cleared || any_hover_cleared {
                    self.mark_devtools_paint()
                } else {
                    DirtyFlags::NONE
                });
            }
            unbound_devtools::DevToolsPickMode::Off => {}
        }

        // 审查拦截锁激活期间：即便 pick_mode 被临时关闭，视口内鼠标移动仍严格由 DevTools 吸收，零穿透。
        if self.is_inspect_intercept_active() {
            self.ctx.hovered = None;
            self.ctx.hovered_ancestors.clear();
            self.ctx.cursor = CursorKind::Crosshair;
            return Some(if any_hover_cleared {
                self.mark_devtools_paint()
            } else {
                DirtyFlags::NONE
            });
        }

        if any_hover_cleared {
            self.force_rebuild = true;
        }
        None
    }

    /// 推进 DevTools 文本跨度拖选焦点位置，返回选区是否变化。
    fn update_devtools_text_selection_drag(&mut self, pointer_x: f32) -> bool {
        update_text_selection_drag_state(self.inspector.devtools_mut(), pointer_x)
    }

    /// 根据指针命中的 DevTools 节点更新 VRAM 悬停子项与悬停分类状态。
    fn update_vram_hover_from_hit(&mut self, hit: Option<u64>) -> bool {
        if self.inspector.devtools().active_panel != unbound_devtools::DevToolsPanel::Vram {
            return false;
        }
        let target = hit.and_then(unbound_devtools::decode_devtools_key);
        let next_sub = match target {
            Some(unbound_devtools::DevToolsHitTarget::VramSubItemOverlay(idx)) => Some(idx),
            _ => None,
        };
        let next_cat = match target {
            Some(unbound_devtools::DevToolsHitTarget::VramStackedBarSegment(cat)) => Some(cat),
            _ => None,
        };
        let mut changed = false;
        let viewport = self.full_viewport;
        if self.inspector.devtools().vram.hovered_sub_item != next_sub {
            self.inspector.devtools_mut().apply_action(
                unbound_devtools::DevToolsAction::VramHoverSubItem(next_sub),
                viewport,
            );
            changed = true;
        }
        if self.inspector.devtools().vram.hovered_category != next_cat {
            self.inspector.devtools_mut().apply_action(
                unbound_devtools::DevToolsAction::VramHoverCategory(next_cat),
                viewport,
            );
            changed = true;
        }
        changed
    }

    /// 选中单通道 R8 纹理资源时自动切换预览通道至 `ImageChannelMask::Red`（拒绝误判 `R8G8B8A8_UNORM`）。
    pub(crate) fn maybe_auto_switch_r8_channel(&mut self, resource_id: u64) {
        let is_r8 = self
            .inspector
            .vram_inventory()
            .and_then(|inv| inv.resources.iter().find(|r| r.id == resource_id))
            .is_some_and(|res| {
                res.kind == unbound_gpu::vram_inventory::VramResourceKind::GlyphAtlasPage
                    || unbound_gpu::vram_format_is_single_channel_r8(&res.format)
            });
        if is_r8 {
            self.inspector.devtools_mut().vram.channel = unbound_devtools::VramChannelFilter::Red;
        }
    }

    /// 复制当前 VRAM 检查器显存账本摘要（Markdown / JSON）至系统剪贴板。
    pub fn copy_vram_summary(&mut self, format: unbound_devtools::VramExportFormat) {
        let Some(inv) = self.inspector.vram_inventory() else {
            return;
        };
        let dt = self.inspector.devtools();
        let strings = unbound_devtools::DevToolsStrings::for_locale(dt.locale);
        let text = match format {
            unbound_devtools::VramExportFormat::Markdown => {
                unbound_devtools::format_vram_summary_markdown(inv, &dt.vram, &strings)
            }
            unbound_devtools::VramExportFormat::Json => {
                unbound_devtools::format_vram_summary_json(inv, &dt.vram, &strings)
            }
        };
        if !text.is_empty() {
            self.ctx.clipboard_set(&text);
            self.inspector.devtools_mut().trigger_copy_feedback();
        }
    }

    /// 复制当前 VRAM 选中资源或子项属性摘要至系统剪贴板。
    pub(crate) fn copy_vram_selected_props_summary(&mut self) {
        let Some(inv) = self.inspector.vram_inventory() else {
            return;
        };
        let dt = self.inspector.devtools();
        let strings = unbound_devtools::DevToolsStrings::for_locale(dt.locale);
        let sub_items = match dt.vram.selection {
            Some(unbound_devtools::VramSelection::Resource(id))
            | Some(unbound_devtools::VramSelection::SubItem {
                resource_id: id, ..
            }) => self.inspector.vram_sub_items_for(id),
            _ => None,
        };
        let text =
            unbound_devtools::format_vram_selected_props_summary(inv, sub_items, dt, &strings);
        if !text.is_empty() {
            self.ctx.clipboard_set(&text);
            self.inspector.devtools_mut().trigger_copy_feedback();
        }
    }

    /// 返回当前 VRAM 选中资源的 ID（若选中了资源或其子项）。
    pub(crate) fn selected_vram_resource_id(&self) -> Option<u64> {
        match self.inspector.devtools().vram.selection {
            Some(unbound_devtools::VramSelection::Resource(id))
            | Some(unbound_devtools::VramSelection::SubItem {
                resource_id: id, ..
            }) => Some(id),
            _ => None,
        }
    }

    /// 执行一条 DevTools 交互动作，处理全部新增状态与副作用并返回脏标记。
    pub fn dispatch_devtools_action(
        &mut self,
        action: unbound_devtools::DevToolsAction,
        viewport: Vec2,
    ) -> DirtyFlags {
        self.handle_devtools_action(action, viewport)
    }

    pub(crate) fn handle_devtools_action(
        &mut self,
        action: unbound_devtools::DevToolsAction,
        viewport: Vec2,
    ) -> DirtyFlags {
        let mut needs_layout = false;
        match action {
            unbound_devtools::DevToolsAction::Close => {
                self.cleanup_devtools_on_close();
                self.inspector.close();
                self.ctx.devtools_open = false;
                self.sync_devtools_perf_consumer();
                needs_layout = true;
            }
            unbound_devtools::DevToolsAction::ToggleExplodedView => {
                self.toggle_exploded_view();
                let dt = self.inspector.devtools_mut();
                dt.exploded_view_active = self.exploded_view.is_active();
                dt.dock_menu_open = false;
                dt.target_menu_open = false;
                dt.panel_add_menu_open = false;
                dt.close_context_menu();
                needs_layout = true;
            }
            unbound_devtools::DevToolsAction::ToggleInspectInterceptMode => {
                let _ = self.toggle_inspect_intercept_mode();
            }
            unbound_devtools::DevToolsAction::FocusSearch(focused) => {
                self.set_devtools_focus(
                    Some(if focused {
                        DEVTOOLS_SEARCH_FOCUS_ID
                    } else {
                        DEVTOOLS_PANEL_FOCUS_ID
                    }),
                    FocusCause::Programmatic,
                );
            }
            unbound_devtools::DevToolsAction::FocusStyleFilter(focused) => {
                self.set_devtools_focus(
                    Some(if focused {
                        DEVTOOLS_STYLE_FILTER_FOCUS_ID
                    } else {
                        DEVTOOLS_PANEL_FOCUS_ID
                    }),
                    FocusCause::Programmatic,
                );
            }
            unbound_devtools::DevToolsAction::FocusConsoleSearch(focused) => {
                self.set_devtools_focus(
                    Some(if focused {
                        DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID
                    } else {
                        DEVTOOLS_PANEL_FOCUS_ID
                    }),
                    FocusCause::Programmatic,
                );
            }
            unbound_devtools::DevToolsAction::VramFocusSearch(focused) => {
                self.set_devtools_focus(
                    Some(if focused {
                        DEVTOOLS_VRAM_SEARCH_FOCUS_ID
                    } else {
                        DEVTOOLS_PANEL_FOCUS_ID
                    }),
                    FocusCause::Programmatic,
                );
            }
            unbound_devtools::DevToolsAction::FrameFocusSearch(focused) => {
                self.set_devtools_focus(
                    Some(if focused {
                        unbound_devtools::DEVTOOLS_FRAME_SEARCH_FOCUS_ID
                    } else {
                        DEVTOOLS_PANEL_FOCUS_ID
                    }),
                    FocusCause::Programmatic,
                );
            }
            unbound_devtools::DevToolsAction::TogglePick => {
                self.inspector
                    .devtools_mut()
                    .apply_action(unbound_devtools::DevToolsAction::TogglePick, viewport);
                let mode = self.inspector.devtools().pick_mode;
                if !mode.is_element() {
                    let _ = self.inspector.clear_pick();
                }
                if !mode.is_pixel() {
                    let _ = self.inspector.set_hovered_pick_pixel(None);
                }
            }
            unbound_devtools::DevToolsAction::SetPickMode(mode) => {
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::SetPickMode(mode),
                    viewport,
                );
                if !mode.is_element() {
                    let _ = self.inspector.clear_pick();
                }
                if !mode.is_pixel() {
                    let _ = self.inspector.set_hovered_pick_pixel(None);
                }
            }
            unbound_devtools::DevToolsAction::TogglePixelPick => {
                self.inspector
                    .devtools_mut()
                    .apply_action(unbound_devtools::DevToolsAction::TogglePixelPick, viewport);
                let mode = self.inspector.devtools().pick_mode;
                if !mode.is_element() {
                    let _ = self.inspector.clear_pick();
                }
                if !mode.is_pixel() {
                    let _ = self.inspector.set_hovered_pick_pixel(None);
                }
            }
            unbound_devtools::DevToolsAction::FrameTriggerCapture(mode) => {
                let scale = self.ctx.effective_scale().max(0.5);
                let phys_w = (viewport.x.max(1.0) * scale).round().max(1.0) as u32;
                let phys_h = (viewport.y.max(1.0) * scale).round().max(1.0) as u32;
                let renderability =
                    crate::render_capture_store::WindowRenderability::renderable(phys_w, phys_h);
                let req = crate::render_capture_store::RenderCaptureRequest {
                    mode,
                    ..crate::render_capture_store::RenderCaptureRequest::default()
                };
                let _ = self.render_captures.request_capture(
                    req,
                    renderability,
                    false,
                    std::time::Instant::now(),
                    None,
                );
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
            }
            unbound_devtools::DevToolsAction::FrameSelectCapture(capture_id) => {
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::FrameSelectCapture(capture_id),
                    viewport,
                );
                let now = std::time::Instant::now();
                let _ = self.render_captures.set_pinned(capture_id, true, now, None);
                self.frame_pixel_history_cache = None;
                self.pending_frame_pixel_history = None;
            }
            unbound_devtools::DevToolsAction::FrameSelectPixel(pixel) => {
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::FrameSelectPixel(pixel),
                    viewport,
                );
                if let Some(cid) = self
                    .inspector
                    .devtools()
                    .frame
                    .selected_capture_id
                    .or_else(|| self.render_captures.latest_capture_id())
                {
                    self.pending_frame_pixel_history = Some((cid, pixel));
                }
            }
            unbound_devtools::DevToolsAction::FrameClearPixel => {
                self.inspector
                    .devtools_mut()
                    .apply_action(unbound_devtools::DevToolsAction::FrameClearPixel, viewport);
                self.frame_pixel_history_cache = None;
                self.pending_frame_pixel_history = None;
            }
            unbound_devtools::DevToolsAction::FrameExportPng => {
                let has_capture = self
                    .inspector
                    .devtools()
                    .frame
                    .selected_capture_id
                    .or_else(|| self.render_captures.latest_capture_id())
                    .is_some_and(|cid| self.render_captures.peek(cid).is_some());
                if has_capture {
                    self.pending_frame_export = true;
                    self.force_rebuild = true;
                    self.dirty |= DirtyFlags::PAINT;
                } else {
                    let strings = unbound_devtools::DevToolsStrings::for_locale(
                        self.inspector.devtools().locale,
                    );
                    let msg = format!("{}: {}", strings.tex_export_png, strings.frame_empty_hint);
                    self.inspector.devtools_mut().frame.toast = Some((msg, 180));
                }
            }
            unbound_devtools::DevToolsAction::LocateNodeInFrame(node_key) => {
                if self.render_captures.is_empty() {
                    self.inspector.devtools_mut().apply_action(
                        unbound_devtools::DevToolsAction::FrameShowToast(
                            "No active frame capture available".to_owned(),
                        ),
                        viewport,
                    );
                } else {
                    self.inspector.set_enabled(true);
                    let target_cid = self
                        .inspector
                        .devtools()
                        .frame
                        .selected_capture_id
                        .filter(|id| self.render_captures.peek(*id).is_some())
                        .or_else(|| self.render_captures.latest_capture_id());
                    self.inspector.devtools_mut().apply_action(
                        unbound_devtools::DevToolsAction::SelectPanel(
                            unbound_devtools::DevToolsPanel::Frame,
                        ),
                        viewport,
                    );
                    self.sync_devtools_perf_consumer();
                    if let Some(cid) = target_cid {
                        self.inspector.devtools_mut().frame.selected_capture_id = Some(cid);
                        let now = std::time::Instant::now();
                        let _ = self.render_captures.set_pinned(cid, true, now, None);
                        // 尝试通过节点包围盒反查捕获中的 UI 绘制事件，未命中时弹非阻断 Toast 保留现场。
                        let matched_event = self.locate_draw_event_for_node(cid, node_key);
                        if let Some(event_id) = matched_event {
                            self.inspector.devtools_mut().frame.selected_event_id = Some(event_id);
                            self.expand_frame_event_ancestors(cid, event_id);
                        } else {
                            self.inspector.devtools_mut().apply_action(
                                unbound_devtools::DevToolsAction::FrameShowToast(
                                    "Node not found in captured frame draws".to_owned(),
                                ),
                                viewport,
                            );
                        }
                    }
                }
            }
            unbound_devtools::DevToolsAction::SetDockSide(side) => {
                self.transition_devtools_dock_mode(side, viewport);
                needs_layout = true;
            }
            unbound_devtools::DevToolsAction::ToggleDock => {
                let next_side = match self.inspector.devtools().dock {
                    unbound_devtools::DevToolsDockSide::Right => {
                        unbound_devtools::DevToolsDockSide::Bottom
                    }
                    unbound_devtools::DevToolsDockSide::Bottom => {
                        unbound_devtools::DevToolsDockSide::Left
                    }
                    unbound_devtools::DevToolsDockSide::Left => {
                        unbound_devtools::DevToolsDockSide::Undocked
                    }
                    unbound_devtools::DevToolsDockSide::Undocked => {
                        unbound_devtools::DevToolsDockSide::Right
                    }
                };
                self.transition_devtools_dock_mode(next_side, viewport);
                needs_layout = true;
            }
            unbound_devtools::DevToolsAction::SelectTargetWindow(win_id) => {
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::SelectTargetWindow(win_id),
                    viewport,
                );
                self.devtools_pending_target_switch = Some(win_id);
            }
            unbound_devtools::DevToolsAction::SearchNext => {
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    let dt = self.inspector.devtools_mut();
                    if dt.search_next_match(&snapshot)
                        && let Some(key) = dt.selected_key
                    {
                        dt.reveal_elements_node(&snapshot, key);
                    }
                }
            }
            unbound_devtools::DevToolsAction::SearchPrev => {
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    let dt = self.inspector.devtools_mut();
                    if dt.search_prev_match(&snapshot)
                        && let Some(key) = dt.selected_key
                    {
                        dt.reveal_elements_node(&snapshot, key);
                    }
                }
            }
            unbound_devtools::DevToolsAction::ClearSearch => {
                self.inspector.devtools_mut().clear_search();
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    self.inspector.devtools_mut().sync_search_matches(&snapshot);
                }
            }
            unbound_devtools::DevToolsAction::SetSearchQuery(query) => {
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::SetSearchQuery(query),
                    viewport,
                );
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    self.inspector.devtools_mut().sync_search_matches(&snapshot);
                }
            }
            unbound_devtools::DevToolsAction::ClearEvents => {
                self.inspector.clear_events();
            }
            unbound_devtools::DevToolsAction::JumpToEventTarget(node_key) => {
                self.inspector.select_node_and_expand(node_key, viewport);
            }
            unbound_devtools::DevToolsAction::JumpToViolation(node_key) => {
                self.inspector.select_node_and_expand(node_key, viewport);
            }
            unbound_devtools::DevToolsAction::CopySourceLoc => {
                if let Some(loc) = self
                    .inspector
                    .last_snapshot()
                    .and_then(|snap| snap.selected.as_ref())
                    .map(|detail| detail.source_loc.clone())
                    .filter(|loc| !loc.is_empty())
                {
                    self.ctx.clipboard_set(&loc);
                    let dt = self.inspector.devtools_mut();
                    dt.last_copied_source = Some(loc);
                    dt.trigger_copy_feedback();
                }
            }
            unbound_devtools::DevToolsAction::CopySummary => {
                if let Some(summary) = self
                    .inspector
                    .last_snapshot()
                    .and_then(|snap| snap.selected.as_ref())
                    .map(unbound_devtools::format_diagnostic_summary)
                {
                    self.ctx.clipboard_set(&summary);
                    let dt = self.inspector.devtools_mut();
                    dt.last_copied_summary = Some(summary);
                    dt.trigger_copy_feedback();
                }
            }
            unbound_devtools::DevToolsAction::CopySelectedScreenshot => {
                let target_key = self.inspector.devtools().selected_key.or_else(|| {
                    self.inspector
                        .last_snapshot()
                        .and_then(|snap| snap.selected.as_ref().map(|d| d.key))
                });
                self.trigger_devtools_node_screenshot(
                    target_key,
                    "no selected host node".to_owned(),
                    viewport,
                );
            }
            unbound_devtools::DevToolsAction::ResizeDelta(delta) => {
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::ResizeDelta(delta),
                    viewport,
                );
                needs_layout = true;
            }
            unbound_devtools::DevToolsAction::SelectPanel(panel) => {
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::SelectPanel(panel),
                    viewport,
                );
                self.on_devtools_panel_switched();
                self.sync_devtools_perf_consumer();
                if panel == unbound_devtools::DevToolsPanel::Performance
                    && self.performance.latest_tlsf_topology().is_none()
                {
                    self.performance.request_tlsf_topology();
                } else if panel == unbound_devtools::DevToolsPanel::Vram {
                    self.inspector.request_vram_refresh();
                }
            }
            unbound_devtools::DevToolsAction::ClosePanel(panel) => {
                let prev_panel = self.inspector.devtools().active_panel;
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::ClosePanel(panel),
                    viewport,
                );
                let next_panel = self.inspector.devtools().active_panel;
                if prev_panel != next_panel {
                    self.on_devtools_panel_switched();
                    self.sync_devtools_perf_consumer();
                    if next_panel == unbound_devtools::DevToolsPanel::Performance
                        && self.performance.latest_tlsf_topology().is_none()
                    {
                        self.performance.request_tlsf_topology();
                    } else if next_panel == unbound_devtools::DevToolsPanel::Vram {
                        self.inspector.request_vram_refresh();
                    }
                }
            }
            unbound_devtools::DevToolsAction::TogglePanelVisible(panel) => {
                let prev_panel = self.inspector.devtools().active_panel;
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::TogglePanelVisible(panel),
                    viewport,
                );
                let next_panel = self.inspector.devtools().active_panel;
                if prev_panel != next_panel {
                    self.on_devtools_panel_switched();
                    self.sync_devtools_perf_consumer();
                    if next_panel == unbound_devtools::DevToolsPanel::Performance
                        && self.performance.latest_tlsf_topology().is_none()
                    {
                        self.performance.request_tlsf_topology();
                    } else if next_panel == unbound_devtools::DevToolsPanel::Vram {
                        self.inspector.request_vram_refresh();
                    }
                }
            }
            unbound_devtools::DevToolsAction::TogglePanelAddMenu => {
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::TogglePanelAddMenu,
                    viewport,
                );
            }
            unbound_devtools::DevToolsAction::ClosePanelAddMenu => {
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::ClosePanelAddMenu,
                    viewport,
                );
            }
            unbound_devtools::DevToolsAction::OpenVramInspector {
                focus_category,
                focus_resource_id,
            } => {
                let missing_in_inventory = focus_resource_id.is_some_and(|res_id| {
                    self.inspector
                        .vram_inventory()
                        .is_some_and(|inv| !inv.resources.iter().any(|r| r.id == res_id))
                });
                self.inspector.set_enabled(true);
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::OpenVramInspector {
                        focus_category,
                        focus_resource_id: if missing_in_inventory {
                            None
                        } else {
                            focus_resource_id
                        },
                    },
                    viewport,
                );
                if missing_in_inventory {
                    let msg =
                        "Target transient or released RT is not in active VRAM; focused category"
                            .to_owned();
                    self.inspector.devtools_mut().frame.toast = Some((msg.clone(), 180));
                    self.inspector.devtools_mut().vram.export_state =
                        unbound_devtools::VramExportState::Failed {
                            message: msg,
                            frames_remaining: 180,
                        };
                }
                self.inspector.request_vram_refresh();
                self.sync_devtools_perf_consumer();
            }
            unbound_devtools::DevToolsAction::VramRefreshSnapshot => {
                self.inspector.request_vram_refresh();
            }
            unbound_devtools::DevToolsAction::VramCopySummary(format) => {
                self.copy_vram_summary(format);
            }
            unbound_devtools::DevToolsAction::VramCopySelectedPropsSummary => {
                self.copy_vram_selected_props_summary();
            }
            unbound_devtools::DevToolsAction::VramExportPng(resource_id) => {
                self.queue_vram_png_export(resource_id);
            }
            unbound_devtools::DevToolsAction::VramSelectResource(resource_id) => {
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::VramSelectResource(resource_id),
                    viewport,
                );
                self.maybe_auto_switch_r8_channel(resource_id);
            }
            unbound_devtools::DevToolsAction::VramSelectSubItem {
                resource_id,
                sub_item_index,
                scroll_into_view,
            } => {
                let prev_res = match self.inspector.devtools().vram.selection {
                    Some(unbound_devtools::VramSelection::Resource(id))
                    | Some(unbound_devtools::VramSelection::SubItem {
                        resource_id: id, ..
                    }) => Some(id),
                    _ => None,
                };
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::VramSelectSubItem {
                        resource_id,
                        sub_item_index,
                        scroll_into_view,
                    },
                    viewport,
                );
                if prev_res != Some(resource_id) {
                    self.maybe_auto_switch_r8_channel(resource_id);
                }
            }
            unbound_devtools::DevToolsAction::SelectPerfSubView(view) => {
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::SelectPerfSubView(view),
                    viewport,
                );
                if view == unbound_devtools::PerformanceSubView::MemoryVram
                    && self.performance.latest_tlsf_topology().is_none()
                {
                    self.performance.request_tlsf_topology();
                }
            }
            unbound_devtools::DevToolsAction::TogglePerfRecording => {
                let now_ms = self.now_ms() as f64;
                if self.performance.is_recording() {
                    let _ = self.performance.stop_recording(now_ms);
                } else {
                    self.performance.start_recording(None, now_ms);
                }
            }
            unbound_devtools::DevToolsAction::TriggerFrameCapture => {
                let renderability = crate::render_capture_store::WindowRenderability::renderable(
                    viewport.x.max(1.0) as u32,
                    viewport.y.max(1.0) as u32,
                );
                let _ = self.render_captures.request_capture(
                    crate::render_capture_store::RenderCaptureRequest::default(),
                    renderability,
                    false,
                    std::time::Instant::now(),
                    None,
                );
            }
            unbound_devtools::DevToolsAction::RefreshTlsfTopology => {
                self.performance.request_tlsf_topology();
            }
            unbound_devtools::DevToolsAction::JumpToElementByKey(node_key) => {
                let is_live = self.node_keys.contains_key(&node_key)
                    || self
                        .inspector
                        .last_snapshot()
                        .is_some_and(|snap| snap.nodes.iter().any(|n| n.key == node_key));
                if is_live {
                    self.inspector.devtools_mut().apply_action(
                        unbound_devtools::DevToolsAction::JumpToElementByKey(node_key),
                        viewport,
                    );
                    self.inspector.select_node_and_expand(node_key, viewport);
                    self.sync_devtools_perf_consumer();
                } else {
                    self.inspector.devtools_mut().apply_action(
                        unbound_devtools::DevToolsAction::FrameShowToast(
                            "Target element is no longer mounted in live UI tree".to_owned(),
                        ),
                        viewport,
                    );
                }
            }
            unbound_devtools::DevToolsAction::ClearConsole => {
                crate::console_capture::ConsoleLogStore::global().clear();
                let dt = self.inspector.devtools_mut();
                dt.apply_action(unbound_devtools::DevToolsAction::ClearConsole, viewport);
                let msg = unbound_devtools::DevToolsStrings::for_locale(dt.locale)
                    .console_cleared_undo
                    .to_owned();
                dt.apply_action(
                    unbound_devtools::DevToolsAction::FrameShowToast(msg),
                    viewport,
                );
            }
            unbound_devtools::DevToolsAction::UndoClearConsole => {
                let _restored =
                    crate::console_capture::ConsoleLogStore::global().restore_last_cleared();
                self.inspector
                    .devtools_mut()
                    .apply_action(unbound_devtools::DevToolsAction::UndoClearConsole, viewport);
            }
            unbound_devtools::DevToolsAction::FrameClearHistory => {
                let _cleared = self.render_captures.clear_history();
                self.frame_pixel_history_cache = None;
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::FrameClearHistory,
                    viewport,
                );
            }
            unbound_devtools::DevToolsAction::UndoFrameClearHistory => {
                let _restored = self.render_captures.restore_cleared_history();
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::UndoFrameClearHistory,
                    viewport,
                );
            }
            unbound_devtools::DevToolsAction::FrameDeleteCapture(capture_id) => {
                let _ = self.render_captures.remove_capture(capture_id);
                self.frame_pixel_history_cache = None;
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::FrameDeleteCapture(capture_id),
                    viewport,
                );
            }
            unbound_devtools::DevToolsAction::CopyConsoleSelection => {
                let entries = crate::console_capture::ConsoleLogStore::global().snapshot_entries();
                let dt = self.inspector.devtools();
                if dt.console_has_selection() {
                    let query_lower = dt.console_search_query_lower();
                    let lines: Vec<String> = entries
                        .iter()
                        .filter(|e| {
                            dt.console_is_seq_selected(e.seq)
                                && dt.console_matches_entry_with_query(
                                    e.as_ref(),
                                    query_lower.as_deref(),
                                )
                        })
                        .map(|e| dt.format_console_entry_plain(e.as_ref()))
                        .collect();
                    if !lines.is_empty() {
                        self.ctx.clipboard_set(&lines.join("\n"));
                        self.inspector.devtools_mut().trigger_copy_feedback();
                    }
                }
            }
            unbound_devtools::DevToolsAction::CopyConsoleAll => {
                let entries = crate::console_capture::ConsoleLogStore::global().snapshot_entries();
                let dt = self.inspector.devtools();
                let query_lower = dt.console_search_query_lower();
                let lines: Vec<String> = entries
                    .iter()
                    .filter(|e| {
                        dt.console_matches_entry_with_query(e.as_ref(), query_lower.as_deref())
                    })
                    .map(|e| dt.format_console_entry_plain(e.as_ref()))
                    .collect();
                if !lines.is_empty() {
                    self.ctx.clipboard_set(&lines.join("\n"));
                    self.inspector.devtools_mut().trigger_copy_feedback();
                }
            }
            other => {
                self.inspector.devtools_mut().apply_action(other, viewport);
            }
        }
        self.sync_devtools_overlay_session();
        self.ctx.devtools_layout_snapshot = self.inspector.devtools().layout_snapshot();
        if needs_layout && self.sync_devtools_content_viewport() {
            return self.mark_devtools_paint() | DirtyFlags::LAYOUT;
        }
        self.mark_devtools_paint()
    }

    /// 统一分发面板内左键命中的 [`unbound_devtools::DevToolsHitTarget`]（停靠与独立窗口复用）。
    pub(crate) fn dispatch_devtools_panel_left_click(
        &mut self,
        target: Option<unbound_devtools::DevToolsHitTarget>,
        pos: Vec2,
        viewport: Vec2,
    ) -> bool {
        let mut changed = false;

        // 若停靠菜单或目标窗口菜单打开，且点击落于菜单外部，则先关闭下拉菜单。
        if self.inspector.devtools().dock_menu_open
            && !matches!(
                target,
                Some(
                    unbound_devtools::DevToolsHitTarget::DockToggleButton
                        | unbound_devtools::DevToolsHitTarget::DockMenu
                        | unbound_devtools::DevToolsHitTarget::DockMenuOption(_)
                )
            )
        {
            self.inspector.devtools_mut().dock_menu_open = false;
            changed = true;
        }
        if self.inspector.devtools().target_menu_open
            && !matches!(
                target,
                Some(
                    unbound_devtools::DevToolsHitTarget::TargetWindowButton
                        | unbound_devtools::DevToolsHitTarget::TargetWindowMenu
                        | unbound_devtools::DevToolsHitTarget::TargetWindowItem(_)
                )
            )
        {
            self.inspector.devtools_mut().target_menu_open = false;
            changed = true;
        }
        if self.inspector.devtools().panel_add_menu_open
            && !matches!(
                target,
                Some(
                    unbound_devtools::DevToolsHitTarget::PanelAddButton
                        | unbound_devtools::DevToolsHitTarget::PanelAddMenu
                        | unbound_devtools::DevToolsHitTarget::PanelAddMenuItem(_)
                )
            )
        {
            self.inspector.devtools_mut().panel_add_menu_open = false;
            changed = true;
        }
        if self.inspector.devtools().vram.category_dropdown_open
            && !matches!(
                target,
                Some(
                    unbound_devtools::DevToolsHitTarget::VramCategoryDropdownButton
                        | unbound_devtools::DevToolsHitTarget::VramCategoryOption(_)
                )
            )
        {
            self.inspector.devtools_mut().vram.category_dropdown_open = false;
            changed = true;
        }
        if self.inspector.devtools().vram.sort_dropdown_open
            && !matches!(
                target,
                Some(
                    unbound_devtools::DevToolsHitTarget::VramSortDropdownButton
                        | unbound_devtools::DevToolsHitTarget::VramSortColumnHeader(_)
                )
            )
        {
            self.inspector.devtools_mut().vram.sort_dropdown_open = false;
            changed = true;
        }
        if self.inspector.devtools().frame.compare_slot_b_menu_open
            && !matches!(
                target,
                Some(
                    unbound_devtools::DevToolsHitTarget::FrameTexCompareSlotBButton
                        | unbound_devtools::DevToolsHitTarget::FrameTexCompareSlotBOption(_)
                )
            )
        {
            self.inspector.devtools_mut().frame.compare_slot_b_menu_open = false;
            changed = true;
        }
        if self.inspector.devtools().frame.texture.more_menu_open
            && !matches!(
                target,
                Some(unbound_devtools::DevToolsHitTarget::FrameTexMoreMenuButton)
            )
        {
            self.inspector.devtools_mut().frame.texture.more_menu_open = false;
            changed = true;
        }
        if self.inspector.devtools().vram.channel_dropdown_open
            && !matches!(
                target,
                Some(
                    unbound_devtools::DevToolsHitTarget::VramChannelDropdownButton
                        | unbound_devtools::DevToolsHitTarget::VramChannelButton(_)
                )
            )
        {
            self.inspector.devtools_mut().vram.channel_dropdown_open = false;
            changed = true;
        }
        if self.devtools_focus_target() == Some(DEVTOOLS_VRAM_SEARCH_FOCUS_ID)
            && !matches!(
                target,
                Some(unbound_devtools::DevToolsHitTarget::VramSearchBox)
            )
        {
            self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Pointer);
            changed = true;
        }

        // 点击面板内非搜索框区域时自动退出搜索聚焦。
        if !matches!(target, Some(unbound_devtools::DevToolsHitTarget::SearchBox))
            && self.devtools_focus_target() == Some(DEVTOOLS_SEARCH_FOCUS_ID)
        {
            let _ = self.handle_devtools_action(
                unbound_devtools::DevToolsAction::FocusSearch(false),
                viewport,
            );
            changed = true;
        }

        // 点击面板内非样式过滤框区域时自动退出样式过滤聚焦。
        if !matches!(
            target,
            Some(unbound_devtools::DevToolsHitTarget::StyleFilterBox)
        ) && self.devtools_focus_target() == Some(DEVTOOLS_STYLE_FILTER_FOCUS_ID)
        {
            let _ = self.handle_devtools_action(
                unbound_devtools::DevToolsAction::FocusStyleFilter(false),
                viewport,
            );
            changed = true;
        }
        if !matches!(
            target,
            Some(unbound_devtools::DevToolsHitTarget::ConsoleSearchBox)
        ) && self.devtools_focus_target() == Some(DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID)
        {
            let _ = self.handle_devtools_action(
                unbound_devtools::DevToolsAction::FocusConsoleSearch(false),
                viewport,
            );
            changed = true;
        }

        // 点击面板内非可选中文本跨度时清空既有文本选区。
        if !matches!(
            target,
            Some(unbound_devtools::DevToolsHitTarget::SelectableSpan(_))
        ) && self.inspector.devtools().text_selection.is_some()
        {
            self.inspector.devtools_mut().clear_text_selection();
            changed = true;
        }

        match target {
            Some(unbound_devtools::DevToolsHitTarget::PickButton) => {
                let _ = self
                    .handle_devtools_action(unbound_devtools::DevToolsAction::TogglePick, viewport);
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ToggleExplodedViewButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleExplodedView,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ToggleInspectInterceptButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleInspectInterceptMode,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::DockToggleButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleDockMenu,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::DockMenuOption(side)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::SetDockSide(side),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::TargetWindowButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleTargetMenu,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::TargetWindowItem(idx)) => {
                let target_id = self
                    .inspector
                    .devtools()
                    .target_windows
                    .get(idx)
                    .map(|w| w.id);
                if let Some(win_id) = target_id {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::SelectTargetWindow(win_id),
                        viewport,
                    );
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::ToggleBoxModelButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleBoxModel,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ToggleViolationsButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleViolations,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ToggleLayoutBoundsButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleLayoutBounds,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ToggleHitRegionsButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleHitRegions,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::CloseButton) => {
                let _ =
                    self.handle_devtools_action(unbound_devtools::DevToolsAction::Close, viewport);
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::SearchBox) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FocusSearch(true),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::SearchPrevButton) => {
                let _ = self
                    .handle_devtools_action(unbound_devtools::DevToolsAction::SearchPrev, viewport);
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::SearchNextButton) => {
                let _ = self
                    .handle_devtools_action(unbound_devtools::DevToolsAction::SearchNext, viewport);
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::SearchClearButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ClearSearch,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ResizeHandle) => {
                if self.inspector.devtools().dock.is_docked() {
                    let key = unbound_devtools::devtools_resize_handle_key();
                    self.set_devtools_focus(Some(FocusId::new(key)), FocusCause::Pointer);
                    if self.record_splitter_click_is_double(key) {
                        let _ = self.reset_devtools_splitter(
                            unbound_devtools::DevToolsHitTarget::ResizeHandle,
                        );
                    } else {
                        let start_size = self.inspector.devtools().clamped_panel_size(viewport);
                        self.inspector.devtools_mut().resizing = true;
                        self.inspector
                            .set_resize_drag_origin(Some((pos, start_size)));
                    }
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::SplitterHandle) => {
                let key = unbound_devtools::devtools_splitter_handle_key();
                self.set_devtools_focus(Some(FocusId::new(key)), FocusCause::Pointer);
                if self.record_splitter_click_is_double(key) {
                    let _ = self.reset_devtools_splitter(
                        unbound_devtools::DevToolsHitTarget::SplitterHandle,
                    );
                } else {
                    let start_ratio = if self.inspector.devtools().active_panel
                        == unbound_devtools::DevToolsPanel::Vram
                    {
                        self.inspector.devtools().vram.split_ratio
                    } else {
                        self.inspector.devtools().split_ratio
                    };
                    self.inspector.devtools_mut().splitting = true;
                    self.inspector
                        .set_splitter_drag_origin(Some((pos, start_ratio)));
                }
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::Tab(tab)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::SelectTab(tab),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::StyleFilterBox) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FocusStyleFilter(true),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::StyleFilterClearButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ClearStyleFilter,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleRestoreLevelsButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ConsoleRestoreAllLevels,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::PerfClearButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::PerfClearData,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::PerfResetZoomButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::PerfResetZoom,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameHistoryClearButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameClearHistory,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameHistoryDeleteOption(idx)) => {
                if let Some(cid) = self
                    .inspector
                    .last_snapshot()
                    .and_then(|s| s.frame_history.get(idx))
                    .map(|item| item.capture_id)
                {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::FrameDeleteCapture(cid),
                        viewport,
                    );
                }
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexHdrReset) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexHdrReset,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexHdrToneMapOption(op)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexSetHdrToneMap(op),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramClosePreviewButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramClearSelection,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::UndoOverridesButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::UndoClearOverrides,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::UndoConsoleButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::UndoClearConsole,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::UndoFrameHistoryButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::UndoFrameClearHistory,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ForceStateToggleButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleForceStateBar,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ForcedPseudoStateCheckbox(kind)) => {
                if let Some(sel_key) = self.inspector.devtools().selected_key {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::ToggleForcedPseudoState(sel_key, kind),
                        viewport,
                    );
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::ClearOverridesButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ClearAllOverrides,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::EventsPauseButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleEventsPaused,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::EventsClearButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ClearEvents,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::EventFilterChip(filter)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::SetEventFilter(filter),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::EventRow(idx)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleEventExpanded(idx),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::EventJumpTargetButton(idx)) => {
                let node_key = self
                    .inspector
                    .last_snapshot()
                    .and_then(|snap| snap.event_trace.get(idx))
                    .map(|entry| entry.target_key)
                    .filter(|&k| k != 0);
                if let Some(node_key) = node_key {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::JumpToEventTarget(node_key),
                        viewport,
                    );
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::CopySourceButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::CopySourceLoc,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::CopySummaryButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::CopySummary,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::CopyScreenshotButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::CopySelectedScreenshot,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::BreadcrumbNode(node_idx)) => {
                let node_key = self
                    .inspector
                    .last_snapshot()
                    .and_then(|snap| snap.nodes.get(node_idx).map(|n| n.key));
                if let Some(node_key) = node_key {
                    self.inspector.select_node_and_expand(node_key, viewport);
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::TreeToggle(node_idx)) => {
                let node_key = self
                    .inspector
                    .last_snapshot()
                    .and_then(|snap| snap.nodes.get(node_idx).map(|n| n.key));
                if let Some(node_key) = node_key {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::ToggleExpand(node_key),
                        viewport,
                    );
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::TreeRow(node_idx)) => {
                let node_info = self
                    .inspector
                    .last_snapshot()
                    .and_then(|snap| snap.nodes.get(node_idx).map(|n| (n.key, n.has_children)));
                if let Some((node_key, has_children)) = node_info {
                    let now_ms = self.now_ms();
                    let is_double =
                        self.exploded_last_tree_click
                            .is_some_and(|(prev_key, prev_ms)| {
                                prev_key == node_key && now_ms.saturating_sub(prev_ms) <= 350
                            });
                    self.exploded_last_tree_click = if is_double {
                        None
                    } else {
                        Some((node_key, now_ms))
                    };
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::SelectNode(node_key),
                        viewport,
                    );
                    if is_double {
                        if self.exploded_view.is_active() {
                            let _ = self.focus_exploded_node(node_key);
                        } else if has_children {
                            let _ = self.handle_devtools_action(
                                unbound_devtools::DevToolsAction::ToggleExpand(node_key),
                                viewport,
                            );
                        }
                    }
                    self.set_devtools_focus(
                        Some(unbound_devtools::DEVTOOLS_ELEMENTS_TREE_FOCUS_ID),
                        FocusCause::Pointer,
                    );
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::ViolationRow(index)) => {
                if self.inspector.jump_to_violation_and_expand(index, viewport) {
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::SelectableSpan(span_id)) => {
                let now_ms = self.now_ms();
                let dt = self.inspector.devtools_mut();
                if let Some(span) = dt.selectable_spans.iter().find(|s| s.id == span_id) {
                    let idx = span.hit_char_index(pos.x);
                    let char_count = span.char_count();
                    let is_double = dt.last_span_click.is_some_and(|rec| {
                        rec.span_id == span_id && now_ms.saturating_sub(rec.time_ms) <= 350
                    });
                    if is_double {
                        dt.text_selection = Some(unbound_devtools::DevToolsTextSelection {
                            span_id,
                            anchor: 0,
                            focus: char_count,
                            dragging: false,
                        });
                        dt.last_span_click = None;
                    } else {
                        dt.text_selection = Some(unbound_devtools::DevToolsTextSelection {
                            span_id,
                            anchor: idx,
                            focus: idx,
                            dragging: true,
                        });
                        dt.last_span_click = Some(unbound_devtools::DevToolsSpanClickRecord {
                            span_id,
                            time_ms: now_ms,
                        });
                    }
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::PanelTab(panel)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::SelectPanel(panel),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::PanelTabClose(panel)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ClosePanel(panel),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::PanelAddButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::TogglePanelAddMenu,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::PanelAddMenuItem(panel)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::TogglePanelVisible(panel),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::PerfSubViewTab(view)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::SelectPerfSubView(view),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::PerfRecordButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::TogglePerfRecording,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::PerfCaptureFrameButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::TriggerFrameCapture,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::PerfRefreshTlsfButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::RefreshTlsfTopology,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::CapturePassRow(pass_idx)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::SelectCapturedPass(pass_idx),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::CapturePrimitiveRow(prim_idx)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::SelectCapturedPrimitive(prim_idx),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::CapturePrimitiveJumpButton(prim_idx)) => {
                let node_key = self
                    .inspector
                    .last_snapshot()
                    .and_then(|snap| snap.frame_capture.as_ref())
                    .and_then(|fc| fc.primitives.iter().find(|p| p.index == prim_idx))
                    .and_then(|p| p.node_key);
                if let Some(node_key) = node_key {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::JumpToElementByKey(node_key),
                        viewport,
                    );
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleClearButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ClearConsole,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleFollowTailButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleConsoleFollowTail,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleWrapButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleConsoleWrap,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleTimestampsButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleConsoleTimestamps,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleSearchBox) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FocusConsoleSearch(true),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleSearchClearButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ClearConsoleSearch,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleCopyAllButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::CopyConsoleAll,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleLevelChip(level)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleConsoleLevel(level),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleSourceChip(filter)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::SetConsoleSourceFilter(filter),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleRow(filtered_idx)) => {
                let entries = crate::console_capture::ConsoleLogStore::global().snapshot_entries();
                let target_seq = {
                    let dt = self.inspector.devtools();
                    let query_lower = dt.console_search_query_lower();
                    entries
                        .iter()
                        .filter(|e| {
                            dt.console_matches_entry_with_query(e.as_ref(), query_lower.as_deref())
                        })
                        .nth(filtered_idx)
                        .map(|e| e.seq)
                };
                if let Some(seq) = target_seq {
                    let primary_mod = (self.devtools_undocked_modifiers.ctrl
                        || self.devtools_undocked_modifiers.meta
                        || self.ctx.modifiers.ctrl
                        || self.ctx.modifiers.meta)
                        && !(self.devtools_undocked_modifiers.alt || self.ctx.modifiers.alt);
                    let action = if primary_mod {
                        unbound_devtools::DevToolsAction::ToggleConsoleLineSelection(seq)
                    } else {
                        unbound_devtools::DevToolsAction::SelectConsoleLine {
                            seq,
                            extend: self.devtools_undocked_modifiers.shift
                                || self.ctx.modifiers.shift,
                        }
                    };
                    let _ = self.handle_devtools_action(action, viewport);
                    self.set_devtools_focus(
                        Some(unbound_devtools::DEVTOOLS_CONSOLE_LIST_FOCUS_ID),
                        FocusCause::Pointer,
                    );
                    changed = true;
                }
            }
            Some(
                unbound_devtools::DevToolsHitTarget::Panel
                | unbound_devtools::DevToolsHitTarget::PanelTabsStrip
                | unbound_devtools::DevToolsHitTarget::PanelAddMenu
                | unbound_devtools::DevToolsHitTarget::DockMenu
                | unbound_devtools::DevToolsHitTarget::TargetWindowMenu
                | unbound_devtools::DevToolsHitTarget::ContextMenu
                | unbound_devtools::DevToolsHitTarget::ContextMenuItem(_)
                | unbound_devtools::DevToolsHitTarget::ContextSubmenu
                | unbound_devtools::DevToolsHitTarget::ContextSubmenuItem { .. },
            )
            | None => {}
            Some(unbound_devtools::DevToolsHitTarget::PerfOpenVramInspectorButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::OpenVramInspector {
                        focus_category: None,
                        focus_resource_id: None,
                    },
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramStackedBarSegment(cat)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramToggleCategoryFilter(cat),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramDeltaInfoIcon) => {}
            Some(unbound_devtools::DevToolsHitTarget::VramViewModeButton(mode)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramSetViewMode(mode),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramSearchBox) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramFocusSearch(true),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramSearchClearButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramClearSearch,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramCategoryDropdownButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramToggleCategoryDropdown,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramCategoryClearButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramSetCategoryFilter(None),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramCategoryOption(cat)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramSetCategoryFilter(cat),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramSortDropdownButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramToggleSortDropdown,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramSortColumnHeader(by)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramClickSortColumn(by),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramRefreshButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramRefreshSnapshot,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramFreezeButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramToggleFreeze,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramCopySummaryButton(fmt)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramCopySummary(fmt),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramRow(idx)) => {
                self.set_devtools_focus(
                    Some(unbound_devtools::DEVTOOLS_VRAM_LIST_FOCUS_ID),
                    FocusCause::Pointer,
                );
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    let rows = unbound_devtools::resolve_vram_visible_rows(
                        &snapshot,
                        self.inspector.devtools(),
                    );
                    let mods = self.devtools_active_modifiers();
                    let is_primary_mod = (mods.ctrl || mods.meta) && !mods.alt;
                    let row_kind = rows.get(idx).copied();
                    let row_sel = match row_kind {
                        Some(unbound_devtools::VramVisibleRowKind::Category(cat)) => {
                            Some(unbound_devtools::VramSelection::Category(cat))
                        }
                        Some(unbound_devtools::VramVisibleRowKind::Resource(res_id)) => {
                            Some(unbound_devtools::VramSelection::Resource(res_id))
                        }
                        Some(unbound_devtools::VramVisibleRowKind::SubItem {
                            resource_id,
                            sub_item_index,
                        }) => Some(unbound_devtools::VramSelection::SubItem {
                            resource_id,
                            sub_item_index,
                        }),
                        _ => None,
                    };
                    if let Some(sel) = row_sel
                        && mods.shift
                        && !is_primary_mod
                    {
                        self.vram_last_row_click = None;
                        self.inspector
                            .devtools_mut()
                            .vram
                            .select_range_from_rows(&rows, idx);
                        if let unbound_devtools::VramSelection::Resource(res_id)
                        | unbound_devtools::VramSelection::SubItem {
                            resource_id: res_id,
                            ..
                        } = sel
                        {
                            self.maybe_auto_switch_r8_channel(res_id);
                        }
                        self.sync_vram_active_descendant();
                        changed = true;
                    } else if let Some(sel) = row_sel
                        && is_primary_mod
                        && !mods.shift
                    {
                        self.vram_last_row_click = None;
                        self.inspector
                            .devtools_mut()
                            .vram
                            .toggle_multi_selection(sel);
                        if let Some(
                            unbound_devtools::VramSelection::Resource(res_id)
                            | unbound_devtools::VramSelection::SubItem {
                                resource_id: res_id,
                                ..
                            },
                        ) = self.inspector.devtools().vram.selection
                        {
                            self.maybe_auto_switch_r8_channel(res_id);
                        }
                        self.sync_vram_active_descendant();
                        changed = true;
                    } else {
                        let now_ms = self.now_ms();
                        let is_double =
                            self.vram_last_row_click.is_some_and(|(prev_idx, prev_ms)| {
                                prev_idx == idx && now_ms.saturating_sub(prev_ms) <= 350
                            });
                        match row_kind {
                            Some(unbound_devtools::VramVisibleRowKind::Category(cat)) => {
                                let _ = self.handle_devtools_action(
                                    unbound_devtools::DevToolsAction::VramSelectCategory(cat),
                                    viewport,
                                );
                                if is_double {
                                    self.vram_last_row_click = None;
                                    let _ = self.handle_devtools_action(
                                        unbound_devtools::DevToolsAction::VramToggleCategoryExpand(
                                            cat,
                                        ),
                                        viewport,
                                    );
                                } else {
                                    self.vram_last_row_click = Some((idx, now_ms));
                                }
                                changed = true;
                            }
                            Some(unbound_devtools::VramVisibleRowKind::Resource(res_id)) => {
                                let _ = self.handle_devtools_action(
                                    unbound_devtools::DevToolsAction::VramSelectResource(res_id),
                                    viewport,
                                );
                                if is_double {
                                    self.vram_last_row_click = None;
                                    if self.inspector.devtools().vram.view_mode
                                        == unbound_devtools::VramViewMode::Tree
                                    {
                                        let _ = self.handle_devtools_action(
                                            unbound_devtools::DevToolsAction::VramTogglePageExpand(
                                                res_id,
                                            ),
                                            viewport,
                                        );
                                    }
                                } else {
                                    self.vram_last_row_click = Some((idx, now_ms));
                                }
                                changed = true;
                            }
                            Some(unbound_devtools::VramVisibleRowKind::SubItem {
                                resource_id,
                                sub_item_index,
                            }) => {
                                self.vram_last_row_click = Some((idx, now_ms));
                                let _ = self.handle_devtools_action(
                                    unbound_devtools::DevToolsAction::VramSelectSubItem {
                                        resource_id,
                                        sub_item_index,
                                        scroll_into_view: false,
                                    },
                                    viewport,
                                );
                                changed = true;
                            }
                            Some(unbound_devtools::VramVisibleRowKind::UncapPage(res_id)) => {
                                self.vram_last_row_click = None;
                                let _ = self.handle_devtools_action(
                                    unbound_devtools::DevToolsAction::VramUncapPageSubItems(res_id),
                                    viewport,
                                );
                                changed = true;
                            }
                            Some(unbound_devtools::VramVisibleRowKind::EmptyCategory) | None => {}
                        }
                        self.sync_vram_active_descendant();
                    }
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::VramRowToggle(idx)) => {
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    let rows = unbound_devtools::resolve_vram_visible_rows(
                        &snapshot,
                        self.inspector.devtools(),
                    );
                    match rows.get(idx).copied() {
                        Some(unbound_devtools::VramVisibleRowKind::Category(cat)) => {
                            let _ = self.handle_devtools_action(
                                unbound_devtools::DevToolsAction::VramToggleCategoryExpand(cat),
                                viewport,
                            );
                            changed = true;
                        }
                        Some(unbound_devtools::VramVisibleRowKind::Resource(res_id)) => {
                            let _ = self.handle_devtools_action(
                                unbound_devtools::DevToolsAction::VramTogglePageExpand(res_id),
                                viewport,
                            );
                            changed = true;
                        }
                        _ => {}
                    }
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::VramPreviewFitButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramPreviewResetFit,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramPreviewOneToOneButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramPreviewSetOneToOne,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramChannelButton(ch)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramSetChannelFilter(ch),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramChannelDropdownButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramToggleChannelDropdown,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramCheckerboardToggle) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramToggleCheckerboard,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramOverlayBoundsToggle) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramToggleOverlayBounds,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramExportPngButton) => {
                if let Some(res_id) = self.selected_vram_resource_id() {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::VramExportPng(res_id),
                        viewport,
                    );
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::VramPreviewCanvas) => {
                self.set_devtools_focus(
                    Some(unbound_devtools::DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID),
                    FocusCause::Pointer,
                );
                let now_ms = self.now_ms();
                let is_double = self
                    .vram_last_canvas_click_ms
                    .is_some_and(|prev| now_ms.saturating_sub(prev) <= 350);
                if is_double {
                    self.vram_last_canvas_click_ms = None;
                    self.vram_pan_last_pos = None;
                    self.vram_pan_button = None;
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::VramPreviewResetFit,
                        viewport,
                    );
                } else {
                    self.vram_last_canvas_click_ms = Some(now_ms);
                    self.vram_pan_last_pos = Some(pos);
                    self.vram_pan_button = Some(PointerButton::Left);
                }
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramSubItemOverlay(sub_idx)) => {
                self.set_devtools_focus(
                    Some(unbound_devtools::DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID),
                    FocusCause::Pointer,
                );
                if let Some(resource_id) = self.selected_vram_resource_id() {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::VramSelectSubItem {
                            resource_id,
                            sub_item_index: sub_idx,
                            scroll_into_view: true,
                        },
                        viewport,
                    );
                    self.vram_pan_last_pos = Some(pos);
                    self.vram_pan_button = Some(PointerButton::Left);
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::VramPropertiesArea) => {
                self.set_devtools_focus(
                    Some(unbound_devtools::DEVTOOLS_VRAM_PROPS_FOCUS_ID),
                    FocusCause::Pointer,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramPreviewResolveButton) => {
                if let Some(res_id) = self.selected_vram_resource_id() {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::VramExportPng(res_id),
                        viewport,
                    );
                    changed = true;
                } else if let Some(res_id) = self.inspector.vram_inventory().and_then(|inv| {
                    inv.resources
                        .iter()
                        .find(|r| r.category == unbound_gpu::VramCategory::CustomViewport)
                        .map(|r| r.id)
                }) {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::VramSelectResource(res_id),
                        viewport,
                    );
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::VramPropsCopySummaryButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramCopySelectedPropsSummary,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameCaptureInspectButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTriggerCapture(
                        unbound_gpu::CaptureMode::Inspect,
                    ),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameCaptureTimingButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTriggerCapture(
                        unbound_gpu::CaptureMode::TimingOnly,
                    ),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameHistoryDropdownButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameToggleHistoryDropdown,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameHistoryOption(idx)) => {
                if let Some(cid) = self
                    .inspector
                    .last_snapshot()
                    .and_then(|s| s.frame_history.get(idx))
                    .map(|h| h.capture_id)
                {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::FrameSelectCapture(cid),
                        viewport,
                    );
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::FramePickPixelButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::TogglePixelPick,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameStepPrevButton) => {
                self.set_devtools_focus(
                    Some(unbound_devtools::DEVTOOLS_FRAME_EVENTS_FOCUS_ID),
                    FocusCause::Pointer,
                );
                changed = self.step_frame_event(-1);
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameStepNextButton) => {
                self.set_devtools_focus(
                    Some(unbound_devtools::DEVTOOLS_FRAME_EVENTS_FOCUS_ID),
                    FocusCause::Pointer,
                );
                changed = self.step_frame_event(1);
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameSearchBox) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameFocusSearch(true),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameSearchClearButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameClearSearch,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameLeftSplitter) => {
                let key = unbound_devtools::devtools_frame_left_splitter_key();
                self.set_devtools_focus(Some(FocusId::new(key)), FocusCause::Pointer);
                if self.record_splitter_click_is_double(key) {
                    let _ = self.reset_devtools_splitter(
                        unbound_devtools::DevToolsHitTarget::FrameLeftSplitter,
                    );
                } else {
                    let ratio = self.inspector.devtools().frame.left_split_ratio;
                    self.inspector.devtools_mut().frame_left_splitting = true;
                    self.inspector
                        .set_frame_left_splitter_drag(Some((pos, ratio)));
                }
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameRightSplitter) => {
                let key = unbound_devtools::devtools_frame_right_splitter_key();
                self.set_devtools_focus(Some(FocusId::new(key)), FocusCause::Pointer);
                if self.record_splitter_click_is_double(key) {
                    let _ = self.reset_devtools_splitter(
                        unbound_devtools::DevToolsHitTarget::FrameRightSplitter,
                    );
                } else {
                    let ratio = self.inspector.devtools().frame.right_split_ratio;
                    self.inspector.devtools_mut().frame_right_splitting = true;
                    self.inspector
                        .set_frame_right_splitter_drag(Some((pos, ratio)));
                }
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameEventRow(event_id)) => {
                self.set_devtools_focus(
                    Some(unbound_devtools::DEVTOOLS_FRAME_EVENTS_FOCUS_ID),
                    FocusCause::Pointer,
                );
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameSelectEvent(event_id),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameEventToggle(event_id)) => {
                self.set_devtools_focus(
                    Some(unbound_devtools::DEVTOOLS_FRAME_EVENTS_FOCUS_ID),
                    FocusCause::Pointer,
                );
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameToggleEventExpand(event_id),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameInspectorTabButton(tab)) => {
                self.set_devtools_focus(
                    Some(unbound_devtools::DEVTOOLS_FRAME_INSPECTOR_FOCUS_ID),
                    FocusCause::Pointer,
                );
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameSelectInspectorTab(tab),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameNarrowTabButton(tab)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameSelectNarrowTab(tab),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameRtSnapshotRow(idx)) => {
                self.set_devtools_focus(
                    Some(unbound_devtools::DEVTOOLS_FRAME_INSPECTOR_FOCUS_ID),
                    FocusCause::Pointer,
                );
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameSelectRtSnapshot(idx),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameJumpElementButton(idx)) => {
                let node_key = self
                    .inspector
                    .last_snapshot()
                    .and_then(|s| s.active_pixel_history.get(idx))
                    .and_then(|entry| match entry.kind {
                        unbound_gpu::PixelHistoryKind::UiPrimitive { node_id, .. } => node_id,
                        _ => None,
                    });
                if let Some(key) = node_key {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::JumpToElementByKey(key),
                        viewport,
                    );
                } else {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::FrameShowToast(
                            "No UI node associated with this pixel history entry".to_owned(),
                        ),
                        viewport,
                    );
                }
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameJumpVramButton(idx)) => {
                let (focus_cat, focus_res) = self.resolve_frame_external_vram_target(idx);
                // 若为瞬态 RT 且当前活跃 VRAM 中无精确资源，传入哨兵 ID 触发分类落位 + Toast 提示。
                let missing_transient =
                    focus_res.is_none() && self.inspector.vram_inventory().is_some();
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::OpenVramInspector {
                        focus_category: focus_cat,
                        focus_resource_id: if missing_transient {
                            Some(u64::MAX)
                        } else {
                            focus_res
                        },
                    },
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexCanvas) => {
                self.set_devtools_focus(
                    Some(unbound_devtools::DEVTOOLS_FRAME_CANVAS_FOCUS_ID),
                    FocusCause::Pointer,
                );
                let now_ms = self.now_ms();
                let is_double_click = self
                    .frame_last_canvas_click_ms
                    .is_some_and(|prev| now_ms.saturating_sub(prev) <= 350);
                self.frame_last_canvas_click_ms = Some(now_ms);
                if is_double_click {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::FrameTexResetFit,
                        viewport,
                    );
                } else {
                    // 冻结画布直点：将画布坐标映射为物理像素并驱动 Pixel History，同时支持左键拖拽平移。
                    if let Some(pixel) = self.map_frame_canvas_point_to_pixel(pos) {
                        let _ = self.handle_devtools_action(
                            unbound_devtools::DevToolsAction::FrameSelectPixel(pixel),
                            viewport,
                        );
                    }
                    self.inspector.set_frame_pan_last_pos(Some(pos));
                }
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexFitButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexResetFit,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexOneToOneButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexSetOneToOne,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexChannelButton(ch)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexSetChannel(ch),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexChannelDropdownButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexToggleChannelDropdown,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexCheckerboardToggle) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexToggleCheckerboard,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexExportPngButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameExportPng,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexDepthRemapToggle) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexToggleDepthRemap,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexHdrToneMapButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexCycleHdrToneMap,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexCompareToggle) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexToggleCompare,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexCompareHandle) => {
                self.inspector.set_frame_wipe_dragging(true);
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexDiagnosticModeButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexCycleDiagnosticMode,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexDiagnosticSurfaceButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexToggleDiagnosticSurface,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexCrosshairToggle) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexToggleCrosshair,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameReplayStageToggle) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameToggleReplayStage,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FramePipelineIndirectToggle) => {
                self.set_devtools_focus(
                    Some(unbound_devtools::DEVTOOLS_FRAME_INSPECTOR_FOCUS_ID),
                    FocusCause::Pointer,
                );
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTogglePipelineIndirect,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameUnpinRtButton) => {
                self.set_devtools_focus(
                    Some(unbound_devtools::DEVTOOLS_FRAME_INSPECTOR_FOCUS_ID),
                    FocusCause::Pointer,
                );
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameClearRtSnapshot,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexMoreMenuButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexToggleMoreMenu,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexCompareSlotBButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameToggleCompareSlotBMenu,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexCompareSlotBOption(idx)) => {
                let target_b = self.inspector.last_snapshot().and_then(|snap| {
                    let strings = unbound_devtools::DevToolsStrings::for_locale(
                        self.inspector.devtools().locale,
                    );
                    let opts = unbound_devtools::build_compare_slot_b_options(
                        snap,
                        self.inspector.devtools(),
                        &strings,
                    );
                    opts.get(idx).map(|(t, _)| *t)
                });
                if let Some(t) = target_b {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::FrameSetCompareTargetB(t),
                        viewport,
                    );
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexDepthMinDec) => {
                let tex = &self.inspector.devtools().frame.texture;
                let min = (tex.depth_range_min - 0.05).clamp(0.0, tex.depth_range_max);
                let max = tex.depth_range_max;
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexSetDepthRange { min, max },
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexDepthMinInc) => {
                let tex = &self.inspector.devtools().frame.texture;
                let min = (tex.depth_range_min + 0.05).clamp(0.0, tex.depth_range_max);
                let max = tex.depth_range_max;
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexSetDepthRange { min, max },
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexDepthMaxDec) => {
                let tex = &self.inspector.devtools().frame.texture;
                let min = tex.depth_range_min;
                let max = (tex.depth_range_max - 0.05).clamp(min, 1.0);
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexSetDepthRange { min, max },
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexDepthMaxInc) => {
                let tex = &self.inspector.devtools().frame.texture;
                let min = tex.depth_range_min;
                let max = (tex.depth_range_max + 0.05).clamp(min, 1.0);
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexSetDepthRange { min, max },
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexDepthReset) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexSetDepthRange { min: 0.0, max: 1.0 },
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexHdrEvDec) => {
                let ev =
                    (self.inspector.devtools().frame.texture.exposure_ev - 0.5).clamp(-12.0, 12.0);
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexSetHdrExposure(ev),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexHdrEvInc) => {
                let ev =
                    (self.inspector.devtools().frame.texture.exposure_ev + 0.5).clamp(-12.0, 12.0);
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexSetHdrExposure(ev),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexHdrGammaDec) => {
                let gamma = (self.inspector.devtools().frame.texture.gamma - 0.1).clamp(0.1, 4.0);
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexSetHdrGamma(gamma),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::FrameTexHdrGammaInc) => {
                let gamma = (self.inspector.devtools().frame.texture.gamma + 0.1).clamp(0.1, 4.0);
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameTexSetHdrGamma(gamma),
                    viewport,
                );
                changed = true;
            }
        }

        changed
    }

    /// 处理 DevTools 面板热区点击路由与 Pick 模式页面拾取点击拦截（含配对 `pointer_up` 吞噬）。
    ///
    /// 返回 `Some(flags)` 表示点击已被 DevTools 消费并应立即短路，绝不传递给底层应用或 `OverlayManager`。
    pub(super) fn handle_devtools_pointer_down(
        &mut self,
        pos: Vec2,
        button: PointerButton,
    ) -> Option<DirtyFlags> {
        let exploded_pick_without_panel = !self.inspector.enabled()
            && self.exploded_view.is_active()
            && self.inspector.devtools().pick_mode.is_element();
        if !self.inspector.enabled() && !exploded_pick_without_panel {
            return None;
        }

        let viewport = self.full_viewport;
        let docked = self.inspector.enabled() && self.inspector.devtools().dock.is_docked();
        let layout = self.devtools_layout();
        let hit_devtools = if docked {
            self.devtools_hit_at(pos)
        } else {
            None
        };
        let target = hit_devtools.and_then(|(key, _)| unbound_devtools::decode_devtools_key(key));

        // 0. DevTools 独立右键菜单打开期间优先拦截：点击菜单项执行动作并关闭；点击外部关闭并消费事件。
        if docked && self.inspector.devtools().context_menu.open {
            self.ctx.pointer = self.to_host_pointer(pos);
            self.inspector.set_panel_swallow_next_up(Some(button));
            match button {
                PointerButton::Left => match target {
                    Some(unbound_devtools::DevToolsHitTarget::ContextMenuItem(idx)) => {
                        let item_info = self
                            .inspector
                            .devtools()
                            .context_menu
                            .items
                            .get(idx)
                            .map(|item| (item.enabled, item.has_submenu(), item.action));
                        if let Some((true, true, _)) = item_info {
                            self.inspector.devtools_mut().context_menu.open_submenu(idx);
                            return Some(self.mark_devtools_paint());
                        }
                        if let Some((true, false, action)) = item_info {
                            self.execute_devtools_context_action(action);
                            self.inspector.devtools_mut().close_context_menu();
                            self.sync_devtools_overlay_session();
                            return Some(self.mark_devtools_paint());
                        }
                        return Some(DirtyFlags::NONE);
                    }
                    Some(unbound_devtools::DevToolsHitTarget::ContextSubmenuItem {
                        parent_index,
                        child_index,
                    }) => {
                        let maybe_action = self
                            .inspector
                            .devtools()
                            .context_menu
                            .items
                            .get(parent_index)
                            .and_then(|p| p.submenu.get(child_index))
                            .and_then(|c| c.enabled.then_some(c.action));
                        if let Some(action) = maybe_action {
                            self.execute_devtools_context_action(action);
                            self.inspector.devtools_mut().close_context_menu();
                            self.sync_devtools_overlay_session();
                            return Some(self.mark_devtools_paint());
                        }
                        return Some(DirtyFlags::NONE);
                    }
                    Some(
                        unbound_devtools::DevToolsHitTarget::ContextMenu
                        | unbound_devtools::DevToolsHitTarget::ContextSubmenu,
                    ) => {
                        return Some(DirtyFlags::NONE);
                    }
                    _ => {
                        self.inspector.devtools_mut().close_context_menu();
                        self.sync_devtools_overlay_session();
                        return Some(self.mark_devtools_paint());
                    }
                },
                PointerButton::Right => {
                    self.inspector.devtools_mut().close_context_menu();
                    self.sync_devtools_overlay_session();
                    if !layout.panel_rect.contains_point(pos) {
                        return Some(self.mark_devtools_paint());
                    }
                    // 若在面板内继续右键点击新目标，直接落入下方右键分发逻辑重新弹出菜单。
                }
                _ => {
                    self.inspector.devtools_mut().close_context_menu();
                    return Some(self.mark_devtools_paint());
                }
            }
        }

        let in_panel = docked && (hit_devtools.is_some() || layout.panel_rect.contains_point(pos));

        if in_panel {
            self.ctx.pointer = self.to_host_pointer(pos);
            self.inspector.set_panel_swallow_next_up(Some(button));
            let had_visible_ring = self.devtools_focus_visible();
            let pointer_target = self
                .devtools_focus_target()
                .unwrap_or(DEVTOOLS_PANEL_FOCUS_ID);
            self.set_devtools_focus(Some(pointer_target), FocusCause::Pointer);
            let cleared_focus_ring = had_visible_ring && !self.devtools_focus_visible();

            // 面板内右键点击：完全由 DevTools 独立托管，绝不写入宿主 active_context_menus 或触发 Inspect Element。
            if button == PointerButton::Right {
                return Some(self.handle_devtools_panel_right_click(target, pos, viewport));
            }

            if button == PointerButton::Middle
                && matches!(
                    target,
                    Some(
                        unbound_devtools::DevToolsHitTarget::VramPreviewCanvas
                            | unbound_devtools::DevToolsHitTarget::VramSubItemOverlay(_)
                    )
                )
            {
                self.set_devtools_focus(
                    Some(unbound_devtools::DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID),
                    FocusCause::Pointer,
                );
                self.vram_pan_last_pos = Some(pos);
                self.vram_pan_button = Some(PointerButton::Middle);
                return Some(self.mark_devtools_paint());
            }

            if button != PointerButton::Left {
                return Some(if cleared_focus_ring {
                    self.mark_devtools_paint()
                } else {
                    DirtyFlags::NONE
                });
            }
            if let Some((hit_key, _)) = hit_devtools
                && self.try_handle_devtools_scrollbar_down(hit_key, pos)
            {
                return Some(self.mark_devtools_paint());
            }

            let changed = self.dispatch_devtools_panel_left_click(target, pos, viewport);
            if !changed
                && Self::is_devtools_toolbar_blank_drag_hit(&layout, target, pos)
                && layout.toolbar_rect.origin.y <= 1.0
            {
                self.inspector.set_panel_swallow_next_up(None);
                self.window_commands.push(WindowCommand::StartDrag);
                return Some(if cleared_focus_ring {
                    self.mark_devtools_paint()
                } else {
                    DirtyFlags::NONE
                });
            }
            return Some(if changed || cleared_focus_ring {
                let mut flags = self.mark_devtools_paint();
                if self.dirty.contains(DirtyFlags::LAYOUT) {
                    flags |= DirtyFlags::LAYOUT;
                }
                flags
            } else {
                DirtyFlags::NONE
            });
        }

        // 审查拦截锁激活期间：视口内所有鼠标按下（左/右/中/侧键）严格由 DevTools 吸收，零穿透至宿主。
        // 左键持续选中元素并保持拦截锁开启；右键弹出 DevTools 独立调试右键菜单；其余按键直接吞噬。
        if self.is_inspect_intercept_active() {
            let host_pos = self.to_host_pointer(pos);
            self.ctx.pointer = host_pos;
            let host_offset = self.last_host_offset;
            let scroll_offsets = self.collect_scroll_offsets();
            let geometry =
                crate::inspector::NodeScreenGeometry::compute(&self.world, &scroll_offsets);
            self.inspector.update(
                &self.world,
                self.router.regions(),
                pos,
                host_offset,
                &geometry,
            );
            let picked = if self.exploded_view.is_active() {
                self.pick_exploded_inspector_node(pos, true).map(|(k, _)| k)
            } else {
                self.inspector.pick_page_node_key(
                    &self.world,
                    self.router.regions(),
                    pos,
                    host_offset,
                    &geometry,
                )
            };
            match button {
                PointerButton::Left => {
                    if let Some(target_key) = picked {
                        self.inspector.devtools_mut().active_panel =
                            unbound_devtools::DevToolsPanel::Elements;
                        self.inspector.select_node_and_expand(target_key, viewport);
                    }
                    // 审查拦截模式下保持拦截锁与 Element 拾取态持续开启，直至 Esc / 关开关 / 关面板。
                    self.inspector.devtools_mut().inspect_intercept_mode = true;
                    self.inspector.devtools_mut().pick_mode =
                        unbound_devtools::DevToolsPickMode::Element;
                    self.inspector.devtools_mut().close_context_menu();
                    self.sync_devtools_overlay_session();
                }
                PointerButton::Right => {
                    let has_capture = self.inspector.last_snapshot().is_some();
                    self.inspector
                        .devtools_mut()
                        .open_viewport_inspect_context_menu(picked, pos, has_capture);
                    self.sync_devtools_overlay_session();
                }
                _ => {
                    self.inspector.devtools_mut().close_context_menu();
                    self.sync_devtools_overlay_session();
                }
            }
            self.inspector.set_pick_swallow_next_up(Some(button));
            return Some(self.mark_devtools_paint());
        }

        // 指针在页面区域且处于全局互斥 Pick 模式（Element / Pixel）：执行拾取、退出 Pick 并配对吞噬 `pointer_up`。
        match self.inspector.devtools().pick_mode {
            unbound_devtools::DevToolsPickMode::Element => {
                let host_pos = self.to_host_pointer(pos);
                self.ctx.pointer = host_pos;
                if button == PointerButton::Left {
                    let host_offset = self.last_host_offset;
                    let scroll_offsets = self.collect_scroll_offsets();
                    let geometry =
                        crate::inspector::NodeScreenGeometry::compute(&self.world, &scroll_offsets);
                    self.inspector.update(
                        &self.world,
                        self.router.regions(),
                        pos,
                        host_offset,
                        &geometry,
                    );
                    let picked = if self.exploded_view.is_active() {
                        self.pick_exploded_inspector_node(pos, true).map(|(k, _)| k)
                    } else {
                        self.inspector.pick_page_node_key(
                            &self.world,
                            self.router.regions(),
                            pos,
                            host_offset,
                            &geometry,
                        )
                    };
                    if let Some(target_key) = picked {
                        let was_open = self.inspector.enabled();
                        if !was_open && !self.devtools_policy.is_disabled() {
                            self.inspector.set_enabled(true);
                            self.ctx.devtools_open = true;
                            self.sync_devtools_perf_consumer();
                            self.sync_devtools_content_viewport();
                            self.dirty |= DirtyFlags::LAYOUT;
                        }
                        self.inspector.devtools_mut().active_panel =
                            unbound_devtools::DevToolsPanel::Elements;
                        self.inspector.select_node_and_expand(target_key, viewport);
                        if self.inspector.enabled() && self.inspector.devtools().dock.is_docked() {
                            self.set_devtools_focus(
                                Some(DEVTOOLS_PANEL_FOCUS_ID),
                                FocusCause::Pointer,
                            );
                        }
                    } else {
                        self.inspector.devtools_mut().pick_mode =
                            unbound_devtools::DevToolsPickMode::Off;
                    }
                } else {
                    self.inspector.devtools_mut().pick_mode =
                        unbound_devtools::DevToolsPickMode::Off;
                }
                let _ = self.inspector.clear_pick();
                self.inspector.set_pick_swallow_next_up(Some(button));
                return Some(self.mark_devtools_paint());
            }
            unbound_devtools::DevToolsPickMode::Pixel => {
                let host_pos = self.to_host_pointer(pos);
                self.ctx.pointer = host_pos;
                if button == PointerButton::Left {
                    let scale = self.ctx.effective_scale().max(0.5);
                    let px = (host_pos.x.max(0.0) * scale).floor() as u32;
                    let py = (host_pos.y.max(0.0) * scale).floor() as u32;
                    self.inspector.devtools_mut().active_panel =
                        unbound_devtools::DevToolsPanel::Frame;
                    self.sync_devtools_perf_consumer();
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::FrameSelectPixel([px, py]),
                        viewport,
                    );
                }
                self.inspector.devtools_mut().pick_mode = unbound_devtools::DevToolsPickMode::Off;
                let _ = self.inspector.set_hovered_pick_pixel(None);
                self.inspector.set_pick_swallow_next_up(Some(button));
                return Some(self.mark_devtools_paint());
            }
            unbound_devtools::DevToolsPickMode::Off => {}
        }

        // 非 Pick 模式点击页面区域时，退出 DevTools 面板焦点并失焦输入框，放行点击给底层应用。
        if docked {
            let mut need_repaint = self.is_devtools_text_input_focused();
            if self.devtools_panel_has_focus() {
                self.set_devtools_focus(None, FocusCause::Pointer);
            }
            if self.inspector.devtools().dock_menu_open
                || self.inspector.devtools().target_menu_open
                || self.inspector.devtools().panel_add_menu_open
            {
                let dt = self.inspector.devtools_mut();
                dt.dock_menu_open = false;
                dt.target_menu_open = false;
                dt.panel_add_menu_open = false;
                need_repaint = true;
            }
            if need_repaint {
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
            }
        }
        None
    }

    /// 面板内右键点击弹出 DevTools 独立上下文菜单（停靠与独立窗口共享）。
    fn handle_devtools_panel_right_click(
        &mut self,
        target: Option<unbound_devtools::DevToolsHitTarget>,
        pos: Vec2,
        viewport: Vec2,
    ) -> DirtyFlags {
        match target {
            Some(
                unbound_devtools::DevToolsHitTarget::TreeRow(node_idx)
                | unbound_devtools::DevToolsHitTarget::TreeToggle(node_idx),
            ) => {
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    if let Some(node) = snapshot.nodes.get(node_idx) {
                        let node_key = node.key;
                        self.inspector.devtools_mut().apply_action(
                            unbound_devtools::DevToolsAction::SelectNode(node_key),
                            viewport,
                        );
                        let has_source_loc =
                            snapshot.selected.as_ref().is_some_and(|d| {
                                d.key == node_key && !d.source_loc.trim().is_empty()
                            }) || self
                                .inspector
                                .node_source_loc(&self.world, node_key)
                                .is_some();
                        let has_capture = !self.render_captures.is_empty();
                        let dt = self.inspector.devtools_mut();
                        dt.open_tree_context_menu_with_source(
                            &snapshot,
                            node_idx,
                            pos,
                            has_source_loc,
                        );
                        if !has_capture {
                            for item in &mut dt.context_menu.items {
                                if item.action
                                    == unbound_devtools::DevToolsContextAction::LocateInFrame
                                {
                                    item.enabled = false;
                                }
                            }
                        }
                        self.sync_devtools_overlay_session();
                        return self.mark_devtools_paint();
                    }
                }
                DirtyFlags::NONE
            }
            Some(unbound_devtools::DevToolsHitTarget::SelectableSpan(span_id)) => {
                self.inspector
                    .devtools_mut()
                    .open_detail_context_menu(span_id, pos);
                self.sync_devtools_overlay_session();
                self.mark_devtools_paint()
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleRow(filtered_idx)) => {
                let entries = crate::console_capture::ConsoleLogStore::global().snapshot_entries();
                let target_seq = {
                    let dt = self.inspector.devtools();
                    let query_lower = dt.console_search_query_lower();
                    entries
                        .iter()
                        .filter(|e| {
                            dt.console_matches_entry_with_query(e.as_ref(), query_lower.as_deref())
                        })
                        .nth(filtered_idx)
                        .map(|e| e.seq)
                };
                if let Some(seq) = target_seq
                    && !self.inspector.devtools().console_is_seq_selected(seq)
                {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::SelectConsoleLine { seq, extend: false },
                        viewport,
                    );
                }
                let has_selection = self.inspector.devtools().console_has_selection();
                self.inspector.devtools_mut().open_console_context_menu(
                    target_seq,
                    pos,
                    has_selection,
                );
                self.sync_devtools_overlay_session();
                self.mark_devtools_paint()
            }
            Some(
                unbound_devtools::DevToolsHitTarget::FrameEventRow(event_id)
                | unbound_devtools::DevToolsHitTarget::FrameEventToggle(event_id),
            ) => {
                if let Some(cap) = self
                    .inspector
                    .devtools()
                    .frame
                    .selected_capture_id
                    .and_then(|cid| self.render_captures.peek(cid))
                    .map(|s| s.result.capture.clone())
                {
                    let dt = self.inspector.devtools_mut();
                    dt.frame.selected_event_id = Some(event_id);
                    dt.open_frame_event_context_menu(&cap, event_id, pos);
                    self.sync_devtools_overlay_session();
                    return self.mark_devtools_paint();
                }
                DirtyFlags::NONE
            }
            Some(
                unbound_devtools::DevToolsHitTarget::VramRow(idx)
                | unbound_devtools::DevToolsHitTarget::VramRowToggle(idx),
            ) => self.open_vram_row_context_menu_at(idx, pos, viewport),
            Some(
                unbound_devtools::DevToolsHitTarget::VramPreviewCanvas
                | unbound_devtools::DevToolsHitTarget::VramSubItemOverlay(_),
            ) => self.open_vram_preview_context_menu_at(pos),
            Some(
                unbound_devtools::DevToolsHitTarget::VramPropertiesArea
                | unbound_devtools::DevToolsHitTarget::VramPropsCopySummaryButton,
            ) => self.open_vram_props_context_menu_at(pos),
            _ => match self.inspector.devtools().active_panel {
                unbound_devtools::DevToolsPanel::Performance => {
                    let is_recording = self.performance.is_recording();
                    let has_jump_element = self.perf_selected_primitive_node_key().is_some();
                    self.inspector.devtools_mut().open_performance_context_menu(
                        pos,
                        is_recording,
                        has_jump_element,
                    );
                    self.sync_devtools_overlay_session();
                    self.mark_devtools_paint()
                }
                unbound_devtools::DevToolsPanel::Console => {
                    let has_selection = self.inspector.devtools().console_has_selection();
                    let focus_seq = self.inspector.devtools().console_selection_focus_seq;
                    self.inspector.devtools_mut().open_console_context_menu(
                        focus_seq,
                        pos,
                        has_selection,
                    );
                    self.sync_devtools_overlay_session();
                    self.mark_devtools_paint()
                }
                _ => DirtyFlags::NONE,
            },
        }
    }

    /// 执行 DevTools 独立右键菜单语义动作（写入剪贴板、子树展开/折叠、选中父节点、隐显覆写、切盒模型或填过滤词）。
    pub(crate) fn execute_devtools_context_action(
        &mut self,
        action: unbound_devtools::DevToolsContextAction,
    ) {
        let viewport = self.full_viewport;
        let target = self.inspector.devtools().context_menu.target;
        match target {
            Some(unbound_devtools::DevToolsContextTarget::TreeNode { node_idx }) => {
                let Some(snapshot) = self.inspector.last_snapshot().cloned() else {
                    return;
                };
                let Some(node) = snapshot.nodes.get(node_idx) else {
                    return;
                };
                match action {
                    unbound_devtools::DevToolsContextAction::CopyDisplayName => {
                        let text = node
                            .display_name
                            .clone()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| {
                                if !node.label.trim().is_empty() {
                                    node.label.clone()
                                } else {
                                    node.tag.clone()
                                }
                            });
                        self.ctx.clipboard_set(&text);
                        self.inspector.devtools_mut().trigger_copy_feedback();
                    }
                    unbound_devtools::DevToolsContextAction::CopySemanticId => {
                        if let Some(sem) =
                            node.semantic_id.as_deref().filter(|s| !s.trim().is_empty())
                        {
                            self.ctx.clipboard_set(sem);
                            self.inspector.devtools_mut().trigger_copy_feedback();
                        }
                    }
                    unbound_devtools::DevToolsContextAction::CopyTreePath => {
                        if !node.tree_path.trim().is_empty() {
                            self.ctx.clipboard_set(&node.tree_path);
                            self.inspector.devtools_mut().trigger_copy_feedback();
                        }
                    }
                    unbound_devtools::DevToolsContextAction::CopyNodeKey => {
                        let text = format!("{:#x}", node.key);
                        self.ctx.clipboard_set(&text);
                        self.inspector.devtools_mut().trigger_copy_feedback();
                    }
                    unbound_devtools::DevToolsContextAction::CopySourceLocation => {
                        let loc = snapshot
                            .selected
                            .as_ref()
                            .filter(|d| d.key == node.key && !d.source_loc.trim().is_empty())
                            .map(|d| d.source_loc.clone())
                            .or_else(|| self.inspector.node_source_loc(&self.world, node.key));
                        if let Some(loc) = loc {
                            self.ctx.clipboard_set(&loc);
                            let dt = self.inspector.devtools_mut();
                            dt.last_copied_source = Some(loc);
                            dt.trigger_copy_feedback();
                        }
                    }
                    unbound_devtools::DevToolsContextAction::CopyNodeSummary => {
                        let summary = snapshot
                            .selected
                            .as_ref()
                            .filter(|d| d.key == node.key)
                            .map(unbound_devtools::format_diagnostic_summary)
                            .unwrap_or_else(|| {
                                format!("{}#{:#x} ({})", node.tag, node.key, node.tree_path)
                            });
                        self.ctx.clipboard_set(&summary);
                        let dt = self.inspector.devtools_mut();
                        dt.last_copied_summary = Some(summary);
                        dt.trigger_copy_feedback();
                    }
                    unbound_devtools::DevToolsContextAction::CopyNodeScreenshot => {
                        self.trigger_devtools_node_screenshot(
                            Some(node.key),
                            format!("{:#x}", node.key),
                            viewport,
                        );
                    }
                    unbound_devtools::DevToolsContextAction::ExpandRecursively => {
                        let _ = self
                            .inspector
                            .devtools_mut()
                            .expand_recursively(&snapshot, node_idx);
                    }
                    unbound_devtools::DevToolsContextAction::CollapseChildren => {
                        let _ = self
                            .inspector
                            .devtools_mut()
                            .collapse_children(&snapshot, node_idx);
                    }
                    unbound_devtools::DevToolsContextAction::SelectParent => {
                        let _ = self
                            .inspector
                            .devtools_mut()
                            .select_parent(&snapshot, node_idx);
                    }
                    unbound_devtools::DevToolsContextAction::ToggleHideElement => {
                        let _ = self.handle_devtools_action(
                            unbound_devtools::DevToolsAction::ToggleHideNode(node.key),
                            viewport,
                        );
                    }
                    unbound_devtools::DevToolsContextAction::ToggleBoxModel => {
                        let _ = self.handle_devtools_action(
                            unbound_devtools::DevToolsAction::ToggleBoxModel,
                            viewport,
                        );
                    }
                    unbound_devtools::DevToolsContextAction::ToggleExplodedView => {
                        let _ = self.handle_devtools_action(
                            unbound_devtools::DevToolsAction::ToggleExplodedView,
                            viewport,
                        );
                    }
                    unbound_devtools::DevToolsContextAction::FilterByTag
                        if !node.tag.trim().is_empty() =>
                    {
                        let _ = self.handle_devtools_action(
                            unbound_devtools::DevToolsAction::SetSearchQuery(node.tag.clone()),
                            viewport,
                        );
                        let _ = self.handle_devtools_action(
                            unbound_devtools::DevToolsAction::FocusSearch(true),
                            viewport,
                        );
                    }
                    unbound_devtools::DevToolsContextAction::LocateInFrame => {
                        let _ = self.handle_devtools_action(
                            unbound_devtools::DevToolsAction::LocateNodeInFrame(node.key),
                            viewport,
                        );
                    }
                    unbound_devtools::DevToolsContextAction::TreeAction(tree_act) => {
                        let _ = self
                            .inspector
                            .devtools_mut()
                            .apply_elements_tree_context_action(&snapshot, node_idx, tree_act);
                    }
                    _ => {}
                }
            }
            Some(unbound_devtools::DevToolsContextTarget::DetailSpan { span_id }) => {
                let maybe_span = self
                    .inspector
                    .devtools()
                    .selectable_spans
                    .iter()
                    .find(|s| s.id == span_id)
                    .cloned();
                match action {
                    unbound_devtools::DevToolsContextAction::CopySelection => {
                        if let Some(text) = self.inspector.devtools().selected_text() {
                            self.ctx.clipboard_set(&text);
                            self.inspector.devtools_mut().trigger_copy_feedback();
                        }
                    }
                    unbound_devtools::DevToolsContextAction::CopyValue => {
                        if let Some(span) = maybe_span {
                            let text = span.value_text.unwrap_or(span.text);
                            if !text.is_empty() {
                                self.ctx.clipboard_set(&text);
                                self.inspector.devtools_mut().trigger_copy_feedback();
                            }
                        }
                    }
                    unbound_devtools::DevToolsContextAction::CopyProperty => {
                        if let Some(span) = maybe_span {
                            if let Some(key_lbl) = span.key_label {
                                let val = span.value_text.unwrap_or(span.text);
                                let text = format!("{key_lbl}: {val}");
                                self.ctx.clipboard_set(&text);
                                self.inspector.devtools_mut().trigger_copy_feedback();
                            }
                        }
                    }
                    unbound_devtools::DevToolsContextAction::CopyTabSummary => {
                        if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                            let summary = self.inspector.devtools().format_tab_summary(&snapshot);
                            if !summary.is_empty() {
                                self.ctx.clipboard_set(&summary);
                                self.inspector.devtools_mut().trigger_copy_feedback();
                            }
                        }
                    }
                    _ => {}
                }
            }
            Some(unbound_devtools::DevToolsContextTarget::PerformanceWorkspace) => match action {
                unbound_devtools::DevToolsContextAction::PerfToggleRecording => {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::TogglePerfRecording,
                        viewport,
                    );
                }
                unbound_devtools::DevToolsContextAction::PerfCaptureFrame => {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::TriggerFrameCapture,
                        viewport,
                    );
                }
                unbound_devtools::DevToolsContextAction::PerfRefreshVram => {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::RefreshTlsfTopology,
                        viewport,
                    );
                }
                unbound_devtools::DevToolsContextAction::PerfOpenVramInspector => {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::OpenVramInspector {
                            focus_category: None,
                            focus_resource_id: None,
                        },
                        viewport,
                    );
                }
                unbound_devtools::DevToolsContextAction::PerfJumpToElement => {
                    if let Some(node_key) = self.perf_selected_primitive_node_key() {
                        let _ = self.handle_devtools_action(
                            unbound_devtools::DevToolsAction::JumpToElementByKey(node_key),
                            viewport,
                        );
                    }
                }
                _ => {}
            },
            Some(unbound_devtools::DevToolsContextTarget::ConsoleLog { seq }) => match action {
                unbound_devtools::DevToolsContextAction::ConsoleCopySelected => {
                    if !self.inspector.devtools().console_has_selection()
                        && let Some(seq) = seq
                    {
                        let _ = self.handle_devtools_action(
                            unbound_devtools::DevToolsAction::SelectConsoleLine {
                                seq,
                                extend: false,
                            },
                            viewport,
                        );
                    }
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::CopyConsoleSelection,
                        viewport,
                    );
                }
                unbound_devtools::DevToolsContextAction::ConsoleCopyAll => {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::CopyConsoleAll,
                        viewport,
                    );
                }
                unbound_devtools::DevToolsContextAction::ConsoleClear => {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::ClearConsole,
                        viewport,
                    );
                }
                unbound_devtools::DevToolsContextAction::ConsoleToggleFollowTail => {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::ToggleConsoleFollowTail,
                        viewport,
                    );
                }
                unbound_devtools::DevToolsContextAction::ConsoleToggleWrap => {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::ToggleConsoleWrap,
                        viewport,
                    );
                }
                unbound_devtools::DevToolsContextAction::ConsoleToggleTimestamps => {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::ToggleConsoleTimestamps,
                        viewport,
                    );
                }
                _ => {}
            },
            Some(unbound_devtools::DevToolsContextTarget::FrameEvent { event_id }) => {
                if let Some(cap) = self
                    .inspector
                    .devtools()
                    .frame
                    .selected_capture_id
                    .and_then(|cid| self.render_captures.peek(cid))
                    .map(|s| s.result.capture.clone())
                {
                    match action {
                        unbound_devtools::DevToolsContextAction::TreeAction(tree_act) => {
                            let _ = self
                                .inspector
                                .devtools_mut()
                                .apply_frame_tree_context_action(&cap, event_id, tree_act);
                        }
                        unbound_devtools::DevToolsContextAction::FrameCopyEventName => {
                            if let Some(ev) = cap.events.iter().find(|e| e.event_id == event_id) {
                                self.ctx.clipboard_set(&ev.name);
                                self.inspector.devtools_mut().trigger_copy_feedback();
                            }
                        }
                        unbound_devtools::DevToolsContextAction::FrameCopyEventSummary => {
                            if let Some(ev) = cap.events.iter().find(|e| e.event_id == event_id) {
                                let ms = ev
                                    .gpu_ms
                                    .map_or_else(|| "N/A".to_owned(), |v| format!("{v:.2}ms"));
                                let summary = format!("#{} {} ({ms})", ev.event_id, ev.name);
                                self.ctx.clipboard_set(&summary);
                                self.inspector.devtools_mut().trigger_copy_feedback();
                            }
                        }
                        _ => {}
                    }
                }
            }
            Some(unbound_devtools::DevToolsContextTarget::VramRow { kind, .. }) => {
                if let unbound_devtools::DevToolsContextAction::TreeAction(tree_act) = action {
                    if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                        let _ = self
                            .inspector
                            .devtools_mut()
                            .apply_vram_tree_context_action(&snapshot, kind, tree_act);
                    }
                } else {
                    self.execute_vram_context_action(action, Some(kind), viewport);
                }
            }
            Some(
                unbound_devtools::DevToolsContextTarget::VramPreviewCanvas
                | unbound_devtools::DevToolsContextTarget::VramPropertiesCard,
            ) => {
                self.execute_vram_context_action(action, None, viewport);
            }
            Some(unbound_devtools::DevToolsContextTarget::Viewport { node_key }) => match action {
                unbound_devtools::DevToolsContextAction::InspectElement => {
                    if let Some(target_key) = node_key {
                        self.inspector.devtools_mut().active_panel =
                            unbound_devtools::DevToolsPanel::Elements;
                        self.inspector.select_node_and_expand(target_key, viewport);
                    }
                }
                unbound_devtools::DevToolsContextAction::CopyNodeScreenshot => {
                    self.trigger_devtools_node_screenshot(
                        node_key,
                        "No inspected node under cursor".to_owned(),
                        viewport,
                    );
                }
                unbound_devtools::DevToolsContextAction::LocateInFrame => {
                    if let Some(target_key) = node_key {
                        self.inspector.select_node_and_expand(target_key, viewport);
                    }
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::SelectPanel(
                            unbound_devtools::DevToolsPanel::Frame,
                        ),
                        viewport,
                    );
                }
                unbound_devtools::DevToolsContextAction::ToggleExplodedView => {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::ToggleExplodedView,
                        viewport,
                    );
                }
                _ => {}
            },
            None => {}
        }
    }

    /// 处理 DevTools 配对 `pointer_up` 吞噬与拖拽结束。
    ///
    /// 注意：先检查 `pick_swallow_next_up` 与 `panel_swallow_next_up`（不依赖 `enabled()`），
    /// 确保点击关闭按钮后松手也不会穿透触发下方应用按钮。
    pub(super) fn handle_devtools_pointer_up(
        &mut self,
        pos: Vec2,
        button: PointerButton,
    ) -> Option<DirtyFlags> {
        let host_pos = self.to_host_pointer(pos);
        if self.inspector.take_pick_swallow_next_up(button) {
            self.ctx.pointer = host_pos;
            return Some(DirtyFlags::NONE);
        }
        if self.vram_pan_button.is_none_or(|b| b == button)
            && self.vram_pan_last_pos.take().is_some()
        {
            self.vram_pan_button = None;
            self.ctx.pointer = host_pos;
            let _ = self.inspector.take_panel_swallow_next_up(button);
            return Some(self.mark_devtools_paint());
        }
        if self.inspector.enabled()
            && button == PointerButton::Left
            && (self.inspector.devtools().resizing
                || self.inspector.is_dragging_splitter()
                || self.inspector.is_dragging_scrollbar()
                || self.inspector.is_dragging_frame_control())
        {
            self.ctx.pointer = host_pos;
            self.inspector.cancel_drags();
            self.inspector.devtools_mut().clear_splitter_drags();
            let _ = self.inspector.take_panel_swallow_next_up(button);
            return Some(self.mark_devtools_paint());
        }
        if self.inspector.enabled()
            && button == PointerButton::Left
            && self
                .inspector
                .devtools()
                .text_selection
                .is_some_and(|sel| sel.dragging)
        {
            self.ctx.pointer = host_pos;
            if let Some(sel) = self.inspector.devtools_mut().text_selection.as_mut() {
                sel.dragging = false;
            }
            let _ = self.inspector.take_panel_swallow_next_up(button);
            return Some(self.mark_devtools_paint());
        }
        if self.inspector.take_panel_swallow_next_up(button) {
            self.ctx.pointer = host_pos;
            return Some(DirtyFlags::NONE);
        }
        if self.is_inspect_intercept_active() {
            self.ctx.pointer = host_pos;
            return Some(DirtyFlags::NONE);
        }
        None
    }

    /// 处理 DevTools 面板内的滚轮滚动（树区与详情区独立滚动并严格消费，零穿透）。
    pub(super) fn handle_devtools_wheel(&mut self, pos: Vec2, delta: Vec2) -> Option<DirtyFlags> {
        if !self.inspector.enabled() {
            return None;
        }
        if self.inspector.devtools().dock.is_docked() {
            let layout = self.devtools_layout();
            if let Some(flags) = self.apply_devtools_wheel_with_layout(pos, delta, layout) {
                return Some(flags);
            }
        }
        // 审查拦截锁激活期间，视口内滚轮事件严格由 DevTools 吸收，零穿透至宿主。
        if self.is_inspect_intercept_active() {
            return Some(DirtyFlags::NONE);
        }
        None
    }

    /// 基于指定面板布局与缓存 `scroll_areas` 执行统一 6 区滚轮滚动（停靠与独立窗口复用）。
    fn apply_devtools_wheel_with_layout(
        &mut self,
        pos: Vec2,
        delta: Vec2,
        layout: unbound_devtools::DevToolsPanelLayout,
    ) -> Option<DirtyFlags> {
        let tree_content_height = self.inspector.last_tree_content_height();
        let detail_content_height = self.inspector.last_detail_content_height();
        let scroll_areas = self.inspector.last_scroll_areas().to_vec();
        if !apply_devtools_wheel_to_state_with_areas(
            self.inspector.devtools_mut(),
            pos,
            delta,
            layout,
            tree_content_height,
            detail_content_height,
            &scroll_areas,
        ) {
            return None;
        }
        Some(self.mark_devtools_paint())
    }

    /// 处理 DevTools 6 个可滚动区域的原生滚动条滑块按下或轨道翻页点击（停靠与独立窗口复用）。
    fn try_handle_devtools_scrollbar_down(&mut self, raw_key: u64, pos: Vec2) -> bool {
        let Some((owner_key, axis, is_thumb)) =
            unbound_devtools::decode_devtools_scrollbar_key(raw_key)
        else {
            return false;
        };
        let Some(area) = self
            .inspector
            .last_scroll_areas()
            .iter()
            .find(|a| a.id == owner_key)
            .cloned()
        else {
            return false;
        };
        let desc = area.to_scroll_view_desc();
        let is_horizontal = axis == unbound_widgets::scroll::ScrollbarAxis::Horizontal;
        if is_horizontal {
            let max_scroll_x = desc.max_offset().x;
            if max_scroll_x <= 0.0 {
                return true;
            }
            let cur_x = self
                .inspector
                .devtools()
                .tree_scroll_offset_xy(owner_key)
                .unwrap_or(Vec2::ZERO)
                .x
                .clamp(0.0, max_scroll_x);
            let thumb = desc.thumb_rect(Vec2::new(cur_x, 0.0), true);
            if is_thumb {
                let grab_offset = (pos.x - thumb.origin.x).clamp(0.0, thumb.width());
                self.inspector
                    .set_scrollbar_drag(Some(crate::inspector::DevToolsScrollbarDrag {
                        owner_key,
                        axis,
                        area,
                        grab_offset,
                        thumb_len: thumb.width(),
                    }));
                return true;
            }
            let page = (area.viewport.size.x * 0.9).max(24.0);
            let step_x = if pos.x < thumb.origin.x {
                -page
            } else if pos.x > thumb.max().x {
                page
            } else {
                0.0
            };
            if step_x != 0.0 {
                let next_x = (cur_x + step_x).clamp(0.0, max_scroll_x);
                let _ = self.inspector.devtools_mut().set_tree_scroll_offset_x(
                    owner_key,
                    next_x,
                    max_scroll_x,
                );
            }
            return true;
        }
        let max_scroll = desc.max_offset().y;
        if max_scroll <= 0.0 {
            return true;
        }
        let cur_y = devtools_scroll_offset_y(self.inspector.devtools(), owner_key, max_scroll)
            .unwrap_or(0.0);
        let thumb = desc.thumb_rect(Vec2::new(0.0, cur_y), false);
        if is_thumb {
            let grab_offset = (pos.y - thumb.origin.y).clamp(0.0, thumb.height());
            self.inspector
                .set_scrollbar_drag(Some(crate::inspector::DevToolsScrollbarDrag {
                    owner_key,
                    axis,
                    area,
                    grab_offset,
                    thumb_len: thumb.height(),
                }));
            return true;
        }
        let page = (area.viewport.size.y * 0.9).max(24.0);
        let step_y = if pos.y < thumb.origin.y {
            -page
        } else if pos.y > thumb.max().y {
            page
        } else {
            0.0
        };
        if step_y != 0.0 {
            let next_y = (cur_y + step_y).clamp(0.0, max_scroll);
            let _ = set_devtools_scroll_offset_y(
                self.inspector.devtools_mut(),
                owner_key,
                next_y,
                max_scroll,
                Some(step_y),
            );
        }
        true
    }

    /// 推进正在拖拽的 DevTools 原生滚动条滑块位置（垂直与水平滚动条共用，停靠与独立窗口复用）。
    fn update_devtools_scrollbar_drag(&mut self, pos: Vec2) -> bool {
        let Some(drag) = self.inspector.scrollbar_drag().cloned() else {
            return false;
        };
        let desc = drag.area.to_scroll_view_desc();
        if drag.axis == unbound_widgets::scroll::ScrollbarAxis::Horizontal {
            let track = desc.track_rect(true);
            let travel = (track.width() - drag.thumb_len).max(0.0);
            let max_scroll_x = desc.max_offset().x;
            let next_x = if travel > 0.0 && max_scroll_x > 0.0 {
                let thumb_left = (pos.x - drag.grab_offset - track.origin.x).clamp(0.0, travel);
                (thumb_left / travel * max_scroll_x).clamp(0.0, max_scroll_x)
            } else {
                0.0
            };
            return self.inspector.devtools_mut().set_tree_scroll_offset_x(
                drag.owner_key,
                next_x,
                max_scroll_x,
            );
        }
        let track = desc.track_rect(false);
        let travel = (track.height() - drag.thumb_len).max(0.0);
        let max_scroll = desc.max_offset().y;
        let next_y = if travel > 0.0 && max_scroll > 0.0 {
            let thumb_top = (pos.y - drag.grab_offset - track.origin.y).clamp(0.0, travel);
            (thumb_top / travel * max_scroll).clamp(0.0, max_scroll)
        } else {
            0.0
        };
        set_devtools_scroll_offset_y(
            self.inspector.devtools_mut(),
            drag.owner_key,
            next_y,
            max_scroll,
            None,
        )
    }

    /// 处理 DevTools 搜索框与样式过滤框聚焦期间的文本输入隔离（严防泄漏给主应用 `FocusManager` 或输入框）。
    pub(super) fn handle_devtools_text(&mut self, text: &str) -> Option<DirtyFlags> {
        if self.inspector.enabled()
            && self.devtools_focus_target()
                == Some(unbound_devtools::DEVTOOLS_FRAME_SEARCH_FOCUS_ID)
        {
            let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
            if filtered.is_empty() {
                return Some(DirtyFlags::NONE);
            }
            let dt = self.inspector.devtools_mut();
            dt.frame.search_query.push_str(&filtered);
            dt.frame.events_scroll.set_offset_unclamped(Vec2::ZERO);
            return Some(self.mark_devtools_paint());
        }
        self.apply_devtools_text_insert(text)
    }

    /// 在独立 DevTools 窗口中以全窗 `devtools_viewport` 发射面板完整渲染数据包，
    /// 并将面板交互热区注册至独立的 `devtools_undocked_router`。
    pub fn render_undocked_devtools_frame(
        &mut self,
        devtools_viewport: Vec2,
        scale: f32,
        text_engine: &mut TextEngine,
        glyph_cache: &mut GlyphCache,
    ) -> DevToolsUndockedFrame {
        let mut icon_atlas = unbound_icons::IconAtlas::new();
        self.render_undocked_devtools_frame_with_icons(
            devtools_viewport,
            scale,
            text_engine,
            glyph_cache,
            &mut icon_atlas,
        )
    }

    /// 在独立 DevTools 窗口中以指定逻辑视口与专属 [`unbound_icons::IconAtlas`] 发射完整渲染帧数据包。
    pub fn render_undocked_devtools_frame_with_icons(
        &mut self,
        devtools_viewport: Vec2,
        scale: f32,
        text_engine: &mut TextEngine,
        glyph_cache: &mut GlyphCache,
        icon_atlas: &mut unbound_icons::IconAtlas,
    ) -> DevToolsUndockedFrame {
        if !self.inspector.enabled() {
            self.devtools_undocked_router.set_regions(Vec::new());
            return DevToolsUndockedFrame::default();
        }
        if devtools_viewport.x > 1.0 && devtools_viewport.y > 1.0 {
            self.devtools_undocked_viewport = Some(devtools_viewport);
        }
        let safe_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let mut snapshot = self.inspector.last_snapshot().cloned().unwrap_or_default();
        snapshot.viewport = devtools_viewport;
        let console_store = crate::console_capture::ConsoleLogStore::global();
        let console_active =
            self.inspector.devtools().active_panel == unbound_devtools::DevToolsPanel::Console;
        if console_active {
            self.inspector.devtools_mut().console_last_seen_seq = console_store.latest_seq();
            snapshot.console_entries = console_store.snapshot_entries();
        }
        snapshot.console_stats =
            console_store.stats(self.inspector.devtools().console_last_seen_seq);
        self.populate_frame_snapshot(&mut snapshot);

        self.inspector
            .devtools_mut()
            .sync_default_roots(&snapshot.nodes);
        self.inspector.devtools_mut().sync_search_matches(&snapshot);

        self.sync_devtools_focus_mirrors();
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: text_engine,
            cache: glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale: safe_scale,
            caret_blink_visible: true,
        };
        self.inspector
            .devtools_mut()
            .prepare_trees_for_frame(&snapshot);
        let mut panel_out = unbound_devtools::emit_devtools_panel_with_text_ctx(
            &snapshot,
            self.inspector.devtools(),
            &mut text_ctx,
            self.ctx.surface_context().with_supports_backdrop(false),
        );
        let mut panel_transforms = vec![unbound_gpu::GpuTransform::IDENTITY];
        crate::resolve_widget_output_icons(
            &mut panel_out.output,
            icon_atlas,
            &mut text_ctx,
            &mut panel_transforms,
            None,
            safe_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );

        let mut primitives = Vec::with_capacity(panel_out.output.primitives.len() + 2);
        let mut payloads = Vec::with_capacity(panel_out.output.payloads.len());
        let mut clips = Vec::new();
        let mut inspector_params = Vec::with_capacity(panel_out.output.inspector_params.len());
        let mut undocked_regions = Vec::new();
        self.devtools_undocked_focus_tree.clear();
        let merged = merge_devtools_panel_output(
            panel_out,
            &mut primitives,
            &mut payloads,
            &mut clips,
            &mut undocked_regions,
            &mut inspector_params,
            &mut self.devtools_undocked_focus_tree,
            &mut self.devtools_undocked_focus,
        );
        attach_frame_preview_inspector_params(
            self.inspector.devtools(),
            &merged.preview_slots,
            &merged.preview_primitive_indices,
            &primitives,
            &mut payloads,
            &mut inspector_params,
        );
        self.sync_undocked_devtools_semantics(&undocked_regions, &merged.sub_a11y);
        self.devtools_undocked_focused_rect = merged.focused_rect;
        self.sync_devtools_focus_mirrors();
        self.devtools_undocked_router.set_regions(undocked_regions);

        self.inspector.set_last_frame_state(
            snapshot,
            merged.layout,
            merged.tree_content_height,
            merged.detail_content_height,
        );
        self.inspector.set_last_frame_metrics(
            merged.frame_layout,
            merged.frame_events_content_height,
            merged.frame_inspector_content_height,
        );
        self.inspector.set_last_scroll_areas(merged.scroll_areas);
        self.inspector.sync_emitted_panel_state(
            merged.selectable_spans,
            merged.context_menu_rect,
            merged.context_menu_item_rects,
            merged.context_submenu_rect,
            merged.context_submenu_item_rects,
        );
        self.inspector.devtools_mut().decay_copy_feedback_on_frame();

        let glyph_updates = glyph_cache.take_updates();
        let uploaded_glyphs = !glyph_updates.is_empty();
        let mut atlas_uploads: Vec<AtlasUpload> = glyph_updates
            .into_iter()
            .map(|update| {
                let kind = match update.target {
                    unbound_text::AtlasTarget::Coverage => unbound_gpu::atlas::AtlasKind::R8,
                    unbound_text::AtlasTarget::Color => unbound_gpu::atlas::AtlasKind::Rgba8,
                };
                AtlasUpload {
                    kind,
                    layer: update.layer,
                    x: update.x,
                    y: update.y,
                    width: update.width,
                    height: update.height,
                    data: update.data,
                }
            })
            .collect();
        if glyph_cache.note_upload_and_maybe_trim_cpu_raster(
            uploaded_glyphs,
            unbound_text::GlyphCache::DEFAULT_CPU_RASTER_IDLE_TRIM_FRAMES,
        ) {
            let _ = text_engine.shrink_cache_idle();
        }
        for upload in icon_atlas.take_pending_uploads() {
            let kind = match upload.format {
                unbound_icons::IconAtlasFormat::R8 => unbound_gpu::atlas::AtlasKind::R8,
                unbound_icons::IconAtlasFormat::Rgba8 => unbound_gpu::atlas::AtlasKind::Rgba8,
            };
            atlas_uploads.push(AtlasUpload {
                kind,
                layer: upload.layer,
                x: upload.x,
                y: upload.y,
                width: upload.width,
                height: upload.height,
                data: upload.data,
            });
        }
        DevToolsUndockedFrame {
            primitives,
            payloads,
            clips,
            atlas_uploads,
            vram_preview_binding: merged.vram_preview_binding,
            vram_preview_primitive_index: merged.vram_preview_primitive_index,
            inspector_params,
            preview_slots: merged.preview_slots,
            preview_primitive_indices: merged.preview_primitive_indices,
        }
    }

    /// 在独立 DevTools 窗口中以全窗 `devtools_viewport` 发射面板图元并将面板热区注册至独立路由器。
    /// 将独立 DevTools 窗口当前帧的交互热区与焦点态增量同步至 `devtools_undocked_semantics`。
    fn sync_undocked_devtools_semantics(
        &mut self,
        regions: &[unbound_input::HitRegion],
        sub_a11y: &[(u64, unbound_a11y::A11yNode)],
    ) {
        self.devtools_undocked_semantics.begin_frame(ROOT);
        if self.devtools_undocked_semantics.get(ROOT).is_none() {
            self.devtools_undocked_semantics.upsert(
                ROOT,
                unbound_a11y::A11yNode::new(Role::Window, String::new(), Rect::ZERO),
            );
        }
        let mut children = Vec::new();
        let mut seen = FxHashSet::default();
        for region in regions {
            let key = region.node;
            if key == 0 || key == ROOT || !seen.insert(key) {
                continue;
            }
            if let Some((_, emitted)) = sub_a11y.iter().rev().find(|(k, _)| *k == key) {
                let mut node = emitted.clone();
                node.bounds = region.bounds;
                node.focusable = true;
                node.actions.insert(A11yAction::Focus);
                self.devtools_undocked_semantics.upsert(key, node);
                children.push(key);
                continue;
            }
            let Some(decoded) = unbound_devtools::decode_devtools_key(key) else {
                continue;
            };
            let mut base_actions = A11yActions::single(A11yAction::Focus);
            base_actions.insert(A11yAction::Click);
            let label = self.describe_devtools_hit_target_label(decoded);
            let (role, focusable, actions) = match decoded {
                unbound_devtools::DevToolsHitTarget::SearchBox
                | unbound_devtools::DevToolsHitTarget::StyleFilterBox
                | unbound_devtools::DevToolsHitTarget::ConsoleSearchBox
                | unbound_devtools::DevToolsHitTarget::VramSearchBox
                | unbound_devtools::DevToolsHitTarget::FrameSearchBox => {
                    let mut text_actions = base_actions;
                    text_actions.insert(A11yAction::SetValue);
                    (Role::TextInput, true, text_actions)
                }
                unbound_devtools::DevToolsHitTarget::Tab(_)
                | unbound_devtools::DevToolsHitTarget::PerfSubViewTab(_)
                | unbound_devtools::DevToolsHitTarget::FrameInspectorTabButton(_)
                | unbound_devtools::DevToolsHitTarget::FrameNarrowTabButton(_) => {
                    (Role::Tab, true, base_actions)
                }
                unbound_devtools::DevToolsHitTarget::VramRow(_)
                | unbound_devtools::DevToolsHitTarget::FrameEventRow(_) => {
                    (Role::TreeItem, true, base_actions)
                }
                unbound_devtools::DevToolsHitTarget::ResizeHandle
                | unbound_devtools::DevToolsHitTarget::SplitterHandle
                | unbound_devtools::DevToolsHitTarget::FrameLeftSplitter
                | unbound_devtools::DevToolsHitTarget::FrameRightSplitter => {
                    let mut split_actions = base_actions;
                    split_actions.insert(A11yAction::Increment);
                    split_actions.insert(A11yAction::Decrement);
                    (Role::Splitter, true, split_actions)
                }
                unbound_devtools::DevToolsHitTarget::Panel => {
                    (Role::GenericContainer, false, A11yActions::NONE)
                }
                _ => (Role::Button, true, base_actions),
            };
            let mut node = unbound_a11y::A11yNode::new(role, label, region.bounds);
            node.focusable = focusable;
            node.actions = actions;
            self.devtools_undocked_semantics.upsert(key, node);
            children.push(key);
        }
        self.devtools_undocked_semantics
            .set_children(ROOT, &children);
        let focused = self.devtools_undocked_focus.focused().map(FocusId::raw);
        let active = self.devtools_undocked_focus.window_active();
        self.devtools_undocked_semantics.sync_focus(focused, active);
        self.devtools_undocked_semantics.end_frame();
    }

    /// 按 `frozen_scene.external_resources[idx]` 的 Bindless 槽位与语义标签路由至对应 VRAM 分类及资源 ID。
    pub(crate) fn resolve_frame_external_vram_target(
        &self,
        idx: usize,
    ) -> (Option<unbound_gpu::VramCategory>, Option<u64>) {
        let ext = self
            .inspector
            .last_snapshot()
            .and_then(|s| s.active_frame_capture.as_ref())
            .and_then(|cap| cap.frozen_scene.as_ref())
            .and_then(|scene| scene.external_resources.get(idx));
        let Some(ext) = ext else {
            return (None, None);
        };
        if let Some(inv) = self.inspector.vram_inventory() {
            if let Some(res) = inv
                .resources
                .iter()
                .find(|r| r.bindless_slot == Some(ext.slot))
                .or_else(|| {
                    inv.resources.iter().find(|r| {
                        !ext.label.is_empty()
                            && r.debug_label.as_deref() == Some(ext.label.as_str())
                    })
                })
            {
                return (Some(res.category), Some(res.id));
            }
        }
        let focus_cat = infer_vram_category_from_label(&ext.label);
        let focus_res = self.inspector.vram_inventory().and_then(|inv| {
            inv.resources
                .iter()
                .find(|r| r.category == focus_cat)
                .map(|r| r.id)
        });
        (Some(focus_cat), focus_res)
    }

    /// 为独立 DevTools 窗口的无障碍树生成本地化/可读标签，严禁直接暴露调试枚举名。
    #[must_use]
    pub(crate) fn describe_devtools_hit_target_label(
        &self,
        target: unbound_devtools::DevToolsHitTarget,
    ) -> String {
        let strings =
            unbound_devtools::DevToolsStrings::for_locale(self.inspector.devtools().locale);
        match target {
            unbound_devtools::DevToolsHitTarget::Panel => "DevTools Panel".to_owned(),
            unbound_devtools::DevToolsHitTarget::Tab(tab) => match tab {
                unbound_devtools::DevToolsTab::StylesAndLayout => strings.tab_styles.to_owned(),
                unbound_devtools::DevToolsTab::A11y => strings.tab_a11y.to_owned(),
                unbound_devtools::DevToolsTab::EventsAndHealth => strings.tab_events.to_owned(),
            },
            unbound_devtools::DevToolsHitTarget::PanelTab(panel) => match panel {
                unbound_devtools::DevToolsPanel::Elements => strings.panel_elements.to_owned(),
                unbound_devtools::DevToolsPanel::Console => strings.panel_console.to_owned(),
                unbound_devtools::DevToolsPanel::Performance => {
                    strings.panel_performance.to_owned()
                }
                unbound_devtools::DevToolsPanel::Frame => strings.panel_frame.to_owned(),
                unbound_devtools::DevToolsPanel::Vram => strings.panel_vram.to_owned(),
            },
            unbound_devtools::DevToolsHitTarget::PanelTabsStrip => "DevTools Panels".to_owned(),
            unbound_devtools::DevToolsHitTarget::PanelTabClose(panel) => {
                let name = match panel {
                    unbound_devtools::DevToolsPanel::Elements => strings.panel_elements,
                    unbound_devtools::DevToolsPanel::Console => strings.panel_console,
                    unbound_devtools::DevToolsPanel::Performance => strings.panel_performance,
                    unbound_devtools::DevToolsPanel::Frame => strings.panel_frame,
                    unbound_devtools::DevToolsPanel::Vram => strings.panel_vram,
                };
                format!("{} {name}", strings.tooltip_panel_close)
            }
            unbound_devtools::DevToolsHitTarget::PanelAddButton => {
                strings.tooltip_panel_add.to_owned()
            }
            unbound_devtools::DevToolsHitTarget::PanelAddMenu => {
                strings.tooltip_panel_add.to_owned()
            }
            unbound_devtools::DevToolsHitTarget::PanelAddMenuItem(panel) => match panel {
                unbound_devtools::DevToolsPanel::Elements => strings.panel_elements.to_owned(),
                unbound_devtools::DevToolsPanel::Console => strings.panel_console.to_owned(),
                unbound_devtools::DevToolsPanel::Performance => {
                    strings.panel_performance.to_owned()
                }
                unbound_devtools::DevToolsPanel::Frame => strings.panel_frame.to_owned(),
                unbound_devtools::DevToolsPanel::Vram => strings.panel_vram.to_owned(),
            },
            unbound_devtools::DevToolsHitTarget::SearchBox => strings.search_placeholder.to_owned(),
            unbound_devtools::DevToolsHitTarget::StyleFilterBox => {
                strings.style_filter_placeholder.to_owned()
            }
            unbound_devtools::DevToolsHitTarget::ConsoleSearchBox => {
                strings.console_search_placeholder.to_owned()
            }
            unbound_devtools::DevToolsHitTarget::VramSearchBox => {
                strings.vram_search_placeholder.to_owned()
            }
            unbound_devtools::DevToolsHitTarget::FrameSearchBox => {
                strings.frame_events_search_placeholder.to_owned()
            }
            unbound_devtools::DevToolsHitTarget::FrameEventRow(event_id) => self
                .inspector
                .last_snapshot()
                .and_then(|s| s.active_frame_capture.as_ref())
                .and_then(|c| c.events.iter().find(|e| e.event_id == event_id))
                .map_or_else(
                    || format!("{} #{event_id}", strings.frame_pipe_event),
                    |e| format!("#{event_id} {}", e.name),
                ),
            unbound_devtools::DevToolsHitTarget::FrameInspectorTabButton(tab) => match tab {
                unbound_devtools::FrameInspectorTab::Pipeline => {
                    strings.frame_tab_pipeline.to_owned()
                }
                unbound_devtools::FrameInspectorTab::Resources => {
                    strings.frame_tab_resources.to_owned()
                }
                unbound_devtools::FrameInspectorTab::Pixel => strings.frame_tab_pixel.to_owned(),
            },
            unbound_devtools::DevToolsHitTarget::FrameNarrowTabButton(tab) => match tab {
                unbound_devtools::FrameNarrowDrawerTab::Events => {
                    strings.frame_tab_events.to_owned()
                }
                unbound_devtools::FrameNarrowDrawerTab::Pipeline => {
                    strings.frame_tab_pipeline.to_owned()
                }
                unbound_devtools::FrameNarrowDrawerTab::Resources => {
                    strings.frame_tab_resources.to_owned()
                }
                unbound_devtools::FrameNarrowDrawerTab::Pixel => strings.frame_tab_pixel.to_owned(),
            },
            unbound_devtools::DevToolsHitTarget::FrameCaptureInspectButton => {
                strings.frame_capture_inspect.to_owned()
            }
            unbound_devtools::DevToolsHitTarget::FrameCaptureTimingButton => {
                strings.frame_capture_timing.to_owned()
            }
            unbound_devtools::DevToolsHitTarget::FrameHistoryDropdownButton => {
                strings.frame_history_label.to_owned()
            }
            unbound_devtools::DevToolsHitTarget::FramePickPixelButton => {
                strings.frame_pick_pixel.to_owned()
            }
            unbound_devtools::DevToolsHitTarget::FrameStepPrevButton => {
                strings.frame_step_prev.to_owned()
            }
            unbound_devtools::DevToolsHitTarget::FrameStepNextButton => {
                strings.frame_step_next.to_owned()
            }
            unbound_devtools::DevToolsHitTarget::FrameTexExportPngButton => {
                strings.tex_export_png.to_owned()
            }
            unbound_devtools::DevToolsHitTarget::FrameTexMoreMenuButton => {
                strings.tex_more_menu.to_owned()
            }
            unbound_devtools::DevToolsHitTarget::FrameUnpinRtButton => {
                strings.frame_unpin_rt.to_owned()
            }
            unbound_devtools::DevToolsHitTarget::FrameJumpVramButton(_) => {
                strings.frame_jump_vram.to_owned()
            }
            unbound_devtools::DevToolsHitTarget::FrameJumpElementButton(_) => {
                strings.frame_jump_elements.to_owned()
            }
            unbound_devtools::DevToolsHitTarget::ResizeHandle => "Resize DevTools panel".to_owned(),
            unbound_devtools::DevToolsHitTarget::SplitterHandle => {
                if self.inspector.devtools().active_panel == unbound_devtools::DevToolsPanel::Vram {
                    "VRAM list and preview splitter".to_owned()
                } else {
                    "Elements tree and details splitter".to_owned()
                }
            }
            unbound_devtools::DevToolsHitTarget::FrameLeftSplitter => {
                "Frame events and canvas splitter".to_owned()
            }
            unbound_devtools::DevToolsHitTarget::FrameRightSplitter => {
                "Frame canvas and inspector splitter".to_owned()
            }
            unbound_devtools::DevToolsHitTarget::CloseButton => strings.close.to_owned(),
            unbound_devtools::DevToolsHitTarget::PickButton => strings.pick.to_owned(),
            unbound_devtools::DevToolsHitTarget::ToggleInspectInterceptButton => {
                strings.tooltip_inspect_intercept.to_owned()
            }
            _ => "DevTools Control".to_owned(),
        }
    }

    /// 重置独立 DevTools 窗口的无障碍语义树与初始化游标。
    ///
    /// 独立 DevTools 原生窗口（及其 Win32 UIA / Linux AT-SPI 适配器）销毁、重建、
    /// 停靠模式切换或跨宿主迁移时必须调用，确保下一次新建独立窗口首帧必然产出
    /// 带 `tree: Some(...)` 的完整根快照。
    pub fn reset_undocked_devtools_accessibility(&mut self) {
        self.devtools_undocked_semantics.reset(ROOT);
    }

    /// 取出独立 DevTools 窗口待推送给平台无障碍栈的增量 `TreeUpdate`（出口按 DPI 缩放并回填根标题）。
    pub fn take_devtools_accessibility_update(
        &mut self,
        scale_factor: f32,
        window_title: &str,
        logical_size: (f32, f32),
    ) -> Option<accesskit::TreeUpdate> {
        let root = self.devtools_undocked_semantics.root();
        self.devtools_undocked_semantics.get(root)?;
        self.devtools_undocked_semantics.take_accessibility_update(
            scale_factor,
            window_title,
            logical_size,
        )
    }

    /// 处理平台路由至独立 DevTools 窗口的入站无障碍动作（焦点严守 `devtools_undocked_focus` 单一真相源）。
    pub fn handle_undocked_devtools_a11y_action(
        &mut self,
        target: u64,
        action: A11yAction,
        _value: Option<String>,
    ) -> bool {
        match action {
            A11yAction::Focus => {
                let fid = FocusId::new(target);
                let changed = if self.devtools_undocked_focus_tree.is_focusable(fid) {
                    self.devtools_undocked_focus
                        .request_focus_in_tree(
                            &self.devtools_undocked_focus_tree,
                            fid,
                            FocusCause::Programmatic,
                        )
                        .is_some()
                } else {
                    self.devtools_undocked_focus
                        .request_focus(fid, FocusCause::Programmatic);
                    true
                };
                if changed {
                    self.sync_devtools_focus_mirrors();
                }
                changed
            }
            A11yAction::Blur => {
                let changed = self.devtools_undocked_focus.blur().is_some();
                if changed {
                    self.sync_devtools_focus_mirrors();
                }
                changed
            }
            A11yAction::Click => {
                let Some(bounds) = self
                    .devtools_undocked_semantics
                    .get(target)
                    .map(|n| n.bounds)
                else {
                    return false;
                };
                let center = Vec2::new(
                    bounds.origin.x + bounds.size.x * 0.5,
                    bounds.origin.y + bounds.size.y * 0.5,
                );
                let dt_viewport = self
                    .inspector
                    .last_snapshot()
                    .map_or(Vec2::new(640.0, 480.0), |s| s.viewport);
                let moved = self.handle_undocked_devtools_window_event(
                    &unbound_platform::PlatformEvent::CursorMoved {
                        x: f64::from(center.x),
                        y: f64::from(center.y),
                    },
                    dt_viewport,
                );
                let pressed = self.handle_undocked_devtools_window_event(
                    &unbound_platform::PlatformEvent::MouseInput {
                        button: unbound_platform::MouseButton::Left,
                        state: unbound_platform::ButtonState::Pressed,
                    },
                    dt_viewport,
                );
                let released = self.handle_undocked_devtools_window_event(
                    &unbound_platform::PlatformEvent::MouseInput {
                        button: unbound_platform::MouseButton::Left,
                        state: unbound_platform::ButtonState::Released,
                    },
                    dt_viewport,
                );
                moved || pressed || released
            }
            A11yAction::Increment => self.handle_devtools_splitter_a11y_action(target, action),
            A11yAction::Decrement => self.handle_devtools_splitter_a11y_action(target, action),
            _ => false,
        }
    }

    /// 记录分割条/外边缘手柄左键点击时间，并在 350ms 窗口内判定是否为双击。
    fn record_splitter_click_is_double(&mut self, key: u64) -> bool {
        let now_ms = self.now_ms();
        let is_double =
            self.inspector
                .devtools()
                .last_splitter_click
                .is_some_and(|(prev_key, prev_ms)| {
                    prev_key == key && now_ms.saturating_sub(prev_ms) <= 350
                });
        self.inspector.devtools_mut().last_splitter_click =
            if is_double { None } else { Some((key, now_ms)) };
        is_double
    }

    /// 将指定 DevTools 外边缘或内部分割条复位到默认宽/高或默认分割比。
    pub fn reset_devtools_splitter(&mut self, target: unbound_devtools::DevToolsHitTarget) -> bool {
        let viewport = self.full_viewport;
        match target {
            unbound_devtools::DevToolsHitTarget::ResizeHandle => {
                if !self.inspector.devtools().dock.is_docked() {
                    return false;
                }
                self.inspector.devtools_mut().reset_panel_size(viewport);
                let _ = self.sync_devtools_content_viewport();
                let paint_flags = self.mark_devtools_paint();
                self.dirty |= paint_flags | DirtyFlags::LAYOUT;
                true
            }
            unbound_devtools::DevToolsHitTarget::SplitterHandle => {
                if self.inspector.devtools().active_panel == unbound_devtools::DevToolsPanel::Vram {
                    self.inspector.devtools_mut().reset_vram_split_ratio();
                } else {
                    self.inspector.devtools_mut().reset_split_ratio();
                }
                let _ = self.mark_devtools_paint();
                true
            }
            unbound_devtools::DevToolsHitTarget::FrameLeftSplitter => {
                self.inspector.devtools_mut().reset_frame_left_split_ratio();
                let _ = self.mark_devtools_paint();
                true
            }
            unbound_devtools::DevToolsHitTarget::FrameRightSplitter => {
                self.inspector
                    .devtools_mut()
                    .reset_frame_right_split_ratio();
                let _ = self.mark_devtools_paint();
                true
            }
            _ => false,
        }
    }

    /// 按方向增量步进调节 DevTools 外边缘或内部分割条（供键盘与 A11y `Increment`/`Decrement` 共用）。
    pub fn step_devtools_splitter(
        &mut self,
        target: unbound_devtools::DevToolsHitTarget,
        direction: i32,
        fine: bool,
    ) -> bool {
        if direction == 0 {
            return false;
        }
        let sign = if direction > 0 { 1.0_f32 } else { -1.0_f32 };
        let viewport = self.full_viewport;
        match target {
            unbound_devtools::DevToolsHitTarget::ResizeHandle => {
                if !self.inspector.devtools().dock.is_docked() {
                    return false;
                }
                let step = if fine {
                    unbound_devtools::DEVTOOLS_RESIZE_KEYBOARD_FINE_STEP_PX
                } else {
                    unbound_devtools::DEVTOOLS_RESIZE_KEYBOARD_STEP_PX
                };
                let dt = self.inspector.devtools_mut();
                dt.panel_size = dt.clamped_panel_size(viewport) + sign * step;
                dt.panel_size = dt.clamped_panel_size(viewport);
                let _ = self.sync_devtools_content_viewport();
                let paint_flags = self.mark_devtools_paint();
                self.dirty |= paint_flags | DirtyFlags::LAYOUT;
                true
            }
            unbound_devtools::DevToolsHitTarget::SplitterHandle => {
                let step = if fine {
                    unbound_devtools::DEVTOOLS_SPLITTER_KEYBOARD_FINE_STEP_RATIO
                } else {
                    unbound_devtools::DEVTOOLS_SPLITTER_KEYBOARD_STEP_RATIO
                };
                let dt = self.inspector.devtools_mut();
                if dt.active_panel == unbound_devtools::DevToolsPanel::Vram {
                    let next = dt.vram.split_ratio + sign * step;
                    dt.set_vram_split_ratio(next);
                } else {
                    let next = dt.split_ratio + sign * step;
                    dt.set_split_ratio(next);
                }
                let _ = self.mark_devtools_paint();
                true
            }
            unbound_devtools::DevToolsHitTarget::FrameLeftSplitter => {
                let step = if fine {
                    unbound_devtools::DEVTOOLS_SPLITTER_KEYBOARD_FINE_STEP_RATIO
                } else {
                    unbound_devtools::DEVTOOLS_SPLITTER_KEYBOARD_STEP_RATIO
                };
                let next = self.inspector.devtools().frame.left_split_ratio + sign * step;
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameSetLeftSplitRatio(next),
                    viewport,
                );
                let _ = self.mark_devtools_paint();
                true
            }
            unbound_devtools::DevToolsHitTarget::FrameRightSplitter => {
                let step = if fine {
                    unbound_devtools::DEVTOOLS_SPLITTER_KEYBOARD_FINE_STEP_RATIO
                } else {
                    unbound_devtools::DEVTOOLS_SPLITTER_KEYBOARD_STEP_RATIO
                };
                let next = self.inspector.devtools().frame.right_split_ratio + sign * step;
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FrameSetRightSplitRatio(next),
                    viewport,
                );
                let _ = self.mark_devtools_paint();
                true
            }
            _ => false,
        }
    }

    /// 统一处理针对 DevTools 外边缘与内部分割条的无障碍 `Increment` / `Decrement` 动作。
    pub fn handle_devtools_splitter_a11y_action(
        &mut self,
        target: u64,
        action: A11yAction,
    ) -> bool {
        let Some(decoded) = unbound_devtools::decode_devtools_key(target) else {
            return false;
        };
        match action {
            A11yAction::Increment => self.step_devtools_splitter(decoded, 1, false),
            A11yAction::Decrement => self.step_devtools_splitter(decoded, -1, false),
            _ => false,
        }
    }

    /// 处理焦点位于 DevTools 外边缘或内部分割条时的规范导航键微调与复位。
    pub(crate) fn handle_devtools_splitter_key(
        &mut self,
        focused_id: FocusId,
        key: DevToolsSplitterKey,
        coarse: bool,
    ) -> Option<DirtyFlags> {
        let target = unbound_devtools::decode_devtools_key(focused_id.raw())?;
        if !matches!(
            target,
            unbound_devtools::DevToolsHitTarget::ResizeHandle
                | unbound_devtools::DevToolsHitTarget::SplitterHandle
                | unbound_devtools::DevToolsHitTarget::FrameLeftSplitter
                | unbound_devtools::DevToolsHitTarget::FrameRightSplitter
        ) {
            return None;
        }
        if key == DevToolsSplitterKey::Reset {
            if self.reset_devtools_splitter(target) {
                let flags = if matches!(target, unbound_devtools::DevToolsHitTarget::ResizeHandle) {
                    self.mark_devtools_paint() | DirtyFlags::LAYOUT
                } else {
                    self.mark_devtools_paint()
                };
                return Some(flags);
            }
            return None;
        }
        let direction = match target {
            unbound_devtools::DevToolsHitTarget::ResizeHandle => {
                match self.inspector.devtools().dock {
                    unbound_devtools::DevToolsDockSide::Right => match key {
                        DevToolsSplitterKey::Left => Some(1),
                        DevToolsSplitterKey::Right => Some(-1),
                        _ => None,
                    },
                    unbound_devtools::DevToolsDockSide::Left => match key {
                        DevToolsSplitterKey::Right => Some(1),
                        DevToolsSplitterKey::Left => Some(-1),
                        _ => None,
                    },
                    unbound_devtools::DevToolsDockSide::Bottom => match key {
                        DevToolsSplitterKey::Up => Some(1),
                        DevToolsSplitterKey::Down => Some(-1),
                        _ => None,
                    },
                    unbound_devtools::DevToolsDockSide::Undocked => None,
                }
            }
            unbound_devtools::DevToolsHitTarget::SplitterHandle => {
                let horizontal_split = if self.inspector.devtools().active_panel
                    == unbound_devtools::DevToolsPanel::Vram
                {
                    let layout = self.devtools_layout();
                    layout.splitter_rect.size.x <= layout.splitter_rect.size.y
                } else {
                    self.inspector.devtools().dock.is_horizontal_split()
                };
                if horizontal_split {
                    match key {
                        DevToolsSplitterKey::Left => Some(-1),
                        DevToolsSplitterKey::Right => Some(1),
                        _ => None,
                    }
                } else {
                    match key {
                        DevToolsSplitterKey::Up => Some(-1),
                        DevToolsSplitterKey::Down => Some(1),
                        _ => None,
                    }
                }
            }
            unbound_devtools::DevToolsHitTarget::FrameLeftSplitter => match key {
                DevToolsSplitterKey::Left => Some(-1),
                DevToolsSplitterKey::Right => Some(1),
                _ => None,
            },
            unbound_devtools::DevToolsHitTarget::FrameRightSplitter => match key {
                DevToolsSplitterKey::Left => Some(1),
                DevToolsSplitterKey::Right => Some(-1),
                _ => None,
            },
            _ => None,
        }?;
        if self.step_devtools_splitter(target, direction, coarse) {
            let flags = if matches!(target, unbound_devtools::DevToolsHitTarget::ResizeHandle) {
                self.mark_devtools_paint() | DirtyFlags::LAYOUT
            } else {
                self.mark_devtools_paint()
            };
            Some(flags)
        } else {
            None
        }
    }

    pub fn render_undocked_devtools_primitives(
        &mut self,
        devtools_viewport: Vec2,
        scale: f32,
        text_engine: &mut TextEngine,
        glyph_cache: &mut GlyphCache,
    ) -> Vec<GpuPrimitiveInstance> {
        self.render_undocked_devtools_frame(devtools_viewport, scale, text_engine, glyph_cache)
            .primitives
    }

    /// 将发往独立 DevTools 原生窗口的 [`unbound_platform::PlatformEvent`] 路由给内部检查器。
    ///
    /// 调用方须确保 `CursorMoved` 坐标已转换为独立 DevTools 窗口内的逻辑像素坐标；
    /// 判断指针是否命中 DevTools 顶栏空白可拖拽区（位于 `toolbar_rect` 内且未命中任何交互子控件）。
    #[must_use]
    pub(crate) fn is_devtools_toolbar_blank_drag_hit(
        layout: &unbound_devtools::DevToolsPanelLayout,
        target: Option<unbound_devtools::DevToolsHitTarget>,
        pos: Vec2,
    ) -> bool {
        matches!(
            target,
            None | Some(unbound_devtools::DevToolsHitTarget::Panel)
        ) && layout.toolbar_rect.contains_point(pos)
    }

    /// 取出并清空独立 DevTools 窗口待执行的原生窗口拖拽请求。
    pub fn take_pending_devtools_window_drag(&mut self) -> bool {
        std::mem::take(&mut self.pending_devtools_window_drag)
    }

    /// 返回 `true` 表示事件触发了 DevTools 状态变化并需要重绘独立窗口或宿主高亮层。
    pub fn handle_undocked_devtools_window_event(
        &mut self,
        event: &unbound_platform::PlatformEvent,
        devtools_viewport: Vec2,
    ) -> bool {
        if !self.inspector.enabled() {
            return false;
        }
        if devtools_viewport.x > 1.0 && devtools_viewport.y > 1.0 {
            self.devtools_undocked_viewport = Some(devtools_viewport);
        }
        let layout =
            unbound_devtools::compute_panel_layout(self.inspector.devtools(), devtools_viewport);
        match event {
            unbound_platform::PlatformEvent::CloseRequested => {
                self.inspector.close();
                self.ctx.devtools_open = false;
                self.sync_devtools_perf_consumer();
                self.sync_devtools_content_viewport();
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                true
            }
            unbound_platform::PlatformEvent::CursorMoved { x, y } => {
                let pos = Vec2::new(*x as f32, *y as f32);
                self.devtools_undocked_pointer = pos;
                self.devtools_undocked_router.set_last_position(pos);

                if let Some((origin, start_ratio)) = self.inspector.splitter_drag_origin() {
                    if self.inspector.devtools().active_panel
                        == unbound_devtools::DevToolsPanel::Vram
                    {
                        let horizontal_split =
                            layout.splitter_rect.size.x <= layout.splitter_rect.size.y;
                        let next_ratio = if horizontal_split {
                            let avail_w =
                                (layout.tree_rect.size.x + layout.detail_rect.size.x).max(1.0);
                            start_ratio + (pos.x - origin.x) / avail_w
                        } else {
                            let avail_h =
                                (layout.tree_rect.size.y + layout.detail_rect.size.y).max(1.0);
                            start_ratio + (pos.y - origin.y) / avail_h
                        };
                        self.inspector
                            .devtools_mut()
                            .set_vram_split_ratio(next_ratio);
                    } else {
                        let avail_w =
                            (layout.tree_rect.size.x + layout.detail_rect.size.x).max(1.0);
                        let next_ratio = start_ratio + (pos.x - origin.x) / avail_w;
                        self.inspector.devtools_mut().set_split_ratio(next_ratio);
                    }
                    return true;
                }
                if self.inspector.is_dragging_scrollbar() {
                    return self.update_devtools_scrollbar_drag(pos);
                }
                if let Some((origin, start_ratio)) = self.inspector.frame_left_splitter_drag() {
                    if let Some(fl) = self.inspector.last_frame_layout().cloned() {
                        let total_w = (fl.events_rect.size.x
                            + fl.canvas_pane_rect.size.x
                            + fl.inspector_body_rect.size.x)
                            .max(1.0);
                        let next_ratio = start_ratio + (pos.x - origin.x) / total_w;
                        let _ = self.handle_devtools_action(
                            unbound_devtools::DevToolsAction::FrameSetLeftSplitRatio(next_ratio),
                            devtools_viewport,
                        );
                        return true;
                    }
                }
                if let Some((origin, start_ratio)) = self.inspector.frame_right_splitter_drag() {
                    if let Some(fl) = self.inspector.last_frame_layout().cloned() {
                        let total_w = (fl.events_rect.size.x
                            + fl.canvas_pane_rect.size.x
                            + fl.inspector_body_rect.size.x)
                            .max(1.0);
                        let next_ratio = start_ratio - (pos.x - origin.x) / total_w;
                        let _ = self.handle_devtools_action(
                            unbound_devtools::DevToolsAction::FrameSetRightSplitRatio(next_ratio),
                            devtools_viewport,
                        );
                        return true;
                    }
                }
                if self.inspector.is_frame_wipe_dragging() {
                    if let Some(fl) = self.inspector.last_frame_layout().cloned() {
                        let ratio = normalize_compare_wipe_x(&fl, pos.x);
                        let _ = self.handle_devtools_action(
                            unbound_devtools::DevToolsAction::FrameTexSetCompareWipe(ratio),
                            devtools_viewport,
                        );
                        return true;
                    }
                }
                if let Some(last_pos) = self.inspector.frame_pan_last_pos() {
                    let delta = pos - last_pos;
                    self.inspector.set_frame_pan_last_pos(Some(pos));
                    self.inspector.devtools_mut().apply_action(
                        unbound_devtools::DevToolsAction::FrameTexPanDelta(delta),
                        devtools_viewport,
                    );
                    return true;
                }
                if let Some(last_pos) = self.vram_pan_last_pos {
                    let delta = pos - last_pos;
                    self.vram_pan_last_pos = Some(pos);
                    self.inspector.devtools_mut().apply_action(
                        unbound_devtools::DevToolsAction::VramPreviewPanDelta(delta),
                        devtools_viewport,
                    );
                    return true;
                }
                if self
                    .inspector
                    .devtools()
                    .text_selection
                    .is_some_and(|sel| sel.dragging)
                {
                    return self.update_devtools_text_selection_drag(pos.x);
                }
                let hit = self.devtools_undocked_router.pick(pos).map(|r| r.node);
                if self.inspector.devtools().context_menu.open {
                    let (changed, _) = self.update_devtools_context_menu_hover(hit);
                    return changed;
                }
                let ctrl_hover_changed = self.inspector.devtools().hovered_key != hit;
                if ctrl_hover_changed {
                    self.inspector.devtools_mut().hovered_key = hit;
                }
                let next_tree_hover = hit.and_then(|key| {
                    let unbound_devtools::DevToolsHitTarget::TreeRow(node_idx) =
                        unbound_devtools::decode_devtools_key(key)?
                    else {
                        return None;
                    };
                    self.inspector
                        .last_snapshot()
                        .and_then(|snap| snap.nodes.get(node_idx).map(|n| n.key))
                });
                let changed = self.inspector.devtools().hovered_tree_key != next_tree_hover;
                if changed {
                    self.inspector.devtools_mut().apply_action(
                        unbound_devtools::DevToolsAction::HoverNode(next_tree_hover),
                        devtools_viewport,
                    );
                    self.force_rebuild = true;
                    self.dirty |= DirtyFlags::PAINT;
                }
                let vram_hover_changed = self.update_vram_hover_from_hit(hit);
                changed || ctrl_hover_changed || vram_hover_changed
            }
            unbound_platform::PlatformEvent::MouseInput { state, button } => {
                let ptr_btn = match button {
                    unbound_platform::MouseButton::Left => PointerButton::Left,
                    unbound_platform::MouseButton::Right => PointerButton::Right,
                    unbound_platform::MouseButton::Middle => PointerButton::Middle,
                    unbound_platform::MouseButton::Back => PointerButton::Back,
                    unbound_platform::MouseButton::Forward => PointerButton::Forward,
                    unbound_platform::MouseButton::Other(_) => return false,
                };
                let pos = self.devtools_undocked_pointer;
                if *state == unbound_platform::ButtonState::Released {
                    if self.vram_pan_button.is_none_or(|b| b == ptr_btn)
                        && self.vram_pan_last_pos.take().is_some()
                    {
                        self.vram_pan_button = None;
                        return true;
                    }
                    if ptr_btn == PointerButton::Left
                        && (self.inspector.devtools().resizing
                            || self.inspector.is_dragging_splitter()
                            || self.inspector.is_dragging_scrollbar()
                            || self.inspector.is_dragging_frame_control())
                    {
                        self.inspector.cancel_drags();
                        self.inspector.devtools_mut().clear_splitter_drags();
                        return true;
                    }
                    if ptr_btn == PointerButton::Left
                        && self
                            .inspector
                            .devtools()
                            .text_selection
                            .is_some_and(|sel| sel.dragging)
                    {
                        if let Some(sel) = self.inspector.devtools_mut().text_selection.as_mut() {
                            sel.dragging = false;
                        }
                        return true;
                    }
                    return false;
                }

                let had_visible_ring = self.devtools_focus_visible();
                let pointer_target = self
                    .devtools_focus_target()
                    .unwrap_or(DEVTOOLS_PANEL_FOCUS_ID);
                self.set_devtools_focus(Some(pointer_target), FocusCause::Pointer);
                let cleared_focus_ring = had_visible_ring && !self.devtools_focus_visible();
                let raw_hit_key = self.devtools_undocked_router.pick(pos).map(|r| r.node);
                let target = raw_hit_key.and_then(unbound_devtools::decode_devtools_key);

                if self.inspector.devtools().context_menu.open {
                    match ptr_btn {
                        PointerButton::Left => match target {
                            Some(unbound_devtools::DevToolsHitTarget::ContextMenuItem(idx)) => {
                                let item_info =
                                    self.inspector.devtools().context_menu.items.get(idx).map(
                                        |item| (item.enabled, item.has_submenu(), item.action),
                                    );
                                if let Some((true, true, _)) = item_info {
                                    self.inspector.devtools_mut().context_menu.open_submenu(idx);
                                    return true;
                                }
                                if let Some((true, false, action)) = item_info {
                                    self.execute_devtools_context_action(action);
                                    self.inspector.devtools_mut().close_context_menu();
                                    self.sync_devtools_overlay_session();
                                    return true;
                                }
                                return cleared_focus_ring;
                            }
                            Some(unbound_devtools::DevToolsHitTarget::ContextSubmenuItem {
                                parent_index,
                                child_index,
                            }) => {
                                let maybe_action = self
                                    .inspector
                                    .devtools()
                                    .context_menu
                                    .items
                                    .get(parent_index)
                                    .and_then(|p| p.submenu.get(child_index))
                                    .and_then(|c| c.enabled.then_some(c.action));
                                if let Some(action) = maybe_action {
                                    self.execute_devtools_context_action(action);
                                    self.inspector.devtools_mut().close_context_menu();
                                    self.sync_devtools_overlay_session();
                                    return true;
                                }
                                return cleared_focus_ring;
                            }
                            Some(
                                unbound_devtools::DevToolsHitTarget::ContextMenu
                                | unbound_devtools::DevToolsHitTarget::ContextSubmenu,
                            ) => {
                                return cleared_focus_ring;
                            }
                            _ => {
                                self.inspector.devtools_mut().close_context_menu();
                                self.sync_devtools_overlay_session();
                                return true;
                            }
                        },
                        PointerButton::Right => {
                            self.inspector.devtools_mut().close_context_menu();
                            self.sync_devtools_overlay_session();
                        }
                        _ => {
                            self.inspector.devtools_mut().close_context_menu();
                            self.sync_devtools_overlay_session();
                            return true;
                        }
                    }
                }

                if ptr_btn == PointerButton::Right {
                    return self.handle_devtools_panel_right_click(target, pos, devtools_viewport)
                        != DirtyFlags::NONE
                        || cleared_focus_ring;
                }
                if ptr_btn == PointerButton::Middle
                    && matches!(
                        target,
                        Some(
                            unbound_devtools::DevToolsHitTarget::VramPreviewCanvas
                                | unbound_devtools::DevToolsHitTarget::VramSubItemOverlay(_)
                        )
                    )
                {
                    self.set_devtools_focus(
                        Some(unbound_devtools::DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID),
                        FocusCause::Pointer,
                    );
                    self.vram_pan_last_pos = Some(pos);
                    self.vram_pan_button = Some(PointerButton::Middle);
                    return true;
                }
                if ptr_btn != PointerButton::Left {
                    return cleared_focus_ring;
                }
                if let Some(hit_key) = raw_hit_key
                    && self.try_handle_devtools_scrollbar_down(hit_key, pos)
                {
                    return true;
                }
                let changed =
                    self.dispatch_devtools_panel_left_click(target, pos, devtools_viewport);
                if !changed && Self::is_devtools_toolbar_blank_drag_hit(&layout, target, pos) {
                    self.pending_devtools_window_drag = true;
                }
                changed || cleared_focus_ring
            }
            unbound_platform::PlatformEvent::MouseWheel { delta_x, delta_y } => {
                let pos = self.devtools_undocked_pointer;
                let delta = Vec2::new(*delta_x as f32, *delta_y as f32);
                self.apply_devtools_wheel_with_layout(pos, delta, layout)
                    .is_some()
            }
            unbound_platform::PlatformEvent::ModifiersChanged(mods) => {
                self.devtools_undocked_modifiers = Modifiers {
                    shift: mods.shift,
                    ctrl: mods.control,
                    alt: mods.alt,
                    meta: mods.meta,
                };
                false
            }
            unbound_platform::PlatformEvent::KeyInput { state, key, .. } => {
                let pressed = *state == unbound_platform::ButtonState::Pressed;
                let mods = self.devtools_undocked_modifiers;
                let app_key = translate_platform_key_for_devtools(key);
                if pressed && self.devtools_policy.allows_hotkeys() {
                    let matched = self.match_devtools_shortcut_commands(
                        app_key,
                        mods,
                        &[unbound_input::commands::builtin_contexts::DEVTOOLS],
                    );
                    if matched
                        .iter()
                        .any(|id| id.as_str() == unbound_input::builtin_commands::DEVTOOLS_TOGGLE)
                    {
                        self.inspector.close();
                        self.cleanup_devtools_on_close();
                        self.ctx.devtools_open = false;
                        self.sync_devtools_content_viewport();
                        self.force_rebuild = true;
                        self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return true;
                    }
                }
                if !self.devtools_panel_has_focus()
                    && crate::input_arbiter::InputArbiter::framework_tab_key(app_key, mods)
                        .is_none()
                    && crate::input_arbiter::InputArbiter::framework_f6_backwards(app_key, mods)
                        .is_none()
                {
                    self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Keyboard);
                }
                let mut arbiter_consumed = false;
                if let Some((flags, consumed)) = self.dispatch_devtools_key_via_arbiter(
                    crate::devtools_input_host::DevToolsSurfaceMode::Undocked,
                    app_key,
                    pressed,
                    mods,
                ) {
                    arbiter_consumed = consumed;
                    if flags != DirtyFlags::NONE {
                        return true;
                    }
                }
                if !arbiter_consumed
                    && pressed
                    && !self.devtools_undocked_ime_preedit_active
                    && !mods.ctrl
                    && !mods.alt
                    && !mods.meta
                    && let unbound_platform::PlatformKey::Character(text) = key
                    && let Some(flags) = self.handle_devtools_text(text)
                {
                    return flags != DirtyFlags::NONE;
                }
                arbiter_consumed
            }
            unbound_platform::PlatformEvent::Ime(ime_event) => {
                self.handle_undocked_devtools_ime(ime_event)
            }
            unbound_platform::PlatformEvent::Focused(false) => {
                let dt = self.inspector.devtools_mut();
                let hover_cleared = dt.hovered_key.take().is_some();
                let tree_cleared = dt.hovered_tree_key.take().is_some();
                if tree_cleared {
                    self.force_rebuild = true;
                    self.dirty |= DirtyFlags::PAINT;
                }
                hover_cleared || tree_cleared
            }
            unbound_platform::PlatformEvent::CaptureLost => {
                self.vram_pan_last_pos = None;
                self.vram_pan_button = None;
                self.inspector.cancel_drags();
                let dt = self.inspector.devtools_mut();
                dt.hovered_key = None;
                if let Some(sel) = dt.text_selection.as_mut() {
                    sel.dragging = false;
                }
                true
            }
            _ => false,
        }
    }

    /// 在 `Frame` 面板当前可见事件列表中按 `delta`（`-1` / `+1`）步进选中事件。
    pub(crate) fn step_frame_event(&mut self, delta: isize) -> bool {
        let Some(capture) = self
            .inspector
            .last_snapshot()
            .and_then(|s| s.active_frame_capture.as_ref())
            .cloned()
        else {
            return false;
        };
        let visible =
            unbound_devtools::resolve_visible_frame_events(&capture, self.inspector.devtools());
        if visible.is_empty() {
            return false;
        }
        let cur = self.inspector.devtools().frame.selected_event_id;
        let next_idx = match cur.and_then(|id| {
            visible.iter().position(|(ev_idx, _)| {
                capture
                    .events
                    .get(*ev_idx)
                    .is_some_and(|ev| ev.event_id == id)
            })
        }) {
            Some(i) => {
                let len = visible.len() as isize;
                (i as isize + delta).clamp(0, len - 1) as usize
            }
            None => {
                if delta >= 0 {
                    0
                } else {
                    visible.len() - 1
                }
            }
        };
        let Some(next_id) = capture
            .events
            .get(visible[next_idx].0)
            .map(|ev| ev.event_id)
        else {
            return false;
        };
        let changed = self.inspector.devtools().frame.selected_event_id != Some(next_id);
        self.inspector.devtools_mut().frame.selected_event_id = Some(next_id);
        changed
    }

    /// `Frame` 面板 `Left` 键：若当前选中父事件已展开则折叠它，否则跳至其父事件。
    pub(crate) fn navigate_frame_event_left(&mut self) -> bool {
        let Some(capture) = self
            .inspector
            .last_snapshot()
            .and_then(|s| s.active_frame_capture.as_ref())
            .cloned()
        else {
            return false;
        };
        let Some(cur_id) = self.inspector.devtools().frame.selected_event_id else {
            return false;
        };
        let has_children = capture.events.iter().any(|e| e.parent_id == Some(cur_id));
        if has_children
            && !self
                .inspector
                .devtools()
                .frame
                .collapsed_event_ids
                .contains(&cur_id)
        {
            self.inspector
                .devtools_mut()
                .frame
                .collapsed_event_ids
                .insert(cur_id);
            return true;
        }
        if let Some(parent_id) = capture
            .events
            .iter()
            .find(|e| e.event_id == cur_id)
            .and_then(|e| e.parent_id)
        {
            self.inspector.devtools_mut().frame.selected_event_id = Some(parent_id);
            return true;
        }
        false
    }

    /// `Frame` 面板 `Right` 键：若当前选中父事件已折叠则展开它，否则步入其首个子事件。
    pub(crate) fn navigate_frame_event_right(&mut self) -> bool {
        let Some(capture) = self
            .inspector
            .last_snapshot()
            .and_then(|s| s.active_frame_capture.as_ref())
            .cloned()
        else {
            return false;
        };
        let Some(cur_id) = self.inspector.devtools().frame.selected_event_id else {
            return self.step_frame_event(1);
        };
        let first_child = capture
            .events
            .iter()
            .find(|e| e.parent_id == Some(cur_id))
            .map(|e| e.event_id);
        let Some(child_id) = first_child else {
            return false;
        };
        if self
            .inspector
            .devtools_mut()
            .frame
            .collapsed_event_ids
            .remove(&cur_id)
        {
            return true;
        }
        self.inspector.devtools_mut().frame.selected_event_id = Some(child_id);
        true
    }

    /// `Frame` 面板 `[` / `]` 键：在顶层 Pass 事件之间跳转。
    pub(crate) fn step_frame_pass(&mut self, delta: isize) -> bool {
        let Some(capture) = self
            .inspector
            .last_snapshot()
            .and_then(|s| s.active_frame_capture.as_ref())
            .cloned()
        else {
            return false;
        };
        let pass_ids: Vec<u32> = capture
            .events
            .iter()
            .filter(|e| {
                !matches!(e.kind, unbound_gpu::PassEventKind::FrameRoot)
                    && (e.parent_id.is_none() || e.parent_id == Some(0))
            })
            .map(|e| e.event_id)
            .collect();
        if pass_ids.is_empty() {
            return false;
        }
        let cur = self.inspector.devtools().frame.selected_event_id;
        let next_idx = match cur.and_then(|id| pass_ids.iter().position(|&pid| pid == id)) {
            Some(i) => (i as isize + delta).clamp(0, pass_ids.len() as isize - 1) as usize,
            None => {
                if delta >= 0 {
                    0
                } else {
                    pass_ids.len() - 1
                }
            }
        };
        let next_id = pass_ids[next_idx];
        let changed = self.inspector.devtools().frame.selected_event_id != Some(next_id);
        self.inspector.devtools_mut().frame.selected_event_id = Some(next_id);
        changed
    }

    /// 将冻结画布上的点击逻辑坐标映射到宿主纹理物理像素 `[px, py]`。
    fn map_frame_canvas_point_to_pixel(&self, pos: Vec2) -> Option<[u32; 2]> {
        let fl = self.inspector.last_frame_layout()?;
        let capture = self
            .inspector
            .last_snapshot()
            .and_then(|s| s.active_frame_capture.as_ref())?;
        let tex_extent = self
            .inspector
            .devtools()
            .frame
            .selected_rt_snapshot
            .and_then(|idx| capture.rt_snapshots.get(idx))
            .map(|rt| (rt.width, rt.height))
            .or_else(|| capture.rt_snapshots.last().map(|rt| (rt.width, rt.height)))
            .unwrap_or(capture.viewport_extent);
        let canvas_rect = Rect::new(
            fl.canvas_pane_rect.origin.x,
            fl.canvas_pane_rect.origin.y + 30.0,
            fl.canvas_pane_rect.size.x,
            (fl.canvas_pane_rect.size.y - 30.0).max(1.0),
        );
        self.inspector
            .devtools()
            .frame
            .texture
            .canvas_point_to_pixel(canvas_rect, tex_extent, pos)
    }

    /// 根据 UI 节点键在指定捕获中定位最匹配的绘制事件（按节点包围盒与冻结图元区间匹配）。
    fn locate_draw_event_for_node(&self, capture_id: u64, node_key: u64) -> Option<u32> {
        let stored = self.render_captures.peek(capture_id)?;
        let cap = &stored.result.capture;
        let node_rect = self
            .inspector
            .last_snapshot()
            .and_then(|s| s.nodes.iter().find(|n| n.key == node_key))
            .map(|n| n.world_rect);
        if let (Some(rect), Some(frozen)) = (node_rect, cap.frozen_scene.as_ref()) {
            let cx = rect.origin.x + rect.size.x * 0.5;
            let cy = rect.origin.y + rect.size.y * 0.5;
            for ev in cap.events.iter().rev() {
                if ev.primitive_count == 0 {
                    continue;
                }
                let start = ev.primitive_start as usize;
                let end = start
                    .saturating_add(ev.primitive_count as usize)
                    .min(frozen.primitives.len());
                if frozen.primitives[start..end].iter().any(|p| {
                    let px = (p.chunk_id[0] as f32) * 4096.0 + p.local_pos[0];
                    let py = (p.chunk_id[1] as f32) * 4096.0 + p.local_pos[1];
                    cx >= px && cx <= px + p.size[0] && cy >= py && cy <= py + p.size[1]
                }) {
                    return Some(ev.event_id);
                }
            }
        }
        None
    }

    /// 根据命中键更新 DevTools 级联右键菜单（根菜单与二级子菜单）悬停态与子菜单展开态。
    /// 返回 `(state_changed, pointer_over_actionable_item)`。
    fn update_devtools_context_menu_hover(&mut self, hit_key: Option<u64>) -> (bool, bool) {
        let target = hit_key.and_then(unbound_devtools::decode_devtools_key);
        let dt = self.inspector.devtools_mut();
        let prev_hover = dt.context_menu.hovered_index;
        let prev_open = dt.context_menu.open_submenu_logical_index;
        let prev_sub_hover = dt.context_menu.submenu_hovered_index;
        let mut over_item = false;

        match target {
            Some(unbound_devtools::DevToolsHitTarget::ContextMenuItem(idx)) => {
                if let Some(item) = dt.context_menu.items.get(idx)
                    && item.enabled
                {
                    over_item = true;
                    dt.context_menu.hovered_index = Some(idx);
                    dt.context_menu.submenu_hovered_index = None;
                    if item.has_submenu() {
                        dt.context_menu.open_submenu(idx);
                    } else {
                        dt.context_menu.close_submenu();
                    }
                } else {
                    dt.context_menu.hovered_index = None;
                    dt.context_menu.submenu_hovered_index = None;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::ContextSubmenuItem {
                parent_index,
                child_index,
            }) => {
                if let Some(child) = dt
                    .context_menu
                    .items
                    .get(parent_index)
                    .and_then(|p| p.submenu.get(child_index))
                    && child.enabled
                {
                    over_item = true;
                    dt.context_menu.hovered_index = Some(parent_index);
                    dt.context_menu.open_submenu_logical_index = Some(parent_index);
                    dt.context_menu.submenu_hovered_index = Some(child_index);
                } else {
                    dt.context_menu.submenu_hovered_index = None;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::ContextSubmenu) => {
                dt.context_menu.submenu_hovered_index = None;
            }
            Some(unbound_devtools::DevToolsHitTarget::ContextMenu) => {
                dt.context_menu.hovered_index = None;
                dt.context_menu.submenu_hovered_index = None;
            }
            _ => {
                dt.context_menu.hovered_index = None;
                dt.context_menu.submenu_hovered_index = None;
            }
        }

        let changed = dt.context_menu.hovered_index != prev_hover
            || dt.context_menu.open_submenu_logical_index != prev_open
            || dt.context_menu.submenu_hovered_index != prev_sub_hover;
        (changed, over_item)
    }

    /// 展开 `Frame` 事件树中目标事件的全部祖先节点并触发 `reveal_frame_event` 自动滚动定位。
    fn expand_frame_event_ancestors(&mut self, capture_id: u64, event_id: u32) {
        let Some(cap) = self
            .render_captures
            .peek(capture_id)
            .map(|s| s.result.capture.clone())
        else {
            return;
        };
        self.inspector
            .devtools_mut()
            .reveal_frame_event(&cap, event_id);
    }

    /// 消费 `AppContext` 侧排队的 UI DevTools 策略覆写与动作请求，并同步只读镜像字段。
    pub(super) fn sync_devtools_context_overrides(&mut self) {
        if let Some(policy) = self.ctx.pending_devtools_policy.take() {
            self.set_devtools_policy(policy);
        }
        if let Some(policy) = self.ctx.pending_context_menu_screenshot_policy.take() {
            self.set_context_menu_screenshot_policy(policy);
        }
        if self.ctx.pending_devtools_toggle {
            self.ctx.pending_devtools_toggle = false;
            let _ = self.toggle_devtools();
        }
        if self.ctx.pending_devtools_pick {
            self.ctx.pending_devtools_pick = false;
            let _ = self.toggle_devtools_pick();
        }
        if let Some(pos) = self.ctx.pending_devtools_inspect_at.take() {
            let _ = self.inspect_at(pos);
        }
        if let Some(snapshot) = self.ctx.pending_devtools_layout_snapshot.take() {
            self.apply_devtools_layout_snapshot(&snapshot);
        }
        self.ctx.devtools_open = self.inspector.enabled();
        self.ctx.devtools_policy = self.devtools_policy;
        self.ctx.context_menu_screenshot_policy = self.context_menu_screenshot_policy;
        self.ctx.devtools_layout_snapshot = self.inspector.devtools().layout_snapshot();
    }
}

/// 推进 [`unbound_devtools::DevToolsState`] 内当前文本选区的拖选焦点位置，返回选区是否变化。
fn update_text_selection_drag_state(
    devtools: &mut unbound_devtools::DevToolsState,
    pointer_x: f32,
) -> bool {
    let Some(mut sel) = devtools.text_selection else {
        return false;
    };
    let Some(span) = devtools
        .selectable_spans
        .iter()
        .find(|s| s.id == sel.span_id)
    else {
        return false;
    };
    let next_focus = span.hit_char_index(pointer_x);
    if next_focus == sel.focus {
        return false;
    }
    sel.focus = next_focus;
    devtools.text_selection = Some(sel);
    if sel.focus != sel.anchor {
        devtools.last_span_click = None;
    }
    true
}

/// 停靠与独立窗口合流 [`unbound_devtools::DevToolsPanelOutput`] 后提取的元数据与滚动区真源。
pub(crate) struct MergedDevToolsPanel {
    pub(crate) vram_preview_primitive_index: Option<usize>,
    pub(crate) vram_preview_binding: Option<unbound_devtools::VramPreviewBinding>,
    pub(crate) preview_slots: [Option<unbound_gpu::PreviewSlotBinding>; 2],
    pub(crate) preview_primitive_indices: [Option<usize>; 2],
    pub(crate) layout: unbound_devtools::DevToolsPanelLayout,
    pub(crate) tree_content_height: f32,
    pub(crate) detail_content_height: f32,
    pub(crate) frame_events_content_height: f32,
    pub(crate) frame_inspector_content_height: f32,
    pub(crate) frame_layout: Option<unbound_devtools::FramePanelLayout>,
    pub(crate) selectable_spans: Vec<unbound_devtools::DevToolsSelectableSpan>,
    pub(crate) context_menu_rect: Rect,
    pub(crate) context_menu_item_rects: Vec<Rect>,
    pub(crate) context_submenu_rect: Option<Rect>,
    pub(crate) context_submenu_item_rects: Vec<Rect>,
    pub(crate) scroll_areas: Vec<unbound_widgets::scroll::ScrollableArea>,
    /// 面板子控件发射的无障碍节点（如 `emit_splitter_bar` 产出的 `Role::Splitter`）。
    pub(crate) sub_a11y: Vec<(u64, unbound_a11y::A11yNode)>,
    /// 本帧聚焦 DevTools 节点的逻辑矩形（供平台层同步 `set_ime_cursor_area`）。
    pub(crate) focused_rect: Option<Rect>,
}

/// 为 `Frame` 双预览槽位对称附加 64B `GpuInspectorParams`（深度重映射与 HDR ToneMap，Docked/Undocked 共用）。
pub(crate) fn attach_frame_preview_inspector_params(
    devtools: &unbound_devtools::DevToolsState,
    preview_slots: &[Option<unbound_gpu::PreviewSlotBinding>; 2],
    preview_primitive_indices: &[Option<usize>; 2],
    dst_primitives: &[GpuPrimitiveInstance],
    dst_payloads: &mut [unbound_gpu::GpuPayload],
    dst_inspector_params: &mut Vec<unbound_gpu::GpuInspectorParams>,
) {
    if devtools.active_panel != unbound_devtools::DevToolsPanel::Frame {
        return;
    }
    for slot_idx in 0..2 {
        let Some(slot) = preview_slots[slot_idx].as_ref() else {
            continue;
        };
        let Some(prim_idx) = preview_primitive_indices[slot_idx] else {
            continue;
        };
        let Some(prim) = dst_primitives.get(prim_idx) else {
            continue;
        };
        let Some(payload) = dst_payloads.get_mut(prim.extra_payload_idx as usize) else {
            continue;
        };
        if payload.image_extended_inspector_idx().is_some() {
            continue;
        }
        let is_linear = (payload.flags & unbound_gpu::data::IMAGE_FLAG_LINEAR_SOURCE) != 0;
        let params = devtools
            .frame
            .texture
            .to_gpu_inspector_params(slot.is_depth, is_linear);
        let idx = u32::try_from(dst_inspector_params.len()).unwrap_or(u32::MAX);
        dst_inspector_params.push(params);
        *payload = payload.with_extended_inspector_idx(idx);
    }
}

/// 将 [`unbound_devtools::DevToolsPanelOutput`] 统一合流至目标图元/载荷/裁剪/热区/检视器参数列表（停靠与独立窗口共用）：
/// 1. 使用 `WidgetOutput::primitive_uses_payload` 重定位全部载荷索引（覆盖 `Glyph`/`GlyphColor`/`Image`/`CHECKERBOARD`/渐变等）；
/// 2. 对称重定位 `GpuInspectorParams` 扩展索引，确保深度重映射与 HDR ToneMap 在 Docked 与 Undocked 100% 等价；
/// 3. 完整合流 `clips` 与 `overlays`，保留图元已有局部裁剪并仅对未裁剪的树/详情区图元注入区域裁剪；
/// 4. 透传 `scroll_areas` 供统一 8 区滚轮与滚动条交互内核消费；
/// 5. 强制消费 `#[must_use]` [`unbound_devtools::FocusPayload`]，回放 `FocusEmit` 到目标 `FocusTree`
///    并在 `focus_visible` 激活时执行无头 Focus Adorner Pass 发射双层 `SubElement::FocusRing`。
#[allow(clippy::too_many_arguments)]
pub(crate) fn merge_devtools_panel_output(
    mut panel_out: unbound_devtools::DevToolsPanelOutput,
    dst_primitives: &mut Vec<GpuPrimitiveInstance>,
    dst_payloads: &mut Vec<unbound_gpu::GpuPayload>,
    dst_clips: &mut Vec<GpuClipNode>,
    dst_regions: &mut Vec<unbound_input::HitRegion>,
    dst_inspector_params: &mut Vec<unbound_gpu::GpuInspectorParams>,
    focus_tree: &mut unbound_input::FocusTree,
    focus_manager: &mut unbound_input::FocusManager,
) -> MergedDevToolsPanel {
    let prim_base = dst_primitives.len();
    let clip_base = u32::try_from(dst_clips.len()).unwrap_or(CLIP_NONE.saturating_sub(1));
    dst_clips.extend(panel_out.output.clips);

    let tree_clip_idx =
        if panel_out.tree_clip_rect.size.x > 0.0 && panel_out.tree_clip_rect.size.y > 0.0 {
            let r = panel_out.tree_clip_rect;
            let idx = dst_clips.len() as u32;
            dst_clips.push(GpuClipNode::from_aabb([
                r.origin.x,
                r.origin.y,
                r.max().x,
                r.max().y,
            ]));
            idx
        } else {
            CLIP_NONE
        };
    let detail_clip_idx =
        if panel_out.detail_clip_rect.size.x > 0.0 && panel_out.detail_clip_rect.size.y > 0.0 {
            let r = panel_out.detail_clip_rect;
            let idx = dst_clips.len() as u32;
            dst_clips.push(GpuClipNode::from_aabb([
                r.origin.x,
                r.origin.y,
                r.max().x,
                r.max().y,
            ]));
            idx
        } else {
            CLIP_NONE
        };

    if !panel_out.output.inspector_params.is_empty() {
        let inspector_base = u32::try_from(dst_inspector_params.len()).unwrap_or(u32::MAX);
        if inspector_base != 0 {
            for payload in &mut panel_out.output.payloads {
                if let Some(idx) = payload.image_extended_inspector_idx() {
                    *payload =
                        payload.with_extended_inspector_idx(idx.saturating_add(inspector_base));
                }
            }
            for ov in &mut panel_out.output.overlays {
                for payload in &mut ov.payloads {
                    if let Some(idx) = payload.image_extended_inspector_idx() {
                        *payload =
                            payload.with_extended_inspector_idx(idx.saturating_add(inspector_base));
                    }
                }
            }
        }
        dst_inspector_params.extend(panel_out.output.inspector_params);
    }

    let payload_base = u32::try_from(dst_payloads.len()).unwrap_or(u32::MAX);
    dst_payloads.extend(panel_out.output.payloads);

    for (idx, mut prim) in panel_out.output.primitives.into_iter().enumerate() {
        if payload_base != 0 && unbound_widgets::WidgetOutput::primitive_uses_payload(&prim) {
            prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
        }
        if prim.clip_idx != CLIP_NONE {
            if clip_base != 0 {
                prim.clip_idx = prim.clip_idx.saturating_add(clip_base);
            }
        } else if panel_out.tree_primitive_range.contains(&idx) {
            prim.clip_idx = tree_clip_idx;
        } else if panel_out.detail_primitive_range.contains(&idx) {
            prim.clip_idx = detail_clip_idx;
        }
        dst_primitives.push(prim);
    }

    if let Some(hit) = panel_out.output.hit {
        dst_regions.push(hit);
    }
    dst_regions.extend(panel_out.output.sub_hits);

    for ov in panel_out.output.overlays {
        let ov_payload_base = u32::try_from(dst_payloads.len()).unwrap_or(u32::MAX);
        dst_payloads.extend(ov.payloads);
        for mut prim in ov.primitives {
            if ov_payload_base != 0 && unbound_widgets::WidgetOutput::primitive_uses_payload(&prim)
            {
                prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(ov_payload_base);
            }
            if clip_base != 0 && prim.clip_idx != CLIP_NONE {
                prim.clip_idx = prim.clip_idx.saturating_add(clip_base);
            }
            dst_primitives.push(prim);
        }
        dst_regions.extend(ov.hits);
    }

    let focused_rect = crate::devtools_input_host::replay_devtools_focus_and_emit_adorner(
        panel_out.focus_payload,
        focus_tree,
        focus_manager,
        dst_primitives,
        dst_clips,
    );

    MergedDevToolsPanel {
        vram_preview_primitive_index: panel_out
            .vram_preview_primitive_index
            .map(|rel_idx| prim_base + rel_idx),
        vram_preview_binding: panel_out.vram_preview_binding,
        preview_slots: panel_out.preview_slots,
        preview_primitive_indices: [
            panel_out.preview_primitive_indices[0].map(|rel| prim_base + rel),
            panel_out.preview_primitive_indices[1].map(|rel| prim_base + rel),
        ],
        layout: panel_out.layout,
        tree_content_height: panel_out.tree_content_height,
        detail_content_height: panel_out.detail_content_height,
        frame_events_content_height: panel_out.frame_events_content_height,
        frame_inspector_content_height: panel_out.frame_inspector_content_height,
        frame_layout: panel_out.frame_layout,
        selectable_spans: panel_out.selectable_spans,
        context_menu_rect: panel_out.context_menu_rect,
        context_menu_item_rects: panel_out.context_menu_item_rects,
        context_submenu_rect: panel_out.context_submenu_rect,
        context_submenu_item_rects: panel_out.context_submenu_item_rects,
        scroll_areas: panel_out.output.scroll_areas.into_vec(),
        sub_a11y: panel_out.output.sub_a11y.into_vec(),
        focused_rect,
    }
}

/// 读取 DevTools 6 个可滚动区域中指定 `owner_key` 的当前纵向偏移。
fn devtools_scroll_offset_y(
    devtools: &unbound_devtools::DevToolsState,
    owner_key: u64,
    max_scroll: f32,
) -> Option<f32> {
    if owner_key == unbound_devtools::devtools_tree_scroll_key() {
        Some(devtools.tree_scroll.offset().y.clamp(0.0, max_scroll))
    } else if owner_key == unbound_devtools::devtools_detail_scroll_key() {
        Some(devtools.detail_scroll.offset().y.clamp(0.0, max_scroll))
    } else if owner_key == unbound_devtools::devtools_console_scroll_key() {
        Some(if devtools.console_follow_tail {
            max_scroll
        } else {
            devtools.console_scroll.offset().y.clamp(0.0, max_scroll)
        })
    } else if owner_key == unbound_devtools::devtools_perf_scroll_key() {
        let cur = if devtools.perf_scroll_y.is_finite() {
            devtools.perf_scroll_y
        } else {
            0.0
        };
        Some(cur.clamp(0.0, max_scroll))
    } else if owner_key == unbound_devtools::devtools_vram_list_scroll_key() {
        Some(devtools.vram.list_scroll.offset().y.clamp(0.0, max_scroll))
    } else if owner_key == unbound_devtools::devtools_vram_props_scroll_key() {
        Some(devtools.vram.props_scroll.offset().y.clamp(0.0, max_scroll))
    } else if owner_key == unbound_devtools::devtools_frame_events_scroll_key() {
        Some(
            devtools
                .frame
                .events_scroll
                .offset()
                .y
                .clamp(0.0, max_scroll),
        )
    } else if owner_key == unbound_devtools::devtools_frame_inspector_scroll_key() {
        Some(
            devtools
                .frame
                .inspector_scroll
                .offset()
                .y
                .clamp(0.0, max_scroll),
        )
    } else {
        None
    }
}

/// 写入 DevTools 6 个可滚动区域中指定 `owner_key` 的纵向偏移，并维护 Console 尾部跟随状态。
fn set_devtools_scroll_offset_y(
    devtools: &mut unbound_devtools::DevToolsState,
    owner_key: u64,
    next_y: f32,
    max_scroll: f32,
    step_y: Option<f32>,
) -> bool {
    let clamped = next_y.clamp(0.0, max_scroll);
    if owner_key == unbound_devtools::devtools_tree_scroll_key() {
        let changed = (devtools.tree_scroll.offset().y - clamped).abs() > 1e-3;
        devtools
            .tree_scroll
            .set_offset_unclamped(Vec2::new(0.0, clamped));
        changed
    } else if owner_key == unbound_devtools::devtools_detail_scroll_key() {
        let changed = (devtools.detail_scroll.offset().y - clamped).abs() > 1e-3;
        devtools
            .detail_scroll
            .set_offset_unclamped(Vec2::new(0.0, clamped));
        changed
    } else if owner_key == unbound_devtools::devtools_console_scroll_key() {
        let prev_follow = devtools.console_follow_tail;
        let prev_y = devtools.console_scroll.offset().y;
        devtools
            .console_scroll
            .set_offset_unclamped(Vec2::new(0.0, clamped));
        if step_y.is_some_and(|s| s < 0.0) || (max_scroll - clamped) > 4.0 {
            devtools.console_follow_tail = false;
        } else if (max_scroll - clamped) <= 4.0 {
            devtools.console_follow_tail = true;
        }
        (prev_y - clamped).abs() > 1e-3 || prev_follow != devtools.console_follow_tail
    } else if owner_key == unbound_devtools::devtools_perf_scroll_key() {
        let changed = (devtools.perf_scroll_y - clamped).abs() > 1e-3;
        devtools.perf_scroll_y = clamped;
        changed
    } else if owner_key == unbound_devtools::devtools_vram_list_scroll_key() {
        let changed = (devtools.vram.list_scroll.offset().y - clamped).abs() > 1e-3;
        devtools
            .vram
            .list_scroll
            .set_offset_unclamped(Vec2::new(0.0, clamped));
        changed
    } else if owner_key == unbound_devtools::devtools_vram_props_scroll_key() {
        let changed = (devtools.vram.props_scroll.offset().y - clamped).abs() > 1e-3;
        devtools
            .vram
            .props_scroll
            .set_offset_unclamped(Vec2::new(0.0, clamped));
        changed
    } else if owner_key == unbound_devtools::devtools_frame_events_scroll_key() {
        let changed = (devtools.frame.events_scroll.offset().y - clamped).abs() > 1e-3;
        devtools
            .frame
            .events_scroll
            .set_offset_unclamped(Vec2::new(0.0, clamped));
        changed
    } else if owner_key == unbound_devtools::devtools_frame_inspector_scroll_key() {
        let changed = (devtools.frame.inspector_scroll.offset().y - clamped).abs() > 1e-3;
        devtools
            .frame
            .inspector_scroll
            .set_offset_unclamped(Vec2::new(0.0, clamped));
        changed
    } else {
        false
    }
}

/// 基于指定面板布局对 [`unbound_devtools::DevToolsState`] 的树区或详情区执行滚轮滚动；
/// 返回 `true` 表示指针落于面板内且事件已被消费。
#[cfg(test)]
fn apply_devtools_wheel_to_state(
    devtools: &mut unbound_devtools::DevToolsState,
    pos: Vec2,
    delta: Vec2,
    layout: unbound_devtools::DevToolsPanelLayout,
    tree_content_height: f32,
    detail_content_height: f32,
) -> bool {
    apply_devtools_wheel_to_state_with_areas(
        devtools,
        pos,
        delta,
        layout,
        tree_content_height,
        detail_content_height,
        &[],
    )
}

/// 基于最近一帧发射的统一 `scroll_areas`（为空时按布局真源回退）执行 6 区滚轮滚动；
/// 返回 `true` 表示指针落于面板内且事件已被消费。
fn apply_devtools_wheel_to_state_with_areas(
    devtools: &mut unbound_devtools::DevToolsState,
    pos: Vec2,
    delta: Vec2,
    layout: unbound_devtools::DevToolsPanelLayout,
    tree_content_height: f32,
    detail_content_height: f32,
    scroll_areas: &[unbound_widgets::scroll::ScrollableArea],
) -> bool {
    if !layout.panel_rect.contains_point(pos) {
        return false;
    }

    let step_y = -delta.y * 44.0;
    if !step_y.is_finite() {
        return true;
    }

    // 0. 顶栏 Tabs 溢出水平滚轮滚动（横向滚轮优先，纵向滚轮映射为水平偏移）。
    if layout.toolbar_rect.contains_point(pos) {
        let tabs_rect = unbound_devtools::estimate_panel_tabs_rect(layout.toolbar_rect, devtools);
        if tabs_rect.contains_point(pos) {
            let scroll_delta = if delta.x.is_finite() && delta.x.abs() > 1e-4 {
                -delta.x * 44.0
            } else {
                step_y
            };
            if scroll_delta != 0.0 {
                let (tabs_desc, _) = unbound_devtools::build_panel_tabs_desc(
                    tabs_rect,
                    layout.toolbar_rect.size.x,
                    devtools,
                    0,
                    0,
                );
                let _ = devtools
                    .panel_tabs_state
                    .scroll_by(&tabs_desc, scroll_delta);
            }
            return true;
        }
    }

    // 1. 优先消费最近一帧面板发射产出的统一 `scroll_areas` 真源（精准匹配 list_viewport / props_body_rect，并同步水平滚动）。
    if let Some(area) = scroll_areas
        .iter()
        .rev()
        .find(|a| a.viewport.contains_point(pos))
    {
        let desc = area.to_scroll_view_desc();
        let max_off = desc.max_offset();
        let step_x = if delta.x.is_finite() {
            -delta.x * 44.0
        } else {
            0.0
        };
        if step_x != 0.0
            && max_off.x > 0.0
            && let Some(cur_xy) = devtools.tree_scroll_offset_xy(area.id)
        {
            let _ = devtools.set_tree_scroll_offset_x(area.id, cur_xy.x + step_x, max_off.x);
        }
        let max_scroll = max_off.y;
        if let Some(cur_y) = devtools_scroll_offset_y(devtools, area.id, max_scroll) {
            let _ = set_devtools_scroll_offset_y(
                devtools,
                area.id,
                cur_y + step_y,
                max_scroll,
                Some(step_y),
            );
            return true;
        }
    }

    // 1.5 Frame 面板画布内滚轮锚定缩放（事件树与检查器滚动已由上方 8 区 scroll_areas 消费）。
    if devtools.active_panel == unbound_devtools::DevToolsPanel::Frame {
        let fl = unbound_devtools::compute_frame_panel_layout(&layout, devtools, false);
        if fl.canvas_pane_rect.contains_point(pos) {
            let canvas_center = Vec2::new(
                fl.canvas_pane_rect.origin.x + fl.canvas_pane_rect.size.x * 0.5,
                fl.canvas_pane_rect.origin.y + fl.canvas_pane_rect.size.y * 0.5,
            );
            let cursor_rel = pos - canvas_center;
            let factor = if delta.y.is_finite() {
                1.15_f32.powf(delta.y.clamp(-4.0, 4.0))
            } else {
                1.0
            };
            devtools.apply_action(
                unbound_devtools::DevToolsAction::FrameTexZoomAt { factor, cursor_rel },
                layout.panel_rect.size,
            );
            return true;
        }
        return true;
    }

    // 2. VRAM 面板特殊区处理：表头/属性标题条内滚轮仍路由至对应列表/属性区，预览画布区执行缩放。
    if devtools.active_panel == unbound_devtools::DevToolsPanel::Vram {
        let props_rect = unbound_devtools::vram_props_area_rect(&layout);
        let props_body = unbound_devtools::vram_props_body_rect(&layout);
        if layout.tree_rect.contains_point(pos) {
            let max_scroll = scroll_areas
                .iter()
                .find(|a| a.id == unbound_devtools::devtools_vram_list_scroll_key())
                .map(|a| a.to_scroll_view_desc().max_offset().y)
                .unwrap_or_else(|| {
                    let header_h =
                        if devtools.vram.view_mode == unbound_devtools::VramViewMode::List {
                            22.0
                        } else {
                            0.0
                        };
                    let list_vp = Rect::new(
                        layout.tree_rect.origin.x,
                        layout.tree_rect.origin.y + header_h,
                        layout.tree_rect.size.x,
                        (layout.tree_rect.size.y - header_h).max(0.0),
                    );
                    devtools
                        .vram_list_scrollable_area(
                            unbound_devtools::devtools_vram_list_scroll_key(),
                            list_vp,
                            tree_content_height,
                        )
                        .to_scroll_view_desc()
                        .max_offset()
                        .y
                });
            if let Some(cur_y) = devtools_scroll_offset_y(
                devtools,
                unbound_devtools::devtools_vram_list_scroll_key(),
                max_scroll,
            ) {
                let _ = set_devtools_scroll_offset_y(
                    devtools,
                    unbound_devtools::devtools_vram_list_scroll_key(),
                    cur_y + step_y,
                    max_scroll,
                    Some(step_y),
                );
            }
        } else if props_rect.contains_point(pos) {
            let max_scroll = scroll_areas
                .iter()
                .find(|a| a.id == unbound_devtools::devtools_vram_props_scroll_key())
                .map(|a| a.to_scroll_view_desc().max_offset().y)
                .unwrap_or_else(|| {
                    devtools
                        .vram_props_scrollable_area(
                            unbound_devtools::devtools_vram_props_scroll_key(),
                            props_body,
                            detail_content_height,
                        )
                        .to_scroll_view_desc()
                        .max_offset()
                        .y
                });
            if let Some(cur_y) = devtools_scroll_offset_y(
                devtools,
                unbound_devtools::devtools_vram_props_scroll_key(),
                max_scroll,
            ) {
                let _ = set_devtools_scroll_offset_y(
                    devtools,
                    unbound_devtools::devtools_vram_props_scroll_key(),
                    cur_y + step_y,
                    max_scroll,
                    Some(step_y),
                );
            }
        } else if layout.detail_rect.contains_point(pos) {
            let preview_h = (layout.detail_rect.size.y - props_rect.size.y).max(1.0);
            let canvas_center = Vec2::new(
                layout.detail_rect.origin.x + layout.detail_rect.size.x * 0.5,
                layout.detail_rect.origin.y + preview_h * 0.5,
            );
            let cursor_rel = pos - canvas_center;
            let factor = if delta.y.is_finite() {
                1.15_f32.powf(delta.y.clamp(-4.0, 4.0))
            } else {
                1.0
            };
            devtools.apply_action(
                unbound_devtools::DevToolsAction::VramPreviewZoomAt { factor, cursor_rel },
                layout.panel_rect.size,
            );
        }
        return true;
    }

    // 3. 无 `scroll_areas` 缓存时的布局回退（如单元测试直接调用 `apply_devtools_wheel_to_state`）。
    if devtools.active_panel == unbound_devtools::DevToolsPanel::Console {
        if layout.detail_rect.contains_point(pos) {
            let max_scroll = (detail_content_height - layout.detail_rect.size.y).max(0.0);
            if let Some(cur_y) = devtools_scroll_offset_y(
                devtools,
                unbound_devtools::devtools_console_scroll_key(),
                max_scroll,
            ) {
                let _ = set_devtools_scroll_offset_y(
                    devtools,
                    unbound_devtools::devtools_console_scroll_key(),
                    cur_y + step_y,
                    max_scroll,
                    Some(step_y),
                );
            }
        }
        return true;
    }
    if devtools.active_panel == unbound_devtools::DevToolsPanel::Performance {
        if layout.detail_rect.contains_point(pos) {
            let max_scroll = (detail_content_height - layout.detail_rect.size.y).max(0.0);
            if let Some(cur_y) = devtools_scroll_offset_y(
                devtools,
                unbound_devtools::devtools_perf_scroll_key(),
                max_scroll,
            ) {
                let _ = set_devtools_scroll_offset_y(
                    devtools,
                    unbound_devtools::devtools_perf_scroll_key(),
                    cur_y + step_y,
                    max_scroll,
                    Some(step_y),
                );
            }
        }
        return true;
    }
    if layout.tree_rect.contains_point(pos) {
        let max_scroll = devtools
            .tree_scrollable_area(
                unbound_devtools::devtools_tree_scroll_key(),
                layout.tree_rect,
                tree_content_height,
            )
            .to_scroll_view_desc()
            .max_offset()
            .y;
        if let Some(cur_y) = devtools_scroll_offset_y(
            devtools,
            unbound_devtools::devtools_tree_scroll_key(),
            max_scroll,
        ) {
            let _ = set_devtools_scroll_offset_y(
                devtools,
                unbound_devtools::devtools_tree_scroll_key(),
                cur_y + step_y,
                max_scroll,
                Some(step_y),
            );
        }
    } else if layout.detail_rect.contains_point(pos) {
        let max_scroll = devtools
            .detail_scrollable_area(
                unbound_devtools::devtools_detail_scroll_key(),
                layout.detail_rect,
                detail_content_height,
            )
            .to_scroll_view_desc()
            .max_offset()
            .y;
        if let Some(cur_y) = devtools_scroll_offset_y(
            devtools,
            unbound_devtools::devtools_detail_scroll_key(),
            max_scroll,
        ) {
            let _ = set_devtools_scroll_offset_y(
                devtools,
                unbound_devtools::devtools_detail_scroll_key(),
                cur_y + step_y,
                max_scroll,
                Some(step_y),
            );
        }
    }
    true
}

/// 将平台层 [`unbound_platform::PlatformKey`] 转换为 DevTools 独立窗口使用的 [`AppKey`]。
fn translate_platform_key_for_devtools(key: &unbound_platform::PlatformKey) -> AppKey {
    match key {
        unbound_platform::PlatformKey::Named(name) => match name.as_str() {
            "Enter" => AppKey::Enter,
            "Tab" => AppKey::Tab,
            "Backspace" => AppKey::Backspace,
            "Delete" => AppKey::Delete,
            "Escape" => AppKey::Escape,
            "Space" | " " => AppKey::Space,
            "ArrowLeft" => AppKey::Left,
            "ArrowRight" => AppKey::Right,
            "ArrowUp" => AppKey::Up,
            "ArrowDown" => AppKey::Down,
            "Home" => AppKey::Home,
            "End" => AppKey::End,
            "PageUp" => AppKey::PageUp,
            "PageDown" => AppKey::PageDown,
            "ContextMenu" => AppKey::ContextMenu,
            other => {
                if let Some(num) = other.strip_prefix('F').and_then(|s| s.parse::<u8>().ok()) {
                    AppKey::F(num)
                } else {
                    AppKey::Character('\0')
                }
            }
        },
        unbound_platform::PlatformKey::Character(text) => text
            .chars()
            .next()
            .map_or(AppKey::Character('\0'), AppKey::Character),
        unbound_platform::PlatformKey::Other(_) => AppKey::Character('\0'),
    }
}

/// 将 `compare_wipe` 指针坐标按实际纹理绘制矩形 `full_tex_rect` 归一化至 `0.05..=0.95`。
#[must_use]
pub(crate) fn normalize_compare_wipe_x(fl: &unbound_devtools::FramePanelLayout, pos_x: f32) -> f32 {
    let base = if fl.full_tex_rect.size.x > 1.0 {
        fl.full_tex_rect
    } else {
        fl.canvas_pane_rect
    };
    let w = base.size.x.max(1.0);
    ((pos_x - base.origin.x) / w).clamp(0.05, 0.95)
}

/// 根据 `FrozenExternalResourceRef` 语义标签推导所属 VRAM 分类。
#[must_use]
pub(crate) fn infer_vram_category_from_label(label: &str) -> unbound_gpu::VramCategory {
    let lower = label.to_ascii_lowercase();
    if lower.contains("video") {
        unbound_gpu::VramCategory::VideoSurface
    } else if lower.contains("viewport") {
        unbound_gpu::VramCategory::CustomViewport
    } else if lower.contains("backdrop") || lower.contains("blur") {
        unbound_gpu::VramCategory::BackdropBlur
    } else if lower.contains("glyph") {
        unbound_gpu::VramCategory::GlyphAtlas
    } else if lower.contains("tile") {
        unbound_gpu::VramCategory::TileAtlas
    } else if lower.contains("bc7") {
        unbound_gpu::VramCategory::Bc7Atlas
    } else if lower.contains("image") || lower.contains("atlas") {
        unbound_gpu::VramCategory::ImageAtlas
    } else {
        unbound_gpu::VramCategory::ExternalTexture
    }
}

/// 根据录制事件节点构造离屏重放目标，并在无图元事件处于帧中后段时回退到前一图元。
fn resolve_replay_target_for_event(ev: &unbound_gpu::PassEventNode) -> unbound_gpu::ReplayTarget {
    if ev.primitive_count > 0 {
        let up_to_index = ev
            .primitive_start
            .saturating_add(ev.primitive_count)
            .saturating_sub(1);
        unbound_gpu::ReplayTarget::PrimitiveStep { up_to_index }
    } else if ev.primitive_start > 0 {
        unbound_gpu::ReplayTarget::PrimitiveStep {
            up_to_index: ev.primitive_start.saturating_sub(1),
        }
    } else {
        unbound_gpu::ReplayTarget::FullFrame
    }
}

/// 将已捕获的 GPU 纹理（Color 或 Depth）回读为紧凑 RGBA8 像素缓冲。
pub(crate) fn readback_captured_texture_to_rgba8(
    gpu: &unbound_gpu::device::Gpu,
    tex: &unbound_gpu::capture::CapturedRtTexture,
) -> Result<(u32, u32, Vec<u8>), String> {
    let width = tex.meta.width.max(1);
    let height = tex.meta.height.max(1);
    if tex.meta.is_depth {
        let depths = tex.readback_depth_f32(gpu).map_err(|err| err.to_string())?;
        let rgba = crate::control_plane::render_handlers::depth_f32_to_grayscale_rgba8(&depths);
        Ok((width, height, rgba))
    } else {
        let is_bgra = matches!(
            tex.meta.format,
            unbound_gpu::vk::Format::B8G8R8A8_SRGB | unbound_gpu::vk::Format::B8G8R8A8_UNORM
        );
        let mut bytes = tex
            .readback_color_bytes(gpu)
            .map_err(|err| err.to_string())?;
        if is_bgra {
            for px in bytes.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
        }
        Ok((width, height, bytes))
    }
}

#[cfg(test)]
mod tests {
    use unbound_devtools::{
        DevToolsSelectableSpan, DevToolsSpanClickRecord, DevToolsSpanSection, DevToolsState,
        DevToolsTextSelection, compute_panel_layout,
    };
    use unbound_math::{Rect, Vec2};
    use unbound_platform::PlatformKey;

    use unbound_gpu::{GpuClipNode, GpuPrimitiveInstance, ManagedExternalTextureDesc};

    use super::{
        apply_devtools_wheel_to_state, apply_devtools_wheel_to_state_with_areas,
        merge_devtools_panel_output, translate_platform_key_for_devtools,
        update_text_selection_drag_state,
    };
    use crate::{
        AppContext, AppEvent, AppKey, AppRuntime, EventOutcome, PointerButton, ViewBuilder,
        WindowCommand,
    };

    #[test]
    fn translate_platform_key_maps_named_navigation_and_function_keys() {
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("Enter".to_owned())),
            AppKey::Enter
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("Tab".to_owned())),
            AppKey::Tab
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("Backspace".to_owned())),
            AppKey::Backspace
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("Delete".to_owned())),
            AppKey::Delete
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("Escape".to_owned())),
            AppKey::Escape
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("Space".to_owned())),
            AppKey::Space
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named(" ".to_owned())),
            AppKey::Space
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("ArrowLeft".to_owned())),
            AppKey::Left
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("ArrowRight".to_owned())),
            AppKey::Right
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("ArrowUp".to_owned())),
            AppKey::Up
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("ArrowDown".to_owned())),
            AppKey::Down
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("Home".to_owned())),
            AppKey::Home
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("End".to_owned())),
            AppKey::End
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("PageUp".to_owned())),
            AppKey::PageUp
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("PageDown".to_owned())),
            AppKey::PageDown
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("F1".to_owned())),
            AppKey::F(1)
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("F12".to_owned())),
            AppKey::F(12)
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("F999".to_owned())),
            AppKey::Character('\0')
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("Unknown".to_owned())),
            AppKey::Character('\0')
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Character("a".to_owned())),
            AppKey::Character('a')
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Character("xy".to_owned())),
            AppKey::Character('x')
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Character(String::new())),
            AppKey::Character('\0')
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Other(42)),
            AppKey::Character('\0')
        );
    }

    #[test]
    fn apply_devtools_wheel_isolates_outside_panel_tree_and_detail() {
        let mut state = DevToolsState::new();
        let layout = compute_panel_layout(&state, Vec2::new(1280.0, 800.0));

        // 面板外滚轮不消费、不改动任何滚动偏移。
        let consumed_outside = apply_devtools_wheel_to_state(
            &mut state,
            Vec2::new(10.0, 10.0),
            Vec2::new(0.0, -1.0),
            layout,
            2000.0,
            2000.0,
        );
        assert!(!consumed_outside);
        assert!(state.tree_scroll.offset().y.abs() < 1e-6);
        assert!(state.detail_scroll.offset().y.abs() < 1e-6);

        // 树区内滚轮仅推进 tree_scroll，不影响 detail_scroll。
        let consumed_tree = apply_devtools_wheel_to_state(
            &mut state,
            layout.tree_rect.center(),
            Vec2::new(0.0, -1.0),
            layout,
            2000.0,
            2000.0,
        );
        assert!(consumed_tree);
        let tree_y = state.tree_scroll.offset().y;
        assert!(tree_y > 0.0);
        assert!(state.detail_scroll.offset().y.abs() < 1e-6);

        // 详情区内滚轮仅推进 detail_scroll，不改变 tree_scroll。
        let consumed_detail = apply_devtools_wheel_to_state(
            &mut state,
            layout.detail_rect.center(),
            Vec2::new(0.0, -1.0),
            layout,
            2000.0,
            2000.0,
        );
        assert!(consumed_detail);
        assert!((state.tree_scroll.offset().y - tree_y).abs() < 1e-6);
        let detail_y = state.detail_scroll.offset().y;
        assert!(detail_y > 0.0);

        // 面板内工具栏区域仍消费滚轮防止穿透宿主，但不改动两个滚动区。
        let consumed_toolbar = apply_devtools_wheel_to_state(
            &mut state,
            layout.toolbar_rect.center(),
            Vec2::new(0.0, -1.0),
            layout,
            2000.0,
            2000.0,
        );
        assert!(consumed_toolbar);
        assert!((state.tree_scroll.offset().y - tree_y).abs() < 1e-6);
        assert!((state.detail_scroll.offset().y - detail_y).abs() < 1e-6);
    }

    #[test]
    fn update_text_selection_drag_state_updates_focus_and_clears_click_record() {
        let mut state = DevToolsState::new();
        state.selectable_spans.push(DevToolsSelectableSpan {
            id: 7,
            rect: Rect::new(100.0, 20.0, 40.0, 16.0),
            text: "abcd".to_owned(),
            key_label: None,
            value_text: None,
            tab_section: DevToolsSpanSection::StylesProperty,
            char_xs: vec![0.0, 10.0, 20.0, 30.0, 40.0],
        });
        state.text_selection = Some(DevToolsTextSelection {
            span_id: 7,
            anchor: 1,
            focus: 1,
            dragging: true,
        });
        state.last_span_click = Some(DevToolsSpanClickRecord {
            span_id: 7,
            time_ms: 100,
        });

        // 焦点未变化时返回 false 且保留双击计时记录。
        assert!(!update_text_selection_drag_state(&mut state, 110.0));
        assert!(state.last_span_click.is_some());

        // 拖至第 3 个字符边界时推进 focus 并清空双击记录。
        assert!(update_text_selection_drag_state(&mut state, 130.0));
        assert_eq!(
            state.text_selection,
            Some(DevToolsTextSelection {
                span_id: 7,
                anchor: 1,
                focus: 3,
                dragging: true,
            })
        );
        assert!(state.last_span_click.is_none());
    }

    #[test]
    fn single_channel_r8_format_rejects_rgba8_and_accepts_r8() {
        assert!(unbound_gpu::vram_format_is_single_channel_r8("R8_UNORM"));
        assert!(unbound_gpu::vram_format_is_single_channel_r8(
            "VK_FORMAT_R8_UNORM"
        ));
        assert!(unbound_gpu::vram_format_is_single_channel_r8("R8_SRGB"));
        assert!(unbound_gpu::vram_format_is_single_channel_r8("r8_unorm"));
        assert!(unbound_gpu::vram_format_is_single_channel_r8("R8"));
        assert!(!unbound_gpu::vram_format_is_single_channel_r8(
            "R8G8B8A8_UNORM"
        ));
        assert!(!unbound_gpu::vram_format_is_single_channel_r8(
            "VK_FORMAT_R8G8B8A8_SRGB"
        ));
        assert!(!unbound_gpu::vram_format_is_single_channel_r8("R8G8_UNORM"));
        assert!(!unbound_gpu::vram_format_is_single_channel_r8(
            "B8G8R8A8_UNORM"
        ));
    }

    #[test]
    fn merge_devtools_panel_output_relocates_image_payloads_clips_overlays_and_scroll_areas() {
        let mut out = unbound_widgets::WidgetOutput::default();
        // 插入一个 Image 图元与 1 条载荷，模拟显存预览/棋盘格载荷重定位。
        let mut img_prim = GpuPrimitiveInstance::default();
        img_prim.prim_type_and_flags =
            (img_prim.prim_type_and_flags & 0xFFFF_0000) | (unbound_gpu::PrimType::Image as u32);
        img_prim.extra_payload_idx = 0;
        img_prim.clip_idx = 0;
        out.primitives.push(img_prim);
        out.payloads.push(unbound_gpu::GpuPayload::default());
        out.clips
            .push(GpuClipNode::from_aabb([0.0, 0.0, 100.0, 100.0]));

        // 插入一个浮层（带自有 Image 图元与载荷）。
        let mut ov_prim = GpuPrimitiveInstance::default();
        ov_prim.prim_type_and_flags =
            (ov_prim.prim_type_and_flags & 0xFFFF_0000) | (unbound_gpu::PrimType::Image as u32);
        ov_prim.extra_payload_idx = 0;
        let mut ov = unbound_widgets::OverlaySurface::default();
        ov.primitives.push(ov_prim);
        ov.payloads.push(unbound_gpu::GpuPayload::default());
        out.overlays.push(ov);

        let area = unbound_widgets::scroll::ScrollableArea::vertical(
            unbound_devtools::devtools_vram_list_scroll_key(),
            Rect::new(0.0, 22.0, 300.0, 178.0),
            600.0,
            unbound_widgets::scroll::ScrollPersistence::Ephemeral,
        );
        out.scroll_areas.push(area.clone());

        let panel_out = unbound_devtools::DevToolsPanelOutput {
            output: out,
            layout: unbound_devtools::DevToolsPanelLayout::default(),
            tree_clip_rect: Rect::ZERO,
            detail_clip_rect: Rect::ZERO,
            tree_primitive_range: 0..0,
            detail_primitive_range: 0..0,
            tree_content_height: 600.0,
            detail_content_height: 0.0,
            selectable_spans: Vec::new(),
            context_menu_rect: Rect::ZERO,
            context_menu_item_rects: Vec::new(),
            context_submenu_rect: None,
            context_submenu_item_rects: Vec::new(),
            vram_preview_binding: None,
            vram_preview_primitive_index: Some(0),
            preview_slots: [None, None],
            preview_primitive_indices: [Some(0), None],
            frame_events_content_height: 0.0,
            frame_inspector_content_height: 0.0,
            frame_layout: None,
            focus_payload: unbound_devtools::FocusPayload::new(),
        };

        let mut dst_prims = vec![GpuPrimitiveInstance::default(); 2];
        let mut dst_payloads = vec![unbound_gpu::GpuPayload::default(); 5];
        let mut dst_clips = vec![GpuClipNode::from_aabb([0.0, 0.0, 10.0, 10.0]); 3];
        let mut dst_regions = Vec::new();
        let mut focus_tree = unbound_input::FocusTree::new();
        let mut focus_manager = unbound_input::FocusManager::default();

        let mut dst_inspector_params = Vec::new();
        let merged = merge_devtools_panel_output(
            panel_out,
            &mut dst_prims,
            &mut dst_payloads,
            &mut dst_clips,
            &mut dst_regions,
            &mut dst_inspector_params,
            &mut focus_tree,
            &mut focus_manager,
        );

        assert_eq!(merged.vram_preview_primitive_index, Some(2));
        assert_eq!(dst_prims.len(), 4);
        assert_eq!(dst_prims[2].extra_payload_idx, 5);
        assert_eq!(dst_prims[2].clip_idx, 3);
        assert_eq!(dst_prims[3].extra_payload_idx, 6);
        assert_eq!(merged.scroll_areas.len(), 1);
        assert_eq!(merged.scroll_areas[0].id, area.id);
        assert_eq!(
            merged.scroll_areas[0].persistence,
            unbound_widgets::scroll::ScrollPersistence::Ephemeral
        );
    }

    #[test]
    fn vram_list_wheel_uses_list_viewport_and_props_uses_body_rect() {
        let mut dt = unbound_devtools::DevToolsState::new();
        dt.open = true;
        dt.active_panel = unbound_devtools::DevToolsPanel::Vram;
        dt.vram.view_mode = unbound_devtools::VramViewMode::List;
        let layout = unbound_devtools::compute_panel_layout(&dt, Vec2::new(1200.0, 800.0));

        // 内容高度刚好超过减去 22px 表头后的 list_viewport 10px，但小于完整 tree_rect.size.y。
        let list_vp_h = (layout.tree_rect.size.y - 22.0).max(1.0);
        let list_area = dt.vram_list_scrollable_area(
            unbound_devtools::devtools_vram_list_scroll_key(),
            Rect::new(
                layout.tree_rect.origin.x,
                layout.tree_rect.origin.y + 22.0,
                layout.tree_rect.size.x,
                list_vp_h,
            ),
            list_vp_h + 10.0,
        );
        let props_body = unbound_devtools::vram_props_body_rect(&layout);
        let props_area = dt.vram_props_scrollable_area(
            unbound_devtools::devtools_vram_props_scroll_key(),
            props_body,
            props_body.size.y + 20.0,
        );
        let areas = vec![list_area, props_area];

        let list_pos = Vec2::new(
            layout.tree_rect.origin.x + 20.0,
            layout.tree_rect.origin.y + 40.0,
        );
        assert!(apply_devtools_wheel_to_state_with_areas(
            &mut dt,
            list_pos,
            Vec2::new(0.0, -1.0),
            layout,
            list_vp_h + 10.0,
            props_body.size.y + 20.0,
            &areas,
        ));
        assert!(
            (dt.vram.list_scroll.offset().y - 10.0).abs() < 1e-3,
            "vram list must scroll full 10px overflow past 22px header"
        );

        let props_pos = Vec2::new(props_body.origin.x + 20.0, props_body.origin.y + 16.0);
        assert!(apply_devtools_wheel_to_state_with_areas(
            &mut dt,
            props_pos,
            Vec2::new(0.0, -1.0),
            layout,
            list_vp_h + 10.0,
            props_body.size.y + 20.0,
            &areas,
        ));
        assert!(
            (dt.vram.props_scroll.offset().y - 20.0).abs() < 1e-3,
            "vram props must scroll full 20px overflow using body_rect"
        );
    }

    #[test]
    fn upload_external_texture_labeled_sets_debug_label() {
        let mut hub = crate::assets::AssetHub::new();
        let desc = ManagedExternalTextureDesc::new(2, 2, true);
        let handle = hub.upload_external_texture_labeled("Hero Banner", desc, vec![255; 16]);
        assert_eq!(hub.external_texture_label(handle), Some("Hero Banner"));
    }

    #[test]
    fn frame_1862_helpers_normalize_wipe_and_infer_vram_category() {
        use crate::devtools_host::{infer_vram_category_from_label, normalize_compare_wipe_x};
        let fl = unbound_devtools::FramePanelLayout {
            canvas_pane_rect: Rect::new(100.0, 0.0, 400.0, 300.0),
            full_tex_rect: Rect::new(200.0, 20.0, 200.0, 200.0),
            ..Default::default()
        };
        assert!((normalize_compare_wipe_x(&fl, 200.0) - 0.05).abs() < 1e-4);
        assert!((normalize_compare_wipe_x(&fl, 300.0) - 0.5).abs() < 1e-4);
        assert!((normalize_compare_wipe_x(&fl, 400.0) - 0.95).abs() < 1e-4);
        assert!((normalize_compare_wipe_x(&fl, 50.0) - 0.05).abs() < 1e-4);
        assert!((normalize_compare_wipe_x(&fl, 500.0) - 0.95).abs() < 1e-4);

        assert_eq!(
            infer_vram_category_from_label("custom_viewport_main"),
            unbound_gpu::VramCategory::CustomViewport
        );
        assert_eq!(
            infer_vram_category_from_label("video_frame_0"),
            unbound_gpu::VramCategory::VideoSurface
        );
        assert_eq!(
            infer_vram_category_from_label("backdrop_blur_pass"),
            unbound_gpu::VramCategory::BackdropBlur
        );
    }

    #[test]
    fn resolve_replay_target_for_event_handles_zero_count_boundary() {
        use crate::devtools_host::resolve_replay_target_for_event;
        let make_ev = |primitive_start, primitive_count| unbound_gpu::PassEventNode {
            event_id: 1,
            parent_id: None,
            name: "draw".to_owned(),
            kind: unbound_gpu::PassEventKind::Upload,
            start_mark: None,
            end_mark: None,
            gpu_ms: None,
            primitive_start,
            primitive_count,
            indirect: None,
            rt_snapshot_indices: Vec::new(),
        };
        assert_eq!(
            resolve_replay_target_for_event(&make_ev(10, 4)),
            unbound_gpu::ReplayTarget::PrimitiveStep { up_to_index: 13 }
        );
        assert_eq!(
            resolve_replay_target_for_event(&make_ev(10, 0)),
            unbound_gpu::ReplayTarget::PrimitiveStep { up_to_index: 9 }
        );
        assert_eq!(
            resolve_replay_target_for_event(&make_ev(0, 0)),
            unbound_gpu::ReplayTarget::FullFrame
        );
    }

    #[test]
    fn apply_devtools_wheel_scrolls_narrow_panel_tabs_horizontally() {
        let mut state = DevToolsState::new();
        state.open = true;
        state.dock = unbound_devtools::DevToolsDockSide::Right;
        state.panel_size = 260.0;
        let layout = compute_panel_layout(&state, Vec2::new(1280.0, 800.0));
        let tabs_rect = unbound_devtools::estimate_panel_tabs_rect(layout.toolbar_rect, &state);
        assert!(tabs_rect.size.x > 0.0);

        let before_x = state.panel_tabs_state.scroll_x;
        let consumed = apply_devtools_wheel_to_state(
            &mut state,
            tabs_rect.center(),
            Vec2::new(0.0, -1.0),
            layout,
            2000.0,
            2000.0,
        );
        assert!(consumed);
        assert!(
            state.panel_tabs_state.scroll_x > before_x,
            "wheel over narrow panel tabs must advance horizontal tab scroll_x"
        );
        assert!(state.tree_scroll.offset().y.abs() < 1e-6);
        assert!(state.detail_scroll.offset().y.abs() < 1e-6);
    }

    #[test]
    fn devtools_panel_add_menu_keyboard_loop_works_in_docked_and_undocked_modes() {
        use crate::devtools_input_host::{DevToolsOverlayMenuKind, DevToolsSurfaceMode};
        use crate::{
            AppContext, AppEvent, AppKey, AppRuntime, Application, EventOutcome, Modifiers,
            ViewBuilder,
        };

        struct EmptyApp;
        impl Application for EmptyApp {
            type State = ();
            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::default()
            }
            fn view(&mut self, _state: &Self::State, _view: &mut ViewBuilder<'_>) {}
        }

        for mode in [DevToolsSurfaceMode::Docked, DevToolsSurfaceMode::Undocked] {
            let mut rt = AppRuntime::new(EmptyApp, Vec2::new(1280.0, 800.0));
            rt.inspector.set_enabled(true);
            rt.inspector.devtools_mut().open = true;
            rt.inspector.devtools_mut().dock = match mode {
                DevToolsSurfaceMode::Docked => unbound_devtools::DevToolsDockSide::Right,
                DevToolsSurfaceMode::Undocked => unbound_devtools::DevToolsDockSide::Undocked,
            };
            let _ = rt.frame(0.0);

            // 停靠态先聚焦 DevTools 面板，使仲裁器将浮层键位路由至 PanelAddMenu（与 DockMenu 门禁一致）。
            let _ = rt.handle_devtools_action(
                unbound_devtools::DevToolsAction::FocusSearch(false),
                Vec2::new(1280.0, 800.0),
            );
            // Open PanelAddMenu via action and sync overlay session.
            let _ = rt.handle_devtools_action(
                unbound_devtools::DevToolsAction::TogglePanelAddMenu,
                Vec2::new(1280.0, 800.0),
            );
            assert!(rt.inspector.devtools().panel_add_menu_open);
            let _ = rt.frame(1.0 / 60.0);

            // ArrowDown navigates within PanelAddMenu, Enter toggles the highlighted panel.
            let _ = rt.dispatch_devtools_key_via_arbiter(
                mode,
                AppKey::Down,
                true,
                Modifiers::default(),
            );
            assert_eq!(
                rt.devtools_overlay_session.as_ref().map(|s| s.menu_kind),
                Some(DevToolsOverlayMenuKind::PanelAddMenu)
            );
            // Advance one frame past opened_frame_id first-frame inertia suppression.
            rt.frame_count = rt.frame_count.saturating_add(1);
            let _ = rt.dispatch_devtools_key_via_arbiter(
                mode,
                AppKey::Enter,
                true,
                Modifiers::default(),
            );
            assert!(
                !rt.inspector.devtools().panel_add_menu_open,
                "Enter must confirm and close PanelAddMenu in {mode:?} mode"
            );

            // Re-open and dismiss with Escape.
            let _ = rt.handle_devtools_action(
                unbound_devtools::DevToolsAction::TogglePanelAddMenu,
                Vec2::new(1280.0, 800.0),
            );
            let _ = rt.frame(1.0 / 60.0);
            let _ = rt.dispatch_devtools_key_via_arbiter(
                mode,
                AppKey::Escape,
                true,
                Modifiers::default(),
            );
            assert!(
                !rt.inspector.devtools().panel_add_menu_open,
                "Escape must close PanelAddMenu in {mode:?} mode"
            );
        }
    }

    struct DragTestEmptyApp;
    impl crate::Application for DragTestEmptyApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::default()
        }
        fn view(&mut self, _state: &Self::State, _view: &mut ViewBuilder<'_>) {}
    }

    #[test]
    fn undocked_devtools_toolbar_blank_area_requests_window_drag_and_excludes_buttons() {
        let vp = Vec2::new(960.0, 640.0);
        let mut rt = AppRuntime::new(DragTestEmptyApp, vp);
        rt.inspector.set_enabled(true);
        rt.inspector.devtools_mut().open = true;
        rt.inspector.devtools_mut().dock = unbound_devtools::DevToolsDockSide::Undocked;
        let _ = rt.frame(1.0 / 60.0);
        let mut text_engine = unbound_text::TextEngine::new();
        let mut glyph_cache = unbound_text::GlyphCache::new();
        let _ = rt.render_undocked_devtools_frame(vp, 1.0, &mut text_engine, &mut glyph_cache);

        let layout = unbound_devtools::compute_panel_layout(rt.inspector.devtools(), vp);
        // 扫描工具栏中线，定位仅命中 Panel 背景（非按钮/标签）的真实空白区坐标。
        let blank_pos = (0..((layout.toolbar_rect.size.x as i32) / 4))
            .map(|i| {
                Vec2::new(
                    layout.toolbar_rect.origin.x + 2.0 + (i as f32) * 4.0,
                    layout.toolbar_rect.center().y,
                )
            })
            .find(|&pt| {
                let target = rt
                    .devtools_undocked_router
                    .pick(pt)
                    .and_then(|r| unbound_devtools::decode_devtools_key(r.node));
                matches!(
                    target,
                    None | Some(unbound_devtools::DevToolsHitTarget::Panel)
                )
            })
            .expect("undocked DevTools toolbar must expose a draggable blank area");
        let _ = rt.handle_undocked_devtools_window_event(
            &unbound_platform::PlatformEvent::CursorMoved {
                x: f64::from(blank_pos.x),
                y: f64::from(blank_pos.y),
            },
            vp,
        );
        let _ = rt.handle_undocked_devtools_window_event(
            &unbound_platform::PlatformEvent::MouseInput {
                button: unbound_platform::MouseButton::Left,
                state: unbound_platform::ButtonState::Pressed,
            },
            vp,
        );
        assert!(
            rt.take_pending_devtools_window_drag(),
            "left-clicking undocked DevTools toolbar blank area must request window drag"
        );
        assert!(
            !rt.take_pending_devtools_window_drag(),
            "pending drag flag must be cleared once taken"
        );

        // 点击关闭按钮热区不得触发窗口拖拽。
        let close_pos = Vec2::new(
            layout.toolbar_rect.max().x - 14.0,
            layout.toolbar_rect.center().y,
        );
        let _ = rt.handle_undocked_devtools_window_event(
            &unbound_platform::PlatformEvent::CursorMoved {
                x: f64::from(close_pos.x),
                y: f64::from(close_pos.y),
            },
            vp,
        );
        let _ = rt.handle_undocked_devtools_window_event(
            &unbound_platform::PlatformEvent::MouseInput {
                button: unbound_platform::MouseButton::Left,
                state: unbound_platform::ButtonState::Pressed,
            },
            vp,
        );
        assert!(
            !rt.take_pending_devtools_window_drag(),
            "clicking close button on undocked DevTools toolbar must not request window drag"
        );
    }

    #[test]
    fn docked_devtools_toolbar_blank_area_forwards_host_start_drag() {
        let vp = Vec2::new(1280.0, 800.0);
        let mut rt = AppRuntime::new(DragTestEmptyApp, vp);
        rt.inspector.set_enabled(true);
        rt.inspector.devtools_mut().open = true;
        rt.inspector.devtools_mut().dock = unbound_devtools::DevToolsDockSide::Right;
        let _ = rt.frame(1.0 / 60.0);
        let _ = rt.drain_window_commands();

        let layout = unbound_devtools::compute_panel_layout(rt.inspector.devtools(), vp);
        assert!(
            layout.toolbar_rect.origin.y <= 1.0,
            "right-docked DevTools toolbar sits at top edge"
        );
        let blank_pos = (0..((layout.toolbar_rect.size.x as i32) / 4))
            .map(|i| {
                Vec2::new(
                    layout.toolbar_rect.origin.x + 2.0 + (i as f32) * 4.0,
                    layout.toolbar_rect.center().y,
                )
            })
            .find(|&pt| {
                let target = rt
                    .router
                    .pick(pt)
                    .and_then(|r| unbound_devtools::decode_devtools_key(r.node));
                matches!(
                    target,
                    None | Some(unbound_devtools::DevToolsHitTarget::Panel)
                )
            })
            .expect("docked DevTools toolbar must expose a draggable blank area");
        let _ = rt.pointer_down(blank_pos, PointerButton::Left);
        let cmds = rt.drain_window_commands();
        assert!(
            cmds.contains(&WindowCommand::StartDrag),
            "left-clicking docked DevTools toolbar blank area must forward StartDrag to host, got {cmds:?}"
        );
    }
}
