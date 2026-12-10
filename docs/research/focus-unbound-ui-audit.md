# `unbound-ui` 现有焦点、浮层、多窗与快捷键管线盘点

> 调研日期：2026-12-11
> 关联寻路地图：`unbound-ui/unbound-ui#1116`
> 关联研究工单：`unbound-ui/unbound-ui#1117`
> 源码基线：`origin/main`（commit `1345a34`）

本文基于 `crates/unbound-input`、`crates/unbound-widgets`、`crates/unbound-app`、`crates/unbound-workspace`、`crates/unbound-devtools` 与 `crates/unbound-a11y` 的一手源码，系统盘点 `unbound-ui` 现有焦点、浮层、多窗与快捷键管线的真实实现与现存缺口，作为后续焦点架构演进的事实基线。

---

## 1. `unbound-input` 焦点状态机与快捷键层盘点

### 1.1 `FocusManager` 核心类型与现有能力

`crates/unbound-input/src/focus.rs` 刻意保持仅操作 `u64` 节点 ID，不依赖 `unbound-widgets` 或场景树（`crates/unbound-input/src/focus.rs:7-10`）。其核心数据结构与能力如下：

| 类型 / 方法 | 源码位置 | 现有能力 |
| --- | --- | --- |
| `FocusKey` | `crates/unbound-input/src/focus.rs:23-30` | 仅定义 `Tab`、`ShiftTab`、`Escape` 三个焦点导航键 |
| `RovingOrientation` / `FocusGroupMode` / `RovingKey` / `FocusGroup` / `RovingRegistry` | `crates/unbound-input/src/focus.rs:34-257` | 支持 `Linear(Horizontal/Vertical/Both)`、`Grid { columns }`、`Tree`（仅 `Up`/`Down`/`Home`/`End`，`Left`/`Right` 返回 `None`）三种漫游分组导航，支持 `wrap` 回绕 |
| `FocusCause` | `crates/unbound-input/src/focus.rs:265-282` | 区分 `Pointer`、`Keyboard`、`TextEntry`、`Programmatic`；`reveals_ring()` 仅对 `Keyboard \| TextEntry` 返回 `true` |
| `FocusConfig` | `crates/unbound-input/src/focus.rs:286-289` | 仅包含 `ring_on_pointer: bool` |
| `FocusManager` | `crates/unbound-input/src/focus.rs:293-501` | 持有线性 `order: Vec<u64>`、`focused: Option<u64>`、`visible: bool`、单层 `trap: Option<Vec<u64>>`、`roving: RovingRegistry`；提供 `set_order`（去重 + 不可达焦点清理）、`focus`、`blur`、`step`、`handle_key`、`handle_roving_key`、`set_trap` / `clear_trap` / `is_trapped` |

### 1.2 `FocusManager` 现存缺口

1. **`focus()` 不校验可达性与陷阱边界**：`FocusManager::focus`（`crates/unbound-input/src/focus.rs:389-393`）直接写入 `self.focused = Some(key)`，既不校验 `self.order.contains(&key)`，也不校验 `self.is_trapped(key)`。任何外部调用（如指针点击或延迟聚焦）都可能将焦点设到未挂载节点或活跃 `FocusTrap` 之外。
2. **单层 `trap` 无栈语义，且空陷阱与 `set_order` 行为不一致**：`trap` 仅为单层 `Option<Vec<u64>>`（`crates/unbound-input/src/focus.rs:297`），嵌套模态只能依赖外部重算覆盖；当安装空陷阱 `set_trap([])` 时，`set_trap` 会保留原焦点（`crates/unbound-input/src/focus.rs:452`），但下一帧调用 `set_order` 时 `is_reachable`（`crates/unbound-input/src/focus.rs:485-490`）因 `trap.contains(&key) == false` 会直接将焦点清零。
3. **`FocusGroup` 与 `Tab` 顺序割裂，且全仓内置控件零接入**：
   - `FocusGroup` 仅响应方向键（`handle_roving_key`，`crates/unbound-input/src/focus.rs:335-343`），未与 `order` 联动。若成员全部加入 `order`，`Tab` 会逐个遍历每个成员而非跳过整个分组（违背 WAI-ARIA roving tabindex 语义）；若成员不加入 `order`，下帧 `set_order` 又会将其判定为不可达而清空焦点。
   - `ViewBuilder::register_focus_group` 仅在 `crates/unbound-app/src/lib.rs:5540` 定义，全仓内置控件中没有任何调用点。
