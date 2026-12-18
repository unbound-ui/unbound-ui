# ADR-0101：统一快捷键提示展示体系与多级渐进降级契约

**Status**: accepted

**Related**: [ADR-0046（统一快捷键与全维度触发体系）](0046-unified-shortcut-and-trigger-system.md)、[ADR-0030（富工具提示契约）](0030-visibility-driven-throttling-and-rich-tooltip-contract.md)、[ADR-0035（托管 ToolTip 悬停与焦点唤醒）](0035-managed-tooltip-hover-focus-and-timer-wake.md)、[ADR-0045（四级测试与无头验证）](0045-four-tier-testing-and-offscreen-harness.md)、[ADR-0060（统一浮层通道）](0060-unified-overlay-surface-channel-and-z-band-invariants.md)

## Context

`unbound-ui` 已通过 ADR-0046 建立统一的键鼠滚轮触发与命令目录底座（`InputKey` / `InputChord` / `InputSequence` / `TriggerPhase` / `CommandRegistry` / `KeymapOverrides`），但快捷键的视觉提示层曾存在多重分裂与能力缺口：

1. **视觉实现分裂与双轨割裂**：早期 `kbd.rs` 停留在旧版 `KeyChord` 且全仓几乎未被消费；`shortcut_key_visual.rs` 为 PowerToys 立体等宽键帽（带 `HitRegion` 与可聚焦语义），不适合嵌入菜单、列表与鼠标穿透的 ToolTip；Spec #1982 / #1985 虽将菜单类宿主切换为 `KbdVariant::Plain`，但仍保留「菜单 `Plain` + 非菜单扁平键帽」双轨制，导致同仓视觉割裂，且在 `TabActionsFlyout`、Showcase 编辑器上下文菜单与 `SearchBox` 产生了历史遗漏；
2. **方言冲突与解析能力不足**：`unbound-input` 曾将 `Meta` 硬编码为 `"Meta"`，而 `kbd.rs` / `hotkey_input.rs` 输出 `"Win"`；手写字符串拼接既无法随全局改键实时刷新，也缺少连击序列、多组备选、鼠标/滚轮微图元、触发时机标注与读屏语义；
3. **窄空间无保护降级与多行参差不齐**：窄宽下易发生文本重叠或越界；多行菜单/列表此前采用**逐行右对齐**（每行 `hint_x = right_edge - hint_w`），长短快捷键混排（如 `Ctrl+,` 与 `Ctrl+Shift+P`）时起始 X 参差不齐，扫视成本高。

## Decision

1. **两层通用原语、全仓默认 `Plain` 与清晰边界（`Kbd` + `ShortcutHint`）**：
   - **`Kbd`（键帽）**：最小原子视觉原语，负责渲染单个键盘键帽、紧凑符号或鼠标/滚轮微图元（含可选 `:action` 后缀），始终保持 `min_width >= height` 与**绝不截断单键帽内部字符**。`KbdVariant::default()` 与 `KbdDesc::new` 保持 `Subtle`，完整保留 `Subtle` / `Outline` / `Solid` / `Inverted` / `Plain` 五种变体供显式选用；其中 `Subtle` / `Outline` 为无 3D 唇边的扁平 Fluent 2 样式，保持 24 态恒定图元数；
   - **`ShortcutHint`（快捷键提示）全仓默认 `Plain` 契约**：`ShortcutHintDesc::from_spec` 默认变体统一为 `KbdVariant::Plain`（纯次级弱文本：`Token::TEXT_SECONDARY`，禁用态 `Token::TEXT_DISABLED`，常规态无键帽底板、外框与胶囊包裹；启用且聚焦态 `!disabled && focused` 升级前景至 `Token::TEXT_PRIMARY`，保持 24 态图元数恒定），从根源杜绝新增或遗漏宿主隐式退回键帽。支持 `Xs (18dp)` / `Sm (20dp)` / `Md (24dp)` 三档尺寸，圆角统一收敛至 `CONTROL_RADIUS (4.0)`，全量绑定 `unbound-theme` 语义 Token；
   - **全仓宿主统一收口**：所有消费快捷键提示的宿主全部统一采用 `ShortcutHint`（`KbdVariant::Plain`），覆盖 `Menu` / `ContextMenu`、`SplitMenuFlyoutItem`、`Settings` 溢出下拉菜单、`TabActionsFlyout`、`CommandPalette`、`ListBox`、`TreeView`、`ShortcutHintPopover`（含 `InputDropdown`）、`Tooltip` / `RichTooltip`、`ShortcutBar`、`HotkeyInput`、`ShortcutManager`、`SearchBox` 及 Showcase 展厅编辑器菜单；
     - `ShortcutBar` 栏内聚焦项不再使用 `KbdVariant::Inverted` 反色黑底块，改由 `Plain` 聚焦态 `Token::TEXT_PRIMARY` 表达；其聚焦浮层底板同步收敛至标准 Fluent 2 浮层（`Token::SURFACE_RAISED` + `Token::CONTROL_STROKE` + `Token::TEXT_PRIMARY` 标签 + `Plain` 快捷键），消除深底深字对比度缺陷；
     - `HotkeyInput` 空态/录制态移除多余内嵌胶囊，改由外层输入框边框（录制态高亮 `Token::PRIMARY`，空态 `Token::CONTROL_STROKE`）与纯文本提示承担状态语义；
     - `ShortcutManager` 硬冲突高亮继续保留外包 `Token::ERROR` 1.5px 边框，并按变体动态取字重（`Plain` 为 `400`）；
   - **定位隔离**：`ShortcutKeyVisual` 作为显式 PowerToys parity 立体展示控件予以唯一豁免，底层复用同一套键名标准化与方言模型；`DevTools ? 浮层` 位于 `DEBUG_LAYER` 且本身无键帽底板，保持独立渲染路径不动；彻底移除 UI 层对旧版 `KeyChord` 的残留依赖。

