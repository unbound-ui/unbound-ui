# 外部架构调研报告：浏览器 Top Layer 与主流 UI 框架的分层叠层架构

- **关联决策工单**：`unbound-ui/unbound-ui#2235`（父地图 `#2234`，阻塞 `#2237`）
- **调研日期**：2026-12-18
- **背景指针**：`/home/spark/.cache/autopilot/layer-system-20261218/scout-report.md`
- **调研方法**：严格对照一手规范（W3C / WHATWG / Apple / Android / Microsoft / Chromium / Flutter / Avalonia / GPUI / egui / Slint / Floating UI / Radix Primitives）与 `unbound-ui` / `dunting` 实证缺陷，提炼可直接落地的二维分层架构、交互仲裁契约与 GPU `SortKey` 映射方案。

---

## 一、浏览器 HTML Top Layer + CSS Stacking Context 规范深度拆解

### 1.1 CSS Stacking Context 的树状原子隔离模型

根据 W3C *CSS Positioned Layout Module Level 4* 与 MDN *Stacking context* 规范：
- **局部命名空间隔离**：创建 Stacking Context 的元素（根元素、`position` 非 `static` 且 `z-index` 非 `auto`、`fixed`/`sticky`、`opacity < 1`、`transform`/`filter`/`mix-blend-mode`、`isolation: isolate`、以及 Top Layer 元素及其 `::backdrop`）构成一棵独立的层叠子树。
- **版本号式词典序**：父上下文中的 `z-index: 4` 子树内部哪怕设置 `z-index: 999999`（等价于 `4.999999`），也**绝对无法**越过同级 `z-index: 5` 的元素（`5.0`）。这种「原子包络」从根源上防止了跨模块的全局 Z 军备竞赛。

### 1.2 W3C Top Layer 与 `::backdrop` 规范

根据 W3C *CSS Positioned Layout Module Level 4* §3 *Top Layer*（2025-10-07 Working Draft）：
- **文档级有序集合**：每个 `Document` 维护一个独立于常规 DOM 流的有序集合 **Top Layer**。进入 Top Layer 的元素（如全屏元素、模态 `<dialog>`、打开的 `popover`）在布局和绘制上被视为文档根元素的兄弟节点，作为原子单元绘制，**不受祖先 `overflow: hidden`、`opacity`、`clip-path` 或 `mask` 裁剪**。
- **独立根层叠上下文**：每个 Top Layer 元素及其对应的 `::backdrop` 伪元素各自创建新的 Stacking Context，其父层叠上下文直接指向根层叠上下文（Root Stacking Context）。
- **`::backdrop` 绑定绘制**：`::backdrop` 默认应用 UA 样式 `position: fixed; inset: 0;`，作为独立条目自动插入到其宿主元素在 Top Layer 中的**紧下方**，无需应用层手动计算幕布 Z 值。

### 1.3 `<dialog.showModal()>` 与 Popover API（`auto | manual | hint`）

根据 WHATWG *HTML Living Standard*（§6.3 *Inert subtrees*、§6.12 *The popover attribute*）、MDN *Using the Popover API* 与 Chrome *Modern Web Guidance*：
- **模态 `<dialog.showModal()>`**：
  - 进入 Top Layer 并生成 `::backdrop`；自动将文档中除该 `<dialog>` 扁平树（flat tree）后代之外的所有节点标记为 **blocked by a modal dialog（等价 `inert`）**，同时建立键盘焦点陷阱与 `Esc` 关闭（`closedby="any"` 可声明式开启点击幕布轻关闭）。
  - 规范明确禁止对带有 `popover` 属性的元素调用 `showModal()`（二者状态互斥），但允许 `<dialog popover="auto">` 组合非模态对话框语义与轻关闭机制。
