# ADR-0106：统一 `Flyout` 控件、单帧自适应测量管线、三层正交边界与多浮层亚克力合批

- **状态**：已采纳（2026-12-10；2026-12-14 修订增补全局弹窗与模态框自适应高度统一契约与防回退门禁）
- **关联工单**：`unbound-ui/unbound-ui#1100`、`#1101`、`#1102`、`#1103`、`#1104`、`#1205`、`#1207`、`#1208`、`#1209`、`#1210`、`#1574`、`#1575`、`#1576`、`#1577`、`#1578`、`#1579`
- **关联 ADR**：ADR-0056、ADR-0060、ADR-0062、ADR-0063、ADR-0069、ADR-0071、ADR-0085

## 背景

在统一之前，`unbound-ui` 与应用侧并存多条浮层构造与避让路径（`ViewBuilder::overlay_layer`、`acrylic_flyout`、`floating_acrylic_column`、`OverlaySurface` 与业务侧手写 `底边距 = 72.0`），存在四类结构性问题：

1. **首帧闪烁与固定 `Rect` 强依赖**：`overlay_layer` 在 `view()` 阶段即锁死 `OverlayEntry.bounds`，导致无法先由 Taffy 测量任意声明式子树（含自动换行文本）再做锚点翻转与视口钳制；`popover` 依赖上帧缓存的锚点矩形，首帧与锚点位移帧存在 1 帧滞后。
2. **滚动区与多层浮层 Z 序脱节**：声明式 `ScrollScopeBegin` 硬编码 `scrollbar_host_rect = rect`，外侧有水平内边距时滚动条无法贴齐 `Flyout` 外框最右缘；固定行高虚拟列表旧路径硬编码 `ZBand::POPUP_BASE + 100`，在多层浮层叠加时会被上层底板遮挡。
3. **避让内核与浮层栈割裂、临界缩放震荡**：`OverlayManager` 缺少瞬态弹层互斥组；纯无状态避让求解器在窗口临界缩放与内容动态变高时缺少非对称滞回、活跃 `resize` 锁与换边粘性，易引发乒乓抖动；跨层缺少单向 `ExclusionZone` 收集，迫使业务层重复硬编码安全区魔数。
4. **多浮层亚克力 GPU 成本放大**：多个同级无重叠 `Flyout` 无条件递增 `split_z`，触发多余的 UI 场景切分 Pass 与重复全屏 Dual-Kawase 模糊金字塔。
5. **经验像素上限回退与双路径分裂（`#1574` 补充）**：全仓落地 `Flyout` 后，仍存在底层 API 诱导填写经验高度上限（`FlyoutSizing::fixed_width_auto_height(..., max_height)`、`FlyoutDesc::floating(desired_rect)`）、虚拟列表首帧 `360dp` 硬截断、贴边排除区双重扣减 `safe_margin`、存量弹层/模态框保留 `320/340/360/520dp` 硬封顶与 `with_max_popup_height` 后门、以及旧非自适应定位原语 `place_anchored_popup*` 对外暴露且缺少 CI 防回退门禁等问题。

## 决策

### 1. 统一声明式 `Flyout` 控件与类型防呆（`crates/unbound-app/src/flyout.rs`）

