# ADR-0114：统一声明式设置中心单轨收口、完备扩展架构与全出血宿主契约

- **状态**：已采纳（2026-12-14）
- **关联工单**：`unbound-ui/unbound-ui#1560`、`#1561`、`#1562`、`#1563`、`#1564`、`#1565`
- **关联 ADR**：ADR-0062、ADR-0078、ADR-0079、ADR-0085、ADR-0091、ADR-0092、ADR-0112

## 背景

ADR-0079 建立了框架级模块化 Win11 设置系统，但在后续演进与多类桌面宿主应用接入中逐渐暴露出结构性双轨与能力缺口：

1. **命令式与声明式双轨漂移**：门面层的命令式遗留视图 `SettingsCanvasView` 与声明式入口 `render_settings_view` / `ViewBuilder::settings_system` 长期并存，且底层单模块卡片渲染函数（`render_builtin_module_cards` 及带钩子变体）对外公开，诱使下游宿主绕开统一设置外壳自行拼装侧栏、搜索框与容器壳层，导致视觉与交互持续漂移。
2. **双语硬编码瓶颈**：内置 `Locale` 仅覆盖英语与简体中文两语种，模块与设置项元数据采用硬编码双语字段，无法原生满足繁体中文、日语、韩语及宿主自定义语种的渲染与多语种全局搜索。
3. **复杂信息架构与扩展能力缺口**：大规模桌面宿主需要将多个关联内置模块合并为单页阅读（并共享吸顶预览与输入框同步），并在侧栏配置轻量分组头、置底固定模块与红点/数字徽标；同时旧版兜底钩子 `render_module_extra` 与结构化插槽并存，缺少非裁切顶层浮层与子页接管闭环。
4. **外壳与交互体验不足**：侧栏搜索与子页头部尚未统一升级为标准 `InputDropdown` 浮层、可选全页搜索视图及 `win11_breadcrumb_header` 配轻转场体验，且缺少明确的「全出血与单宽侧栏宿主契约」。

## 决策

承接并演进 ADR-0079，将 `unbound-settings` 与 `unbound-ui` 门面彻底收口为**单一声明式设置中心组件**，确立以下六项核心架构契约：

### 1. 单轨唯一声明式入口与可见性收口（零兼容层）

- **彻底删除命令式遗留视图**：从 `unbound-ui::settings` 及 `unbound-ui` 顶层门面彻底移除 `SettingsCanvasView` 及全部命令式画布辅助代码，不保留 `#[deprecated]` 兼容垫片；保留与之解耦的可选文件持久化适配器 `JsonSettingsStore` 与 `apply_settings_to_facade_context`（严格守住 ADR-0062 核心层零磁盘 I/O 红线）。
- **封死散调逃生舱**：将 `render_builtin_module_cards` 与 `render_builtin_module_cards_with_hooks` 收口为 `pub(crate)` 并移出 `unbound-settings` / `unbound-ui` 公开导出；全下游宿主统一且仅能经由 `render_settings_view` 或 `ViewBuilder::settings_system` 挂载设置中心。
- **完备门面导出**：`unbound-ui::settings` 与 `unbound-ui` 顶层同步完整重导出统一设置中心公开 API（含 `LocalizedText`、`SettingsModuleKind`、`SettingsModulePlacement`、`SettingsSidebarSurface`、`SettingsSearchResultMode`、`SettingsBadge`、`SettingsExtensionSlot`、`SettingsRenderHooks`、`SettingsViewConfig`、`SettingsViewBuilderExt`、`render_settings_view` 等）。

### 2. 五语种国际化与纯数据 `LocalizedText` 分层

- **五语种内置 `Locale`（`unbound-app`）**：扩充 `Locale` 枚举至 `EnUs`、`ZhCn`、`ZhTw`、`JaJp`、`KoKr`，补齐 `ALL`、`index`、`from_index`、`tag`、`from_tag`、`native_name`、`short_label` 与工作区全量穷尽匹配分支。
- **纯数据 `LocalizedText` 值类型（`unbound-settings`）**：以必含英文回退与多语种映射表的 `LocalizedText`（提供 `LocalizedText::bilingual(en, zh)`、`.with(locale, text)` 与按 `Locale` 确定性回退解析）全面替换模块描述符、设置项元数据与侧栏分组头中的硬编码双语字段。
- **五语种 `SettingsStrings` 与覆写扩展口**：补齐 `SettingsStrings` 五语种静态文案表，并在 `SettingsViewConfig` 提供 `strings_override: Option<&'a SettingsStrings>`，支持宿主注入额外 BCP-47 语种或业务定制文案而无需侵入框架源码。