- **三态 Popover 栈模型**：
  1. `popover="auto"`（默认）：**互斥单栈 + 轻关闭 + `Esc` 退栈**。打开新的非后代 `auto` popover 会自动关闭其他 `auto` popover 以及所有 `hint` popover。通过 `popovertarget` 声明或 `showPopover({ source })` 建立父子溯源链后，子 popover 入栈；点击某层只关闭其**之后**的子层，保留祖先层。
  2. `popover="manual"`：**完全独立**。不参与轻关闭、不响应 `Esc`、允许多个同时存在，适合 Toast、常驻浮层或自定义控制条。
  3. `popover="hint"`：**独立于 `auto` 的轻量提示栈**（适用于 hover/focus 触发的 Tooltip / HoverPreview）。打开 `hint` **不会**关闭已打开的 `auto` 菜单；但打开 `auto` 会关闭所有 `hint`。若在 `auto` 内打开 `hint`，该 `hint` 会并入 `auto` 栈；若在 `hint` 内打开 `auto`，该 `auto` 会被降级为 `hint`。

### 1.4 HTML Top Layer 的三大经典痛点（对 `unbound-ui` 的直接警示）

WHATWG HTML 仓库长期悬而未决的议题暴露了「扁平单栈 Top Layer」的结构性缺陷：
1. **模态 `inert` 误杀上层非模态浮层（`whatwg/html#9936`、`#10811`、`#11195`）**：
   - 当 `<dialog>` 以 `showModal()` 打开后，任何非该 `<dialog>` DOM 扁平树后代的 Top Layer 元素（例如挂载在 `<body>` 末尾的 `popover="manual"` Toast 通知，或由 Portal 渲染的全局菜单/Combobox），**即使视觉上绘制在 `<dialog>` 之上，依然被规范判为 `inert` 而无法点击关闭按钮**。
   - 社区共识方向（`#10811`）：模态框应在 Top Layer 栈中建立一道「阻断屏障（block）」——**屏障之下全部 `inert`，屏障之上自动豁免 `inert`**（并配合无障碍树归属），而不是仅靠 DOM 祖先关系裁决。
2. **扁平 FIFO 栈缺少宏观层级（Tier/Band），导致常驻顶层元素被后开模态框盖住（`whatwg/html#10370`）**：
   - Top Layer 纯按「打开时间先后（FIFO）」堆叠，没有任何语义分层。全局 Toast、加载条或悬浮播放器一旦先于 `<dialog>` 打开，就会被后开的模态框压在下方，应用层被迫通过「关闭再重新打开（re-insert）」的 hack 抢回顶层。
3. **跨层嵌套死锁（`whatwg/html#9998`，已在 `#10116` 修复）**：
   - 早期规范中，在 `popover` 内打开模态 `<dialog>` 会导致 `popover` 被隐藏并使整个页面进入 `inert` 死锁。根因在于轻关闭栈与模态栈未做父子生命周期解耦。

---

## 二、主流原生与现代 GUI 框架分层叠层架构对比

### 2.1 macOS AppKit（`NSWindow.Level` + Child Windows）

根据 Apple Developer Documentation（`NSWindow.Level`、`NSWindow.addChildWindow(_:ordered:)`）：
- **宏观离散带（`NSWindow.Level`）**：通过语义化层级常量划分宏观大带，典型序为 `.normal < .floating < .modalPanel < .popUpMenu < .statusBar < .screenSaver`（底层映射至 `CGWindowLevelForKey` 离散整数区间）。
- **父子窗口绑定（`addChildWindow(_:ordered:)`）**：子窗口显式挂载到宿主父窗口，使用 `.above` / `.below` 维护相对序。父窗口移动、隐藏或改变层级时，子窗口作为附庸整体跟随，天然避免「普通窗口的弹出面板跑到更高层级窗口前面」的错位。

### 2.2 Android WindowManagerService（`LayoutParams.type` + `WindowToken` + Input Flags）

根据 Android Framework（`WindowManager.LayoutParams`、`WindowManagerService`）：
- **三段式宏观 `type` 区间**：
  - 应用窗口（`FIRST_APPLICATION_WINDOW = 1` .. `99`，如 `TYPE_APPLICATION`）；
  - 子窗口（`FIRST_SUB_WINDOW = 1000` .. `1999`，如 `PopupWindow` 默认使用的 `TYPE_APPLICATION_PANEL`，二级菜单使用的 `TYPE_APPLICATION_SUB_PANEL`）；
  - 系统窗口（`FIRST_SYSTEM_WINDOW = 2000` .. `2999`，如 `TYPE_TOAST`、`TYPE_APPLICATION_OVERLAY`、`TYPE_STATUS_BAR`）。
