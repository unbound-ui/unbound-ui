# ADR-0046: 统一快捷键引擎、全维度触发时机与内置快捷键管理面板

Status: accepted

## 背景

`unbound-ui` 此前虽已在 `unbound-input` 与 `unbound-widgets` 中零散存在 `Keymap`（仅支持 `action: u64`、扁平 `context: Option<&'static str>` 与最多 2 步键盘序列）、`PointerButton`、`HotkeyInputState`、`KeybindingManagerState` 与 `CommandPalette`，但彼此并未打通，导致三个核心短板：

1. **内置组件与宿主快捷键割裂**：内置组件（如 `TextInput`、`TreeView`、`TabView` 等）仍各自硬编码键盘判断，宿主无法统一改键，且改键后 `CommandPalette` / `ShortcutBar` / `unbound-agent` 无法同步感知。
2. **输入设备与触发维度受限**：`Keymap` 仅覆盖键盘，无法表达 Blender 风格的鼠标全按键、滚轮组合以及按下（Press）、弹起（Release）、单击（Click）、双击（DoubleTap）、长按（Hold）、拖拽（Drag）与 N 步序列（如 VSCode `Ctrl+K, Ctrl+M`）的多态触发。
3. **缺少开箱即用的可视化管理控件**：宿主应用即使想提供“查看/搜索/录制/改键/冲突处理/重置快捷键”界面，也只能自行拼接状态机与 UI。

## 决策

1. **统一命令目录（`CommandRegistry`）与语义化上下文冒泡**：
   - 建立中心化 `CommandRegistry`，内置组件与宿主应用均以稳定语义 `CommandId`（如 `unbound.text_input.copy`）注册命令元数据、分组与默认绑定；多实例场景（如多个 `TextInput`）共享同一 `CommandId`，由运行时**快捷键上下文栈（`ShortcutContextStack`）**按命中/焦点链路（如 `Global → Window → Pane → TextInput`）由内向外冒泡，将命令精准派发给当前焦点实例，并保留组件原有手动事件 API 向后兼容。
   - 明确术语边界：**`快捷键上下文（Shortcut Context）`** 专指焦点与命中冒泡链，与负责 UI 节点 ID 哈希的 `unbound_app::KeyScope` 严格区分。

2. **跨设备统一输入源与 N 步序列（`InputKey` / `InputChord`）**：
   - 将键盘全按键（字符键、具名控制键、`F1`–`F24`、独立修饰键自身触发）、鼠标全按键（`Left` / `Right` / `Middle` / `X1` / `X2` / `Other(u16)`）与滚轮方向（上/下/左/右）统一收敛为 `InputKey`，搭配 `ctrl` / `shift` / `alt` / `meta` 组成 `InputChord`。
   - 将绑定步骤从固定 2 步升级为 `SmallVec<[InputChord; 4]>` 有序序列（单步零堆分配），支持 VSCode 式 `Ctrl+K, Ctrl+M` 及多步序列，配套 `sequence_window` 超时回退与 `Esc` 立即退出挂起态。

3. **Blender 级全维度触发时机、按需零延迟仲裁与生命周期不变量**：
   - 绑定原生支持 7 种 `TriggerPhase`：`Press`（按下即发）、`PressRepeat`（按下连发）、`Release`（弹起）、`Click`（位移阈值内按下并弹起）、`DoubleTap`（时间窗内连按两次）、`Hold`（按住超过长按阈值）、`Drag`（按下并移动超过拖拽阈值，可选方向）。
   - **零延迟快速路径**：若某输入在当前活跃上下文栈中只存在无竞争的 `Press` 绑定，按下瞬间 0ms 立即派发；仅当同一输入在同一（或冒泡重叠）上下文同时存在竞争阶段（如 `Click` vs `Hold` 或 `Press` vs `DoubleTap`）时，才启用时间窗/位移阈值消歧。
   - **连发隔离与拖拽/移动接入**：键盘分发区分系统连发标记（`is_key_repeat()`），连发事件路由至 `ShortcutInputEvent::Repeat` 而非 `Press`，避免系统连发误触多次 `Press` 或干扰 `Hold` / `PressRepeat`；指针移动事件持续喂入 `ShortcutInputEvent::Move`，既打通 `TriggerPhase::Drag`，又在按住期间一旦超出 `click_slop` 即标记 `exceeded_click_slop`，防止拖出目标后再拖回原点误触发 `Click`。
   - **释放态按主键清理活跃按压**：`ShortcutEngine::handle_release` 按主键（`active.chord.key == chord.key`）定位并清理 `active_press`，不再要求释放瞬间的修饰键位与按下时全等（派发结果保留按下时锁定的完整 `active.chord`），彻底消除“先松修饰键、再松主键”导致的活跃按压泄漏与幽灵 `Hold`。
   - **窗口失焦全清瞬态**：窗口失去操作系统激活态（`WindowFocused(false)`）时，运行时调用 `ShortcutEngine::clear_transient()` 一次性清空全部瞬态（活跃按压、待定连击与多步序列），取代仅清空待定序列的旧路径，杜绝切窗后残留幽灵长按或超时回落误触发。

