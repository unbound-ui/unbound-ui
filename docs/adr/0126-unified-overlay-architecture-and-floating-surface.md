# ADR 0126：浮层类控件统一架构、非阻断 `FloatingSurface` 原语与设计治理门禁

- **Status**: accepted（注：本文表格中的旧 `ZBand` 数值边界已由 [ADR-0147](0147-seven-tier-layer-system-and-adaptive-slider.md) 的 8 档 `LayerTier` 取代，`unbound_abi::ZBand` 已于 `#2334` 物理删除。）
- **关联议题**：#1732（主 Spec）、#1733、#1734、#1735、#1736、#1737
- **演进关系**：承接并整合 `ADR-0060`（五段式 `ZBand` 硬分区与统一浮层通道）、`ADR-0062`（零框架侧磁盘 I/O）、`ADR-0069`（应用内亚克力两 Pass 合成）、`ADR-0085`（四档 `SurfaceStyle` 与 `SurfaceChrome`）、`ADR-0087`（无障碍同源投影与模态裁剪）、`ADR-0100`（`AvoidanceSession` 分层避让与 `IdleAutoHideController`）、`ADR-0106`（非流式单帧自适应高度与防溢出定位）、`ADR-0109`（浮层键盘会话、`EscapePolicy` 与 `DefaultActionPolicy`）、`ADR-0112`（后景强度与材质降级）、`ADR-0113`（焦点装饰层与 `BringIntoView`）及 `ADR-0118`（`ResizableSpec` 与四级 `UiStateScope`）；动效契约与 `ADR-0123`（`#1630` 四分类动效策略）解耦对齐。

## Context

框架虽已建成覆盖 Z 域硬分区、表面材质、自适应定位、分层避让、键盘会话与可拖拽调尺寸的浮层底层基础设施，但顶层控件、原语与设计规范体系仍存在四处断层：

1. **缺少非阻断悬浮面原语**：面向常驻或半常驻悬浮工具条、画布浮岛、播控条与常驻 HUD，应用层缺少统一的声明式原语，被迫使用非 Portal Z 序常量（`FLOATING_ACRYLIC_Z_BASE`）或裸容器拼装；若误借阻断型弹层通道，则会抑制宿主窗口与浮岛内部控件的托管 `Tooltip`，或截断底层画布与兄弟 `ScrollView` 的滚轮事件。
2. **抽屉与模态双轨并行**：左右停靠抽屉（`drawer_left` / `drawer_right`）与 `StandardModal` 停靠变体长期维护两套实现，导致材质底板（退化为 `Token::SURFACE_RAISED`）、内边距魔数与 `EscapePolicy` 退栈语义发生漂移；同时 `Toast`、`CommandPalette` 与 `Tour` 缺少对称的声明式托管宿主。
3. **存量运行态浮层控件材质旁路与历史组件错位**：`Tooltip`、`TaskHud`、`CanvasToolbar`、`TeachingTip` 尖角等控件绕开 `SurfaceChrome::overlay` 各自手写 `Token::OVERLAY_BG`、`Token::SURFACE_RAISED`、`PrimType::Shadow` 或独立 `BackdropRequest`，在切换全局 `SurfaceStyle`（`Acrylic` / `Translucent` / `Solid` / `Flat`）或高对比度时产生视觉割裂；历史展台组件 `Popup`、`Growl`、`NotificationCenter` 缺少清晰弃用边界，`Callout` 则常被误归类为浮层。
4. **规范分散且缺少静态防回退守卫**：浮层规则散落在十余篇独立 ADR 中，架构文档与术语表滞后，双设计技能仍残留早期静态 `Token::OVERLAY_BG` 写法，且缺乏零编译静态门禁阻止违规写法与遗留 Z 序常量回潮。

## Decision

### 1. 五类官方浮层分类学（Five-Category Official Overlay Taxonomy）

所有脱离常规布局流的顶层界面必须严格归入以下五类官方浮层之一，禁止裸 `.portal_root()` 手拼或魔法整数 `.z_index()`：

