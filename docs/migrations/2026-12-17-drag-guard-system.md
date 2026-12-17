---
id: 2026-12-17-drag-guard-system
kind: breaking
crates:
  - unbound-workspace
  - unbound-widgets
  - unbound-platform
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0140
summary: 引入框架级多层防误触拖拽守卫体系（DragGuardSession、DropSafetyClass 与私有构造 DropCommitGrant），破坏性移除 DropResponse::Accept::requires_hold_gate，扩展 DragFeedbackHudSpec::InAppFileDrag::guard_state，合并重名 ReorderDragSession，并补齐 Facade 重导出与静态防绕过门禁。
verification:
  - 确认下游所有 DropTarget::negotiate 实现已将 DropResponse::Accept 中的 requires_hold_gate 替换为必填 safety: DropSafetyClass，且最终落盘提交函数经由 DragGuardSession::evaluate_release 签发的 DropCommitGrant 放行。
  - 确认下游已拆除业务壳层中重复手写的拖拽起拖阈值与误拖释放判定，统一由 unbound-ui 导出的 DragGuardSession（含 DragGuardProfile 与 DragGuardConfig）驱动，并在 Esc / 右键 / CaptureLost 时原子清空会话。
  - 确认下游所有 DragFeedbackHudSpec::InAppFileDrag 构造点已传入 guard_state: DragGuardVisualState，且无头拖拽回归测试改用显式单调时钟 now_ms: u64 推进（零 sleep、零测试期跳过门控）。
---

## 变更摘要

- **`unbound-workspace` 防误触守卫状态机与类型门禁（#2067）**：
  - 破坏性移除 `DropResponse::Accept` 的 `requires_hold_gate: bool`，替换为必填字段 `safety: DropSafetyClass`（`Destructive` / `Mutating` / `Reversible` / `InteractiveMenu`），并提供 `resolve_effective_safety(declared, effect)` 在 `DropEffect::Copy` 语义下将 `Mutating` 自动降档为 `Reversible`（`Destructive` 永不降档）。
  - 新增 `drag_guard` 模块，导出显式单调时钟（`now_ms: u64`）驱动的四层正交状态机 `DragGuardSession`、私有构造提交凭证 `DropCommitGrant`（唯一签发入口 `DragGuardSession::evaluate_release`）、六档策略 `DragGuardProfile`、三档纯内存预设 `DragGuardPreset::{Standard, Strict, Relaxed}`（严禁 `Off`/`Disabled`，构造器与 Serde 双重安全下限钳制）及 `DragGuardVisualState` / `DragGuardCancelReason` / `DropTargetId`。
- **`unbound-ui` Facade 统一重导出（#2067）**：
  - 在 `crates/unbound-ui/src/lib.rs` 完整重导出 `unbound_workspace` 的拖拽仲裁与防误触守卫全部公开类型与常量、`unbound_app::{DragCancelReason, DragWatchdog}` 及 `unbound_widgets::{DragFeedbackHudSpec, DragHudLabels}`，下游桌面应用可直接从 `unbound_ui::*` 单源引入。
- **`unbound-widgets` 重排单源化与 HUD 视觉态扩展（#2068）**：
  - `DragFeedbackHudSpec::InAppFileDrag` 新增必填字段 `guard_state: DragGuardVisualState`；`DragHudLabels` 新增 `keep_dragging_to_activate`、`release_to_cancel`、`hold_to_confirm_destructive` 7 语种文案。
  - 合并消除 `reorderable_list::ReorderDragSession` 重名定义，全仓统一复用 `unbound_widgets::reorder::ReorderDragSession`（底层由 `DragGuardSession(LayoutReorder)` 驱动，`REORDER_DRAG_THRESHOLD_DP = 6.0dp`），并移除历史别名 `ReorderOverlayDragSession` / `OVERLAY_REORDER_DRAG_THRESHOLD_DP`。
  - `FileDrop`、`TreeView`、`GenericDataTable` 与 `VirtualMasonry` 接入 `DragGuardSession`、`DropTarget` 协商与凭 `DropCommitGrant` 提交。
- **`unbound-app` 与 `unbound-platform` 取消链路与外拖交棒门控（#2068）**：
  - `AppRuntime` 集成 `DragGuardSession`（`drag_guard()` / `drag_guard_mut()` / `set_drag_guard_config()` / `cancel_active_drag_session()`），统一 `Esc`、右键取消（豁免 `InteractiveMenu`）、`CaptureLost` 与 `DragWatchdog` 原子清空 `DragGuardSession + DragSessionArbitrator`。
  - Windows OLE (`drag_bridge`) 与 Linux XDND (`linux_dnd`) 新增受 `DragGuardSession::can_start_outbound_external_drag` 保护的延迟外拖交棒入口。
