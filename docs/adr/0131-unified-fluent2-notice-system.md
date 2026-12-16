# ADR 0131：统一 Fluent 2 通知引擎架构、多锚点托管宿主与历史双轨清理

- **Status**: accepted
- **关联议题**：#1879（主 Spec）、#1880、#1881、#1882、#1883、#1884
- **演进关系**：承接 `ADR-0060`（五段式 `ZBand` 硬分区与非阻断浮层通道）、`ADR-0069` / `ADR-0085`（`SurfaceChrome::overlay` 唯一底板材质）、`ADR-0100` / `ADR-0106`（`AvoidanceSession` 分层避让与 `ExclusionZone` 单向安全区）、`ADR-0123`（`reduced_motion` 动效降级）、`ADR-0126`（五类官方浮层分类学）与 `ADR-0127`（暗色瞬态亚克力与零高饱和视觉克制）；取代并下线历史双轨组件 `Growl`、`Callout` 与旧 `NotificationCenter`。

## Context

此前框架的通知与状态反馈能力分散在多条历史实现轨（`ToastStack`/`ToastHost`、`Growl`、`Callout`、旧 `NotificationCenter`、页内 `AlertDesc` 与 `BannerDesc`）中，存在四类结构性问题：

1. **多通道与锚点能力缺失**：旧 `ToastAnchor` 仅覆盖视口四角，无法统一承载顶部/底部居中瞬态轻胶囊（`CompactPill`）与顶部居中可操作全局系统状态卡栈（`SystemBannerCard`），迫使应用层手写临时浮层与手动偏移累加。
2. **几何排版与交互缺陷**：旧通知卡片存在 `content_rect` 漏扣 `details_rect` 宽度导致正文压按钮、`is_expandable` 硬编码 `TOAST_WIDTH`、仅支持单个定宽动作按钮（`76x32dp`）、组件适配器遗漏按钮字形塑形且将按钮卷入正文滚动裁剪区、子按钮独立 hover/press 态坍缩为整卡态等缺陷。
3. **托管宿主生命周期断裂**：旧 `ViewBuilder::toast_host` 在渲染前直接过滤退场中条目导致退场动画丢失，未挂载溢出摘要条与历史回看抽屉，也未自动将 `NoticeCopyState::has_selection()` 桥接回 TTL 暂停逻辑。
4. **页内横幅补救动作不足与历史双轨冗余**：页内 `AlertDesc` 与 `BannerDesc` 缺少弹性多动作槽位；`Growl`、`Callout` 与旧 `NotificationCenter` 造成冗余选区钩子、目录条目与测试维护负担。

## Decision

### 1. 四条正交通道与统一调度内核（`unbound_widgets::notice`）

建立以 `NoticeManager` 为核心调度状态机、`NoticeEntry` 为统一领域模型的 Fluent 2 通知引擎，托管四条正交通道：

- **Transient Pill / Toast 通道（`NoticeChannel::Transient`）**：基于 `unbound_math::RectAnchor` 九宫格（覆盖 `TopCenter`、`BottomCenter` 与四角）承载瞬态轻胶囊（`NoticeVariant::CompactPill`）与标准通知卡片（`NoticeVariant::StandardCard`）。
- **Top System Stack 通道（`NoticeChannel::SystemStack`）**：顶部居中常驻/可操作全局系统状态卡栈（`NoticeVariant::SystemBannerCard`），每帧自动向 `AvoidanceSession` 注册 `ExclusionZone` 参与跨层避让。
- **Inline InfoBar 通道（`NoticeChannel::InlineInfoBar`）**：将 `AlertDesc` 升级为带弹性多动作槽位（`actions: Vec<NoticeAction>`）的统一页内 `InfoBar`，将 `BannerDesc` 收口为全宽顶条变体（支持可选标题、可关闭开关、多动作槽位与自适应换行测量）。
- **Notification History 通道（`NoticeChannel::History`）**：新增 `NotificationHistoryStore` 定容环形归档缓冲；条目超时或关闭后按 `archive_to_history` 自动归档（默认 `Warning`/`Error`/带动作条目入历史，纯瞬态 `CompactPill` 不入历史），结合溢出摘要条点击唤起基于 `StandardModal::drawer_right` 的右侧历史抽屉。

调度内核内置以下硬契约：

- **优先级保护**：可见槽位按 `(priority DESC, pinned DESC, updated_at DESC)` 排序截断；`Critical`/`Error` 永不被低优先级通知挤出可见窗口，且 `Error` 与 `SystemBannerCard` 默认 `duration = None` 常驻。
- **去重与防风暴限流**：支持 `DedupPolicy::{MergeCount, ReplaceInPlace, DropDuplicate}`（按 `dedup_key` 合并 `(xN)` 并刷新 TTL、原地替换或丢弃）；按 `source_key` 实施滑动窗口限流（`NoticeStormPolicy`），高频突发同源通知自动折叠计数。
- **分级 `copyable` 默认值**：`StandardCard`、`SystemBannerCard` 与页内 `InfoBar` 默认 `copyable = true`（支持划词选区与一键复制）；纯瞬态 `CompactPill` 默认 `copyable = false`（避免复制反馈套娃）。

### 2. 自适应几何排版、字形裁剪隔离与 Fluent 2 视觉克制