| 类别 | 官方组件 / 声明式入口 | `OverlayKind` | 默认 `ZBand`（硬分区） | 焦点与 `Esc` 策略 | Light-Dismiss | 抑制 Tooltip / 兄弟滚轮 | 默认 `OverlayMotionKind` |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **① 瞬态轻关闭弹层** | `Flyout`、`MenuFlyout`、`CommandBarFlyout`、`ComboBox`、`Select`、`Popover`、`Popconfirm` | `Popover` / `Menu` | `Popup`（`10_000..=49_999`） | `LightDismiss` / `EscapePolicy::Dismiss` | 是 | 是 | `PopupSlide` |
| **② 模态与停靠抽屉** | `StandardModal`、`StandardAlertDialog` / `ContentDialog`、`drawer_left` / `drawer_right` | `Modal` | `Modal`（`50_000..=59_999`） | `FocusTrapLevel::Modal` / 显式 `EscapePolicy` + `DefaultActionPolicy` | 仅可配置背景点击 | 是（裁剪背景 A11y） | `ModalScale` / `DrawerSlide` |
| **③ 常驻与半常驻悬浮面** | `ViewBuilder::floating_surface()`（`FloatingSurfaceDesc`）、`window_content_overlay()`、`CanvasToolbar` | `FloatingChrome` / `WindowOverlay` | `WindowOverlay`（`1_000..=9_999`） | 不抢焦点、不消费默认 `Esc` | 否 | **否（严格共存）** | `Fade` |
| **④ 顶层状态与反馈** | `Toast` / `ToastHost`、`ScaleOsd`、`TaskHud`、`TabHoverPreviewCard` | `Toast` / `HoverPreview` / `FloatingChrome` | `TopMost` 低段（`60_000..=61_999`；`TaskHud` 默认 `WindowOverlay`） | 不抢焦点、不消费默认 `Esc`；`HoverPreview` 保留命中热区且对外部点击级联透明 | 否 | **否（严格共存）** | `Fade` / `None` |
| **⑤ 提示与引导** | `ToolTip`、`CommandPalette`、`TeachingTip`、`Tour` | `Tooltip` / `Modal` / `Popover` | `TopMost` 高段（`ToolTip`，`62_000..=64_899`）/ `Modal`（`CommandPalette`）/ `Popup`（`TeachingTip`、`Tour`） | `ToolTip` 不抢焦且纯鼠标穿透；`CommandPalette` / `Tour` 接入 `OverlayManager` 焦点与 `Esc` 退栈 | 按子类 | `ToolTip` 否；其余是 | `Fade` / `ModalScale` / `PopupSlide` |

### 2. 非阻断 `FloatingSurface` 原语与 `FloatingChrome` 机制

- **显式非阻断语义分化**：在 `unbound_widgets::overlay::OverlayKind` 新增 `FloatingChrome`，并提供 `OverlayKind::is_non_blocking()`（覆盖 `FloatingChrome`、`WindowOverlay`、`Tooltip`、`Toast`）、`blocks_tooltips()` 与 `blocks_sibling_wheel()`（均严格等于 `!is_non_blocking()`）。
- **运行时仲裁升级**：`OverlayManager` 新增 `has_blocking_overlay`、`has_non_blocking_floating_chrome`、`is_non_blocking_overlay`、`has_wheel_blocking_overlay` 与 `has_tooltip_blocking_overlay`，确保常驻/半常驻悬浮面激活时：
  1. 绝不抑制宿主窗口控件或悬浮面内部控件的托管 `Tooltip` 触发；
  2. 指针位于悬浮面之外时绝不拦截底层画布或兄弟 `ScrollView` 的滚轮事件；
  3. 不抢占键盘焦点，不响应外部点击轻关闭，也不消费默认 `Esc`。
