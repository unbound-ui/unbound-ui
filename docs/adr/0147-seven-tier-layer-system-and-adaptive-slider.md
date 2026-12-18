# ADR-0147: 7 档非均匀 16 位分层叠层架构与自适应滑块变体

- **状态**：已采纳（2026-12-19）
- **关联工单**：`unbound-ui/unbound-ui#2234`、`#2238`、`#2239`、`#2245`、`#2246`、`#2247`、`#2248`

## 背景

`GpuPrimitiveInstance` 受 64B 单缓存行与 16-bit `z16` 硬件位宽约束，原有 `ZBand`、`SortKey::new`（28-bit）与 `OverlayHub`/`OverlayStack` 双轨导致层级倒挂、同次点击轻关闭翻转及窄容器滑块（`SLIDER_DEFAULT_LENGTH = 160.0`）溢出。

## 决策

1. **7 档非均匀 `unbound_abi::LayerTier` 与 `PackedZ(u16)`**：
   - `Flow (0..=999)` → `PageChrome (1_024..=4_095)` → `ImmersiveStage (4_096..=12_287)` → `GlobalIsland (12_288..=16_383)` → `TransientPopup (16_384..=32_767)` → `ModalStack (32_768..=57_343, 12代含 OwnedPopup/Hover/Tooltip)` → `TopMost (57_344..=64_895: NoticeHost/DragProxy/Tooltip)`。
   - 编译期 `const` 断言严防越界侵入 `INSPECTOR_Z (64_900..=64_999)` 与 `DevToolsZLayer (65_200..=65_535)`；`pack_layer_z` 越界返回显式 `Err(LayerOverflow)`。
2. **统一 `SortKey` 位域**：`SortKey::new` 收口为与 `SortKey::from_cull` 一致的 16-bit `z16` 布局（`z16[35:20] | sub[19:17] | order[16:0]`）。
3. **统一声明式覆盖层契约**：新增 `ViewBuilder::overlay(key, LayerSpec, build)` 与 `unbound_widgets::layer_contract`（3 级 `OwnerScope` 自动抬升含 1 帧 Diff 宽限、`DismissPolicy::{Auto, Hint, Manual}`、`DismissedOnSamePointerDown` 单次手势消费令牌、`StageFocusScope`、按 `PackedZ` 的屏障式 `inert` 与 `TopMost::NoticeHost` 旁路、窄作用域 `is_narrow_dismiss_exempt` 审计）。
4. **自适应滑块变体**：保留 `SLIDER_DEFAULT_LENGTH = 160.0` 与既有 `ViewBuilder::slider` 不变，新增 `ViewBuilder::slider_fill` 与 `ViewBuilder::slider_sized`（强制 `min_width: 0.0`、`flex_shrink: 1.0`、`NodeFlags::CLIP`）。

## 后续演进

- 下游宿主应用升级子模块后按 `#2249` / `#2250` 批次迁移覆盖层、轻关闭、8 处窄容器/弹性槽位滑块与双音频引擎仲裁。
- 在下游迁移收口后执行旧 `OverlayHub` / `window_content_overlay_slot` / `OverlayEntry::window_overlay` 零兼容层收缩清理。
