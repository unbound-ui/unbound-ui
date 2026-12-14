//! 键盘语义与无障碍测试薄封装 [`KeyboardA11yHarness`]。
//!
//! 严格复用真实 [`HeadlessTestHarness`] 与 [`AppRuntime`] 帧循环、焦点拓扑、
//! 嵌套滚动区及 AccessKit 语义投影，不引入任何平行 mock 运行时。

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use accesskit::{NodeId, TreeUpdate};
use unbound_a11y::A11yAction;
use unbound_input::FocusId;
use unbound_math::{Rect, Vec2};

use crate::keyboard_dispatch::{FOCUS_VISUAL_MARGIN, PressedKeySession};
use crate::testing::{HeadlessTestHarness, InteractionDriver};
use crate::{AppKey, AppRuntime, Application, DirtyFlags, FrameReport, ImeUpdate, Modifiers};

/// 默认帧步长（`60 Hz`）。
const DEFAULT_FRAME_DT: f32 = 1.0 / 60.0;

/// 滚入可见区断言默认像素容差。
const VISIBILITY_EPSILON: f32 = 1.0;

/// 键盘与无障碍端到端测试宿主（薄封装 [`HeadlessTestHarness`]）。
pub struct KeyboardA11yHarness<A: Application> {
    headless: HeadlessTestHarness<A>,
}

impl<A: Application> KeyboardA11yHarness<A> {
    /// 以指定逻辑视口尺寸创建键盘与无障碍测试宿主。
    #[must_use]
    pub fn new(app: A, width: u32, height: u32) -> Self {
        Self {
            headless: HeadlessTestHarness::new(app, width, height),
        }
    }

    /// 从既有 [`HeadlessTestHarness`] 薄包装构造。
    #[must_use]
    pub const fn from_headless(headless: HeadlessTestHarness<A>) -> Self {
        Self { headless }
    }

    /// 只读借用底层 [`HeadlessTestHarness`]。
    #[must_use]
    pub const fn headless(&self) -> &HeadlessTestHarness<A> {
        &self.headless
    }

    /// 可变借用底层 [`HeadlessTestHarness`]。
    pub fn headless_mut(&mut self) -> &mut HeadlessTestHarness<A> {
        &mut self.headless
    }

    /// 只读借用底层 [`AppRuntime`]。
    #[must_use]
    pub const fn runtime(&self) -> &AppRuntime<A> {
        self.headless.runtime()
    }

    /// 可变借用底层 [`AppRuntime`]。
    pub fn runtime_mut(&mut self) -> &mut AppRuntime<A> {
        self.headless.runtime_mut()
    }

    /// 只读借用应用状态。
    #[must_use]
    pub fn state(&self) -> &A::State {
        self.headless.runtime().state()
    }

    /// 推进一帧并返回该帧的 [`FrameReport`]。
    pub fn step_frame(&mut self, dt: f32) -> &FrameReport {
        self.headless.step_frame(dt)
    }

    /// 以默认 `60 Hz` 步长推进一帧以收敛布局、滚动与无障碍投影。
    pub fn settle_frame(&mut self) -> &FrameReport {
        self.headless.step_frame(DEFAULT_FRAME_DT)
    }

    /// 连续推进 `count` 帧。
    pub fn step_frames(&mut self, count: usize, dt: f32) {
        self.headless.step_frames(count, dt);
    }

    /// 发送非重复 `KeyDown` 事件并返回 `(DirtyFlags, consumed)`。
    pub fn key_down(&mut self, key: AppKey, modifiers: Modifiers) -> (DirtyFlags, bool) {
        self.runtime_mut()
            .key_with_repeat_consumed(key, true, modifiers, false)
    }

    /// 发送重复连发 `KeyDown`（`repeat = true`）事件并返回 `(DirtyFlags, consumed)`。
    pub fn key_down_repeat(&mut self, key: AppKey, modifiers: Modifiers) -> (DirtyFlags, bool) {
        self.runtime_mut()
            .key_with_repeat_consumed(key, true, modifiers, true)
    }

    /// 发送 `KeyUp` 事件并返回 `(DirtyFlags, consumed)`。
    pub fn key_up(&mut self, key: AppKey, modifiers: Modifiers) -> (DirtyFlags, bool) {
        self.runtime_mut()
            .key_with_repeat_consumed(key, false, modifiers, false)
    }