- **声明式 `FloatingSurface` 原语**：在 `unbound-app` 新增 `FloatingSurfaceDesc` 与 `ViewBuilder::floating_surface`，默认落入 `OverlayKind::FloatingChrome`（`ZBand::WindowOverlay`）与 `OverlayPaddingPreset::Compact`，原生支持按需组合 `SurfaceChrome::overlay`、视口级 `AvoidanceSession` 分层避让与 `IdleAutoHideController` 空闲自动隐藏（淡出期保占位防兄弟跳动，完全隐藏态零命中穿透）。
- **彻底清理遗留非 Portal Z 序补丁**：移除历史遗留常量 `FLOATING_ACRYLIC_Z_BASE`，并在顶层门面 `unbound-ui` 保持全部新原语与枚举的重导出对齐。

### 3. 统一表面材质、三档语义内边距与动效契约挂点

- **唯一表面材质入口（`SurfaceChrome::overlay`）**：所有浮层底板统一经 `SurfaceChrome::overlay(rect, z)` 解析输出，自动响应全局四档 `SurfaceStyle`（`Acrylic` 两 Pass 精确预乘合成 / `Translucent` / `Solid` / `Flat`）、高对比度与关闭透明效果零抖动降级，以及拖拽/缩放期 `is_dragging_or_resizing` 模糊跳过优化。
- **三档语义内边距（`OverlayPaddingPreset`）**：在 `unbound_widgets::overlay` 引入 `OverlayPaddingPreset`（并与 `FlyoutPadding::from_preset` / `StandardModal::content_padding_preset` 联动），消除先清零再手写魔数内边距的碎片化做法：
  - `OverlayPaddingPreset::None`：`Edges::ZERO`（`0 dp`），**仅限**纯列表、菜单（`MenuFlyout`）或无边框媒体容器；
  - `OverlayPaddingPreset::Compact`：`Edges::all(4.0)`（四周 `4 dp`），适用于悬浮工具条、胶囊与 `FloatingSurface` 默认密度；
  - `OverlayPaddingPreset::Comfortable`：`Edges::ltrb(16.0, 12.0, 14.0, 12.0)`（左 `16 dp` / 右 `14 dp` / 上下 `12 dp`），适用于表单、信息弹层、`Flyout` 默认密度、模态对话框与停靠抽屉。
- **语义动效挂点（`OverlayMotionKind` & `ResolvedOverlayMotion`）**：定义 `OverlayMotionKind::{None, Fade, PopupSlide, ModalScale, DrawerSlide}` 及减弱动效解析结构 `ResolvedOverlayMotion`。在 `reduced_motion = true` 下强制退化为 `effective_kind = OverlayMotionKind::None`、`allow_spatial_motion = false`（`0ms` 瞬切），与 `#1630` 四分类动效策略解耦对齐，避免在物理弹簧引擎独立演进前引入双套状态机。

### 4. 模态与托管宿主收敛

- **`Drawer` 收敛至 `StandardModal` 停靠变体**：`StandardModal` 新增 `docked_left`、`content_padding_preset` 及共享构造 `StandardModal::drawer_left` / `drawer_right`；`ViewBuilder::drawer_left` / `drawer_right` 收敛为语义化薄包装，自动继承 `SurfaceChrome::overlay`、`FocusTrapLevel::Modal`、`EscapePolicy`、`DefaultActionPolicy`、`ResizableSpec` 与背景无障碍子树裁剪；底层 `emit_drawer` 底板同步收口至 `SurfaceChrome::overlay`。
- **`ToastHost`、`CommandPalette` 与 `Tour` 声明式宿主补齐**：
  - `ToastHost`（`ToastHostDesc` / `ViewBuilder::toast_host`）：挂载至 `OverlayKind::Toast`（`ZBand::TopMost`），经 `SurfaceChrome::overlay` 渲染，并将通知堆栈包围盒自动注册为视口级 `AvoidanceSession` 排除区；
  - `CommandPalette`（`ViewBuilder::command_palette` / `command_palette_input_key`）：底板收口至 `SurfaceChrome::overlay`，补齐打开自动入焦、模态焦点陷阱、`EscapePolicy::Dismiss` 与关闭后焦点归还闭环；
  - `Tour`（`ViewBuilder::tour` / `tour_widget_key`）：底板从 `Token::SURFACE_RAISED` 收口至 `SurfaceChrome::overlay`，接入 `OverlayManager` 焦点管理、`A11yNode::with_modal(true)` 与 `Esc` 退栈闭环。

