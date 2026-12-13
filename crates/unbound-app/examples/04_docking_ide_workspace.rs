//! 04_docking_ide_workspace：内置工作区引擎与强类型拖拽端到端交互展台。
//!
//! 仅通过最小 [`WorkspaceDelegate`] 接入框架内置的 [`WorkspaceWindowShell`]、
//! [`WorkspaceDragCoordinator`] 与 [`ClosedTabHistory`]，不在应用层重复维护任何工作区树或停靠覆盖状态。
//!
//! 演示特性：
//! - N 路同向展平分屏拖动、等分磁吸与双击复位；
//! - 单窗格壳层融合与 `allow_chrome_collapse` 沉浸顶栏折叠切换；
//! - 多层嵌套工作台与滚轮 / 四方向键层级切换；
//! - `LiveTabDragSession` 浏览器式实时拆窗、无预览实时分屏与标签栏即时吸回；
//! - `Ctrl` 复制与 `Settings` 全局单例标签保护；
//! - 4 态关闭历史恢复（`Ctrl+Shift+T` / 恢复按钮）；
//! - 内置 `Files` / `Text` / `Url` 与 `Custom` 多形态拖拽及 `DragFeedbackHud` 实时胶囊提示；
//! - Light / Dark / HighContrast 主题切换实时同步分隔条、嵌套阶梯与三态预览配色。

use std::collections::BTreeMap;
use std::path::PathBuf;

use unbound_abi::{Dim, Edges, NodeFlags, RawNodeDesc};
use unbound_app::prelude::*;
use unbound_app::{
    DragFeedbackHudLayout, DragFeedbackHudSpec, DragModifiers, DragPayload, DragTypeId,
    DropContext, DropEffect, DropResponse, DropTarget, StandardPayload, build_drag_hud_layout,
    negotiate_drop_target,
};
use unbound_input::PointerButton;
use unbound_math::Vec2;
use unbound_workspace::{
    AllowAllCloseHook, CloneOutcome, CloseTabOutcome, ClosedTabHistory, ClosedTabPayload,
    ContentId, DragPolicy, ExistingTabLocation, LayoutRect, LiveTabDragStartParams,
    LiveWindowEntry, NodeId as WorkspaceNodeId, Point2D, RestoreAnchor, RestoreContext,
    RestorePlan, SlotId, SnapshotLayoutMetrics, SplitDirection, TabSlotKind,
    WindowId as WorkspaceWindowId, WorkAreaRect, Workspace, WorkspaceLifecycleEvent,
    WorkspacePolicy, resolve_restore_plan,
};

const BTN_SPLIT_RIGHT: u64 = 40_001;
const BTN_NEST_WORKBENCH: u64 = 40_002;
const BTN_CHROME_COLLAPSE: u64 = 40_003;
const BTN_LIVE_PREVIEW: u64 = 40_004;
const BTN_CLONE_TAB: u64 = 40_005;
const BTN_TEAR_OUT_DOCK: u64 = 40_006;
const BTN_RESTORE_CLOSED: u64 = 40_007;
const BTN_TYPED_DRAG: u64 = 40_008;
const BTN_THEME_CYCLE: u64 = 40_009;

const MAIN_WINDOW_ID: WorkspaceWindowId = WorkspaceWindowId::new(1);
const SECONDARY_WINDOW_ID: WorkspaceWindowId = WorkspaceWindowId::new(2);
const SETTINGS_CONTENT_ID: ContentId = ContentId::new(3);

/// 展台自定义多形态拖拽载荷示例，与内置 `Files` / `Text` / `Url` 同会话混装。
#[derive(Clone, Debug, PartialEq, Eq)]
struct WorkspaceAssetPayload {
    asset_id: String,
    kind: String,
}

/// 展台内置文件与自定义资产投放目标，用于演示 `DropTarget::negotiate` 双保险类型协商。
struct IdeDropZoneTarget {
    accepted: Vec<DragTypeId>,
}

impl IdeDropZoneTarget {
    fn new() -> Self {
        Self {
            accepted: vec![
                DragTypeId::Files,
                DragTypeId::Text,
                DragTypeId::Url,
                DragTypeId::of::<WorkspaceAssetPayload>(),
            ],
        }
    }
}

impl DropTarget for IdeDropZoneTarget {
    fn accepted_types(&self) -> &[DragTypeId] {
        &self.accepted
    }

    fn negotiate(&self, payload: &DragPayload, ctx: &DropContext) -> DropResponse {
        if let Some(asset) = payload.get_custom::<WorkspaceAssetPayload>() {
            return DropResponse::Accept {
                effect: DropEffect::Copy,
                target_label: format!("Asset Dock ({}: {})", asset.kind, asset.asset_id),
                highlight_rect: None,
                requires_hold_gate: false,
            };
        }
        if let Some(files) = payload.files() {
            if files.is_empty() {
                return DropResponse::Reject {
                    reason: "No files in drop payload".to_owned(),
                };
            }
            let effect = if ctx.modifiers.ctrl || !ctx.same_volume {
                DropEffect::Copy
            } else {
                DropEffect::Move
            };
            return DropResponse::Accept {
                effect,
                target_label: format!("Editor Workspace ({} files)", files.len()),
                highlight_rect: None,
                requires_hold_gate: effect == DropEffect::Move && !ctx.is_external,
            };
        }
        if let Some((url, _)) = payload.url() {
            return DropResponse::Accept {
                effect: DropEffect::Link,
                target_label: format!("Reference Link ({url})"),
                highlight_rect: None,
                requires_hold_gate: false,
            };
        }
        if let Some(text) = payload.text() {
            return DropResponse::Accept {
                effect: DropEffect::Copy,
                target_label: format!("Snippet Buffer ({} chars)", text.len()),
                highlight_rect: None,
                requires_hold_gate: false,
            };
        }
        DropResponse::Ignore
    }
}

/// 展台页面轻量元数据条目（仅记录标题与业务类型，不持有任何布局树状态）。
#[derive(Clone, Debug)]
struct IdeDocEntry {
    title: String,
    singleton: bool,
    singleton_key: Option<String>,
    summary: String,
}

