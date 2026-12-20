# ADR-0140: 框架级多层防误触拖拽守卫体系（DragGuardSession、DropSafetyClass 与 DropCommitGrant）

- **状态**：已接受（Accepted）
- **日期**：2026-12-17
- **关联工单**：`#2066`（子工单 `#2067`、`#2068`、`#2069`）
- **关联 ADR**：
  - **承接与演进**：`ADR-0051`（进程级强类型拖拽仲裁、结构化幽灵窗路由与 Windows 跨权限桥接）
  - **重申与延续**：`ADR-0062`（框架零磁盘 I/O 与纯内存可序列化配置）、`ADR-0067`（独立真窗 Tab/Window 停靠拖拽视觉与 `36dp / 80ms / 12dp` 滞回，Tab 拖拽严禁叠加 HUD）、`ADR-0105`（跨窗元素拖拽快照合成与幽灵宿主）、`ADR-0126`（统一浮层 `ZBand` 与 `SurfaceChrome` 规范）

---

## 1. 背景与动机

`ADR-0051` 建立了进程级互斥拖拽仲裁（`ActiveDragKind`）、强类型 `DragPayload`、`DropTarget::negotiate` 与跨权限文件拖放闭环，但在高密度桌面文件管理、工作台资产编排与列表重排场景中，仍存在四处结构性防误触缺口：

1. **裸布尔旁路风险**：此前 `DropResponse::Accept` 仅通过 `requires_hold_gate: bool` 表达是否需要停留确认，语义扁平，既无法区分回收站删除、目录移动、画布复制与右键菜单四类风险梯度，也允许业务方随手填入 `false` 导致全链路防护被旁路。
2. **快速误甩与末帧擦边误落**：用户在 `80–219ms` 内点选文件时轻微带偏松手，或在快速滑过目录树/回收站边界的最后 1 帧松手，容易触发不可逆的文件移动或删除；而若一刀切恢复全局 `500ms` 起拖前长按，又会破坏桌面“按下即拖”的肌肉记忆。
3. **重排会话与阈值散落**：`unbound-widgets` 内曾同时存在两份同名 `ReorderDragSession`（分别硬编码 `4.0dp` 与 `5.0dp` 阈值），且缺少统一的意图武装、原点取消与 `Esc` 取消闭环。
4. **测试期时钟不可控与作弊诱因**：依赖 `Instant::now()` 的守卫逻辑难以在无头测试中确定性覆盖时间边界，容易诱发 `std::thread::sleep` 抖动或 `#[cfg(test)]` 跳过门控的反模式。

因此决定在 `unbound-workspace::drag_guard` 建立框架级多层防误触拖拽守卫体系，通过类型系统编译期门禁、确定性单调时钟状态机、统一 HUD 视觉投影与静态防绕过门禁彻底收口。

---

## 2. 核心架构决策

### 2.1 类型系统强制门禁：`DropSafetyClass` 与私有构造 `DropCommitGrant`

- **废除裸布尔开关**：破坏性移除 `DropResponse::Accept` 中的 `requires_hold_gate: bool`，替换为必填字段 `safety: DropSafetyClass`（四态枚举）：
  - `DropSafetyClass::Destructive`：高危破坏性操作（如回收站、永久删除、覆盖写入）；
  - `DropSafetyClass::Mutating`：结构性变更操作（如目录移动、文件列表移动、面包屑/标签栏移动）；
  - `DropSafetyClass::Reversible`：可逆/无损操作（如复制、查看器打开、画布置入、收藏夹固定）；
  - `DropSafetyClass::InteractiveMenu`：交互菜单模式（右键拖拽或 `Alt` 菜单模式，松手即弹确认菜单）。
- **修饰键自动降档**：提供 `resolve_effective_safety(declared, effect)`——当修饰键或跨卷规则推导最终语义为 `DropEffect::Copy` 时，将 `Mutating` 自动降档为 `Reversible` 驻留时长；`Destructive` 永不降档。
- **私有构造提交凭证（`DropCommitGrant`）**：`DropCommitGrant` 持有私有校验字段（含 `_private: ()`），**唯一签发入口**为 `DragGuardSession::evaluate_release(...) -> DropCommitVerdict`（成功返 `Commit(DropCommitGrant)`，拦截返 `Cancel(DragGuardCancelReason)`）。框架内置控件与下游应用的最终落盘执行函数以 `&DropCommitGrant`（或消费 `DropCommitGrant`）为参数，在编译期杜绝未经守卫放行的旁路提交。