- 提供单一声明式入口 `ViewBuilder::flyout` / `flyout_simple`，由 `FlyoutDesc` 统一描述：
  - **宽/高独立类型防呆尺寸**：`FlyoutSizing` 由宽、高两个独立 `FlyoutExtent::{Auto { min }, Capped { min, max }, Fixed(f32)}` 组成。默认 `Auto { min }` 不携带显式像素上限，仅受父容器/视口安全区钳制；`FlyoutSizing::default()` 为宽 `Capped { min: 180.0, max: 480.0 }`、高 `Auto { min: 48.0 }`；`FlyoutSizing::fixed_width_auto_height(width, min_height)` 移除 `max_height` 参数，确需人工封顶时必须显式选用 `FlyoutExtent::Capped { min, max }`；
  - **双定位模式**：`FlyoutPlacement::Anchored { anchor_key, placement, gap }` 与 `FlyoutPlacement::Floating { origin }`（`FlyoutDesc::floating(origin, width)` / `floating_at(origin)` 默认高度 `Auto { min: 48.0 }`，消除按矩形高度静默降级为定高的陷阱）；
  - **内边距预设**：`FlyoutPadding::{Compact (4dp), Comfortable (16/14/12dp), None (0dp), Custom(Edges)}`；
  - **标准槽位与双向滚动轴**：`FlyoutSlots` 支持固定不滚走的 `Header`（主标题栏 + 可选 `sticky_subheader` 吸顶区，自动带 1px 细分隔线）与固定 `Footer`（自动带 1px 细分隔线）；中间 `Body` 的 `FlyoutScrollBody::Scrollable` 支持配置 `axis: ScrollAxis`（`Default` 与 `scrollable(persistence)` 默认 `ScrollAxis::Vertical` 保持向后兼容，经 `.with_axis(ScrollAxis::Horizontal | Both)` 启用横向或双向滚动），按 `axis` 配置 `SCROLL_X`/`SCROLL_Y` 与弹性零下限，启用横向滚动时允许内层内容容器按超宽子项自然撑开以按需叠加对应方向滚动条（并支持显式 `Persist(PersistKey)` 与 `VirtualFixedRow` 固定行高虚拟化窗口，首帧回退高度按实际安全视口计算而非硬编码 `360dp`，并动态继承当前 `overlay_z`）；
  - **一等生命周期与编排字段**：`prefer_native_popup`、`exclusive_group: Option<OverlayGroupId>`、`lifecycle_anchor: Option<u64>`、`parent_overlay` 与 `avoidance: Option<FlyoutAvoidanceConfig>`。

### 2. 单帧零闪烁局部自适应测量与落位管线

在 `AppRuntime::layout_pending` 的 **Taffy 首趟求解结束后、图元发射循环开始前** 插入「锚定浮层落位阶段」（`layout_pending/flyouts.rs`）：

1. `Flyout` 根节点以 `Position::Absolute` + `Auto`/`Capped`/`Fixed` 参与首趟 Taffy 求解，同帧同步获得本帧最新 `anchor_rect` 与内容真实固有尺寸 `measured_size`；
2. 从视口级 `AvoidanceSession` 扣除单向跨层 `ExclusionZone` 得到 `excl_safe`，经 `merge_safe_viewport_with_margin(viewport, excl_safe, safe_margin)` 与视口内缩矩形求交，保证每条边最多扣减一次安全留白（杜绝贴边排除区场景下 `ExclusionZone` 与 `place_adaptive_popup` 的双重 `safe_margin` 扣减），再以 `margin = 0.0` 调用 `place_adaptive_popup` 计算最终落位矩形；
3. **无压缩快路径**：`placed_rect` 未缩小固有尺寸时，仅原地平移子树 `world_rect`，不触发二次 Taffy（确定性计数器 `flyout_subtree_relayout_count() == 0`）；
4. **空间不足压缩路径**：仅当可用空间小于固有尺寸时，覆写根节点目标尺寸并对该独立子树调用一次 `layout.solve_subtree_with_measurer`（$O(\text{overlay\_nodes})$，确定性计数器 `== 1`），不重跑 `view()` 且不重排主界面；
5. 同步回写 `OverlayEntry.bounds`，并将 `sync_native_popups()` 后移至 `layout_pending()` 之后，确保越界原生弹出窗检测使用本帧最终精确边界；
6. `ScrollScopeBegin` 透传 `axis: ScrollAxis` 及 `scrollbar_host_rect: Option<Rect>` / `scrollbar_host_node: Option<NodeId>`，配合 `FlyoutExtent::Auto` 兑现「宽或高任一维度在安全区约束下显示不下时均自动激活对应方向按需滚动条、短/窄内容下紧贴收缩且不显示滚动条」的自适应契约，并令滚动条严格限在固定 Header/Footer 之间贴齐 `Flyout` 外框边缘。

### 3. 三层正交控件与避让边界

