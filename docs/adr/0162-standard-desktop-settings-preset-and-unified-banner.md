# ADR-0162：标准桌面设置预设、三态统一回执栏与诊断重置单入口收口

- **状态**：已采纳（关联 Spec `#2506`、实现工单 `#2507` / `#2508` / `#2509`；2026-12-21 由 [ADR-0163](0163-core-seam-deepening.md) 统一六态 `BackdropPreference`）
- **日期**：2026-12-20
- **交叉引用**：[ADR-0163](0163-core-seam-deepening.md)

## 背景

在跨宿主桌面应用的设置中心演进过程中，逐步出现了四类结构性分叉：

1. **装配基线碎片化**：既有 `SettingsRegistry::with_default_modules()` 一次性平铺全部 15 个内置原子模块，各宿主只能通过 `without_module`、手工重排分区和自定义别名自行裁剪，导致轻量宿主背负无关空模块，且侧栏分组顺序与命名在各应用间不一致。
2. **`Composite` 复合模块渲染缺口**：将 `Appearance` / `Background` / `Display` 聚合为单一 `general` 复合页时，`view/header.rs` 的复合渲染分支缺少声明式设置项（`render_declarative_module_definitions`）渲染调用，导致挂载至复合页的声明式项不可见。
3. **页顶提交/回执栏双轨并存**：部分宿主通过 `SettingsExtensionSlot::PageTopBanner` 自建一套「热生效回执 / 待软重启提交」栏，与框架内置 `render_soft_restart_banner` 状态分裂、视觉叠加。
4. **底部职责膨胀与重置双入口**：部分历史实现将日志、遥测、诊断与重置入口一并塞入 `Updates`，并在 `Storage` 与 `Updates` 同时出现两套重置入口，破坏单一事实源与最小认知负荷原则。

## 核心决策

1. **保留 15 原子模块基线，新增唯一标准桌面预设入口（`#2507`）**：
   - 保留 `SettingsRegistry::with_default_modules()` 作为 15 个原子内置模块的底层基线，确保既有原子级契约与测试零破坏。
   - 新增 `StandardDesktopCapabilities`、`SettingsRegistry::with_standard_desktop_preset(&caps)` 与 `SettingsSystemBuilder::standard_desktop(caps)`，作为 `Showcase` 与所有下游桌面应用的唯一标准桌面预设入口。
   - 新增 `STANDARD_GENERAL_MODULE_ID`（`"general"`）常量及五语种标题/简介辅助函数 `standard_general_module_title()` / `standard_general_module_description()`（`常规与外观` / `General & Appearance`）。
   - 新增五语种顶层设置页签标准文案常量 `SETTINGS_PAGE_TITLE` 及解析函数 `settings_page_title(locale)`：`en-US: "Settings"` / `zh-CN: "设置"` / `zh-TW: "設定"` / `ja-JP: "設定"` / `ko-KR: "설정"`。

2. **三段式权威侧栏骨架与 `Composite` 声明式渲染补洞（`#2507`）**：
   - **`Experience`（固定顺序）**：`Custom("general")`（复合 `Appearance + Background + Display`）→ `Language`。
   - **`App`（白名单能力开关 + 宿主分组）**：按框架权威顺序开启可选通用模块（`workspace`、`input_and_search`、`shortcuts`、`storage`、`mcp`、`system_and_permissions`），宿主独有业务模块通过 `register_module_in_zone(SettingsSidebarZone::App, ...)` 扁平挂载于此区（`register_app_group` 静态分组头 API 已于 2026-12-20 扁平侧栏重构中移除）。
   - **`System`（固定收口顺序）**：`Network` → `PromptsAndBehavior` → 可选 `Diagnostics` → 可选 `Installation` → `Updates`（置底）。
   - 补齐 `crates/unbound-settings/src/view/header.rs` 中 `Composite` 分支对 `render_declarative_module_definitions` 的调用，并确保不与内置子模块重复渲染。
   - `register_extra_items(BuiltinSettingsModule::Appearance, ...)` 在平铺单模块不存在时自动路由至包含该内置模块的复合模块 `general`。

3. **页顶唯一三态提交/回执栏（`#2508`）**：
   - 将「热生效回执（`Applied` 绿色状态条，支持关闭与可选自定义摘要）+ 待软重启提交栏（保存并软重启 / 稍后重启 / 撤销暂存）」统一收口进 `unbound-settings` 内置 `render_soft_restart_banner`，无状态时零占位。
   - 新增 `SettingsViewState::soft_restart_applied_summary: Option<String>` 供宿主在 `Applied` 态注入简洁回执摘要（为空时自动回退五语种标准文案），并在 `SoftRestartRevertRequested` / 未生效路径自动清空。
   - 明确 `SettingsExtensionSlot::PageTopBanner` 仅保留给宿主额外通知，严禁宿主在此插槽叠加第二套「热生效回执 / 待软重启提交」栏。

4. **底部 `Diagnostics` / `Updates` 职责分离与重置单入口护栏（`#2508`）**：
   - `Diagnostics` 统一承接日志、性能/帧率门禁与诊断包导出，并开放 `ModuleFooterSections(Diagnostics)` 供宿主挂载专属诊断工具与运行时摘要。
   - `Updates` 回归纯更新职责（检查更新、通道、自动更新、本地包）。
   - 新增 `SettingsRegistry::reset_cleanup_host_module(&self)`：启用 `Storage` 时严格将「统一重置与清理」（`ResetRuntimeState`）挂载至 `Storage` 页脚；未启用 `Storage` 时自动回落至 `Updates` 页脚，杜绝双重置入口并存。

5. **`Showcase` 标杆切换（`#2509`）**：
   - `apps/showcase` 切换为 `SettingsSystemBuilder::standard_desktop(StandardDesktopCapabilities::all())` 装配，首屏默认激活 `general` 复合页，端到端演示复合页扩展行搜索命中、自定义声明式模块、软重启三态回执摘要、`Diagnostics` 页脚扩展与 `Storage` 单入口重置。

## 权衡与后果

- **收益**：跨宿主桌面应用的设置侧栏顺序、复合常规页、顶层页签文案、页顶回执栏及诊断/重置入口形成单一权威标准；轻量宿主仅开启最小能力集即可获得完整三段式闭环。
- **约束**：下游宿主迁移时须同步更新依赖旧单页 ID（`appearance` / `background` / `display`）、硬编码模块数量或旧顶层标题的回归测试，并下线自建 `PageTopBanner` 三态提交栏与旧版多档重置折叠卡。