### 3. 八大内置模块、复合模块、侧栏布局与全语种检索

- **默认平铺八大内置模块**：`SettingsRegistry::with_default_modules()` 默认平铺全部 8 大内置模块（`Appearance`、`Background`、`Display`、`Language`、`Motion`、`Network`、`Updates`、`PromptsAndBehavior`），保证中小应用开箱即用。
- **复合模块（`SettingsModuleKind::Composite`）**：原生支持将多个有序内置模块聚合至单一侧栏入口与同一滚动页内，提供 `registry.module_contains_builtin(&module_id, builtin)` 查询方法；`SettingsActionDecoder::sync_text_inputs` 与内容区实时预览卡判定统一改查包含关系，复合页天然保留滚动区首位实时预览卡与输入框同步能力。
- **侧栏轻量分组与置底固定**：`SettingsModuleDescriptor` 支持可选 `LocalizedText` 轻量分组头与 `placement: SettingsModulePlacement::{Primary, PinnedBottom}`（默认 `Primary`）。
- **全语种聚合搜索**：`SettingsSearchIndex` 索引全部已注册语种文本与 `keywords`，并自动将复合模块所含全部内置模块的检索条目聚合至该复合模块入口，确保跨语种与复合架构下检索直达无遗漏。

### 4. 对称结构化扩展插槽与渲染钩子闭环

- **彻底删除旧版兜底钩子**：移除 `SettingsRenderHooks::render_module_extra`，消除双轨扩展面。
- **对称结构化 `SettingsExtensionSlot<'a>` 与强类型钩子（2026-12-16 经 ADR-0079 Phase 7 升级，2026-12-17 `#2121` 极简冻结头收口）**：
  - 冻结标题头严格仅保留单行大标题或「返回按钮 + 面包屑」，彻底移除滚动区外固定横幅容器与旧钩子 `SettingsRenderHooks::render_top_banner`；
  - `SettingsExtensionSlot<'a>` 聚焦滚动区内强类型位点：`PageTopBanner`（滚动区首部，位于 `SoftRestart` 横幅之后、`module_subtitle`/搜索摘要之前，经 `SettingsPage::banner_block` / `alert` / `banner` 受控原语渲染）、`ModuleExtraOptions(BuiltinSettingsModule)`（紧随对应内置模块主选项区后）、`ModuleFooterSections(BuiltinSettingsModule)`（对应内置模块底部）与 `CompositeFooterSections(&'a str)`（复合模块整体末尾）；
  - `render_slot`、`render_custom_module` 与 `render_subpage` 统一接收强类型 `&mut SettingsPage<'_, '_>`。
  复合页按声明顺序渲染各内置模块并依次触发对应选项与底部插槽，最后触发复合底部插槽。
- **完备渲染钩子闭环（`SettingsRenderHooks`）**：补齐 `render_overlays`（渲染于页面脚手架之外的顶层非裁切模态/弹窗浮层）、`subpage_title`（解析含动态参数的子页本地化面包屑标题）、`render_subpage`（返回 `true` 时接管任意内置、复合或自定义模块的子页渲染，返回 `false` 回退默认渲染）与 `module_badge`（返回 `Option<SettingsBadge>`，支持红点 `Dot` 与数字 `Count(u32)` 徽标）。

### 5. 侧栏材质、响应式断点、统一搜索浮层与面包屑轻转场