- **浮层栈编排层（`OverlayManager`）**：负责 Z 序、焦点陷阱、外部点击轻关闭、`Esc` 退栈、双锚点生命周期裁剪与 `exclusive_group: Option<OverlayGroupId>` 同组互斥（新条目入栈自动关闭同组旧条目并派发 `AppEvent::OverlayDismissed`）。
- **纯几何避让内核（`unbound-widgets::avoidance::LayeredAvoidanceSolver`）**：无状态确定性四级渐进退让（滑移换边 → `min_size` 压缩 → 形态降级 → `OverlapFallback`/`AutoSuspended`）与单向跨层 `ExclusionZone`。
- **视口级防震荡会话（`unbound-app::avoidance_session::AvoidanceSession`）**：在纯内核外层封装有状态防震荡机制与运行时真相源：
  - 非对称滞回与定向探测：降级即时生效，升级必须跨越 `upgrade_margin = 20.0dp` 且满足 `cooldown_ms = 200ms`；`probe_upgrade_fits` 按 `AvoidanceShrinkAxes` 仅在可伸缩轴外扩余量，解决满高/满宽单轴压缩节点永不恢复 `Full`；
  - 滞回与粘性无重叠不变量：`hold_previous_tier` 与 `+16.0dp` 换边粘性回退均经过同层实时碰撞重检并同步回写 `placed_by_layer` 与内部状态，杜绝滞回制造新的同层重叠；
  - 双轨 `ExclusionZone` 生命周期与 `NodeKey` 零帧滞后：分离持久命令式与帧级声明式存储，帧级排除区在 `layout_pending` 首趟 Taffy 求解后无条件清空重收，并支持 `ViewBuilder::register_avoidance_exclusion_node(node_key, gap)` 实时解析 `world_rect`；
  - 真实动画驱动与 `AutoSuspended` 真隐藏：浮层落位管线传入真实 `dt_sec` 与 `motion_policy.reduced_motion` 并在 `out.animating == true` 时调度重绘唤醒；`AutoSuspended` 浮层归零边界并彻底跳过图元、命中区、滚动区与焦点发射；
  - 窗口缩放周期与只读障碍快照：`AppRuntime::resize` / `sync_physical_viewport` 自动联动 `AvoidanceSession::set_resizing`（含静默自动解锁与 `set_viewport_resizing` 显式控制）；对外暴露 `AvoidanceSession::drag_barrier_snapshot(layer, exclude_id)`（`DragBarrierSnapshot`），聚合 `safe_area`、全部生效 `ExclusionZone` 与同层 `Fixed` 硬障碍供指针拖拽期与布局期共享；
  - 暴露确定性计数器 `transition_count()` 供 CI 防震荡门禁断言。

### 4. 三层多浮层亚克力合批与降级护栏

1. **GPU 层（`unbound-gpu`，`#1102`）**：同 `tier_z` 内按 `(levels, offset)` 复用全屏 Dual-Kawase 模糊金字塔，将全屏 Compute Dispatch 从 $O(M \cdot 2L)$ 降至 $O(2L)$。
2. **运行时编排层（`unbound-app`）**：在 `resolve_adaptive_flyouts_and_batch_split_z` 中，对无 `parent_overlay` 嵌套且屏幕 AABB 互不相交的同级 `Flyout` 通过贪心着色共享同一 `split_z`，将多同级浮层收敛至 1 段场景切分 + 1 轮全屏模糊，并暴露 `last_frame_split_z_tiers()` 确定性计数器；`ZBand::TopMost` 中的多张互不重叠 `OverlayKind::Toast` 卡片同样共享同一 `toast_split_z`，使多卡 Toast 堆叠仅产生 1 段切分与 1 轮全屏模糊。
3. **控件材质层（`SurfaceChrome::overlay`）**：`Flyout` 与 `dialogs.rs`（`alert_dialog` / `modal`）底板统一接入 `SurfaceChrome::overlay(...)`；对超 `MAX_BACKDROP_TIERS (4)` 的深层嵌套、切入 `prefer_native_popup` 或处于拖拽/缩放过渡帧的浮层，自动经 `SurfaceOverride::Style(SurfaceStyle::Translucent)` 降级跳过模糊 Pass。

### 5. 全局弹窗与模态框自适应高度统一契约与防回退门禁（`#1574`–`#1579`）

#### 5.1 高度单一真源不变量与全仓收口

