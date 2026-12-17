# ADR-0118：弹窗与浮层可拖拽调尺寸原语及四级 UI 状态作用域

- **状态**：已采纳（2026-12-14；2026-12-17 经 `#2082` 修订）
- **关联工单**：`unbound-ui/unbound-ui#1586`（首期父 Spec）、`#1588`、`#1589`、`#1590`、`#1591`；`#2082`（动态最大尺寸与逐轴自适应修订父 Spec）、`#2083`、`#2084`、`#2085`
- **编号说明**：原 Spec `#1586` 与子工单 `#1591` 草案记作 `ADR-0112`；因主干先行合入后景强度连续化决策并顺延占用 `ADR-0112`（`#1593`），本决策在落盘时因 `ADR-0116`（渲染管线帧调试器）与 `ADR-0117` 已占用，顺延编号为 **`ADR-0118`** 以满足仓库 ADR 编号唯一性门禁。
- **关联 ADR**：ADR-0062（UI 状态持久化与零磁盘 I/O）、ADR-0087（Light-Dismiss 与模态边界）、ADR-0092（提示决策与作用域）、ADR-0106（统一浮层自适应避让与材质降级）、ADR-0110（`ScopedFreeze` 与作用域释放）

## 背景

在引入可拖拽调尺寸原语之前，`unbound-ui` 中的声明式浮层（`Flyout`）与标准模态弹窗（`StandardModal`）仅支持静态或内容自适应尺寸。在多列速查浮层（例如右下角锚定的快捷键面板）、高密度诊断或权限配置模态弹窗等桌面场景下，固定窄宽容器容易触发频繁折行，用户无法按需扩大或收窄视口。

与此同时，运行时 `WidgetStateStore` 默认在弹窗关闭帧末回收状态，而 `PersistedUiStateSnapshot` 仅承载滚动偏移（`scroll_offsets` / `logical_scroll_ratios`）。框架缺少一套通用的多级 UI 状态生命周期模型来区分「关闭即失」「随 Tab / Document 作用域销毁」「仅进程会话有效」与「跨重启持久化」，导致上层宿主难以在严守零磁盘 I/O 红线的前提下安全记忆弹窗几何偏好。

## 决策

### 1. 通用四级 `UiStateScope` 模型与级联 GC

在 `unbound-app` 中引入 `UiStateScope` 作为弹窗尺寸及未来 `SplitPane`、`Drawer`、筛选面板等控件的统一状态生命周期底座：

```rust
pub enum UiStateScope {
    /// 瞬态：关闭或卸载即回收，仅单次打开会话内可调整。
    Ephemeral,
    /// 作用域级：跟随 ScopedFreeze 作用域（如 Tab / Document）存活，
    /// 关闭再开保留，在 release_scope(scope_id) 时级联 GC。
    Scoped { scope_id: u64, key: String },
    /// 进程会话级：进程期内跨开关与跨 Tab 保留，不进入持久化快照。
    Session(String),
    /// 跨重启持久化级：唯一纳入 PersistedUiStateSnapshot 导出与水合的层级。
    Persistent(PersistKey),
}
```

- **显式强类型声明**：`ResizableSpec` 刻意不实现 `Default`，强制调用方在 `ResizableSpec::new(scope)` 显式传入 `UiStateScope`，杜绝隐式全局污染或意外跨重启落盘。
- **零破坏正交**：既有的 `ScrollPersistence`（ADR-0062）与 `PromptSuppressionScope`（ADR-0092）保持原语义与数据结构零改动、零兼容壳。
- **`PopupSizeStore` 与 `Scoped` 级联 GC**：`WidgetStateStore` 内置 `PopupSizeStore`，按四级作用域分层索引逻辑像素期望尺寸（`desired_size`）。调用 `AppRuntime::release_scope(scope_id)` / `WidgetStateStore::release_scope(scope_id)` 时，同步以 $O(1)$ 清理该 `scope_id` 关联的全部 `UiStateScope::Scoped` 尺寸条目，确保零内存泄漏。

### 2. 统一 `ResizableSpec`、`ResizeEdges` 与方向感知 / 对称缩放契约

在 `unbound-app::resizable_popup` 中提供共享缩放规格与几何引擎，首期接入 `FlyoutDesc::with_resizable(ResizableSpec)` 与 `StandardModal::with_resizable(ResizableSpec)`：

