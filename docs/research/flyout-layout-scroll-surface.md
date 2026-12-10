# `unbound-ui` 浮层通道、布局测量管线、`ScrollableArea` 与 `SurfaceChrome` 性能约束调研报告

> 调研日期：2026-12-10  
> 关联工单：`unbound-ui/unbound-ui#1094`  
> 调研依据：主干源码（`/home/spark/workspace/unbound-ui`，`main`）与最新表面材质分支（`/tmp/wayfinder-worktrees/uui-int-1086`，`feat/appearance-parity-1086`，commit `41b5253` / `16e8c2c`）一手源码及 ADR-0056、ADR-0060、ADR-0062、ADR-0069、ADR-0071、ADR-0085。

## 1. 核心结论与架构决策摘要

1. **浮层与布局测量管线（为何目前必须预传固定 `Rect` 及零闪烁解法）**：
   - 现有 `ViewBuilder::overlay_layer`（`crates/unbound-app/src/lib.rs:8187–8254`）在 `view()` 阶段即把 `OverlayEntry.bounds` 写入 `OverlayManager` 命中栈与浮层根节点的 `RawNodeDesc::absolute().bounds(...)`，导致无法先由 Taffy 测量任意声明式子树再做锚点翻转与视口钳制；`ViewBuilder::popover` 还会回退读取上一帧 `mounted_widgets` 缓存的锚点矩形，存在 1 帧滞后。
   - **最优单帧零闪烁路径**：无需引入 ADR-0071 `on_after_layout` 的全量二次 `view()`；只需让浮层根节点在 Taffy 中以 `Position::Absolute` + `width/height: Auto` + `[min_size, max_size]`（上限预钳至安全视口）参与首趟求解，然后在 `AppRuntime::layout_pending` 的 **Taffy 求解结束（`mod.rs:188`）之后、图元发射循环（`mod.rs:211`）之前** 插入「锚定浮层落位阶段」：用本帧最新锚点矩形与实测固有尺寸调用 `place_adaptive_popup`；未触发压缩时仅平移子树（零二次 Taffy），仅在可用空间小于固有尺寸时对浮层独立子树调用一次 `layout.solve_subtree_with_measurer`（$O(\text{overlay\_nodes})$），并同步回写 `OverlayEntry.bounds` 与后移 `sync_native_popups()`。
2. **`ScrollableArea` 在动态高度、固定头尾、贴右侧滚动条与大列表虚拟化下的约束**：
   - `ScrollableArea::scrollbar_host_rect`（`crates/unbound-widgets/src/scroll.rs:342, 1088–1100`）已原生支持「纵向限定在固定 Header/Footer 之间的 body 视口，横向贴齐 `Flyout` 外框最右侧」；但声明式 `ScrollScopeBegin`（`crates/unbound-app/src/layout_pending/scopes.rs:84`）目前硬编码 `scrollbar_host_rect = rect`，需透传外框矩形或令滚动视口横向零内边距。
   - `FixedRowVirtualWindow::register_popup_ephemeral_scroll`（`overlay.rs:1022`）与 `SearchBox`（`search_box.rs:2035`）硬编码 `ZBand::POPUP_BASE + 100`，在多层 `Flyout` 叠开（`LAYER_STRIDE = 1000`）或 `Modal` 内弹层时会发生滚动条被浮层底板遮挡，统一 `Flyout` 必须动态继承 `overlay_z`。
   - 声明式 `scroll_view` 依赖 Taffy 测量全部子节点（$O(N)$），仅适合中小规模富内容浮层；大列表/高频过滤必须走 `FixedRowVirtualWindow`（$O(1)$ 可见切片）并在发射前本地钳制/重置 `scroll_y`，否则 `finalize_scroll_areas_and_overlays` 的 `clamp_to` 会触发额外一帧 `force_rebuild`（`scopes.rs:198–200, 222–225`）。瞬态 `Flyout` 须显式声明 `ScrollPersistence::Ephemeral`（ADR-0062），关闭时自动归零回收、零快照污染。