- **静态防绕过门禁与架构文档（#2069）**：
  - 新增 `scripts/check_drag_guard_hygiene.py` 并接入 `just gate-check` 与 `.github/workflows/gate.yml`，静态拦截 `requires_hold_gate` 复燃、重名 `ReorderDragSession`、`DragGuardSession` 内墙钟/`#[cfg(test)]` 旁路以及 `unbound-widgets` 散落拖拽阈值常量；同步落盘 `ADR-0140` 与 `GLOSSARY.md` 6 项官方术语。

## API 破坏性变更对照表

| 旧 API / 行为 | 新 API / 行为 | 迁移要求 |
|---|---|---|
| `DropResponse::Accept { effect, target_label, highlight_rect, requires_hold_gate: bool }` | `DropResponse::Accept { effect, target_label, highlight_rect, safety: DropSafetyClass }` | 按下方风险映射表显式声明 `DropSafetyClass` |
| `DragFeedbackHudSpec::InAppFileDrag { .. }`（无守卫态） | 新增必填字段 `guard_state: DragGuardVisualState` | 传入 `guard.visual_state(now_ms).unwrap_or(DragGuardVisualState::Armed)` |
| `unbound_widgets::reorderable_list::ReorderDragSession` / `ReorderOverlayDragSession` | 统一收敛为 `unbound_widgets::reorder::ReorderDragSession`（卡片侧薄壳 `ReorderableCardDrag`） | 替换导入路径并使用显式时钟接口 `begin_press_at` / `update_pointer_at` / `finish_pointer_up_at` |
| `OVERLAY_REORDER_DRAG_THRESHOLD_DP` | `REORDER_DRAG_THRESHOLD_DP`（等价于 `DEFAULT_GUARD_REORDER_DRAG_START_DP as f32`，`6.0dp`） | 移除旧常量引用 |
| 下游直调落盘提交函数（无凭证校验） | 落盘提交函数签名接收 `&DropCommitGrant`（或消费 `DropCommitGrant`） | 仅由 `DragGuardSession::evaluate_release(...)` 返回的 `DropCommitVerdict::Commit(grant)` 放行 |
| 直接拉起 Windows OLE / Linux XDND 外拖 | 先校验 `DragGuardSession::can_start_outbound_external_drag(...)` 或使用 `begin_guarded` / `dispatch_linux_outbound_file_drag_guarded` | 防止未武装短甩误触发 OS 模态外拖 |

## `DropSafetyClass` 风险映射指南

| 典型落点场景 | 推荐 `DropSafetyClass` | 默认停留确认（首次 / 连拖） | 说明 |
|---|---|---|---|
| 回收站、永久删除区、不可逆覆盖区 | `DropSafetyClass::Destructive` | `500ms` / `200ms` | 高危警示样式，即使 `DropEffect::Copy` 也永不降档 |
| 目录树节点、文件列表、面包屑、标签栏（移动语义） | `DropSafetyClass::Mutating` | `120ms` / `80ms` | 修饰键或跨卷推导为 `DropEffect::Copy` 时自动降档为 `Reversible` 停留时长 |
| 画布置入、查看器打开、收藏夹固定、显式复制目标 | `DropSafetyClass::Reversible` | `60ms` / `40ms` | 轻量切目标防抖，防末帧擦边误落 |
| 右键拖拽或 `Alt` 拖放菜单目标 | `DropSafetyClass::InteractiveMenu` | `0ms` | 松手即弹确认菜单，豁免意图时长与落点停留 |
| 只读容器、智能筛选区、非法目标 | 返回 `DropResponse::Reject { reason }` | 不适用 | 直接拒绝提交，不签发 `DropCommitGrant` |

## `DragGuardProfile` 选型指南

| 场景类别 | 选用 `DragGuardProfile` | 核心行为 |
|---|---|---|
| 分隔条、滑块、滚动条、列宽拖动、框选、画布平移缩放、文本框选 | `DirectManipulation` | 0ms 零延迟，仅参与 `DragSessionArbitrator` 互斥 |
| 标签页拖拽、窗口停靠拖拽 | `WorkspaceTopology` | 保持 `ADR-0067` `36dp / 80ms / 12dp` 滞回与零 HUD 隔离 |
| 导航树根重排、收藏项重排、卡片列表重排、工具栏/列头重排 | `LayoutReorder` | `6.0dp` 起拖 + `120ms` 意图时长 + `14.0dp` 原点取消 + `Esc` 取消 |
| 进程内文件/资产/数据载荷拖拽 | `DataPayload` | 完整四层防护（`8.0dp` + `220ms / 16.0dp` + 分级停留 + 原点/自落取消） |
| 操作系统外部拖入（OLE / XDND / `WM_DROPFILES`） | `ExternalInbound` | 初始即 `Armed`，保留目标切换防抖（`80ms`/`40ms`）与 `Destructive` `500ms`/`200ms` |
| 右键拖拽 / `Alt` 菜单模式 | `InteractiveMenu` | 保留 `8.0dp` 起拖防抖，豁免意图与停留时长 |