/// 展台界面轻量展示状态。
#[derive(Clone, Debug)]
pub struct IdeShowcaseState {
    pub theme: ThemeKind,
    pub allow_chrome_collapse: bool,
    pub typed_drag_step: usize,
    pub live_preview_active: bool,
    pub has_secondary_window: bool,
    pub closed_history_len: usize,
    pub last_status: String,
    pub active_hud: Option<DragFeedbackHudLayout>,
}

/// 最小 [`WorkspaceDelegate`] 实现，仅向框架提供标签元数据、页面内容、单例/克隆与关闭历史快照钩子。
struct IdeWorkspaceDelegate {
    docs: BTreeMap<ContentId, IdeDocEntry>,
    next_content_id: u64,
    status_snapshot: IdeShowcaseState,
    pending_closed_events: Vec<(WorkspaceNodeId, Vec<ContentId>)>,
}

impl IdeWorkspaceDelegate {
    fn new(initial_state: IdeShowcaseState) -> Self {
        let mut docs = BTreeMap::new();
        docs.insert(
            ContentId::new(1),
            IdeDocEntry {
                title: "src/main.rs".to_owned(),
                singleton: false,
                singleton_key: None,
                summary: "Entrypoint editor pane with stable ContentId mount key".to_owned(),
            },
        );
        docs.insert(
            ContentId::new(2),
            IdeDocEntry {
                title: "src/lib.rs".to_owned(),
                singleton: false,
                singleton_key: None,
                summary: "Library module pane supporting N-way split and live preview".to_owned(),
            },
        );
        docs.insert(
            SETTINGS_CONTENT_ID,
            IdeDocEntry {
                title: "Settings".to_owned(),
                singleton: true,
                singleton_key: Some("ide.settings".to_owned()),
                summary: "Global singleton settings tab (Ctrl clone degrades to move)".to_owned(),
            },
        );
        Self {
            docs,
            next_content_id: 10,
            status_snapshot: initial_state,
            pending_closed_events: Vec::new(),
        }
    }

    fn alloc_doc(&mut self, title: String, summary: String) -> ContentId {
        let cid = ContentId::new(self.next_content_id);
        self.next_content_id += 1;
        self.docs.insert(
            cid,
            IdeDocEntry {
                title,
                singleton: false,
                singleton_key: None,
                summary,
            },
        );
        cid
    }

    fn sync_status(&mut self, state: &IdeShowcaseState) {
        self.status_snapshot = state.clone();
    }

    fn take_pending_closed(&mut self) -> Vec<(WorkspaceNodeId, Vec<ContentId>)> {
        core::mem::take(&mut self.pending_closed_events)
    }

    fn render_showcase_toolbar(&self, bar: &mut ViewBuilder<'_>) {
        let theme_label = match self.status_snapshot.theme {
            ThemeKind::Light => "Theme: Light",
            ThemeKind::Dark => "Theme: Dark",
            ThemeKind::HighContrast => "Theme: HighContrast",
        };
        let collapse_label = if self.status_snapshot.allow_chrome_collapse {
            "Chrome Collapse: On"
        } else {
            "Chrome Collapse: Off"
        };
        let preview_label = if self.status_snapshot.live_preview_active {
            "Stop Live Preview"
        } else {
            "Live Preview"
        };
        let tear_label = if self.status_snapshot.has_secondary_window {
            "Dock Secondary Back"
        } else {
            "Tear Out Tab"
        };
        let restore_label = format!(
            "Restore Closed ({})",
            self.status_snapshot.closed_history_len
        );

        bar.row_wrap(ui_key!("showcase_toolbar"), 6.0, |row| {
            row.button(
                BTN_SPLIT_RIGHT,
                ButtonDesc::label("Split Right")
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Secondary),
            );
            row.button(
                BTN_NEST_WORKBENCH,
                ButtonDesc::label("Nest Workbench")
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Secondary),
            );
            row.button(
                BTN_CHROME_COLLAPSE,
                ButtonDesc::label(collapse_label)
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Secondary),
            );
            row.button(
                BTN_LIVE_PREVIEW,
                ButtonDesc::label(preview_label)
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Secondary),
            );
            row.button(
                BTN_CLONE_TAB,
                ButtonDesc::label("Clone Tab (Ctrl)")
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Secondary),
            );
            row.button(
                BTN_TEAR_OUT_DOCK,
                ButtonDesc::label(tear_label)
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Secondary),
            );
            row.button(
                BTN_RESTORE_CLOSED,
                ButtonDesc::label(restore_label)
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Secondary),
            );
            row.button(
                BTN_TYPED_DRAG,
                ButtonDesc::label("Typed Drag HUD")
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Secondary),
            );
            row.button(
                BTN_THEME_CYCLE,
                ButtonDesc::label(theme_label)
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Primary),
            );
        });
    }
}

