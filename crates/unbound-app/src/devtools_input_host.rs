//! 检查视图窗口无关输入仲裁、无头焦点合流与热切换原子事务模块（ADR-0087/0108/0109）。
//!
//! 将停靠态（`Docked`）与独立原生窗（`Undocked`）共享的：
//! 1. 无头 [`FocusPayload`] 回放与 `SubElement::FocusRing` Focus Adorner Pass；
//! 2. 窗口无关 Step 2–5 [`InputArbiter`] 键盘分发驱动器（含跨面板严格隔离）；
//! 3. 停靠态与独立窗双态 IME `Preedit`/`Enabled`/`Disabled`/`Commit` 消费与光标区换算；
//! 4. 停靠↔独立窗热切换原子清栈/焦点移交与切面板 `Return-Focus Stack` 剪枝；
//!
//! 统一收敛于本独立模块，最小化对 `devtools_host.rs` 与 `keyboard_dispatch/mod.rs` 的修改切面。

use unbound_devtools::{
    DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID, DEVTOOLS_FOCUS_SCOPE_ID, DEVTOOLS_FRAME_SEARCH_FOCUS_ID,
    DEVTOOLS_PANEL_FOCUS_ID, DEVTOOLS_PANEL_Z_MAX, DEVTOOLS_SEARCH_FOCUS_ID,
    DEVTOOLS_STYLE_FILTER_FOCUS_ID, DEVTOOLS_VRAM_SEARCH_FOCUS_ID, DevToolsAction,
    DevToolsDockSide, DevToolsPanel, DevToolsPickMode, FocusPayload, is_devtools_focus_id,
    is_devtools_text_input_focus_id,
};
use unbound_gpu::data::{CLIP_NONE, GpuClipNode, GpuPrimitiveInstance};
use unbound_input::{F6Result, FocusCause, FocusId, FocusManager, FocusTree};
use unbound_math::{Rect, Vec2};

use crate::input_arbiter::InputArbiter;
use crate::{AppKey, AppRuntime, Application, DirtyFlags, ImeUpdate, Modifiers};

/// DevTools 当前承载窗口模式（用于参数化统一驱动停靠态与独立原生窗）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum DevToolsSurfaceMode {
    /// 停靠在宿主窗口内（共享宿主 `FocusTree` / `FocusManager`，图元合流至 `DEBUG_LAYER`）。
    Docked,
    /// 独立原生窗口（使用 `AppRuntime.devtools_undocked_focus*` 无头真源，输出 `DevToolsUndockedFrame`）。
    Undocked,
}

/// 关闭全部 DevTools 临时右键菜单与下拉浮层（热切换、切面板与关闭事务共享）。
fn close_all_devtools_menus(dt: &mut unbound_devtools::DevToolsState) {
    dt.close_context_menu();
    dt.dock_menu_open = false;
    dt.target_menu_open = false;
    dt.vram.category_dropdown_open = false;
    dt.vram.sort_dropdown_open = false;
    dt.vram.channel_dropdown_open = false;
    dt.frame.history_dropdown_open = false;
    dt.frame.texture.channel_dropdown_open = false;
}

