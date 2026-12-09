# 声明式祖先悬停冒泡机制（Declarative Ancestor Hover Propagation）

Status: accepted

Windows 11 设置界面的可点击钻入卡片（`SettingsCard` 且 `click_enabled == true`）与可折叠卡片头（`SettingsExpander`）在指针悬停于内部子控件（如 `ToggleSwitch`、`ComboBox`、`Button`）时，父卡片必须同步保持悬停高亮，而静态承载卡片则必须保持静止不高亮，且点击事件归属仍由最顶层子控件独占。

我们决定在输入路由层引入**声明式 opt-in 祖先悬停冒泡机制**：

1. **显式声明而非全树默认冒泡**：在 `HitRegion` 新增 `receive_ancestor_hover: bool`（默认 `false`）与 `block_ancestor_hover: bool`（默认 `false`），并在 `unbound-abi::NodeFlags` 新增 `RECEIVE_ANCESTOR_HOVER` 标志位；仅当容器显式声明开启时（如 `SettingsCard` 可点击模式与 `SettingsExpander` 头部），`Router` 才将其纳入 `hovered_ancestors: Vec<u64>`，同时保持 `Router::hover()` 严格返回最顶层直接命中节点（点击、捕获、光标、Tooltip 语义零变更）。
2. **三重浮层遮挡隔离不变量**：`Router::resolve_hover_at` 沿降序命中栈收集祖先悬停时强制执行三条截断边界——（a）跨 `layer` 立即截断（`PORTAL_LAYER` / `DEBUG_LAYER` 浮层绝不穿透至 `UI_LAYER`）；（b）同 `layer` 跨 `ZBand` 立即截断（`Popup` / `Modal` / `TopMost` / `WindowOverlay` 绝不穿透至 `Flow`）；（c）遇到 `block_ancestor_hover == true` 的同层遮挡表面（如浮岛亚克力背板或遮罩层）立即截断。
3. **语义同步与零布局抖动**：`AppContext` / `ViewContext` 提供 `is_hovered(key)` 统一查询直接命中与祖先悬停，`control_state` 与 `effective_control_state` 自动消费；折叠卡头与可点击卡片的悬停“微扩感”严格通过语义描边 Token（`CARD_BORDER_HOVER` / `CARD_BORDER_HOVER_TOP` / `CARD_BORDER_HOVER_BOTTOM`）实现，物理尺寸变化保持 `0×0px` 且 24 态 `stable_shape` 图元数恒定。

## Considered Options

- **全树隐式祖先悬停冒泡（类似 CSS `:hover`）**：任何外层容器在子控件悬停时自动进入悬停态。被否决，因为需要为所有静态承载卡、列表容器与弹窗背景手动编写反模式豁免，且极易在 `HitRegion` 扁平命中栈中穿透浮层误亮底层卡片。
- **在每个设置页/控件侧手工聚合子控件 `key` 列表**：如 `hovered == Some(card) || hovered == Some(switch_a) || hovered == Some(combo_b)`。被否决，无法扩展到任意嵌套子控件（如 `settings_expander_with_header_control` 传入的闭包子树），且破坏组件封装性。

## Consequences

- 静态承载卡片与既有容器默认 `receive_ancestor_hover == false`，零行为回归。
- 未来新增任何复合可点击容器（如带内联开关的导航钻入行）只需在命中区或 `RawNodeDesc` 上声明 `with_ancestor_hover(true)` / `.receive_ancestor_hover()` 即可获得完整且防浮层穿透的祖先悬停高亮。
- 同层非父子关系但几何重叠的悬浮表面（例如独立浮岛背板）必须声明 `with_block_ancestor_hover(true)` 或放置在更高 `ZBand`/`PORTAL_LAYER`，以维持遮挡不穿透不变量。
