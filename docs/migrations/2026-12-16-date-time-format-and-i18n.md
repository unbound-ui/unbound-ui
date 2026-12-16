---
id: 2026-12-16-date-time-format-and-i18n
kind: new-system
crates:
  - unbound-platform
  - unbound-theme
  - unbound-settings
  - unbound-widgets
  - unbound-updater-ui
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0130
summary: 新增跨平台系统日期时间格式探测、四维正交 DateTimeFormatSettings（11 预设 × 7 语种）、框架级统一格式器与 MemoContextStamp 自动缓存失效。
verification:
  - cargo check --workspace
  - 确认业务展示时间戳逐步迁入 AppContext::format_unix_timestamp / format_rfc3339_local 等统一格式器，并验证切换 12/24 小时制或日期预设后界面实时刷新。
---

## 变更摘要

- **跨平台原生探测与热感知（`unbound-platform`）**：零第三方时间库依赖，Windows 通过 `GetLocaleInfoEx` 探测用户区域设置并监听 `WM_SETTINGCHANGE("intl")` 热刷新，Unix 通过 `LC_TIME` + `nl_langinfo` / `localtime_r` 探测与换算；支持 `UNBOUND_DATETIME_FORMAT` 确定性测试覆写。
- **四维正交模型与全 7 语种格式器（`unbound-theme` / `unbound-settings`）**：
  - `LanguageSettings` 新增 `#[serde(default)] pub date_time: DateTimeFormatSettings`（`region_policy`、`date_format` 11 预设、`clock_format`、`seconds_display`），对旧 `settings.json` 100% 向后兼容。
  - `DateTimeFormatter` 穷尽覆盖 `Locale` 7 语种；`ResolvedDateTimeFormat` 指纹纳入 `MemoContextStamp`，偏好或系统区域变更时自动击穿 `ViewBuilder::memo`。
- **内置控件与更新器联动**：`DatePickerColumnOrder` 新增 `DayMonthYear` 变体；`CalendarDatePickerDesc`、`TimePickerDesc`、`AnalogClockDesc` 与 `unbound-updater-ui` 时间戳统一遵循全局格式器，同时保持 `NaiveDate::to_iso()` 序列化契约不变。

## 迁移步骤

1. **将手写日期/时间拼接替换为框架统一格式器**：

```rust
// Before
let text = format!("{:04}-{:02}-{:02} {:02}:{:02}", y, m, d, hh, mm);

// After
let text = ctx.format_unix_timestamp(unix_secs, SecondsOverride::FollowPreference);
// 或格式化 RFC3339 时间戳
let published = ctx.format_rfc3339_local(&iso_str, SecondsOverride::ForceHide);
```

2. **检查 `DatePickerColumnOrder` 穷尽匹配**：若下游对 `DatePickerColumnOrder` 有 `match`，补齐新增的 `DatePickerColumnOrder::DayMonthYear` 分支。

## 验证要点

- 执行 `cargo check --workspace` 确认 `DatePickerColumnOrder` 与设置结构体无编译告警。
- 在「设置 -> 语言与区域 -> 日期与时间格式」切换预设，确认业务列表与内置日期/时间控件即时联动更新。