- **`WindowToken` 宿主作用域归属**：子窗口必须携带父窗口的 `WindowToken`，WMS 将相同 `WindowToken` 的子窗口编组在宿主窗口的相对层叠范围内。因此 **Activity A 的 `TYPE_APPLICATION_PANEL` 永远压不过位于 A 之上的 Dialog B，而 Dialog B 的 `TYPE_APPLICATION_PANEL` 自动盖在 Dialog B 之上**。
- **正交输入策略位**：`FLAG_NOT_TOUCH_MODAL`（窗内自处理、窗外透传给下层，用于非模态浮岛/菜单）与 `FLAG_NOT_FOCUSABLE`（不抢占键盘焦点，按键透传给下层焦点窗口，用于 Tooltip/Toast/悬浮控条），将「视觉层级」与「焦点/点击阻断」彻底解耦。

### 2.3 Chromium Views / Aura（`ZOrderLevel` × `sublevel` + `parent`）

根据 Chromium 源码（`ui/views/widget/widget.h`、`docs/ui/views/overview.md`）：
- **显式二维排序键**：`Widget::InitParams` 同时定义跨应用的宏观 `ui::ZOrderLevel`（`kNormal` / `kFloatingWindow` / `kFloatingUIElement` / `kSecuritySurface`）与仅在应用内生效的 `int sublevel`（同 `z_order` 内严格按 `sublevel` 堆叠，由 `SublevelManager` 维护）。
- **父子生命与堆叠契约**：设置 `parent` 后，子 Widget 严格遵守四条不变量：① 随父关闭；② 随父隐藏；③ 始终堆叠在父 Widget 之上；④ 初始边界受父约束。无 `parent` 的全局窗口通过 `context`（Aura `RootWindow`）决定落入的容器层。

### 2.4 WinUI 3 / WPF / Avalonia（`XamlRoot` / `PopupRoot` / `OverlayLayer` / `AdornerLayer`）

根据 Microsoft Learn（*Popup control*、`LightDismissOverlayMode`、`ShouldConstrainToRootBounds`）与 Avalonia Docs（*Visual and logical trees*、`OverlayLayer`、`AdornerLayer`）：
- **WinUI 3**：
  - 每个窗口/岛屿拥有独立的 `XamlRoot` 及托管所有弹层的 `PopupRoot`。无父元素的 `Popup` 必须显式绑定 `XamlRoot` 才能打开。
  - **视觉遮罩与轻关闭解耦**：`IsLightDismissEnabled` 控制外部点击自动关闭，而 `LightDismissOverlayMode`（`Auto | On | Off`）独立控制外部区域是否变暗。
  - `ShouldConstrainToRootBounds = false` 允许弹层突破窗内 `PopupRoot` 成为独立 OS 顶层窗口（适用于越界右键菜单与拖拽代理）。
- **Avalonia**：
  - 在单个窗口的可视树内清晰切分出三层：**常规内容 < `AdornerLayer`（附着于特定控件的装饰层，位于弹窗之下）< `OverlayLayer`（窗内弹层/对话框宿主）< 独立 OS `PopupRoot`**，从架构上杜绝了「页面局部装饰物抢占全局弹层 Z 空间」的问题。

### 2.5 Flutter（`Overlay` + `OverlayPortal` + `ModalBarrier` + `FocusScope`）

根据 Flutter API Docs（`Overlay`、`OverlayPortal`、`ModalBarrier`、`ModalRoute`）：
- **路由栈即层叠栈**：`Navigator` 内置 `Overlay`，每次压入 `ModalRoute` 时会成对插入 `[ModalBarrier, PageContent]`，并为每个路由建立独立的 `FocusScope`（天然实现多级模态焦点陷阱与返回键退栈）。
- **`OverlayPortal` 解耦逻辑归属与绘制提升**：组件写在逻辑树的任意位置（保留 `InheritedWidget`、`Theme`、宿主 `FocusScope` 与生命周期），调用 `OverlayPortalController.show()` 后将其视觉渲染提升到最近的 `Overlay`（或 `OverlayPortal.targetsRootOverlay` 指向根 `Overlay`）。同一 `OverlayEntry` 下多个 `OverlayPortal` 按 `show()` 调用顺序绘制。
- **嵌套 `Overlay` 天然隔离**：模态对话框内部拥有独立 `Overlay` 或位于 `ModalBarrier` 之上，其内部弹出的下拉菜单自然盖过当前模态框且不穿透到底层。

