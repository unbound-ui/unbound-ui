# ADR 0132：单一底板所有权与零同色叠压契约

- **Status**: accepted
- **关联议题**：#1871（主 Spec）、#1872、#1873、#1874；#1982（浅色主题 UX 收敛 Spec）、#1986
- **演进关系**：补充 `ADR-0085`（全局表面材质体系与 `SurfaceChrome`）与 `ADR-0111`（检查器真 3D 爆炸视图管线），承接 `ADR-0008` / `ADR-0024`（24 态恒定图元数 `stable_shape` 与壳层融合标签栏契约）及 `ADR-0128`（透明窗口 sRGB-Premul Resolve 与云母令牌归一）。

## Context

在桌面应用及真 3D 爆炸视图（`ADR-0111`）排查下，此前全库存在两类结构性背景层叠问题：

1. **同色冗余背景叠压**：多个标准控件（`TabView::Standard`、`TreeView::standard()`、`TreeTable`、`GenericDataTable`、`VirtualRow::standard()`、`VirtualGrid`、`VirtualMasonry`、`MultiSplit`、`ItemsView`、`PropertyGrid`、`TitleBarChrome`、`DockPane`）、纯滚动容器（`ScrollViewer` / `ScrollPresenter`）、单窗格顶层工作区外壳（`WorkspacePaneFrameWidget(depth == 0)`）以及下游业务页面容器，在父级已铺设 `Token::SURFACE` 或 `Token::WORKSPACE_SURFACE` 之上重复发射完全同色的不透明全幅背景。其直接后果是：
   - 爆炸视图暴露多层完全同色的重复平面，干扰层级诊断；
   - 单窗格顶层 `WorkspacePaneFrameWidget` 在 `Acrylic` 模式下触发常驻全屏 `AcrylicPreset::Pane` 模糊 Pass，违背 `ADR-0085` 静止页面零多余模糊原则；
   - `GenericDataTable` 外框与偶数行自嵌套双层 `Token::SURFACE`，丧失清晰斑马纹层次。
2. **融合标签栏与无背景带地址栏的色阶断层**：当下游应用移除地址栏容器背后的 `Token::CHROME_SURFACE` 整行横带以恢复顶栏通透感时，既有 `TabViewStyle::ShellChrome` 选中标签仍保留底部外凹圆角与开放底边，直接导致外凹圆角悬空与视觉断层。
3. **爆炸视图噪点与静默遮瑕**：控件为守住 `ADR-0008` / `ADR-0024` 的 24 态恒定图元数（`stable_shape`）保留了 `Token::NONE` / `opacity <= 0.001` 占位图元，爆炸视图分析此前将其计入有效图元甚至生成空层；另一方面，视觉归并（`merge_redundant_backgrounds`）会清除 `redundant_background` 标记，导致真实可见的同色叠压缺乏显式诊断告警与自动化 CI 门禁。

## Decision

### 1. 单一底板所有权（Single Surface Ownership）与零同色叠压原则

同一视口区域内，每种背景语义色仅允许由**唯一所有权节点**绘制一次；子节点要么保持透明（`Token::NONE`）透出父级底板，要么使用与父底色具有明确明度/语义阶梯的表面色（如 `Token::WORKSPACE_SURFACE`、`Token::SURFACE_RAISED`、`Token::CARD_BG`、`Token::SURFACE_SUNKEN`），禁止父子或自嵌套重复铺设同色实底。

- **A 级控件默认背景治理（#1872）**：
  - `TabView::Standard`、`TreeView::standard()`、`TreeTable`、`VirtualRow::standard()`、`VirtualGrid`、`VirtualMasonry`、`MultiSplit`、`ItemsView`、`PropertyGrid` 默认背景归零为 `Token::NONE`，**保留既有图元槽位**以 100% 守住 24 态恒定图元数与 WinUI Parity 图元索引契约；
  - `GenericDataTable` 外框填充与偶数行填充改为 `Token::NONE`（保留 1px 外描边），与奇数行 `Token::SURFACE_SUNKEN` 形成清晰斑马纹并消除自嵌套同色叠压；
  - `TitleBarChrome` 仅在当前主题 `Token::HEADER_BG` 自身非透明（`a > 0.001`，如高对比度主题）时绘制实色底板，透明 `HEADER_BG` 时直接返回 `Token::NONE`，不再回退填充 `Token::SURFACE`；非 Mica / `Solid` 模式下由硬件清屏底色（`clear_alpha = 1.0` + `Token::SURFACE`）稳定承接，确保标题栏绝不透黑；
  - `DockPane` 面板背景调整为与窗口底色区分的 `Token::SURFACE_RAISED`。
