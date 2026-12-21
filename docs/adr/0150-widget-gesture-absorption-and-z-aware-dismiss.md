# ADR-0150: 控件指针手势强吸收状态机、Z 序感知轻退与 Toast 不抢焦保护

- **状态**：已采纳（2026-12-21 由 [ADR-0163](0163-core-seam-deepening.md) 将双布尔字段演进为三态 `WidgetEventHandling`）
- **日期**：2026-12-19
- **交叉引用**：[ADR-0163](0163-core-seam-deepening.md)

## 背景

此前 `UiWidget::reduce` 返回的 `WidgetReduceOutcome` 仅含单一 `consumed: bool` 语义，运行时将控件已消费的 `PointerDown` / `PointerUp` 仍透传至 `Application::reduce`（附带 `ctx.is_widget_consumed() == true`），且紧随 `PointerUp` 合成的 `PointerEvent::Click` / `PointerEvent::DoubleClick` 会继续沿宿主派发。这一设计对 `Slider` / `Select` / `Button` / `Tabs` 等需要宿主观测点击或值变化的控件是正确的，但对 `NoticeHost` 托管通知卡片、溢出条、抑制行、历史抽屉按钮及 `ReadOnlyInputDesc` / `AlertDesc` / `BannerDesc` / `ToastEntry` 等通过 `PointerDown` 自闭环完成动作/剪贴板复制的控件，会导致点击浮层通知穿透触发底层 `AddressBar` 或宿主业务逻辑。

同时，`AppRuntime::pointer_down` 中对 `active_select_popups`、`active_address_bars`、`active_search_boxes` 的前置轻退仅做 2D 几何矩形包含判断，未感知顶层命中节点所属的浮层类型与有效 Z 序；且 `dispatch_outcome(AppEvent::PointerDown)` 对命中 `OverlayKind::Toast` 的点击未执行不抢焦与禁止 `focus.blur()` 保护，违背 ADR-0131「Toast 通道非阻断、不抢焦」契约。此外，运行时长期累积的 `suppress_popup_resize_click`、`suppress_context_menu_slider_click`、`suppress_scrollbar_click`、`suppress_scrollbar_double_click`、`suppress_next_double_click` 五个散落布尔标志分散在 6 处清理，维护成本高且易漏清。

## 决策

1. **`WidgetReduceOutcome` 双语义分层（`absorbed()` vs `consumed()`）**：
   - 在 `WidgetReduceOutcome` 新增 `pub absorb_gesture: bool` 与构造器 `WidgetReduceOutcome::absorbed()`（`consumed: true, absorb_gesture: true`），声明「手势强吸收（Gesture Absorption）」；既有 `consumed()` / `with_intent()` / `from_consumed()` 保持 `absorb_gesture: false`，代表「观测态消费（Observed Consumption）」。
   - `NoticeEntry` 非退场态（`!is_dismissing()`）对卡片矩形内的任意 `PointerDown`（含全部子按钮、划词正文、留白及 `CompactPill`）返回 `absorbed()`，退场态（`is_dismissing() == true`）维持 `ignored()` 放行底层；`NoticeHost` 全套托管按钮与 `ReadOnlyInputDesc` / `AlertDesc` / `BannerDesc` / `ToastEntry` 等自闭环复制控件统一切至 `absorbed()`；独立的 `CopyButtonDesc` 因不持有待复制文本且依赖宿主响应 `AppEvent::Click` 写剪贴板，保持观测态 `consumed()`。
   - `Slider` / `Select` / `Button` / `Tabs` / `TextInput` / `Settings` 维持 `absorb_gesture: false`，保证观测态零回归。
2. **单一内聚状态机 `PointerGestureAbsorption`**：
   - 在 `AppRuntime` 引入内聚结构体 `PointerGestureAbsorption`，统一收编控件级强吸收活跃手势 `(owner_key, button)` 与既有 5 个散落点击/双击抑制布尔标志，严禁按具体控件类型向下转型硬编码拦截 `Click` / `DoubleClick`。
   - 当 `PointerDown` 触发 `absorb_gesture == true` 时跳过 `Application::reduce` 并返回 `EventOutcome::stopping`；同次手势后续 `DragStart` / `Drag` / `PointerUp` 直接路由回原托管控件完成内部状态清理（如正文划词选区与按压态复位）并跳过 `Application::reduce`；紧随 `PointerUp` 合成的 `DragEnd` / `Click` / `DoubleClick` 由运行时直接吸收。
   - 提供单一 `reset()` 全量复位入口（用于 `PointerCancel`、`CaptureLost`、窗口失焦），并在新 `PointerDown` 起点采用按键感知的 `on_pointer_down(button)`（避免左键按住强吸收控件期间触发右键/侧键误清左键吸收态），以及在每次 `pointer_up` 完整事件批次派发后执行收尾清理。
3. **`pointer_down` Z 序感知轻退与 `OverlayKind::Toast` 不抢焦保护**：
   - 在判定 `active_select_popups`、`active_address_bars`、`active_search_boxes` 外部轻退前，先按 `router.pick(effective_pos)`（爆炸视图下 `pick_resolved`）解析顶层命中节点所属可见浮层的 `OverlayKind` 与 `effective_overlay_z`。
   - 顶层命中位于 `OverlayKind::Toast` 时：跳过底层选择弹层、地址栏、搜索框与浮层级联的外部几何轻退，且在 `dispatch_outcome(PointerDown)` 中禁止抢焦与触发 `focus.blur()`。
   - 顶层命中位于更高 Z 档位的非 Toast 浮层（如 `Modal` / `ContextMenu`）时：即使坐标落入底层控件的 2D 几何投影内，也不误判为命中该底层控件，允许正确执行轻退。

## 权衡

- **零破坏兼容既有观测态控件**：通过显式 `absorb_gesture` 位而非一刀切拦截所有 `consumed()` 控件，避免破坏依赖 `is_widget_consumed()` 或 `AppEvent::Click` 的声明式业务代码；代价是未来新增自闭环指针控件时需主动选用 `WidgetReduceOutcome::absorbed()`。
- **轻退通道收口完成（2026-12-19，`#2368` / `#2370`）**：`active_select_popups` / `active_address_bars` / `active_search_boxes` 的外部点击轻退判定、遮挡过滤与 `OverlayStack` 注销已收拢至统一通道 `OverlayManager::dismiss_outside_targets`，不再在 `pointer_down` 维护三套平行轻退注销逻辑；控件自有的几何、选项与悬停数据载体保留在原 `AppRuntime` 字段中；`OverlayHub` 家族已物理移除。`pointer_down` Z 序感知轻退与 `OverlayKind::Toast` 不抢焦保护统一基于单一浮层真值运行。
- **模态激活态下的 `GlobalNotice` 屏障注记（`#2334`）**：`Toast` / `HoverPreview` 已重划至 `LayerTier::GlobalNotice (32_768..=36_863)`，严格低于 `LayerTier::ModalStack (36_864..=61_439)`。非模态场景下维持上述不抢焦与 Z 序感知轻退保护；当模态激活时，位于模态屏障下方的 `GlobalNotice` 自然受屏障阻断为 `inert`（不再享受无条件旁路）。