    /// 发送一次完整按键敲击（`KeyDown` + `KeyUp`），返回合并脏标志及是否任一阶段被消费。
    pub fn key_tap(&mut self, key: AppKey, modifiers: Modifiers) -> (DirtyFlags, bool) {
        let (down_dirty, down_consumed) = self.key_down(key, modifiers);
        let (up_dirty, up_consumed) = self.key_up(key, modifiers);
        (down_dirty.merge(up_dirty), down_consumed || up_consumed)
    }

    /// 连续注入一组按键敲击序列（每个按键之间自动推进一帧收敛状态）。
    pub fn send_keys(&mut self, sequence: &[(AppKey, Modifiers)]) {
        for &(key, modifiers) in sequence {
            let _ = self.key_tap(key, modifiers);
            let _ = self.settle_frame();
        }
    }

    /// 发送裸 `Tab` 键敲击。
    pub fn tab(&mut self) -> (DirtyFlags, bool) {
        self.key_tap(AppKey::Tab, Modifiers::default())
    }

    /// 发送 `Shift+Tab` 键敲击。
    pub fn shift_tab(&mut self) -> (DirtyFlags, bool) {
        self.key_tap(
            AppKey::Tab,
            Modifiers {
                shift: true,
                ..Modifiers::default()
            },
        )
    }

    /// 发送裸 `Enter` 键敲击。
    pub fn enter(&mut self) -> (DirtyFlags, bool) {
        self.key_tap(AppKey::Enter, Modifiers::default())
    }

    /// 发送裸 `Space` 键敲击。
    pub fn space(&mut self) -> (DirtyFlags, bool) {
        self.key_tap(AppKey::Space, Modifiers::default())
    }

    /// 发送裸 `Escape` 键敲击。
    pub fn escape(&mut self) -> (DirtyFlags, bool) {
        self.key_tap(AppKey::Escape, Modifiers::default())
    }

    /// 注入文本输入事件。
    pub fn text(&mut self, text: impl Into<String>) -> DirtyFlags {
        self.runtime_mut().text(text)
    }

    /// 注入 IME 预编辑（组合态）更新。
    pub fn ime_preedit(
        &mut self,
        preedit: impl Into<String>,
        cursor_range: Option<(usize, usize)>,
    ) -> DirtyFlags {
        self.runtime_mut().ime(ImeUpdate {
            enabled: true,
            preedit: preedit.into(),
            cursor_range,
            commit: None,
            cancelled: false,
        })
    }

    /// 注入 IME 提交文本更新。
    pub fn ime_commit(&mut self, commit: impl Into<String>) -> DirtyFlags {
        self.runtime_mut().ime(ImeUpdate {
            enabled: true,
            preedit: String::new(),
            cursor_range: None,
            commit: Some(commit.into()),
            cancelled: false,
        })
    }

    /// 注入 IME 取消组合更新。
    pub fn ime_cancel(&mut self) -> DirtyFlags {
        self.runtime_mut().ime(ImeUpdate {
            enabled: false,
            preedit: String::new(),
            cursor_range: None,
            commit: None,
            cancelled: true,
        })
    }

    /// 在指定逻辑坐标执行指针左键点击。
    pub fn click(&mut self, pos: Vec2) -> DirtyFlags {
        self.headless.click(pos)
    }

    /// 按节点键查找其布局矩形中心并执行指针左键点击。
    pub fn click_node(&mut self, key: u64) -> DirtyFlags {
        let rect = self
            .runtime()
            .widget_rect(key)
            .unwrap_or_else(|| panic!("click_node: missing layout rect for node {key}"));
        let center = Vec2::new(
            rect.origin.x + rect.size.x * 0.5,
            rect.origin.y + rect.size.y * 0.5,
        );
        self.click(center)
    }

    /// 切换窗口焦点激活态（模拟切窗/失活与恢复）。
    pub fn set_window_focused(&mut self, focused: bool) -> DirtyFlags {
        self.runtime_mut().set_window_focused(focused)
    }

