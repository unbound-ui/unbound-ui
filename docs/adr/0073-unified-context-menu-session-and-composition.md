# ADR-0073: 统一上下文菜单会话服务与声明式贡献装配体系

- **状态**：已采纳（Accepted）
- **日期**：2026-12-04
- **关联 Issue**：#679, #1287, #1289, #1384, #1385

## 背景与问题

随着多视图桌面工作台（树视图、地址栏面包屑、主内容列表/画布、标签栏等）复杂度增长，早期仅提供静态 `Vec<MenuItem>` 与位置下标回调的上下文菜单原语暴露出四类共性架构问题：

1. **下标耦合与脆弱路由**：`MenuItem` 缺少稳定语义标识，激活回调仅返回扁平索引或路径 `Vec<usize>`，业务层被迫维护易碎的下标常量或文案反查。
2. **缺少保活交互语义**：开关行（`Switch`）与分段切换行（`Segment`）在桌面菜单中需要支持「点击不解散（Zero-Dismiss on Toggle）」，允许用户在同一会话内连续调整多项设置后再触发执行。
3. **单会话防护与多窗互斥不足**：缺少单调递增 `SessionToken` 防止延迟事件串台、缺少标准收敛的解散原因枚举，且 `OverlayManager` 缺少面向失焦/多窗口协调的批量轻关闭原语。
4. **跨视图菜单重复拼装**：树视图、地址栏、主视图常共享大部分实体操作，但各自手写菜单构建逻辑导致分隔符残留、规则分叉与维护成本剧增。

## 决策

在 `unbound-widgets` 与 `unbound-app` 中引入两层纯框架、零业务耦合的上下文菜单架构：

### 第一层：语义菜单项模型与单会话服务

- **稳定语义标识 `MenuItemId`**：为 `MenuItem` 增加 `id: Option<MenuItemId>`、`keep_open: bool`、`is_switch: bool`、`segments: Option<Vec<SegmentOption>>`、`active_segment: Option<String>` 与 `tooltip: Option<String>`，同时提供 `find_menu_item_by_id` / `find_menu_item_by_path` / `set_menu_item_checked_by_id` / `set_menu_item_segment_by_id` / `sanitize_menu_separators`。
- **单会话 `ContextMenuService`**：维护 64 位单调递增 `SessionToken`、空菜单拒绝、原子替换（`ContextMenuDismissReason::Replaced`）、陈旧令牌静默拦截、8 类收敛解散原因、按语义 ID / 路径深搜激活与零解散保活切换（`MenuInteraction::Toggled` / `SegmentSelected`）。
- **运行时与控件基座联动**：
  - `AppRuntime` 点击标记 `keep_open == true` 的叶子菜单项时不关闭当前菜单与级联路径，仅派发 `AppEvent::ContextMenuAction` 并刷新重绘；
  - `OverlayManager` 补充 `dismiss_all_light_dismiss`，`AppRuntime` 补充 `dismiss_transient_overlays`，`MultiWindowCoordinator` 补充跨窗临时浮层解散广播钩子；
  - `AddressBar` 导出 `resolve_address_bar_segment_hit` / `resolve_address_bar_sub_node`，`TreeView` 导出 `resolve_tree_row_hit`（归一折叠箭头与行键）。

### 第二层：声明式菜单贡献与装配引擎

- 在 `unbound_widgets::context_menu` 中提供泛型 `MenuSection`、`MenuContribution`、`MenuContributor<Ctx>` 与 `MenuComposer<Ctx>`。
- 任意宿主可按上下文类型 `Ctx` 注册共享贡献者与视图专属贡献者；`compose(&ctx)` 确定性排序、在非空相邻分组间自动插入分隔符，并递归清理首尾及连续重复分隔符。

### 第三层：Win11 尺寸 Token 基准与双向托管工具提示契约（#1289）

- **Win11 视觉尺寸基准与快捷标签防截断测宽**：
  - 统一上下文菜单尺寸常量：`CONTEXT_MENU_ITEM_HEIGHT = 36.0`、`MENU_PANEL_PADDING = 6.0`、`MENU_QUICK_BAR_HEIGHT = 56.0`（同步适配快捷按钮图标顶距 `+7.0` 与标签顶距 `+28.0`）、`MENU_QUICK_ACTION_ICON_SIZE = 18.0`、`MENU_QUICK_ACTION_LABEL_SIZE = 12.0`、`MENU_QUICK_ACTION_MIN_WIDTH = 60.0`（5 项快捷按钮保底面板宽 `312.0` px）。
  - `ContextMenuState::desc_at_auto_width` 在保底最小宽之上，结合 `measure_quick_action_label_width(&action.label) + 16.0` 计算单格最小宽，确保 4 字中文短标签及宽英文标签在面板中完整展示不截断。