### 2.2 四层正交防误触状态机与默认参数

`DragGuardSession` 采用四层正交防线，在保持“越阈值即刻跟手预览（零起拖粘滞感）”的同时分层拦截误操作：

1. **起拖消歧层（Source Gate）**：
   - `DataPayload` / `InteractiveMenu` 默认起拖位移阈值 **`8.0dp`**（`LayoutReorder` 默认 **`6.0dp`**）；
   - 保留 **`280ms`** 双击防抖护栏（`click_count >= 2`），但在双击窗口内若位移 **`>= 18.0dp`** 自动提前解锁起拖，兼顾双击打开与“点选后立刻拖”；
   - 越过阈值即刻进入 `Arming` 态并展示跟手预览，未越阈值松手裁决 `NotDragging` 保留单击语义。
2. **意图武装层（Intent Arming Guard，专杀 80–279ms 快速误甩）**：
   - 起拖后进入 `DragGuardPhase::Arming` 态；
   - `DataPayload` 须**同时满足**拖拽持续时长 **`>= 280ms`**（`Standard` 默认，原 `220ms`；`Relaxed` `140ms`；`Strict` `360ms`）且有效离原点位移 **`>= 16.0dp`** 才晋升为 `Armed`（`LayoutReorder` 轻量档位为 **`>= 120ms`**）；
   - 在 `Arming` 态松手一律裁决 `DropCommitVerdict::Cancel(DragGuardCancelReason::AccidentalQuickRelease)`，零磁盘/状态变更、静默弹回。
3. **目标切换防抖与分级停留层（Target Dwell + Risk-Tiered Hold，专杀末帧擦边误落）**：
   - 每次切换至不同稳定 `DropTargetId` 时自动重置目标驻留计时器；
   - 按 `DropSafetyClass` 分级执行稳定停留确认，并支持 **`3500ms`** 快速连拖记忆窗口（`chain_window_ms`）：
     - **`Destructive`**：首次 **`500ms`** / 连拖 **`200ms`**；
     - **`Mutating`**：`Standard` 默认首次 **`220ms`**（原 `120ms`）/ 连拖 **`140ms`**（原 `80ms`）；
     - **`Reversible`**：首次 **`60ms`** / 连拖 **`40ms`**；
     - **`InteractiveMenu`**：**`0ms`**（松手即弹确认菜单）。
   - 停留未满松手裁决 `Cancel(DragGuardCancelReason::TargetDwellNotMet)`。
4. **原点取消与自落拦截层（Origin Cancel Zone & Self-Drop Guard）**：
   - 无论当前是否已 `Armed`，松手时指针落回起拖原点 **`<= 14.0dp`** 半径内一律裁决 `Cancel(DragGuardCancelReason::ReturnedToOrigin)`；
   - 若落点与源条目或源容器同源，一律裁决 `Cancel(DragGuardCancelReason::SelfDrop)`。

### 2.3 六档正交 `DragGuardProfile`、跨窗连续性与外拖交棒门控

| 档位（`DragGuardProfile`） | 覆盖场景 | 防误触策略与边界 |
|---|---|---|
| `DirectManipulation` | `SplitterBar`、`SplitPane`、`Slider`、`ScrollBar`、`ColumnHeaderBar`、`Marquee`、画布平移缩放、文本框选 | **0ms 豁免延迟**，仅接入 `DragSessionArbitrator` 互斥防串台 |
| `WorkspaceTopology` | `TabDrag`、`WindowDrag` | 严格维持 `ADR-0067` 独立真窗视觉与 `36dp / 80ms / 12dp` 滞回，仅对齐全局仲裁与 `Esc` 取消 |
| `LayoutReorder` | `ItemReorder`（导航树根重排、收藏重排、`ReorderableList`、列头/工具栏重排） | 轻量防误触：`6.0dp` 起拖 + `120ms` 意图时长 + `14.0dp` 原点取消 + 强制 `Esc` 取消 |
| `DataPayload` | 进程内文件、资产与数据载荷拖拽 | 完整四层防护（`8.0dp` + `280ms/16.0dp` + 目标切换防抖/分级停留 + 原点/自落取消） |
| `ExternalInbound` | OS → App 外部拖入（含提权 `WM_DROPFILES`） | 初始即 `Armed`（免起拖与意图门控），但强制保留目标切换防抖（`Mutating` `80ms`/`40ms`、`Reversible` `40ms`）与 `Destructive` 完整长按武装（`500ms`/`200ms`） |
| `InteractiveMenu` | 右键拖拽、`Alt` 菜单模式拖拽 | 仅保留 `8.0dp` 起拖防抖动，豁免意图时长与落点停留门控 |