    /// 注入外部无障碍动作（穿透 `InputArbiter` 与模态门禁）。
    pub fn a11y_action(
        &mut self,
        target: u64,
        action: A11yAction,
        value: Option<String>,
    ) -> DirtyFlags {
        self.runtime_mut().a11y(target, action, value)
    }

    /// 注入外部无障碍 `Click` 动作。
    pub fn a11y_click(&mut self, target: u64) -> DirtyFlags {
        self.a11y_action(target, A11yAction::Click, None)
    }

    /// 注入外部无障碍 `ScrollIntoView` 动作。
    pub fn a11y_scroll_into_view(&mut self, target: u64) -> DirtyFlags {
        self.a11y_action(target, A11yAction::ScrollIntoView, None)
    }

    /// 查询当前聚焦节点键。
    #[must_use]
    pub fn focused(&self) -> Option<u64> {
        self.runtime().focus().focused().map(FocusId::raw)
    }

    /// 查询当前焦点环是否可见（`focus_visible`）。
    #[must_use]
    pub fn focus_visible(&self) -> bool {
        let focus = self.runtime().focus();
        match focus.focused() {
            Some(id) => focus.focus_visual(id).show_focus_ring,
            None => false,
        }
    }

    /// 查询当前虚拟活动后代 `(host, descendant)`。
    #[must_use]
    pub fn active_descendant(&self) -> Option<(u64, u64)> {
        self.runtime()
            .focus()
            .active_descendant()
            .map(|(host, desc)| (host.raw(), desc.raw()))
    }

    /// 查询当前按压激活会话状态。
    #[must_use]
    pub const fn pressed_key_session(&self) -> Option<PressedKeySession> {
        self.runtime().pressed_key_session()
    }

    /// 注入按压激活会话（用于双态 6 级 `Esc` 退栈阶梯端到端测试）。
    pub fn set_pressed_key_session(&mut self, session: Option<PressedKeySession>) {
        self.runtime_mut().set_pressed_key_session(session);
    }

    /// 断言当前聚焦节点与预期一致。
    #[track_caller]
    pub fn assert_focused(&self, expected: Option<u64>) {
        assert_eq!(
            self.focused(),
            expected,
            "unexpected focused node: actual={:?}, expected={expected:?}",
            self.focused()
        );
    }

    /// 断言当前 `focus_visible` 状态与预期一致。
    #[track_caller]
    pub fn assert_focus_visible(&self, expected: bool) {
        assert_eq!(
            self.focus_visible(),
            expected,
            "unexpected focus_visible state: actual={}, expected={expected} (focused={:?})",
            self.focus_visible(),
            self.focused()
        );
    }

    /// 断言当前虚拟活动后代 `(host, descendant)` 与预期一致。
    #[track_caller]
    pub fn assert_active_descendant(&self, expected: Option<(u64, u64)>) {
        assert_eq!(
            self.active_descendant(),
            expected,
            "unexpected active_descendant: actual={:?}, expected={expected:?}",
            self.active_descendant()
        );
    }

    /// 断言 `target_key` 外扩 `margin` 后完全落入指定 `ScrollableArea`（扣减 `sticky_insets`）可见区。
    #[track_caller]
    pub fn assert_visible_in_scroll_area(&self, target_key: u64, area_id: u64, margin: f32) {
        let target = self
            .runtime()
            .widget_rect(target_key)
            .unwrap_or_else(|| panic!("missing layout rect for target node {target_key}"));
        let area = self
            .runtime()
            .scroll_areas()
            .iter()
            .find(|a| a.id == area_id)
            .unwrap_or_else(|| panic!("missing ScrollableArea {area_id}"));
        assert_rect_within_safe_viewport(
            target,
            area.viewport,
            area.sticky_insets,
            margin,
            area_id,
        );
    }

    /// 断言 `target_key` 外扩默认 [`FOCUS_VISUAL_MARGIN`] 后完全落入全部指定祖先 `ScrollableArea` 可见区。
    #[track_caller]
    pub fn assert_visible_in_scroll_areas(&self, target_key: u64, area_ids: &[u64]) {
        for &area_id in area_ids {
            self.assert_visible_in_scroll_area(target_key, area_id, FOCUS_VISUAL_MARGIN);
        }
    }