- **可配置外壳材质与持久化命名空间**：`SettingsViewConfig` 支持 `sidebar_surface: SettingsSidebarSurface::{Transparent, NavBg}`（默认 `Transparent`）、可配置滚动持久化命名空间前缀（满足 ADR-0062 且默认兼容既有键）、滚动区页尾动作配置（`SettingsPageFooterActionsConfig`）以及内置响应式断点（宽屏 `260px`、`< 760px` 收窄至 `240px`、`< 900px` 自动折叠为汉堡抽屉）。
- **标准 `InputDropdown` 搜索浮层与可选全页搜索**：侧栏搜索升级为统一 `InputDropdown` 浮层（支持键盘上下选择、Enter 跳转、Esc 清空、前置模块图标与尾部所属模块副标）；通过 `search_result_mode: SettingsSearchResultMode::{DropdownOnly, DropdownAndFullPage}` 支持在搜索词非空时于右侧展示带命中数徽标的完整全页搜索结果视图。
- **标准面包屑与单一托管转场**：子页头部升级为标准 `win11_breadcrumb_header`，模块切换与 `subpage_stack` 父子页切换统一通过将路由编码进 `content_transition_host` 的 `active_page_id` 承载自动步进转场；所有新增滚动区显式声明 `ScrollPersistence::Persist(PersistKey)` 或 `ScrollPersistence::Ephemeral`。

### 6. 全出血与单宽侧栏宿主契约（Full-Bleed & Single-Wide-Sidebar Host Contract）

- 宿主挂载设置中心时，外层容器必须以**零内边距、零冗余页头**的方式全出血承载 `render_settings_view` / `ViewBuilder::settings_system`。
- 已具备外层主导航栏（`NavigationView` / `NavigationShell`）的宿主在切入设置页时，必须将外层主导航折叠为紧凑图标轨，由设置中心独占唯一展开侧栏；**严禁**双宽侧栏并排与双页面标题叠层。
- 图标色彩继续严格遵守 ADR-0078 / ADR-0079 分层红线：设置侧栏一级分类轨允许使用 `FluentColorIcon`，正文卡片严格守住单色（`FluentIcon`）或主题双色（`DuotonePreset`）边界。

## 考虑并淘汰的方案

| 已否决方案 | 否决原因 |
|---|---|
| 保留 `SettingsCanvasView` 并同步新特性 | 维持命令式与声明式双轨会持续引发视觉与交互漂移，违背零兼容层与唯一组件目标。 |
| 保持 `render_builtin_module_cards*` 为 `pub fn` | 公开散调入口会诱导下游绕开统一设置外壳手拼侧栏与搜索框，必须从编译期可见性封死。 |
| 保留 `render_module_extra` 兜底钩子 | 与结构化 `SettingsExtensionSlot` 形成双轨扩展面，缺乏编译期位点约束。 |
| 仅提供侧栏手风琴分组而拒绝 `CompositeModule` | 无法满足将多个关联内置模块合并为单页阅读、共享吸顶预览与输入框同步的需求。 |
| `Locale` 维持 2 语种、靠钩子覆写多语种文案 | `SettingsSearchIndex` 脱离渲染钩子运行，无法对繁体中文、日语、韩语建立原生全局检索。 |
| 在 `unbound-settings` 强行内置应用专属 `About` 页与业务重置逻辑 | 关于页元数据与重置策略高度耦合业务持久化格式，应继续由宿主经自定义模块或底部扩展插槽挂载。 |

## 勘误注记：托管转场单一驱动源（2026-12-15，关联 #1703 / #1725）

- **禁止双层嵌套转场与手工门控**：设置内容区（模块根页与 `subpage_stack` 子页）仅允许由 `content_transition_host` 作为唯一转场驱动源（`subpage_stack` 编码进 `active_page_id` 自动步进），**严禁**在 `content_transition_host` 内部再嵌套依赖宿主手动推进时钟的 `page_transition_container`，亦禁止在全页搜索分支包裹手工 `page_transition_transform()` 门控，防止未调用手动 tick 的宿主遭遇内容区永久锁定 `opacity = 0.0` 的隐身缺陷。
- **零破坏兼容存根**：`SettingsViewState::tick_page_transition` 与 `tick_page_transition_with_policy` 保留公开签名并收敛为恒返回 `false` 的无害存根，确保既有宿主零编译破坏。

## 补充决策：跨平台系统语言探测与设置模块原生「跟随系统（`auto`）」支持（2026-12-15，关联 #1798 / #1799 / #1800）

