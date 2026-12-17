# ADR 0129：集合布局过渡（FLIP + 只读 Ghost）与声明式对称可折叠面板托管架构

**Status**: accepted

- **关联议题**：#1825（主 Spec）、#1826（五分类动效策略）、#1827（FLIP 布局过渡引擎）、#1828（内置集合与搜索控件接入）、#1829（声明式对称可折叠面板重构与 `Drawer` 动效接入）、#1935（`TreeView` 互斥抑制）、#1982 / #1987（默认禁用非等比尺寸插值、`SettingsExpander` 首帧测量与互斥抑制）、#2086（双支柱统一列表原语、原生 Overlay-aware FLIP 通道、浮层边界抑制契约、内建应用统一接入与静态防逃逸门禁，含 #2087–#2091）
- **演进关系**：演进 `ADR-0037`（两级动效令牌与 `CollapsiblePaneAnimator`）、`ADR-0056`（帧预算）、`ADR-0057`（变换感知裁剪）、`ADR-0107`（声明式动画保活与静息零唤醒）、`ADR-0110`（`ScopedFreeze` 作用域保活）与 `ADR-0123`（五分类正交动效策略）；与 `ADR-0122` / `ADR-0125` 拖拽重排契约协同

## Context

1. **集合排序、过滤与实时搜索缺乏统一过渡**：列表、网格、表格、树形与下拉搜索结果在排序、筛选或关键词收窄时，条目位置直接瞬跳且消失项瞬间蒸發，缺少空间连续性线索。若在单个控件层各自实现动画，既无法覆盖自绘虚拟化 + `.memo` 视图，又极易在万级目录重排时触发 Taffy 重排或破坏命中测试。
2. **可折叠面板停留在命令式半边原语阶段**：
   - 旧版 `ViewBuilder::collapsible_split_pane_with(&CollapsiblePaneAnimator)` 要求应用层自行持有动画器并在每帧 `Tick` / `PointerDown` 中手写步进、脏标合并、拖拽抢占与后台标签页吸附胶水；
   - `compute_collapsible_split_geometry` 仅支持折叠 `SplitSide::First`（左/上），无法对称覆盖右侧检查器/预览栏或底部面板（`SplitSide::Second`），也不支持 `collapsed_extent > 0.0` 的紧凑图标条形态；
   - `DrawerState` 硬编码弹簧参数且未消费 `MotionPolicy`，亦未接入 `AppRuntime` 自动步进。

## Decision

### 一、两层 FLIP 集合布局过渡引擎（`MotionCategory::LayoutTransition`）

1. **`unbound-anim` 纯数据状态机层（零渲染/平台依赖）**
   - 提供 FLIP 位置/尺寸逆变换插值状态机与新进/退场曲线驱动，严格消费 `MotionPolicy`（`MotionCategory::LayoutTransition`）与 `MotionToken`，支持中途重设目标保留速度与 `snap_baseline()` 0ms 瞬切；
   - 全局关闭、`reduced_motion == true` 或 `LayoutTransition` 分类关闭时强制 0ms 瞬切。

2. **`unbound-app` 声明式边界与 `layout_pending` 局部坐标采样（Tier 1 ZeroLayout）**
   - 在 `ViewBuilder` 提供声明式容器边界 `layout_transition_scope(scope_key, config, ...)` 与稳定业务键条目标记 `layout_transition_item(item_key, ...)`；
   - 严禁使用裸 `NodeId`、虚拟滚动槽位下标或视觉序号作为 `item_key`；
   - 在 `solve_pending_layout` 之后、图元发射之前，按**容器局部坐标（自动扣除 `ScrollScope` / `VirtualViewport` 的 `scroll_offset`）**完成 `First / Last / Invert` 采样，计算 `GpuTransform` 逆变换及 `Opacity` 并注入 `SceneCollector`（自动复用 `ADR-0057` 变换感知裁剪）；`LayoutTransitionOptions::default()` 与 `LayoutTransitionConfig::new()` **默认关闭非等比尺寸插值（`enable_size_interpolation = false`）**，仅执行纯位移 Translate FLIP，彻底杜绝可展开卡片与文字在高度变化时发生 `scale_y` 拉伸变形；仅对确需变形插值的纯色块/占位容器保留 `.with_size_interpolation(true)` 显式 opt-in；
   - 后续过渡帧仅标记 `DirtyFlags::PAINT`（CPU Tier 1 ZeroLayout），绝不置位 `force_rebuild` 或触发 Taffy 重排，与 `ViewBuilder::memo` 100% 兼容。

