---
id: 2026-12-16-unified-fluent2-notice-system
kind: breaking
crates:
  - unbound-widgets
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0131
summary: 落地统一 Fluent 2 通知引擎（NoticeManager / ViewBuilder::notice_host / 增强 AlertDesc / NotificationHistoryStore），彻底移除 Growl、Callout 与旧 NotificationCenter。
verification:
  - cargo check --workspace
  - 确认全仓已清除 GrowlDesc、CalloutDesc、NotificationCenterDesc 与 ViewBuilder::growl / ViewBuilder::callout 引用。
  - 验证瞬态通知、顶部系统通知栈、页内多动作 InfoBar 与历史抽屉在暗/亮双主题下正常展示与避让。
---

## 变更摘要

- **彻底移除历史双轨组件（零兼容层）**：删除 `GrowlDesc`、`CalloutDesc`、`NotificationCenterDesc` 及 `ViewBuilder::growl` / `ViewBuilder::callout` 与其全部公开导出。
- **统一四通道 Fluent 2 通知引擎**：
  - `NoticeManager` + `ViewBuilder::notice_host` / `notice_host_with` 托管六锚点 `Transient`（`CompactPill` / `StandardCard`）与顶部 `SystemStack`（`SystemBannerCard`），内置优先级保护、去重合并（`DedupPolicy`）、防风暴限流（`NoticeStormPolicy`）、划词暂停 TTL、`AvoidanceSession` 避让与退场动画保活。
  - 页内 `AlertDesc` 升级为带弹性多动作槽位（`actions: Vec<NoticeAction>`，自动限制最多 1 个主 CTA）的统一 `InfoBar`，取代 `Callout`。
  - `NotificationHistoryStore` + 溢出摘要条 + `StandardModal::drawer_right` 历史抽屉取代旧 `NotificationCenter`。
  - 既有 `ViewBuilder::toast_host` 保持源码兼容并补齐退场动画保活，可逐步迁往 `ViewBuilder::notice_host`。

## 迁移步骤

1. **将 `Growl` / 旧 `NotificationCenter` 迁移至 `NoticeManager` + `ViewBuilder::notice_host`**：

```rust
// Before
vb.growl(GrowlDesc::new("Saved"));
vb.notification_center(&old_center_state);

// After
self.notices.push(
    NoticeEntry::compact_pill("Saved")
        .with_anchor(RectAnchor::BottomCenter)
        .with_dedup("file.saved", DedupPolicy::MergeCount),
);
vb.notice_host(&self.notices, &mut self.notice_history);
```

2. **将 `Callout` 迁移至增强版页内 `InfoBar`（`AlertDesc`）**：

```rust
// Before
vb.callout(CalloutDesc::warning("Index outdated"));

// After
vb.alert(
    AlertDesc::new(rect, Severity::Warning, "Index outdated")
        .with_actions(vec![
            NoticeAction::primary("rebuild", "Rebuild"),
            NoticeAction::subtle("dismiss", "Later"),
        ]),
);
```

## 验证要点

- 执行 `cargo check --workspace` 确认无已删除类型引用。
- 触发普通提示、错误常驻卡与高频同源通知，验证自动避让、`(xN)` 去重折叠以及点击 `"N more"` 打开右侧历史抽屉。
