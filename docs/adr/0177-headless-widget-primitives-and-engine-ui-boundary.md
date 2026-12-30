# ADR-0177：零渲染控件行为原语（Behavior）、可替换皮肤契约（Skin）与 `unbound-ui` vs `unbound-engine-ui` 跨仓分层边界

- **状态**：Proposed（Goal v3.1 Phase 0 / Track 0b-2）
- **日期**：2026-12-30
- **关联北极星**：`unbound-ui/unbound-ui#2909`
- **关联既有 ADR**：`ADR-0062`（`ScrollPersistence`）、`ADR-0165`（`FOCUS_CONTRACT` / `NavTopology` / 稳定 ID 派生）、`ADR-0169`（三层 LUT 分区、`StylePatch` 与 `ControlBehavior` 命名约束）、`ADR-0171`（`unbound-surfaces`）、`ADR-0172`（`HostProfile` / `HostCapabilities` 宿主边界）
- **关联下游需求**：`unbound-engine#195`（性能浮层三档梯度）、`unbound-engine#196`（输入框右键菜单三档接管）

---

## 1. 背景与实地调研结论

随着 `unbound-ui` 同时服务于桌面应用（`HostProfile::DesktopApp`）与无桌面外壳嵌入宿主（`HostProfile::BareSurface`，含 `unbound-engine` 游戏引擎与游戏 Demo），跨仓实地盘点暴露了三个必须先定调、再施工的结构性问题：

### 1.1 命名碰撞红线：`unbound-headless` 不是无头控件库

`crates/unbound-headless` 的真实职责是 **GPU-free 无头验证测试运行器**（`clock` / `driver` / `frame` / `rules` / `snapshot` / `Harness`），提供布局卫生检查与时间旅行快照能力，**而非**面向宿主消费的 Headless 控件行为库。`ADR-0169` 已明确禁止在控件交互核上复用 `Headless` 命名，并已落位 `crates/unbound-widgets/src/control_behavior.rs`（`ControlBehavior`）。本 ADR 正式延续并扩展 **`Behavior`（零渲染行为原语）+ `Skin`（可替换渲染适配契约）** 命名体系，彻底消除与 `unbound-headless` 的语义混淆。

### 1.2 跨仓重复造状态机：`unbound-engine-ui` 48 模块盘点

`unbound-engine/crates/unbound-engine-ui/src/` 当前存在 48 个确定性状态机模块，其中约 **7 组通用 UI 交互/布局/无障碍原语**与 `unbound-ui` 既有能力产生明显重叠或双源维护：

- `focus_navigation.rs`（63 KB）与 `nav_bridge.rs::Spatial2DNavigator` 重复实现了 `unbound-input::focus` 中已有的 `FocusManager`、`FocusTree`、`Spatial2D`、`step_nav_spatial_2d`、`find_spatial_2d_candidate_by_vector`。
- `ui_modal_focus_trap_stack_guard.rs`（57 KB）与 `unbound-widgets::modal::ModalFocus` + `unbound-input::FocusTrap` 功能重叠，但前者多出了优先级抢占、空陷阱防死锁等通用工程护栏，后者尚未吸收。
- `virtual_list.rs`（17 KB，`VirtualListModel`）与 `unbound-widgets::virtual_views::FixedVirtualList` + `unbound-input::step_nav` 重复维护视口切片与键盘导航。
- `anchor_layout.rs` / `tooltip_anchor_placer.rs` 与 `unbound-widgets::{avoidance, overlay, tooltip}` 重叠。
- `toast.rs` / `ui_notification_toast_rate_limiter.rs` / `notification_feed_coalescer.rs` 与 `unbound-widgets::notice::{NoticeManager, NoticeStormPolicy, DedupPolicy}` 重叠。
- `accessibility_tree.rs`（79 KB）与 `unbound-a11y` 重叠；`rich_text_bidi.rs`（95 KB）与 `unbound-text` + `unbound-widgets::rich_text` 重叠。

### 1.3 真实游戏 Demo 痛点（`vampire-survivor` 与 `diorama`）