- **平台层只读探测（`unbound-platform::system_locale`）**：遵循「纯逻辑层 + 原生平台后端层」范式与零外部第三方 crate、零磁盘 I/O 红线（ADR-0062），提供 `normalize_locale_tag`、`parse_posix_locale_env`、`system_preferred_locales` 与 `system_locale_tag`。支持最高优先级 `UNBOUND_LOCALE` 环境变量覆写；Windows 后端优先调用 `GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, ...)` 并在失败或空时回退 `GetUserDefaultLocaleName`（显式声明 `Win32_Globalization` feature）；Unix 后端按 `LC_ALL` > `LC_MESSAGES` > `LANG` 优先级解析并展开冒号分隔的 `LANGUAGE` 偏好列表。
- **应用层与门面层（`unbound-app::i18n`、`unbound-ui`）**：新增 `AUTO_LOCALE_TAG = "auto"` 与 `Locale::from_system`、`Locale::from_preferred_tags`、`Locale::resolve_tag_or_system`（忽略大小写识别 `"auto"`、`"system"` 与空串走系统探测），并在 `unbound-ui` 门面重导出；`AppContext::new` 维持默认 `Locale::EnUs` 以保护既有无头 UI 与快照测试稳定，由宿主应用入口显式激活系统语言。
- **设置模块原生 `"auto"` 选项（`unbound-settings`）**：`LanguageSettings::default().locale_tag`（`DEFAULT_LOCALE_TAG`）切换为 `"auto"`；`LocaleOption::default_locales()` 首位增加 `tag = "auto"` 的「跟随系统 / Follow System」选项；五语种 `SettingsStrings` 补齐 `language_follow_system` 文案并由语言模块下拉框直接消费，`SettingsEvent::LocaleChanged("auto")` 原样透传。

## 补充决策：强类型 `SettingsRenderHooks`、`SectionDensity` 与通用 `SectionStack` 契约（2026-12-16，关联 #2017–#2021，互引 ADR-0079 Phase 7）

为根治设置扩展钩子与非设置页（如发布说明、向导与表单页）手拼分节标题导致的贴卡回归，补充以下双向契约：

- **强类型设置扩展边界（`SettingsRenderHooks`，2026-12-17 `#2121` 收口）**：全面取消滚动区外固定顶栏与 `render_top_banner` 裸 `ViewBuilder` 逃生口，宿主顶部横幅统一经 `SettingsExtensionSlot::PageTopBanner` 渲染于滚动区首部；`render_slot`、`render_custom_module` 与 `render_subpage` 一律接收强类型 `&mut SettingsPage<'_, '_>`（且 `SettingsPage` / `SettingsSection` / `SettingsCardGroup` 保持零 `DerefMut<Target = ViewBuilder>`，通过受控 `banner_block` / `alert` / `banner` 原语承载横幅），在编译期确保冻结头绝对极简且所有业务扩展分节严格遵循 `32px / 8px / 3px` 节奏。
- **跨场景通用分节原语（`SectionDensity` + `SectionStack` / `ContentSection`）**：对于不属于 Win11 设置卡片流的通用分节视图（发布说明、引导向导、弹窗与属性表单），统一消费 `unbound-theme::SectionDensity` 四档单源契约（`Compact` `12/4/4`、`Balanced` `16/6/4`、`Spacious` `24/8/8`、`Settings` `32/8/3`，编译期 `const` 断言 `section_gap >= 2.0 * header_gap`）与 `ViewBuilder::section_stack(key, density, |stack| ...)`（提供 `section` / `section_untitled` / `section_with_header` / `custom_block`），并统一使用 `font_size::BODY_STRONG`（`14.0px`）+ `weight::SEMIBOLD` 作为分节标题字阶（彻底移除孤儿常量 `font_size::SECTION_TITLE`）。
- **运行时与静态双重防回归**：无头布局不变量默认启用 `check_section_spacing: true`（校验 `SectionSpacingViolation` 与 `NakedSectionHeaderSticking`），并由零编译门禁 `scripts/check_section_spacing_hygiene.py` 在本地与 CI 双挂守卫。

## 影响

- 下游桌面应用统一通过 `render_settings_view` / `ViewBuilder::settings_system` 接入设置中心，消除命令式与声明式双轨维护成本；
- 5 语种内置本地化、复合模块、结构化插槽、非裁切顶层浮层、子页接管、`InputDropdown` 搜索与面包屑轻转场均在框架层一次到位；
- `GLOSSARY.md`「模块化设置系统」章节同步修正为 8 大内置模块与多语种搜索，并补充复合设置模块、语义扩展插槽、`LocalizedText` 与全出血设置宿主契约术语。