4. **`FocusCause::TextEntry` 从未被运行时使用**：`crates/unbound-app` 中指针聚焦一律传 `FocusCause::Pointer`（`crates/unbound-app/src/lib.rs:20111, 21597`），程序化聚焦传 `FocusCause::Programmatic`（`crates/unbound-app/src/lib.rs:15224`、`crates/unbound-app/src/dialogs.rs:1337`、`crates/unbound-app/src/overlay_manager.rs:416`），文本输入框点击后需靠控件自身判断渲染插入符，无法复用统一的 `focus_visible` 策略。
5. **缺少高级焦点模型原语**：无焦点作用域树（FocusScope / `focus-within` 祖先查询）、无焦点历史/自动归还栈、无 `tab_index` 优先级或 `skip_tab`（仅程序化可聚焦但不可 Tab 到达，类似 HTML `tabindex="-1"`）、无 Focus/Blur/FocusIn/FocusOut 生命周期事件回调。

### 1.3 输入与快捷键模块双轨并存及仲裁器悬空

- **旧 `Keymap`**（`crates/unbound-input/src/keymap.rs:123-262`）：仅支持键盘 `KeyChord`、最多 2 步序列、单字符串上下文 `Option<&'static str>`，无阶段仲裁。
- **新 `ShortcutEngine<A>` + `CommandRegistry`**（`crates/unbound-input/src/shortcut.rs:866-1300`、`crates/unbound-input/src/commands.rs:750-837`）：支持跨设备 `InputChord`（键盘/独立修饰键/鼠标按键/滚轮）、N 步 `InputSequence`、7 种 `TriggerPhase`（`Press` / `PressRepeat` / `Release` / `Click` / `DoubleTap` / `Hold` / `Drag`）、多层 `ShortcutContextStack` 以及裸字符文本隔离辅助函数 `should_isolate_for_text_input`（`crates/unbound-input/src/commands.rs:823-837`）。
- **`InputArbiter` 未接线**：`crates/unbound-app/src/input_arbiter.rs:16-127` 定义了 8 级严格全序键盘优先级仲裁器（`DockDrag` > `Marquee` > `Modal` > `HotkeyRecording` > `ImePreedit` > `WindowOverlay` > `TextInputProtected` > `ShortcutStack` > `PageDefault`），并通过 `lib.rs:219` 和 `prelude.rs:21` 导出，但**全仓运行时代码零调用**，仅存在模块内部单元测试。

---

## 2. `unbound-widgets` 与 `unbound-app` 焦点采集、同步与生命周期

### 2.1 每帧 `ViewBuilder` / `SceneCollector` 采集与同步链路

1. **控件产出**：
   - `WidgetOutput` 暴露 `focusable: bool` 与 `sub_focus_order: SmallVec<[u64; 4]>`（`crates/unbound-widgets/src/lib.rs:2078-2080, 2126-2139`）；
   - `OverlaySurface` 暴露 `focus_order: SmallVec<[u64; 4]>`（`crates/unbound-widgets/src/lib.rs:1807, 1967-1970, 2015-2019, 2048-2050`）。
2. **场景收集**：`SceneCollector` 每帧重置 `focus_order: Vec<u64>`（`crates/unbound-widgets/src/lib.rs:2494, 2562`），按收集顺序追加主树节点（`crates/unbound-widgets/src/lib.rs:3134-3139`）与浮层节点（`crates/unbound-widgets/src/lib.rs:3415-3417`）。布局回滚时会通过 `collector.focus_order.truncate(focus_before)` 与 `focus_groups.truncate(...)` 同步截断（`crates/unbound-app/src/layout_pending/mod.rs:231, 359`、`crates/unbound-app/src/lib.rs:6618, 6640`）。
3. **帧末同步**：`AppRuntime` 在单帧视图构建与布局收集全部结束后执行焦点同步（`crates/unbound-app/src/lib.rs:18187-18198`）：
   - `self.focus.set_order(self.collector.focus_order.iter().copied())`（**返回值被丢弃**）；
   - `self.focus.clear_groups()` 并注册本帧 `focus_groups`；
   - 消费 `self.pending_focus_request.take()` 并调用 `self.focus.focus(key, cause)`；
   - 调用 `self.sync_focus_context()`（`crates/unbound-app/src/lib.rs:22161-22164`），仅同步 `ctx.focused` 与 `ctx.focus_visible`。