3. **只读 Ghost 退场、视口外滑入与性能硬上限**
   - **退场（Exit）**：发射期为作用域内每个 `item_key` 记录只读图元切片快照；项消失且非抑制态时，以纯视觉只读 Ghost 快照执行退场过渡（`120ms Accelerate` + 轻缩放 `1.0 → 0.94` + `opacity 1.0 → 0.0`），播完即丢弃——零 `UiWorld` 节点残留、零 Taffy 开销、零命中测试污染、零 `WidgetStateStore` 滞留；
   - **新进与视口外滑入区分**：数据新增/过滤命中项以 `opacity 0.0 → 1.0` + 轻缩放 `0.94 → 1.0` 入场；重排导致的视口外进入项沿主轴叠加短距滑入偏移（`±28dp`）+ 淡入；
   - **性能预算**：错峰上限 `<= 30ms`（或零错峰），单容器活跃过渡条目硬上限 **`MAX_ANIMATED_ITEMS = 96`**（视口可见优先，超额项直接瞬切落位），确保复杂度 $O(V)$、满足 `ADR-0056` `< 4ms` 帧预算，收敛后严格 `DirtyFlags::NONE`（`ADR-0107`）。

4. **确定性防误触抑制契约（`LayoutTransitionConfig`）**
   - 作用域显式声明 `LayoutTransitionConfig { dataset_epoch: u64, suppressed: bool, ... }`：
     - `dataset_epoch` 变化（切换目录、翻页、切换视图模式等整批数据集替换）自动 `snap_baseline()` 0ms 瞬切；
     - `suppressed == true` 同步最新基线并跳过/中止补间（用于容器 Resize、侧栏推挤过渡期经 `is_pane_transitioning` 联动、异步尺寸回填与框选冻结等场景）；
   - 框架自动扣除滚动偏移防止滚动误触，并自动绑定 `ADR-0125` `ReorderDragSession` 与 `ADR-0122` `ReorderableList` 拖拽/落位提交帧，确保手动拖拽重排 100% 0ms 瞬切；
   - **控件自有过渡活跃期显式互斥抑制契约（Spec #1935 / #1982 #1987）**：当内置集合控件或声明式折叠卡片自身正运行原生局部过渡动画（如 `TreeView` 的活跃 `SubtreeTransition`，涵盖子树展开、折叠与 `collapsing_rows` 退场期；以及 `ViewBuilder::settings_expander` 的 `SettingsExpanderAnimState` 活跃展开/折叠过渡与最终收敛落位帧）时，分别经 `WidgetLayoutTransitionSnapshot.suppression` 或 `WidgetSpec::LayoutTransitionSuppress` 向所在 `LayoutTransitionScope` 注入显式 `ReorderSuppressionSignal`，令 `LayoutTransitionRuntime` 执行 0ms 静态基线对齐（绝不触发 `Reorder` 弹簧、绝不生成重复的退出 Ghost、绝不对展开卡及下方兄弟卡片产生 `scale_y` 拉伸或二次滞后抖动），由控件自有过渡单一拥有该段动画；同时 `ViewBuilder::settings_expander` 在首次展开且 `measured_body_height == 0.0` 时以 `0px` 裁切壳挂载 `flex_shrink = 0.0` 内容容器完成 Taffy 自然高度测量，根治首帧全展后再骤缩跳变；当自有过渡非活跃（如筛选/排序重排或 `MotionCategory::Movement` 关闭瞬切）时，FLIP 仍按本 ADR 契约正常接管。