### 2.6 Zed GPUI / egui / Slint / Radix UI / Floating UI

- **Zed GPUI**（`docs.rs/gpui`、`examples/anchor.rs`）：采用 `deferred(anchored()...)` 机制，允许组件在声明式 Rust 树中原地编写（保持状态与事件作用域），在绘制与命中测试阶段延后至帧末并按 `priority` 排序；配合 `layer_shell` / `popup` 处理原生系统弹层。
- **egui**（`egui::layers::Order`）：定义 5 个严格单调的宏观枚举带：`Background < Middle（可拖动窗口）< Foreground（菜单/弹层）< Tooltip（强制不可交互 `allow_interaction() == false`）< Debug（始终最顶）`，同一带内再按 `LayerId` 的点击激活序排序。
- **Slint**（`PopupWindow`）：提供显式 `close-policy`（`close-on-click` / `close-on-click-outside` / `no-auto-close`），让控制器与弹出面板的关闭边界由声明式策略而非脆弱的几何猜测决定。
- **Floating UI & Radix Primitives**（`useDismiss`、`FloatingTree`、`FloatingFocusManager`、`Dialog`）：
  - **锚点豁免轻关闭**：Floating UI 的 `useDismiss` 默认**同时豁免 `floating` 面板本身与其 `reference`（锚点触发器）元素**，点击触发器或关联控制条不会误触 `outsidePress` 导致闪关再重开。
  - **嵌套树仲裁**：通过 `FloatingTree` + `FloatingNode` 追踪父子弹层逻辑树，点击子弹层（哪怕通过 `FloatingPortal` 渲染在 `document.body` 末尾）不会触发父弹层的外部点击关闭。
  - **焦点与渲染解耦**：`FloatingPortal` 管绘制提升，`FloatingFocusManager(modal={true|false})` 独立管焦点陷阱与外部 `inert`。

---

## 三、横向架构对比矩阵