4. **鼠标与滚轮快捷键接入 `InputArbiter`、指针命中目标上下文与安全护栏**：
   - **IME 与文本隔离**：IME 组合态（`is_composing` / `ime_preedit_active`）屏蔽所有键盘、鼠标与滚轮快捷键匹配；焦点处于文本输入上下文时，裸字符与 `Shift+字符` 优先喂给文本输入，仅放行含修饰键组合或明确允许的控制键。
   - **鼠标与滚轮统一接入 `InputArbiter`（命中即零透传）**：解除旧实现“仅未命中任何 UI 节点时才触发鼠标快捷键”的硬门控；鼠标按下、移动、释放与滚轮事件统一经 `InputArbiter`（`PointerArbiterSnapshot` / `PointerArbitrationDecision::{HotkeyRecording, ShortcutMatch, NormalDispatch}`）仲裁，将当前活跃的 `FocusScope` 快捷键上下文栈与最内层的指针命中目标上下文合并后馈送给 `ShortcutEngine`。任何鼠标或滚轮事件一旦被快捷键引擎命中执行，必须立即停止传播（并记录已消费鼠标按键同步截断释放态），严禁继续透传至挂载控件、应用层原始指针回调或触发中键自动滚动（详见 [ADR-0055](0055-browser-style-middle-mouse-auto-scroll.md) 与 [ADR-0087](0087-desktop-focus-and-input-arbitration-architecture.md)）。
   - **指针命中目标上下文（`PointerTargetContext`）与目标锁定**：`unbound-input` 提供 `PointerTargetContext { context, target_node }`、`pointer_target_contexts::TAB_ITEM`（`"TabItem"`）及 `ShortcutContextStack::with_pointer_target` / `resolve_target_with_pointer`，运行时通过 `ViewBuilder::register_pointer_target_context` 为命中节点声明指针目标上下文（压入上下文栈最内层，优先于焦点栈匹配）。内置命令目录新增语义独立的 `builtin_commands::TAB_CLOSE_TARGET`（`"unbound.tab_view.close_target"`，上下文 `TabItem`，默认绑定 `MouseMiddle` + `TriggerPhase::Click`，与默认 `Ctrl+W` 关闭当前激活标签的 `TAB_CLOSE` 解耦），统一覆盖水平 `Tabs` 与垂直 `WorkspaceShell` 标签栏：按下命中可关闭标签时锁定目标身份（`locked_pointer_target`）并抑制中键自动滚动，绝不在按下阶段关闭；仅在松手未拖拽（`!exceeded_click_slop` 且仍在 `click_slop` 内）且释放点仍命中同一锁定目标时，发出唯一一次携带 `target` 的 `AppEvent::Command`。
   - **热键控件鼠标/滚轮录制与左键保护**：热键录制态在 `InputArbiter` 中享有 Step 1 最高优先级；通过 `InputArbiter::allows_hotkey_pointer_record` 允许直接录制全部非左键（中键、右键、侧键等）、带修饰键的左键组合以及全部滚轮方向，裸左键留给控件自身交互（切换录制态、点击清除按钮或点击外部失焦）。`ShortcutManager` 禁止在 `Global` 上下文绑定无修饰键的 `MouseLeft` 单击/按下，防止用户误改键锁死界面；录制器保留 `Esc` 取消、`Backspace`/`Delete` 清除及系统保留键拦截。

5. **增量覆盖表（`KeymapOverrides`）与托管持久化边界**：
   - 框架仅维护可序列化的增量 `KeymapOverrides`（记录修改、解绑与重置）及变更回调，不硬编码本地配置文件路径，由宿主决定存储后端（JSON/TOML/云同步等）。

6. **分级冲突检测与内置 `ShortcutManager` 可视化面板**：
   - 同上下文（含冒泡覆盖）且同序列下，互斥阶段判为**硬冲突**（提示取消 / 替换 / 保留），互补阶段（如 `Click` + `Hold` + `Drag` 共存，或单键兼作序列前缀）判为**可共存提示**。
   - 将 `KeybindingManagerState` 与 `HotkeyInput` 升级并整合为开箱即用的 `ShortcutManager` 控件（支持命令搜索、按键反查、键鼠/滚轮录制、触发时机选择、`+ 序列` 追加、上下文/设备筛选、单条与全局恢复默认及完整 `unbound-a11y` 语义）。
   - `CommandPalette`、`ShortcutBar` 与 `unbound-agent` 统一从 `CommandRegistry + Keymap` 派生展示与动作发现，彻底消除多份真相对不齐的问题。

## 权衡与备选方案

- **维持键鼠分离与固定 2 步键盘序列**：无法统一表达 `Ctrl+RightClick`、`MiddleDrag`、`Shift` 双击与多步序列，且会在 `unbound-input` 内积累两套平行状态机，故否决。
- **保留运行时硬编码标签中键关闭旁路并限制鼠标快捷键仅在空白区生效**：无法支持用户改键或解绑、难以统一覆盖垂直标签栏且容易与下游指针监听产生双触发，同时导致光标悬停控件时鼠标/滚轮快捷键失效，故全面收口至 `InputArbiter` + `PointerTargetContext` + `TAB_CLOSE_TARGET`。
- **所有触发统一等待双击/长按窗口后再派发**：虽状态机更简单，但会给高频编辑和视口交互带来 200ms+ 不可接受延迟，故采用“无竞争零延迟 + 竞争时按需仲裁”。
- **框架内置配置文件读写**：不同宿主的配置目录、同步策略与格式各异，强行写死路径会破坏跨平台与嵌入式集成，故仅提供可序列化增量覆盖表与回调。

## 影响

- `unbound-input`、`unbound-app`、`unbound-widgets`（`HotkeyInput`、`ShortcutBar`、`CommandPalette`、`ShortcutManager`、`Tabs` 等）与 `unbound-agent` 共享同一套 `CommandRegistry + Keymap + PointerTargetContext` 真相源。
- `GLOSSARY.md` 已同步更新对应术语定义。