## 迁移步骤

1. **切换为 Facade 单源导入**：通过 `unbound_ui::{DragGuardSession, DragGuardProfile, DragGuardConfig, DragGuardPreset, DragGuardVisualState, DragGuardCancelReason, DropSafetyClass, DropCommitGrant, DropCommitVerdict, DropTargetId, DragSessionArbitrator, ActiveDragKind, DragFeedbackHudSpec, DragHudLabels}` 统一引入类型。
2. **迁移全部 `DropTarget::negotiate` 实现**：删除 `requires_hold_gate` 字段，按上表为每个 `DropResponse::Accept` 填写真实的 `safety: DropSafetyClass`。
3. **拆除业务壳层双轨拖拽阈值与释放判定**：移除应用层手写的起拖漂移门槛、短时误拖释放判定或重复重排会话；由 `DragGuardSession` 统一推进 `begin_pointer_down` → `on_pointer_move` → `update_hover` → `evaluate_release`，并令最终落盘执行函数接收 `&DropCommitGrant`。
4. **收口取消与跨窗状态**：在 `Esc`、右键取消（排除 `InteractiveMenu`）、`CaptureLost` 与 `DragWatchdog` 信号处调用 `cancel_with_arbitrator`（或 `AppRuntime::cancel_active_drag_session`）；跨本进程窗口切换时调用 `notify_window_transition`，保持已 `Armed` 状态不回退。
5. **升级 HUD 构造与本地化文案**：为 `DragFeedbackHudSpec::InAppFileDrag` 传入实时 `guard_state`，如宿主自定义了 `DragHudLabels` 则同步补齐 3 项新增提示文案。
6. **可选配置持久化（ADR-0062）**：若宿主允许用户选择防误触档位，将 `DragGuardPreset::{Standard, Strict, Relaxed}` 或 `DragGuardConfig` 写入宿主自身配置存储；反序列化时框架自动强制执行安全下限 `clamp`，无需额外提供“关闭”选项。

## 无头测试确定性时钟推进范式

`DragGuardSession` 全程由显式单调时间戳 `now_ms: u64` 驱动，严禁在测试中使用 `std::thread::sleep` 或添加 `#[cfg(test)]` 跳过门控。升级下游既有拖拽测试辅助函数并补充负面防误触回归时，按以下范式推进虚拟时钟：

```rust
let mut guard = DragGuardSession::with_config(DragGuardConfig::from_preset(DragGuardPreset::Standard));
let origin = [100.0, 100.0];
let target_pos = [260.0, 180.0];
let target_id = DropTargetId::new(42);
let accept = DropResponse::Accept {
    effect: DropEffect::Move,
    target_label: "Move to Folder".into(),
    highlight_rect: None,
    safety: DropSafetyClass::Mutating,
};

// 1. 按下与起拖越阈值（>= 8.0dp），进入 Arming 态
guard.begin_pointer_down(DragGuardProfile::DataPayload, origin, 1_000, 1, None, None);
guard.on_pointer_move([112.0, 100.0], 1_040);

// 2. 推进至满足意图武装（>= 220ms 且 >= 16.0dp），进入 Armed 态
guard.on_pointer_move(target_pos, 1_260);

// 3. 悬停目标并推进至满足 Mutating 停留确认（>= 120ms）
guard.update_hover(Some(target_id), &accept, 1_260);
guard.tick(1_390);

// 4. 释放并获取唯一 DropCommitGrant 后执行落盘
let verdict = guard.evaluate_release(target_pos, Some(target_id), &accept, 1_390);
let grant = verdict.into_grant().expect("armed and dwelled drop should commit");
commit_drop(&grant);
```

建议下游同步覆盖 8 类负面/边界回归用例：
- `80–219ms` 快速误甩松手 → `Cancel(AccidentalQuickRelease)`；
- 末帧擦过 `Destructive` 目标（`< 500ms`）→ `Cancel(TargetDwellNotMet)`，停留满 `500ms` 才签发 `DropCommitGrant`；
- 拖回原点 `<= 14.0dp` 松手 → `Cancel(ReturnedToOrigin)`；
- 源条目/源容器同源投放 → `Cancel(SelfDrop)`；
- 双击窗口内 `>= 18.0dp` 大位移提前解锁起拖；
- 右键/`Alt` `InteractiveMenu` 0ms 停留豁免；
- `Esc` / 右键 / `CaptureLost` 原子清空守卫与仲裁器；
- 跨窗/回窗保持 `Armed` 不回退，以及未 `Armed` 时阻断延迟外拖交棒。