    /// 提取当前帧挂起的 AccessKit [`TreeUpdate`]。
    pub fn take_a11y_update(&mut self) -> Option<TreeUpdate> {
        self.runtime_mut().take_accessibility_update()
    }

    /// 校验 AccessKit [`TreeUpdate`] 与 [`FocusManager`](unbound_input::FocusManager) 同帧一致性并返回该更新。
    ///
    /// 校验内容：
    /// 1. `Semantics::focus()` 与 `FocusManager::focused()` 保持一致（当聚焦节点存在于语义树时）；
    /// 2. 若本帧存在 `TreeUpdate`，其 `focus` 与 `Semantics::focus()` 完全相等；
    /// 3. 若存在 `ActiveDescendant(host, desc)` 且宿主节点存在于语义树，
    ///    验证语义树及 `TreeUpdate` 中的 `active_descendant` 与之严格一致。
    #[track_caller]
    pub fn assert_a11y_consistent_with_focus(&mut self) -> Option<TreeUpdate> {
        let expected_focus = self.focused();
        let expected_ad = self.active_descendant();
        let sem_focus = self.runtime().semantics().focus();
        let sem_root = self.runtime().semantics().root();

        if let Some(focused_id) = expected_focus {
            if self.runtime().semantics().get(focused_id).is_some() {
                assert_eq!(
                    sem_focus, focused_id,
                    "Semantics::focus ({sem_focus}) diverged from FocusManager::focused ({focused_id})"
                );
            }
        } else {
            assert_eq!(
                sem_focus, sem_root,
                "Semantics::focus ({sem_focus}) should fall back to root ({sem_root}) when unfocused"
            );
        }

        if let Some((host, desc)) = expected_ad
            && let Some(host_node) = self.runtime().semantics().get(host)
        {
            assert_eq!(
                host_node.active_descendant,
                Some(desc),
                "Semantics host node {host} active_descendant diverged from FocusManager ({desc})"
            );
        }

        let update = self.take_a11y_update();
        if let Some(ref tree_update) = update {
            assert_eq!(
                tree_update.focus,
                NodeId(sem_focus),
                "TreeUpdate.focus ({:?}) diverged from Semantics::focus ({sem_focus})",
                tree_update.focus
            );
            if let Some((host, desc)) = expected_ad
                && let Some((_, ak_node)) =
                    tree_update.nodes.iter().find(|(id, _)| *id == NodeId(host))
            {
                assert_eq!(
                    ak_node.active_descendant(),
                    Some(NodeId(desc)),
                    "AccessKit node {host} active_descendant diverged from FocusManager ({desc})"
                );
            }
        }
        update
    }

    /// 收集指定 AccessKit [`TreeUpdate`] 中从根节点出发可达的全部节点键集合。
    #[must_use]
    pub fn a11y_reachable_ids(update: &TreeUpdate, root: u64) -> BTreeSet<u64> {
        let nodes: BTreeMap<u64, Vec<u64>> = update
            .nodes
            .iter()
            .map(|(id, node)| (id.0, node.children().iter().map(|c| c.0).collect()))
            .collect();
        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::new();
        if nodes.contains_key(&root) {
            visited.insert(root);
            queue.push_back(root);
        }
        while let Some(cur) = queue.pop_front() {
            if let Some(children) = nodes.get(&cur) {
                for &child in children {
                    if visited.insert(child) {
                        queue.push_back(child);
                    }
                }
            }
        }
        visited
    }

    /// 断言 `node_id` 在 `update` 中从当前语义根不可达（例如活动模态裁剪背景子树）。
    #[track_caller]
    pub fn assert_a11y_node_unreachable(&self, update: &TreeUpdate, node_id: u64) {
        let root = self.runtime().semantics().root();
        let reachable = Self::a11y_reachable_ids(update, root);
        assert!(
            !reachable.contains(&node_id),
            "expected node {node_id} to be unreachable from a11y root {root}, but it was reachable"
        );
    }

    /// 断言 `node_id` 在 `update` 中从当前语义根可达。
    #[track_caller]
    pub fn assert_a11y_node_reachable(&self, update: &TreeUpdate, node_id: u64) {
        let root = self.runtime().semantics().root();
        let reachable = Self::a11y_reachable_ids(update, root);
        assert!(
            reachable.contains(&node_id),
            "expected node {node_id} to be reachable from a11y root {root}, but it was missing"
        );
    }
}