- **上下文菜单双向托管工具提示全链路**：
  - `layout_pending/overlays.rs` 在发射根菜单及全部展开的级联子菜单时透传 `MenuQuickAction.tooltip` / `MenuItem.tooltip` 与锚点矩形，并将携带非空提示的启用快捷按钮节点（`menu_quick_action_node`）与可选菜单项节点（`menu_item_node`）登记至 `managed_tooltip.registered_anchors`。
  - `has_tooltip_blocking_overlay_for_anchor` 在存在活跃上下文菜单时仅放行归属于当前活跃菜单（含级联子菜单）且未被更高非 Tooltip 浮层遮挡的子热区锚点，对菜单外部所有底层主窗控件继续严格屏蔽。
  - 命中显示时由运行时发射 `OverlayKind::Tooltip` 浮层：`z` 严格位于 `ZBand::TOP_MOST_BASE`（高于活跃 `OverlayKind::Menu` 顶层）、`click_through = true`、剥离命中区与不可聚焦、不抢焦点，且 `pointer_hits_top_light_dismiss_overlay_subtree` / `top_pass_through_outside_pointer` 跳过纯展示 Tooltip，确保点击菜单项、级联子菜单或 `keep_open` 开关行绝不触发 `ClickOutside` 误关闭。
  - 菜单关闭、滚轮滚动或切换级联子菜单时同步隐藏当前工具提示并注销对应浮层。

### 第四层：领先指示列按活跃态折叠、开关胶囊右置与滑块轨道对称（#1384 / #1385）

- **领先指示列按非开关活跃态按需展开**：保留独立领先指示列（兼容 `radio + icon + shortcut` 共存），仅当菜单中存在至少 1 项非分隔符且非开关（`!is_switch`）的活跃单选或勾选项（`Some(true)`）时展开，步进收紧为 `18px`（`12px` 槽宽 + `6px` 间距）；全未激活时自动折叠，回归 `16px` 紧凑左缘（`6px` 面板边距 + `10px` 胶囊内缩）。
- **开关菜单项（`MenuItem::switch`）右侧紧凑 Toggle Pill**：`is_switch` 行永不触发或占用左侧指示列，在右侧尾槽以 Fluent 2 紧凑开关胶囊（`28×16px` 底轨 + `10×10px` 滑钮，全状态恒定发射 2 个 `RoundedRect` 图元，满足 `Stable Shape`）渲染，尾槽优先级固定为 `is_switch > has_submenu() > shortcut`，实现默认零左槽与切换零水平跳动；`measure_menu_width` 与文本绘制右边界 `content_right` 同步预留并扣除开关胶囊宽度与 `12px` 间距以防止长文案重叠。
- **嵌入式滑块轨道左右 `10px` 绝对对称**：`MenuDesc::slider_track_rect_in_row` 轨道左缘固定为 `pill_left + 10.0 + half_thumb`，与右缘 `pill_right - 10.0 - half_thumb` 形成左右 `10px` 对称，渲染与 `slider_value_from_pointer_x` 指针命中换算共用同一几何真相源。

### 第五层：内置文本复制回退、尾部系统组与截图策略（#2391–#2395）

- **内置文本右键菜单语义 ID 化与 `CopyOnly` 模式**：
  - `BuiltinTextContextMenu` 的内置项统一绑定稳定语义标识：`builtin.copy_text`（`DevToolsStrings::copy_text`）与 `builtin.select_all`（`DevToolsStrings::select_all`），取消对显示文案或固定下标的耦合。
  - 引入 `BuiltinTextContextMenuMode::{Selectable, CopyOnly}`：支持选区的文本控件使用 `Selectable`（`Copy` + `Select All`），不可选区但命中文本内容的静态文本/只读展示区经几何反查回退进入 `CopyOnly`（仅显示 `Copy`）。
  - 宿主不会向业务自定义上下文菜单自动注入 `builtin.copy_text`，避免干扰业务自身的编辑/复制语义。
- **所有右键菜单尾部统一框架系统组**：
  - `emit_context_menu` 在根菜单尾部按固定顺序幂等追加单个框架系统组：`[separator]` → `builtin.copy_screenshot`（当 `ContextMenuScreenshotPolicy::injects_context_menu_item(devtools_policy)` 为 `true`，使用 `DevToolsStrings::copy_screenshot`）→ `devtools.inspect_element`（当 `devtools_policy.injects_context_menu_item()` 为 `true`，使用 `DevToolsStrings::inspect_element`）。
  - 去重键为 `MenuItemId`，若业务或内置菜单已显式包含对应 `MenuItemId` 则不再重复追加；全部追加项与主菜单共享同一次 `place_adaptive_popup` 布局与避让计算。
  - 点击路由优先判定尾部系统组项（`screenshot_item_index` / `inspect_item_index`），保证业务菜单与内置文本菜单行为一致。