impl WorkspaceDelegate for IdeWorkspaceDelegate {
    fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
        let entry = self.docs.get(&content_id);
        let title = entry
            .map(|doc| doc.title.clone())
            .unwrap_or_else(|| format!("untitled_{}.rs", content_id.raw()));
        let mut meta = WorkspaceTabMeta::new(title);
        if entry.is_some_and(|doc| doc.singleton) {
            meta = meta.with_icon(FluentIcon::Settings).with_badge("Singleton");
        }
        meta
    }

    fn render_content(
        &mut self,
        content_id: ContentId,
        ctx: &WorkspaceContentRenderContext,
        ui: &mut ViewBuilder<'_>,
    ) {
        let mut pane_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .padding(Edges::all(8.0))
            .gap(6.0)
            .flags(NodeFlags::CLIP);
        pane_desc.min_width = Dim::px(0.0);
        pane_desc.min_height = Dim::px(0.0);

        ui.container(ui_key!("pane_body"), pane_desc, |body| {
            // 仅在聚焦窗格内通过非作用域键发射展台工具栏，保证按钮键全局唯一且不污染内容零重建作用域。
            if ctx.is_focused_pane {
                body.unscoped(|unscoped_ui| {
                    self.render_showcase_toolbar(unscoped_ui);
                    unscoped_ui.divider(ui_key!("showcase_div"), DividerDesc::rule());
                });
            }

            let entry = self.docs.get(&content_id);
            let title = entry
                .map(|doc| doc.title.as_str())
                .unwrap_or("Workspace Page");
            let summary = entry
                .map(|doc| doc.summary.as_str())
                .unwrap_or("Built-in workspace pane");
            let is_singleton = entry.is_some_and(|doc| doc.singleton);

            body.row_wrap(ui_key!("pane_meta_row"), 6.0, |meta_row| {
                meta_row.badge(ui_key!("pane_title"), BadgeDesc::label(title));
                meta_row.badge(
                    ui_key!("pane_depth"),
                    BadgeDesc::label(format!(
                        "Depth: {} | TopInset: {:.0}dp",
                        ctx.nesting_depth, ctx.top_inset
                    )),
                );
                meta_row.badge(
                    ui_key!("pane_focus"),
                    BadgeDesc::label(if ctx.is_focused_pane {
                        "Focused Pane"
                    } else {
                        "Background Pane"
                    }),
                );
                if is_singleton {
                    meta_row.badge(ui_key!("pane_singleton"), BadgeDesc::label("Singleton Tab"));
                }
            });

            if let Some(hud) = &self.status_snapshot.active_hud {
                if ctx.is_focused_pane {
                    body.row_wrap(ui_key!("hud_strip"), 6.0, |hud_row| {
                        hud_row.badge(
                            ui_key!("hud_primary"),
                            BadgeDesc::label(format!("DragHUD: {}", hud.primary_label)),
                        );
                        if let Some(secondary) = &hud.secondary_label {
                            hud_row.badge(
                                ui_key!("hud_secondary"),
                                BadgeDesc::label(secondary.clone()),
                            );
                        }
                        if let Some(badge) = &hud.badge_label {
                            hud_row.badge(ui_key!("hud_badge"), BadgeDesc::label(badge.clone()));
                        }
                    });
                }
            }

            if is_singleton {
                body.card(ui_key!("settings_card"), CardDesc::default(), |card| {
                    card.badge(ui_key!("settings_summary"), BadgeDesc::label(summary));
                    card.badge(
                        ui_key!("settings_status"),
                        BadgeDesc::label(self.status_snapshot.last_status.clone()),
                    );
                });
            } else {
                body.card(ui_key!("editor_card"), CardDesc::default(), |card| {
                    card.badge(ui_key!("editor_summary"), BadgeDesc::label(summary));
                    card.add(
                        ui_key!("code_editor"),
                        CodeEditorDesc::new(Rect::new(0.0, 0.0, 560.0, 220.0), 24, 1),
                    );
                });
            }
        });
    }

    fn is_singleton(&self, content_id: ContentId) -> bool {
        self.docs.get(&content_id).is_some_and(|doc| doc.singleton)
    }

    fn singleton_key(&self, content_id: ContentId) -> Option<String> {
        self.docs
            .get(&content_id)
            .and_then(|doc| doc.singleton_key.clone())
    }

    fn clone_content(&mut self, content_id: ContentId) -> Option<ContentId> {
        if self.is_singleton(content_id) {
            return None;
        }
        let base_title = self
            .docs
            .get(&content_id)
            .map(|doc| doc.title.clone())
            .unwrap_or_else(|| format!("doc_{}.rs", content_id.raw()));
        let new_id = self.alloc_doc(
            format!("{base_title} (Copy)"),
            "Cloned via Ctrl+Drag or Clone Tab action".to_owned(),
        );
        Some(new_id)
    }

    fn create_default_content(&mut self) -> Option<ContentId> {
        let next = self.next_content_id;
        Some(self.alloc_doc(
            format!("untitled_{next}.rs"),
            "Created from workspace tab strip + button".to_owned(),
        ))
    }

    fn snapshot_state(&self, content_id: ContentId) -> Option<WorkspaceContentSnapshot> {
        let entry = self.docs.get(&content_id)?;
        Some(WorkspaceContentSnapshot::persistable(entry.summary.clone()))
    }

    fn restore_from_snapshot(&mut self, payload: &ClosedTabPayload) -> Option<ContentId> {
        let cid = payload.content_id;
        self.docs.entry(cid).or_insert_with(|| IdeDocEntry {
            title: payload.title.clone(),
            singleton: cid == SETTINGS_CONTENT_ID,
            singleton_key: (cid == SETTINGS_CONTENT_ID).then(|| "ide.settings".to_owned()),
            summary: payload
                .opaque_state
                .clone()
                .unwrap_or_else(|| "Restored from ClosedTabHistory".to_owned()),
        });
        Some(cid)
    }

    fn on_lifecycle_event(&mut self, event: &WorkspaceLifecycleEvent) {
        if let WorkspaceLifecycleEvent::Closed {
            content_ids,
            from_group,
            ..
        } = event
        {
            self.pending_closed_events
                .push((*from_group, content_ids.clone()));
        }
    }
}

/// 端到端工作区展台应用宿主。
pub struct IdeWorkspaceApp {
    shell: WorkspaceWindowShell,
    delegate: IdeWorkspaceDelegate,
    coordinator: WorkspaceDragCoordinator,
    closed_history: ClosedTabHistory,
    secondary_workspace: Option<Workspace>,
    drop_target: IdeDropZoneTarget,
    clock_ms: u64,
}

impl Default for IdeWorkspaceApp {
    fn default() -> Self {
        Self::new()
    }
}