### 2.2 延迟聚焦（Deferred Focus）与节点卸载的实际表现及缺陷

- **`request_focus` / `request_blur` 机制**（`crates/unbound-app/src/lib.rs:1512-1514, 22025-22038`）：
  - 应用在 `reduce` 中设置 `ctx.request_focus = Some((key, cause))`。
  - `dispatch` 收尾时检查 `self.focus.order().contains(&key) && self.focus.is_trapped(key)`（`crates/unbound-app/src/lib.rs:22026`）：若满足则立即聚焦；否则暂存到 `self.pending_focus_request`，待下一帧布局 `set_order` 后补发。
  - 若设置 `ctx.request_blur = true`，立即 `focus.blur()` 并清空 `pending_focus_request`（`crates/unbound-app/src/lib.rs:22035-22038`）。
- **现存缺陷**：
  1. **延迟聚焦补发绕过可达性与陷阱校验**：帧末 `crates/unbound-app/src/lib.rs:18193-18195` 直接 `self.focus.focus(key, cause)`，不再检查 `order().contains(&key)` 或 `is_trapped(key)`。若目标节点下一帧仍未挂载，会制造 1 帧幽灵焦点；若存在活跃模态陷阱，甚至可直接穿透 `FocusTrap`。
  2. **1 帧视觉相位差**：帧末应用 `pending_focus_request` 时本帧图元池已经收集完毕，且未自动触发 `DirtyFlags::PAINT` 或二次重绘，焦点环/插入符要到再下一帧交互或刷新才可见。
  3. **节点卸载静默清零**：当聚焦节点从视图树卸载时，`set_order` 返回 `true` 并将焦点置 `None`（`crates/unbound-input/src/focus.rs:359-364`），但 `crates/unbound-app/src/lib.rs:18187-18188` 忽略返回值——无 `FocusChanged` / `Blur` 事件派发，无相邻/父节点回退策略，也未向无障碍树同步（`crates/unbound-a11y/src/lib.rs:838` 的 `set_focus` 未接入 `sync_focus_context`）。
  4. **无焦点变更事件**：`AppEvent` 中不存在 `FocusChanged` / `FocusIn` / `FocusOut` 变体，控件无法在失焦时自动提交编辑（例如行内编辑失焦保存需依赖外部点击特判，如 `crates/unbound-app/src/lib.rs:15605-15670` 针对 `AddressBar` 与 `SearchBox` 的硬编码失焦处理）。

### 2.3 复合控件聚焦模式现状

全仓多数复合控件并未采用 `sub_focus_order` 或 `FocusGroup`，而是「单根 `focusable` + 内部自管子焦点状态」：

| 控件 | 源码位置 | 实际聚焦实现 | 局限 |
| --- | --- | --- | --- |
| `TextInput` | `crates/unbound-widgets/src/text_input.rs:1370` | 单节点 `focusable: !state.disabled` | 点击以 `FocusCause::Pointer` 聚焦，依赖控件自身根据 `state.focused` 绘制光标 |
| `AddressBar` | `crates/unbound-widgets/src/address_bar.rs:1594, 2077-2084, 4666` | 单根 `focusable: !control.disabled`，内部自管 `editing`、`search_focused`、`inline_search.focused`、`path_search.focused` | 路径编辑、面包屑与内联搜索共享同一个 `FocusManager` 键，无法通过 Tab 在子区域间自然流转，外部点击失焦靠 `AppRuntime::pointer_down` 特判（`crates/unbound-app/src/lib.rs:15605-15639`） |
| `Combobox` | `crates/unbound-widgets/src/combobox.rs:575, 637` | 单根 `focusable: !control.disabled`，未填 `sub_focus_order` | 下拉候选项不进入 `FocusManager`，由 `ComboboxState` 自管高亮索引 |
| `TreeView` | `crates/unbound-widgets/src/tree_view.rs:369, 1915, 1994, 2015` | 顶层容器 `focusable: !disabled`，行节点不入 `FocusManager`（部分辅助输出 `focusable: false`），由 `TreeViewState.focused: Option<u64>` 自管 | 未接入 `FocusGroupMode::Tree` / `RovingRegistry` |
| `SplitPane` | `crates/unbound-widgets/src/split_pane.rs:786, 851` | 分割条 `focusable: !disabled`（部分形态 `focusable: false`） | 仅分割条本身可聚焦；为防子区方向键冒泡误调分隔条，`AppRuntime` 在 `lib.rs:21826-21827` 强制限制仅 `ctx.focused == Some(target_key)` 才投递 `KeyDown` |
| `SearchBox` | `crates/unbound-app/src/lib.rs:21587-21595` | 指针点击子热区时由 `AppRuntime` 硬编码将 `focus_target` 归并回宿主 `SearchBoxDesc` | 缺乏通用的声明式「焦点委托（focus delegation）」协议 |
| 少数使用 `sub_focus_order` 的控件 | `password_box.rs:546`、`toggle_split_button.rs:718-719`、`vertical_tab_strip.rs:542-969, 1035`、`tab_actions_flyout.rs:902, 1228`、`workspace_spaces_flyout.rs:668, 912` | 将内部按钮/行节点注册进 `sub_focus_order` 或 `overlay.focus_order` | 覆盖率极低，且未与 `FocusGroup` 组合使用 |