实地审阅 `unbound-engine-demo-vampire-survivor/src/ui/{overlay.rs,controller.rs}` 与 `unbound-engine-demo-diorama/src/ui/{overlay.rs,controller.rs}` 发现：

1. **手搓遮罩绕过焦点捕获**：两个 Demo 均使用 `RawNodeDesc::container().fill_rgba([10, 12, 18, 178])` + `Token::CARD_BG` / `Token::CARD_BORDER` 手写 `centered_modal_shell`，完全绕开了 `ModalFocus` 与 `UiScreenStack`，导致缺失模态焦点捕获（Focus Trap）、关闭后焦点回退（Return Focus）及 Escape/手柄返回栈语义。
2. **桌面 Fluent 外观硬编码泄漏进游戏**：Demo 通过 `ViewBuilder` 直接调用 `ButtonDesc`、`BadgeDesc`、`ProgressDesc`、`DividerDesc`，而 `unbound-widgets` 的 `emit_*_with_defaults` 将 Fluent 2 几何与 `SurfaceChrome` 写死在渲染路径内，导致游戏弹窗呈现出 Windows 11 桌面对话框观感。
3. **卡片与交互态割裂**：`vampire-survivor` 的 `build_level_up_modal` 只能把升级选项包在静态 `RawNodeDesc::container()` 中并在底部硬塞一个 Fluent `ButtonDesc`，无法将整张自定义皮肤卡片直接声明为可聚焦、可手柄/键盘导航、带完整状态机的 `Selectable` / `Button` 行为原语。
4. **引擎侧状态机与渲染层断链**：`unbound-engine-ui` 的 40+ 确定性状态机未被两个 Demo 消费，核心原因是 `unbound-ui` 缺少把“纯行为状态机 + 自定义皮肤渲染器”干净挂载进 `ViewBuilder` 的标准契约。

---

## 2. 跨仓 SSOT 分层红线

本 ADR 确立两条不可违背的架构红线：

1. **红线一（零游戏术语下渗）**：`unbound-ui` 及其所有子 crate（`unbound-abi`、`unbound-input`、`unbound-text`、`unbound-theme`、`unbound-widgets`、`unbound-surfaces`、`unbound-app`）**严禁出现任何游戏领域概念与术语**（如 HUD、Minimap、Inventory、Tetris、RadialWheel、Dialogue、Quest、Buff、DamageNumber、WorldAnchor3D、Gamepad Prompt Glyph、Simulation Pause 等）。下沉到 `unbound-ui` 的原语必须保持完全领域中性。
2. **红线二（禁止跨仓重复造通用状态机）**：凡属于通用 UI 交互/编辑/导航/虚拟滚动/模态焦点栈/防遮挡定位/通知限流/无障碍树/富文本双排的确定性逻辑，**单一事实来源（SSOT）必须归属 `unbound-ui`**。`unbound-engine-ui` 仅保留薄适配层（如手柄摇杆死区映射、引擎时间旅行序列化包装、游戏模拟暂停策略），严禁再并行维护第二套通用焦点图、通用虚拟列表或通用模态焦点栈。

### 2.1 跨仓归属与收敛矩阵

