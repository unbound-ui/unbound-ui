# UI 状态持久化与延迟水合接入指南（ADR-0062）

本指南供新增或改造带滚动与视图状态的控件/页面时按需查阅。`unbound-ui` 保持**严格无磁盘 I/O**，仅提供状态快照导出、延迟水合与编译期类型防遗漏机制。

## 1. 声明 `ScrollableArea` 持久化策略

所有 `ScrollableArea` 构造器均强制要求传入 `ScrollPersistence`：

- **`ScrollPersistence::Persist(PersistKey)`**：跨重启需要恢复滚动位置的区域。`PersistKey` 必须使用与单次运行期 `NodeId` / 内存地址解耦的稳定语义键（例如 `"tab:{content_id}/list/main"`）。
- **`ScrollPersistence::Ephemeral`**：刻意不跨重启恢复的瞬态区域（如右键菜单、临时弹出面板、一次性预览浮层）。

## 2. 宿主导出与冷启动水合

- **导出**：宿主按自身防抖/退出策略调用 `AppRuntime::export_persisted_ui_state()` 获取 `PersistedUiStateSnapshot`，自行序列化落盘（可与 `unbound_workspace::WorkspaceSessionSnapshot` 组合使用）。
- **水合**：宿主冷启动读盘后调用 `AppRuntime::hydrate_persisted_ui_state(snapshot)`，运行时会为每个 `PersistKey` 自动挂起一张 `ScrollRestoreTicket`（默认超时 `3000ms`）。

## 3. 异步内容加载与锚点覆写

- 异步列表或文档在首帧 `content_size` 为 `0` 时，框架会保留 `ScrollRestoreTicket` 而不会提前钳制归零。
- 当宿主确认内容已加载完成但总高度小于旧偏移时，调用 `mark_scroll_content_ready(&key)` 立即安全钳制落位并消费票据。
- 当宿主基于业务条目锚点计算出更精确的偏移时，调用 `override_pending_scroll_target(&key, offset)` 覆写票据目标。

## 4. 交互不变量

- **User-Interrupt-Wins**：在票据落位前，用户触发滚轮、滑块拖拽、轨道点击、中键自动滚动或键盘滚动时，对应票据立即作废，框架绝不与用户争夺滚动条。
- **未访问区域零丢失**：尚未挂载或仍处于待恢复状态的持久化键，在再次调用 `export_persisted_ui_state()` 时会原样保留其目标偏移，不会被归零覆写。

## 5. 四级 `UiStateScope` 选型决策表（ADR-0118）

自可缩放弹窗原语（Spec `#1586`）起，框架提供通用四级 `UiStateScope`（`unbound_app::UiStateScope`）作为弹窗尺寸及未来 `SplitPane`、`Drawer`、筛选面板等控件的统一状态生命周期模型。所有 `ResizableSpec::new(scope)` 构造器均强制显式声明作用域（刻意不实现 `Default`）：

| 作用域变体 | 存活周期 | 清理 / 回收时机 | 是否进入持久化快照 | 典型适用场景 |
| --- | --- | --- | --- | --- |
| `UiStateScope::Ephemeral` | 单次打开会话 | 弹窗关闭或节点卸载即清理 | 否 | 一次性临时确认、演示性短浮层 |
| `UiStateScope::Scoped { scope_id, key }` | 跟随 `ScopedFreeze` 作用域（如单个 Tab / Document） | 关闭再开保留；调用 `AppRuntime::release_scope(scope_id)` / `WidgetStateStore::release_scope(scope_id)` 时级联 GC | 否 | 绑定某文档或标签页上下文的局部检查/筛选浮层 |
| `UiStateScope::Session(key)` | 本次进程会话期内全局有效 | 进程退出后自然释放，跨开关与跨 Tab 保留 | 否 | 仅当前工作会话需要记住宽高的调试/预览弹窗 |
| `UiStateScope::Persistent(PersistKey)` | 跨进程重启持久化 | 仅在用户双击复位或宿主显式清空时移除 | 是（写入 `popup_sizes`） | 快捷键速查浮层、诊断/权限/配置模态弹窗等高频偏好几何 |