impl IdeWorkspaceApp {
    /// 构造默认展台应用（初始为单窗格壳层融合，含代码页与 `Settings` 全局单例页）。
    #[must_use]
    pub fn new() -> Self {
        let mut workspace = Workspace::new(
            MAIN_WINDOW_ID,
            true,
            ContentId::new(1),
            WorkspacePolicy::default(),
        );
        let root_group = workspace.focused_group_id();
        let _ = workspace.add_tab(root_group, ContentId::new(2), false);
        let _ = workspace.add_tab(root_group, SETTINGS_CONTENT_ID, false);
        if let Some(first_slot) = workspace
            .root()
            .find_group(root_group)
            .and_then(|group| group.slots.first().map(|slot| slot.id))
        {
            let _ = workspace.activate_tab(root_group, first_slot);
        }

        let initial_state = IdeShowcaseState {
            theme: ThemeKind::Light,
            allow_chrome_collapse: false,
            typed_drag_step: 0,
            live_preview_active: false,
            has_secondary_window: false,
            closed_history_len: 0,
            last_status: "Ready: single-pane fused workspace".to_owned(),
            active_hud: None,
        };

        let mut coordinator = WorkspaceDragCoordinator::new();
        coordinator.set_monitor_bounds(vec![Rect::new(0.0, 0.0, 1920.0, 1080.0)]);

        Self {
            shell: WorkspaceWindowShell::new(workspace, WorkspaceShellConfig::default()),
            delegate: IdeWorkspaceDelegate::new(initial_state),
            coordinator,
            closed_history: ClosedTabHistory::default(),
            secondary_workspace: None,
            drop_target: IdeDropZoneTarget::new(),
            clock_ms: 1_000,
        }
    }

    /// 获取内置工作区窗口外壳只读引用（供无头验证断言）。
    #[must_use]
    pub const fn shell(&self) -> &WorkspaceWindowShell {
        &self.shell
    }

    /// 获取统一拖拽协调器只读引用（供无头验证断言）。
    #[must_use]
    pub const fn coordinator(&self) -> &WorkspaceDragCoordinator {
        &self.coordinator
    }

    /// 获取进程级 4 态关闭历史只读引用（供无头验证断言）。
    #[must_use]
    pub const fn closed_history(&self) -> &ClosedTabHistory {
        &self.closed_history
    }

    fn record_delegate_closed_tabs(&mut self, state: &mut IdeShowcaseState) {
        for (group_id, content_ids) in self.delegate.take_pending_closed() {
            for cid in content_ids {
                self.clock_ms += 100;
                let meta = self.delegate.tab_meta(cid);
                let snap = self.delegate.snapshot_state(cid).unwrap_or_default();
                let payload = ClosedTabPayload {
                    content_id: cid,
                    title: meta.title,
                    icon_key: snap.icon_key,
                    pinned: false,
                    opaque_state: snap.opaque_state,
                    persistable: snap.capture_policy.persistable,
                };
                self.closed_history.push_single_tab(
                    payload,
                    RestoreAnchor {
                        window_id: MAIN_WINDOW_ID,
                        group_id,
                        tab_index: 0,
                    },
                    snap.capture_policy,
                    self.clock_ms,
                );
            }
        }
        state.closed_history_len = self.closed_history.len();
    }

    fn sync_live_drag_workspace(&mut self, state: &mut IdeShowcaseState) {
        let synced = self
            .coordinator
            .live_tab_drag_session()
            .and_then(|session| session.window(MAIN_WINDOW_ID))
            .map(|entry| entry.workspace.clone());
        let insert_ind = self.coordinator.live_insert_indicator();
        if let Some(ws) = synced {
            self.shell.sync_workspace_from_live_drag(ws, insert_ind, false);
        }
        let active = self.coordinator.is_browser_live_tab_drag_active();
        self.shell.set_hover_preview_suppressed(active);
        state.live_preview_active = active;
        // 工作区实时拖拽严格零 HUD（ADR-0067）。
        state.active_hud = None;
    }

    fn active_slot_and_content(&self) -> Option<(WorkspaceNodeId, SlotId, Option<ContentId>)> {
        let group_id = self.shell.workspace().focused_group_id();
        let group = self.shell.workspace().root().find_group(group_id)?;
        let slot_id = group
            .active_slot
            .or_else(|| group.slots.first().map(|slot| slot.id))?;
        let slot = group.find_slot(slot_id)?;
        let content_id = slot.leaf_content_ids().first().copied();
        Some((group_id, slot_id, content_id))
    }

    fn find_existing_singleton(&self, content_id: ContentId) -> Option<ExistingTabLocation> {
        if !self.delegate.is_singleton(content_id) {
            return None;
        }
        for group_id in self.shell.workspace().root().collect_group_ids() {
            if let Some(group) = self.shell.workspace().root().find_group(group_id) {
                for slot in &group.slots {
                    if let TabSlotKind::Page(cid) = slot.kind {
                        if cid == content_id {
                            return Some(ExistingTabLocation {
                                window_id: MAIN_WINDOW_ID,
                                group_id,
                                slot_id: slot.id,
                            });
                        }
                    }
                }
            }
        }
        None
    }

    fn handle_split_right(&mut self, state: &mut IdeShowcaseState) {
        let group_id = self.shell.workspace().focused_group_id();
        let next_idx = self.delegate.next_content_id;
        let new_cid = self.delegate.alloc_doc(
            format!("pane_{next_idx}.rs"),
            "N-way split pane driven by controlled SplitPane weights".to_owned(),
        );
        if self
            .shell
            .workspace_mut()
            .split_group(group_id, SplitDirection::Right, new_cid)
            .is_ok()
        {
            state.last_status = "Split right committed (N-way flattened)".to_owned();
        }
    }

    fn handle_nest_workbench(&mut self, state: &mut IdeShowcaseState) {
        let group_id = self.shell.workspace().focused_group_id();
        let c1 = self.delegate.alloc_doc(
            "nested_scene.rs".to_owned(),
            "Nested workbench inner pane A".to_owned(),
        );
        let c2 = self.delegate.alloc_doc(
            "nested_inspector.rs".to_owned(),
            "Nested workbench inner pane B".to_owned(),
        );
        if let Ok((nested_slot, inner_gid)) = self.shell.workspace_mut().create_nested_workbench(
            group_id,
            vec![c1, c2],
            Some("Workbench".to_owned()),
        ) {
            let _ = self
                .shell
                .workspace_mut()
                .activate_tab(group_id, nested_slot);
            let _ = self.shell.workspace_mut().focus_group(inner_gid);
            state.last_status = "Created nested workbench (wheel/arrows switch levels)".to_owned();
        }
    }

