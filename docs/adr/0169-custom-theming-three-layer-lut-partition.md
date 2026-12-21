# ADR-0169：自定义主题三层纯数据外观契约与 512 项 GPU LUT 静态分区

- **状态**：已采纳（关联工单 `#2669`–`#2673`）
- **日期**：2026-12-21
- **交叉引用**：延伸 [ADR-0034](0034-theme-lut-transition-and-backdrop-sync.md)、[ADR-0113](0113-full-stack-accessibility-architecture-and-static-gate.md)、[ADR-0124](0124-global-selection-focus-outline-and-corner-unification.md)、[ADR-0165](0165-unified-focus-navigation-and-contract-gate.md)

## 背景

在框架支持内置多套 `ProductPreset` / `AccentBrand` 与 240ms Oklab LUT 主题过渡（[ADR-0034](0034-theme-lut-transition-and-backdrop-sync.md)）后，外部应用仍面临三类核心诉求：

1. **零预设残留的品牌视觉定制**：业务应用希望注入成对的自定义 Light / Dark 调色板并定义自有语义色槽位，同时绝不破坏系统高对比度无障碍底线。
2. **局部外观覆写与零渲染交互语义复用**：应用需要以极低开销覆写按钮、卡片、输入框等控件的语义色与几何参数，并在自绘控件中复用框架既有的指针/键盘/焦点环/无障碍交互核，而不被绑定到 Fluent 2 模板或引入额外布局/堆分配开销。
3. **严格守住 ABI 与 GPU 管线边界**：在不扩容 4 KiB RGBA16F GPU LUT、不破坏既有 `unbound-abi`（`ABI_VERSION = 4`）纯 POD 契约的前提下开放扩展能力。

## 核心决策

### 1. 三层纯数据外观契约与行为/外观硬隔离

外观定制严格分为职责正交的三层，全部基于纯数据值类型，与交互状态机硬隔离：

1. **Color LUT 层（`unbound-theme`）**：负责语义颜色令牌到线性 RGBA 颜色的映射、GPU 4 KiB LUT 打包与 Oklab 平滑过渡。
2. **控件外观层（`StylePatch` / `WidgetStyleDefaults`）**：负责 8 类核心基础控件的稀疏语义令牌与几何度量覆写。
3. **逃生舱层（`ViewBuilder::custom_layout_widget`）**：在 Taffy 求解出最终布局矩形后，通过只读 `CustomLayoutEmitContext::resolve_token` 解析标准令牌与 `Token::custom(...)`，配合 `Draw2dCommand` 完成完全自定义绘制。

### 2. `ControlBehavior` 零渲染纯函数交互核

- 在 `crates/unbound-widgets/src/control_behavior.rs` 沉淀 `ControlBehavior` 纯函数模块（**严禁复用 `Headless` 命名**，避免与 `unbound-headless` 测试运行器混淆）。
- 覆盖指针命中/悬停/按压/点击释放/移出取消/禁用拦截状态机、`Space`/`Enter` 键盘激活归一化（复用 `ActivationPolicy`）、声明式 `FocusVisualSpec` 生成与 AccessKit `Role`/`A11yActions` 声明。
- 硬约束：零 `Token` 依赖、零 `Draw2dCommand` 依赖、零额外 Taffy 布局节点、零闭包堆分配（全部为纯函数与 `Copy` 数据类型）。

### 3. 4 级确定性样式合并优先级与首批 8 控件范围

- `StylePatch`（`Clone + Copy + Default + PartialEq`）与 `WidgetStyleDefaults`（扁平 8 槽位，由 `Arc<WidgetStyleDefaults>` 共享持有，稳态帧零分配）提供 4 级确定性回退：
  1. 局部控件级 `StylePatch`（最高优先级，同字段冲突严格覆盖）
  2. 存量兼容覆写（如 `ButtonDesc::tokens_override`）
  3. 应用级全局默认表 `Arc<WidgetStyleDefaults>` 对应槽位
  4. Fluent 内置标准常量（最低优先级，零开销回退）
- 首批接入的 8 个核心控件：`Button`、`Checkbox`、`Switch`、`Radio`、`Segmented`、`Progress`、`Card`、`TextInput`。

### 4. `unbound-abi` 纯 POD 无闭包边界与 `Draw2dColor` 统一