- **既有策略零破坏**：`ScrollPersistence`（ADR-0062）与 `PromptSuppressionScope`（ADR-0092）保持既有类型与调用路径不变，不叠加过渡兼容壳。
- **作用域键稳定性**：`UiStateScope::Persistent(PersistKey)` 与 `ScrollPersistence::Persist(PersistKey)` 一样，必须使用与单次运行期 `NodeId` / 内存地址解耦的稳定语义键（例如 `"popup/shortcuts_flyout"`、`"modal/diagnostics"`）。

## 6. `PersistedUiStateSnapshot::popup_sizes` 强类型快照协议与脏标用法

### 6.1 快照结构与向后兼容

`PersistedUiStateSnapshot` 维持 `schema_version = 1` 向后兼容，新增一级强类型字段 `popup_sizes`：

```rust
pub struct PersistedPopupSize {
    pub width: f32,  // 逻辑像素宽度（dp）
    pub height: f32, // 逻辑像素高度（dp）
}

pub struct PersistedUiStateSnapshot {
    pub schema_version: u32,
    pub scroll_offsets: BTreeMap<PersistKey, PersistedScrollEntry>,
    pub logical_scroll_ratios: BTreeMap<PersistKey, f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub popup_sizes: BTreeMap<PersistKey, PersistedPopupSize>,
    pub extensions: BTreeMap<String, serde_json::Value>,
}
```

- **仅 `Persistent` 入快照**：`AppRuntime::export_persisted_ui_state()` 仅导出 `UiStateScope::Persistent` 条目，`Ephemeral`、`Scoped`、`Session` 条目绝不会泄漏到序列化 JSON 中。
- **自动清洗与 `desired_size` vs `effective_size` 隔离**：`AppRuntime::hydrate_persisted_ui_state(snapshot)` 自动过滤 `NaN`、`±Inf` 与非正数（`<= 0.0`）；渲染与布局阶段通过 `ResizableSpec::resolve_effective_size` 按 `[min_size, max_size]` 与 `viewport_size - 2 * safe_margin` 计算当帧 `effective_size`，**绝不回写覆盖**已保存的 `desired_size`。

### 6.2 脏标触发时机与宿主防抖落盘

框架严格遵守零磁盘 I/O 红线，并通过以下运行时接口向宿主报告持久化弹窗尺寸变更：

- `AppRuntime::is_persisted_popup_sizes_dirty() -> bool`：只读查询自上次消费以来是否发生过用户持久化尺寸变更。
- `AppRuntime::take_persisted_popup_sizes_dirty() -> bool`：原子消费并返回脏标（适合在宿主事件循环或帧末驱动防抖定时器）。
- `AppRuntime::persisted_popup_sizes_revision() -> u64`：单调递增版本号（每次 `Persistent` 条目实际变更时递增，便于多窗口合并与去重）。

**脏标不变量**：

1. **拖拽预览期不置脏**：`begin_popup_resize` 与 `update_popup_resize_preview` 仅更新 `PopupResizeSession` 内存预览态，不写存储、不置脏标、不递增 `revision`。
2. **仅提交与复位且为 `Persistent` 时置脏**：仅在指针释放 `commit_popup_resize`（且新尺寸与旧值不同）或双击边缘/角点 `reset_popup_size`（且作用域内确实移除了既有记录）且目标作用域为 `UiStateScope::Persistent` 时置脏并递增 `revision`。
3. **水合本身不置脏**：冷启动调用 `hydrate_persisted_ui_state` 后脏标保持 `false`，避免宿主冷启动后立刻触发无意义的回写落盘。

## 7. `MotionSettings` 兼容反序列化（ADR-0123）

`unbound_theme::MotionSettings` 保持顶级 `motion` 键名不变，并通过 `#[serde(from = "MotionSettingsWire")]` 自动兼容旧版持久化 JSON：

```json
// 旧版 JSON（无 enabled、animation_speed = 0.0、顶级 smooth_scrolling = false）
{ "animation_speed": 0.0, "reduced_motion": "FollowSystem", "smooth_scrolling": false }
```

反序列化时自动无损迁移为：`enabled = false`、`animation_speed = 1.0`、`categories.scrolling.enabled = false`；重新序列化后仅输出新结构，不再重复写出顶级 `smooth_scrolling`。

## 8. `PersistedUiStateSnapshot::reorder_layouts` 通用排序布局协议与门面落盘（ADR-0125）

### 8.1 快照结构与确定性默认 `PersistKey`

`PersistedUiStateSnapshot` 在维持 `schema_version = 1` 向后兼容的前提下，新增一级强类型字段 `reorder_layouts`：