3. **`SurfaceChrome` 与多 `Flyout` 同开时的 GPU 模糊 Pass 成本与合批/降级护栏**：
   - `SurfaceChrome`（ADR-0085 + `feat/appearance-parity-1086`）已统一三类角色与四档风格，`backdrop.frag` 已修复透明 DWM Mica/Tabbed 穿透区亚克力黑底；`Select` 弹层已通过 `WidgetSpec::SurfaceChrome` 在发射期按 Taffy 实测矩形提交底板与背板请求。
   - **实证 GPU 瓶颈**：GPU 管线按去重升序 `split_z` 切分主场景，硬上限 `MAX_BACKDROP_TIERS = 4`（最多 $K+1 \le 5$ 趟 UI 几何渲染 Pass）；但 `record_backdrop_for_tier`（`crates/unbound-gpu/src/backdrop_blur.rs:1008–1034`）当前对**每个** `BackdropRequest` 独立跑一遍**全屏** Dual-Kawase 金字塔（最多 10 次全屏 Compute Dispatch），即使同层共享同一 `split_z` 与相同 `radius` 也不复用模糊输出！
   - **三层护栏分工**：`unbound-gpu` 在单 `tier_z` 内按 `(levels, offset)` 复用全屏模糊金字塔（把 $O(M \cdot 2L)$ 降至 $O(2L)$，零视觉损耗）；`unbound-app` 对屏幕不重叠的同级 `Flyout` 合并 `split_z`（把 $K$ 段收敛至 1 段）；`SurfaceChrome::with_override` 对超 4 层嵌套、原生越界子窗或低功耗/高刷动画场景降级为 `Translucent`/`Solid`。

---

## 2. 浮层通道与布局测量管线（问题 a）

### 2.1 现有实现审计：为何必须预传固定 `Rect`？

`unbound-ui` 当前存在两条浮层通道，均要求在进入布局或发射前已知最终 `Rect`：

| 浮层通道 | 关键源码位置 | 固定 `Rect` 强依赖根因 | 附带约束/隐患 |
| :--- | :--- | :--- | :--- |
| **声明式 `ViewBuilder::overlay_layer`** | `crates/unbound-app/src/lib.rs:8187–8254`<br>`crates/unbound-widgets/src/overlay.rs:1118–1189` | 1. `OverlayEntry` 在 `view()` 阶段强制携带 `bounds: Rect` 并立即注册进 `OverlayManager::open_declared`（`lib.rs:8208`），供 `OverlayStack::close_outside` / `close_outside_cascade`（`overlay.rs:1337–1380`）判定外部轻关闭与 `sync_native_popups()`（`lib.rs:17547, 19306–19320`）判定是否越出主窗；<br>2. 浮层根节点直接构造为 `RawNodeDesc::container().column().absolute().bounds(x, y, w.max(1.0), h.max(1.0)).portal_root()`（`lib.rs:8224–8234`），把节点尺寸锁死为固定像素。 | `ViewBuilder::popover`（`lib.rs:8378–8419`）与 `tooltip_with`（`lib.rs:8426–8460`）在 `view()` 内读取 `self.widget_rect(effective_anchor)`（来自**上一帧** `mounted_widgets`）后调用 `desc.rect()`，首帧或锚点位移帧存在 1 帧滞后。 |
| **图元级 `WidgetOutput::overlays` (`OverlaySurface`)** | `crates/unbound-widgets/src/lib.rs:1828–1857, 3340–3430`<br>`docs/adr/0060-unified-overlay-surface-channel-and-z-band-invariants.md` | `OverlaySurface` 在 `layout_pending` 发射阶段产出，由 `SceneCollector` 统一完成 Z 域分配（`ZBand`）、裁剪逃逸、屏幕空间投影、门户命中层抬升与 `BackdropRequest.z` 同步；但它接收的是控件已计算好的 `bounds: Rect` 与绝对坐标图元，不经过 Taffy 子树布局。 | 仅适合固定行高或手工汇总尺寸的复合控件（如 `Combobox`、`SearchBox`、`AddressBar`），无法承载含自动换行文本、Flex/Grid 混排的任意声明式子组件树。 |