---

## 3. 文本输入 / IME 与 `is_focused_text_editable()` 拦截链路

### 3.1 完整键盘与文本/IME 事件管线

平台按键到应用归约的完整链路如下（`crates/unbound-app/src/window_host_core.rs:145-162` → `crates/unbound-app/src/lib.rs:16318-16593`）：

1. **平台分发与文本补发**（`crates/unbound-app/src/window_host_core.rs:145-162`）：
   - 先调用 `runtime.key_with_repeat_consumed(app_k, pressed, modifiers, repeat)`；
   - 仅当 `pressed && !consumed && !runtime.ime_preedit_active()` 且 `platform_key_text_input`（非 Ctrl/Alt/Meta 且非控制字符，`window_host_core.rs:128-139`）返回 `Some(text)` 时，再补发 `runtime.text(text)`。
2. **`key_inner_with_consumed` 内部优先级链**（`crates/unbound-app/src/lib.rs:16318-16593`）：
   - **Step 0**：DevTools 全局热键（`F12` / `Ctrl+Shift+I` / `Meta+Alt+I` / `Ctrl+Shift+C`）→ `PerformanceMonitor`（默认 `F9`）→ `handle_devtools_key`（`lib.rs:16330-16369`）。
   - **Step 1**：`AutoScroll` / `Marquee` 的 `Esc` 取消（`lib.rs:16370-16379`）。
   - **Step 2（阶段 1 浮层 Esc 前置拦截）**：若焦点不在顶层可 `Esc` 关闭的浮层子树内（或无焦点），由 `OverlayManager::handle_escape` 提前退栈并短路返回（`lib.rs:16384-16398`）。
   - **Step 3（阶段 1.5 上下文菜单滑块）**：方向键步进嵌入式滑块并短路（`lib.rs:16402-16409`）。
   - **Step 4（阶段 2 聚焦节点逻辑父链冒泡）**：若存在 `ctx.focused` 且未被 `window_content_overlay.blocks_workspace_key()` 遮蔽（或焦点位于 `PORTAL_ROOT` / `z_index >= PORTAL_Z_BASE` 内），沿 `ancestors_of(focused_key)` 冒泡 `AppEvent::Key`（`lib.rs:16416-16467`）。在 `dispatch` 内，仅当 `ctx.focused == Some(target_key)` 时投递给 `mounted_widgets`（`lib.rs:21826-21828`）；若任意一层返回 `Propagation::Stop`，立即短路返回 `consumed = true`。
   - **Step 5（兜底 Esc & 焦点导航）**：未消费时依次尝试 `OverlayManager::handle_escape`（`lib.rs:16470-16479`）→ `ScaleOsd` Esc（`lib.rs:16480-16486`）→ `FocusManager::handle_key`（`Tab`/`ShiftTab`/`Esc`）或 `handle_roving_key`（方向键/`Home`/`End`）（`lib.rs:16487-16514`）。
   - **Step 6（双轨快捷键引擎）**：
     - 先查新 `ShortcutEngine`（`lib.rs:16518-16539`），前提为 `!should_isolate_for_text_input(input_chord, self.ctx.ime_preedit_active, &self.shortcut_context_stack)`；命中即短路返回 `consumed = true`。
     - 再查旧 `Keymap`（`lib.rs:16543-16552`），仅判断 `!self.ctx.ime_preedit_active`；命中即短路返回 `consumed = true`。
   - **Step 7（无焦点兜底广播）**：若从未派发给应用且未被 `window_content_overlay.blocks_unfocused_keys()` 阻断，派发一次无 `event_target` 的 `AppEvent::Key`（`lib.rs:16569-16580`）。