| 类别 | `unbound-engine-ui` 现状模块 | 最终 SSOT 归属 | 处理策略与边界说明 |
| :--- | :--- | :--- | :--- |
| **A1. 焦点导航与 2D 空间漫游** | `focus_navigation.rs`、`nav_bridge.rs::Spatial2DNavigator` | **`unbound-input`**（`FocusManager` / `FocusTree` / `Spatial2D` / `step_nav_spatial_2d`） | 收敛至 `unbound-input`；`unbound-engine-ui` 仅保留手柄摇杆死区、`UiActionFrame` 与 `UiInputSourceKind` 适配 |
| **A2. 模态焦点捕获与栈守卫** | `ui_modal_focus_trap_stack_guard.rs` | **`unbound-input` + `unbound-widgets::modal`**（`ModalFocusStack`） | 将优先级抢占、空陷阱防死锁、确定性回退策略下沉至 `unbound-ui`；`unbound-engine-ui::stack::UiScreenStack` 仅保留游戏屏栈（`simulation_paused()`、`block_*_to_game`、PIE 快照） |
| **A3. 虚拟滚动列表** | `virtual_list.rs`（`VirtualListModel`） | **`unbound-widgets::virtual_views`**（`VirtualListBehavior`） | 收敛至 `unbound-widgets`（接通 `step_nav` + `ScrollPersistence` + `active_descendant`）；`unbound-engine-ui` 仅保留 TimeMachine 二进制编解码薄封装 |
| **A4. 弹层与 Tooltip 避让定位** | `anchor_layout.rs`、`tooltip_anchor_placer.rs` | **`unbound-widgets::{avoidance, overlay, tooltip}`** | Wave 2 迁移至 `place_adaptive_popup` / `place_tooltip_in_window` / `TooltipDelay` |
| **A5. 通知限流与合并** | `toast.rs`、`ui_notification_toast_rate_limiter.rs`、`notification_feed_coalescer.rs` | **`unbound-widgets::notice`**（`NoticeManager` / `NoticeStormPolicy` / `DedupPolicy`） | Wave 2 迁移至 `unbound-widgets::notice` 统一治理 |
| **A6. 无障碍树与富文本 Bidi** | `accessibility_tree.rs`、`rich_text_bidi.rs` | **`unbound-a11y` / `unbound-text` + `unbound-widgets::rich_text`** | Wave 2 退役重复实现，统一复用 `unbound-ui` 无障碍与排版核 |
| **B1. HUD 与 3D 世界投影** | `hud.rs`、`projection.rs`（`WorldAnchor3D` / `CanvasScaler` / `SafeAreaInsets` / `UiPassOrder::PostTonemap`）、`compass_*`、`hud_offscreen_*`、`hud_status_buff_*`、`segmented_health_shield_*`、`damage_number_cluster.rs`、`floating_text.rs`、`minimap*.rs` | **保留在 `unbound-engine-ui`** | 强游戏领域逻辑，零下渗；通过 `unbound-ui` 的 `Draw2dCommand` / `ControlSkin` / `ViewBuilder` 消费渲染与皮肤契约 |
| **B2. 游戏输入仲裁与轮盘操控** | `arbiter.rs`（`UiInputArbiter` / `SwallowKey` / `ViewportPassthroughScope`）、`stack.rs`（`UiScreenStack`）、`input.rs`、`prompt_glyph.rs`、`radial_wheel_*.rs`、`radial_cooldown_sweep_tracker.rs` | **保留在 `unbound-engine-ui`** | 与游戏视口透传、输入吞噬及手柄轮盘强耦合，通过 `FocusScope::with_input_passthrough` 与 `unbound-input` 桥接 |
| **B3. 玩法与游戏工具视图** | `inventory_grid_tetris_packer.rs`、`dialogue.rs`、`quest.rs`、`subtitle_cue_scheduler.rs`、`narrative_*`、`mod_*_view.rs`、`i18n_*_view.rs`、`time_machine.rs` | **保留在 `unbound-engine-ui`** | 纯游戏玩法/本地化/Mod/回放确定性状态机，通过 `*Behavior` + `*Skin` 契约挂载至 `unbound-ui` 渲染管线 |

---

## 3. 核心架构：`Behavior`（零渲染行为原语）+ `Skin`（可替换皮肤契约）

对齐北极星 `#2909` 的**三层定制梯度**，本 ADR 在 `unbound-widgets` 与 `unbound-app` 中确立完整的分层抽象，同时严守 `unbound-abi`（`ABI_VERSION = 4`）纯 POD、热路径零 `Box<dyn Fn>` 动态分发、零静态堆闭包注册表等既有硬约束：

### 3.1 三层定制梯度（Configurability → Extensibility → Full Takeover）