    fn handle_toggle_chrome_collapse(&mut self, state: &mut IdeShowcaseState) {
        state.allow_chrome_collapse = !state.allow_chrome_collapse;
        self.shell.config_mut().allow_chrome_collapse = state.allow_chrome_collapse;
        state.last_status = if state.allow_chrome_collapse {
            "Chrome collapse enabled for fused single pane".to_owned()
        } else {
            "Chrome collapse disabled".to_owned()
        };
    }

    fn handle_toggle_live_preview(&mut self, state: &mut IdeShowcaseState) {
        if self.coordinator.is_browser_live_tab_drag_active()
            || self.coordinator.active_drag_kind().is_active()
        {
            let _ = self
                .coordinator
                .cancel_live_tab_drag(DragCancelReason::EscapeKey);
            if let Some(restored) = self
                .coordinator
                .take_last_live_windows()
                .into_iter()
                .find(|w| w.window_id == MAIN_WINDOW_ID)
            {
                self.shell
                    .sync_workspace_from_live_drag(restored.workspace, None, false);
            }
            self.shell.set_hover_preview_suppressed(false);
            state.live_preview_active = false;
            state.active_hud = None;
            state.last_status = "Live tab drag cancelled and rolled back".to_owned();
            return;
        }
        let Some((_group_id, slot_id, content_id)) = self.active_slot_and_content() else {
            return;
        };
        let is_singleton = content_id.is_some_and(|cid| self.delegate.is_singleton(cid));
        let main_bounds = LayoutRect::new(0.0, 0.0, 1280.0, 800.0);
        let main_entry = self
            .shell
            .build_live_window_entry(main_bounds, main_bounds, None);
        let scale_factor = self.shell.window_scale_factor();
        self.clock_ms += 16;
        if self
            .coordinator
            .begin_live_tab_drag(
                vec![main_entry],
                LiveTabDragStartParams {
                    source_window: MAIN_WINDOW_ID,
                    slot_id,
                    press_cursor: Point2D::new(120.0, 20.0),
                    duplicate_requested: false,
                    is_singleton,
                    next_window_id: SECONDARY_WINDOW_ID.raw(),
                },
                DragPolicy::default(),
                self.clock_ms,
                scale_factor,
            )
            .is_ok()
        {
            self.clock_ms += 100;
            let _ = self.coordinator.update_live_tab_drag_at(
                Point2D::new(1180.0, 400.0),
                WorkspaceDragModifiers::default(),
                self.clock_ms,
            );
            self.sync_live_drag_workspace(state);
            state.last_status =
                "Live tab drag session active (zero preview box, zero HUD)".to_owned();
        }
    }

    fn handle_clone_tab(&mut self, state: &mut IdeShowcaseState) {
        let Some((group_id, slot_id, content_id)) = self.active_slot_and_content() else {
            return;
        };
        let fallback_seed = self.delegate.next_content_id + 100;
        let result = {
            let mut provider = DelegateCloneProvider::new(&mut self.delegate, fallback_seed);
            self.shell
                .workspace_mut()
                .clone_tab(group_id, slot_id, None, &mut provider)
        };
        match result {
            Ok((CloneOutcome::Cloned { .. }, _)) => {
                let hud = build_drag_hud_layout(&DragFeedbackHudSpec::TabDrag {
                    intent_label: "Clone Tab".to_owned(),
                    hierarchy_breadcrumb: vec!["Workspace".to_owned()],
                    duplicate_copy: true,
                    nest_mode: false,
                    blocked: false,
                    reject_reason: None,
                    key_hints: DragFeedbackHudSpec::build_tab_drag_key_hints(
                        true, true, false, false, false,
                    ),
                });
                state.active_hud = Some(hud);
                state.last_status = "Cloned active tab (Ctrl copy)".to_owned();
            }
            Ok((CloneOutcome::FallbackToMoveSingleton { .. }, _)) => {
                let title = content_id
                    .map(|cid| self.delegate.tab_meta(cid).title)
                    .unwrap_or_else(|| "Singleton".to_owned());
                let hud = build_drag_hud_layout(&DragFeedbackHudSpec::TabDrag {
                    intent_label: format!("Move {title} (Singleton)"),
                    hierarchy_breadcrumb: vec!["Workspace".to_owned()],
                    duplicate_copy: false,
                    nest_mode: false,
                    blocked: false,
                    reject_reason: Some("Singleton tab cannot be duplicated".to_owned()),
                    key_hints: DragFeedbackHudSpec::build_tab_drag_key_hints(
                        true, false, false, true, false,
                    ),
                });
                state.active_hud = Some(hud);
                state.last_status = "Singleton protected: Ctrl copy degraded to move".to_owned();
            }
            Ok((CloneOutcome::RejectedAllSingletons { .. }, _)) => {
                state.last_status =
                    "Nested clone rejected: all inner tabs are singletons".to_owned();
            }
            Err(_) => {}
        }
    }

