# 跨窗原样拖拽快照、防遮挡联合布局与常驻幽灵宿主架构（承接 ADR-0051）

- **Status**: accepted

在 ADR-0051 建立进程级强类型拖拽仲裁、结构化 `GhostPurpose` 与 Windows 跨权限桥接之后，真实业务与多窗工作台进一步暴露出四类体验与稳定性短板：其一，元素拖拽仍停留在抽象文案胶囊或整页撕出，缺少被拖控件子树的 1:1 原样视觉反馈；其二，预览图、多选数量徽章与 `DragFeedbackHud` 胶囊各自定位时易互相遮挡或在屏幕边缘溢出；其三，每次跨窗拖拽临时建/拆透明幽灵窗会带来延迟与 Win32 `CS_OWNDC` + `WS_EX_LAYERED` 冲突，且指针穿过本进程多窗间隙时过早进入 OLE `DoDragDrop` 会阻断进程内直通、开启 `IDragSourceHelper` 会产生双影、`DoDragDrop` 阻塞主循环导致幽灵窗冻结；其四，连续重绘分支曾跳过主循环心跳更新，OLE 模态拖拽与系统菜单也缺少 `MainLoopModalGuard` 守卫，容易触发假死误报。

因此我们在 `unbound-gpu`、`unbound-widgets`、`unbound-platform` 与 `unbound-app` 中承接 ADR-0051，确立跨窗原样拖拽的完整四层架构裁决。

## 关键架构裁决

1. **元素原样拖拽快照（混合采集 + 离屏共享纹理、`K = 3` 叠牌、`420×320dp` 包络羽化）**：
   - **混合子树采集与剥离外框裁切**：`extract_subtree_snapshot` 从已提交的 `WidgetOutput` 场景中按 `SubElement` 归属提取目标元素及其子树图元（`ElementPrimitiveSnapshot`），将坐标系归一化至 `(0, 0)`，并剥离祖先滚动容器/视口裁切节点，仅保留元素内部圆角与局部裁切，避免滚出视口一半的元素被切残。
   - **离屏共享纹理零拷贝复用**：`unbound-gpu` 通过 `SharedSnapshotTexture` 在同一 `Arc<Gpu>` 上以透明 `RGBA(0, 0, 0, 0)` 清屏离屏光栅化并转换至 `SHADER_READ_ONLY_OPTIMAL`（支持 `SnapshotFeather` 右/下边缘透明羽化）；任意同 GPU 窗口的 `Renderer` 均可通过 `register_external_texture` 零拷贝采样该槽位，单窗路径也可直接内联重放 `DragSnapshotComposite`。
   - **`K = 3` 多选叠牌与视口外同类补板**：`compose_drag_snapshot` 最多采样 `DEFAULT_MAX_MULTI_SELECT_SAMPLES = 3` 层（主选层 + 至多 2 个次选层，按错位 `[8, 6]dp` / `[16, 12]dp`、微倾角 `±0.045rad` 与递减透明度 `1.0 / 0.85 / 0.70` 堆叠）；若多选数量超出当前可见采样数，按缺口在背面合成等尺寸同圆角主题底板（`backplate_fill` / `backplate_border`），无需把不可见列表项强制布局出来。
   - **`420×320dp` 1:1 安全包络与单向羽化**：`DEFAULT_SNAPSHOT_ENVELOPE_SIZE = [420.0, 320.0]`；合成尺寸未越界时保持 1:1 完整呈现，越界时严禁等比缩放糊化文本与控件，而是保持 1:1 比例裁切并在右/下边缘施加 `DEFAULT_FEATHER_EXTENT_DP = 32.0` 的渐隐羽化，提示“原样局部截取”。