此外，几何放置算法 `place_anchored_popup`（`crates/unbound-widgets/src/overlay.rs:142–218`）与 `place_adaptive_popup`（`overlay.rs:230–260`）均是纯函数，输入签名要求调用方先提供精确的 `popup_size` / `natural_size` 与 `anchor: Rect`，本身不介入布局求解。

### 2.2 底层布局引擎（`unbound-layout` / `unbound-app`）的已有能力

一手源码审计表明，底层引擎**已经具备**实现固有尺寸测量的全部核心原语，无需重写布局器：

1. **Taffy 原生 `Auto` + `[min, max]` 映射**：`crates/unbound-layout/src/lib.rs:182–211` 的 `style_for` 已将 `DimUnit::Auto` 映射为 `Dimension::auto()`，并将 `min_width` / `min_height`、`max_width` / `max_height` 完整映射至 `taffy::Style::{min_size, max_size}`。
2. **动态换行文本测量回调**：`LayoutEngine::solve_with_measurer`（`crates/unbound-layout/src/lib.rs:675–749`）与 `LayoutEngine::solve_subtree_with_measurer`（`crates/unbound-layout/src/lib.rs:929–1003`）在 `AppRuntime::layout_pending`（`crates/unbound-app/src/layout_pending/mod.rs:107–188`）中已接入两步管线：
   - 第 1 步：`measure_pending_widgets`（`mod.rs:107`）预测量全部声明式待布局控件的固有尺寸并写入 `NodeData::measure`；
   - 第 2 步：`solve_with_measurer` / `solve_boundaries_with_measurer`（`mod.rs:133, 167`）透传 `TextEngine::wrap` 闭包，根据 Taffy 提供的 `known_width` / `available.width` 实时返回自动换行文本高度。
3. **独立子树隔离求解**：`solve_subtree_with_measurer`（`unbound-layout/src/lib.rs:929–1003`）会在独立临时 `TaffyTree` 中仅重算指定边界子树，不污染持久化主树缓存，成本严格为 $O(\text{subtree\_nodes})$。
4. **ADR-0071 有界布局后收敛的边界**：`AppRuntime::frame()`（`crates/unbound-app/src/lib.rs:17575–17591`）在首次 `view() + layout_pending()` 后调用 `Application::on_after_layout`，若返回非空 `DirtyFlags` 则同帧最多重跑 1 次完整 `view() + layout_pending()`。但该机制会重跑整个应用的 `view()` 与全部控件发射，适合应用侧虚拟网格/分栏同步，**不宜作为每个 `Flyout` 常规自适应测量的默认热路径**。

### 2.3 单帧、零闪烁内容固有尺寸测量推荐方案

为避免双趟 `view()` 抖动与 1 帧锚点滞后，建议在 `unbound-app` 帧管线的 **Taffy 求解结束（`layout_pending/mod.rs:188`）与图元发射循环（`layout_pending/mod.rs:211`）之间** 增加「锚定浮层落位阶段」：

1. **声明阶段（`ViewBuilder::overlay_layer` 扩展锚定自适应描述）**：
   - 允许 `Flyout` 根节点以 `Position::Absolute`、`width`/`height = Auto`（或显式像素）、`min_size = [min_w, min_h]`、`max_size = [min(max_w, safe_w), min(max_h, safe_h)]` 挂载到 `world.root()`，不再在 `view()` 强写最终 `bounds`。
2. **首趟 Taffy 求解（`layout_pending/mod.rs:115–188`）**：
   - Taffy 在同一趟求解中同步算出：主树中 `anchor_node` 的**本帧最新矩形** `anchor_rect`，以及 `overlay_node` 在 `[min, max]` 与安全视口约束下的**真实固有内容尺寸** `measured_size`（含自动换行文本高度）。
