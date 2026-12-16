# ADR-0101：统一快捷键提示展示体系与多级渐进降级契约

**Status**: accepted

**Related**: [ADR-0046（统一快捷键与全维度触发体系）](0046-unified-shortcut-and-trigger-system.md)、[ADR-0030（富工具提示契约）](0030-visibility-driven-throttling-and-rich-tooltip-contract.md)、[ADR-0035（托管 ToolTip 悬停与焦点唤醒）](0035-managed-tooltip-hover-focus-and-timer-wake.md)、[ADR-0045（四级测试与无头验证）](0045-four-tier-testing-and-offscreen-harness.md)、[ADR-0060（统一浮层通道）](0060-unified-overlay-surface-channel-and-z-band-invariants.md)

## Context

`unbound-ui` 已通过 ADR-0046 建立统一的键鼠滚轮触发与命令目录底座（`InputKey` / `InputChord` / `InputSequence` / `TriggerPhase` / `CommandRegistry` / `KeymapOverrides`），但快捷键的视觉提示层存在三重分裂与能力缺口：

1. **视觉实现分裂与旧模型残留**：`kbd.rs` 停留在旧版 `KeyChord` 且全仓几乎未被消费；`shortcut_key_visual.rs` 为 PowerToys 立体等宽键帽（带 `HitRegion` 与可聚焦语义），不适合嵌入菜单、列表与鼠标穿透的 ToolTip；`shortcut_bar.rs` 将整串快捷键画成单一胶囊且仍混用违反 `GLOSSARY.md` 的 `scope` 命名；
2. **方言冲突与解析能力不足**：`unbound-input` 将 `Meta` 硬编码为 `"Meta"`，而 `kbd.rs` / `hotkey_input.rs` 输出 `"Win"`；现有各处手写字符串拼接（`Menu`、`CommandPalette`、`Settings`、`Showcase ToolTip`）既无法随全局改键实时刷新，也缺少连击序列、多组备选、鼠标/滚轮微图元、触发时机标注与读屏语义；
3. **窄空间无保护降级**：`CommandPalette` 与 `ShortcutManager` 在窄宽下会发生文本重叠或越界；`Menu` 则无条件压缩左侧菜单文案以保快捷键；缺少可复用、防布局抖动的渐进降级算法。

## Decision

1. **两层通用原语与清晰边界（`Kbd` + `ShortcutHint`）**：
   - **`Kbd`（键帽）**：最小原子视觉原语，负责渲染单个键盘键帽、紧凑符号或鼠标/滚轮微图元（含可选 `:action` 后缀），始终保持 `min_width >= height` 与**绝不截断单键帽内部字符**；
   - **`ShortcutHint`（快捷键提示）**：通用尾置与内联快捷键提示组件，面向菜单项末尾、列表/树行尾与 ToolTip 等场景。支持 `Subtle` / `Outline` / `Solid` / `Inverted` / `Plain` 五种变体与 `Xs (18dp)` / `Sm (20dp)` / `Md (24dp)` 三档尺寸，圆角统一收敛至 `CONTROL_RADIUS (4.0)`，全量绑定 `unbound-theme` 语义 Token；
   - **Fluent 2 扁平键帽与菜单纯弱文本契约（Spec #1982 / #1985）**：
     - 菜单类宿主（`Menu` / `ContextMenu`、`SplitMenuFlyoutItem` 与声明式设置下拉菜单）默认采用 `KbdVariant::Plain` 纯次级弱文本（`Token::TEXT_SECONDARY`，禁用态 `Token::TEXT_DISABLED`），不绘制键帽底板、外框与 3D 唇边，完整复用 `ShortcutDisplaySpec`、`KeyDisplayDialect`、四级 `available_width` 渐进降级与英文 `A11yNode` 契约，严格对齐 WinUI 3 `MenuFlyoutItem`；
     - 非菜单场景使用的 `KbdVariant::Subtle`（`CommandPalette`、`ListBox`、`TreeView`、`SearchBox`、`InputDropdown` 二级快捷键浮层等）与 `KbdVariant::Outline`（`HotkeyInput`、`ShortcutManager`、`Tooltip` 等）移除 `y + 1.0` 不透明 `Token::OUTLINE_STRONG` 3D 唇边，统一升级为扁平 Fluent 2 样式（`Subtle` 采用柔和淡底 `Token::HOVER`、`Outline` 采用透明底，均配 `Token::CONTROL_STROKE` 细描边与 `Token::TEXT_SECONDARY` 文本），保持 24 态恒定图元数；
   - **定位隔离**：`InputDropdown` 二级快捷键浮层从 2px 黑色底托的 `ShortcutKeyVisual` 迁移至扁平 `ShortcutHint`；`ShortcutKeyVisual` 仅保留显式 PowerToys parity 立体展示用途，底层复用同一套键名标准化与方言模型；`ShortcutBar` 升级为基于 `ShortcutHint` 的五阶段响应式提示栏并清理 `scope` 术语；彻底移除 UI 层对旧版 `KeyChord` 的残留依赖。