### 5. 存量运行态浮层控件收口与历史组件边界澄清

- **核心运行态浮层统一收口**：`Tooltip`（`emit_tooltip_shell_only` / `emit_tooltip_overlay`）、`TaskHud`（含 `AvoidanceSession` 避让支持）、`CanvasToolbar`（移除手写阴影与独立 `BackdropRequest`，新增 `FloatingChrome` 浮层入口与避让支持）、`TabActionsFlyout`、`WorkspaceSpacesFlyout` 与 `TeachingTip` 指示尖角全部收口至 `SurfaceChrome::overlay` 与标准浮层通道。
- **历史组件弃用与语义纠偏**：
  - `Callout` 明确纠偏为常规文档流层的**页内通知横幅（非浮层）**，与 `InfoBar` / `Banner` 同类；
  - `Popup` 标注弃用，瞬态锚定弹层改用 `Flyout` / `Popover`，常驻/半常驻悬浮面改用 `FloatingSurface`；
  - `Growl` 标注弃用，瞬时状态通知统一改用 `Toast` / `ToastHost`；
  - `NotificationCenter` 明确界定为持久化消息收件箱（或基于 `StandardModal` 停靠抽屉承载），不承担瞬时吐司职责。

### 6. 双设计技能治理与静态防回退门禁闭环

- **双技能单一真源升级**：在 `unbound-ui-design-guide` 下新增浮层专项参考分片 `references/overlays-and-floating-chrome.md` 并刷新总路由 `SKILL.md` 与 `references/control-selection.md`；在 `fluent-control-design` 阶段 B/C 写入覆盖 ADR-0060/0069/0085/0100/0106/0109/0118/0126 的浮层制造硬门禁，彻底清除过时的静态 `Token::OVERLAY_BG` 浮层写法。
- **零编译静态防回退门禁**：新增 `scripts/check_overlay_hygiene.py`（支持 `--self-test` 正反例自检），与 `scripts/check_popup_adaptive_height.py` 及 `scripts/check_design_guide_sync.py` 协同接入 `justfile`（`check-overlay-hygiene` 与 `gate-check`），静态拦截：
  1. 全仓范围内任何遗留非 Portal Z 序常量 `FLOATING_ACRYLIC_Z_BASE` 回流；
  2. 核心已收口运行态浮层模块中手写 `Token::OVERLAY_BG`、`Token::SURFACE_RAISED` 或绕过 `SurfaceChrome::overlay` 的独立 `BackdropRequest::new` / `BackdropRequest::acrylic` 调用。

## Considered Options

- **仅补文档与 `FloatingSurface`，不收口存量浮层控件与 `Drawer`**：会导致框架自身持续违背自定材质与通道规范，使上游静态防回退门禁无法在代码基线上自洽通过，故否决。
- **在立即模式门面 `UiCanvas` 同步复刻全量声明式 `ViewBuilder` 浮层 API**：范围过度膨胀且过早冻结立即模式门面 API，偏离核心浮层统一目标；本期门面仅保持重导出对齐，故否决。
- **本期直接为全部浮层手写完整物理弹簧入退场状态机**：与 `#1630` 四分类动效策略演进方向直接冲突，会制造双套动画状态机返工；因此先落 `OverlayMotionKind` 语义枚举与 `ReducedMotion` 退化契约挂点，故否决。
- **允许常驻 HUD 与 `Tooltip` 保留手写纯色底板**：无法消除切换全局 `SurfaceStyle`、浅深主题或高对比度时的视觉割裂，故否决。
- **新增独立顶层浮层设计技能或只写文档不加静态门禁**：新增顶层技能会分裂 `unbound-ui-design-guide` 选型总路由并抬高消费配置成本；无静态门禁的纯文档无法阻止违规写法回潮，故否决。

## Consequences