1. **L1 配置层（零代码换皮）**：沿用 `ADR-0169` 的 `StylePatch` 四级回退（`Widget Instance Patch > WidgetStyleDefaults > Theme Token > Hardcoded Fallback`）与 512 槽 LUT（`Token::custom(0..=255)`），覆盖全部 17 类 `WidgetStyleKind` 及浮层 Token。
2. **L2 扩展层（`Behavior` + `Skin` 契约，本 ADR 核心）**：
   - **Behavior（零渲染状态机）**：纯值类型 / 无渲染依赖的交互状态机（延续 `ControlBehavior`、`TextEditState` + `reduce_text_input`、`VirtualListBehavior`、`ModalFocusStack`）。负责命中测试（HitTest）、指针/键盘/IME/选区/剪贴板状态转移、焦点契约（`ADR-0165` `FOCUS_CONTRACT` / `NavTopology` / 稳定 ID 派生）与无障碍节点构建（`build_a11y_node`）。
   - **Skin（可替换渲染适配器）**：静态分发优先（泛型 Trait，避免热路径 `Box<dyn Fn>`）的渲染契约（`ControlSkin`、`TextInputSkin`、`ListItemSkin`、`ModalSkin`）。Skin 只接收只读 `Behavior` 状态快照、布局矩形与 `Theme` / `StylePatch` 上下文，产出 `Draw2dCommand` / `NinePatchDesc` / `GpuPrimitiveInstance`。默认提供 `FluentControlSkin`（零破坏向后兼容现有桌面应用），宿主可替换为九宫格贴图、矢量描边、赛博/复古像素或任意自定义游戏风皮肤。
   - **行为策略钩子（以 ContextMenu 三档接管为例）**：在 `TextInput` / `TextArea` 行为描述与 `unbound-app` 壳层桥接中引入显式枚举 `ContextMenuPolicy`（`BuiltinDefault` / `ThemeSkinned` / `HostCallback` / `Disabled`），取代隐式写死的桌面右键菜单，同时受 `ADR-0172` 的 `HostCapabilities::text_context_menu_fallback` 约束（满足 `unbound-engine#196`）。
3. **L3 完全接管层（Full Takeover）**：宿主直接驱动 `*Behavior` 状态机并结合 `ViewBuilder::custom_layout_widget` 或原生 `Draw2dCommand` 管线完全自绘；性能诊断通过 `PerformanceCollector::snapshot()` 自主呈现（满足 `unbound-engine#195`）。

### 3.2 关键 Trait 与数据边界约束

- **`unbound-abi` 零污染**：所有 `*Behavior` 与 `*Skin` 位于 `unbound-widgets`（及 `unbound-input` 的焦点原语），不修改 `unbound-abi` 的 `ABI_VERSION = 4` 纯 POD 结构。
- **静态分发与零热路径分配**：`emit_*_with_skin<S: ControlSkin>(..., skin: &S)` 采用泛型静态分发，不引入每帧 `Box<dyn Fn>`；`ViewBuilder` 挂载入口通过类型安全适配器桥接，不在热路径引入堆分配。
- **默认行为 100% 向后兼容**：既有 `emit_button_with_defaults`、`emit_text_input_with_defaults`、`emit_modal_with_defaults`、`emit_virtual_row` 均降级为调用对应的 `Behavior + Fluent*Skin` 默认组合，桌面应用与既有视觉快照零回归。

---

## 4. 渐进式推进策略（M2 样板先行，拒绝一次性重写 17 类控件）

为避免一次性重构全部 17 类 `WidgetStyleKind` 引发高风险回归，本 ADR 采取 **“M2 三大高频样板闭环 + Wave 2 下游收敛与增量外推”** 的渐进路线：

### 4.1 M2 阶段（4 张范围互斥工单，聚焦游戏最高频三大控件族）

