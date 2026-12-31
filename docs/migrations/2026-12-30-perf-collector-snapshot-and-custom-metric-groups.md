---
id: 2026-12-30-perf-collector-snapshot-and-custom-metric-groups
kind: new-system
crates:
  - unbound-app
  - unbound-widgets
summary: 固化 `PerformanceCollector` 零分配只读快照接口 `performance_snapshot()`，并新增 `CustomMetric` 分组管理与 `MetricThreshold` 阈值分级告警 API（保留既有 `set_custom_perf_metric` 向后兼容包装）。
verification:
  - cargo test -p unbound-app --lib performance
---

## 变更摘要

- **零分配只读快照**：`PerformanceCollector` 新增 `performance_snapshot(&self) -> &PerformanceSnapshot`，提供零分配只读性能快照访问。
- **自定义指标分组管理**：`WindowContext` 与 `PerformanceCollector` 新增 `upsert_custom_metric`、`set_custom_metrics_group`、`remove_custom_metric` 与 `clear_custom_metric_group`，原有 `set_custom_perf_metric` 保留为向后兼容薄包装。
- **阈值分级告警**：`unbound-widgets` 的遥测类型新增 `MetricThreshold`（含 `new`、`higher_is_worse`、`lower_is_worse`、`evaluate`），支持按阈值输出 `PerfSeverity`。

## 迁移步骤

- **常规调用方**：无需修改；既有 `set_custom_perf_metric` 调用点保持完全向后兼容。
- **需要分组维护或阈值告警的调用方**：可按需迁移至 `upsert_custom_metric` / `set_custom_metrics_group` 并为 `CustomMetric` 配置 `MetricThreshold`。