- 保持 `crates/unbound-abi`（`ABI_VERSION = 4`）纯 POD、零闭包边界不变；本架构不对 `unbound-abi` 新增任何回调指针或动态样式对象。
- 在 `crates/unbound-widgets/src/draw_list.rs` 统一 `Draw2dColor`（同时承载 `Token` 与直接 RGBA8 字节色），使自定义绘制命令无缝兼容标准令牌、`Token::custom(...)` 与直接计算色值。

### 5. 成对 `CustomPaletteSet`、优先级与 `ThemeTransitionDriver` 集成

- `unbound_theme::CustomPaletteSet` 成对持有 `light: Palette`、`dark: Palette` 与可选 `high_contrast: Option<Palette>`。
- 严格优先级：`HighContrast`（系统或显式高对比度） > 应用自定义 `(Light, Dark)` > 框架预设（`ProductPreset` / `AccentBrand`）。当 `high_contrast` 为 `None` 且处于高对比度模式时，强制回退框架内置高对比度调色板。
- 与 `ThemePreference` 正交：自定义调色板激活期间，`AppContext::set_theme_preset` 与 `AppContext::set_accent_brand` 变更会被**暂存**（`stashed_preset` / `stashed_accent`），不会覆盖当前生效的自定义调色板；调用 `clear_custom_palettes` 后自动恢复生效。
- 每次设置、更新或清除自定义调色板均严格递增单调修订号 `custom_palette_revision: u64`，驱动 `ThemeTransitionDriver::sync_palette_at` 执行 240ms Oklab 过渡与透明云母校准。

### 6. 512 项 4 KiB GPU LUT 静态分区与 `selectable_text` 选区收敛

- 保持 `MAX_TOKENS = 512`、`LUT_BYTES = 4096`（RGBA16F）零扩容、零重排，划分为三个静态区间：
  - `0..=164`（`FRAMEWORK_STANDARD_START..=FRAMEWORK_STANDARD_END`）：框架既有标准语义令牌（严格冻结）
  - `165..=255`（`FRAMEWORK_RESERVED_START..=FRAMEWORK_RESERVED_END`，91 槽）：框架未来标准语义令牌预留区
  - `256..=511`（`CUSTOM_TOKEN_START..=CUSTOM_TOKEN_END`，256 槽）：应用级自定义语义令牌区，通过 `Token::custom(offset: u8)` 访问（`Token::custom(0) == 256`、`Token::custom(255) == 511`）
- `SelectableTextDesc` 默认选区高亮令牌由 `Token::ACCENT_SOFT` 收敛为语义更精确的 `Token::SELECTION`，确保自定义调色板覆盖选区色时全局一致生效。

## 已否决方案及原因

- **WinUI 3 全量替换式 `ControlTemplate`**：模板树膨胀、难以与声明式 Rust API 及既有布局/焦点/无障碍静态门禁保持单源一致，且违背轻量纯数据原则。
- **运行时 CSS / QSS 选择器引擎**：引入字符串匹配、层叠优先级调试黑盒与每帧重算开销，严重破坏零分配稳态帧目标。
- **`Box<dyn Fn>` 形态的 `StyleFn`**：破坏 `Copy` 与纯数据可比性，阻碍哈希缓存与跨帧差分，且难以进行静态校验。
- **栈式 `StyleScope` 隐式上下文**：产生隐式状态耦合与难以追踪的覆盖顺序，不如显式 `WidgetStyleDefaults` + 局部 `StylePatch` 的 4 级合并可预测。
- **跨 ABI 绘制回调**：破坏 `unbound-abi`（`ABI_VERSION = 4`）纯 POD 边界与宿主/客体进程或热重载安全性。

## 权衡与后果

- **收益**：在零 LUT 扩容、零 ABI 破坏、零稳态帧堆分配的前提下，为外部应用提供从品牌调色板、自定义令牌、8 类控件稀疏覆写到完全自绘逃生舱的完整定制链路，并通过 `ControlBehavior` 与 `HighContrast` 回退守住交互与无障碍底线。
- **约束**：`Token::custom(offset: u8)` 严格限制为 256 个槽位（`256..=511`）；超出 8 类首批控件范围的定制需通过 `custom_layout_widget` 或后续工单按需扩展 `WidgetStyleDefaults`。