- **跨窗与回窗连续性不变量**：通过 `notify_window_transition(inside_own_window)` 标记跨窗迁移；内部拖拽离开源窗进入同进程其他窗口或延迟外拖后折返本窗时，已进入 `Armed` 态的会话**不得**回退至 `Arming`。
- **延迟外拖交棒门控（`OutboundExternal`）**：Windows OLE `DoDragDrop` 与 Linux XDND 仅在 `DragGuardSession::can_start_outbound_external_drag(...)` 放行（已 `Armed` 或已越过起拖门控且显式离开本窗边界）后才允许拉起系统级模态外拖。

### 2.4 视觉反馈收敛、显式开关与纯内存安全下限配置（2026-12-20 修订）

- **统一 HUD 视觉投影**：在 `DragFeedbackHudSpec::InAppFileDrag` 中扩展 `guard_state: DragGuardVisualState`（`Arming { progress }` / `Armed` / `DwellConfirming { progress, destructive }` / `OriginCancel`），同步扩展 `DragHudLabels` 7 语种本地化文案，100% 复用既有 `DragFeedbackHudWidget`、`DragCompositeLayout`、`GhostPurpose::DragProxy` 与 `ZBand` 规范，严守 `ADR-0067`（Tab 拖拽禁叠 HUD）。
- **与预设正交的显式开关 `DragGuardConfig::enabled: bool`（修订原“严禁关闭”条款）**：
  - `DragGuardConfig` 新增 `enabled: bool`（默认 `true`，`#[serde(default = "default_true")]` 兼容旧 JSON），并提供便捷 API `DragGuardConfig::disabled()` 与 `DragGuardConfig::with_enabled(bool)`；关闭开关时**无损保留**当前预设与自定义微调参数，重新开启即刻恢复。
  - **严格严禁 `DragGuardPreset::Off` / `Disabled` 变体**：开关与灵敏度档位必须正交。
  - **`enabled == false` 语义边界**：仅跳过防误触时间与位移门控（起拖阈值、意图武装 `min_intent_ms`/`min_intent_distance_dp`、目标停留确认 `dwell`/`hold`、原点取消区 `origin_cancel_radius_dp`）；**仍强制保留** `DropCommitGrant` 唯一签发链、`SelfDrop` 自落拦截、`TargetRejected` 校验与 `Esc`/右键/`CaptureLost`/看门狗显式取消语义。
- **收紧后的三档预设参数表（严格单调递增 `Relaxed < Standard < Strict`）**：

| 预设档位 | `min_intent_ms` | `mutating_dwell_ms` | `mutating_chain_dwell_ms` | `destructive_hold_ms` | `drag_start_dp` | `origin_cancel_radius_dp` |
|---|---|---|---|---|---|---|
| `Relaxed` | `140` | `80` | `50` | `350` | `6.0` | `10.0` |
| `Standard`（默认） | **`280`**（原 `220`） | **`220`**（原 `120`） | **`140`**（原 `80`） | `500` | `8.0` | `14.0` |
| `Strict` | **`360`**（原 `320`） | **`300`**（原 `200`） | **`180`**（原 `120`） | `700` | `10.0` | `18.0` |

- **零磁盘 I/O、单源设置收口与运行时热联动（ADR-0062）**：
  - `enabled == true` 时继续在构造器与 Serde 反序列化（`#[serde(from = "DragGuardConfigRaw")]`）双重强制执行安全下限 `clamp`（`drag_start_dp >= 5.0`、`min_intent_ms >= 120`、`min_intent_distance_dp >= 10.0`、`target_dwell_ms >= 40`、`destructive_hold_ms >= 250`、`destructive_chain_hold_ms >= 100`、`origin_cancel_radius_dp >= 8.0`、`double_click_early_unlock_dp >= 12.0`）。
  - `unbound-settings-core::InputAndSearchSection` 新增结构化 `drag_guard: DragGuardSettings` 并提供旧 `mouse_drag_threshold_px` 单向迁移；`unbound-settings` 导出可复用 `render_drag_guard_settings_group(...)` 并在内置 `input_and_search` 页移除并列冲突的旧 `mouse_drag_threshold_px` 下拉控件。
  - `apply_settings_to_context`（及 `SettingsController::apply_to_context`）经 `AppContext::set_drag_guard_config(...)` 实时热同步至 `AppRuntime` 的 `DragGuardSession`，全程零磁盘 I/O。