#[track_caller]
fn assert_rect_within_safe_viewport(
    target: Rect,
    viewport: Rect,
    sticky_insets: unbound_abi::Edges,
    margin: f32,
    area_id: u64,
) {
    let m = margin.max(0.0);
    let t_left = target.origin.x - m;
    let t_right = target.max().x + m;
    let t_top = target.origin.y - m;
    let t_bottom = target.max().y + m;

    let v_left = viewport.origin.x + sticky_insets.left.max(0.0);
    let v_right = (viewport.max().x - sticky_insets.right.max(0.0)).max(v_left);
    let v_top = viewport.origin.y + sticky_insets.top.max(0.0);
    let v_bottom = (viewport.max().y - sticky_insets.bottom.max(0.0)).max(v_top);

    assert!(
        t_left >= v_left - VISIBILITY_EPSILON
            && t_right <= v_right + VISIBILITY_EPSILON
            && t_top >= v_top - VISIBILITY_EPSILON
            && t_bottom <= v_bottom + VISIBILITY_EPSILON,
        "target rect {target:?} (margin={m}) is outside safe viewport [{v_left}, {v_top}]..[{v_right}, {v_bottom}] of ScrollableArea {area_id}"
    );
}

/// DevTools 测试驱动模式（供参数化双态门禁复用同一套断言逻辑）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DevToolsHarnessMode {
    /// 停靠在宿主窗口右侧（共享宿主 `FocusTree` / `FocusManager`，图元合流至 `DEBUG_LAYER`）。
    Docked,
    /// 独立原生窗口（独立 `DevToolsUndockedFrame` 与独立无头焦点管理器）。
    Undocked,
}

impl<A: Application> KeyboardA11yHarness<A> {
    /// 打开 DevTools 并切换到指定的停靠/独立窗模式，推进一帧完成布局与无头焦点合流。
    pub fn open_devtools(&mut self, mode: DevToolsHarnessMode) {
        let rt = self.runtime_mut();
        if !rt.inspector().enabled() {
            rt.toggle_inspector();
        }
        let side = match mode {
            DevToolsHarnessMode::Docked => unbound_devtools::DevToolsDockSide::Right,
            DevToolsHarnessMode::Undocked => unbound_devtools::DevToolsDockSide::Undocked,
        };
        let vp = rt.context().viewport;
        rt.dispatch_devtools_action(unbound_devtools::DevToolsAction::SetDockSide(side), vp);
        if mode == DevToolsHarnessMode::Undocked {
            rt.set_devtools_undocked_window_focused(true);
        }
        self.settle_frame();
    }

    /// 热切换 DevTools 停靠/独立窗模式并推进一帧。
    pub fn switch_devtools_mode(&mut self, mode: DevToolsHarnessMode) {
        let side = match mode {
            DevToolsHarnessMode::Docked => unbound_devtools::DevToolsDockSide::Right,
            DevToolsHarnessMode::Undocked => unbound_devtools::DevToolsDockSide::Undocked,
        };
        let vp = self.runtime().context().viewport;
        self.runtime_mut()
            .dispatch_devtools_action(unbound_devtools::DevToolsAction::SetDockSide(side), vp);
        if mode == DevToolsHarnessMode::Undocked {
            self.runtime_mut()
                .set_devtools_undocked_window_focused(true);
        }
        self.settle_frame();
    }

    /// 切换 DevTools 顶层面板并推进一帧。
    pub fn select_devtools_panel(&mut self, panel: unbound_devtools::DevToolsPanel) {
        let vp = self.runtime().context().viewport;
        self.runtime_mut()
            .dispatch_devtools_action(unbound_devtools::DevToolsAction::SelectPanel(panel), vp);
        self.settle_frame();
    }