3. **发射前锚定落位与按需子树收敛（插入于 `mod.rs:191` 之后、`mod.rs:208` 之前）**：
   - 以 `(anchor_rect, measured_size, min_size, viewport, placement, margin)` 调用 `place_adaptive_popup`（`overlay.rs:230–260`），得到翻转与安全区钳制后的 `placed.rect`。
   - **快路径（无尺寸压缩，占绝大多数场景）**：当 `placed.rect.size == measured_size`（首选侧或翻转侧可完整容纳内容）时，仅需将 `overlay_node` 及其后代节点的 `world_rect` / `rect` 原地平移 `delta = placed.rect.origin - current_origin`，**0 次二次 Taffy 求解**。
   - **压缩路径（可用高度/宽度小于固有尺寸）**：当锚点上下两侧均放不下完整高度（例如长列表需要收缩 body 高度以激活内部 `ScrollableArea`）时，仅将 `overlay_node` 的 `desc` 覆写为 `Px(placed.rect.width())` × `Px(placed.rect.height())` 并调用一次 **`layout.solve_subtree_with_measurer(world, overlay_node, viewport, ...)`**（`unbound-layout/src/lib.rs:929`），随后平移原点至 `placed.rect.origin`。全程不重跑 `view()`、不重排主界面、不重复发射图元。
4. **状态同步收口**：
   - 落位完成后立即回写 `OverlayManager` 中对应条目的 `entry.bounds = placed.rect`，保证下一事件到达时的 `close_outside` 轻关闭命中区精确一致；
   - 将 `self.sync_native_popups()`（当前位于 `crates/unbound-app/src/lib.rs:17547`，早于 `layout_pending`）移至 `layout_pending()` 之后，使越界原生弹出窗检测直接使用本帧实测落位后的 `entry.bounds`。

---

## 3. `ScrollableArea` 性能、布局与持久化约束（问题 b）

### 3.1 固定 Header/Footer 与贴最右侧滚动条轨道

- **已有原生支持**：`ScrollableArea`（`crates/unbound-widgets/src/scroll.rs:314–343`，ADR-0056）定义了两个关键几何字段：
  - `viewport: Rect`：仅覆盖固定 Header 与 Footer 之间的纯可滚动主体视口；
  - `scrollbar_host_rect: Option<Rect>`（`scroll.rs:342, 496–498`）：在 `ScrollViewDesc::scrollbar_desc`（`scroll.rs:1088–1100`）中，垂直轴下保留 `self.rect.origin.y` 与 `self.rect.size.y`（轨道不侵入固定头尾），同时将右缘延伸至 `host.max().x`（轨道紧贴 `Flyout` 外框最右侧，不受主体水平 padding 影响）。`Combobox`（`combobox.rs:729`）、`SearchBox`（`search_box.rs:2033`）与 `FixedRowVirtualWindow::register_popup_ephemeral_scroll`（`overlay.rs:1020`）均采用此机制。
- **声明式路径缺口**：`AppRuntime::emit_scroll_scope_begin`（`crates/unbound-app/src/layout_pending/scopes.rs:84`）当前硬编码 `.with_scrollbar_host_rect(rect)`，即只能贴紧 `scroll_view` 自身边界。若统一 `Flyout` 在 `scroll_view` 外侧加了水平 padding，会导致滚动条向内缩进。解决方式二选一：
  1. 约定 `Flyout` 的 body 滚动容器水平 `padding = 0`（将水平内边距施加于滚动内容子节点），使 `rect.max().x == flyout_rect.max().x`；
  2. 为 `ScrollScopeBegin` / `ViewBuilder::scroll_view` 增加可选 `scrollbar_host_rect`（或从外层 `Flyout` 上下文自动继承）。

### 3.2 多层浮层叠加下的 `z` 与 `layer` 陷阱（实证隐患）

