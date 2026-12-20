# ADR-0160：设置层级收口、独立设置卡治理、滑块零溢出包围盒与 `BuiltinExpander` 编译期穷举契约

- **状态**：已采纳（关联 Spec `#2488`、实现工单 `#2489` / `#2490`；注：`#2488` 标题原拟 `ADR-0159`，因 `origin/main` 已被画板世界契约 `ADR-0159` 占用，顺延为 `ADR-0160`）
- **日期**：2026-12-20

## 背景

在 Win11 设置界面持续演进过程中，实测与代码审查暴露出四类结构性问题：

1. **滑块旋钮边缘溢出裁剪**：当 `Slider` 处于最小值或最大值端点时，旋钮若未在轨道两端预留 `thumb_size / 2 + bleed`（`>= 1px`）的主轴两端（水平左右、垂直上下）安全内缩，会在 `CLIP` 容器或卡片边缘被轻微切边，破坏与 `ToggleSwitch`（`>= 42×22px`）对齐的零裁剪不变量。
2. **「常规与外观」页面信息密度与层级过flat**：同一分节内平铺超过 6 张卡片，且「外框主宽度 / 外扩贴合间距 / 焦点显示策略」三项同族精细调节参数直接裸露在顶层，挤占主干设置（主题、表面材质、强调色）的视觉权重。
3. **无间距多行 `card_surface` 滥用**：`background.rs` 与 `network.rs` 多处用无外框间距的 `card_surface` 堆叠多条独立设置行，导致相邻卡片融合成一整块（丢失严格 `3px` 外框间距），且部分行缺失单色 Fluent 线框图标，破坏 `59px` 左对齐基线。
4. **内置折叠卡分发脆弱**：`decoder.rs` 逐条手写 `if action_key == SETTINGS_EXPANDER_*_KEY` 字符串/常量分支，新增内置折叠卡时极易遗漏解码分支或 `is_builtin_expander_key` 判定，导致点击折叠头无响应。

## 核心决策

1. **滑块零溢出包围盒（`#2489`）**：
   - `Slider` 在轨道两端必须保留 `thumb_size / 2 + bleed`（`bleed >= 1px`）的水平内缩安全区，保证旋钮在极值、悬停与按下放大态下均不越出控件布局边界或被父容器 `CLIP` 裁剪。
2. **单节 `5–6` 卡上限与同族微调进折叠卡（`#2490`）**：
   - 设置页单个分节卡片数建议控制在 **`<= 5–6` 张**；超出时按语义拆分为多个 `SettingsPage::section(...)`。
   - **2 项及以上同族精细调节参数**（如 `appearance.rs` 的「外框主宽度 / 外扩贴合间距 / 焦点显示策略」）默认收起于 `SettingsExpander` 折叠卡中，头卡副标题展示实时紧凑摘要（如 `1.0px · 0.0px · 仅键盘触发`），搜索高亮命中任一子项时自动展开。
3. **禁止 `card_surface` 替代独立设置卡（`#2490`）**：
   - `card_surface` **仅允许**用于单行空态、纯文本提示或只读状态摘要容器（如 `prompts.rs`、`shortcuts.rs`、`system_and_permissions.rs` 中的 4 处单行摘要卡）。
   - 多条可交互配置项严禁塞入同一个 `card_surface`，必须拆分为独立 `SettingsCard`（`group.card(...)` / `group.card_highlighted(...)`），严守相邻卡片 **`3px`** 外框间距；同卡片或紧邻同组内严禁混排带图标行（`dx = 59px`）与无图标行（`dx = 17px`），统一补齐 `SettingsIconSlot::fluent(...)`。
4. **`BuiltinExpander` 编译期穷举防呆契约（`#2490`）**：
   - 在 `crates/unbound-settings/src/view/keys.rs` 引入 `pub enum BuiltinExpander` 覆盖全部 11 个内置折叠卡（`Accent`、`CornerSystem`、`OutlineFocus`、`Animations`、`FramePacing`、`NetworkAdvanced`、`NetworkMirrors`、`DragGuard`、`ReleaseNotes`、`ManualDownload`、`LocalPackage`），通过单一穷举 `match` 提供 `ALL`、`action_key()`、`section_id()` 与 `from_action_key(u64)`。
   - 既有 `SETTINGS_EXPANDER_*_KEY` 常量保留并委托给 `BuiltinExpander::*.action_key()` 以保持源码兼容；`is_builtin_expander_key(u64)` 统一覆盖 `BuiltinExpander::from_action_key(key).is_some()` 以及动态 `mirror_rule` / `declarative` 折叠键。
   - `decoder.rs` 通过 `if let Some(exp) = BuiltinExpander::from_action_key(action_key)` 穷举 `match` 统一处理折叠翻转与事件发射，配合穷举单测验证 `BuiltinExpander::ALL` 每一项的 round-trip 与 `decode_with_locale` 状态翻转。

## 权衡与后果

- **收益**：彻底根除滑块边缘裁切、设置页卡片黏连与新增内置折叠卡漏写解码分支三类回归；「常规与外观」页面层次清晰、首屏信噪比显著提升。
- **约束**：新增内置折叠卡必须同步向 `BuiltinExpander` 添加变体并在编译期补齐 `action_key()`、`section_id()` 及 `decoder.rs` 穷举分支；`card_surface` 不再作为多行交互设置项的快捷容器。