| 框架 / 规范 | 宏观大层级（Tier/Band） | 层内局部隔离 / 宿主归属 | 模态内弹出菜单如何盖过模态框 | 锚点豁免轻关闭与 `Esc` 仲裁 | GPU / 视觉分层启示 |
| --- | --- | --- | --- | --- | --- |
| **HTML Top Layer + CSS** | 无（单层扁平 FIFO 栈）+ CSS 局部 Stacking Context | Top Layer 元素自带根级 Stacking Context；`::backdrop` 自动紧贴宿主下方 | 必须成为 `<dialog>` 扁平树后代且晚于 `<dialog>` 打开（否则被 `inert` 阻断：`#9936/#10811`） | `auto` 栈按 `popovertarget`/`source` 级联；`hint` 独立栈不打断 `auto`；`manual` 完全豁免 | **反面教材**：无宏观 Band 导致 Toast 被新 Modal 盖住（`#10370`）；无屏障式 `inert` 导致上层浮层不可点 |
| **macOS AppKit** | 离散 `NSWindow.Level`（`.normal` / `.floating` / `.modalPanel` / `.popUpMenu` / `.statusBar`） | `addChildWindow(_:ordered:)` 相对父窗绑定 | 子窗挂载至 Modal 面板并设 `.above`，或提升至 `.popUpMenu` 级 | 系统事件按窗口层级与 `becomesKeyOnlyIfNeeded` 分发 | 宏观带 + 父子附庸绑定 |
| **Android WMS** | 三段 `type`：`App(1..99)` / `Sub(1000..1999)` / `System(2000..2999)` | `WindowToken` 将子窗绑定至所属宿主窗口组 | `Dialog` 拥有独立 `WindowToken`，其子 `PopupWindow` 绑定该 Token 紧贴其上 | `FLAG_NOT_TOUCH_MODAL` + `FLAG_NOT_FOCUSABLE` 正交解耦点击透传与焦点 | 宿主 Token 编组天然解决跨层不串味 |
| **Chromium Views/Aura** | `ui::ZOrderLevel`（`kNormal` / `kFloatingWindow` / `kFloatingUIElement` / `kSecuritySurface`） | `int sublevel` + `parent` 严格父子契约 | 子 Widget 指定 `parent = modal_widget`，由 `SublevelManager` 保证高于父且低于更高 Z 级 | `FocusManager` 按 Widget 树隔离；Bubble 指定 `anchor_view` 避免误关 | **最佳实践**：显式 `(ZOrderLevel, sublevel)` 二维元组 |
| **WinUI 3 / Avalonia** | Avalonia：`Content < AdornerLayer < OverlayLayer < PopupRoot`；WinUI：`XamlRoot` + `PopupRoot` | `XamlRoot` 隔离多窗/多岛；`PopupRoot` 统一托管 | 后开 Popup 在 `PopupRoot` 栈顶；模态 `ContentDialog` 置于其下或独立层 | WinUI 分离 `IsLightDismissEnabled` 与 `LightDismissOverlayMode` | 明确区分「控件附着装饰（Adorner）」与「窗口覆盖层（Overlay）」 |
| **Flutter** | `Overlay` 线性栈 + `ModalRoute` 路由栈 | `OverlayPortal` 保持逻辑树归属 + 渲染提升到最近/根 `Overlay` | 模态路由在 `Overlay` 压入 `[ModalBarrier, Dialog]`，其内 `OverlayPortal` 渲染于其上 | 每层 `ModalRoute` 独立 `FocusScope` + `ModalBarrier(dismissible)` | 逻辑归属与渲染提升分离，天然支持多级嵌套模态 |
| **GPUI / egui / Floating UI** | egui 5 带：`Background < Middle < Foreground < Tooltip < Debug`；GPUI `deferred(priority)` | Floating UI `FloatingTree` 维护逻辑父子关系 | `FloatingTree` + `FloatingPortal` 统一挂载顺序与事件冒泡豁免 | `useDismiss` 默认豁免 `floating + reference`（锚点）及 `FloatingTree` 后代 | `Tooltip` 强制不可交互；`Debug` 独占最高保留带 |

---

## 四、面向 `unbound-ui` 的直接可落地架构模式与反模式

对照 `scout-report.md` 实证暴露的 4 处底层结构性矛盾（`WindowContentOverlay` 与 `FloatingChrome` 同带混装导致 `1_020 > 1_000` 倒挂、Hub 与 `OverlayStack` 双轨割裂、绝对 Z 魔数侵占、锚点点击误触轻关闭），提炼以下 4 项核心落地架构：

### 4.1 二维分层模型：`宏观大层级（Tier） × 层内作用域与局部序（Scope × Slot × LocalZ）`

将 `unbound-ui` 现有平铺 5 段 `ZBand` 升级为**严格单调的 8 级宏观 `Tier` + 层内原子 Stacking Context**：

```
Tier 0: Flow                 — 常规文档流与页面内普通布局
Tier 1: PageFloatingChrome   — 隶属当前页面的悬浮工具岛/小地图/画布 HUD（随页面裁剪或隐藏）
Tier 2: ImmersiveStage       — 沉浸全窗内容舞台（原 WindowContentOverlay，统一纳入 OverlayStack，不再走孤立 Hub！）
Tier 3: GlobalIsland         — 全局常驻浮岛（如后台音频播放小岛、全局画中画控制条）
Tier 4: TransientPopup       — 归属于 Flow / PageChrome / ImmersiveStage / GlobalIsland 的瞬态弹层（Popover / Menu / QuickPeek）
Tier 5: ModalStack           — 多级模态栈（每个 Modal 实例独占一个 `scope_instance`，内含 Backdrop < Body < ModalChildPopup/Menu）
Tier 6: TopMost              — 跨模态系统级顶层反馈：低子带 Toast / HoverPreview，中子带 DragGhost（窗内回退），高子带 Tooltip（强制不可交互）
Tier 7: DevTools             — Inspector / 3D 爆炸图 / 调试叠加层（独占保留）
```

