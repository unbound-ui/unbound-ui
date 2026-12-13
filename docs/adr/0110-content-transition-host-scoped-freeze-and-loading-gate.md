# ADR-0110：声明式内容切换宿主、作用域级状态冻结（`ScopedFreeze`）与内置防闪烁加载门控（`LoadingGateState`）

- **状态**：已采纳（2026-12-13）
- **关联工单**：`unbound-ui/unbound-ui#1422`、`#1423`、`#1424`、`#1425`、`#1426`、`#1427`
- **关联 ADR**：ADR-0037（动效令牌与 `MotionPolicy`）、ADR-0057（工作区壳层与多标签体系）、ADR-0062（`ScrollPersistence` 与延迟滚动恢复）

## 背景

在引入统一内容切换宿主之前，`TabView`、`NavigationView` 与各类分页容器仅负责渲染头部/导航轨控件本身，页面内容区的切页动效、休眠保活与异步加载占位均由应用侧分散手写，带来四类架构痛点：

1. **切页动效割裂且缺少安全降级**：应用侧难以在不破坏帧预算的前提下同时支持双页滑出翻页与重型 GPU 视图（2D/3D Canvas、超大目录）的单页入场，且不同导航方向（顶部水平 vs 侧边垂直）需重复手写方向推导逻辑。
2. **切离即丢状态与内存无界的两难**：`WidgetStateStore` 原先仅支持全局级别的 `frozen_keys`（服务于全窗不透明覆盖层遮蔽），多标签/多页面切离后会立即触发帧末回收与 `LifecycleEvent::Unmounted`，导致输入框光标、展开态与局部滚动偏移丢失；若强行全部常驻挂载则会放大冷启动与每帧布局成本。
3. **加载态重复造轮子与闪烁抖动**：下游应用普遍手写纯文本加载占位或重复维护延迟显示/最短停留计时器；异步数据首帧未就绪时容易将持久化滚动位置钳制归零。
4. **静止功耗与减弱动效治理不一致**：部分控件弹簧或占位动画未统一消费 `unbound-anim` 的 `MotionPolicy`，在 `reduced_motion` 或动画收敛后存在多余重绘风险。

## 决策

### 1. 严格四层架构边界

- **`unbound-widgets`（纯控件与状态机层，无 `ViewBuilder` 依赖）**：
  - 扩展 `PageTransitionState` 支持双轨转场模式 `TransitionMode::{DualSlide, SingleEnter, CrossFade}`、退场页变换 `PageTransitionFrame` 及 `NavigationAxis` 方向自适应推导（`infer_navigation_transition` / `infer_horizontal_transition` / `infer_vertical_transition`、`TabsDesc::infer_transition*`、`NavigationViewDesc::infer_transition`）；
  - `PageTransitionState`、`TabsState`、`NavigationViewState`、`SkeletonState`、`SpinnerState` 统一消费 `unbound_anim::MotionPolicy`（`speed_scale` 与 `reduced_motion`）；
  - 提供 100% 通用的结构化骨架预设 `SkeletonPreset::{List, CardGrid, SettingsCards, DetailSplit, TextBlock, Custom}`、无预设解析矢量 `Spinner` 回退（基于 `primitive::arc_stroke` / `PrimType::Arc`）与防闪烁加载门控 `LoadingGateState` / `LoadingPlaceholder`。
- **`unbound-app`（声明式宿主与运行期驱动层）**：
  - 在 `state_store.rs` 中将全局冻结泛化为按 `scope_id` 索引的 `ScopedFreeze`，并提供 `MountPolicy::{Eager, LazyKeepAlive { max_cached }, LazyUnmount}` 与 `MountPolicyController`（支持容器默认策略、单页覆写、退场期保护与有界 LRU 淘汰）；全窗不透明覆盖层复用保留作用域 `WINDOW_OCCLUSION_FREEZE_SCOPE_ID`（`u64::MAX`），与后台休眠标签页互不干扰；
  - 在 `content_transition.rs` 与 `lib.rs` 中提供 `ViewBuilder::content_transition_host` / `tab_content_host` / `navigation_content_host` / `navigation_scaffold_with_transition` 以及 `skeleton_preset` / `skeleton_box` / `spinner` / `loading_overlay` 快捷 API；
  - 将活跃内容切换宿主、标签页、导航视图、骨架屏与加载环统一纳入 `AppRuntime::advance_with_clock` 推进闭环，并在 `ViewBuilder` 结束后把本帧转为就绪的 `ready_scroll_keys` 自动提交至 `ScrollPersistenceManager::mark_content_ready`。
- **`unbound-ui`（外部应用 Facade 层）**：在 `unbound_ui::navigation` 中重导出上述内容切换宿主、挂载策略与加载门控公共类型，并同步升级 `NavigationShell` 接入方向推导与 `MotionPolicy`。
- **`apps/showcase`（狗粮验证层）**：顶层外壳导航接入方向自适应内容切换宿主与 `MountPolicy` 保活；`TabView`、`NavigationView`、`Skeleton`、`ProgressRing` 演示页同步提供全参数交互演示。

### 2. 双轨转场、裁剪与安全降级契约