- **应用层零样板且契约一致**：桌面应用开发者通过五类官方声明式入口（含新增 `ViewBuilder::floating_surface`、`toast_host`、`command_palette`、`tour` 与统一后的 `drawer_left/right`）即可自动获得统一的 `SurfaceStyle` 材质响应、三档语义内边距、自适应防溢出高度、分层避让、Tooltip/滚轮共存以及完整的键盘与无障碍闭环。
- **框架层可验证、防回退**：所有核心运行态浮层均由单元测试、集成契约测试以及零编译静态门禁（`check_overlay_hygiene.py`、`check_popup_adaptive_height.py`、`check_design_guide_sync.py`）共同守卫，阻断材质旁路、经验高度上限与遗留 Z 序补丁回流。
- **严格保持框架中立性**：所有原语、文档、设计技能与门禁脚本均保持纯通用 GUI 框架表述，不耦合任何具体业务应用。

## 后续修订注记（#1896 / #1897 / #1898 / #1899）

- **`OverlayMotionKind::PopupSlide` 运行时驱动闭环**：`PopupSlide` 已由纯语义挂点演进为 `unbound-anim::PopupSlideMotion` 纯数据状态机（`MotionToken::PopupSlideEnter`：150 ms / `Decelerate` / `MotionCategory::Movement`）与 `unbound-app::OverlayMotionRuntime` 唯一运行时联合驱动，全量收敛 6 条下拉与右键二级+子菜单管线（一级右键菜单与系统托盘菜单默认 `OverlayMotionKind::None` 保持 0ms 瞬显；贴底翻转 `Placement::Top*` 自动镜像为 `SlideEdge::FromBottom`；全程走 ADR-0107 Tier 1 ZeroLayout，收敛后精确停表，关闭 0ms 瞬切，动画期命中热区保持终态矩形不变）。
- **`SceneCollector` 毛玻璃背板变换/裁剪/透明度同步契约**：`SceneCollector::push_resolved_backdrop` 与 `push_overlay_surface` 统一对 `BackdropRequest` 应用当前变换偏移、视口/阴影保护裁剪求交（裁空跳过提交）及透明度累乘，确保 `Acrylic` / `Translucent` 弹层滑出全程背板与阴影（非接入三边 `+32dp` 外扩）零错位、零截断、零末帧跳闪。

## 后续修订注记（#1930）

- **拖拽预览窗内/窗外双轨载体路由（`DragHudCarrier`）**：`DragFeedbackHud` 统一经 `SurfaceChrome::overlay(rect, z).with_radius(8.0)` 提交底板并纳入 `scripts/check_overlay_hygiene.py` 强守卫。光标位于主窗视口内时走 `DragHudCarrier::InWindowOverlay`（`ZBand::TopMost` + `NodeFlags::POINTER_THROUGH`），产出真实应用内两 Pass `BackdropRequest::acrylic` 毛玻璃模糊；仅当跨窗拖出至主窗视口外时切换至 `DragHudCarrier::GhostDragProxy`（`GhostPurpose::DragProxy` 透明幽灵窗 + `SurfaceOverride::Style(SurfaceStyle::Translucent)` 降级，0 模糊 Pass），移回视口或结束拖拽时自动关闭幽灵窗。

## 后续修订注记（#2112 / #2113 / #2114）

- **顶层交互非阻断悬停预览通道（`OverlayKind::HoverPreview`）与 `ZBand::TopMost` 高低子段固化**：
  - 在 `unbound_abi::ZBand` 中将 `TopMost`（`60_000..=64_999`）正式划分为单一真源高低子段：低段 `TOP_MOST_BASE (60_000)..=TOP_MOST_LOW_MAX (61_999)` 供 `Toast` 与 `HoverPreview` 使用；高段 `TOP_MOST_TOOLTIP_BASE (62_000)..=TOP_MOST_TOOLTIP_MAX (64_899)` 供 `Tooltip` 按 `TOP_MOST_STRIDE (100)` 递增，顶部 `64_900..=64_999` 留给 `INSPECTOR_Z (64_999)`。`ViewBuilder::overlay_layer_z` 与 `SceneCollector::allocate_overlay_z` 共同消费同一套常量。
  - 新增 `OverlayKind::HoverPreview`（及 `OverlayEntry::hover_preview` / `OverlaySurface::hover_preview`），与纯鼠标穿透的 `Tooltip` 及窗口内 `WindowOverlay` 层的 `FloatingChrome` 正交解耦：满足 `is_non_blocking() == true`、无焦点陷阱、不消费 `Esc`、不抑制托管 `Tooltip`、不截断兄弟滚轮、保留 `HitRegion`（非 `POINTER_THROUGH`）以支撑 Interactive Bridge，且在 `OverlayStack::peek_outside_cascade` 中透明跳过，不截断下层 `Popover`/`Menu` 轻关闭；同步将 `AppRuntime::open_overlay` 阻断判定修正为 `entry.kind.blocks_tooltips()`。

