# 151. 设置页按路由隔离滚动容器与瞬态生命周期（Ephemeral）

- **Status**: accepted
- **关联**: 演进补充 ADR-0062（`ScrollableArea` 显式持久化契约与延迟滚动水合机制）、ADR-0079（模块化 Win11 设置系统）

## 背景

在 `unbound-settings` 中，右侧内容区原先在 `content_transition_host` 内对所有顶层模块页与二级子页共用了单一的 `content_scroll` 节点 ID 与单一持久化键 `CONTENT_SCROLL_PERSIST_KEY`（`"settings_system.content_scroll"`）。当用户将 A 页向下滚动后切换到 B 页时，运行时 `WidgetStateStore` 命中同一份 `ScrollState`，导致 B 页直接继承 A 页的滚动偏移，而非从顶部开始显示。

同时，设置界面的配置项属于工具页而非长文档阅读器，跨进程或关闭 Tab 后保留历史滚动位置不仅不符合重新打开设置的直觉，还会在宿主持久化快照中堆积按路由膨胀的历史键。

## 决策

1. **按路由隔离内容区 `ScrollableArea` ID（Tab 存活期内独立记忆）**：
   - `SettingsViewConfig::resolve_content_scroll_target(route_id)` 基于可选命名空间前缀、`CONTENT_SCROLL_PERSIST_KEY` 基础哈希与 `SettingsViewState::current_route_id()`（`active_module` + `subpage_stack`）派生每个设置页专属的滚动节点 ID。
   - 切换任意模块页或钻入二级子页时，目标页均拥有独立 `ScrollState`，绝不继承上一页的滚动偏移；在同一 Tab 存活期内切回先前访问过的页面或从子页返回父页时，自动恢复该页自身的滚动位置。
2. **显式声明 `ScrollPersistence::Ephemeral`（ADR-0062）**：
   - `content_scroll` 与 `search_results_scroll` 统一改为 `ScrollPersistence::Ephemeral`，随设置 Tab 销毁或进程重启自动重置，不写入宿主持久化快照。
   - 保留 `nav_scroll` 现有的 `ScrollPersistence::Persist(PersistKey)` 行为不变，避免左侧分类导航栏在切页或重开时丢失滚动位置。
   - `CONTENT_SCROLL_PERSIST_KEY` 与 `FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY` 常量暂保留作对外兼容导出及节点 ID 哈希盐基。
3. **全页搜索结果按查询词重置**：
   - `SettingsViewConfig::resolve_search_results_scroll_target(search_query)` 基于 `search_query.trim()` 派生滚动节点 ID，查询词变化时自动从顶部展示新结果。
4. **程序化定位优先级不变**：
   - 搜索跳转等触发的 `pending_scroll_target`（`apply_pending_scroll_target`）在切页后直接调用 `request_bring_into_view`，优先级高于页面默认位置（顶部或同 Tab 内旧偏移）。

## Considered Options

- **方案 B（否决）：每次切页无条件调用 `set_scroll_offset(0)` 清空单一 `content_scroll`**。实现简单但无法在子页返回父页或同 Tab 来回对比两个模块时保留各自位置，且仍需处理 `content_transition_host` 过渡帧与 `pending_scroll_target` 的时序竞态。
- **方案 C（否决）：将 `content_scroll` 按路由拆分为 `ScrollPersistence::Persist(route_key)` 跨重启落盘**。会在宿主持久化快照中持续积累大量动态/扩展路由键，且重新打开设置窗口/Tab 时用户通常预期从页首开始。

## 后果

- 彻底消除设置界面跨页切换时的滚动偏移继承问题，同时在同一次 Tab 存活期内保留同页/父子页记忆体验。
- 宿主持久化快照不再记录设置内容区及搜索结果滚动位置，保持快照精简且完全符合 ADR-0062 显式策略契约。
- `nav_scroll` 维持持久化，不影响既有侧栏导航滚动体验。