3. **IME 管线**（`crates/unbound-app/src/lib.rs:16728-16744, 21949-22009`）：
   - `AppRuntime::ime` 更新 `self.ctx.ime_preedit_active = update.enabled && !update.preedit.is_empty()`（`lib.rs:16741`）。
   - `AppEvent::Ime` 优先交由聚焦的 `mounted_widgets` 消费；消费后按 ADR-0011 吸收事件，若为未绑定 `form_bindings` 的 `commit` 则转派一次 `AppEvent::Text`（`widget_consumed == true`）通知宿主同步（`lib.rs:22000-22009`）。
   - 宿主窗口层在 `window_runner.rs:3271-3276` 与 `multi_window.rs:6743-6748` 通过 `is_text_input_focused(&runtime)` 开关原生 `window.set_ime_allowed(ime_needed)` 并同步 `focused_ime_cursor_area`。

### 3.2 `is_focused_text_editable()` 的实现与现存局限

`AppContext::is_focused_text_editable()`（`crates/unbound-app/src/lib.rs:3773-3850`）组合了四层判断：① `ime_preedit_active || text_input_key_context`；② 排除 `readonly_text_widget_keys`（每帧从 `mounted_widgets` 按具体 `Desc` 类型 `downcast_ref` 收集，`lib.rs:22309-22350`）；③ 命中 `text_editable_widget_keys`；④ 回退遍历 `widget_state` 中 13 种内置文本/编辑控件状态。

**核心局限与断链**：
1. **未接入快捷键隔离链路**：`is_focused_text_editable()` 目前**仅用于平台 IME 开关/候选框定位**（`window_runner.rs:185, 259, 3271`、`multi_window.rs:6743`）及应用手动查询，**未被 `key_inner_with_consumed` 用于保护文本输入**。
2. **`ShortcutEngine` 文本隔离与聚焦状态脱节**：`should_isolate_for_text_input`（`crates/unbound-input/src/commands.rs:823-837`）只看 `shortcut_context_stack.is_text_input_active()`，而运行时从未随 `is_focused_text_editable()` 自动压栈/出栈 `"TextInput"` 上下文。由于普通可打印字符在 `AppEvent::Key` 阶段不被文本控件消费（等 `window_host_core.rs:159` 补发 `runtime.text`），若应用未手动维护 `shortcut_context_stack`，任何单键字母快捷键都会在 `lib.rs:16518-16538` 抢先截胡并令 `consumed = true`，导致输入框打不出该字符。
3. **旧 `Keymap` 完全无文本保护**：`lib.rs:16543-16552` 仅检查 `!ime_preedit_active`，既不看 `is_focused_text_editable()` 也不看 `shortcut_context_stack`。
4. **双份判定口径不一致**：`window_runner::is_text_input_focused`（`crates/unbound-app/src/window_runner.rs:184-216`）在调用 `is_focused_text_editable()` 后又回退检查 `mounted_widgets`，其中 `TextAreaDesc`（`window_runner.rs:201-202`）未检查 `read_only` / `disabled` 即直接返回 `true`，与 `lib.rs:22333-22338` 矛盾。
5. **硬编码白名单不可扩展**：依赖对内置 `Desc` / `State` 的逐一 `downcast_ref`，应用自定义文本编辑控件无法声明自身可编辑性。

---

## 4. `OverlayManager`、`unbound-workspace`、`devtools_host` 与多窗焦点交互及冲突点

### 4.1 `OverlayManager`（模态弹窗 / 右键菜单 / Popover / Tooltip）