## 后续修订注记（#2196 / #2197 / #2198 / #2199）

- **浮层背板能力自降级与 `#[must_use]` 静态约束（#2197）**：
  - `SurfaceContext` 新增 `pub supports_backdrop: bool`（`Default` 为 `false`，提供 `.with_supports_backdrop(bool)`），主 `SceneCollector` / `AppContext::surface_context()` 显式开启 `supports_backdrop = true`，而无背板模糊通道的辅助浮层（Docked/Undocked DevTools、Exploded HUD、Inspector 标牌/面板、Tray 菜单、控件探测路径）统一透传宿主真实 `SurfaceContext` 并强制 `supports_backdrop = false`。
  - `SurfaceChrome::resolve(ctx)` 当有效材质为 `Acrylic` 且 `!ctx.supports_backdrop` 时自动降级为不透明 `SurfaceStyle::Solid`（`Token::ACRYLIC_FALLBACK`、`fill_opacity = 1.0`、`backdrop = None`），从根源阻断无背板通道下出现低透明度幽灵底板；`ResolvedSurfaceChrome` 标注 `#[must_use]`，并物理移除无引用的 `acrylic_surface_primitives`。
  - `unbound-devtools` 引入单调强类型 `DevToolsZLayer` 阶梯（`PanelBg < Content < Chrome < Handle < SubDropdown < ToolbarDropdown < ContextMenu < ShortcutsOverlay < Toast < Tooltip`，映射至 `65_200..=65_535`），彻底消除手写 `z_handle + N` 导致的 Frame 面板停靠菜单 Z 序倒挂。
- **浮层域原子 Z 包络、锚点有效 Z 自动抬升与窗口浮层单调步进（#2198）**：
  - 凡处于浮层域（`z_base >= PORTAL_Z_BASE`）的绘制与命中热区严格收敛在 `[z_base, z_base + 63]` 原子包络内：`surface = +0`、`scrim = +1`、容器 `BoxSurface/InteractiveHit/BoxOutline/ScrollViewport = +4 + (depth * 2).min(48)`（`4..=52`）、文本与图标为所属容器 `depth_z + 1`（`5..=53`，移除 `text.rs` 中破坏包络的 `+705` 偏移）、`scrollbar = +56`、`marquee = +58`、`resize_handle = +60/+62`；主内容树（`z_base == 0`）维持既有 `80..=480` 体系零扰动。
  - `FlyoutBatchInput` 新增 `anchor_effective_z: Option<u16>`，运行时沿 `anchor_key` 祖先链与同帧待提交控件求解锚点最高有效 Z；`assign_non_overlapping_flyout_tiers` 保证 `batched_z >= max(band_base, anchor_effective_z.saturating_add(128))` 且带锚点弹层最低落入 `ZBand::POPUP_BASE (10_000)`。
  - `WindowOverlay` / `FloatingChrome` 采用 `ZBand::WINDOW_OVERLAY_BASE + stack_idx * 128` 单调步进，上界钳制在 `ZBand::WINDOW_OVERLAY_MAX - 127 (9_872)`；`FlyoutDesc::with_kind` 保持 `pub const fn` 签名，运行期对 `Anchored + (WindowOverlay | FloatingChrome)` 强制钳制回 `OverlayKind::Popover` 并在 `debug_assertions` 输出结构化 `tracing::warn!`。