2. **强类型真相源优先 + 统一展示 IR + 平台方言（`KeyDisplayDialect`）**：
   - `ShortcutHint` 优先消费 `CommandId`（从 `CommandRegistry + KeymapOverrides` 动态求值）、`EffectiveBinding`、`InputSequence` 与 `InputChord`，同时提供安全字符串解析器（支持 `Ctrl++`、两步连击序列、`' / '` 备选分支及 `mouse-left:Drag` 语法），统一收敛为结构化展示 IR；
   - 引入显式可注入的 `KeyDisplayDialect`（`Windows` / `MacOs` / `Linux` / `CompactSymbols`），统一修饰键与功能键短名/符号映射，彻底消除 `Meta` 与 `Win` 分裂并保证无头测试确定性；
   - 视觉语法分层：键帽变体单步组合键内 `4px` 间距与 `+` 连接符（紧凑态隐藏 `+` 紧排如 `⌃⇧P`），多步连击序列间 `8px` 间距与 `,` 分隔，多组备选间 `6px` 间距与弱文本 `or`；`Plain` 变体保留矢量 `curve_stroke` `+` / `,` 连接符并采用紧凑水平间距（`1px` 组合间距、`6px` `+` 连接符、`4px` 序列/分支间距）；非默认 `TriggerPhase` 在末尾附加微缩语义徽章（`Plain` 下不绘外框）。

3. **基于 `available_width` + `TextCtx` 实测的防抖动降级、多行右侧列统一左对齐与宿主仲裁**：
   - **单提示 `ShortcutHint` 降级阶梯**：全称键名 → `CompactSymbols` 紧凑符号 → 仅保留主绑定（裁掉备选分支）→ 按 `OverflowPolicy` 整组 `Hide`（基于容器宽度而非视口断点）或 `Visible`；
   - **多行右侧快捷键列统一左对齐与列宽钳制契约**：全部多行菜单与列表宿主（`Menu` / `SplitMenuFlyoutItem`、`Settings` 溢出菜单、`CommandPalette`、`ListBox`、`TreeView`、`ShortcutHintPopover`、`ShortcutManager` 及 Showcase 编辑器上下文菜单）统一复用 `measure_shortcut_column_width` + `arbitrate_row_shortcut_aligned`：
     - 先对候选集全部非空快捷键按 `Full` 宽度求自然最大列宽 `raw_col_w`，再钳制至容器允许的最大槽宽 `col_w = raw_col_w.min((total_span - min_label_floor - gap).max(0.0))`；
     - 统一列起点 `col_x = (content_right - col_w).max(content_left)`，每行以 `available_width = Some(col_w)` 执行四级渐进降级并固定从 `col_x` **左对齐**起绘，确保同一容器内所有 `Ctrl+...` 起始 X 严格对齐；
     - 左侧主文案按 `label_max_width = (col_x - gap - content_left).max(0.0)` 尾端省略 `…`，严禁主文案与快捷键重叠，也严禁截断单键帽内部字符；极窄宽下若单行在 `col_w` 内触发 `OverflowPolicy::Hide`，仅该行隐藏快捷键并回收整行标签宽度，不破坏同列其他行的对齐起点；
   - **防滚动列宽抖动的数据源契约**：
     - 全量元数据已在内存的容器按全集计算 `col_w`（`Menu` / `SplitMenuFlyoutItem` / `Settings` 溢出菜单 / `ShortcutHintPopover` 取全项；`ShortcutManager` 取 `filtered`；`CommandPalette` 取 `visible_results`；`ListBox` 取已注册快捷键全集），彻底杜绝虚拟滚动时快捷键列左右跳动；
     - 单行绘制 API（如 `TreeView::emit_tree_row_with_options_inner`）通过可选 `shortcut_column_width: Option<f32>` 注入容器级列宽，未传时安全回退单行右对齐以保持向后兼容；
   - **`ShortcutBar` 五阶段引擎**：实现 `Full` → 从右向左逐项 `Squeezed` → 全 `Compact` → 按 `priority` 折叠 `+N`（每次折叠后立即重新尝试放大剩余可见项）→ 极窄 `Icon` 态；溢出抽屉与单项聚焦提示统一走 `OverlayManager` / `ManagedTooltip`（ADR-0060），确保底座满足 `stable_shape` 24 态图元恒定门禁；
   - **动态解绑与冲突边界**：`CommandId` 被解绑时，普通宿主中的 `ShortcutHint` 与 `ViewBuilder::tooltip_for_command` 静默折叠不占位；冲突高亮仅呈现在 `ShortcutManager` 与 `HotkeyInput`。

