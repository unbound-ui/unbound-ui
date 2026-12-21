# ADR-0163：六条核心框架接缝深化与统一输入路由仲裁管线

- **状态**：已采纳（关联 Spec `#2522`、实现工单 `#2523` / `#2524` / `#2525` / `#2526` / `#2527` / `#2528`）
- **日期**：2026-12-21
- **交叉引用**：[ADR-0147](0147-seven-tier-layer-system-and-adaptive-slider.md)、[ADR-0150](0150-widget-gesture-absorption-and-z-aware-dismiss.md)、[ADR-0158](0158-focus-landmark-folding-lifecycle-and-guardrails.md)、[ADR-0162](0162-standard-desktop-settings-preset-and-unified-banner.md)

## 背景

随着通用桌面应用复杂度增长，窗口生命周期、外观材质、门面上下文、受控表单与滚动、浮层管理以及键盘输入路由六个边界逐步暴露出双轨定义、浅组合重载与隐式状态竞态：

1. **窗口遮挡双发与消费布尔冗余**：`AppEvent::Occluded(bool)` 与 `AppEvent::WindowOccluded(bool)` 并存导致双分支与翻倍派发；`WidgetReduceOutcome` 用两个布尔字段允许“未消费但强吸收”的非法组合。
2. **后景材质偏好分裂**：`unbound-settings-core`、`unbound-theme` 与 `unbound-settings` 分别维护名称与变体不一致的材质枚举，需要跨层手工转换函数。
3. **门面镜像上下文与扁平导出**：`unbound-ui` 维护 `PendingContextOp` 排队枚举与镜像 `AppContext`，同时根模块缺少精简 `prelude` 与按域具名子模块。
4. **表单双轨命名、陈旧滚动回读与浅重载膨胀**：`bind_slider` / `bind_switch` 与 `*_bound` 平行存在；滚动写入延迟至帧尾消费导致同帧回读旧偏移；`scroll_view*` 膨胀为 10 个排列组合方法。
5. **浮层锚点弱类型与层级碎片**：锚点接受裸 `u64` 并在未挂载时静默裁剪；公开 API 缺少统一 `LayerBand` 枚举；部分浮层关闭时缺少失焦闭环，并残留未接线草稿与多余槽位入口。
6. **输入路由缺少单一有序仲裁接缝**：模态陷阱、浮层、文本输入/IME 捕获与快捷键作用域缺少统一四级管线契约，且普通 `AppEvent::Text` 在已被焦点控件消费后仍可能进入应用兜底。

## 核心决策

1. **单义遮挡事件与三态消费语义（`#2523`，延续 ADR-0150）**：
   - 物理删除 `AppEvent::Occluded(bool)`，仅保留 `AppEvent::WindowOccluded(bool)`，消除双发。
   - 在 `unbound-widgets::ergonomics` 引入三态枚举 `WidgetEventHandling`（`Ignored` / `Observed` / `Absorbed`），替换 `WidgetReduceOutcome` 中两个独立布尔字段，在编译期排除“未消费但强吸收”的非法组合，保持 `intent: Option<WidgetIntent>` 正交。

2. **六态 `BackdropPreference` 单源统一（`#2524`，对齐 ADR-0162）**：
   - 以 `unbound_settings_core::BackdropPreference`（`None` / `Mica` / `Tabbed` / `Acrylic` / `System` / `Transparent`，`snake_case` 主格式）作为唯一权威枚举。
   - 删除 `unbound_theme::BackdropPreferenceKind` 及 `backdrop_kind_to_core` 转换函数；`unbound-theme` 与 `unbound-settings` 统一重导出 `BackdropPreference`。仅在用户配置 JSON 反序列化边界保留历史变体 `serde(alias)` 豁免（如 `mica_alt`）。

3. **门面去镜像化与分级导出（`#2525`）**：
   - 物理删除 `unbound-ui` 中的 `PendingContextOp` 排队枚举与镜像 `AppContext`，由门面适配器直接借用运行时 `unbound_app::AppContext`。
   - 在 `unbound-ui` 建立精简 `prelude` 与按域具名子模块（`widgets` / `theme` / `input` / `math` / `abi` / `platform`），同步瘦身 `unbound-app::prelude`。

4. **受控绑定统一、原子滚动读写与 `ScrollViewConfig` 单入口（`#2526`）**：
   - 物理删除 `bind_slider` 与 `bind_switch`，统一收敛至 `*_bound` 绑定命名风格并保证首帧挂载零反向发射。
   - 写入滚动命令（`ScrollTo` / `Reset`）时对读取端原子可见，消除帧尾延迟导致的陈旧偏移回读。
   - 以单一 `scroll_view(key, ScrollViewConfig, build)` 取代原有的 9 个排列组合浅方法（`scroll_view_with`、`scroll_view_with_persistence`、`scroll_view_with_visibility`、`scroll_view_with_visibility_and_persistence`、`adaptive_scroll_view`、`adaptive_scroll_view_with`、`adaptive_scroll_view_with_visibility`、`scroll_view_both_with_visibility`、`scroll_view_both_with_visibility_and_persistence`）。