### 2.5 确定性单调时钟、控件收口与 Facade 出口

- **确定性时钟不变量**：`DragGuardSession` 严禁调用 `Instant::now()` / `SystemTime::now()`，且严禁在生产逻辑中植入任何 `#[cfg(test)]` 或 `cfg!(test)` 跳过/缩短门控的后门，全程由显式 `now_ms: u64` 驱动，且评估复杂度为纯内存 $O(1)$。
- **控件与运行时收口**：合并 `unbound-widgets` 内重名 `ReorderDragSession` 为单源 `crate::reorder::ReorderDragSession`（底层由 `DragGuardSession(LayoutReorder)` 驱动）；`FileDrop`、`TreeView`、`GenericDataTable`、`VirtualMasonry` 接入统一防误触门控；`AppRuntime` 集成 `DragGuardSession`，将 `Esc`、右键取消（豁免 `InteractiveMenu`）、`CaptureLost` 与 `DragWatchdog` 收口为原子清空 `DragGuardSession + DragSessionArbitrator`。
- **Facade 唯一契约**：`crates/unbound-ui/src/lib.rs` 完整重导出拖拽仲裁、防误触守卫、取消看门狗与 HUD 类型，供外部桌面应用单源消费。

---

## 3. 淘汰方案与否决理由

| 淘汰方案 | 否决理由 |
|---|---|
| 保留 `requires_hold_gate: bool` 仅将默认值改为 `true` | 无法表达四级风险梯度，且下游仍可手填 `false` 复现历史旁路。 |
| 将防误触延迟下沉至 `unbound-input::PointerState` | 输入层缺少业务落点语义，会破坏 `Slider` / `SplitPane` / `ScrollBar` 等直接操纵控件的 0ms 跟手性。 |
| 起拖前强制长按 `250ms` 才允许进入拖拽 | 破坏桌面“按下即拖”肌肉记忆，正常操作体感明显粘滞。 |
| 恢复全局无差别 `500ms` `HoldGate` | 高频整理场景过重，易迫使业务方寻找绕过手段。 |
| 新增 `DragGuardPreset::Off` 变体并把下限放宽至 `0` | 破坏灵敏度档位与开关正交性，且关闭时会丢失用户此前选中的档位与自定义微调值；改为与预设正交的 `DragGuardConfig::enabled: bool`。 |
| 并列保留 `mouse_drag_threshold_px` 与 `drag_start_dp` 控件 | 同一页面出现两个语义冲突的拖拽阈值入口，用户无法判断哪项生效。 |
| 在 `#[cfg(test)]` 下默认跳过时间门控 | 违背端到端真实 UX 质检红线，使回归套件丧失防误触验证效力。 |

---

## 4. 后果与自动化护栏

- **架构收益**：以编译期类型系统与单调时钟状态机彻底根治快速误甩、末帧擦边误落与重排会话分叉，同时保持直接操纵 0ms 响应与无头测试 100% 确定性。
- **静态防绕过门禁**：新增 `scripts/check_drag_guard_hygiene.py`（支持 `--self-test`）并接入 `just gate-check` 与 `.github/workflows/gate.yml`，零编译拦截四类回潮：
  1. `legacy-requires-hold-gate`：全仓禁止残留或复燃 `requires_hold_gate`；
  2. `duplicate-reorder-drag-session`：全仓仅允许 `crates/unbound-widgets/src/reorder/drag.rs` 定义唯一 `struct ReorderDragSession`；
  3. `drag-guard-clock-or-test-bypass`：`crates/unbound-workspace/src/drag_guard.rs` 生产代码禁止 `Instant::now()`、`SystemTime::now()`、`cfg!(test)` 与非测试模块的 `#[cfg(test)]`；
  4. `scattered-drag-threshold`：`crates/unbound-widgets/src/` 禁止未经 `DEFAULT_GUARD_*` / `DragGuardSession` 的手写拖拽阈值字面量常量（仅豁免经审计的 `WorkspaceTopology` 与 `DirectManipulation` 滚动条常量）。
- **无头确定性回归与下游迁移**：`crates/unbound-app/tests/integration_d/drag_guard_e2e_regression.rs` 覆盖正反全场景确定性回归；破坏性迁移清单与无头时钟推进范式沉淀于 `docs/migrations/2026-12-17-drag-guard-system.md`。