- **硬编码 `POPUP_BASE + 100` 遮挡风险**：`FixedRowVirtualWindow::register_popup_ephemeral_scroll`（`crates/unbound-widgets/src/overlay.rs:1022`）与 `SearchBox`（`crates/unbound-widgets/src/search_box.rs:2035`）均硬编码：
  ```rust
  .with_layer(unbound_input::PORTAL_LAYER)
  .with_z(unbound_abi::ZBand::POPUP_BASE + 100)
  ```
  而在 `ViewBuilder::overlay_layer_z`（`crates/unbound-app/src/lib.rs:8113, 8127–8130`）中，多个打开的 `Popover`/`Menu` 按 `LAYER_STRIDE = 1000` 递增（第 1 层 `2000`，第 2 层 `3000`，`Modal` 内弹层 `>= 50000`）。若第 2 层 `Flyout` 复用硬编码 `2100`，其叠加滚动条会被自身 `z = 3000` 的背景底板完全遮挡！
- **正确做法**：声明式 `emit_scroll_scope_begin`（`crates/unbound-app/src/layout_pending/scopes.rs:40, 57–61, 85`）已动态按 `entry.z_base.saturating_add(740)` 与 `if z_base >= PORTAL_Z_BASE { PORTAL_LAYER } else { SCROLL_LAYER }` 派生层级。统一 `Flyout` 的滚动区（含虚拟列表路径）必须传入当前分配的 `overlay_z`，绝不能硬编码 `ZBand::POPUP_BASE + 100`。

### 3.3 动态高度、大列表虚拟化与高频过滤性能特征

| 场景 | 适用路径 | 复杂度与实测边界 | 关键约束与注意事项 |
| :--- | :--- | :--- | :--- |
| **中小规模富内容 `Flyout`**（菜单、表单、设置浮板、`< ~100` 项） | 声明式 `ViewBuilder::scroll_view`（`scopes.rs:18–156`） | 节点数与 Taffy 布局为 $O(N)$（`content_size` 直接取自 `content_node.world_rect.size`，`scopes.rs:33–37`） | 内容高度动态变化时由 Taffy 自动更新 `content_size`，无需手算行高；严禁用于千级以上列表。 |
| **大列表 / 高频过滤 `Flyout`**（地址栏联想、快捷键搜索、命令面板） | `FixedRowVirtualWindow`（`overlay.rs:918–1050`）或同类视口切片虚拟化 | 仅发射 `visible_slots = ceil(viewport_h / row_h) + 1` 行（$O(1)$ 图元与热区上界；`console_and_codeblock.rs` 已验证 50,000 行 `< 2000` 图元） | 需单行固定高度（或前缀和二分索引）；配合 `push_viewport_clip` / `apply_viewport_clip`（`overlay.rs:1027–1050`）将列表严格裁剪在 Header/Footer 之间。 |

- **高频过滤触发额外重建帧的陷阱**：`finalize_scroll_areas_and_overlays`（`crates/unbound-app/src/layout_pending/scopes.rs:198–200, 222–225`）在帧末对每个 `ScrollableArea` 执行 `st.clamp_to(&desc)`；一旦 `clamp_to` 发生修正（例如过滤使列表从 3000px 骤缩到 120px 而 `scroll_y` 停留在 1500px），运行时会置 `self.force_rebuild = true; self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT)` 强制追加一帧重排重绘。
  - **规避措施**：虚拟化列表必须在切片前先做本地 `scroll_y.clamp(0.0, max_scroll)`（如 `FixedRowVirtualWindow::new` 在 `overlay.rs:944–948` 与 `SearchBox` 在 `search_box.rs:2039–2041` 的实现），且在搜索词/过滤条件变更的 `reduce()` 阶段直接重置 `scroll_y = 0.0`（或通过 `ctx.scroll_to` 归零），消除空白闪烁帧与多余的 `force_rebuild` 帧。

### 3.4 `ScrollPersistence` 契约要求（ADR-0062）