**关键收益**：
- `ImmersiveStage (Tier 2)` 与 `GlobalIsland (Tier 3)` 物理隔离，彻底根除 `dunting` 中「沉浸预览幕布（`1_020`）压死后台音频小岛（`1_000`）」的必然倒挂与 3D 爆炸图穿模。
- 废除 `window_content_overlay_slot` 绕过 `OverlayStack` 的 Hub 双轨制：`ImmersiveStage` 统一入栈，其内部标题栏、悬浮播控、鸟瞰卡、旋转徽标、信息面板全部使用**相对 `local_z`（`0..4095`）与 `intra_slot`**，彻底消灭 `3_000 / 4_000 / 5_000 / 30_000` 绝对 Z 魔数。

### 4.2 瞬态浮层归属与「模态内弹层自动抬升」机制

采用 **Android `WindowToken` + Flutter `OverlayPortal` + Chromium `SublevelManager`** 混合模式，解决「普通内容弹出菜单不能盖过模态框，但模态框内弹出的菜单/Popover 必须盖过该模态框」：
1. **显式 `OwnerScope` 绑定**：每个瞬态弹层（`Popover` / `Menu` / `Tooltip`）在打开时记录其 `owner_scope: (owner_tier, owner_scope_instance)`（缺省由锚点节点所在的有效层级自动推导）。
2. **作用域内槽位提升（Scope-Bound Promotion）**：
   - 若 `owner_tier < ModalStack`：弹层落入 `Tier 4 (TransientPopup)`（当存在模态框时自然被 `Tier 5 (ModalStack)` 压在下方并被 `ModalBarrier` 拦截，无法盖过模态框）。
   - 若 `owner_tier == ModalStack`（位于第 `k` 级模态框内）：弹层**不进入 `Tier 4`**，而是直接分配在 `(Tier 5, scope_instance = k, intra_slot = OwnedPopup/OwnedMenu)`！它严格高于第 `k` 级模态框本体（`intra_slot = Body`），同时严格低于第 `k+1` 级嵌套模态框的幕布（`scope_instance = k+1, intra_slot = Backdrop`）。
3. **屏障式 `inert` 与命中裁决（规避 HTML Top Layer `#9936/#10811` 陷阱）**：
   - 顶层模态框 `(Tier 5, scope_instance = top_k)` 在其 `Backdrop` 槽位建立一道屏障。
   - **命中与焦点规则**：所有严格低于该屏障的层（`order < modal_backdrop_order`）一律 `inert`（阻断点击、滚轮、键盘焦点与 A11y）；所有高于该屏障的层（同级模态框的 `Body`、`OwnedPopup`，以及 `Tier 6` 中显式声明 `interactive_above_modal` 的 `Toast` 关闭按钮）**自动豁免 `inert`**。
4. **拖拽幽灵与 Toast 纠偏**：
   - 窗内 `DragGhost` 回退层归入 `Tier 6 (TopMost)` 独立子槽位（高于 `ModalStack`、低于 `Tooltip`），禁止硬编码 `POPUP_BASE + 160` 导致拖过模态框或高栈菜单时被遮挡。
   - `Tooltip` 沿用 egui 原则强制 `non_interactive`（不拦截指针与焦点），避免悬停提示干扰点击或打断 `auto` 弹层栈（对应 HTML `popover="hint"` 语义）。

### 4.3 锚点宿主豁免轻关闭、三态栈与 `Esc` 统一退栈

