# 0113：全链路无障碍架构、帧级增量 Diff、入站动作两级回流与静态覆盖率门禁（承接 ADR-0047 / ADR-0087）

- **Status**: accepted

`unbound-ui` 在 ADR-0047 中确立了「一树双出口」（控制面 / Agent 与操作系统辅助技术共享唯一 `unbound_a11y::Semantics`），并在 ADR-0087 中规定了 `FocusManager` 为交互焦点唯一真相源、`Semantics` 仅作帧末单向只读投影。但在实际全量控件与桌面端落地上，早期实现仍存在五类结构性缺口：

1. **平台激活与入站回流断裂**：Win32 侧受 ADR-0096 延迟挂载影响，在 `ShowWindow` 之后才调用 `PlatformA11y::for_win32`，命中 `IsWindowVisible(hwnd)` 拦截导致 UIA 静默失效；Linux AT-SPI 占位根 ID 与运行时语义根 `ROOT(1)` 存在偏移；`WindowedRunner` 与 `MultiWindowCoordinator` 均未覆写 `PlatformApp::accessibility_action`，入站 `ActionRequest` 被静默丢弃。
2. **每帧重建破坏增量语义**：`SceneCollector::reset` 每帧清空整棵 `Semantics` 并重置初始化标记，使 `take_update()` 退化为全量 `TreeInfo` 重发，在大树场景下触发辅助技术频繁全量刷新与朗读打断。
3. **DPI 坐标空间与根元数据错位**：`A11yNode::bounds` 混用窗口逻辑像素与屏幕物理像素口径，根 `Role::Window` 节点缺少窗口标题与窗口尺寸，导致高 DPI 屏幕上辅助技术高亮框与命中测试偏移。
4. **语义模型与控件覆盖残缺**：`A11yNode` / `SemanticIntent` 缺少 `toggled`、`RangeValue`、`LiveRegion`、`active_descendant`、`pos_in_set/size_of_set`、`modal` 等标准协议属性；`unbound-ui` Facade 未完整导出声明式无障碍类型；容器缺少内联声明 API 且缺乏无障碍覆盖率静态门禁。

本 ADR 固化 `unbound-ui` 全链路无障碍架构的核心契约、坐标基准、平台激活规则与自动化门禁机制。

## 关键架构裁决

1. **完整语义模型与 Facade 统一导出（`unbound-a11y` / `unbound-ui`）**：
   - 直接演进 `A11yNode`、`A11yAction` 与 `SemanticIntent`（零兼容层），完整支持 `toggled: Option<Toggled>`、数值范围（`numeric_value` / `min_numeric_value` / `max_numeric_value` / `numeric_value_step`）、`placeholder`、`text_selection`、集合索引（`pos_in_set` / `size_of_set`）、`active_descendant`、`modal`、语义关系（`labelled_by` / `described_by`）、滚动范围（`scroll_x/y` / `scroll_x_max/y_max`）以及文本选区/方向滚动动作。
   - `crates/unbound-ui/src/lib.rs` 统一重导出 `SemanticIntent`、`A11yAction`、`A11yActions`、`Role`、`Live`、`Toggled`、`SemanticRegion` 与 `SemanticRegionSpace`，确保外部桌面应用仅依赖 Facade 即可完成全量无障碍声明。

2. **帧级增量 Diff 与惰性更新门禁（`unbound-a11y` / `unbound-widgets`）**：
   - 废除每帧调用 `Semantics::reset(root)` 清空整树的做法，改为帧级生命周期 `begin_frame(root)` → 帧内 `upsert` / `mark_frame_alive` → `end_frame()` 自动裁剪本帧未再访问的失活节点，仅当节点属性或父子拓扑实际变化时才标脏。
   - 保持传输层 `wants_update()` 惰性门禁：辅助技术接入前不消费语义增量；首次激活发送完整 `TreeUpdate`（携带 `tree: Some(...)`），后续无变更帧返回 `None`（静止态零冗余下发），变更帧仅发最小增量。

3. **窗口逻辑坐标基准与出口 DPI 物理像素换算**：
   - `A11yNode::bounds` 在框架内部（`Semantics`、`UiWorld`、DevTools、控制面 / Agent）统一采用**窗口内逻辑像素**，保持全框架单一坐标系。
   - 在 `Semantics::take_accessibility_update(scale_factor, window_title, logical_size)` / `AppRuntime::take_accessibility_update_for_window(...)` 出口处统一乘以 `scale_factor` 换算为窗口物理像素，并回填根 `Role::Window` 节点的窗口标题 `label` 与窗口物理 `bounds`；当 `scale_factor` 相对上次导出发生变化时，自动重新下发所有可达节点的物理边界。

