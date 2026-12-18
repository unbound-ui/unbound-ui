# 组件与浮层

## 1. 核心问题与定位
随着业务增长，团队很容易在各个页面私自拼装散落的“野生控件”或裸浮层容器，导致样式与材质割裂、状态生命周期失控、弹窗被外层滚动容器裁剪、常驻悬浮工具条抑制 Tooltip 或截断兄弟滚动区交互。本模块确立标准组件目录规范、局部状态生命周期以及覆盖五类官方浮层的统一架构体系（串联 ADR-0060、ADR-0069、ADR-0085、ADR-0087、ADR-0100、ADR-0106、ADR-0109、ADR-0112、ADR-0113、ADR-0118 与 ADR-0126）。

## 2. 核心概念模型
- **单一标准组件目录**：所有通用交互组件必须注册在统一的组件目录中；重叠能力（如普通滑块与区间滑块、普通输入框与只读复制框）通过描述符配置合并，禁止另起炉灶维护旁路组件库。
- **形态恒定原则**：同一组件在空闲、悬停、按下、聚焦、禁用等不同交互状态之间切换时，输出的图元拓扑结构保持恒定（只变属性不增减图元），使场景差分只需做轻量局部更新。
- **逻辑归属与渲染逃逸（ADR-0060）**：下拉菜单、Tooltip、模态框与常驻悬浮面在**逻辑树中依然挂在触发或声明它的父节点下**（继承主题与焦点组），但在**渲染层级与拾取排序上逃逸到统一浮层通道**，并按五段式 `ZBand` 硬分区（`Flow` / `WindowOverlay` / `Popup` / `Modal` / `TopMost`）严格隔离，摆脱父容器裁剪并杜绝魔法整数 Z 序覆盖。
- **五类官方浮层分类学（ADR-0126）**：所有脱离常规文档流的顶层界面统一归入五类官方浮层，禁止裸 `.portal_root()` 手拼或遗留 `FLOATING_ACRYLIC_Z_BASE`：
  1. **瞬态轻关闭弹层**：`Flyout`、`MenuFlyout`、`CommandBarFlyout`、`ComboBox`、`Select`、`Popover`、`Popconfirm`（`OverlayKind::Popover / Menu`，`ZBand::Popup`，外部点击与 `Esc` 轻关闭，默认 `OverlayMotionKind::PopupSlide`）。
  2. **模态与停靠抽屉**：`StandardModal`、`StandardAlertDialog` / `ContentDialog` 及收敛为 `StandardModal` 停靠变体的 `drawer_left` / `drawer_right`（`OverlayKind::Modal`，`ZBand::Modal`，强制 `FocusTrapLevel::Modal`、显式 `EscapePolicy` + `DefaultActionPolicy` 与背景无障碍裁剪，支持 `ResizableSpec`，默认 `OverlayMotionKind::ModalScale / DrawerSlide`）。
  3. **常驻与半常驻悬浮面**：`ViewBuilder::floating_surface()`（`FloatingSurfaceDesc`）、`window_content_overlay()` 与 `CanvasToolbar`（`OverlayKind::FloatingChrome / WindowOverlay`，`ZBand::WindowOverlay`，非阻断、不抢焦点、不触发轻关闭，按需组合 `AvoidanceSession` 分层避让与 `IdleAutoHideController` 空闲自动隐藏，默认 `OverlayMotionKind::Fade`）。
  4. **顶层状态与反馈**：统一 Fluent 2 通知宿主 `NoticeManager` / `NoticeHost`（`CompactPill`、`StandardCard`、`SystemBannerCard` 及 `NotificationHistoryStore` + `drawer_right` 历史抽屉，ADR-0131）、`Toast` / `ToastHost`、`ScaleOsd`、`TaskHud`（`OverlayKind::Toast / FloatingChrome`，`ZBand::TopMost` 或 `WindowOverlay`，非阻断且自动向 `AvoidanceSession` 注册排除区）。
  5. **提示与引导**：`ToolTip`（`ZBand::TopMost`，非阻断鼠标穿透）、`CommandPalette`（声明式托管宿主，`ZBand::Modal`，自动入焦与焦点归还）、`TeachingTip` 与 `Tour`（接入 `OverlayManager` 焦点与 `Esc` 退栈闭环）。
  > 边界澄清（ADR-0131）：历史 `Growl`、`Callout` 与旧 `NotificationCenter` 已零兼容层移除——页内通知横幅统一收口至带弹性多动作槽位的 `InfoBar`（`AlertDesc`）与 `BannerDesc`，顶层通知与历史回看统一由 `NoticeManager` / `NoticeHost` 与右侧历史抽屉接管；`Popup` 已标注弃用（由 `Flyout` / `FloatingSurface` 取代）。
