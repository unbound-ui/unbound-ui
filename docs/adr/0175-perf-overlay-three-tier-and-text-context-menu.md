# ADR-0175：性能浮层三层定制阶梯与文本输入右键菜单三层接管契约

- **状态**：已采纳（2026-12-30）
- **日期**：2026-12-30
- **关联目标**：Goal v3.1 北极星目标 `#2909`（Phase M1）
- **交叉引用**：
  - [ADR-0073：统一右键菜单会话与组合契约](0073-unified-context-menu-session-and-composition.md)
  - [ADR-0103：性能监控浮层与非阻塞遥测](0103-performance-monitor-and-nonblocking-telemetry.md)
  - [ADR-0165：统一焦点导航与契约门禁（FOCUS_CONTRACT）](0165-unified-focus-navigation-and-contract-gate.md)
  - [ADR-0169：自定义主题三层 LUT 分区与零重排视觉更新](0169-custom-theming-three-layer-lut-partition.md)
  - [ADR-0172：HostProfile 能力边界与输入仲裁](0172-host-profile-capability-boundary-and-input-arbitration.md)
  - 主题系统 SSOT：`#3026`

## 背景

`unbound-ui` 已完成 `HostProfile::BareSurface`（ADR-0172 / `#2910`）与主题 SSOT（`#3026`），但在支撑 `unbound-engine`（HUD/调试面板）、`unbound-daw` 等宿主时存在两类缺口：

1. **性能浮层定制不足且热路径每帧分配**：`crates/unbound-app/src/performance.rs` 中 `record_frame()` 每帧重建 `history` 与深拷贝 `custom_metrics`，`compute_window_stats()` 周期性分配临时 `Vec<f32>`；`set_custom_metric` 丢弃了 `CustomMetric` 的 `group`/`severity`；`PerformanceMonitorDesc` 缺少档位/锚点/指标显隐/预算警戒线/`click_through` 统一配置、未接入 `ResolvedTheme`，也无通用扩展槽位。
2. **文本输入右键菜单未接入主题 SSOT 且无法宿主接管**：`MenuDesc`/`ContextMenuDesc` 硬编码行高、圆角与阴影；`text_copy_fallback.rs` 中 `"Cut"`/`"Paste"` 硬编码英文未接入 `i18n.rs`；`TextInput`/`TextArea` 缺少宿主增删项、替换渲染器或完全接管回调，且弹出菜单若触发 `runtime/focus.rs` 失焦会调用 `settle_ime_preedit_for_node` 破坏 IME 与选区。

本 ADR 固化 M1-A 与 M1-B 的架构契约与不变量，严守 `unbound-ui` **零游戏术语下渗**红线。

## 核心决策

### 一、M1-A：性能浮层三层定制阶梯（L1 → L2 → L3）

#### 1. L3：零分配只读数据契约
- 固化 `PerformanceCollector::snapshot(&self) -> &PerformanceSnapshot` 与 `AppContext::performance_snapshot(&self) -> &PerformanceSnapshot` 为稳定只读零堆分配契约。
- `PerformanceCollector` 预分配固定容量 `history` 与 `compute_window_stats()` 内部 scratch `Vec<f32>`，`custom_metrics` 直接在 `snapshot.custom_metrics` 就地更新。
- 门禁：`performance.rs` 计数分配器单测断言稳态 `record_frame()` + `snapshot()` 堆分配次数为 `0`。

#### 2. L2：`CustomMetric` 分组阈值告警与外部扩展 UI 槽位
- 补全通用 API：`upsert_custom_metric(CustomMetric)`（保留 `group`/`severity`/`detail`）、`set_custom_metrics_group(group, Vec<CustomMetric>)`、`remove_custom_metric(label)`、`clear_custom_metric_group(group)`。
- 新增领域中立阈值模型 `MetricThreshold { pub warn: f32, pub critical: f32, pub higher_is_worse: bool }` 及 `evaluate(&self, value: f32) -> PerfSeverity`。
- 新增外部扩展槽位 `PerfOverlayExtensionSlot`：接收 `&PerformanceSnapshot` 与可用 `Rect`，返回受边界裁剪的 `WidgetOutput`；在 `Standard`/`Expanded` 按配置显隐，`Compact` 默认折叠。下游 `unbound-engine-inspector` 借此挂载 Render Graph / DrawCall / 物理耗时，核心 crate 零游戏术语。