/// 在面板合流边界消费 `#[must_use]` [`FocusPayload`]：
/// 1. 按声明顺序回放 `focus_emits` 写入目标 [`FocusTree`]；
/// 2. 对目标 [`FocusManager`] 执行 `reconcile` 对账；
/// 3. 仅当当前聚焦节点归属 DevTools 且 `show_focus_ring == true`（`focus_visible` 激活）时，
///    调用无头 [`unbound_widgets::build_focus_adorner_primitives`] 发射双层 `SubElement::FocusRing`；
/// 4. 返回当前聚焦 DevTools 节点的逻辑矩形（供平台层同步 `set_ime_cursor_area`）。
pub(crate) fn replay_devtools_focus_and_emit_adorner(
    focus_payload: FocusPayload,
    focus_tree: &mut FocusTree,
    focus_manager: &mut FocusManager,
    dst_primitives: &mut Vec<GpuPrimitiveInstance>,
    dst_clips: &mut Vec<GpuClipNode>,
) -> Option<Rect> {
    focus_payload.replay_into(focus_tree);
    let _ = focus_manager.reconcile(focus_tree);

    let focused = focus_manager.focused()?;
    if !is_devtools_focus_id(focused) {
        return None;
    }

    let visual_entry = focus_payload.find_visual(focused)?;
    let visual_state = focus_manager.focus_visual(focused);
    if visual_state.show_focus_ring {
        let clip_idx = if let Some(r) = visual_entry.clip_rect
            && r.size.x > 0.0
            && r.size.y > 0.0
        {
            let idx = u32::try_from(dst_clips.len()).unwrap_or(CLIP_NONE.saturating_sub(1));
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
        let z_inner = DEVTOOLS_PANEL_Z_MAX.saturating_sub(1);
        let z_outer = DEVTOOLS_PANEL_Z_MAX;
        let [inner, outer] = unbound_widgets::build_focus_adorner_primitives(
            visual_entry.spec,
            z_inner,
            z_outer,
            clip_idx,
            1.0,
        );
        dst_primitives.push(inner);
        dst_primitives.push(outer);
    }

    Some(visual_entry.spec.rect)
}

impl<A: Application> AppRuntime<A> {
    /// 判断指定模式下的 DevTools 当前是否处于 IME 预编辑激活态。
    #[must_use]
    pub(crate) fn is_devtools_ime_preedit_active(&self, mode: DevToolsSurfaceMode) -> bool {
        match mode {
            DevToolsSurfaceMode::Docked => {
                self.ctx.ime_preedit_active && self.is_devtools_text_input_focused()
            }
            DevToolsSurfaceMode::Undocked => self.devtools_undocked_ime_preedit_active,
        }
    }

    /// 判断独立 DevTools 窗口当前是否处于 IME 预编辑激活态（供测试与诊断读取）。
    #[must_use]
    pub const fn is_devtools_undocked_ime_preedit_active(&self) -> bool {
        self.devtools_undocked_ime_preedit_active
    }

    /// 获取停靠态 DevTools 当前聚焦节点的逻辑矩形（供主窗口 IME 光标区域同步）。
    #[must_use]
    pub const fn devtools_docked_focused_rect(&self) -> Option<Rect> {
        self.devtools_docked_focused_rect
    }

    /// 只读借用独立 DevTools 窗口无头焦点管理器（供双态门禁与诊断断言）。
    #[must_use]
    pub const fn devtools_undocked_focus(&self) -> &FocusManager {
        &self.devtools_undocked_focus
    }

    /// 只读借用独立 DevTools 窗口焦点树（供双态门禁与诊断断言）。
    #[must_use]
    pub const fn devtools_undocked_focus_tree(&self) -> &FocusTree {
        &self.devtools_undocked_focus_tree
    }

    /// 返回当前生效模式（停靠态或独立窗）下的 DevTools 活跃焦点节点 ID。
    #[must_use]
    pub fn devtools_active_focus_id(&self) -> Option<FocusId> {
        self.devtools_focus_target()
    }

    /// 返回当前生效模式下 DevTools 对应 `FocusManager` 的 `focus_visible` 状态。
    #[must_use]
    pub fn devtools_focus_visible(&self) -> bool {
        if self.inspector.devtools().dock.is_docked() {
            self.focus.visual_active()
        } else {
            self.devtools_undocked_focus.visual_active()
        }
    }

    /// 返回当前两端焦点管理器中归属 DevTools 的 `Return-Focus Stack` 残留条目总数。
    #[must_use]
    pub fn devtools_return_focus_residue_count(&self) -> usize {
        let docked_count = self
            .focus
            .return_focus_stack()
            .iter()
            .filter(|entry| entry.overlay_scope == DEVTOOLS_FOCUS_SCOPE_ID)
            .count();
        let undocked_count = self.devtools_undocked_focus.return_focus_stack().len();
        docked_count + undocked_count
    }

    /// 测试辅助：向当前模式对应的焦点管理器压入一条归属 DevTools 作用域的 Return-Focus 记录。
    pub fn push_devtools_return_focus_for_test(&mut self) {
        if self.inspector.devtools().dock.is_docked() {
            self.focus.push_return_focus_for(DEVTOOLS_FOCUS_SCOPE_ID);
        } else {
            self.devtools_undocked_focus
                .push_return_focus_for(DEVTOOLS_FOCUS_SCOPE_ID);
        }
    }

    /// 计算独立 DevTools 窗口当前聚焦文本输入框的物理像素光标区域（供 `set_ime_cursor_area` 使用）。
    #[must_use]
    pub fn devtools_undocked_ime_cursor_area(&self, scale: f32) -> Option<(i32, i32, u32, u32)> {
        if !self.is_devtools_undocked_ime_allowed() {
            return None;
        }
        let rect = self.devtools_undocked_focused_rect?;
        if rect.size.x <= 0.0 || rect.size.y <= 0.0 {
            return None;
        }
        let safe_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let x = (rect.origin.x * safe_scale).round() as i32;
        let y = (rect.origin.y * safe_scale).round() as i32;
        let w = (rect.size.x * safe_scale).round().max(1.0) as u32;
        let h = (rect.size.y * safe_scale).round().max(1.0) as u32;
        Some((x, y, w, h))
    }

    /// 停靠态 DevTools 聚焦文本框时的 IME 事件消费（正确维护 `ime_preedit_active`，严禁抢吃组合键）。
    pub(crate) fn handle_docked_devtools_ime(&mut self, update: &ImeUpdate) -> Option<DirtyFlags> {
        if !self.inspector.enabled()
            || !self.inspector.devtools().dock.is_docked()
            || !self.is_devtools_text_input_focused()
        {
            return None;
        }
        if update.cancelled {
            self.ctx.ime_preedit_active = false;
            return Some(self.mark_devtools_paint());
        }
        if let Some(commit) = update.commit.as_deref() {
            self.ctx.ime_preedit_active = false;
            return self
                .handle_devtools_text(commit)
                .or(Some(self.mark_devtools_paint()));
        }
        self.ctx.ime_preedit_active = update.enabled && !update.preedit.is_empty();
        Some(self.mark_devtools_paint())
    }

    /// 独立 DevTools 窗口完整 IME 事件消费（覆盖 `Enabled`/`Preedit`/`Commit`/`Disabled`）。
    pub(crate) fn handle_undocked_devtools_ime(
        &mut self,
        event: &unbound_platform::ImeEvent,
    ) -> bool {
        match event {
            unbound_platform::ImeEvent::Enabled => false,
            unbound_platform::ImeEvent::Preedit(text, _cursor) => {
                let active = !text.is_empty();
                let changed = self.devtools_undocked_ime_preedit_active != active
                    || self.devtools_undocked_ime_preedit != *text;
                self.devtools_undocked_ime_preedit_active = active;
                self.devtools_undocked_ime_preedit.clear();
                self.devtools_undocked_ime_preedit.push_str(text);
                changed
            }
            unbound_platform::ImeEvent::Commit(text) => {
                let had_preedit = self.devtools_undocked_ime_preedit_active
                    || !self.devtools_undocked_ime_preedit.is_empty();
                self.devtools_undocked_ime_preedit_active = false;
                self.devtools_undocked_ime_preedit.clear();
                let committed = self
                    .handle_devtools_text(text)
                    .is_some_and(|flags| flags != DirtyFlags::NONE);
                committed || had_preedit
            }
            unbound_platform::ImeEvent::Disabled => {
                let changed = self.devtools_undocked_ime_preedit_active
                    || !self.devtools_undocked_ime_preedit.is_empty();
                self.devtools_undocked_ime_preedit_active = false;
                self.devtools_undocked_ime_preedit.clear();
                changed
            }
        }
    }

    /// 停靠↔独立窗热切换原子事务：
    /// 1. 清理旧窗口的 DevTools 焦点、两端的 `Return-Focus Stack` / `FocusTrap` 残留；
    /// 2. 清理两端的 IME 预编辑与按压会话、关闭所有临时下拉/右键菜单并取消拖拽；
    /// 3. 将焦点原子移交至目标窗口的 `DEVTOOLS_PANEL_FOCUS_ID` 并同步镜像字段。
    pub(crate) fn transition_devtools_dock_mode(
        &mut self,
        next_side: DevToolsDockSide,
        viewport: Vec2,
    ) {
        let was_docked = self.inspector.devtools().dock.is_docked();
        self.inspector
            .devtools_mut()
            .apply_action(DevToolsAction::SetDockSide(next_side), viewport);
        let now_docked = self.inspector.devtools().dock.is_docked();

        if was_docked == now_docked {
            return;
        }

        // 关闭全部临时菜单与拖拽态，避免跨窗口残留。
        self.inspector.cancel_drags();
        self.vram_pan_last_pos = None;
        close_all_devtools_menus(self.inspector.devtools_mut());

        // 清空两端 IME 预编辑与按压会话。
        self.ctx.ime_preedit_active = false;
        self.devtools_undocked_ime_preedit_active = false;
        self.devtools_undocked_ime_preedit.clear();
        let _ = self.clear_pressed_key_session();

        // 原子清栈：清理宿主中归属 DevTools 的恢复栈条目与独立窗全部恢复栈/陷阱。
        self.focus
            .retain_return_focus(|entry| entry.overlay_scope != DEVTOOLS_FOCUS_SCOPE_ID);
        self.devtools_undocked_focus.clear_return_focus_stack();
        self.devtools_undocked_focus.clear_traps();

        if was_docked && !now_docked {
            // 停靠 → 独立窗：若宿主焦点位于 DevTools 域则先失焦，再将独立窗焦点迁至面板容器。
            if self.focus.focused().is_some_and(is_devtools_focus_id) {
                let _ = self.focus.blur();
                self.sync_focus_context();
            }
            self.devtools_docked_focused_rect = None;
            let _ = self.devtools_undocked_focus.set_window_active(true);
            self.devtools_undocked_focus
                .request_focus(DEVTOOLS_PANEL_FOCUS_ID, FocusCause::Programmatic);
        } else {
            // 独立窗 → 停靠：清空独立窗焦点与焦点树，再将停靠态焦点迁至面板容器。
            let _ = self.devtools_undocked_focus.blur();
            self.devtools_undocked_focus_tree.clear();
            self.devtools_undocked_focused_rect = None;
            self.focus
                .request_focus(DEVTOOLS_PANEL_FOCUS_ID, FocusCause::Programmatic);
            self.sync_focus_context();
        }
        self.sync_devtools_focus_mirrors();
    }

    /// 关闭或禁用 DevTools 时的统一清理事务：
    /// 彻底清理两端 DevTools 焦点、`focused_rect`、IME 预编辑、临时菜单、拖拽态以及两端
    /// `Return-Focus Stack` 与 `FocusTrap` 残留，杜绝关闭后悬空焦点或脏预编辑。
    pub(crate) fn cleanup_devtools_on_close(&mut self) {
        self.inspector.cancel_drags();
        self.vram_pan_last_pos = None;
        close_all_devtools_menus(self.inspector.devtools_mut());

        self.ctx.ime_preedit_active = false;
        self.devtools_undocked_ime_preedit_active = false;
        self.devtools_undocked_ime_preedit.clear();
        let _ = self.clear_pressed_key_session();

        self.focus
            .retain_return_focus(|entry| entry.overlay_scope != DEVTOOLS_FOCUS_SCOPE_ID);
        self.devtools_undocked_focus.clear_return_focus_stack();
        self.devtools_undocked_focus.clear_traps();

        if self.focus.focused().is_some_and(is_devtools_focus_id) {
            let _ = self.focus.blur();
            self.sync_focus_context();
        }
        let _ = self.devtools_undocked_focus.blur();
        self.devtools_undocked_focus_tree.clear();
        self.devtools_docked_focused_rect = None;
        self.devtools_undocked_focused_rect = None;
        self.sync_devtools_focus_mirrors();
    }

    /// 切换 DevTools 顶层面板后执行焦点防悬空迁移与 `Return-Focus Stack` 剪枝。
    pub(crate) fn on_devtools_panel_switched(&mut self) {
        let active_panel = self.inspector.devtools().active_panel;
        close_all_devtools_menus(self.inspector.devtools_mut());

        // 清理两端失效的 DevTools 恢复栈条目，杜绝跨面板退栈指向已卸载控件。
        self.focus
            .retain_return_focus(|entry| entry.overlay_scope != DEVTOOLS_FOCUS_SCOPE_ID);
        self.devtools_undocked_focus.clear_return_focus_stack();

        // 若当前焦点仍停留在不再可见的旧面板搜索框，则原子迁回面板主容器。
        let focused = self.devtools_focus_target();
        let still_valid = match focused {
            Some(DEVTOOLS_SEARCH_FOCUS_ID | DEVTOOLS_STYLE_FILTER_FOCUS_ID) => {
                active_panel == DevToolsPanel::Elements
            }
            Some(DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID) => active_panel == DevToolsPanel::Console,
            Some(DEVTOOLS_VRAM_SEARCH_FOCUS_ID) => active_panel == DevToolsPanel::Vram,
            Some(DEVTOOLS_FRAME_SEARCH_FOCUS_ID) => active_panel == DevToolsPanel::Frame,
            _ => true,
        };
        if !still_valid {
            self.ctx.ime_preedit_active = false;
            self.devtools_undocked_ime_preedit_active = false;
            self.devtools_undocked_ime_preedit.clear();
            self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Programmatic);
        }
    }

    /// 关闭当前 DevTools 顶层任意打开的菜单/下拉浮层（Step 2.5 退栈逻辑，为 #1603 预留扩展点）。
    fn dismiss_top_devtools_menu(&mut self) -> bool {
        let dt = self.inspector.devtools_mut();
        if dt.context_menu.open {
            dt.close_context_menu();
            return true;
        }
        if dt.dock_menu_open || dt.target_menu_open {
            dt.dock_menu_open = false;
            dt.target_menu_open = false;
            return true;
        }
        if dt.vram.category_dropdown_open
            || dt.vram.sort_dropdown_open
            || dt.vram.channel_dropdown_open
            || dt.frame.history_dropdown_open
            || dt.frame.texture.channel_dropdown_open
        {
            dt.vram.category_dropdown_open = false;
            dt.vram.sort_dropdown_open = false;
            dt.vram.channel_dropdown_open = false;
            dt.frame.history_dropdown_open = false;
            dt.frame.texture.channel_dropdown_open = false;
            return true;
        }
        false
    }

    /// 窗口无关的 Step 2–5 [`InputArbiter`] DevTools 键盘分发驱动器（停靠态与独立窗共用）。
    ///
    /// 返回 `Some((dirty, consumed))` 表示事件已由 DevTools 仲裁消费或按文本保护放行；
    /// 返回 `None` 表示事件应继续沿宿主 `keyboard_dispatch` 后续阶段（如宿主 Step 4 Tab/F6）流转。
    pub(crate) fn dispatch_devtools_key_via_arbiter(
        &mut self,
        mode: DevToolsSurfaceMode,
        key: AppKey,
        pressed: bool,
        modifiers: Modifiers,
    ) -> Option<(DirtyFlags, bool)> {
        if !self.inspector.enabled() {
            return None;
        }
        let is_docked = self.inspector.devtools().dock.is_docked();
        match mode {
            DevToolsSurfaceMode::Docked if !is_docked => return None,
            DevToolsSurfaceMode::Undocked if is_docked => return None,
            _ => {}
        }

        let focus_target = self.devtools_focus_target();
        let panel_focused = focus_target.is_some();
        let devtools_owns_escape = mode == DevToolsSurfaceMode::Undocked || panel_focused;

        // ── Step 2：IME 组合态独占保护（preedit 非空时严禁任何单键或快捷键抢吃）──
        if self.is_devtools_ime_preedit_active(mode)
            && InputArbiter::is_ime_exclusive_key(key, modifiers)
        {
            if pressed && key == AppKey::Escape {
                match mode {
                    DevToolsSurfaceMode::Docked => {
                        self.ctx.ime_preedit_active = false;
                    }
                    DevToolsSurfaceMode::Undocked => {
                        self.devtools_undocked_ime_preedit_active = false;
                        self.devtools_undocked_ime_preedit.clear();
                    }
                }
                return Some((self.mark_devtools_paint(), true));
            }
            return Some((DirtyFlags::NONE, true));
        }

        // ── Step 2 尾：取消活跃键盘按压会话（独立窗与聚焦停靠态统一遵循 6 级 Esc 退栈）──
        if pressed
            && key == AppKey::Escape
            && devtools_owns_escape
            && self.clear_pressed_key_session()
        {
            return Some((self.mark_devtools_paint(), true));
        }

        // ── Step 2.5：顶层 DevTools 菜单/下拉浮层退栈（非聚焦停靠态绝不抢吃宿主 Escape）──
        if pressed
            && key == AppKey::Escape
            && devtools_owns_escape
            && self.dismiss_top_devtools_menu()
        {
            return Some((self.mark_devtools_paint(), true));
        }

        let is_primary_mod = (modifiers.ctrl || modifiers.meta) && !modifiers.alt;

        // ── Step 3：聚焦 DevTools 搜索/过滤文本框键位处理与文本输入保护 ──
        if let Some(text_fid) = focus_target.filter(|id| is_devtools_text_input_focus_id(*id)) {
            // Tab / Shift+Tab / F6 / Shift+F6 放行至 Step 4 执行标准焦点导航，避免被单行搜索框困死。
            let is_framework_nav = InputArbiter::framework_tab_key(key, modifiers).is_some()
                || InputArbiter::framework_f6_backwards(key, modifiers).is_some();
            if !is_framework_nav {
                if !pressed {
                    return Some((DirtyFlags::NONE, false));
                }
                if let Some(flags) =
                    self.handle_devtools_text_input_key(text_fid, key, modifiers, is_primary_mod)
                {
                    return Some((flags, true));
                }
                // 其余可打印字符键返回 consumed=false 以便原生窗口层继续补发 Text 事件，但阻止落入 L4/L5 快捷键。
                return Some((DirtyFlags::NONE, false));
            }
        }

        // ── Step 4：独立窗框架级焦点导航（Tab / F6 / Roving）──
        // 停靠态下 Tab / F6 / Roving 由主窗口 keyboard_dispatch Step 4 统一处理，
        // 以支持宿主应用与停靠 DevTools 之间的无缝焦点穿梭。
        if mode == DevToolsSurfaceMode::Undocked && pressed {
            if let Some(focus_key) = InputArbiter::framework_tab_key(key, modifiers) {
                let changed = self
                    .devtools_undocked_focus
                    .handle_key(&self.devtools_undocked_focus_tree, focus_key);
                self.sync_devtools_focus_mirrors();
                let flags = if changed.is_some() {
                    self.mark_devtools_paint()
                } else {
                    DirtyFlags::NONE
                };
                return Some((flags, true));
            }
            if let Some(backwards) = InputArbiter::framework_f6_backwards(key, modifiers) {
                match self
                    .devtools_undocked_focus
                    .handle_f6(&self.devtools_undocked_focus_tree, backwards)
                {
                    F6Result::Moved(_) => {
                        self.sync_devtools_focus_mirrors();
                        return Some((self.mark_devtools_paint(), true));
                    }
                    F6Result::Consumed => {
                        return Some((DirtyFlags::NONE, true));
                    }
                    F6Result::PassThrough => {}
                }
            }
            if let Some(rk) = InputArbiter::framework_roving_key(key, modifiers)
                && self
                    .devtools_undocked_focus
                    .handle_roving(&self.devtools_undocked_focus_tree, rk)
                    .is_some()
            {
                self.sync_devtools_focus_mirrors();
                return Some((self.mark_devtools_paint(), true));
            }
        }

        // 停靠态下 Tab / F6 交由主窗口 Step 4 处理，绝不提前拦截。
        if mode == DevToolsSurfaceMode::Docked
            && pressed
            && (InputArbiter::framework_tab_key(key, modifiers).is_some()
                || InputArbiter::framework_f6_backwards(key, modifiers).is_some())
        {
            return None;
        }

        let active_panel = self.inspector.devtools().active_panel;
        let no_ctrl_alt_meta = !modifiers.ctrl && !modifiers.alt && !modifiers.meta;

        // ── Step 4（面板专属导航）：严格按 active_panel 隔离，严禁跨面板串扰 ──
        if pressed && panel_focused && no_ctrl_alt_meta {
            match active_panel {
                DevToolsPanel::Elements => {
                    if let Some(flags) = self.handle_elements_panel_nav_key(key, modifiers) {
                        return Some((flags, true));
                    }
                }
                DevToolsPanel::Console => {
                    if let Some(flags) = self.handle_console_panel_nav_key(key) {
                        return Some((flags, true));
                    }
                }
                DevToolsPanel::Frame => {
                    let viewport = self.full_viewport;
                    match key {
                        AppKey::Up if !modifiers.shift => {
                            let flags = if self.step_frame_event(-1) {
                                self.mark_devtools_paint()
                            } else {
                                DirtyFlags::NONE
                            };
                            return Some((flags, true));
                        }
                        AppKey::Down if !modifiers.shift => {
                            let flags = if self.step_frame_event(1) {
                                self.mark_devtools_paint()
                            } else {
                                DirtyFlags::NONE
                            };
                            return Some((flags, true));
                        }
                        AppKey::Left if !modifiers.shift => {
                            let flags = if self.navigate_frame_event_left() {
                                self.mark_devtools_paint()
                            } else {
                                DirtyFlags::NONE
                            };
                            return Some((flags, true));
                        }
                        AppKey::Right if !modifiers.shift => {
                            let flags = if self.navigate_frame_event_right() {
                                self.mark_devtools_paint()
                            } else {
                                DirtyFlags::NONE
                            };
                            return Some((flags, true));
                        }
                        AppKey::Character('[') if !modifiers.shift => {
                            let flags = if self.step_frame_pass(-1) {
                                self.mark_devtools_paint()
                            } else {
                                DirtyFlags::NONE
                            };
                            return Some((flags, true));
                        }
                        AppKey::Character(']') if !modifiers.shift => {
                            let flags = if self.step_frame_pass(1) {
                                self.mark_devtools_paint()
                            } else {
                                DirtyFlags::NONE
                            };
                            return Some((flags, true));
                        }
                        AppKey::Character(c)
                            if !modifiers.shift && c.eq_ignore_ascii_case(&'p') =>
                        {
                            return Some((
                                self.handle_devtools_action(
                                    DevToolsAction::TogglePixelPick,
                                    viewport,
                                ),
                                true,
                            ));
                        }
                        _ => {}
                    }
                }
                DevToolsPanel::Vram | DevToolsPanel::Performance => {
                    // VRAM 与 Performance 面板严禁落入隐藏的 Elements 树方向键或 `H` 键隐藏逻辑。
                }
            }
        }

        // ── Step 5：DevTools 作用域快捷键与 Escape 兜底 ──
        if pressed && panel_focused && is_primary_mod && !modifiers.shift {
            // PrimaryMod+F：按当前激活面板聚焦对应搜索框（Performance 无搜索框，绝不误聚焦 Elements）。
            if matches!(key, AppKey::Character(c) if c.eq_ignore_ascii_case(&'f')) {
                let viewport = self.full_viewport;
                let maybe_action = match active_panel {
                    DevToolsPanel::Elements => Some(DevToolsAction::FocusSearch(true)),
                    DevToolsPanel::Console => Some(DevToolsAction::FocusConsoleSearch(true)),
                    DevToolsPanel::Vram => Some(DevToolsAction::VramFocusSearch(true)),
                    DevToolsPanel::Frame => Some(DevToolsAction::FrameFocusSearch(true)),
                    DevToolsPanel::Performance => None,
                };
                if let Some(action) = maybe_action {
                    return Some((self.handle_devtools_action(action, viewport), true));
                }
                return None;
            }

            // PrimaryMod+L：仅 Console 面板清空日志。
            if active_panel == DevToolsPanel::Console
                && matches!(key, AppKey::Character(c) if c.eq_ignore_ascii_case(&'l'))
            {
                let viewport = self.full_viewport;
                return Some((
                    self.handle_devtools_action(DevToolsAction::ClearConsole, viewport),
                    true,
                ));
            }

            // PrimaryMod+R：仅限 DevTools 聚焦且当前面板支持刷新（VRAM / Performance）时触发。
            if matches!(key, AppKey::Character(c) if c.eq_ignore_ascii_case(&'r')) {
                let viewport = self.full_viewport;
                match active_panel {
                    DevToolsPanel::Vram => {
                        return Some((
                            self.handle_devtools_action(
                                DevToolsAction::VramRefreshSnapshot,
                                viewport,
                            ),
                            true,
                        ));
                    }
                    DevToolsPanel::Performance => {
                        self.performance.request_tlsf_topology();
                        return Some((self.mark_devtools_paint(), true));
                    }
                    DevToolsPanel::Elements | DevToolsPanel::Console | DevToolsPanel::Frame => {}
                }
            }
        }

        // PrimaryMod+C：严格门控 panel_focused，复制 DevTools 文本选区 / Console 选区 / Elements 节点摘要。
        if pressed
            && panel_focused
            && is_primary_mod
            && !modifiers.shift
            && matches!(key, AppKey::Character(c) if c.eq_ignore_ascii_case(&'c'))
        {
            if let Some(selected_text) = self.inspector.devtools().selected_text() {
                self.ctx.clipboard_set(&selected_text);
                self.inspector.devtools_mut().trigger_copy_feedback();
                return Some((self.mark_devtools_paint(), true));
            }
            if panel_focused && active_panel == DevToolsPanel::Console {
                let viewport = self.full_viewport;
                return Some((
                    self.handle_devtools_action(DevToolsAction::CopyConsoleSelection, viewport),
                    true,
                ));
            }
            if panel_focused && active_panel == DevToolsPanel::Elements {
                let node_text = self.inspector.last_snapshot().and_then(|snap| {
                    snap.selected
                        .as_ref()
                        .map(unbound_devtools::format_diagnostic_summary)
                        .or_else(|| {
                            let sel_key = self.inspector.devtools().selected_key?;
                            snap.nodes.iter().find(|n| n.key == sel_key).map(|n| {
                                n.display_name
                                    .clone()
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or_else(|| {
                                        if !n.label.trim().is_empty() {
                                            n.label.clone()
                                        } else {
                                            n.tag.clone()
                                        }
                                    })
                            })
                        })
                });
                if let Some(text) = node_text {
                    self.ctx.clipboard_set(&text);
                    self.inspector.devtools_mut().trigger_copy_feedback();
                    return Some((self.mark_devtools_paint(), true));
                }
            }
        }

        // Step 5 Escape 兜底：退出 Pick Mode、取消拖拽或清除 Frame 锁定像素（非聚焦停靠态绝不抢吃宿主 Escape）。
        if pressed && key == AppKey::Escape && devtools_owns_escape {
            if self.inspector.devtools().pick_mode.is_active() {
                self.inspector.devtools_mut().pick_mode = DevToolsPickMode::Off;
                let _ = self.inspector.clear_pick();
                let _ = self.inspector.set_hovered_pick_pixel(None);
                return Some((self.mark_devtools_paint(), true));
            }
            if self.inspector.devtools().resizing
                || self.inspector.is_dragging_splitter()
                || self.inspector.is_dragging_scrollbar()
                || self.inspector.is_dragging_frame_control()
            {
                self.inspector.cancel_drags();
                return Some((self.mark_devtools_paint(), true));
            }
            if active_panel == DevToolsPanel::Frame
                && self.inspector.devtools().frame.selected_pixel.is_some()
            {
                let viewport = self.full_viewport;
                return Some((
                    self.handle_devtools_action(DevToolsAction::FrameClearPixel, viewport),
                    true,
                ));
            }
        }

        None
    }

    /// 处理聚焦于 DevTools 4 个搜索/过滤文本框之一时的编辑与提交键位。
    fn handle_devtools_text_input_key(
        &mut self,
        text_fid: FocusId,
        key: AppKey,
        modifiers: Modifiers,
        is_primary_mod: bool,
    ) -> Option<DirtyFlags> {
        if is_primary_mod
            && !modifiers.shift
            && matches!(key, AppKey::Character(c) if c.eq_ignore_ascii_case(&'v'))
        {
            if let Some(clip) = self.ctx.clipboard_get() {
                let filtered: String = clip.chars().filter(|c| !c.is_control()).collect();
                if !filtered.is_empty() {
                    return self.handle_devtools_text(&filtered);
                }
            }
            return Some(DirtyFlags::NONE);
        }

        match text_fid {
            DEVTOOLS_SEARCH_FOCUS_ID => match key {
                AppKey::Backspace => {
                    let popped = self.inspector.devtools_mut().search_query.pop().is_some();
                    if popped {
                        self.inspector
                            .devtools_mut()
                            .tree_scroll
                            .set_offset_unclamped(Vec2::ZERO);
                        if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                            self.inspector.devtools_mut().sync_search_matches(&snapshot);
                        }
                        return Some(self.mark_devtools_paint());
                    }
                    Some(DirtyFlags::NONE)
                }
                AppKey::Enter => {
                    let has_query = !self.inspector.devtools().search_query.trim().is_empty();
                    if has_query {
                        if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                            if modifiers.shift {
                                let _ = self.inspector.devtools_mut().search_prev_match(&snapshot);
                            } else {
                                let _ = self.inspector.devtools_mut().search_next_match(&snapshot);
                            }
                        }
                        return Some(self.mark_devtools_paint());
                    }
                    self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Keyboard);
                    Some(self.mark_devtools_paint())
                }
                AppKey::Escape => {
                    self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Keyboard);
                    Some(self.mark_devtools_paint())
                }
                _ => None,
            },
            DEVTOOLS_VRAM_SEARCH_FOCUS_ID => match key {
                AppKey::Backspace => {
                    let popped = self
                        .inspector
                        .devtools_mut()
                        .vram
                        .search_query
                        .pop()
                        .is_some();
                    if popped {
                        self.inspector
                            .devtools_mut()
                            .vram
                            .list_scroll
                            .set_offset_unclamped(Vec2::ZERO);
                        return Some(self.mark_devtools_paint());
                    }
                    Some(DirtyFlags::NONE)
                }
                AppKey::Escape | AppKey::Enter => {
                    self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Keyboard);
                    Some(self.mark_devtools_paint())
                }
                _ => None,
            },
            DEVTOOLS_STYLE_FILTER_FOCUS_ID => match key {
                AppKey::Backspace => {
                    let popped = self.inspector.devtools_mut().style_filter.pop().is_some();
                    if popped {
                        self.inspector
                            .devtools_mut()
                            .detail_scroll
                            .set_offset_unclamped(Vec2::ZERO);
                        return Some(self.mark_devtools_paint());
                    }
                    Some(DirtyFlags::NONE)
                }
                AppKey::Escape | AppKey::Enter => {
                    self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Keyboard);
                    Some(self.mark_devtools_paint())
                }
                _ => None,
            },
            DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID => match key {
                AppKey::Backspace => {
                    if self
                        .inspector
                        .devtools_mut()
                        .console_search_query
                        .pop()
                        .is_some()
                    {
                        return Some(self.mark_devtools_paint());
                    }
                    Some(DirtyFlags::NONE)
                }
                AppKey::Escape | AppKey::Enter => {
                    self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Keyboard);
                    Some(self.mark_devtools_paint())
                }
                _ => None,
            },
            DEVTOOLS_FRAME_SEARCH_FOCUS_ID => match key {
                AppKey::Backspace => {
                    if self
                        .inspector
                        .devtools_mut()
                        .frame
                        .search_query
                        .pop()
                        .is_some()
                    {
                        self.inspector
                            .devtools_mut()
                            .frame
                            .events_scroll
                            .set_offset_unclamped(Vec2::ZERO);
                        return Some(self.mark_devtools_paint());
                    }
                    Some(DirtyFlags::NONE)
                }
                AppKey::Escape | AppKey::Enter => {
                    self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Keyboard);
                    Some(self.mark_devtools_paint())
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Elements 面板专属方向键、`H` 键隐藏与搜索跳转（严格仅在 `Elements` 面板激活时调用）。
    fn handle_elements_panel_nav_key(
        &mut self,
        key: AppKey,
        modifiers: Modifiers,
    ) -> Option<DirtyFlags> {
        match key {
            AppKey::Up if !modifiers.shift => {
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    let _ = self.inspector.devtools_mut().navigate_tree_up(&snapshot);
                    return Some(self.mark_devtools_paint());
                }
            }
            AppKey::Down if !modifiers.shift => {
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    let _ = self.inspector.devtools_mut().navigate_tree_down(&snapshot);
                    return Some(self.mark_devtools_paint());
                }
            }
            AppKey::Left if !modifiers.shift => {
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    let _ = self.inspector.devtools_mut().navigate_tree_left(&snapshot);
                    return Some(self.mark_devtools_paint());
                }
            }
            AppKey::Right if !modifiers.shift => {
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    let _ = self.inspector.devtools_mut().navigate_tree_right(&snapshot);
                    return Some(self.mark_devtools_paint());
                }
            }
            AppKey::Character(c) if c.eq_ignore_ascii_case(&'h') => {
                if self.inspector.devtools_mut().toggle_hide_selected() {
                    return Some(self.mark_devtools_paint());
                }
            }
            AppKey::Enter if !self.inspector.devtools().search_query.trim().is_empty() => {
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    if modifiers.shift {
                        let _ = self.inspector.devtools_mut().search_prev_match(&snapshot);
                    } else {
                        let _ = self.inspector.devtools_mut().search_next_match(&snapshot);
                    }
                    return Some(self.mark_devtools_paint());
                }
            }
            _ => {}
        }
        None
    }

    /// Console 面板专属键盘滚动导航（严格仅在 `Console` 面板激活时调用）。
    fn handle_console_panel_nav_key(&mut self, key: AppKey) -> Option<DirtyFlags> {
        let step = match key {
            AppKey::Up => Some(-unbound_devtools::CONSOLE_ROW_HEIGHT),
            AppKey::Down => Some(unbound_devtools::CONSOLE_ROW_HEIGHT),
            AppKey::PageUp => Some(-unbound_devtools::CONSOLE_ROW_HEIGHT * 12.0),
            AppKey::PageDown => Some(unbound_devtools::CONSOLE_ROW_HEIGHT * 12.0),
            AppKey::Home => Some(-1_000_000.0),
            AppKey::End => Some(1_000_000.0),
            _ => None,
        }?;
        let layout =
            unbound_devtools::compute_panel_layout(self.inspector.devtools(), self.full_viewport);
        let entries = crate::console_capture::ConsoleLogStore::global().snapshot_entries();
        let content_h = unbound_devtools::compute_console_content_height(
            &entries,
            self.inspector.devtools(),
            layout.detail_rect.size.x,
        );
        let max_scroll = (content_h - layout.detail_rect.size.y).max(0.0);
        let dt = self.inspector.devtools_mut();
        if key == AppKey::End {
            dt.console_follow_tail = true;
            dt.console_scroll
                .set_offset_unclamped(Vec2::new(0.0, max_scroll));
        } else {
            if matches!(key, AppKey::Up | AppKey::PageUp | AppKey::Home) {
                dt.console_follow_tail = false;
            }
            let base_y = if dt.console_follow_tail {
                max_scroll
            } else {
                dt.console_scroll.offset().y
            };
            let next_y = (base_y + step).clamp(0.0, max_scroll);
            dt.console_scroll
                .set_offset_unclamped(Vec2::new(0.0, next_y));
            if (max_scroll - next_y) <= 4.0 && step > 0.0 {
                dt.console_follow_tail = true;
            }
        }
        Some(self.mark_devtools_paint())
    }
}