- **统一表面材质、三档语义内边距与动效契约（ADR-0069 / ADR-0085 / ADR-0112 / ADR-0126）**：
  - 所有浮层底板统一经 `SurfaceChrome::overlay` 渲染，自动响应全局四档 `SurfaceStyle`（`Acrylic` 两 Pass 精确预乘合成、`Translucent`、`Solid`、`Flat`）与高对比度/无透明降级，严禁手写 `Token::OVERLAY_BG`、`Token::SURFACE_RAISED` 或独立 `BackdropRequest`；
  - 统一通过 `OverlayPaddingPreset::{None, Compact, Comfortable}`（`0dp` / `4dp` / `16·12·14·12dp`）声明内容密度；
  - 通过 `OverlayMotionKind` 声明入退场动效语义并在 `reduced_motion = true` 下由 `ResolvedOverlayMotion` 强制退化为 `0ms` 瞬切。
- **越界原生弹出窗宿主**：当浮层几何越出主窗口客户区边界或显式声明优先原生宿主时，应用运行时将其同步至无激活的原生弹出窗承载，并按目标显示器工作区自动防越界裁剪；原生弹出窗内的指针与滚轮输入按屏幕原点偏移换算回流至主应用运行时，不破坏主窗口焦点与输入法上下文；活跃拖拽缩放期间（ADR-0118）锁定原生弹出窗切换以防指针捕获中断。
- **文本编辑状态是唯一权威**：光标、选区、组合区间、水平滚动与闪烁都由同一份编辑状态归约；组合中的文本真实写入缓冲区，提交只替换组合区间，取消恢复组合前的快照。
- **标题栏是一等标准组件**：三段式标题栏（左插槽 / 标题 / 右插槽）叠加三个等宽窗口控制按钮，全部由组件目录提供。它只声明外观与插槽，**不调用任何窗口接口**；拖拽、最小化、最大化切换与关闭统一由冒泡兜底产出窗口命令。
- **背景带的最低优先级命中区**：标题栏空白处由一个纯装饰控件发射最低层级的命中区，只充当冒泡起点而不拦截，因此页面上任何正常控件都天然压在它之上。
- **外壳与展厅组合层**：除“单个控件”外，还有一类**跨页面复用的外壳积木**（几何矢量图标、图标按钮、品牌徽标、侧边栏分组标题与导航项、特性入口卡片、首屏横幅背景）。它们以 `unbound_widgets::shell` 模块整体提供，由 `unbound-app` 的 `ViewBuilder`（`shell_icon` / `icon_button` / `brand_badge` / `sidebar_section` / `sidebar_item` / `feature_card` / `stage_box` / `showcase_card` / `page_header`）与展台、启动器共同组合。这类积木不进入 `WidgetCatalogId`：一个组合层模块往往同时提供多个描述符，若逐个登记会让控件词汇表的数量契约失真；它们同样受“形态恒定”约束，由展台的无头测试直接覆盖其跨状态图元数量。
- **整栏侧边栏是一等标准组件**：面板底色与描边、分组小节、条目胶囊、尾部徽标与页脚固定项收敛为同一个组件条目，由同一份垂直排版结果驱动绘制、命中切分与无障碍子节点。选中项与悬停项分别由描述符的“激活标识”与“悬停标识”给出，二者可以同时落在不同行——因此“一条选中 + 另一条悬停”只是两次字段变更，而不是两套互斥状态机。

## 3. 浮层生命周期、自适应定位与非阻断共存

```mermaid
flowchart LR
    Trigger["声明或触发浮层"] --> Classify{"阻断 / 轻关闭 vs 非阻断？"}
    Classify -->|"Modal / Popover / Menu"| Save["记录焦点并按需安装 FocusTrapLevel::Modal"]
    Classify -->|"FloatingChrome / WindowOverlay / Toast / Tooltip"| NonBlock["非阻断通道（不抢焦点 / 不挡 Tooltip / 不截兄弟滚轮）"]
    Save --> Measure["单帧 Taffy 自适应测量 + 锚点翻转 + 视口安全区钳制"]
    NonBlock --> Measure
    Measure --> Avoid["视口级 AvoidanceSession 分层避让 + SurfaceChrome::overlay 渲染"]
    Avoid --> Portal["逃逸至五段式 ZBand 浮层通道"]
    Portal --> Close{"关闭或空闲隐藏（EscapePolicy / Light-Dismiss / IdleAutoHide）"}
    Close --> Restore["卸载或零命中穿透，阻断浮层归还原焦点"]
```