- **`ContextMenuScreenshotPolicy` 三态策略**：
  - 公开枚举 `ContextMenuScreenshotPolicy::{FollowDevTools, Always, Disabled}`（默认 `FollowDevTools`），在 `AppConfig`、`AppContext`、`AppRuntime` 暴露配置与读写接口，并经 `unbound-ui` Facade 重导出。
  - 触发 `builtin.copy_screenshot` 时，沿右键命中节点祖先链向上解析至首个语义/控件容器边界（如 `Card`/`SettingsCard`/`SettingsExpander`/`Notice`/`InfoBar` 等），严禁回退至窗口根容器或整页大滚动视图。
- **`BuiltinTextContextMenuMode::SystemOnly` 兜底与 `FrameTextArena` 同帧共存不变量（#2496–#2499）**：
  - 在 `BuiltinTextContextMenuMode` 中增加 `SystemOnly` 档位：当右键命中区域（含无 `HitRegion` 的 `target == None` 空白区/卡片）不存在可选文本、`FrameTextArena` 命中或 A11y 文本，且 `context_menu_screenshot_policy.injects_context_menu_item(devtools_policy) || devtools_policy.injects_context_menu_item()` 时，允许弹出仅含尾部框架系统组（`builtin.copy_screenshot` / `devtools.inspect_element`）的右键菜单，不注入无效的 `builtin.copy_text` / `builtin.select_all`；显式 `copyable:false` 与密码框仍严格禁止复制文本。
  - **`FrameTextArena` 同帧共存不变量**：`view.set_frame_text_arena(...)`（`view()` 阶段，如 `FacadeAppAdapter` 与 `apps/showcase` `GalleryApp`）与 `layout_pending/text.rs`（`emit` 阶段）写入同一帧 `last_frame_text_arena` 时必须走追加合并（`extend_from_bufs` / `push_span`），严禁互相清空或覆盖，并对追加区间的 `clip_idx` 做基址偏移重映射与越界保护（越界降级为 `TEXT_CLIP_NONE`）。
  - **非 `UiWorld` 回退投影树截图**：`trigger_devtools_node_screenshot` 保留 `self.world.find_key(key)` 为第一优先级；对回退投影树节点（ADR-0074 §3），允许从 `DevToolsSnapshot` / `Semantics` 提取 `border_rect` 与 `clip_rect` 后直接复用 `request_region_screenshot_with_clip_state(...)`。

### 第六层：融合标题栏空白区右键委托与标签栏空白区菜单契约（2026-12-21 修订）

- **组件归属与右键语义解耦**：单窗格壳层融合态下，`TitleBar` 继续作为整行布局宿主，统一管理窗口拖拽、双击最大化、居中内联槽、右侧动作组与窗口三键，`TabStrip` 保持于左侧插槽，无需将整行并入 `TabStrip` 组件树。
- **融合态空白区右键委托**：融合态下 `TitleBar` 空白拖拽区（`TITLE_BAR_DRAG_ID` 及其空白拖拽带）将 `AppEvent::ContextMenu` 语义委托给融合的根 `TabStrip` 处理（消费该事件，不再回落 `WindowCommand::ShowSystemMenu`，系统原生窗口菜单退居 `Alt+Space`）；非融合降级态（分屏 `Split` 或垂直标签栏模式）的独立 `40px` 标题栏空白区回归标题栏语义，保留系统原生窗口菜单。
- **全形态标签栏空白区统一为纯栏级菜单**：融合标题栏空白区、分屏窗格内嵌标签栏空白区与垂直标签栏下方空白区统一弹出纯“标签栏级”上下文菜单（仅含与具体单标签无关的栏级操作：新建标签页并精准路由至命中标签组、重新打开关闭的标签页、切换垂直标签栏、开关标签页悬停预览），严禁兜底回退为当前激活标签页的菜单以防误关标签。

## 权衡与兼容性

- **严格向后兼容**：所有 `MenuItem` 新增字段均通过默认构造器填充，`ContextClose` 保持不变，新增独立 `ContextMenuDismissReason` 与 `From<ContextClose>` 转换，避免破坏任何现有调用方的穷举匹配。
- **零业务耦合**：框架层不感知文件系统、驱动器或特定业务域规则，所有领域过滤与安全策略由下游应用在各自的 `MenuContributor<Ctx>` 中表达。
- **`RunnerHost` 轻量残余边界**：`unbound_ui::run_app` 驱动的轻量 `RunnerHost` 不挂载完整 `AppRuntime`、`Inspector`/`Elements` 面板与右键复制/截图菜单；需要完整上下文菜单复制、区域截图与 DevTools 检查能力的宿主应使用 `AppRuntime` / `FacadeAppAdapter`。