2. **`DragCompositeLayout` 防遮挡联合布局**：
   - 统一求解器 `DragCompositeLayout::solve`（含多屏 `solve_multi_monitor`）将**预览主体（`preview_rect`）**、**多选右上角数字徽章（`count_badge`，仅 `total_count >= 2` 时生成，上限 `"9999+"`）**与 **`DragFeedbackHud` 胶囊（`hud_rect`）**作为单一联合刚体在目标显示器 `work_area` 内求解。
   - 默认位于光标右下方并保留光标避让偏移（`DRAG_COMPOSITE_CURSOR_OFFSET`），当右/下空间不足时自动执行四象限（`BottomRight` / `BottomLeft` / `TopRight` / `TopLeft`）与胶囊上下翻转（`BelowPreview` / `AbovePreview`），确保三者互不重叠、不遮挡指针热点且不溢出屏幕工作区。
   - 联合输出严格分层的 `Z` 序（`preview_z < badge_z < hud_z`）与紧包围矩形 `envelope_rect`、外扩阴影边距（`DRAG_COMPOSITE_SHADOW_PAD_DP = 12.0`）后的 `window_bounds`，供同窗浮层与跨窗幽灵宿主统一消费。

3. **常驻无 `CS_OWNDC` 跨窗透明幽灵宿主与跨平台对等策略**：
   - **独立无 `CS_OWNDC` 窗口类与常驻池化**：Win32 平台为 `GhostPurpose::DragProxy` 与透明浮层注册独立窗口类，显式剔除 `CS_OWNDC | CS_CLASSDC` 以根除 `WS_EX_LAYERED` 透明合成冲突；`FloatingHost` 常驻持有池化的 `GhostPurpose::DragProxy` 窗口，空闲时 `SW_HIDE` 隐藏保活、拖拽开始零建窗开销即刻复用并同步最新 `SharedSnapshotTexture` 与 `DragCompositeLayout` 边界。
   - **统一虚拟桌面坐标**：跨屏坐标统一经虚拟桌面物理像素坐标系（`screen_physical_to_client_logical` / `virtual_desktop_hit_to_client_logical`）与当前目标监视器 DPI/work_area 对齐，消除多屏异构缩放下的幽灵窗漂移。
   - **仅进第三方窗延迟触发 OLE 与禁用 `IDragSourceHelper`**：`InProcessFileDragSession::should_handoff_to_external_ole` 仅在指针经 OS 顶层 Z 序探测确认落在第三方进程窗口（`target_hwnd: Some(_)`）且 `HoldGate` 未武装时才交由 OLE `DoDragDrop` 接管；指针在本应用窗口之间跨越桌面空白间隙（`target_hwnd: None`）时保持进程内直通，绝不提前切入 OLE。进入 `DoDragDrop` 时默认保持 `OutboundDragModalDriver::disable_drag_source_helper = true`，禁止 Shell 生成 `SHDRAGIMAGE` 与自绘幽灵窗产生双影。
   - **模态实时驱动**：`begin_outbound_drag_with_driver` 在 `QueryContinueDrag`、`GiveFeedback` 与 `16ms` 模态回退定时器（`DEFAULT_DRAG_MODAL_TIMER_INTERVAL_MS = 16`）中直接驱动幽灵窗位姿与 `on_pointer_move` 反馈，避免反馈积压到 `DoDragDrop` 返回后才刷新。
   - **X11 / Wayland 对等策略**：Linux 侧由 `linux_dnd` 抽象统一编码 `text/uri-list` 与 `TabTearPayload`、维护 `DragIconBitmap` 预乘 `ARGB8888` 载荷；X11 通过 `XdndSourceState` 显式过滤幽灵代理窗 XID 后执行 XDND v5 源端协商，Wayland 通过 `wl_data_device` / `wl_data_source` 挂载拖拽图标表面并结合 `xdg_popup` + `xdg_positioner` 约束浮层对齐，保证跨平台无双影、不挡热区、行为一致。