- **B 级结构外壳所有权（#1872 / #1874）**：
  - `ScrollViewer` 与 `ScrollPresenter` 默认透明无边框（`Token::NONE`），新增显式 opt-in 开关 `show_card_chrome: bool`（默认 `false`）供卡片态展示按需启用；
  - `WorkspacePaneFrameWidget` 在 `depth == 0` 且单窗格（`!is_split`）时跳过 `SurfaceChrome::panel` 全幅底板发射（零 `AcrylicPreset::Pane` 模糊），仅保留聚焦外扩选框，由内部页面独占底板；仅在多窗格分屏（`is_split == true`）或嵌套层级（`depth > 0`）时按 `NestedFrameMetrics` 绘制层级语义底板与 1px 结构边。

### 2. 融合标签栏底线默认隐藏与无底部横带独立浮起模式（#1873 / #1986）

- 在 `TabView` 的 `ShellChrome` 样式下提供显式「无底部横带」独立浮起选中标签配置（`shell_detached_chrome`），并默认隐藏 `ShellChrome` 贯通底线（`TabsDesc::shell_bottom_divider: bool = false`，涵盖附着态与 `shell_detached_chrome` 独立浮起态），避免在浅色主题无底带标题栏下出现多余 1px 灰色横线；
- 隐藏底线时，`emit_tabs_strip` 仍**保留全部 3 个图元槽位**（1 个底板 + 2 条 `PrimType::Line`）并仅将两条底线 `opacity` 置为 `0.0`，以 100% 守住 `ADR-0008` / `ADR-0024` 的 24 态恒定图元数（`stable_shape`）并自动享受本 ADR §3 的透明占位图元豁免；需要显式附着或闭合底线的下游页面可通过 `.with_shell_bottom_divider(true)` 按需开启；`TabViewStyle::Standard` 维持既有默认 1px 底线不变；
- 启用无底部横带模式后，取消底部外凹圆角并将选中标签底色切换为与窗口底色有清晰明度区分的语义表面（如 `SURFACE_RAISED` / `CARD_BG`），彻底消除去掉地址栏背景带后的色阶断层。

### 3. 透明占位图元豁免、爆炸视图诊断与跨仓防回归门禁（#1874）

- **透明占位图元豁免（Transparent Placeholder Exemption）**：在 `crates/unbound-app/src/exploded_layers.rs` 定义统一的 `is_transparent_placeholder_primitive(prim, palette)`，判定 `opacity <= 0.001` 或无渐变/无阴影/无可见描边且填充色透明（`Token::NONE`、`alpha <= 0.001` 或直接 RGBA `a == 0`）的纯占位图元；爆炸视图分析期自动跳过此类图元，不计入有效图元与图层节点，同时完整保留带可见描边的透明容器（如 `GenericDataTable` 外框）。
- **拒绝静默遮瑕**：`analyze_exploded_layers` 跨任意层（含非 `background_only` 层）检测解析后 sRGB RGBA8 完全相同的可见不透明全幅背景叠压，在 `ExplodedLayerInfo` 与 `ExplodedLayerManifestRow` 写入显式诊断字段 `same_color_overlap_warning` / `overlap_source_layer`（及清单总计数 `overlap_warning_count`）；即便启用 `merge_redundant_backgrounds` 视觉归并，仍在存活目标层保留诊断告警而非静默抹除。
- **双层自动化门禁**：
  1. 控件层（`crates/unbound-widgets/tests/integration/default_background_audit.rs`）：审计全库 A 级控件与滚动容器默认态不发射不透明 `Token::SURFACE` 且无单控件自嵌套同色实底；
  2. 帧级跨仓门禁（`unbound_app::testing::assert_frame_no_same_color_surface_overlap` 与 `check_frame_surface_overlaps`）：供上游 Showcase 回归测试与下游桌面应用（如 `dunting`）集成测试直接复用，在双主题下拦截任意大面积同色底板叠压。

## Consequences

- **正面收益**：消除单窗格多余全屏 `Pane` 模糊与双层同色过绘；爆炸视图图层树仅展示真实可见语义层并对真实叠压输出明确告警；控件 24 态恒定图元数与 Parity 契约 100% 零退化（含统一分割条原语 `SplitterBar` / `emit_splitter_bar` 在 `idle_visible = false` 空闲态以 `Token::NONE` 占位并自动享受 §3 透明占位豁免，见 Spec `#2256`）；上下游仓库共享同一套帧级防回归门禁。
- **下游协同要求**：下游应用（如 `dunting`）在升级本仓依赖后，应移除地址栏容器 `CHROME_SURFACE` 铺色、切换无横带融合标签模式、在顶层工作区容器确立唯一 `WORKSPACE_SURFACE` 所有权并接入 `assert_frame_no_same_color_surface_overlap` 作为 CI 门禁。
