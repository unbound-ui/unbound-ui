# ADR-0147: 7 档非均匀 16 位分层叠层架构与自适应滑块变体

- **状态**：已采纳（2026-12-19；2026-12-21 由 [ADR-0163](0163-core-seam-deepening.md) 深化收口）
- **关联工单**：`unbound-ui/unbound-ui#2234`、`#2238`、`#2239`、`#2245`、`#2246`、`#2247`、`#2248`、`#2527`

## 背景

`GpuPrimitiveInstance` 受 64B 单缓存行与 16-bit `z16` 硬件位宽约束，原有 `ZBand`、`SortKey::new`（28-bit）与 `OverlayHub`/`OverlayStack` 双轨导致层级倒挂、同次点击轻关闭翻转及窄容器滑块（`SLIDER_DEFAULT_LENGTH = 160.0`）溢出。

## 决策

1. **8 档非均匀 `unbound_abi::LayerTier` 与 `PackedZ(u16)`（2026-12-19 `#2333`/`#2334` 修订）**：
   - `Flow (0..=999)` → `PageChrome (1_024..=4_095)` → `ImmersiveStage (4_096..=12_287)` → `GlobalIsland (12_288..=16_383, stride 128, 32代)` → `TransientPopup (16_384..=32_767, stride 256, 64代)` → `GlobalNotice (32_768..=36_863, stride 128, 32代)` → `ModalStack (36_864..=61_439, stride 2_048, 12代含 OwnedPopup/Hover/Tooltip)` → `TopMost (61_440..=64_895: DragProxy 61_440..=62_463 / Tooltip 62_464..=64_895, stride 100)`。
   - 物理删除旧 `unbound_abi::ZBand`（不留 `#[deprecated]` 兼容别名），全仓统一收口至 `LayerTier`。
   - 编译期 `const` 断言严防越界侵入 `INSPECTOR_Z_BASE (64_900..=64_999)` 与 `DevToolsZLayer (65_200..=65_535)`；`pack_layer_z` 对越界或 `NoticeHost` 落入 `TopMost` 返回显式 `Err(LayerOverflow)`。
2. **统一 `SortKey` 位域**：`SortKey::new` 收口为与 `SortKey::from_cull` 一致的 16-bit `z16` 布局（`z16[35:20] | sub[19:17] | order[16:0]`）。
3. **统一声明式覆盖层契约**：新增 `ViewBuilder::overlay(key, LayerSpec, build)` 与 `unbound_widgets::layer_contract`（**2026-12-19 `#2360` 收口**：实际已接入生产路径的原语为 `DismissedOnSamePointerDown` 单次手势消费令牌与按 `PackedZ` 的屏障式 `is_node_inert_for_barrier`；其余 5 个未接线草稿符号 `OwnerScope` / `OwnerScopeResolution` / `resolve_owner_scope`、`StageFocusScope` 与 `is_narrow_dismiss_exempt` **已由 [ADR-0163](0163-core-seam-deepening.md) 物理移除**）。**2026-12-19 修订**：移除 `is_node_inert_for_barrier` 中对 `NoticeHost` 的无条件旁路——当模态激活时，位于模态屏障下方的 `GlobalNotice` 自然受阻断为 `inert`，仅位于屏障之上的 `TopMost`（如 `Tooltip` / `DragProxy`）保持交互豁免。
4. **自适应滑块变体**：保留 `SLIDER_DEFAULT_LENGTH = 160.0` 与既有 `ViewBuilder::slider` 不变，新增 `ViewBuilder::slider_fill` 与 `ViewBuilder::slider_sized`（强制 `min_width: 0.0`、`flex_shrink: 1.0`、`NodeFlags::CLIP`）。
5. **单源深度分配、Backdrop 预算仲裁与术语对齐（2026-12-19 `#2360`/`#2361` 修订）**：
   - 将 `crates/unbound-app/src/layer_allocator.rs` 中的内部 `LayerSpec` 改名为 `pub(crate) struct AllocationInput`，使 `unbound_abi::LayerSpec` 成为全仓唯一名为 `LayerSpec` 的声明式规格。
   - 严守 `ADR-0150` 边界：不强迁 `active_address_bars` 与 `active_search_boxes` 的生命周期/轻退容器，仅将其与 `window_content_overlay` 的 Z 深度分配统一登记进 `LayerAllocator`；修正 `Select` 弹层默认槽位为 `LocalSlot::Body`（仅在宿主位于 `ModalStack` 时由分配器升格为 `OwnedPopup`）。
   - 确立 `LayerAllocator` 为全仓唯一的 `MAX_BACKDROP_TIERS = 4` 预算降级仲裁点：`layout_pending/mod.rs` 与 `scene_upload.rs` 两处下游重复截断逻辑退化为 `debug_assert!`（配非破坏性告警日志，不静默吞掉上游超限）。
   - 声明式 `ViewBuilder::overlay_layer` 与 `flyout_simple` 统一按 `OverlayStack` 顺序登记进 `LayerAllocator`，并由 `layer_plan` 统一回填 `entry.z_base`、`SurfaceChrome.z`（不覆写其子节点自身的 `surface_override`）与 `node.desc.z_index`，消除 `TransientPopup` 域内的双源 Z 分配分叉与底板/文本穿插（`#2389`）。
   - 溢出诊断接口与记录类型由旧 `ZBand` 语义对齐至 `LayerTier`：`ZBandOverflowRecord` → `LayerTierOverflowRecord`、`z_band_overflows` → `layer_tier_overflows`、`last_frame_z_band_overflows` → `last_frame_layer_tier_overflows`。