- **`ResizeHandle` 与 `ResizeEdges`**：
  - `ResizeHandle` 定义 8 个确定性方向手柄（角点优先于边：`TopLeft`、`TopRight`、`BottomLeft`、`BottomRight`、`Top`、`Bottom`、`Left`、`Right`），提供统一的水平/垂直增量符号（`horizontal_sign` / `vertical_sign`）、4 向缩放光标映射（`CursorKind` / `NodeCursorIcon`）以及基于弹窗节点键派生的确定性热区子节点键（`handle_node_key` / `decode_handle_node_key`）。
  - `ResizeEdges` 支持 `AutoFromPlacement`（默认）与显式 8 位掩码 `Mask(u8)`。
- **方向感知锚定锁定与对称缩放策略**：
  - **`FlyoutPlacement::Anchored`（`ResizeBehaviorMode::SingleEdge`）**：在 `AutoFromPlacement` 下按锚定 `Placement` 自动仅开放自由扩展侧边与角点并锁定锚点不漂移。例如右下角锚定 `Placement::TopEnd` 仅开放 `Left`、`Top`、`TopLeft` 3 向，拖拽左边或上边时增量符号自动反转（向左/向上扩展），锚点贴边绝不漂移。
  - **`FlyoutPlacement::Floating`（`ResizeBehaviorMode::SingleEdge`）**：`AutoFromPlacement` 默认 8 向全开，按 `1× delta` 单侧扩展。
  - **居中 `StandardModal`（`ResizeBehaviorMode::SymmetricCenter`）**：`AutoFromPlacement` 默认 8 向全开，拖拽任意边或角时按 `2× delta` 对称扩展宽高，始终保持弹窗视觉居中且无需持久化额外坐标偏移。
- **热区几何规范**：边热区默认厚度 `DEFAULT_RESIZE_EDGE_THICKNESS_DP = 6.0`（6–8dp 规范），角点热区默认 `DEFAULT_RESIZE_CORNER_SIZE_DP = 12.0`（12×12dp），由 `compute_handle_rects` 严格内嵌生成于弹窗矩形内部，默认最小尺寸 `DEFAULT_RESIZABLE_MIN_SIZE = Vec2::new(200.0, 120.0)`。
- **强类型动态最大尺寸策略（`PopupMaxSizePolicy`，2026-12-17 修订）**：
  - 彻底移除静态 `ResizableSpec::max_size` 字段及 `with_max_size` / `with_size_bounds` 方法（零兼容层），改为挂载强类型策略 `ResizableSpec::max_size_policy: PopupMaxSizePolicy`：
    - `PopupMaxSizePolicy::ContentFit { breathing_room }`（默认，采用 8dp 网格常量 `DEFAULT_RESIZABLE_BREATHING_ROOM = Vec2::new(64.0, 48.0)`）：单轴动态上限 `min(content_fit + breathing_room, safe_area_max)`；当长列表内容高度超过安全区时自动平滑贴合 `safe_area_max`；
    - `PopupMaxSizePolicy::SafeArea`：仅受扣除 `ExclusionZone`（`Flyout`）或整窗视口边距 `DIALOG_VIEWPORT_INSET`（`StandardModal`）后的安全区上限约束；
    - `PopupMaxSizePolicy::Fixed(Vec2)`：显式逻辑像素硬上限（仍与 `safe_area_max` 取最小值）。

### 3. 单帧零闪烁内容适应测量、单一真值 `ResolvedResizeBounds` 与逐轴 `AxisDesiredSize`

- **单帧内容适应测量与局部子树重排**：
  - `view()` 构建期 `Flyout` 与 `StandardModal` 始终按默认自适应结构构建（`StandardModal` 始终保留 `adaptive_scroll_view_with` 纵向滚动与内容自然高度测量，不再因存在手动期望尺寸而退化为普通容器）。
  - `layout_pending` 首趟 Taffy 求解测得默认态尺寸 `default_measured_size`，并结合内部 `ScrollScopeBegin` 未裁切内容节点尺寸算出真实 `content_fit`。仅当解析后的有效尺寸与首趟测量尺寸任一轴偏差超过 `0.5dp` 时，调用 `LayoutEngine::solve_subtree_with_measurer_and_available_space` 传入显式安全区 `available_space` 执行单次局部子树重排，确保单轴锁宽时未锁高度轴随折行变化自由伸缩至安全区上限。
  - `StandardModal` 在局部重排后同步按 `ModalPlacement` 平移居中坐标并更新 8 向缩放热区节点，彻底消除首帧或高度自适应变化时的热区漂移；且严格遵循整窗对称安全区，不扣除底层非模态 `ExclusionZone`。