5. **`OverlayHost` 强类型锚点、公开 `LayerBand` 与失焦闭环（`#2527`，延续 ADR-0147）**：
   - 引入强类型 `MountedKey(u64)` 与 `OverlayAnchor`（`SelfKey` / `Mounted(MountedKey)`），并将 `OverlayManager::popover` 签名收口为接收 `OverlayAnchor`；新增 `unmounted_anchor_prune_count()` 用于观测未挂载锚点裁剪。
   - 公开唯一五档层级枚举 `LayerBand`（`Flow` / `Chrome` / `Popup` / `Modal` / `TopMost`），提供 `layer_tier()`、`base_z()` 与 `from_z()` 与场景收集器及开发者工具单源对齐。**（2026-12-21 修订：见 [ADR-0164](0164-wave2-framework-usage-deepening.md) / `#2540`，`LayerBand` 浅薄包装已物理删除，统一回归 `unbound_abi::LayerTier` 单源并引入强类型 `LayerDepth` 取代 `RawNodeDesc::z_index(i32)` 与裸 `OUTLINE_Z_*`。）**
   - 新增 `blur_on_dismiss` 与 `with_blur_on_dismiss(bool)` 补齐浮层关闭时的自动失焦与焦点归还闭环。
   - 物理删除 `layer_contract.rs` 中未接线的五个草稿符号（`OwnerScope`、`OwnerScopeResolution`、`resolve_owner_scope`、`StageFocusScope`、`is_narrow_dismiss_exempt`）以及遗留槽位入口。

6. **统一输入路由四级单向有序仲裁接缝（`#2528`，延续 ADR-0158）**：
   - 在 `unbound-input::routing_pipeline` 新增 `InputRoutingStage`、`RoutedKeyKind`、`InputRoutingSnapshot`、`InputRoutingDecision` 与 `InputRoutingPipeline`，锁定严格优先级顺序：
     `ModalTrap`（自动捕获 `Tab` / `Esc`，防裸键冒泡至底层页面）→ `OverlayLayer`（浮层按键与轻退）→ `TextInputCapture`（IME 预编辑与文本输入聚焦态自动阻断非豁免快捷键）→ `ShortcutScope`（作用域快捷键栈）。
   - 在 `unbound-app::input_arbiter::InputArbiter` 提供 `classify_routed_key` 与 `arbitrate_routing_pipeline` 桥接至该唯一管线。
   - 在运行时事件分发中拦截已被焦点控件消费的普通 `AppEvent::Text`，确保其仅在未消费时进入 `Application::reduce` 应用兜底（同时保留 `ime_commit_notify` 的 ADR-0011 同步契约与 `is_widget_consumed()` 观测语义）。
   - **（2026-12-21 修订：见 [ADR-0166](0166-event-routing-scroll-and-layer-unification.md) / `#2610`–`#2613`，过渡枚举 `InputRoutingDecision` 与 `InputRoutingPipeline::arbitrate` 已物理移除，并彻底清除代码层 `z_index >= PORTAL_Z_BASE` 事件与遮挡边界判据。）**

## 已否决方案及原因

- **全量域能力句柄大搬家（拆解数百个上下文与视图构建器方法）**：破坏面极大且收益分散，本轮延后。
- **全仓裸整数键全局强类型替换**：跨包机械改动成本过高；本轮仅在 `OverlayAnchor` / `MountedKey` 关键故障点局部强类型化。
- **`AppEvent` 全量拆分为二级枚举**：会打穿下游穷举匹配，性价比远低于删除 `Occluded` 双发与收口输入路由。
- **新建完整无头测试夹具 crate**：与核心运行接缝正交，避免扩大交付半径。
- **在框架内建中心化业务浮层控制器**：违背 ADR-0147 移除中心化枢纽的初衷，破坏模块深度与复用性。
- **保留 Rust 兼容别名、镜像队列或双轨枚举**：违背零兼容层原则并维持双倍维护成本。

## 权衡与后果

- **收益**：六条核心接缝全部收敛为单一真相源，消除双发、非法消费状态、弱类型静默裁剪、陈旧滚动回读与文本事件穿透兜底。
- **约束**：本轮包含多项破坏性 API 变更（除 JSON 反序列化别名外零 Rust 兼容层），下游应用须按 [2026-12-21-core-seam-deepening.md](../migrations/2026-12-21-core-seam-deepening.md) 迁移账本逐项适配。