5. **双支柱统一列表原语架构与 `virtual_list*` 签名演进（Spec #2086 / #2087）**
   - **支柱一 — 声明式统一列表原语（`unbound-app`）**：
     - 在 `ViewBuilder` 新增默认内置 FLIP 的 `list` 与 `list_with_config` 原语（配合 `ListConfig` 与 `ListLayout::{Vertical, Horizontal, Flow}`），强制入参 `scope_id`、`LayoutTransitionConfig` 与稳定业务键闭包 `item_key: impl Fn(&T) -> u64`，底层直接复用 `layout_transition_scope` 与 `layout_transition_item`，绝不另建第二套状态机；
     - 直接升级 `ViewBuilder::virtual_list`、`virtual_list_fixed`、`virtual_list_fixed_with` 签名，新增 `transition: LayoutTransitionConfig` 与 `item_key: impl FnMut(usize) -> u64` 参数以在虚拟滚动视口内原生内置 FLIP（零兼容层，同步更新全仓调用点）；
     - 保留低层 `layout_transition_scope` / `layout_transition_item` 专供异步尺寸回填瀑布流、框选冻结、分组横轮播等极端自定义舞台场景。
   - **支柱二 — 浮层下拉统一内核（`InputDropdown`）**：
     - 将 `InputDropdown` 升级为所有下拉与弹出过滤列表共享的内置 FLIP 渲染内核（经 `build_overlay_dropdown_snapshot` 基于真实布局几何构造快照），统一服务 `AddressBar`（面包屑过滤、历史记录、编辑补全三类下拉）、`Combobox`、`Select`、`Cascader`、`SearchBox` 与 `AutoComplete`，彻底删除硬编码行高与偏移猜测逻辑。

6. **原生 Overlay-aware FLIP 通道与 4 条浮层边界抑制契约（Spec #2086 / #2087 / #2088）**
   - **原生 Overlay-aware FLIP 通道**：升级 `LayoutTransitionRuntime`（`reconcile_overlay_widget_snapshot` / `apply_recorded_overlay_flip`），原生支持按 `overlay_key` 与真实 `viewport_rect` 对多波 `WidgetOutput.overlays`（例如底板行高亮与文字覆盖层）统一归组；在祖先容器存在变换且浮层表面重置变换索引的场景下正确叠加合成浮层自身 `overlay_motion` 变换与单行 FLIP 变换；Ghost 捕获与重放严格保留浮层列表 `clip_rect` 裁切边界，杜绝退场项溢出弹窗底板。
   - **浮层列表 4 条硬性边界抑制契约**：
     1. **展开首帧 0ms 静默基线**：`closed -> open` 首帧强制 0ms `snap_baseline()`，由 `overlay_motion` 独占整块弹层进场，杜绝首帧条目乱飞或双重动画；
     2. **关闭即时清场**：`open -> closed` 立即调用 `clear_scope()` 清空活跃补间与 Ghost 快照，杜绝重开闪现残影；
     3. **`dataset_epoch` 瞬切分界**：切换面包屑分段或切换下拉模式（历史 ↔ 补全 ↔ 面包屑）时变更 `dataset_epoch` 执行 0ms 瞬切，仅在同分段同模式内过滤、排序或删除单条历史时触发 FLIP 与 Ghost 退场；
     4. **稳定业务键不变量**：一律采用规范化路径、显式条目 ID 或分段与路径组合哈希，严禁循环视觉下标或易变展示文案。

7. **Tier B 孤岛清零、内建应用分层接入与静态防逃逸门禁（Spec #2086 / #2089 / #2090 / #2091）**
   - **零容忍清零 Tier B 快照孤岛**：将 `GridViewDesc`、`ItemsViewDesc`、`TableDesc`、`VirtualGridDesc`、`VirtualMasonryDesc`、`RichSuggestBoxDesc` 全部接通 `UiWidget::layout_transition_snapshot` 与运行时发射管线，同步接入 `TaskHud` 运行时 FLIP；常规静态菜单（`Menu` / `ContextMenu` / `DropDownButton` / `SplitButton`）与手动拖拽/通知堆叠保持 `overlay_motion` 独占或拖拽互斥抑制，不强套 FLIP。
   - **内建应用分层接入**：`unbound-settings`（全局搜索结果、快捷键过滤、网络镜像非拖拽期列表）迁至 `ViewBuilder::list*`；处于 `unbound-app` 依赖之下的 Direct-Rect 架构应用（`unbound-devtools` 的 Console / Elements / VRAM 过滤排序，以及 `apps/showcase` 的组件与图标检索）统一复用 ADR-0129 同一底层 FLIP 引擎 `WidgetLayoutTransition`（由宿主透传 `dt_secs` 与 `MotionPolicy` 步进），零第二套状态机、零 crate 依赖环。
   - **静态防逃逸门禁**：新增 `scripts/check_list_transition_hygiene.py`（支持 `--self-test` 正反例夹具自测，双接线至 `justfile` 与 `.github/workflows/gate.yml`），持续守卫：① 零容忍快照孤岛校验；② 17 类冻结动态/可过滤控件清单 FLIP 接线校验；③ 内建应用动态过滤/排序 UI 列表循环必须使用 `ViewBuilder::list*`、`layout_transition_scope` 或 `WidgetLayoutTransition`（豁免仅限带显式原因的 `// list-transition-hygiene-ok: <原因>`）。