结合 **Floating UI `useDismiss` + HTML `auto/manual/hint` + Slint `close-policy`**：
1. **锚点与宿主子树豁免**：`OverlayEntry` 增加 `dismiss_exempt_nodes: SmallVec<[NodeKey; 2]>`（默认自动包含 `anchor_node`）及逻辑父子链 `parent_overlay`。`handle_pointer_down_cascade` 判定外部点击时，若命中点落在「本弹层子树 ∪ 后代弹层子树 ∪ `dismiss_exempt_nodes` 子树」内，则**不视为外部点击**。这直接根治 `dunting` 图 1 中「点击底部音频小岛滑块导致上方播放队列抽屉立即被轻关闭」的缺陷。
2. **轻关闭策略显式化**：将 `Popover` 策略拆分为 `Auto`（互斥单栈 + 外部点击/`Esc` 退栈）、`Hint`（独立轻量栈，打开不关 `Auto`，对应 `HoverPreview`/`Tooltip`）、`Manual`（不响应外部点击与 `Esc`，如常驻浮岛与 `Toast`）。
3. **单轨 `Esc` 退栈**：取消 Hub 优先于 `OverlayStack` 的双轨硬编码；所有带 `escape_closes()` 的层（`Modal`、`Auto Popover/Menu`、`ImmersiveStage`）按有效 `(Tier, scope_instance, intra_slot)` 从高到低严格单调退栈，确保先关模态框内的下拉菜单 → 再关模态框 → 再关全局浮岛抽屉 → 最后退沉浸预览舞台。

### 4.4 映射到固定位宽 64-bit GPU `SortKey` 与 3D 爆炸图

`unbound-gpu` 现有 64-bit `SortKey` 位布局为（`crates/unbound-gpu/src/sort.rs:13-64`）：
`layer[63:56] (8b) | barrier[55:40] (16b) | variant[39:36] (4b) | z[35:8] (28b) | sub[7:0] (8b)`

其 `z` 字段拥有完整的 **28 bit（0 .. 268,435,455）**，远超当前仅用到 `0..65_535`（16 bit）的扁平区间。可直接将二维分层模型无损、单调地按字典序位打包进 28-bit `z`：

| 位段（28-bit `z` 内） | 位宽 | 范围 | 语义 |
| --- | --- | --- | --- |
| `tier` | 4 bit (`[27:24]`) | `0..=15` | 宏观大层级（`0=Flow`, `1=PageChrome`, `2=ImmersiveStage`, `3=GlobalIsland`, `4=TransientPopup`, `5=ModalStack`, `6=TopMost`, `7=DevTools`，预留 `8..15`） |
| `scope_instance` | 8 bit (`[23:16]`) | `0..=255` | 同大层级内的单调实例号（如第 `k` 级 Modal、第 `i` 个浮岛/弹层栈帧），提供原子 Stacking Context 隔离 |
| `intra_slot` | 4 bit (`[15:12]`) | `0..=15` | 作用域内功能子槽位（`0=Backdrop/Scrim`, `1=Body/Stage`, `2..7=LocalOverlay/Chrome`, `8..11=OwnedPopup/Menu`, `12..13=OwnedHover/Drag`, `14=OwnedTooltip`, `15=Reserved`） |
| `local_z` | 12 bit (`[11:0]`) | `0..=4095` | 作用域内局部相对 Z（完全替代绝对 Z 魔数，越界编译期/debug 断言拦截） |

**全管线单一事实源（Single Source of Truth）**：
- **GPU 绘制（Paint）**：直接写入 `SortKey.z`，OneSweep 基数排序零额外开销。
- **命中测试（Hit-Test）**：`HitRegion::rank` 复用同一打包 `PackedZ`，天然保证「所见即所点」，杜绝绘制与命中脱节。
- **DevTools 3D 爆炸图（`exploded_view.rs`）**：将 `RawLayerTag::sort_key` 升级为 `(tier, scope_instance, intra_slot, tree_depth)`，`compact_exploded_layers` 在 `tier` 边界插入大间隙（`+2`）、在 `scope_instance` 边界插入中间隙（`+1`）。3D 爆炸图将清晰呈现 `Flow → ImmersiveStage → GlobalIsland → Modal[0] (+ OwnedPopup) → TopMost` 的物理分层，彻底消除穿模与倒挂。

### 4.5 反模式清单（Anti-Patterns to Ban）

1. **反模式 1：将全窗沉浸舞台与全局常驻浮岛混装在同一 ZBand**（导致 `z_base` 竞争与点击吞噬）。
2. **反模式 2：双轨浮层注册（Hub 旁路 `OverlayStack`）**（导致 `Esc` 退栈错乱、模态屏蔽盲区、Z 跨度不可感知）。
3. **反模式 3：在业务视图内硬编码跨带绝对 Z 魔数（如 `3_000 / 30_000 / POPUP_BASE + 160`）**（破坏 Stacking Context 原子性并侵占自动分配空间）。
4. **反模式 4：纯靠几何矩形判定轻关闭，忽略 `anchor` 宿主与逻辑子弹出树**（导致点击控制条误关自身抽屉）。
5. **反模式 5：照搬 HTML 扁平 Top Layer 仅按 DOM 祖先判定 `inert`**（导致模态框打开时上方全局 Toast / 调试器无法交互）。