- **高度单一真源不变量**：除固有几何控件（如 `CalendarDatePicker`、`DatePicker`）与显式声明的 `FlyoutExtent::Capped` / `Fixed`、`StandardModal::fixed_size` 外，任意弹层与模态框的垂直最大高度唯一真源为当前视口扣除安全边距与 `ExclusionZone` 后的可用高度，严禁在控件或宿主中引入经验像素上限常量（如 `320/340/360/520dp`）或固定行数封顶。
- **模态框与警告对话框统一模型（`crates/unbound-app/src/dialogs.rs`）**：
  - `StandardAlertDialog` 移除 `DEFAULT_ALERT_DIALOG_MAX_HEIGHT`（`520dp`）与 `.max_height(...)` 裸像素覆写入口，卡片根节点采用 `height(Dim::AUTO)` + 视口安全区上限（`vp_h - DIALOG_VIEWPORT_INSET`，其中 `DIALOG_VIEWPORT_INSET = 32dp`），正文区接入 `adaptive_scroll_view_with(..., ScrollPersistence::Ephemeral, ...)`（遵守 ADR-0062）。
  - `StandardModal` 的 `Sm` / `Md` / `Lg` / `Xl` 档位（`420` / `560` / `760` / `960`）与 `.with_width(width)` 收敛为「宽度预设 + 内容自适应高度 + 视口安全区上限 + 按需滚动」；`Full` 保持近全屏工作台、`DockedLeft` / `DockedRight` 保持全高拉满；原 `custom_size` 重命名为显式 `.fixed_size(width, height)` 仅限极少数固定画布场景。
- **全仓控件与宿主收敛**：`InputDropdownDesc`、`CommandPalette`、`WorkspaceShell` 标签溢出下拉、`SearchBox` 运行时追踪、`ContextMenu` DevTools 注入重排、`Toolbar` / `NavigationView` / `Settings` / `ShortcutBar` 溢出菜单、`PopoverDesc`、`HoverCardDesc` 与 `CalendarDatePicker` 全部收口至 `place_adaptive_popup` 或 `Flyout`，彻底移除硬编码像素/行数上限与 `with_max_popup_height` / `max_popup_height` 后门，并补齐超限按需滚动。

#### 5.2 三档视口几何契约测试矩阵

全框架弹层与模态框统一由以下三档视口矩阵锁死外部可观测几何与滚动契约：

| 档位 | 内容与视口条件 | 预期几何与滚动不变量 |
| --- | --- | --- |
| **短内容 + 高窗** | 短文本/少量条目，`1920×1080` | 紧贴内容自然高度收缩，零虚撑留白，不激活滚动条 |
| **长内容 + 高窗** | 超长正文/大量条目，`1920×1080` | 突破旧经验像素上限（`> 600dp`）随视口安全区自然伸展；触及安全区上限后激活按需滚动条 |
| **长内容 + 矮窗** | 超长正文/大量条目，`1280×360` | 严格钳制在可用安全区内零越界溢出，并自动激活按需滚动条 |

#### 5.3 双轨防回退门禁（编译期 + CI 静态审计）

1. **编译期入口收口**：从 `unbound-widgets` 对外 API 中彻底移除非自适应定位原语 `place_anchored_popup` 与 `place_anchored_popup_detailed`，所有锚定弹层统一强制经 `place_adaptive_popup` 落位。
2. **CI 静态防回退审计**：新增 `scripts/check_popup_adaptive_height.py` 并接入 `just gate-check` 与 `.github/workflows/gate.yml`，自动扫描 `crates/unbound-widgets/src/` 与 `crates/unbound-app/src/`，拦截未在白名单登记或未标注 `popup-height-cap-ok` 豁免的新增 `*_MAX_HEIGHT` 常量、`place_anchored_popup*` 公开导出回归、以及 `[with_]max_popup_height` / `DEFAULT_ALERT_DIALOG_MAX_HEIGHT` 等裸高度封顶后门。

## 影响与迁移策略

- `#1100`–`#1104` 已完成统一 `Flyout`、单帧自适应测量管线、`AvoidanceSession`、`OverlayManager` 互斥组、非重叠 `split_z` 合批与旧接口 `ViewBuilder::acrylic_flyout` / `floating_acrylic_column` 的全仓清理。
- `#1575`–`#1579` 采用「扩展—收缩」策略完成 `FlyoutExtent` 类型防呆、模态框与全仓弹层自适应高度收敛、旧非自适应定位原语 `place_anchored_popup*` 收口移除，以及三档视口契约测试矩阵与 CI 静态防回退门禁闭环。