```rust
pub struct PersistedUiStateSnapshot {
    pub schema_version: u32,
    pub scroll_offsets: BTreeMap<PersistKey, PersistedScrollEntry>,
    pub logical_scroll_ratios: BTreeMap<PersistKey, f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub popup_sizes: BTreeMap<PersistKey, PersistedPopupSize>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reorder_layouts: BTreeMap<PersistKey, PersistedReorderLayout>,
    pub extensions: BTreeMap<String, serde_json::Value>,
}
```

- **单一真源**：主导航视图、设置中心侧边栏、列头栏、工具栏与列表框的排序及自定义分组/分隔线状态统一落入 `reorder_layouts`，**绝不写入 `SettingsState`**。
- **确定性默认键规范**：
  - `NavigationView` 默认开启排序，内置确定性默认键 `"nav/main/layout"`（支持命名空间前缀与显式覆写）；
  - `SettingsView` 侧边栏默认开启排序，内置确定性默认键 `"settings/sidebar/layout"`；
  - `ColumnHeaderBar` 与 `Toolbar` 默认使用 `UiStateScope::Session`，显式传入 `UiStateScope::Persistent(PersistKey)` 即自动参与跨重启快照持久化；
  - 需要关闭或降级作用域时，可使用 `.with_allow_reorder(false)` 或切换至 `UiStateScope::{Ephemeral, Scoped, Session}`。

### 8.2 脏标三件套、水合清洗与孤立键保留

`WidgetStateStore` 与 `AppRuntime` 通过内置 `ReorderLayoutStore` 按四级 `UiStateScope` 托管排序布局，并暴露脏标三件套：

- `is_persisted_reorder_dirty() -> bool`：查询自上次消费以来是否发生过 `Persistent` 排序布局提交或恢复默认；
- `take_persisted_reorder_dirty() -> bool`：原子消费并返回脏标（适合驱动宿主防抖落盘）；
- `persisted_reorder_revision() -> u64`：单调递增版本号（仅实际提交或复位导致 `Persistent` 值变更时递增）。

**核心不变量**：

1. **Preview vs Commit 隔离**：`set_reorder_layout_preview` 与 `cancel_reorder_layout_preview`（如拖拽中按 `Esc`）仅操作瞬态 Preview，绝不写入作用域存储、不置脏标、不递增 `revision`；仅 `commit_reorder_layout*` 或 `reset_reorder_layout` 作用于 `UiStateScope::Persistent` 且值实际变化时置脏并递增 `revision`。
2. **水合自动清洗且零脏标**：`AppRuntime::hydrate_persisted_ui_state(snapshot)` 自动调用 `sanitize_persisted_reorder_layout` 清洗超限嵌套分组（平铺提级不丢业务项）、打断环形引用、截断超过 `128` 个的用户自定义节点、剥离控制字符并回退空白标题；水合本身**不置脏标、不递增 `revision`**。
3. **孤立键零丢失与作用域隔离**：`export_persisted_ui_state()` 仅导出 `UiStateScope::Persistent` 条目，完整保留已水合但当前会话未挂载的孤立 `PersistKey`（如已卸载插件的侧栏布局），且 `Ephemeral`、`Scoped`、`Session` 与 `Preview` 绝不泄漏进快照。
4. **`Scoped` 级联 GC**：调用 `AppRuntime::release_scope(scope_id)` / `WidgetStateStore::release_scope(scope_id)` 时同步以 O(1) 清理关联的 `UiStateScope::Scoped` 排序布局。

### 8.3 门面层可选 `JsonUiStateStore` 原子落盘适配器

核心层（`unbound-widgets` / `unbound-app` / `unbound-settings`）严格保持零磁盘 I/O（ADR-0062）。使用 `unbound-ui` 门面层的桌面宿主可直接复用可选的 `unbound_ui::JsonUiStateStore`（对齐 `JsonSettingsStore` 风格）：

- `JsonUiStateStore::load_or_default()`：冷启动文件缺失或 JSON 损坏时安全回退 `PersistedUiStateSnapshot::default()`，绝不 panic；
- `JsonUiStateStore::try_load()`：需区分 I/O 错误与解析错误时使用；
- `JsonUiStateStore::save(&snapshot)`：自动创建父目录，写入同目录临时文件后原子 `rename` 覆盖目标文件，避免进程异常退出造成半写损坏。