`OverlayManager`（`crates/unbound-app/src/overlay_manager.rs:16-421`）同时封装了 `OverlayStack`（`crates/unbound-widgets/src/overlay.rs:1178-1415`，管几何、轻关闭、`focus_scope`）与 `OverlayHub`（不依赖焦点链的确定性 `Esc` 退栈表），并用 `return_focus: Vec<(u64, Option<u64>)>` 记录触发前焦点。

**现存冲突点**：
1. **声明式关闭不恢复焦点**：通过 `close()`、`handle_pointer_down*()`、`handle_escape*()` 关闭浮层时会调用 `restore_and_sync`（`overlay_manager.rs:410-420`）；但当应用在下一帧停止声明浮层（如点击弹窗「确定」按钮将 `open = false`）时，`sync_declared_overlays`（`overlay_manager.rs:372-384`）直接 `self.return_focus.retain(...)` 丢弃记录，**不恢复触发元素焦点**。
2. **`restore_and_sync` 未校验目标存活且丢弃原 `FocusCause`**：`overlay_manager.rs:414-418` 仅检查 `focus.is_trapped(target)` 而不检查 `focus.order().contains(&target)`，且固定使用 `FocusCause::Programmatic`（键盘触发打开的模态框关闭后焦点环消失）。
3. **指针点击可绕过模态 `FocusTrap`**：`AppRuntime` 在 `crates/unbound-app/src/lib.rs:21596-21600` 处理 `PointerDown` 聚焦时仅检查 `self.focus.order().contains(&focus_target)`，**未检查 `self.focus.is_trapped(focus_target)`**。此外，标准模态弹窗在声明期即调用 `self.focus.focus(scoped_init, FocusCause::Programmatic)`（`crates/unbound-app/src/dialogs.rs:1335-1338`），早于本帧 `set_order` 同步。
4. **窗口失焦未自动退栈轻关闭浮层与清理暂态**：`AppRuntime::set_window_focused(false)`（`crates/unbound-app/src/lib.rs:19255-19284`）仅清修饰键与指针捕获，**未调用已写好的 `dismiss_transient_overlays`**（`lib.rs:21171`），也未清理 `shortcut_engine.clear_transient()`、`keymap.clear_pending()` 与 `ime_preedit_active`。
5. **`WindowContentOverlay` 焦点隔离靠临时树遍历**：`lib.rs:16416-16437` 靠手写沿世界树向上查找 `NodeFlags::PORTAL_ROOT || z_index >= PORTAL_Z_BASE` 来判断是否允许聚焦节点接收按键，而非通过统一的焦点作用域/陷阱体系表达。

### 4.2 `unbound-workspace` 与 `workspace_shell`

- `unbound-workspace` 维护纯模型层的分屏焦点 `focused_group_id: NodeId`（`crates/unbound-workspace/src/docking.rs:314, 917, 986, 1058`、`crates/unbound-workspace/src/persistence.rs:224, 489`、`crates/unbound-workspace/src/spaces.rs:124, 216-220`）、方向聚焦命令 `FocusDirection(SplitDirection)`（`crates/unbound-workspace/src/command.rs:23`）以及跨窗空间互斥结果 `FocusExistingWindow(WindowId)`（`crates/unbound-workspace/src/spaces.rs:319, 662, 714`）。
- **现存割裂**：`workspace_shell.rs`（`1145, 2020, 3030, 4045, 4393` 等）完全依据 `workspace.focused_group_id()` 决定活动分屏高亮与命令目标，**与 `FocusManager` 的控件节点焦点没有双向同步机制**：
  - 切换 `focused_group_id`（点击标签或执行 `FocusDirection`）不会自动将 `FocusManager` 焦点迁移/恢复到目标分屏内的上次聚焦控件；
  - 通过 `Tab` 在 `FocusManager` 中跨越分屏边界移动焦点，也不会反推更新 `workspace.focused_group_id()`，容易出现「活动分屏高亮在 A，键盘焦点在 B」的分裂态。

### 4.3 `devtools_host` 与多窗口 / 无激活浮动窗