4. **全仓迁移与无障碍契约**：
   - 无论处于全称、紧凑符号或鼠标微图元形态，均由展示 IR 自动生成完整可读的英文 `A11yNode` 文本（覆盖键位、连击顺序、鼠标按键与触发时机）；
   - 全仓所有快捷键宿主均统一消费 `ShortcutHint`（`Plain`）并接入 `CommandRegistry` 改键联动，包括 `Menu` / `ContextMenu`、`TrayMenu`、`SplitMenuFlyoutItem`、`TabActionsFlyout`、`Settings` 溢出菜单、`CommandPalette`、`ListBox`、`TreeView`、`ShortcutHintPopover` / `InputDropdown`、`Tooltip` / `RichTooltip`、`ShortcutManager`、`ShortcutBar`、`HotkeyInput`、`SearchBox` 与 `CanvasToolbar`。

## Considered Options

- **继续保留「菜单 `Plain` + 非菜单键帽」双轨制**：同仓并存两种快捷键视觉语言导致界面割裂，且在 `TabActionsFlyout`、Showcase 上下文菜单与 `SearchBox` 反复出现隐式退回键帽的遗漏；全仓统一 `ShortcutHint` 默认 `Plain` 后视觉一致且零遗漏，故淘汰双轨制。
- **直接将 `KbdVariant::default()` 改为 `Plain`**：会破坏底层单键帽原子原语 `KbdDesc::new` 的键帽语义及既有单测；仅将 `ShortcutHintDesc::from_spec` 默认切换为 `Plain`、保持 `Kbd` 默认 `Subtle` 即可无痛闭环，故予以否决。
- **多行容器继续逐行右对齐（或仅菜单列左对齐、列表右对齐）**：长短快捷键混排（如 `Ctrl+,` 与 `Ctrl+Shift+P`）时逐行右对齐导致起始 X 参差不齐、纵向扫视成本高；全仓 7 处多行容器统一右侧列左对齐后纵列整齐且体验一致，故淘汰逐行右对齐。
- **按当前可见窗口行实时计算 `col_w`**：在带虚拟滚动的 `CommandPalette` / `ListBox` / `ShortcutManager` 中会导致滚动时快捷键列左右抖动；改为基于全集元数据求 `col_w` 并钳制槽宽后彻底消除抖动，故予以否决。
- **继续在各宿主内用 `Option<String>` 手工拼接并沿用 `ShortcutKeyVisual`**：无法解决改键联动、窄宽重叠、ToolTip 鼠标穿透语义冲突及平台方言分裂，予以否决。
- **在极窄菜单/列表下继续无限截断左侧主文案以保全完整快捷键**：导致用户无法识别选项本身含义，体验恶劣，予以否决。
- **仅靠字符串长度估算宽度与视口断点隐藏**：非等宽/CJK 字符下易错位且与容器宽度脱节，予以否决。

## Consequences

- `CommandRegistry` 改键后，全仓菜单、命令面板、列表、树、搜索框、ToolTip 与底部提示栏自动同步刷新，且全仓快捷键视觉统一收敛为 Windows Terminal 风格纯次级弱文本（`Plain`）；
- 所有多行容器的右侧快捷键列起始 X 严格对齐且在滚动时无抖动，窄宽下主文案与快捷键永不重叠；
- 所有快捷键展示控件与宿主均可通过 `unbound-headless`（`Harness::assert_clean`）、`fluent_conformance`、`stable_shape` 与 `OffscreenTestHarness` 四级接缝完成无假绿验收。