## 4. 关键设计取舍
- **描述符即配置，状态归运行时池**：组件本身是轻量无状态的纯数据描述符，交互产生的瞬态（如输入文本、滑块拖拽、滚动偏移）由运行时按稳定键统一托管，并在节点离开视图树时自动触发卸载回收；可调尺寸浮层通过 `ResizableSpec` 与四级 `UiStateScope`（`Ephemeral` / `Scoped` / `Session` / `Persistent`）显式声明尺寸记忆生命周期，框架层严守零磁盘 I/O（ADR-0062 / ADR-0118）。
- **单帧自适应测量与正交避让（ADR-0100 / ADR-0106）**：弹层与模态框在同帧内先由 Taffy 测量真实内容高度，再执行锚点翻转与视口安全边距钳制，彻底废除 `320/340/360/520dp` 等经验高度上限；同层常驻悬浮面通过 `AvoidanceSession` 的滞回与换边粘性消解重叠，瞬态弹层与 Toast 绝不反向推挤底层常驻 HUD。
- **形态恒定只管交互态**：悬停、按下、聚焦、禁用之间只变属性不增减图元；而语义状态切换（如最大化 ↔ 还原）允许更换图元拓扑，因为它不属于同一段交互序列，强行复用反而会让还原图标出现遮挡色块。

## 5. 边界、不变量与静态门禁
- **非阻断 Tooltip 与滚轮共存不变量（ADR-0060 / ADR-0100 / ADR-0126）**：所有 `OverlayKind::is_non_blocking()` 浮层（`FloatingChrome`、`WindowOverlay`、`Tooltip`、`Toast`）强制满足 `blocks_tooltips() == false` 与 `blocks_sibling_wheel() == false`，绝不抑制宿主窗口或悬浮面内部控件的托管 Tooltip，也不截断底层画布或兄弟滚动区的滚轮事件；`IdleAutoHideController` 进入完全隐藏态时必须零命中穿透。
- **零编译静态防回退门禁（ADR-0106 / ADR-0126）**：
  - `scripts/check_overlay_hygiene.py` 拦截全仓 `FLOATING_ACRYLIC_Z_BASE` 回流，以及核心已收口运行态浮层模块手写 `Token::OVERLAY_BG` / `Token::SURFACE_RAISED` / 独立 `BackdropRequest`；
  - `scripts/check_popup_adaptive_height.py` 拦截未注册经验高度上限常量与旧非自适应定位原语回流；
  - `scripts/check_design_guide_sync.py` 守卫 `ui-design`（L3 `L3-unbound-ui/`） 路由预算、链接与 `canonical.rs` 控件名同步。
- **目录全覆盖原则**：所有标准组件必须在组件展台中提供可交互演示，不存在未收录的孤立控件；外壳与展厅组合层的积木同样必须在展台中可见，只是以组合场景而非独立目录条目的形式出现。
- **单行文本必须自带宽度约束**：文本排版只按矩形原点输出字形，既不换行也不裁切；任何把文案放进固定宽度行内的组合控件（如特性卡片的标题/副标题）必须在发射前按可用宽度做省略号截断，否则长文案会压到同一行右侧的装饰图元上。
- **整栏组件不得内建滚动**：侧边栏只渲染落在自身矩形内的行，放不下的内容由调用方通过调整矩形高度或切换折叠模式处理。内建滚动会让场景形状随滚动位置变化，破坏“只修补变化切片”的前提，也让滚动状态出现两份互相竞争的持有者。
- **共享一行的左右分栏禁用按百分比定宽**：标题列若使用 `width: 100%` 与右侧操作区共享同一个 `row`，会把操作按钮挤出可视区；必须改用弹性填充（`flex_grow = 1` 且最小宽度 `0`）。
- **焦点归还、键盘会话与无障碍裁剪契约（ADR-0087 / ADR-0109 / ADR-0113）**：模态浮层与停靠抽屉打开时严禁键盘焦点逃逸到背景层，并自动裁剪背景无障碍子树；`EscapePolicy::StrongModal` 吞没 `Esc` 绝不向下穿透，高危确认采用 `DefaultActionPolicy::CancelSafe`；浮层关闭后必须将焦点精确归还给打开它的触发元素。
- **禁止组合文本双镜像**：组合串必须写入真实缓冲区，禁止在控件外另行保存一份“预编辑文本”再在提交时拼接，否则光标、选区与剪贴板会与可见文本不一致。
- **可点击控件必须消费按下**：任何按钮、输入框、搜索框在按下阶段必须消费事件。漏消费会让事件继续冒泡到标题栏背景带，被兜底解释成一次窗口拖拽，用户看到的现象是“点按钮却把窗口拖走了”。
- **组件不得直接操作窗口**：标题栏与窗口控制按钮只表达意图，禁止在组件内部调用平台接口，否则业务的拦截逻辑将无法生效。
- **原生弹出窗绝不抢占主窗焦点与渲染表面**：原生弹出窗仅承载越界或显式请求的浮层，生命周期与主窗口严格隔离，宿主最小化、隐藏或关闭时自动级联回收，绝不覆写主窗口交换链或实例化独立应用。