    fn handle_tear_out_or_dock_back(&mut self, state: &mut IdeShowcaseState) {
        let main_bounds = LayoutRect::new(0.0, 0.0, 1280.0, 800.0);
        let scale_factor = self.shell.window_scale_factor();

        // 若已有副窗，演示单标签副窗拖入主窗标签栏 0ms 即时吸回与权威回收（ADR-0067）。
        if let Some(sec_ws) = self.secondary_workspace.clone() {
            let main_entry = self
                .shell
                .build_live_window_entry(main_bounds, main_bounds, None);
            let sec_bounds = LayoutRect::new(1320.0, 60.0, 640.0, 480.0);
            let sec_slot_id = sec_ws
                .root()
                .find_group(sec_ws.focused_group_id())
                .and_then(|g| g.slots.first().map(|s| s.id));
            let Some(sec_slot_id) = sec_slot_id else {
                return;
            };
            let sec_entry = LiveWindowEntry::new(
                SECONDARY_WINDOW_ID,
                false,
                sec_bounds,
                sec_ws,
                SnapshotLayoutMetrics::default(),
            );
            self.clock_ms += 100;
            if self
                .coordinator
                .begin_live_tab_drag(
                    vec![main_entry, sec_entry],
                    LiveTabDragStartParams {
                        source_window: SECONDARY_WINDOW_ID,
                        slot_id: sec_slot_id,
                        press_cursor: Point2D::new(1360.0, 80.0),
                        duplicate_requested: false,
                        is_singleton: false,
                        next_window_id: SECONDARY_WINDOW_ID.raw() + 10,
                    },
                    DragPolicy::default(),
                    self.clock_ms,
                    scale_factor,
                )
                .is_ok()
            {
                // 拖入主窗标签栏磁吸带中心（兼容融合单窗格与分屏内嵌标签栏，0ms 即时吸回）。
                let target_tab_bar_y = if self.shell.is_shell_fused() {
                    f64::from(self.shell.config().fused_title_bar_height * 0.5)
                } else {
                    f64::from(
                        self.shell.config().split_title_bar_height
                            + self.shell.config().embedded_tab_bar_height * 0.5,
                    )
                };
                self.clock_ms += 16;
                let _ = self.coordinator.update_live_tab_drag_at(
                    Point2D::new(220.0, target_tab_bar_y),
                    WorkspaceDragModifiers::default(),
                    self.clock_ms,
                );
                if let Some((_step, windows)) = self.coordinator.commit_live_tab_drag_with_windows()
                {
                    if let Some(updated_main) =
                        windows.into_iter().find(|w| w.window_id == MAIN_WINDOW_ID)
                    {
                        self.shell.sync_workspace_from_live_drag(
                            updated_main.workspace,
                            None,
                            false,
                        );
                        self.secondary_workspace = None;
                        state.has_secondary_window = false;
                        state.last_status =
                            "Secondary window re-attached live into main tab strip".to_owned();
                    }
                }
            }
            return;
        }

        // 否则演示浏览器式实时拆窗拖出（超 36dp 立即拆出 100% 不透明独立真窗口）。
        let Some((_group_id, slot_id, content_id)) = self.active_slot_and_content() else {
            return;
        };
        let main_entry = self
            .shell
            .build_live_window_entry(main_bounds, main_bounds, None);
        self.clock_ms += 100;
        if self
            .coordinator
            .begin_live_tab_drag(
                vec![main_entry],
                LiveTabDragStartParams {
                    source_window: MAIN_WINDOW_ID,
                    slot_id,
                    press_cursor: Point2D::new(120.0, 20.0),
                    duplicate_requested: false,
                    is_singleton: content_id.is_some_and(|cid| self.delegate.is_singleton(cid)),
                    next_window_id: SECONDARY_WINDOW_ID.raw(),
                },
                DragPolicy::default(),
                self.clock_ms,
                scale_factor,
            )
            .is_ok()
        {
            self.clock_ms += 16;
            let _ = self.coordinator.update_live_tab_drag_at(
                Point2D::new(1600.0, 320.0),
                WorkspaceDragModifiers::default(),
                self.clock_ms,
            );
            if let Some((_step, windows)) = self.coordinator.commit_live_tab_drag_with_windows() {
                if let Some(updated_main) =
                    windows.iter().find(|w| w.window_id == MAIN_WINDOW_ID)
                {
                    self.shell.sync_workspace_from_live_drag(
                        updated_main.workspace.clone(),
                        None,
                        false,
                    );
                }
                if let Some(detached) = windows
                    .into_iter()
                    .find(|w| w.window_id == SECONDARY_WINDOW_ID)
                {
                    let leaf_count = detached.workspace.total_leaf_tab_count();
                    self.secondary_workspace = Some(detached.workspace);
                    state.has_secondary_window = true;
                    state.last_status = format!(
                        "Slot detached live into independent window ({leaf_count} leaf tabs)"
                    );
                }
            }
        }
    }

    fn handle_restore_closed(&mut self, state: &mut IdeShowcaseState) {
        let Some(entry) = self.closed_history.pop_latest() else {
            state.last_status = "ClosedTabHistory is empty".to_owned();
            return;
        };
        let monitors = [WorkAreaRect::new(0, 0, 1920, 1080)];
        let plan = {
            let live_windows = [self.shell.workspace()];
            let ctx = RestoreContext {
                live_windows: &live_windows,
                focused_window_id: Some(MAIN_WINDOW_ID),
                monitors: &monitors,
            };
            resolve_restore_plan(&entry, &ctx, |cid| self.find_existing_singleton(cid))
        };

        match plan {
            RestorePlan::ActivateExistingSingleton {
                group_id, slot_id, ..
            } => {
                let _ = self.shell.workspace_mut().activate_tab(group_id, slot_id);
                state.last_status = "Restored singleton by activating existing tab".to_owned();
            }
            RestorePlan::RestoreSingleTab { payload, target } => {
                if let Some(cid) = self.delegate.restore_from_snapshot(&payload) {
                    let _ =
                        self.shell
                            .workspace_mut()
                            .add_tab(target.group_id, cid, payload.pinned);
                    state.last_status = format!("Restored closed tab: {}", payload.title);
                }
            }
            RestorePlan::RestoreBatchTabs { items, .. } => {
                let mut restored = 0usize;
                for item in items {
                    if let unbound_workspace::BatchRestoreItemPlan::RestoreTab { payload, target } =
                        item
                    {
                        if let Some(cid) = self.delegate.restore_from_snapshot(&payload) {
                            let _ = self.shell.workspace_mut().add_tab(
                                target.group_id,
                                cid,
                                payload.pinned,
                            );
                            restored += 1;
                        }
                    }
                }
                state.last_status = format!("Restored batch of {restored} tabs");
            }
            RestorePlan::RestoreNestedWorkbench {
                title,
                body_tree,
                target,
                ..
            } => {
                let _ =
                    self.shell
                        .workspace_mut()
                        .add_nested_tab(target.group_id, body_tree, title);
                state.last_status = "Restored closed nested workbench".to_owned();
            }
            RestorePlan::RecreateWindow { payloads, .. } => {
                state.last_status = format!("Recreated closed window with {} tabs", payloads.len());
            }
            RestorePlan::NoAvailableTarget => {
                state.last_status = "No live pane available for restore".to_owned();
            }
        }
        state.closed_history_len = self.closed_history.len();
    }