1. **M2-1（核心皮肤契约 + Button / Selectable 样板）**：在 `unbound-widgets` 建立 `ControlSkin` 渲染适配 Trait、扩展 `ControlBehavior` 支持 `Selectable`（含整卡可选与选中态），将 `Button` 重构为 `ControlBehavior + FluentControlSkin` 样板，验证九宫格（`NinePatchDesc`）与 `Draw2dCommand` 自定义皮肤零桌面风格残留。
2. **M2-2（TextInput / TextArea 行为核解耦 + ContextMenu 三档接管）**：将 `TextInputDesc` / `TextAreaDesc` 中的交互配置与视觉表现解耦，抽象 `TextInputSkin`（保留 `TextEditState` + `reduce_text_input` 完整 IME/选区/撤销能力），并在 `unbound-widgets` + `unbound-app` 落地 `ContextMenuPolicy` 三档接管与 `HostCapabilities` 联动（直击 `unbound-engine#196`）。
3. **M2-3（VirtualListBehavior + ModalFocusStack 跨仓去重基座）**：在 `unbound-widgets` + `unbound-input` 落地领域中性的 `VirtualListBehavior`（接通 `step_nav` + `ScrollPersistence` + `active_descendant`）与 `ListItemSkin`，并将 `ModalFocus` 升级为 `ModalFocusStack`（吸收优先级抢占、空陷阱防死锁、确定性焦点回退与 `ModalSkin`），为 Wave 2 退役 `unbound-engine-ui` 重复模块提供 1:1 替代基座。
4. **M2-4（ViewBuilder 自定义 Skin 挂载入口 + BareSurface 非桌面风样板示例）**：在 `unbound-app::view_builder` 与 `unbound-ui` 门面暴露 `Behavior + Skin` 声明式挂载 API，并新增基于 `HostProfile::BareSurface` 的无桌面外壳自定义皮肤样板示例（覆盖自定义皮肤可选卡片、九宫格按钮、无默认右键菜单输入框、模态焦点捕获栈与虚拟列表），完成端到端验收闭环。

### 4.2 Wave 2 后续演进（不阻塞 M2）

- **下游收敛（`unbound-engine-ui` 与 Demo）**：基于 M2-1~M2-4，将 `unbound-engine-ui` 中 A1~A3 模块切换为薄适配层；重构 `vampire-survivor` 的 `build_level_up_modal` 与 `diorama` 的 `centered_modal_shell`，消除手搓遮罩与嵌套 Fluent 按钮。
- **增量外推**：按业务需求依次为 `Tabs`、`Slider`、`Dropdown` / `FloatingPanel`、`Checkbox` / `Switch` / `Radio` 补齐对应 `*Skin` 适配器，不搞大爆炸式重写。

---

## 5. 被否决的备选方案

| 备选方案 | 否决理由 |
| :--- | :--- |
| **新建 `crates/unbound-headless-widgets` crate** | 违反 `ADR-0169` 命名红线（与 `crates/unbound-headless` 测试运行器混淆），且增加跨 crate 循环依赖与孤儿规则（Orphan Rule）摩擦；`unbound-widgets` 内通过 `control_behavior` + `control_skin` 模块分层即可实现零渲染依赖隔离。 |
| **一次性推翻重写全部 17 类控件** | 变更面过大、极易破坏桌面应用既有视觉基线与无障碍回归测试，且游戏场景 80% 痛点集中在 Button/Selectable、TextInput/ContextMenu、VirtualList 与 Modal 四类原语。 |
| **使用 `Box<dyn Fn(&mut Draw2dList)>` 回调注入样式** | 在高频每帧构建路径引入堆分配与动态分发开销，破坏纯数据描述符与确定性回放约束；静态泛型 Trait（`*Skin`）+ `StylePatch` 兼顾零成本抽象与组合灵活度。 |
| **将游戏常用组件（如血条、技能轮盘、背包网格）直接合入 `unbound-ui`** | 违反“零游戏术语下渗”红线，污染通用 UI 引擎边界；此类确定性状态机应留在 `unbound-engine-ui`，通过消费 `unbound-ui` 的 `Behavior` / `Skin` / `Draw2dCommand` 契约实现渲染解耦。 |

---

## 6. 验收与治理门禁

- **术语净室检查**：M2 所有 PR 中 `unbound-ui` 仓库新增代码与文档不得引入任何游戏领域词汇。
- **行为-皮肤零耦合验证**：每个 M2 样板控件必须在 `unbound-headless` 驱动的无头测试中，分别使用 `Fluent*Skin` 与自定义最小 `MockSkin` / `NinePatchSkin` 通过同一套键盘/指针/焦点/无障碍行为断言。
- **桌面零回归**：既有 `emit_*_with_defaults` 路径与 Showcase 视觉快照测试保持 100% 通过。
