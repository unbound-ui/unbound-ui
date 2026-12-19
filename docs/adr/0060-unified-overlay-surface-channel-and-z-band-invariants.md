# ADR-0060：统一浮层通道（OverlaySurface）与五段式 Z 域分层不变量

**Status**: accepted（注：本文五段式 `ZBand` 边界表已由 [ADR-0147](0147-seven-tier-layer-system-and-adaptive-slider.md) 的 8 档 `LayerTier` 取代，`unbound_abi::ZBand` 已于 `#2334` 物理删除。）

**Related**: 修订 [ADR-0056（AddressBar 内置锚定式面包屑下拉浮层契约）](0097-address-bar-anchored-breadcrumb-dropdown-contract.md)；关联 [ADR-0042（WidgetOutput 局部裁剪表）](0042-widget-output-local-clip-table.md)、[ADR-0044（控件命中路由契约）](0044-widget-hit-routing-and-showcase-interaction-contract.md)、[ADR-0045（四级测试与离屏 Harness）](0045-four-tier-testing-and-offscreen-harness.md)、[ADR-0087（桌面级焦点树、输入仲裁与 Focus Adorner 分层不变量）](0087-desktop-focus-and-input-arbitration-architecture.md)、[#489](https://github.com/unbound-ui/unbound-ui/issues/489)

## Context

`unbound-ui` 此前已经具备 `PORTAL_Z_BASE = 1000`、`OverlayManager`、`ViewBuilder::overlay_layer` 与 `unbound_input::PORTAL_LAYER` 等浮层基础设施，但在复合控件内置弹层与全仓 Z 序管理上存在两处系统性缺口：

1. **内置弹层绕过 Portal 通道**：部分自带下拉菜单、溢出菜单、日期弹板或悬浮面板的控件（如 `AddressBar`、`NavigationView`、`Toolbar`、`CalendarDatePicker`、`Combobox`、`ToggleSplitButton`、`PresetNumberInput`、`HoverCard`、`AlertDialog`）直接在 `WidgetOutput::primitives` 中以 `desc.z + 小偏移`（例如 `AddressBar` 的 `454..456`）内联发射弹层图元与子热区。由于同一页面上的普通非弹层控件默认 Z 值可达 `690`（`Image`）、`703`（`Button`）、`705/740`（`ScrollBar`），GPU 排序后必然出现普通按钮/图标叠在下拉菜单之上的严重遮挡；同时内联弹层无法逃逸祖先 `ClipScope`、命中热区停留在常规 UI 层导致点击穿透，且缺少统一视口边界钳制与自动翻转。
2. **平坦无约束的魔法 Z 常量**：全仓百余个控件各自硬编码 `10..960` 及 `1020 / 2900 / 8000` 等离散 Z 值，缺乏单一真相源的 Z 域硬分区与自动化门禁，任何新增控件只要手写 `popup_z = z + 4` 就会复现同类穿透。

## Decision

1. **在 `unbound-abi` 建立单一真相源的五段式 `ZBand` 硬分区契约**：
   - `Flow`（`0..=999`）：普通常规流控件（按钮、图片、地址栏本体、滚动条、标题栏等），硬不变量为所有非浮层控件及其内部偏移严禁达到 `PORTAL_Z_BASE (1000)`；
   - `WindowOverlay`（`1_000..=9_999`）：窗口级内容覆盖层（压过常规工作区但低于一切菜单与弹窗；扩充至 `9_000` 深度带宽以容纳多层复合控件子树，避免单个控件 `+705..+745` 内部跨度引发鸽巢溢出）；
   - `Popup`（`10_000..=49_999`，步进 `200`）：锚定下拉菜单、溢出菜单、右键菜单、日期弹板、`Popover`、`Combobox` 等，按栈序递增支持多层嵌套；
   - **Band 上界防穿透硬不变量（双态守卫）**：`SceneCollector` 与 `unbound-app` 运行时在收集节点输出时依据节点根 `z_base` 所属 `ZBand` 强制执行上界守卫——所有派生图元 `z16`、背板 `BackdropRequest.z` 与命中热区 `z` 均严格钳制于 `band.max()` 以内，从物理上杜绝静默跨段击穿 `Popup` 应用内亚克力 `split_z`；同时记录 `ZBandOverflowRecord` 诊断并在 Debug 模式下输出告警，使越界尝试在开发与 CI 阶段即时暴露。
   - `Modal`（`50000..=59999`，步进 `500`）：模态遮罩、`AlertDialog`、`Drawer` 等，始终压在普通 `Popup` 之上（模态层内弹出的子浮层自动继承当前层基准再递增）；
   - `TopMost`（`60000..=64999`，步进 `100`）：`Tooltip`、`Toast`（`OverlayKind::Toast`，通过 `OverlaySurface::toast(...)` 以 `with_clip_to_bounds(false)` 直发并由多张不重叠卡片共享同一 `toast_split_z`）、拖拽幽灵代理等顶层非阻塞反馈层。
2. **在 `WidgetOutput` 上引入独立的 `OverlaySurface` 浮层通道，并由 `SceneCollector` 统一提升**：
   - `WidgetOutput` 新增 `overlays: SmallVec<[OverlaySurface; 1]>`；控件内置弹层中的所有图元、子热区与局部裁剪均只写从 `0` 起算的局部相对 Z，彻底消除控件侧手写绝对 `popup_z` 的可能；
   - `SceneCollector::push` 收集 `output.overlays` 时强制执行五项不变量：
     1. **按 `overlay.key` 分配并复用 `ZBand` 基准深度**（同一弹层跨多步发射如外框 + 文本层时共享同一基准深度）；
     2. **裁剪逃逸（Clip Escape）**：忽略祖先 `clip_stack`，仅应用弹层自身 `clips` 与可选 `bounds` 自裁剪；
     3. **屏幕空间锚定与不透明度继承**：若存在祖先 `transform_stack`，将弹层边界与图元/热区投影到屏幕空间后以 `transform_idx = 0` 发射（避免父容器缩放扭曲弹层），同时继承 `active_opacity`；
     4. **门户命中层抬升（Portal Hit Layer）**：所有弹层热区强制抬升至 `unbound_input::PORTAL_LAYER` 并叠加分配后的绝对 Z，同时保留 `hit_owners` 逻辑父链归属以维持向后兼容；
     5. **毛玻璃背板同步**：若 `OverlaySurface` 携带 `BackdropRequest`，自动将其 `z` 覆写为最终分配的 `overlay_z`，保证 `backdrop_overlay_split_z` 永不错位。
3. **统一视口边界钳制与自动翻转**：
   - 控件内置弹层定位统一基于视口矩形执行边界钳制与底部空间不足时的向上翻转（复用 `place_anchored_popup`），避免贴近窗口边缘的下拉菜单掉出视口。
4. **全量清零存量内联弹层控件 + 三道防复发护栏**：
   - 首批迁移 `AddressBar`，并同步清零 `NavigationView`、`Toolbar`、`CalendarDatePicker`、`Combobox`、`ToggleSplitButton`、`PresetNumberInput`、`HoverCard`、`AlertDialog` 等全部存量内联弹层控件；
   - 建立 API 契约、单测不变量门禁（校验常规流 `< PORTAL_Z_BASE` 与弹层逃逸/抬升不变量）以及 L3 `OffscreenTestHarness` 像素级回归测试三道防线。

## Considered Options

- **仅调高 `AddressBar` 魔法 Z 常量**：无法解决祖先 `ClipScope` 裁切、常规命中层点击穿透、多弹层叠放顺序以及其余 8 个存量控件的同类隐患，予以否决。
- **同步重构 GPU 着色器与 `BackdropRequest` 管线以启用硬件多 `PassLayer`**：利用 `SortKey` 高 8 位实现物理层隔离是可行的远期演进方向，但当前 `cull.comp` 与 `backdrop_overlay_split_z` 均以 `z` 切分为前提，同步改造成本高且不能替代裁剪逃逸与 `PORTAL_LAYER` 命中隔离；因此本期优先落地 `OverlaySurface` + `ZBand` 架构，硬件多 `PassLayer` 留作后续独立演进。
- **强制所有含弹层控件拆到 `unbound-app` 胶水层挂载 `ViewBuilder::overlay_layer`**：会破坏 `unbound-widgets` 的自包含与独立可测性，且每个复合控件都要维护一套胶水代码，予以否决。

## Consequences

- `WidgetOutput` 增加空默认为零开销的 `overlays` 字段，所有既有无弹层控件无需修改即可完全兼容；
- 宿主侧依赖 `address_bar_sub_node` 与 `address_bar_owns_node` 的既有事件路由保持向后兼容，升级后自动获得防遮挡、防裁切与防点穿保护；
- 未来任何新增控件只要将弹层写入 `WidgetOutput::overlays`，即可自动满足全部层级、裁剪、命中与背板切分不变量，不再依赖人工记忆 Z 常量。

## 后续修订注记（#2227 / #2228 / #2229 / #2230）

- **单一深度真相源 `ZResolver` 全发射器收口**：`unbound-app` 布局后发射管线（`media`、`surfaces`、`canvas`、`address_bar`、`navigation`、`text`、`controls`、`overlays`、`scopes`）全部收口至 `layout_pending::z_resolver::ZResolver`。凡处于浮层域（`z_base >= PORTAL_Z_BASE (1000)`）的全部图元均严格钳制在 `[z_base, z_base + 63]` 原子包络内，彻底消除 `WindowContentOverlay(1020) + Image(690) = 1710` 等裸线性越界；容器派生图元（`BoxSurface`、`BoxOutline`、`InteractiveHit`）取消构建期预烘焙绝对 `z`，改为仅存储相对偏移 `local_z_offset` 并在布局后发射阶段统一解析。
- **`WindowContentOverlay` 单一常量与 `FloatingSurface` 基线避让**：`WORKSPACE_Z_WINDOW_CONTENT_OVERLAY` 统一对齐至 `WINDOW_CONTENT_OVERLAY_Z_BASE = 1020`，彻底消除 `660` / `1020` 双常量分裂；`WindowContentOverlay` 正式纳入 `OverlayStack` 与 `OverlayStackAudit` 视野，在其激活时非重叠浮层分层算法将 `FloatingSurface`（`OverlayKind::FloatingChrome`）起始基线抬升至 `window_content_overlay.z_index + 128` 以上。
- **GPU 64-bit `PassLayer` 物理分层延后决策**：启用 `SortKey` 高 8 位 `PassLayer` 硬件物理分层与按 `(PassLayer, split_z)` 重写多 Pass 调度涉及渲染器全链路改造，本轮明确延后至独立后续架构里程碑；当前以 `ZResolver` 原子包络、运行期 7 项 `OverlayStackAudit` 帧审计、静态 `check_overlay_hygiene` 门禁及 L3 离屏背景像素断言作为跨层防穿透保障。