4. **主循环心跳与模态守卫**：
   - `MainLoopHeartbeat` 追踪 `MainLoopPhase`（含事件派发、连续重绘与 `ModalLoop`）与推进时间戳，修复连续重绘路径未刷新心跳导致看门狗误判卡死的问题。
   - `MainLoopModalGuard`（RAII 守卫，支持嵌套计数与 panic unwind 自动恢复）强制包裹 Win32 OLE `DoDragDrop`、原生/自绘菜单及模态循环入口，使心跳看门狗在 OS 合法接管消息泵期间识别 `modal_depth > 0` 而暂停假死告警，并在退出后立即恢复正常检测。

5. **窗内重排原样子树快照预览与兜底标题绘制**：
   - `AppRuntime` 在每帧清空 `SceneCollector` 之前将上一帧已提交场景缓冲至 `SceneSnapshotSource`，`ViewBuilder` 通过 `capture_element_snapshot`、`capture_drag_snapshot_composite`、`mount_drag_snapshot_preview_overlay` 与 `clear_drag_snapshot_preview` 为窗内重排提供零冷启动原样子树快照预览。
   - `PanelStack`、`ReorderableList`（含设置页可排序卡片组与网络镜像规则列表）以及 `NavigationView` 统一接入 `DragPreviewSource::Snapshot` + `DragCompositeLayout::solve` 管线，自动复用 `420×320dp` 1:1 裁切与 `32dp` 右/底羽化、`K = 3` 多选叠牌与 `"9999+"` 计数徽标，并在拖拽取消或结束时清理快照缓存与浮层节点。
   - 当源子树快照尚未生成或为空时，自动降级至 `ReorderGhostBarWidget`，其 `emit_laid_out` 使用 `text_ctx.shape_line_ellipsized` 真实绘制拖拽把手与省略号标题文本，保证兜底路径仍具备完整可读反馈。

## Considered Options

- **对超大元素快照做等比缩小以塞入 `420×320dp` 框内**：会导致文字与精细图标模糊失真，无法做到“原样拖拽”；改用 1:1 裁切配合右/下 `32dp` 透明羽化兼顾清晰度与视觉边界提示。
- **拖拽启动即同步调用 `DoDragDrop` 并依赖 `IDragSourceHelper` 绘制系统拖拽图**：指针在自绘多窗间移动或穿过窗间缝隙时会被 OLE 模态循环锁定且与自绘 `DragFeedbackHud` 产生双影；改为仅进第三方窗延迟触发 OLE + 禁用 `IDragSourceHelper` + 常驻幽灵宿主实时驱动。
- **每次跨窗拖拽临时创建并销毁分层幽灵窗口**：Win32 创建与 Vulkan 表面重建耗时导致起拖首帧掉帧，且混用主窗口 `CS_OWNDC` 类会触发分层透明失效；改为独立无 `CS_OWNDC` 窗口类与常驻隐藏池化复用。
- **通过拉长看门狗静态超时阈值来掩盖 OLE/菜单期间的心跳告警**：会同时削弱真实主线程死锁的检出灵敏度；改为修复连续重绘心跳推进并以 `MainLoopModalGuard` 显式区分合法模态循环与真实卡死。

## Consequences

- 跨控件、跨 Tab 与跨窗口拖拽均复用同一套 `ElementPrimitiveSnapshot` → `SharedSnapshotTexture` → `DragCompositeLayout` → 常驻 `DragProxy` 管线，消除多套局部拖拽渲染分叉。
- Win32 透明/分层幽灵窗必须使用无 `CS_OWNDC`/`CS_CLASSDC` 的专用窗口类，任何新增透明原生辅助窗均须遵守此约束。
- 外部应用或新控件只需接入 `extract_subtree_snapshot` 与 `DragCompositeLayout::solve`，即可自动获得 `K = 3` 叠牌、`420×320dp` 羽化、防遮挡徽章/HUD 与跨窗零拷贝预览，无需自行处理多屏坐标、OLE 延迟切出或模态心跳守卫。
- 关联规格追踪：Ref #1110、#1111、#1112、#1113、#1114、#1115、#2965、#2966；承接 ADR-0051。