    fn handle_typed_drag_demo(&mut self, state: &mut IdeShowcaseState) {
        let step = state.typed_drag_step % 4;
        state.typed_drag_step += 1;

        let (payload, item_count) = match step {
            0 => (
                DragPayload::new().with_standard(StandardPayload::Files(vec![
                    PathBuf::from("src/main.rs"),
                    PathBuf::from("Cargo.toml"),
                ])),
                2,
            ),
            1 => (
                DragPayload::new().with_standard(StandardPayload::Text("fn main() {}".to_owned())),
                1,
            ),
            2 => (
                DragPayload::new().with_standard(StandardPayload::Url {
                    url: "https://example.invalid/docs/workspace".to_owned(),
                    title: Some("Workspace Docs".to_owned()),
                }),
                1,
            ),
            _ => (
                DragPayload::from_files(vec![PathBuf::from("assets/shader.wgsl")]).with_custom(
                    WorkspaceAssetPayload {
                        asset_id: "shader-01".to_owned(),
                        kind: "WGSL".to_owned(),
                    },
                ),
                1,
            ),
        };

        let drop_ctx = DropContext {
            pointer: [320.0, 240.0],
            modifiers: DragModifiers {
                ctrl: step == 0,
                shift: false,
                alt: false,
            },
            same_volume: true,
            is_external: false,
        };
        let response = negotiate_drop_target(&self.drop_target, &payload, &drop_ctx);
        let spec = match response {
            DropResponse::Accept {
                effect,
                target_label,
                requires_hold_gate,
                ..
            } => DragFeedbackHudSpec::InAppFileDrag {
                effect,
                item_count,
                target_label: Some(target_label),
                hold_progress: requires_hold_gate.then_some(0.65),
                reject_reason: None,
            },
            DropResponse::Reject { reason } => DragFeedbackHudSpec::InAppFileDrag {
                effect: DropEffect::None,
                item_count,
                target_label: None,
                hold_progress: None,
                reject_reason: Some(reason),
            },
            DropResponse::Ignore => DragFeedbackHudSpec::InAppFileDrag {
                effect: DropEffect::None,
                item_count,
                target_label: None,
                hold_progress: None,
                reject_reason: Some("Ignored incompatible payload".to_owned()),
            },
        };
        let layout = build_drag_hud_layout(&spec);
        state.last_status = format!("Typed drag negotiated: {}", layout.primary_label);
        state.active_hud = Some(layout);
    }

    fn close_active_tab_into_history(&mut self, state: &mut IdeShowcaseState) {
        let Some((group_id, slot_id, content_id)) = self.active_slot_and_content() else {
            return;
        };
        let mut hook = AllowAllCloseHook;
        let mut seed = 9000u64;
        if let Ok(CloseTabOutcome::Closed { events, .. }) =
            self.shell
                .workspace_mut()
                .close_tab(group_id, slot_id, &mut hook, || {
                    seed += 1;
                    ContentId::new(seed)
                })
        {
            for ev in &events {
                self.delegate.on_lifecycle_event(ev);
            }
            self.record_delegate_closed_tabs(state);
            let label = content_id
                .map(|cid| self.delegate.tab_meta(cid).title)
                .unwrap_or_else(|| "Tab".to_owned());
            state.last_status = format!("Closed {label} into ClosedTabHistory");
        }
    }
}

impl Application for IdeWorkspaceApp {
    type State = IdeShowcaseState;