- **DevTools 独立布尔焦点体系**：`unbound-devtools` 刻意独立于主应用 `FocusManager`（`crates/unbound-devtools/src/lib.rs:3285, 3333`），自管 `panel_has_focus`、`search_focused`、`style_filter_focused`、`console_search_focused`、`vram.search_focused`（`crates/unbound-app/src/devtools_host.rs:1836, 1883-1896, 2236-2425, 2638-2642`）。
- **现存精确冲突与缺陷**：
  1. **停靠模式下 2 个搜索框漏接字符/IME 隔离**：`crates/unbound-app/src/lib.rs:16364-16368`（按键后是否放行给 `runtime.text`）与 `crates/unbound-app/src/lib.rs:16729-16739`（IME 隔离）仅检查了 `search_focused || style_filter_focused`，**遗漏了 `console_search_focused` 与 `vram.search_focused`**（而 `devtools_host.rs:2638-2641` 处理了全部 4 个），导致 Console/VRAM 搜索框在停靠模式下按键与 IME 行为失真。
  2. **点出面板失焦漏清 `console_search_focused`**：`crates/unbound-app/src/devtools_host.rs:1883-1896` 在点击页面区域退出 DevTools 焦点时重置了 `search_focused`、`style_filter_focused`、`vram.search_focused`，但**漏掉了 `console_search_focused`**。
  3. **停靠模式双焦点态**：点击 DevTools 面板将 `panel_has_focus = true`（`devtools_host.rs:1836`）时**不 `blur` 主应用 `FocusManager`**，导致主应用输入框光标/焦点环与 DevTools 输入框焦点同时显示。
  4. **独立 DevTools 窗口失焦与 IME 缺口**：独立窗口收到 `PlatformEvent::Focused(false)`（`devtools_host.rs:3137-3146`）仅清悬停键，不清理 `panel_has_focus` 与输入框焦点；且独立 DevTools 窗未接入 `set_ime_allowed` / 光标区域同步。
- **多窗口与无激活浮动窗**（`crates/unbound-app/src/multi_window.rs`、`crates/unbound-app/src/floating_host.rs`）：
  - 每个窗口独立持有 `AppRuntime`（独立 `FocusManager`、`OverlayManager`、`ShortcutEngine`），由 `MultiWindowRunner.focused_window_id`（`multi_window.rs:1104, 1829-1844, 5767-5782`）追踪系统激活窗。
  - 非标准角色且 `floating_policy.no_activate == true` 的浮动窗（拖拽幽灵窗、浮岛等，`floating_host.rs:27, 651, 746`）在收到平台 `Focused` 时强制执行 `set_window_focused(false)`（`multi_window.rs:5768-5772`）；在 Wayland 等不支持 `no_activate` 的平台会降级为 `no_activate: false`（`floating_host.rs:27, 685`）。
  - 跨窗口焦点切换时（`multi_window.rs:5767-5782`）未自动关闭失焦窗口内的轻关闭临时浮层，且缺少跨窗口模态阻塞与进程级全局焦点协调层。

---

## 5. 架构问题汇总（供后续寻路决策输入）

| 维度 | 核心痛点 | 直接影响 |
| --- | --- | --- |
| 焦点核心模型 | `FocusManager` 仅扁平 `order` + 单层 `trap`；`focus()` 不检可达性/陷阱；无焦点作用域树、无 `FocusChanged`/Blur 事件、无 Roving-Tab 集成 | 复合控件被迫各自手写子焦点状态，无法统一托管失焦提交、焦点归还与无障碍同步 |
| 帧同步与延迟聚焦 | `pending_focus_request` 帧末补发不检可达性/陷阱且有 1 帧视觉相位差；卸载静默清零 | 弹窗初始聚焦与动态挂载控件易出现幽灵焦点、1 帧闪烁或穿透陷阱 |
| 文本保护与快捷键 | `InputArbiter` 未接线；`ShortcutEngine` 与 `is_focused_text_editable()` 断链；旧 `Keymap` 无文本保护；`window_runner` 双份口径不一致 | 单键快捷键易截胡文本输入；维护成本高且第三方文本控件无法接入 |
| 浮层 / 工作区 / DevTools / 多窗 | 声明式浮层关闭不恢复焦点；指针点击可穿透 `FocusTrap`；`focused_group_id` 与 `FocusManager` 割裂；DevTools 4 个搜索框隔离与失焦清理多处漏项；窗口失焦未清暂态 | 多层交互叠合时出现双焦点、失焦不收起浮层、活动分屏与键盘焦点错位等隐患 |