---

## 五、一手参考来源

1. W3C, *CSS Positioned Layout Module Level 4 — §3 Top Layer & §3.2 `::backdrop`*, https://www.w3.org/TR/css-position-4/
2. WHATWG, *HTML Living Standard — §6.3 Inert subtrees & §6.12 The popover attribute*, https://html.spec.whatwg.org/
3. WHATWG HTML Issues (Top Layer + Modal `inert` & Stack Management):
   - `#9936` *A popover on top of a modal dialog should be interactable*: https://github.com/whatwg/html/issues/9936
   - `#10811` *Should non-modal top layer elements that come after modal dialogs also escape inertness?*: https://github.com/whatwg/html/issues/10811
   - `#10370` *Top Layer Stack Management*: https://github.com/whatwg/html/issues/10370
   - `#9998` *Opening a dialog as modal, nested inside a popover*: https://github.com/whatwg/html/issues/9998
4. MDN Web Docs, *Stacking context*: https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Positioned_layout/Stacking_context
5. MDN Web Docs, *Using the Popover API*: https://developer.mozilla.org/en-US/docs/Web/API/Popover_API/Using
6. web.dev & Chrome for Developers, *Popover and dialog* & *Modern Web Guidance (HTML)*: https://web.dev/learn/css/popover-and-dialog , https://developer.chrome.com/docs/modern-web-guidance/guides/html/html
7. Apple Developer Documentation, *`NSWindow.Level`* & *`NSWindow.addChildWindow(_:ordered:)`*: https://developer.apple.com/documentation/appkit/nswindow/addchildwindow(_:ordered:) , https://developer.apple.com/documentation/appkit/nswindow/level-swift.struct/modalpanel
8. Chromium Source, *`ui/views/widget/widget.h`* (`ui::ZOrderLevel`, `sublevel`, `parent`) & *Views Overview*: https://chromium.googlesource.com/chromium/src/+/HEAD/ui/views/widget/widget.h , https://chromium.googlesource.com/chromium/src/+/master/docs/ui/views/overview.md
9. Microsoft Learn, *WinUI 3 Popup control*, *`LightDismissOverlayMode`*, *`ShouldConstrainToRootBounds`*: https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/dialogs-and-flyouts/popup , https://learn.microsoft.com/en-us/uwp/api/windows.ui.xaml.controls.lightdismissoverlaymode?view=winrt-28000
10. Avalonia Docs, *Visual and logical trees (`AdornerLayer` / `OverlayLayer` / `PopupRoot`)*: https://docs.avaloniaui.net/docs/fundamentals/visual-and-logical-trees
11. Flutter API Docs, *`Overlay`*, *`OverlayPortal`*, *`ModalBarrier`*: https://api.flutter.dev/flutter/widgets/Overlay-class.html , https://api.flutter.dev/flutter/widgets/OverlayPortal-class.html , https://api.flutter.dev/flutter/widgets/ModalBarrier-class.html
12. Zed GPUI (`docs.rs/gpui`, `examples/anchor.rs`): https://docs.rs/gpui , https://github.com/zed-industries/gpui/blob/main/crates/gpui/examples/anchor.rs
13. egui Docs, *`egui::layers::Order`*: https://docs.rs/egui/latest/egui/layers/enum.Order.html
14. Slint Docs, *`PopupWindow` (`close-policy`)*: https://docs.slint.dev/latest/docs/slint/reference/window/popupwindow/
15. Floating UI & Radix Primitives, *`useDismiss`*, *`FloatingFocusManager`*, *`FloatingPortal`*, *`Dialog`*: https://floating-ui.com/docs/usedismiss , https://floating-ui.com/docs/floatingfocusmanager , https://www.radix-ui.com/primitives/docs/components/dialog