- **当帧单一真值 `ResolvedResizeBounds` 与起手零跳变**：
  - 在 `layout_pending` 统一产出当帧唯一 `ResolvedResizeBounds { min, max, default_size }` 下发至指针交互与 `PopupResizeSession`：
    - `effective_max = policy_max.min(effective_safe)`（各轴独立取小且保底 `1.0`）；
    - `effective_min = spec.min_size.min(default_rendered_size).min(effective_max)`（当默认避让/自适应渲染尺寸小于 `spec.min_size` 时允许起手零跳变并可平滑拖回原默认尺寸）。
  - 拖拽预览与提交实时受 `[bounds.min, bounds.max]` 钳制，消除拖出安全区或内容上限后的回拖死区。
- **逐轴独立期望尺寸（`AxisDesiredSize`）与单向不污染不变量**：
  - **`desired_size`（`AxisDesiredSize { width: Option<f32>, height: Option<f32> }`）**：用户主动拖拽提交后存入 `PopupSizeStore` 的逐轴独立逻辑像素偏好——仅拖拽水平边只写入 `width`（未锁高度轴保持 `None` 继续自适应），仅拖拽垂直边只写入 `height`，拖拽角点写入双轴，双击启用手柄清除双轴恢复默认自适应。
  - **`effective_size`（有效渲染尺寸）**：单帧布局阶段将 `desired_size`（或拖拽期 `preview_size`）经当帧 `ResolvedResizeBounds` 联合钳制后实际用于排布与绘制的瞬时尺寸。
  - **单向不污染规则**：当主窗口临时缩小、内容临时变短或发生避让收缩时，仅缩小当帧 `effective_size`，**严禁**回写覆盖 `PopupSizeStore` 中的 `desired_size`。恢复后自动还原用户先前的偏好尺寸。
  - **非法值清洗**：读取、写入与快照水合均通过 `PersistedPopupSize::is_valid`（至少一轴为有限正数）严格过滤 `NaN`、`±Inf` 与 `<= 0.0` 的非正数。

### 4. Preview vs Commit 隔离、双击复位与强类型快照协议

- **Preview vs Commit 会话（`PopupResizeSession`）**：
  - 复用 `SplitPane` 模式：拖拽期间（`begin_popup_resize` → `update_popup_resize_preview`）仅更新会话内存中的逐轴 `preview_size`（并实时同步当帧 `ResolvedResizeBounds`），且 `resolve_desired_size` 优先返回 `preview_size` 以屏蔽外部受控覆盖；此阶段不写入 `PopupSizeStore`，不置持久化脏标。
  - 指针释放（`commit_popup_resize`）时一次性提交至目标 `UiStateScope`（仅覆盖本次拖拽触及的轴）；异常取消（`cancel_popup_resize`）时干净丢弃预览态。
  - 双击任意启用热区（且 `spec.double_click_reset == true`，默认开启）触发 `reset_popup_size` / `double_click_reset`，一键清除双轴保存记录以恢复完全默认自适应。
- **强类型快照 Schema 演进（`PersistedUiStateSnapshot::popup_sizes`）**：
  - 维持 `PERSISTED_UI_STATE_SCHEMA_VERSION = 1` 向后兼容，在 `PersistedUiStateSnapshot` 中通过一级强类型字段承载逐轴可选尺寸：
    ```rust
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub popup_sizes: BTreeMap<PersistKey, PersistedPopupSize>,
    ```
    其中 `PersistedPopupSize` 的 `width: Option<f32>` 与 `height: Option<f32>` 均标注 `#[serde(default, skip_serializing_if = "Option::is_none")]`，天然反序列化兼容既有双轴 `{ "width": ..., "height": ... }` 快照。
  - 仅 `UiStateScope::Persistent` 条目参与 `export_persisted_ui_state` / `hydrate_persisted_ui_state`；`Ephemeral`、`Scoped`、`Session` 条目严禁进入快照。
- **脏标与版本号通知**：
  - `AppRuntime` 暴露 `is_persisted_popup_sizes_dirty()`、`take_persisted_popup_sizes_dirty()` 与单调递增 `persisted_popup_sizes_revision()`。
  - 仅在 `commit_drag` 或 `double_click_reset` 且目标作用域为 `UiStateScope::Persistent` 且值实际变更时置位脏标并递增版本号；水合（`hydrate_persisted_ui_state`）本身不触发脏标。