    /// 渲染当前模式下的 DevTools 图元列表（停靠态取宿主帧图元；独立窗取 `DevToolsUndockedFrame` 图元）。
    pub fn render_devtools_primitives(
        &mut self,
        mode: DevToolsHarnessMode,
        undocked_viewport: Vec2,
    ) -> Vec<unbound_gpu::data::GpuPrimitiveInstance> {
        match mode {
            DevToolsHarnessMode::Docked => {
                self.settle_frame();
                self.runtime().scene().primitives.clone()
            }
            DevToolsHarnessMode::Undocked => {
                self.settle_frame();
                let mut text_engine = unbound_text::TextEngine::new();
                let mut glyph_cache = unbound_text::GlyphCache::new();
                self.runtime_mut()
                    .render_undocked_devtools_frame(
                        undocked_viewport,
                        1.0,
                        &mut text_engine,
                        &mut glyph_cache,
                    )
                    .primitives
            }
        }
    }

    /// 筛选图元集合中全部 `SubElement::FocusRing` 焦点环图元。
    #[must_use]
    pub fn filter_focus_ring_primitives(
        primitives: &[unbound_gpu::data::GpuPrimitiveInstance],
    ) -> Vec<unbound_gpu::data::GpuPrimitiveInstance> {
        primitives
            .iter()
            .copied()
            .filter(|p| {
                let sub = ((p.prim_type_and_flags >> 16) as u16
                    & unbound_gpu::data::PrimFlags::SUB_ELEMENT_MASK.bits())
                    as u8;
                sub == unbound_gpu::data::SubElement::FocusRing as u8
                    && p.size[0] > 0.0
                    && p.size[1] > 0.0
            })
            .collect()
    }

    /// 向指定模式下的 DevTools 派发一次完整按键敲击（按下 + 抬起）。
    pub fn send_devtools_key_tap(
        &mut self,
        mode: DevToolsHarnessMode,
        key: AppKey,
        modifiers: Modifiers,
        undocked_viewport: Vec2,
    ) {
        match mode {
            DevToolsHarnessMode::Docked => {
                let _ = self.runtime_mut().key(key, true, modifiers);
                let _ = self.runtime_mut().key(key, false, modifiers);
            }
            DevToolsHarnessMode::Undocked => {
                let platform_key = app_key_to_platform_key(key);
                let mods_evt = unbound_platform::PlatformEvent::ModifiersChanged(
                    unbound_platform::Modifiers {
                        shift: modifiers.shift,
                        control: modifiers.ctrl,
                        alt: modifiers.alt,
                        meta: modifiers.meta,
                    },
                );
                let down = unbound_platform::PlatformEvent::KeyInput {
                    state: unbound_platform::ButtonState::Pressed,
                    key: platform_key.clone(),
                    repeat: false,
                    scan_code: 0,
                    physical_key: Some(platform_key.clone()),
                };
                let up = unbound_platform::PlatformEvent::KeyInput {
                    state: unbound_platform::ButtonState::Released,
                    key: platform_key.clone(),
                    repeat: false,
                    scan_code: 0,
                    physical_key: Some(platform_key),
                };
                let _ = self
                    .runtime_mut()
                    .handle_undocked_devtools_window_event(&mods_evt, undocked_viewport);
                let _ = self
                    .runtime_mut()
                    .handle_undocked_devtools_window_event(&down, undocked_viewport);
                let _ = self
                    .runtime_mut()
                    .handle_undocked_devtools_window_event(&up, undocked_viewport);
            }
        }
    }

    /// 向指定模式下的 DevTools 派发文本输入（停靠态走 `runtime.text`，独立窗逐字符走 `KeyInput`）。
    pub fn send_devtools_text(
        &mut self,
        mode: DevToolsHarnessMode,
        text: &str,
        undocked_viewport: Vec2,
    ) {
        match mode {
            DevToolsHarnessMode::Docked => {
                let _ = self.runtime_mut().text(text.to_string());
            }
            DevToolsHarnessMode::Undocked => {
                let mods_evt = unbound_platform::PlatformEvent::ModifiersChanged(
                    unbound_platform::Modifiers::default(),
                );
                let _ = self
                    .runtime_mut()
                    .handle_undocked_devtools_window_event(&mods_evt, undocked_viewport);
                for ch in text.chars() {
                    let platform_key = unbound_platform::PlatformKey::Character(ch.to_string());
                    let down = unbound_platform::PlatformEvent::KeyInput {
                        state: unbound_platform::ButtonState::Pressed,
                        key: platform_key.clone(),
                        repeat: false,
                        scan_code: 0,
                        physical_key: Some(platform_key.clone()),
                    };
                    let up = unbound_platform::PlatformEvent::KeyInput {
                        state: unbound_platform::ButtonState::Released,
                        key: platform_key.clone(),
                        repeat: false,
                        scan_code: 0,
                        physical_key: Some(platform_key),
                    };
                    let _ = self
                        .runtime_mut()
                        .handle_undocked_devtools_window_event(&down, undocked_viewport);
                    let _ = self
                        .runtime_mut()
                        .handle_undocked_devtools_window_event(&up, undocked_viewport);
                }
            }
        }
    }

