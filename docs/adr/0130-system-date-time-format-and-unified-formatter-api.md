# ADR 0130：跨平台系统日期时间格式探测、四维正交偏好模型与框架级统一格式器

- **Status**: accepted
- **关联议题**：#1850（主 Spec）、#1851、#1852、#1853、#1854、#1855
- **演进关系**：遵守 `ADR-0062`（核心层零磁盘 I/O 与状态持久化红线）、`ADR-0078`（设置正文 L3 单色 / L4 无图标层级规范）与 `ADR-0079`（模块化设置中心与双视口无头布局不变量），并延续 `ADR-0114`（跨平台系统语言探测与 `"auto"` 范式）。

## Context

此前 `unbound-ui` 的「语言与区域」设置页仅支持显示语言切换，缺乏日期与时间显示格式配置，同时存在四类架构缺口：

1. **平台层缺乏原生格式探测与热感知**：`unbound-platform` 尚未读取操作系统用户的自定义短/长日期格式与 12/24 小时制偏好，也未在运行期监听操作系统区域格式变更（如 Windows `WM_SETTINGCHANGE("intl")`），导致用户在英文系统下自定义 24 小时制或 ISO 日期时，应用无法与系统保持一致。
2. **缺乏统一零依赖格式化与本地时区换算 API**：既有的 `I18nBundle::format_date` 仅按语种硬编码 3 种粗粒度日期格式，缺乏时间格式化、秒数策略与 Unix 时间戳 / `SystemTime` / RFC3339 的本地时区换算能力，迫使上层模块与宿主应用重复造轮子或引入重量级外部时间库。
3. **视图缓存无法自动响应格式变更**：`ViewBuilder::memo` 依赖 `MemoContextStamp` 执行 O(1) 环境比对，若日期时间格式状态未纳入环境指纹，切换 12/24 小时制或系统区域热变更后界面将出现陈旧展示。
4. **内置控件与更新器界面体验割裂**：`CalendarDatePicker`、`DatePickerWheel`（仅支持 MDY/YMD，缺失 DMY）、`TimePicker`、`AnalogClockDesc` 与 `unbound-updater-ui` 时间戳此前普遍硬编码 ISO 日期或 24 小时制，无法随用户偏好统一联动。

## Decision

### 1. 跨平台原生格式只读探测、本地时间换算与热感知（`unbound-platform`，#1852）

- **零新增第三方依赖与零磁盘 I/O**：复用工作区既有 `windows`（`Win32_Globalization`）与 `libc`，严禁引入 `chrono`、`time`、`jiff`、`icu` 或 `iana-time-zone`，严禁核心层写盘（`ADR-0062`）。
- **Windows 后端**：调用 `GetLocaleInfoEx(LOCALE_NAME_USER_DEFAULT, ...)` 只读探测 `LOCALE_SSHORTDATE`、`LOCALE_SLONGDATE`、`LOCALE_STIMEFORMAT`、`LOCALE_SSHORTTIME`、`LOCALE_ITIME` 等用户真实区域设置；本地时间换算复用 `FileTimeToLocalFileTime` 与 `GetLocalTime`（显式边界：`FileTimeToLocalFileTime` 套用当前时刻 DST 偏移，对跨夏令时历史时间戳可能存在 1 小时偏差；后续若引入 `Win32_System_Time` feature 可无感升级为 `FileTimeToSystemTime` + `SystemTimeToTzSpecificLocalTime`）；在 `WM_SETTINGCHANGE` 事件分支监听 `lparam == "intl"`（忽略大小写）并执行去重防抖，向运行时派发系统区域格式刷新信号。
- **Unix 后端**：结合 `LC_TIME` 环境变量与 `libc::nl_langinfo`（`D_FMT` / `T_FMT` / `T_FMT_AMPM`）解析原生格式，并使用 `libc::localtime_r` 完成本地时区换算。
- **确定性覆写与安全降级**：提供最高优先级 `UNBOUND_DATETIME_FORMAT` 环境变量覆写（供无头测试与跨平台确定性验证）；遇到任意未知或非标准自定义格式串时一律安全降级至对应区域的内置默认规则，绝不 panic；所有解析均遵守 `clippy::string_slice = "deny"`。

### 2. 四维正交设置模型、11 个日期预设与全 7 语种统一格式器（`unbound-theme`，#1851）

- **兄弟分层解耦**：`unbound-theme` 保持零 `unbound-platform` / 零 `libc` 依赖，定义纯数据 `SystemDateTimeFormat` 快照由上层运行时注入。
- **四维正交模型（`DateTimeFormatSettings`）**：全部枚举与结构体支持 `#[serde(default)]`，对既有 `settings.json` 保持 100% 向后兼容：
  1. `region_policy: DateTimeRegionPolicy`（`FollowSystem` 默认 | `FollowAppLanguage`）：控制月名、星期名、AM/PM 本地化语言，以及各维度处于 `System` 时的解析基线；
  2. `date_format: DateFormatPreference`（共 11 个预设：`System`、`Iso8601`、`YmdSlash`、`YmdDot`、`MdySlash`、`DmySlash`、`DmyDot`、`DmyDash`、`LocalizedShort`、`LocalizedMedium`、`LocalizedLong`）；
  3. `clock_format: TimeClockPreference`（`System` | `Hour24` | `Hour12`）；
  4. `seconds_display: TimeSecondsPreference`（`System` | `Show` | `Hide`），并支持调用方按场景传入 `SecondsOverride::{FollowPreference, ForceShow, ForceHide}`。
  - **正交优先级**：任一维度显式选定非 `System` 值时立即覆写对应维度；仅当某维度为 `System` 时由 `region_policy` 驱动解析。