#### 3. L1：统一可配置性与主题 SSOT 适配
- 新增 `PerformanceOverlayConfig`：`mode: PerformanceMonitorMode`（Compact/Standard/Expanded）、`corner: PerfOverlayCorner`（默认 `TopRight`）、`visibility: PerfMetricVisibility`（fps/frame_time/frame_chart/cpu_gpu_bar/watermarks/custom_metrics/extension_slot）、`show_budget_line: bool`、`budget_warning_ratio: f32`（默认 `0.75`）、`click_through: bool`（true 时不发射可拦截 `HitRegion`）、`style_patch: StylePatch`。
- `PerformanceMonitorDesc` 接入 `StylePatch` + `WidgetStyleDefaults`（`WidgetStyleKind::FloatingPanel`）与 `ResolvedTheme`（`SurfaceRole::Overlay`），移除硬编码颜色与圆角。

### 二、M1-B：TextInput / TextArea 右键菜单三层控制

#### 1. Layer 1：默认编辑右键与多语言收口
- 延续 `#2910` 契约：`BareSurface` 下非可编辑文本回退右键禁用，显式 `TextInput`/`TextArea` 保留内置 Cut/Copy/Paste/Select All 并按 `read_only`/`password`/选区/剪贴板计算启用态。
- 将 `text_copy_fallback.rs` 中 `"Cut"`/`"Paste"` 收敛至 `i18n.rs`（7 语种）。

#### 2. Layer 2：接入 `ResolvedTheme` SSOT（复用 `#3026`）
- 在 `ThemeWidgetKind` 与 `WidgetStyleKind` 新增 `ContextMenu` 变体，保持 `ThemeFile` `schema_version = 1` 稀疏 JSON 兼容（零磁盘 I/O，遵守 ADR-0169 512 槽 `ThemeLut`）。
- `MenuDesc`/`ContextMenuDesc` 消费 `ResolvedTheme`（`SurfaceRole::Overlay`、阴影、圆角、边框、`ResolvedDensity` 行高与内边距），移除硬编码常量。

#### 3. Layer 3：宿主/控件级拦截接管
- 优先级：控件级拦截器 > 应用级全局拦截器 > 默认行为。
- 契约类型：
  - `TextContextMenuRequest { target_key, target_kind, anchor, read_only, password, has_selection, has_clipboard_text, ime_composing, default_items: Vec<MenuItem> }`
  - `TextContextMenuDecision::{ UseDefault, CustomizeItems(Vec<MenuItem>), CustomRenderer(Box<dyn TextContextMenuRenderer>), HostTakeover }`
  - `CustomizeItems(vec![])` 静默抑制弹窗；`HostTakeover` 不弹内置菜单，宿主通过受控编辑动作句柄（`cut`/`copy`/`paste`/`select_all`）安全回写。

#### 4. IME / 选区 / 焦点不变量（ADR-0165 `FOCUS_CONTRACT`）
1. 打开右键菜单（含全部 4 种 `Decision`）**不得**移走逻辑焦点、不得触发 `settle_ime_preedit_for_node`、不得坍缩既有选区。
2. 打开/取消菜单（`Esc`/外部点击）及只读动作（`Copy`/`SelectAll`）不得丢弃或误提交活跃 IME preedit；仅变更动作（`Cut`/`Paste`）按 `reduce_text_input` 规则显式结算 IME 后修改文本。
3. 内置菜单打开期间由覆盖层仲裁方向键/`Enter`/`Esc`，关闭后焦点与光标状态无损恢复至 `target_key`。

## 已否决方案

1. **在 `unbound-app` 内置游戏引擎指标字段**：违反零游戏术语下渗红线；改由通用分组 `CustomMetric` + `MetricThreshold` + `PerfOverlayExtensionSlot` 解决。
2. **每帧深拷贝 `PerformanceSnapshot` 作为 L3 契约**：高频采样造成堆分配抖动；改用预分配就地更新 + 只读借用。
3. **右键菜单直接抢占系统输入焦点**：触发 `sync_focus_context()` 破坏 IME 组合态；改由覆盖层拦截键盘导航并保持输入焦点在目标节点。
4. **为 `ContextMenu` 升级 `ThemeFile` `schema_version = 2`**：稀疏 JSON 映射天然兼容 v1，避免不必要的生态迁移。

## 影响与迁移

- M1 拆分为 4 张范围互斥的原子工单：**M1-T1**（L3 零分配快照 + L2 分组阈值）、**M1-T2**（L1 配置/主题 + L2 扩展槽位，依赖 M1-T1）、**M1-T3**（右键菜单 Layer 1–2 主题 SSOT + 7 语种）、**M1-T4**（Layer 3 拦截接管 + IME/焦点不变量，依赖 M1-T3）。
- 现有 `set_custom_perf_metric` 保留为转发至 `upsert_custom_metric` 的薄包装；本 ADR 仅固化设计契约，无即时破坏性变更。