### 二、声明式对称可折叠分栏 / 侧栏与 `Drawer` 运行时托管架构

1. **对称几何引擎（`compute_collapsible_split_geometry`）**
   - 接受 `CollapsibleSplitConfig { side: SplitSide, collapsed_extent: f32 }`，完整对称支持 `SplitSide::First`（左/上）与 `SplitSide::Second`（右/下）：
     - `SplitSide::First` 全收起模式（`collapsed_extent == 0.0`）：内层定宽 `target_extent` 且 `inner_axial_offset = -(target_extent - slot_extent)`，面板右/下缘紧贴分隔条滑入/滑出；
     - `SplitSide::Second`（右/下）及任意 `collapsed_extent > 0.0` 紧凑模式：内层定宽 `target_extent` 且 **`inner_axial_offset = 0.0`**，内容前缘紧贴分隔条或视口前缘零回流裁切展开；
     - `collapsed_extent > 0.0` 时在 `[collapsed_extent, target_extent]` 之间平滑插值且常驻挂载（不卸载、不降不透明度）；
     - 展开收敛至 `1.0` 时无缝交还常规 `SplitPane`，与静态布局零像素跳变；全收起收敛至 `0.0` 时延迟卸载折叠侧子树。

2. **运行时自动托管（`CollapsiblePaneRuntimeState` + `WidgetStateStore` + `AppRuntime`）**
   - `CollapsiblePaneRuntimeState` 纯内存托管于 `WidgetStateStore`（零持久化，遵循 `ADR-0048`），由 `AppRuntime` 在帧循环中按 `MotionPolicy`（`MotionCategory::Movement`）自动步进并接入 `ADR-0107` 精确收敛帧停表；
   - 与 `WidgetStateStore::ScopedFreeze` 联动：作用域进入后台冻结态时立即 `snap_to_target()` 吸附至终态并移出活跃步进表，彻底消除隐藏标签页空转；
   - 分隔条拖拽抢占内聚至 `AppRuntime` 指针按下处理：命中过渡期分隔条即刻 `preempt_to_expanded()` 吸附至 `1.0` 并无缝交接给 `SplitPaneState` 拖拽；
   - 暴露只读查询 `ViewBuilder::is_pane_transitioning(key)`（供外层集合 FLIP 抑制或延迟调度缩略图）与单次收敛回调 `CollapsiblePaneOptions::on_settled`。

3. **声明式入口与零兼容层清理**
   - 提供 `ViewBuilder::collapsible_split_pane(key, split_pane, side, open, options, first, second)` 与非分栏侧栏 `ViewBuilder::collapsible_side_pane(key, side, open, target_extent, mode: Push | Overlay, options, content)`；
   - 同步升级 `DrawerState` 消费 `MotionPolicy`（`MotionCategory::Movement`、`reduced_motion` 0ms 瞬切、倍速子步进）并提供运行时自动托管的 `ViewBuilder::drawer(key, side, size, open, build)`；
   - **零兼容层直接删除**旧命令式 `ViewBuilder::collapsible_split_pane_with`、`step_collapsible_pane_dirty` 与 `preempt_collapsible_pane_on_pointer_down`，彻底消除应用层手工动画器胶水。

## Consequences

- 内置集合/搜索控件与自绘虚拟化视图共享同一套零布局重排的 FLIP 布局过渡基础设施，受五分类 `MotionCategory::LayoutTransition` 统一治理且绝不误触滚动或手动拖拽重排。
- 任意左右/上下分栏、紧凑图标条与推挤/覆盖侧栏均可通过单行声明式调用获得完整三态过渡、拖拽抢占、后台切页吸附与静息零唤醒，不再需要应用层维护 `CollapsiblePaneAnimator` 字段或每帧步进代码。
- 全部 FLIP 基线、Ghost 图元快照与面板运行态均为纯内存瞬态，绝不污染用户持久化快照。