- **帧级 `OverlayStackAudit` 审计器与静态门禁扩展（#2199）**：
  - `AppRuntime::frame` 帧末自动执行 `OverlayStackAudit` 校验四条硬不变量：（1）原子 Z 包络（`max_prim_z / max_text_z / max_hit_z <= min_surface_z + 63`、文本严格高于父容器、`min_hit_z >= min_surface_z`）；（2）锚点压制（`surface_z > anchor_effective_z` 且 `hit_z > anchor_effective_z`）；（3）无幽灵透明底板（`SurfaceChrome::overlay` 主底板 `resolved_fill_opacity < 0.5` 当且仅当同帧存在配对 `BackdropRequest`）；（4）展开态菜单启用项中心点经 `router.pick` 精确命中自身。调试构建自动输出 `tracing::warn!`，`HeadlessTestHarness` 默认开启硬断言门禁（`with_overlay_stack_audit` 可切换）。
  - `scripts/check_overlay_hygiene.py` 新增 3 条全局零违例规则：`dropped-backdrop-resolve`（拦截 `.resolve(...).primitives` 丢弃 `backdrop`）、`flyout-window-overlay-downgrade`（拦截 `FlyoutDesc::anchored(...).with_kind(WindowOverlay | FloatingChrome)`）、`devtools-raw-z-offset`（拦截 `crates/unbound-devtools/src/` 手写 `z_handle + <literal>`）。

## 后续修订注记（#2227 / #2228 / #2229 / #2230）

- **全发射器 `ZResolver` 收口与取消预烘焙绝对 `z`（#2228）**：`layout_pending` 全部发射器统一接入 `ZResolver`，浮层域图元严格约束在 `[z_base, z_base + 63]`；容器 `BoxSurface` / `BoxOutline` / `InteractiveHit` 改为存储相对偏移 `local_z_offset` 并在布局后发射阶段统一解析，彻底废除手工反推重基准补丁；`WORKSPACE_Z_WINDOW_CONTENT_OVERLAY` 对齐至 `WINDOW_CONTENT_OVERLAY_Z_BASE = 1020`，`FloatingSurface` 在 `WindowContentOverlay` 激活时基线抬升至 `z_index + 128` 以上；修复非 Portal 容器 `emit_surface_chrome` 覆写 `z = 0` 的缺陷。
- **多段后景超限安全降级（#2229）**：同帧去重正值 `split_z` 超过 `MAX_BACKDROP_TIERS = 4` 时，超限高层自动降级为不透明 `Solid`（`Token::ACRYLIC_FALLBACK`）实底随对应高层 `UiPass` 绘制，严禁合并入 `tiers[3]` 提前合成。
- **三重防回归门禁与架构边界（#2230）**：
  - `OverlayStackAudit` 扩展至 7 条帧级硬不变量：纳入 `WindowContentOverlay` 子树原子包络审计，新增 `CrossLayerPenetration`（常规流/`WindowContentOverlay` 的 `max_z` 严格小于上层活跃 `FloatingSurface`/`Popup`/`Modal`/`TopMost` 的 `min_surface_z`）、`BackdropSplitAlignment`（去重正值 `split_z <= MAX_BACKDROP_TIERS` 且与主底板 `z` 对齐）及 `FlowSurfaceChromeOverlay`（硬拦截 `< PORTAL_Z_BASE` 常规流挂载 `SurfaceChrome::overlay`）；
  - `scripts/check_overlay_hygiene.py` 新增规则 12（`flow-surface-chrome-overlay`）与规则 13（`layout-pending-raw-z-offset`），在零编译静态门禁层封堵常规流误挂 `SurfaceChrome::overlay` 与 `layout_pending` 裸线性 Z 偏移；
  - `OffscreenTestHarness` 补齐 `WindowContentOverlay`（含高饱和 `Image` / `ExternalImage` / `Video`）叠加 5 层并发亚克力浮层（`FloatingSurface` / `Flyout` / `StandardModal`）的 L3 离屏 Vulkan 背景像素断言；
  - GPU 64-bit `PassLayer` 物理分层延后至独立后续架构里程碑，本轮不改动常规流媒体 `690` / 文本 `705` 的历史深度模型。