    /// 向指定模式下的 DevTools 派发 IME `Preedit` 预编辑态事件。
    pub fn send_devtools_ime_preedit(
        &mut self,
        mode: DevToolsHarnessMode,
        preedit: &str,
        undocked_viewport: Vec2,
    ) {
        match mode {
            DevToolsHarnessMode::Docked => {
                let _ = self.runtime_mut().ime(ImeUpdate {
                    enabled: true,
                    preedit: preedit.to_string(),
                    commit: None,
                    cancelled: false,
                    ..ImeUpdate::default()
                });
            }
            DevToolsHarnessMode::Undocked => {
                let evt =
                    unbound_platform::PlatformEvent::Ime(unbound_platform::ImeEvent::Preedit(
                        preedit.to_string(),
                        Some((0, preedit.len())),
                    ));
                let _ = self
                    .runtime_mut()
                    .handle_undocked_devtools_window_event(&evt, undocked_viewport);
            }
        }
    }

    /// 向指定模式下的 DevTools 派发 IME `Commit` 提交事件。
    pub fn send_devtools_ime_commit(
        &mut self,
        mode: DevToolsHarnessMode,
        text: &str,
        undocked_viewport: Vec2,
    ) {
        match mode {
            DevToolsHarnessMode::Docked => {
                let _ = self.runtime_mut().ime(ImeUpdate {
                    enabled: true,
                    preedit: String::new(),
                    commit: Some(text.to_string()),
                    cancelled: false,
                    ..ImeUpdate::default()
                });
            }
            DevToolsHarnessMode::Undocked => {
                let evt = unbound_platform::PlatformEvent::Ime(unbound_platform::ImeEvent::Commit(
                    text.to_string(),
                ));
                let _ = self
                    .runtime_mut()
                    .handle_undocked_devtools_window_event(&evt, undocked_viewport);
            }
        }
    }

    /// 返回宿主应用 `UiWorld` 当前节点总数（用于断言 DevTools 零污染宿主世界）。
    #[must_use]
    pub fn host_world_node_count(&self) -> usize {
        self.runtime().world().len()
    }
}

/// 将测试使用的 [`AppKey`] 转换为平台层 [`unbound_platform::Key`] 以驱动独立窗口事件入口。
fn app_key_to_platform_key(key: AppKey) -> unbound_platform::PlatformKey {
    use unbound_platform::PlatformKey as PK;
    match key {
        AppKey::Character(c) => PK::Character(c.to_string()),
        AppKey::Enter => PK::Named("Enter".to_string()),
        AppKey::Tab => PK::Named("Tab".to_string()),
        AppKey::Backspace => PK::Named("Backspace".to_string()),
        AppKey::Delete => PK::Named("Delete".to_string()),
        AppKey::Escape => PK::Named("Escape".to_string()),
        AppKey::Space => PK::Named("Space".to_string()),
        AppKey::Left => PK::Named("ArrowLeft".to_string()),
        AppKey::Right => PK::Named("ArrowRight".to_string()),
        AppKey::Up => PK::Named("ArrowUp".to_string()),
        AppKey::Down => PK::Named("ArrowDown".to_string()),
        AppKey::Home => PK::Named("Home".to_string()),
        AppKey::End => PK::Named("End".to_string()),
        AppKey::PageUp => PK::Named("PageUp".to_string()),
        AppKey::PageDown => PK::Named("PageDown".to_string()),
        AppKey::ContextMenu => PK::Named("ContextMenu".to_string()),
        AppKey::F(n) => PK::Named(format!("F{n}")),
        _ => PK::Other(0),
    }
}