- **编译期强约束**：`ScrollableArea::{vertical, horizontal, both}`（`crates/unbound-widgets/src/scroll.rs:348–422`）均无默认持久化参数，强制显式传入 `ScrollPersistence::Ephemeral` 或 `ScrollPersistence::Persist(PersistKey)`。
- **瞬态 `Flyout` 默认契约**：常规弹出菜单、搜索联想、操作浮板**必须声明为 `ScrollPersistence::Ephemeral`**。浮层关闭不再声明后，`finalize_scroll_areas_and_overlays`（`scopes.rs:236–246`）会自动结束拖拽、把 `ScrollState` 归零并从 `managed_scroll_area_persistence` 移除，不进入 `PersistedUiStateSnapshot`（严格零磁盘 I/O、零内存残留）。
- **可钉选/跨会话记忆特例**：仅当某类可钉选面板显式需要跨重启恢复滚动偏移时，才通过稳定语义键声明 `ScrollPersistence::Persist(PersistKey)`；隐藏期间 `scopes.rs:247–253` 会调用 `store.retain_key(stale_id)` 保留偏移，冷启动异步加载由 `ScrollPersistenceManager` + `ScrollRestoreTicket`（默认 3s 超时、用户主动滚动立即作废票据）保障不因首帧 `content_size == 0` 被归零。

---

## 4. `SurfaceChrome`、`BackdropRequest` 与 `split_z` GPU 性能约束（问题 c）

### 4.1 ADR-0085 与 `feat/appearance-parity-1086` 最新接口

基于 `/tmp/wayfinder-worktrees/uui-int-1086`（commit `41b5253` / `16e8c2c`）源码审计：

1. **声明式表面原语与解析边界**：`SurfaceChrome`（`crates/unbound-widgets/src/surface_chrome.rs:41–62`）统一承载 `role: SurfaceRole`（`Card` / `Panel` / `Overlay`）、`rect`、`corner_radii`、`elevation_shadow`、`z` 与可选 `surface_override: Option<SurfaceOverride>`。运行时每帧将 `SurfaceContext`（`theme`、`style: SurfaceStyle`、只读 OS `system_transparency_enabled`，`surface_chrome.rs:20–27`）同步至 `SceneCollector`；声明式容器通过 `WidgetSpec::SurfaceChrome` 在 `emit_surface_chrome`（`crates/unbound-app/src/layout_pending/surfaces.rs:488–506`）中回填 Taffy 实测 `ctx.rect` 与 `entry.z_base` 后统一解析。
2. **四档风格与角色模糊矩阵**（`crates/unbound-theme/src/surface.rs:140–230`）：
   - `Acrylic` + `Overlay`：启用 `AcrylicPreset::Transient` 实时亚克力模糊请求 + `FLYOUT_STROKE` 1px 描边 + 海拔阴影；
   - `Acrylic` + `Panel`：启用 `AcrylicPreset::Pane` 模糊请求；
   - `Acrylic` + `Card`：**零模糊 Pass**（半透明透底薄纱，commit `16e8c2c` 已移除 `top_highlight_token`，仅产 1 个图元）；
   - `Solid` / `Translucent` / `Flat`，以及 `HighContrast` 或 `system_transparency_enabled == false`：**全角色零 `BackdropRequest`**，无损回退至纯色/薄纱底板。
3. **最新亚克力黑底修复与 `Select` 范式（commit `16e8c2c`）**：
   - `crates/unbound-gpu/shaders/backdrop.frag:104–136` 引入预乘 Alpha 感知反预乘（`bg_cov = clamp(texel.a, 0.0, 1.0)`）与连续有效 Alpha（`translucent_alpha = clamp(tint_op + lum_op * 0.25, 0.58, 0.84)`、`effective_alpha = mix(translucent_alpha, 1.0, bg_cov) * alpha`），解决浮层叠在透明 DWM Mica/Tabbed 穿透区时混入 `(0,0,0,0)` 清屏底导致发黑的问题；
   - `crates/unbound-app/src/lib.rs:11355–11367` 已将 `Select` 弹出层迁入 `WidgetSpec::SurfaceChrome(SurfaceChrome::overlay(Rect::ZERO, popup_z_u16))`，并插入在子选项 `pending` 之前，作为统一 `Flyout` 接入 `SurfaceChrome` 的直接参考范式。

### 4.2 多 `Flyout` 同开时的 `split_z` 分段与 Dual-Kawase GPU 成本实证