## 后续演进

- Slice 2（`unbound-input` / `unbound-gpu` / `unbound-devtools` / `unbound-app` / `unbound-ui`）统一完成 `ZBand` 残留清理与 `LayerAllocator` 收口。
- 下游宿主应用升级子模块后按 `#2249` / `#2250` 批次迁移覆盖层、轻关闭、8 处窄容器/弹性槽位滑块与双音频引擎仲裁。
- **2026-12-19 收口（`#2367` / `#2368`）**：已完成 `layout_pending` 遗留 `PORTAL_Z_BASE` 基线硬编码清理（统一以 `LayerTier` 为唯一深度上下文），并完成 `OverlayHub` / `OverlayHubEntry`（含相关 `OverlayEscapeOutcome` 切换）的零兼容层物理移除（`unbound-widgets` 与 `unbound-app::prelude`），所有弹层统一收口至 `OverlayStack` / `OverlayManager`。
- **2026-12-21 收口（[ADR-0163](0163-core-seam-deepening.md) / `#2527`）**：`window_content_overlay_slot` 与上述 5 个未接线草稿符号已由 ADR-0163 物理移除；同时引入强类型 `MountedKey` / `OverlayAnchor`、公开唯一五档层级枚举 `LayerBand` 与浮层关闭失焦闭环 `blur_on_dismiss`。
- **2026-12-21 修订（[ADR-0166](0166-event-routing-scroll-and-layer-unification.md) / `#2609`–`#2610`）**：`HitRegion::layer` 统一收口为 `LayerTier` 单向纯投影的强类型 `HitLayer`（移除 `POPOVER_LAYER` / `MENU_LAYER` / `MODAL_LAYER` 假别名与 `== PORTAL_LAYER` 精确相等判定）；`WORKSPACE_Z_WINDOW_CONTENT_OVERLAY` 迁出 `1020` 哨兵间隙改为派生自 `LayerTier::PageChrome`；`overlay_layer` / `window_content_overlay` / `modal_scrim` 统一经由 `ViewBuilder::with_overlay_host_context` 继承完整浮层上下文。
- **2026-12-21 修订（`HoverPreview` 层级归位与弹层互斥不变量）**：`OverlayKind::HoverPreview` 从 `LayerTier::GlobalNotice` 迁回 `LayerTier::GlobalIsland`（严格满足 `ImmersiveStage < HoverPreview (GlobalIsland) < Menu / Popover (TransientPopup) < GlobalNotice < ModalStack`，杜绝悬停预览压盖右键菜单或下拉弹层；模态内悬停仍走 `ModalStack` 自有 `OwnedHover` 子槽）。同时确立运行时互斥不变量：`OverlayManager` 提供统一的活跃交互弹层/模态查询（任意 `Menu` / `Popover` / `Modal` 打开时），框架与宿主统一抑制并立即收起 `HoverPreview`。