## 硬约束与不变量

1. **零磁盘 I/O 红线（ADR-0062）**：框架层严禁执行任何文件读写或跨进程同步；持久化尺寸仅通过纯内存 `PersistedUiStateSnapshot` 与宿主交换。
2. **Light-Dismiss 与模态子树保护（ADR-0087）**：所有边/角缩放热区节点均通过 `ResizeHandle::handle_node_key(popup_key)` 派生并挂载为浮层/模态卡片 `top.node` 的子节点（或归属其命中子树），点击或拖拽边缘热区绝不误触 Light-Dismiss 关闭或被模态外侧拦截。
3. **拖拽态光标锁定与 Backdrop 材质降级（ADR-0106）**：拖拽启动即通过 `app_cursor_override` 锁定对应方向 Resize 光标，防止指针移出细窄热区导致光标闪烁；同时联动 `is_dragging_or_resizing = true` 触发 `SurfaceStyle::Translucent` 降级，跳过高成本 Acrylic 实时模糊重算。
4. **原生弹出窗拖拽锁定**：拖拽缩放期间 `is_native_popup_sync_suppressed()` 恒为 `true`，禁止在主窗内嵌与 `WindowCommand::SyncNativePopup` 原生弹出窗之间切换，防止 OS 窗口重建导致指针捕获丢失。
5. **期望尺寸与有效尺寸分离**：视口临时缩小或避让收缩绝不污染已存储的 `desired_size`。
6. **Preview vs Commit 隔离**：拖拽预览不落入作用域存储，不触发持久化脏标；仅释放提交或双击复位时变更状态。
7. **`Scoped` 级联 GC**：`release_scope(scope_id)` 必须同步清除该作用域下全部 `UiStateScope::Scoped` 条目，零泄漏。

## 跨仓契约（下游宿主接入）

- 下游桌面宿主应用在冷启动读盘后调用 `AppRuntime::hydrate_persisted_ui_state(snapshot)`，自动恢复 `popup_sizes` 与滚动偏移。
- 宿主在帧末或定时器轮询 `AppRuntime::take_persisted_popup_sizes_dirty()`（或对比 `persisted_popup_sizes_revision()`），按宿主防抖策略调用 `export_persisted_ui_state()` 落盘或执行多窗口合并。
- 当宿主执行全局 UI 偏好重置（如 `ResetScope::All`）时，可经快照置空重新水合或调用 `PopupSizeStore::clear_all_persistent()` 统一清理。

## 已否决方案及原因

1. **否决「仅弹窗专用的 `PopupSizeScope`」**：会导致后续 `SplitPane`、`Drawer`、筛选面板各自重复建设生命周期模型，且难以与 `WidgetStateStore::release_scope` 统一联动级联 GC。
2. **否决「回改既有 `ScrollPersistence` 与 `PromptSuppressionScope` 并叠加兼容壳」**：二者已在全仓稳定运行且语义单一，强行重构或叠加过渡壳违背零兼容层原则并放大回归风险。
3. **否决「居中 `StandardModal` 采用自由单侧扩展」**：单边拖拽会使居中模态框偏离视口中心，且迫使快照额外持久化坐标偏移与多屏越界恢复逻辑。
4. **否决「将弹窗尺寸塞入 `PersistedUiStateSnapshot::extensions` 无类型 JSON」**：缺乏编译期结构约束与统一的非法浮点清洗保障，不如一级强类型 `popup_sizes` 字段安全清晰。
5. **否决「首期同时开放 `StandardAlertDialog`、`WindowContentOverlay`、短菜单或 `Drawer`」**：警示框与全窗覆盖层语义上不支持自由缩放，短菜单偏瞬态，首期强行纳入会稀释核心原语边界并扩大风险面。

## 范围之外（Out of Scope）

- `StandardAlertDialog`、`WindowContentOverlay`、短下拉菜单、右键菜单、Tooltip 与 Toast 的自由调尺寸能力。
- `Drawer` 与 `PopoverDesc` 的可缩放扩展（留待后续演进复用同一 `UiStateScope` 与 `PopupResizeSession`）。
- 宿主应用侧具体落盘格式、防抖周期与多窗同步策略（由下游宿主自行负责）。
