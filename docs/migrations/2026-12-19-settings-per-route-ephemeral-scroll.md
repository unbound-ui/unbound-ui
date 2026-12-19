---
id: 2026-12-19-settings-per-route-ephemeral-scroll
kind: behavior-change
crates:
  - unbound-app
  - unbound-settings
summary: 设置页内容区与全页搜索结果滚动容器改为按路由/查询词隔离节点 ID 并显式采用 Tab 级瞬态记忆（ScrollPersistence::Ephemeral，ADR-0151）；在 ViewBuilder 新增 sync_ephemeral_route_scroll。
verification:
  - 若下游断言了 settings content_scroll 或 search_results_scroll 为 ScrollPersistence::Persist，需更新为 ScrollPersistence::Ephemeral。
  - nav_scroll 仍维持 ScrollPersistence::Persist，无需改动。
  - 如下游自定义设置宿主依赖跨进程持久化内容区滚动偏移，请评估是否改回自定义容器（ADR-0151 默认不再写入宿主持久化快照）。
---

## 变更摘要

- `unbound-settings` 新增 `SettingsViewConfig::resolve_content_scroll_target(route_id)` 与 `resolve_search_results_scroll_target(search_query)`，按路由与查询词派生独立滚动容器节点 ID，避免切页继承上一页滚动偏移。
- `content_scroll` 与 `search_results_scroll` 的持久化策略统一改为 `ScrollPersistence::Ephemeral`（`nav_scroll` 维持 `Persist`），不再写入宿主持久化快照。
- `unbound-app` 在 `ViewBuilder` 新增 `sync_ephemeral_route_scroll(host_key, route_id, scroll_area_id, suppress_restore)`，在同 Tab 存活期内记忆各路由滚动偏移，关闭 Tab 后随 `host_key` 自动回收；`pending_scroll_target` 优先级高于历史偏移恢复。
- 新增 `docs/adr/0151-settings-per-route-ephemeral-scroll.md` 记录决策背景与取舍。