追踪 `SurfaceChrome::resolve`（`surface_chrome.rs:244–251`）→ `scene_upload.rs:73`（`split_z: b.z`）→ `crates/unbound-gpu/src/frame.rs:2005–2084` → `crates/unbound-gpu/src/backdrop_blur.rs:118–135, 984–1036, 1115–1298` 的完整 GPU 录制链：

1. **多段后景切分机制（`frame.rs:2005–2073`）**：
   - `backdrop_overlay_split_tiers`（`backdrop_blur.rs:118–135`）收集本帧全部 `split_z > 0`，去重升序排列并硬截断至 **`MAX_BACKDROP_TIERS = 4`**（`backdrop_blur.rs:19`）。
   - 对 $K \in [1, 4]$ 个分段，渲染器执行 **$K + 1$ 趟完整的 UI 剔除 + 排序 + 间接绘制 Pass**（`record_cull_sort_indirect` + `begin_rendering` + `record_graphics` + `end_rendering`），每段之间插入 `record_pass_reuse_barrier`。
   - 超出 4 段时，末段（第 4 段）传入 `include_above_tier = true`（`backdrop_blur.rs:1011–1012`），将所有 `split_z >= tiers[3]` 的请求合并至第 4 段统一合成（守住场景切分上限，但第 5 层及更高浮层不再模糊第 4 层浮层自身，而是透采第 4 层之下的场景）。
2. **关键 GPU 成本放大点：同段内未共享全屏模糊金字塔（`backdrop_blur.rs:1008–1034, 1115–1298`）**：
   - `record_backdrop_for_tier` 当前对每个匹配的 `BackdropRequest` **逐一调用 `record_one_backdrop`**：
     ```rust
     for request in backdrops {
         if matches {
             self.record_one_backdrop(...)?;
         }
     }
     ```
   - 每次 `record_one_backdrop` 都会对**全屏渲染目标**（256px 桶对齐 `R16G16B16A16_SFLOAT` 离屏池，`backdrop_blur.rs:28, 1166–1200`）执行一整轮 Dual-Kawase 降采样（`levels` 次 Compute Dispatch）+ 升采样（`levels` 次 Compute Dispatch，其中 `levels <= MAX_BACKDROP_BLUR_LEVELS = 5`，即单请求最多 **10 次全屏 Compute Dispatch**），再做 1 次 `composite_backdrop` 图形绘制与 `COLOR_ATTACHMENT_OPTIMAL <-> SHADER_READ_ONLY_OPTIMAL` 屏障。
   - **量化影响**：若同帧打开 $M$ 个 `Acrylic` `Flyout`（分布在 $K$ 个 `split_z` 层级）：
     - UI 几何 Pass 数 = $K + 1$（上限 5）；
     - **全屏 Dual-Kawase 金字塔次数 = $M$（而非 $K$）**，总全屏 Compute Dispatch 达 $2 \cdot L \cdot M$（在 4K 高 DPI / $L = 4..5$ 下，4 个浮层即高达 32–40 次全屏 FP16 Compute Dispatch + 对应显存带宽读写）。即使 3 个无重叠浮层共享同一 `split_z` 和相同 `radius`，目前仍重复跑 3 遍全屏模糊。

### 4.3 合批与降级护栏的分层落点建议

建议在三个层次分别建立正交护栏，按收益与侵入性排序：

1. **第一层（`unbound-gpu`，最高 ROI、零视觉差异）—— 同 `tier_z` 全屏模糊金字塔复用**：
   - 在 `record_backdrop_for_tier`（`crates/unbound-gpu/src/backdrop_blur.rs:984–1036`）中，同一 `tier_z` 内所有匹配的 `BackdropRequest` 采样的都是**同一张未修改的 `color_image` 快照**（前提是同层各浮层矩形不相互依赖）。
   - 将 `record_one_backdrop` 拆分为「按 `(levels, offset)` 唯一键执行 1 次全屏 Dual-Kawase 金字塔产出 `full_view`」+「遍历该组所有 `BackdropRequest` 各自执行轻量的裁剪区 `composite_backdrop` Draw Call」。
   - 效果：同层多个 `AcrylicPreset::Transient` 浮层的全屏模糊 Compute Dispatch 从 $O(M \cdot 2L)$ 降至 $O(2L)$，且无需新增着色器或改变视觉输出。