4. **Win32 显窗前轻量子类化豁免、Linux 根对齐与多窗覆盖（修订 ADR-0096）**：
   - **Win32 UIA**：`PlatformA11y::for_win32`（基于 `accesskit_windows::SubclassingAdapter`）明确从 ADR-0096 的 `defer_post_present_integrations` 显窗后延迟列表中豁免，必须在 `ShowWindow` **之前**完成窗口子类化；其内部依托 `WM_GETOBJECT` 惰性激活，在无辅助技术接入时几乎零启动开销。若 `UiaProvider::new` 因窗口已可见而返回 `None`，必须输出 `tracing::warn!` 明确告警，严禁静默失效。
   - **Linux AT-SPI**：`UnixActivationHandler::request_initial_tree` 的初始占位根 ID 与运行时语义根 `ROOT(1)` 严格对齐，确保首次真实更新正确覆写根节点。
   - **多窗与独立 DevTools 窗**：打通主窗、多工作区窗与独立 `DevTools` 窗口的语义导出（`take_devtools_accessibility_update`）；已在宿主树通过 `overlay.a11y` 表达的轻量弹出窗避免重复建树。`accesskit_macos` 适配器明确延后，不纳入本阶段范围。

5. **入站 `ActionRequest` 两级闭环路由（`unbound-platform` / `unbound-app`）**：
   - 平台运行器（`WindowedRunner` 与 `MultiWindowCoordinator`）完整覆写 `PlatformApp::accessibility_action`，按目标 `WindowId` 定向派发至 `AppRuntime::a11y`。
   - `AppRuntime::a11y` 实行两级路由并严守 ADR-0087：
     - **焦点仲裁**：`Focus` / `Blur` 仅经由 `FocusManager` 单一真相源仲裁生效，禁止旁路改写焦点状态。
     - **第一级（框架托管自动派发）**：对内置托管控件（`button_action` / `bind_action`、`checkbox`、`switch_bound`、`slider_bound`、`text_input_bound`、`number_input`、`select_bound`、`settings_expander` 等）自动处理 `Click`、`SetValue`、`Increment`、`Decrement`、`Expand`、`Collapse`，并对 `ScrollIntoView` 自动驱动最近祖先 `ScrollView`。
     - **第二级（应用透传）**：未命中托管控件的自定义节点动作及 `ShowContextMenu` 统一封装为 `AppEvent::A11y` 透传给宿主 `Application::reduce`。

6. **声明式容器 API、防空壳红线、DevTools 缺口诊断与静态门禁**：
   - `ViewBuilder` 新增 `container_semantic(key, desc, intent, build)` 与 `landmark(key, role, label, desc, build)`，支持为自定义容器与页面地标提供一键内联语义标注。
   - **严禁伪造空壳节点**：对声明了 `NodeFlags::INTERACTIVE` 或 `NodeFlags::FOCUSABLE` 但未注册 `A11yNode` 的容器，框架不自动伪造匿名 `Role::Button("")`，而是由 `unbound-devtools` 在无障碍页签与诊断列表显式标红 `A11yGapKind`（`a11y_missing_semantics` 违规）提示开发者补齐。
   - **纯装饰原语白名单与静态门禁**：在 `crates/unbound-widgets/src/catalog.rs` 维护唯一真相源 `DECORATIVE_PRIMITIVE_MODULES`（11 个纯视觉/底绘原语模块），由 `scripts/check_a11y_coverage.py`（已接入 `.github/workflows/gate.yml`）强制校验所有非白名单内置控件模块必须产出 `A11yNode`，且禁止生产代码中构造空标签交互式无障碍节点。

## Considered Options

- **放弃 `SubclassingAdapter` 改写 `WndProc` 直接接入 `accesskit_windows::Adapter`**：改动面过大且事件循环耦合风险高；将 `SubclassingAdapter` 提前至 `ShowWindow` 之前已可零侵入兼顾极速启动与 UIA 可用性。
- **在 `A11yNode::bounds` 内部直接存储屏幕物理像素**：会污染 `UiWorld` / DevTools / 控制面统一的窗口逻辑像素基准，在出口处按 `scale_factor` 统一换算更简洁且无双坐标系漂移。
- **对未标注的可交互容器自动生成匿名空壳节点，或强迫纯装饰原语产出 `Role::Group`**：会向屏幕阅读器注入大量无意义空节点噪音；显式白名单 + DevTools 缺口标红 + 静态门禁是更高质量的工程方案。
- **框架仅透传 `AppEvent::A11y` 而不对托管控件自动派发**：会迫使所有外部应用为海量标准控件重复编写样板胶水代码，背离框架开箱即用定位。

## Consequences

- `unbound-ui` 内置控件（除 11 个纯装饰视觉原语外）全面具备非空可读无障碍语义，并由 CI 静态门禁 `scripts/check_a11y_coverage.py` 长期守护零回归；全仓界面分割条统一收口至 `SplitterBar` / `emit_splitter_bar`（Spec `#2256`），强制发射携带数值范围与 `Increment` / `Decrement` 动作的 `Role::Splitter` 节点并由 `scripts/check_splitter_hygiene.py` 防止手写裸分割条回潮。
- Windows UIA 与 Linux AT-SPI 均实现「惰性零冷启开销 + 帧级最小增量 Diff + DPI 精准物理边界 + 入站动作两级闭环回流」，且多窗与独立 DevTools 窗口均纳入无障碍覆盖。
- 外部应用可通过 `unbound-ui` Facade 提供的 `container_semantic`、`landmark` 与完整 `SemanticIntent` 构建无盲区的自定义交互界面，并借助 DevTools 实时定位未标注交互节点。