- **`DualSlide`**：退场旧页与入场新页在宿主容器内以绝对定位叠放，旧页沿入场反方向微移并以 `MotionToken::OverlayExit` 快速淡出，新页按推导方向滑入；宿主外层强制开启 `NodeFlags::CLIP` 防止越界溢出，退场页作用域在动画收敛前免于 `WidgetStateStore` 回收。
- **`SingleEnter` 与自动降级**：重型视图可通过 `ContentPageSpec::with_transition_mode(TransitionMode::SingleEnter)` 显式单页入场；当退场页 `renderable == false`、尚未挂载或在动画中途变为不可渲染时，`PageTransitionState` 自动清除退场槽位并无感降级为 `SingleEnter`，守住帧预算。
- **`CrossFade`**：新旧页原地交叉淡入淡出（零空间位移），适用于纯淡变切换与加载态到真实内容的衔接。
- **方向自适应推导**：
  - `NavigationViewPaneDisplayMode::Top` 与水平 `TabsDesc` 映射至 `NavigationAxis::Horizontal`（索引增 → `SlideFromRight`，索引减 → `SlideFromLeft`）；
  - `Left` / `LeftCompact` / `LeftMinimal` 与垂直标签栏映射至 `NavigationAxis::Vertical`（索引增 → `SlideFromBottom`，索引减 → `SlideFromTop`）；
  - 首次呈现、跨层级跳转或 `Settings` 页脚项统一使用 `NavigationTransitionInfo::Entrance`。

### 3. `ScopedFreeze` 与 `MountPolicy` 保活契约

- **`MountPolicy::Eager`**：首屏即挂载，非激活时零尺寸隐藏保留状态，适合极轻量表单。
- **`MountPolicy::LazyKeepAlive { max_cached: Option<usize> }`（默认）**：首次激活才挂载；切离（且退场动画结束后）调用 `WidgetStateStore::freeze_scope(scope_id)` 冻结该页子树内全部节点键，**不触发 `LifecycleEvent::Unmounted`**，且休眠页跳过视图构建、布局与绘制；超出 `max_cached` 时按 LRU 顺序调用 `release_scope` 淘汰最久未用页。
- **`MountPolicy::LazyUnmount`**：首次激活才挂载；切离且退场动画结束后立即释放作用域状态并派发 `LifecycleEvent::Unmounted`。

### 4. 通用 `SkeletonPreset`、`Spinner` 回退与 `LoadingGateState`

- **100% 框架通用预设（零宿主业务概念）**：`List`、`CardGrid`、`SettingsCards`（默认 69px 卡片高度 + 3px 间距，对齐 Win11 设置卡片几何）、`DetailSplit`、`TextBlock` 与 `Custom(Vec<SkeletonBlockSpec>)`；所有块严格裁剪在容器边界内。
- **解析矢量默认回退**：未指定骨架预设时自动回退为居中 `SpinnerDesc`，基于 `primitive::arc_stroke` 恒定发射 2 个 `PrimType::Arc` 图元，严格遵守无点阵拼线门禁（`scripts/check_no_dot_stamping.py`）。
- **防闪烁时间窗**：`LoadingGateState` 默认延迟显现 `delay_ms = 250`（支持 `0ms` 立即显现）+ 最短停留 `min_visible_ms = 200`：
  - 延迟窗内数据就绪直接回到 `Ready`，永不显现占位符；
  - 占位符显现后即使提前就绪也受 `min_visible_ms` 保护，避免瞬闪；
  - 满最短停留后进入 `Revealing`（消费 `MotionToken::PageEntrance` 或 `OverlayEnter`），`content_ready()` 立即返回 `true`，直至收敛到 `Ready`。
- **无障碍语义收敛**：单个装饰骨架块 `a11y` 恒为 `None`；外围 `LoadingPlaceholder` 统一发射单一 `Role::Status` + `Live::Polite`（加载期附带 `busy` 值与标签），避免向读屏器暴露大量无意义装饰矩形。

### 5. 与既有 ADR 的协同关系

- **ADR-0037（动效令牌与 `MotionPolicy`）**：全链路消费 `MotionToken` / `DurationToken` / `EasingToken` 与 `MotionPolicy`；当 `reduced_motion == true` 时，页面转场、导航/标签弹簧与加载揭示全部 0ms 瞬切，骨架扫光与加载环停止连续帧并降级为静态占位。
- **ADR-0057（工作区壳层）**：`WorkspaceWindowShell` 与多标签页内容区可直接组合 `ContentTransitionHostDesc` 与单页 `renderable` 标志，无缝兼容冷启动后台页延迟水合。
- **ADR-0062（状态持久化）**：`ContentPageSpec::with_scroll_persist_key` 与 `LoadingGateState::content_ready()` 联动，加载期间持久化滚动恢复票据保持挂起、导出快照不被归零；仅当内容就绪后由运行时自动触发 `ScrollPersistenceManager::mark_content_ready`。框架层保持零磁盘 I/O。

## 不变量与验证

1. **裁剪与退场防回收不变量**：`content_transition_host` 外层节点恒带 `NodeFlags::CLIP`，`DualSlide` 过渡期退场页免于回收且不触发 `LifecycleEvent::Unmounted`。
2. **静止零功耗不变量**：转场、导航/标签弹簧、骨架与加载门控收敛或隐藏后停止请求连续帧，`AppRuntime::tick` 返回 `DirtyFlags::NONE`，驱动 `FramePacer` 回落休眠（0% CPU/GPU）。
3. **跨层回归测试**：由 `crates/unbound-widgets/tests/integration/tab_nav_loading_contract.rs` 与 `crates/unbound-app/tests/integration/content_transition_host.rs` 覆盖，并严格遵守单二进制集成测试布局门禁（`scripts/check_integration_test_layout.py`）。

## 淘汰方案与权衡

- **纯单页入场**：无法呈现旧页反方向滑出的真实翻页感。
- **强制全量双页同框**：重型 GPU 视图双树并发渲染会击穿帧预算。
- **仅布尔懒挂载而不泛化 `WidgetStateStore`**：切离即被帧末回收，无法提供开箱即用的 Keep-Alive 状态保活。
- **将内容闭包侵入塞入 `TabsDesc` / `NavigationViewDesc`**：破坏 `unbound-widgets` 纯控件分层，且无法复用到垂直标签栏、分段切换器与自定义导航壳层。