- **内容自适应宽度与双重高度夹紧**：
  - `CompactPill`：`fit-content` 测宽，夹紧至 `[min(160, avail_w), min(520, avail_w)]`（`avail_w = (viewport_w - 32.0).max(0.0)`），兼容 `NoticeCustomSlot`（`CustomContentSlot`）自定义轻交互槽位。
  - `StandardCard`（默认 `360dp`）与 `SystemBannerCard`（默认 `520dp`，夹紧 `[320, min(640, avail_w)]`）：`content_rect.max().x <= details_rect.origin.x` 在任意视口宽度下恒成立；`is_notice_expandable(entry, card_width)` 基于实时卡片宽度测算；折叠/展开高度同时受内容测量与视口比例双重夹紧。
- **弹性多动作换行与单主 CTA 约束**：`actions: Vec<NoticeAction>` 按实测文本宽度排版（最小 `56dp`，圆角 `4.0dp`，间距 `8.0dp`），超宽自动换行到底部操作行；单张通知或横幅最多允许 **1 个** `Token::PRIMARY` 实心主 CTA，超过 1 个时经 `effective_action_emphasis` / `normalize_notice_actions` 自动降级为 `Token::CONTROL_FILL` 中性底。
- **字形隔离与独立子控件状态**：通过 `NoticeGlyphSet` 将正文滚动区字形（`content_glyphs`）与动作/详情/展开按钮字形（`button_glyphs` / `primary_button_glyphs`）彻底分离，按钮字形绘制在滚动裁剪区之外；通过 `NoticeControlStates` 与 `NoticeWidgetState` 维护每个子按钮独立的 hover/press 状态。
- **Fluent 2 零 Badge 红线**：全程 **0 `BadgeDesc`**、**0 `999.0` 全圆药丸底**（外框 `8.0dp` / 内控件 `4.0dp`），仅使用语义 `WidgetIcon` + 文字双编码 + `1px Token::CARD_BORDER` + 可选 `3.0dp` 左侧语义强调条；底板唯一入口为 `SurfaceChrome::overlay`。

### 3. 声明式托管宿主 `ViewBuilder::notice_host`（`unbound-app`）

- 在 `crates/unbound-app/src/notice_host.rs` 提供 `ViewBuilder::notice_host` / `notice_host_with`，统一托管六锚点 `OverlayKind::Toast` 非阻断通道（`blocks_tooltips() == false`、`blocks_sibling_wheel() == false`、不抢焦、不消费默认 `Esc`）。
- 每帧自动将活跃通知槽位边界注册为 `ExclusionZone` 写入 `AvoidanceSession`，与 `TaskHud`、`ScaleOsd`、`DragFeedbackHud`、`TeachingTip` 等正交浮层自动避让而不合并其状态机。
- 自动桥接 `hovered || NoticeCopyState::has_selection() || !window_focused` 冻结 TTL；同时渲染 `Active + Dismissing` 条目保活退场动画（`reduced_motion = true` 退化为 `0ms` 瞬切）。
- 当槽位存在隐藏溢出条目（`hidden_count > 0`）时自动挂载可点击的 `"N more"` 溢出摘要条，点击即打开 `StandardModal::drawer_right` 历史抽屉；对携带 `suppression_key` 的通知自动桥接 `PromptDecisionRegistry` / `PromptDecisionStore`。

### 4. 零兼容层清理与 WCT Parity 保留

- **彻底移除历史双轨组件**：删除 `crates/unbound-widgets/src/{growl.rs, callout.rs, notification_center.rs}` 及其全部公开导出、`UiWidget` 实现、`ViewBuilder::growl` / `ViewBuilder::callout`、冗余选区/复制钩子、`canonical.rs` / `catalog.rs` / `docs/winui3-control-inventory.md` 条目与旧测试；不保留任何弃用薄兼容层。
  - `Callout` 能力收口至增强版页内 `InfoBar`（`AlertDesc`）。
  - `Growl` 能力收口至统一 `NoticeManager` / `NoticeHost`。
  - 旧 `NotificationCenter` 由 `NotificationHistoryStore` + `StandardModal::drawer_right` 历史抽屉接管。
- **保留 `StackedNotificationsBehavior` WCT 8.2 Parity 薄壳**：保留 `crates/unbound-widgets/src/stacked_notifications_behavior.rs` 作为 WCT 8.2 清单对标薄壳，内部委托统一 `NoticeEntry` / `emit_notice` 管线渲染。

## Consequences

- **正面收益**：
  - 应用层获得统一、多锚点、自带去重/优先级/防风暴/避让/历史抽屉/抑制联动的 Fluent 2 通知引擎，消除重复手写浮层与手动偏移累加。
  - 彻底清除历史双轨选区钩子、冗余目录条目与旧测试，维持框架单一真源。
  - 所有顶层通知严格遵守 `SurfaceChrome::overlay`、非阻断共存与零 `BadgeDesc` 视觉克制门禁。
- **权衡与迁移成本**：
  - 依赖已删除 `GrowlDesc`、`CalloutDesc`、`NotificationCenterDesc` 的调用方需直接迁移至 `NoticeManager`/`NoticeHost`、`AlertDesc`（`InfoBar`）或 `NotificationHistoryStore` 历史抽屉（零兼容层策略）。
  - 既有 `ViewBuilder::toast_host` 保持源码兼容并同步补齐 `Dismissing` 退场动画保活，作为存量 `ToastStack` 调用方的平滑过渡路径。