2. **强类型真相源优先 + 统一展示 IR + 平台方言（`KeyDisplayDialect`）**：
   - `ShortcutHint` 优先消费 `CommandId`（从 `CommandRegistry + KeymapOverrides` 动态求值）、`EffectiveBinding`、`InputSequence` 与 `InputChord`，同时提供安全字符串解析器（支持 `Ctrl++`、两步连击序列、`' / '` 备选分支及 `mouse-left:Drag` 语法），统一收敛为结构化展示 IR；
   - 引入显式可注入的 `KeyDisplayDialect`（`Windows` / `MacOs` / `Linux` / `CompactSymbols`），统一修饰键与功能键短名/符号映射，彻底消除 `Meta` 与 `Win` 分裂并保证无头测试确定性；
   - 视觉语法分层：单步组合键内 `4px` 间距与 `+` 连接符（紧凑态隐藏 `+` 紧排如 `⌃⇧P`）；多步连击序列间 `8px` 间距与 `,` 分隔；多组备选间 `6px` 间距与弱文本 `or`；非默认 `TriggerPhase` 在末尾附加微缩语义徽章。

3. **基于 `available_width` + `TextCtx` 实测的防抖动降级与宿主仲裁**：
   - **单提示 `ShortcutHint` 降级阶梯**：全称键名 → `CompactSymbols` 紧凑符号 → 仅保留主绑定（裁掉备选分支）→ 按 `OverflowPolicy` 整组 `Hide`（基于容器宽度而非视口断点）或 `Visible`；
   - **宿主空间仲裁**：窄容器下先为左侧主文案预留最小可读宽度（超长尾端省略 `…`），再将剩余 `available_width` 注入右侧 `ShortcutHint` 触发逐级让步，严禁主文案与快捷键重叠，也严禁截断单键帽内部字符；
   - **`ShortcutBar` 五阶段引擎**：实现 `Full` → 从右向左逐项 `Squeezed` → 全 `Compact` → 按 `priority` 折叠 `+N`（每次折叠后立即重新尝试放大剩余可见项）→ 极窄 `Icon` 态；溢出抽屉与单项聚焦提示统一走 `OverlayManager` / `ManagedTooltip`（ADR-0060），确保底座满足 `stable_shape` 24 态图元恒定门禁；
   - **动态解绑与冲突边界**：`CommandId` 被解绑时，普通宿主中的 `ShortcutHint` 与 `ViewBuilder::tooltip_for_command` 静默折叠不占位；冲突高亮仅呈现在 `ShortcutManager` 与 `HotkeyInput`。

4. **全仓迁移与无障碍契约**：
   - 无论处于全称、紧凑符号或鼠标微图元形态，均由展示 IR 自动生成完整可读的英文 `A11yNode` 文本（覆盖键位、连击顺序、鼠标按键与触发时机）；
   - 第一梯队全量迁移现有 10 处快捷键展示（`Menu` / `ContextMenu`、`TrayMenu`、`CommandPalette`、`Tooltip` / `RichTooltip`、`ShortcutManager`、`ShortcutBar`、`HotkeyInput`、`Settings` 下拉菜单、`CanvasToolbar`、`ShortcutKeyVisual`），并补齐 `SplitMenuFlyoutItem`、`ListBox` / `TreeView` 及 `NavigationViewItem` / `Toolbar` / `Button` 的 ToolTip 快捷键一等接入。

## Considered Options

- **继续在各宿主内用 `Option<String>` 手工拼接并沿用 `ShortcutKeyVisual`**：无法解决改键联动、窄宽重叠、ToolTip 鼠标穿透语义冲突及平台方言分裂，予以否决。
- **在极窄菜单/列表下继续无限截断左侧主文案以保全完整快捷键**：导致用户无法识别选项本身含义，体验恶劣，予以否决。
- **仅靠字符串长度估算宽度与视口断点隐藏**：非等宽/CJK 字符下易错位且与容器宽度脱节，予以否决。

## Consequences

- `CommandRegistry` 改键后，全仓菜单、命令面板、列表、ToolTip 与底部提示栏自动同步刷新；
- 所有快捷键展示控件与宿主均可通过 `unbound-headless`（`Harness::assert_clean`）、`fluent_conformance`、`stable_shape` 与 `OffscreenTestHarness` 四级接缝完成无假绿验收。