- **轻量纯值类型与全 7 语种覆盖**：定义 `CalendarDate`、`WallTime`、`DateTimeParts`、Howard Hinnant 公历星期计算与零切片 RFC3339/ISO-8601 解析器；`DateTimeFormatter`（`format_date` / `format_time` / `format_date_time` / `format_date_range`）穷尽覆盖 `Locale` 全部 7 个变体（`EnUs`、`ZhCn`、`ZhTw`、`JaJp`、`KoKr`、`DeDe`、`FrFr`）。
- **确定性指纹与全局镜像**：`ResolvedDateTimeFormat` 预计算覆盖全部生效维度与系统快照的 64 位 FNV-1a 指纹，并镜像 `global_locale` 提供 `global_date_time_format()` / `set_global_date_time_format()` / `global_date_time_format_fingerprint()`。

### 3. 运行时门面与 `MemoContextStamp` O(1) 缓存失效（`unbound-app` + `unbound-ui`，#1853）

- **一站式格式化门面**：组合 `unbound-platform` 本地时区换算与 `unbound-theme` 统一格式器，提供 `format_unix_timestamp`、`format_system_time`、`format_rfc3339_local` 及 `AppContext::format_*` 便捷入口；`I18nBundle::format_date(year, month, day)` 保持旧签名兼容并内部委托至统一格式器；全量新增公开符号同步重导出至 `unbound-ui` 顶层与 `unbound-ui::settings`。
- **响应式缓存自动击穿**：`ViewContext` 携带 `Copy` 的 `date_time_format_fingerprint: u64` 并直接纳入 `MemoContextStamp` 字段比对；运行时接入 `"intl"` 热刷新信号，确保任意偏好修改或系统区域热变更均在下一帧自动精确击穿所有 `ViewBuilder::memo` 子树。

### 4. 「语言与区域」设置页编排与确定性预览（`unbound-settings`，#1854）

- **结构与视觉合规**：`LanguageSettings` 扩展 `#[serde(default)] pub date_time: DateTimeFormatSettings`（`reset_module(BuiltinSettingsModule::Language)` 自动覆盖重置）；页面拆分为「显示语言」与新增 `SettingsSection`（「日期与时间格式」）：
  - 顶部 1 张 L4 无图标实时预览摘要卡，展示当前日期、时间、完整日期时间与「跟随系统」实际解析来源，并在 `SettingsViewConfig` 提供 `preview_date_time: Option<DateTimeParts>` 注入点以保证 `640px` / `1280px` 无头布局不变量与视觉快照 100% 确定性；
  - 下方 4 张 L3 单色 `FluentIcon` 静态承载卡（区域格式策略、日期格式、时间制式、秒数显示），各下拉项附带本地化直观示例，间距由 `SettingsCardGroup` 托管（合规 `ADR-0078` / `ADR-0079`）。
- **多语种检索**：同步补齐 5 语种 `SettingsStrings` 非空校验与 `SettingsItemMeta`，接入 `SettingsSearchIndex` 全语种检索与定位高亮。

### 5. 内置控件、更新器界面与示例页全链路联动（`unbound-widgets` + `unbound-updater-ui` + `showcase`，#1855）

- **序列化与展示分离**：严格保持 `NaiveDate::to_iso()` 与 `DatePickerWheelState::to_iso()`、`TimeValue::format_hms()` 的稳定序列化契约不变，在展示层统一接入 `DateTimeFormatter`：
  - `CalendarDatePickerState::selected_text` 与 `CalendarDatePickerDesc::emit_laid_out` 遵循全局/指定 `DateTimeFormatter`；
  - `DatePickerColumnOrder` 补齐 `DayMonthYear` 变体，支持从 `DateComponentOrder` / `ResolvedDateTimeFormat` / 全局格式自动推导默认列序；
  - `TimePickerDesc` 支持 `TimeClockPreference` 与 `TimeSecondsPreference` 联动 12/24 小时制与秒显隐及三列本地化标签；
  - `AnalogClockDesc::new` 默认数字角标遵循 `DateTimeFormatter`（`default_parity` 保留 `"10:10"` 确定性基线）。
- **更新器与示例页**：`unbound-updater-ui` 将 `last_checked_display` 与 `published_date` 经 `format_rfc3339_local_with` 按本地时区与生效偏好格式化（解析失败优雅回退原串，并在 `sync_to_settings` 随偏好动态重算）；`apps/showcase` 日期时间组件演示页全面接入统一格式器展示联动效果。

## Consequences

- **正面收益**：全框架从平台层探测、设置中心配置、缓存失效到内置控件与更新器界面形成单一事实源闭环；零新增第三方依赖、零磁盘 I/O，宿主应用无需引入外部时间库即可获得跨平台原生一致的日期时间体验。
- **显式边界与取舍**：不开放用户手写自由格式模板（如 `strftime` / LDML 占位符），不引入应用内独立时区选择器或非公历历法，不改动 DevTools 控制台进程相对计时格式（`mm:ss.mmm`）及 `NaiveDate::to_iso()` 稳定序列化契约。