    fn init(&mut self, ctx: &mut AppContext) -> Self::State {
        ctx.theme = ThemeKind::Light;
        self.delegate.status_snapshot.clone()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        // 1. 快捷键 Ctrl+Shift+T 恢复最近关闭历史。
        if let AppEvent::Key {
            key: AppKey::Character(ch),
            pressed: true,
            modifiers,
        } = &event
        {
            if modifiers.ctrl && modifiers.shift && ch.eq_ignore_ascii_case(&'t') {
                self.handle_restore_closed(state);
                self.delegate.sync_status(state);
                return EventOutcome::stopping(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
        }

        // 2. 实时标签拖拽激活时，方向键驱动目标落点微调并保持零 HUD。
        if self.coordinator.is_browser_live_tab_drag_active() {
            if let AppEvent::Key {
                key: AppKey::Up | AppKey::Down | AppKey::Left | AppKey::Right,
                pressed: true,
                ..
            } = &event
            {
                let target = match event {
                    AppEvent::Key {
                        key: AppKey::Up, ..
                    } => Point2D::new(640.0, 22.0),
                    AppEvent::Key {
                        key: AppKey::Down, ..
                    } => Point2D::new(640.0, 740.0),
                    AppEvent::Key {
                        key: AppKey::Left, ..
                    } => Point2D::new(60.0, 400.0),
                    _ => Point2D::new(1220.0, 400.0),
                };
                self.clock_ms += 100;
                let _ = self.coordinator.update_live_tab_drag_at(
                    target,
                    WorkspaceDragModifiers::default(),
                    self.clock_ms,
                );
                self.sync_live_drag_workspace(state);
                self.delegate.sync_status(state);
                return EventOutcome::stopping(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
        }

        // 3. 展台交互按钮。
        if let AppEvent::Click { node, .. } = event {
            let handled = match node {
                BTN_SPLIT_RIGHT => {
                    self.handle_split_right(state);
                    true
                }
                BTN_NEST_WORKBENCH => {
                    self.handle_nest_workbench(state);
                    true
                }
                BTN_CHROME_COLLAPSE => {
                    self.handle_toggle_chrome_collapse(state);
                    true
                }
                BTN_LIVE_PREVIEW => {
                    self.handle_toggle_live_preview(state);
                    true
                }
                BTN_CLONE_TAB => {
                    self.handle_clone_tab(state);
                    true
                }
                BTN_TEAR_OUT_DOCK => {
                    self.handle_tear_out_or_dock_back(state);
                    true
                }
                BTN_RESTORE_CLOSED => {
                    self.handle_restore_closed(state);
                    true
                }
                BTN_TYPED_DRAG => {
                    self.handle_typed_drag_demo(state);
                    true
                }
                BTN_THEME_CYCLE => {
                    state.theme = match state.theme {
                        ThemeKind::Light => ThemeKind::Dark,
                        ThemeKind::Dark => ThemeKind::HighContrast,
                        ThemeKind::HighContrast => ThemeKind::Light,
                    };
                    ctx.theme = state.theme;
                    state.last_status = format!("Switched theme to {:?}", state.theme);
                    true
                }
                _ => false,
            };
            if handled {
                self.delegate.sync_status(state);
                return EventOutcome::stopping(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
        }

        // 4. 其余指针、滚轮、关闭钮与 Esc 取消链全部交由框架内置 WorkspaceWindowShell 处理。
        let shell_out = self.shell.handle_event(&event, ctx, &mut self.delegate);
        self.record_delegate_closed_tabs(state);
        self.delegate.sync_status(state);
        shell_out.into_event_outcome()
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        self.delegate.sync_status(state);
        self.shell.render(view, &mut self.delegate);
    }
}

fn click_button(runtime: &mut AppRuntime<IdeWorkspaceApp>, key: u64) {
    let rect = runtime
        .widget_rect(key)
        .unwrap_or_else(|| panic!("expected button {key} to be mounted"));
    let center = rect.center();
    runtime.pointer_move(center);
    let _ = runtime.pointer_down(center, PointerButton::Left);
    let _ = runtime.pointer_up(center, PointerButton::Left);
    let _ = runtime.frame(1.0 / 60.0);
}

/// 无头端到端烟雾校验：走通展台全部核心工作区与拖拽演示链路。
pub fn run_headless_check() {
    let mut runtime = AppRuntime::new(IdeWorkspaceApp::new(), Vec2::new(1280.0, 800.0));
    let initial = runtime.frame(0.0);
    assert!(
        initial.primitives > 0,
        "IDE workspace showcase should emit primitives"
    );
    assert!(
        runtime.app().shell().is_shell_fused(),
        "initial single-pane workspace should be shell fused"
    );

    // 1. 主题三态循环切换（Light -> Dark -> HighContrast -> Light）。
    click_button(&mut runtime, BTN_THEME_CYCLE);
    assert_eq!(runtime.state().theme, ThemeKind::Dark);
    click_button(&mut runtime, BTN_THEME_CYCLE);
    assert_eq!(runtime.state().theme, ThemeKind::HighContrast);
    let hc_report = runtime.frame(1.0 / 60.0);
    assert!(hc_report.primitives > 0);
    click_button(&mut runtime, BTN_THEME_CYCLE);
    assert_eq!(runtime.state().theme, ThemeKind::Light);

    // 2. 沉浸顶栏折叠切换。
    click_button(&mut runtime, BTN_CHROME_COLLAPSE);
    assert!(runtime.app().shell().config().allow_chrome_collapse);

    // 3. 顶层分屏（退出壳层融合进入多窗格模式）。
    click_button(&mut runtime, BTN_SPLIT_RIGHT);
    assert!(runtime.app().shell().is_split());
    assert!(!runtime.app().shell().is_shell_fused());

    // 4. 在聚焦窗格内创建嵌套工作台，并开启实时布局预览验证方向键层级切换。
    click_button(&mut runtime, BTN_NEST_WORKBENCH);
    assert!(runtime.app().shell().workspace().root().max_nesting_depth() >= 1);
    click_button(&mut runtime, BTN_LIVE_PREVIEW);
    assert!(runtime.state().live_preview_active);
    let _ = runtime.key(AppKey::Up, true, Modifiers::default());
    let _ = runtime.frame(1.0 / 60.0);
    assert!(runtime.app().coordinator().active_drag_kind().is_active());
    click_button(&mut runtime, BTN_LIVE_PREVIEW);
    assert!(!runtime.state().live_preview_active);

    // 5. 多形态拖拽协商（Files / Text / Url / Custom）与 DragFeedbackHud 胶囊更新。
    for _ in 0..4 {
        click_button(&mut runtime, BTN_TYPED_DRAG);
        assert!(runtime.state().active_hud.is_some());
    }

    // 6. 浏览器式实时拆窗拖出独立真窗口与标签栏 0ms 即时吸回。
    click_button(&mut runtime, BTN_TEAR_OUT_DOCK);
    assert!(runtime.state().has_secondary_window);
    click_button(&mut runtime, BTN_TEAR_OUT_DOCK);
    assert!(!runtime.state().has_secondary_window);

    // 7. 克隆当前页。
    click_button(&mut runtime, BTN_CLONE_TAB);
    assert!(runtime.state().active_hud.is_some());

    // 8. 关闭标签入栈并通过 Ctrl+Shift+T 恢复。
    {
        let (app, state) = runtime.application_and_state_mut();
        app.close_active_tab_into_history(state);
    }
    assert!(!runtime.app().closed_history().is_empty());
    let _ = runtime.key(
        AppKey::Character('t'),
        true,
        Modifiers {
            ctrl: true,
            shift: true,
            alt: false,
            meta: false,
        },
    );
    let _ = runtime.frame(1.0 / 60.0);
    assert!(runtime.app().closed_history().is_empty());
}

#[test]
fn test_04_docking_ide_workspace_headless() {
    run_headless_check();
}

fn main() -> Result<(), PlatformError> {
    if std::env::args().any(|arg| arg == "--headless-check") {
        run_headless_check();
        println!("04_docking_ide_workspace: headless check passed cleanly!");
        return Ok(());
    }

    let config = WindowConfig {
        title: "04_docking_ide_workspace - Unbound UI".to_owned(),
        width: 1280,
        height: 800,
        ..Default::default()
    };
    run_windowed(IdeWorkspaceApp::new(), config)
}