2. **第二层（`unbound-app`，降低场景切分 Pass 数 $K$）—— 非重叠同级浮层 `split_z` 合并**：
   - `ViewBuilder::overlay_layer_z`（`crates/unbound-app/src/lib.rs:8127–8130`）当前按 `stack_idx * 1000` 为每个浮层无条件分配不同 Z 值，导致并列打开但屏幕 AABB 互不相交的浮层也被拆成多个 `split_z` 分段。
   - 对无父子嵌套关系且屏幕包围盒不相交的同级 `Flyout`，可共享同一 `split_z` 分段（仅当存在视觉重叠或 `parent_overlay` 嵌套时递增 `split_z`），与第一层复用叠加后，多同级浮层可收敛至 **1 段场景切分 + 1 轮全屏模糊**。
3. **第三层（`unbound-widgets` / `SurfaceChrome`，确定性策略降级）**：
   - `SurfaceContext` 已统一托管 OS `system_transparency_enabled` 与 `ThemeKind::HighContrast` 的无损 `Solid` 回退（ADR-0085）。
   - 在统一 `Flyout` 控件层，针对以下三类边界场景通过 `SurfaceChrome::with_override(SurfaceOverride::Style(SurfaceStyle::Translucent | SurfaceStyle::Solid))` 主动关闭模糊 Pass：
     1. 超过 `MAX_BACKDROP_TIERS`（第 5 层及以上）的极端深层嵌套浮层（避免触发多余全屏模糊却无法正确采样第 4 层内容）；
     2. 越出主窗边界切入原生弹出子窗的浮层（ADR-0069 明确要求回退 `ACRYLIC_FALLBACK`）；
     3. 高频拖拽/动画缩放过渡帧（可选低功耗策略开关）。

---

## 5. 一手源码与 ADR 索引

- `docs/adr/0056-unified-scrollable-area-infrastructure.md`
- `docs/adr/0060-unified-overlay-surface-channel-and-z-band-invariants.md`
- `docs/adr/0062-scrollable-area-persistence-and-deferred-hydration.md`
- `docs/adr/0069-in-app-acrylic-material-and-multi-tier-backdrop-split.md`
- `docs/adr/0071-bounded-post-layout-convergence-and-compressed-asset-readiness.md`
- `docs/adr/0085-global-surface-material-system.md`（`feat/appearance-parity-1086`）
- `crates/unbound-app/src/lib.rs:8106–8254, 8378–8460, 11352–11367, 17433–17593, 19204–19320`
- `crates/unbound-app/src/overlay_manager.rs:16–250`
- `crates/unbound-app/src/layout_pending/mod.rs:71–230`
- `crates/unbound-app/src/layout_pending/scopes.rs:18–280`
- `crates/unbound-app/src/layout_pending/surfaces.rs:488–507`
- `crates/unbound-layout/src/lib.rs:182–355, 675–749, 929–1003`
- `crates/unbound-widgets/src/lib.rs:1828–1910, 3340–3430`
- `crates/unbound-widgets/src/overlay.rs:142–260, 913–1050, 1110–1380`
- `crates/unbound-widgets/src/scroll.rs:281–500, 1073–1144`
- `crates/unbound-widgets/src/search_box.rs:1995–2050`
- `crates/unbound-widgets/src/surface_chrome.rs:18–280`（`feat/appearance-parity-1086`）
- `crates/unbound-theme/src/surface.rs:140–230`（`feat/appearance-parity-1086`）
- `crates/unbound-gpu/src/backdrop_blur.rs:18–173, 984–1036, 1115–1298`
- `crates/unbound-gpu/src/frame.rs:2002–2100`
- `crates/unbound-gpu/shaders/backdrop.frag:100–136`（`feat/appearance-parity-1086`）
