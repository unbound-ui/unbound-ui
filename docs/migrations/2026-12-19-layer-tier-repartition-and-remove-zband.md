---
id: 2026-12-19-layer-tier-repartition-and-remove-zband
kind: breaking
crates:
  - unbound-abi
  - unbound-widgets
adrs:
  - ADR-0147
  - ADR-0060
  - ADR-0126
  - ADR-0150
summary: 物理删除旧 unbound_abi::ZBand（不留 deprecated 兼容别名），将 LayerTier 重划为严格升序的 8 档 16-bit 硬分区（新增 GlobalNotice: 32_768..=36_863），并移除 is_node_inert_for_barrier 对 NoticeHost 的无条件旁路。
verification:
  - python3 scripts/check_migration_snippets.py
  - cargo clippy --no-deps -p unbound-abi -p unbound-widgets --all-targets -- -D warnings
  - cargo nextest run -p unbound-abi -p unbound-widgets
---

## 变更摘要

- **物理删除 `unbound_abi::ZBand`**：移除 `crates/unbound-abi/src/desc.rs` 中的 `ZBand` 枚举及 `crates/unbound-abi/src/lib.rs` 顶层重导出，不保留 `#[deprecated]` 兼容别名。`unbound-abi` 与 `unbound-widgets` 内所有引用已全部迁移至 `LayerTier`；`ZBandOverflowRecord::band` 字段类型由 `ZBand` 改为 `LayerTier`（类型名与 `z_band_overflows()` 方法名暂保留供 Slice 2 迁移收口）。
- **`LayerTier` 8 档升序区间重划**：
  - `Flow`: `0..=999`
  - `PageChrome`: `1_024..=4_095`
  - `ImmersiveStage`: `4_096..=12_287`
  - `GlobalIsland`: `12_288..=16_383`（`stride = 128`，`32` 代）
  - `TransientPopup`: `16_384..=32_767`（`stride = 256`，`64` 代）
  - `GlobalNotice`（新增）: `32_768..=36_863`（`stride = 128`，`32` 代），承载 `Toast` / `HoverPreview`
  - `ModalStack`: `36_864..=61_439`（`stride = 2_048`，`12` 代）
  - `TopMost`: `61_440..=64_895`（`DragProxy`: `61_440..=62_463`，`Tooltip`: `62_464..=64_895`，`stride = 100`）
  - 保留 `INSPECTOR_Z_BASE = 64_900` 与 `DEVTOOLS_Z_BASE = 65_200` 不变，并补充编译期 `const` 不越界断言。
- **移除 `NoticeHost` 屏障无条件旁路**：`unbound_widgets::layer_contract::is_node_inert_for_barrier` 不再对 `NoticeHost` 无条件返回 `false`。模态激活时，位于模态屏障下方的 `GlobalNotice` 自然受阻断为 `inert`；`TopMost` 中的 `Tooltip` / `DragProxy` 因处于屏障之上保持豁免。

## 迁移步骤

1. **替换 `ZBand` 常量与分类调用**：将代码中的 `ZBand` 枚举与常量统一替换为 `LayerTier` 对应项：

```rust
// Before
let base = ZBand::POPUP_BASE;
let band = ZBand::classify(z);

// After
let base = LayerTier::TRANSIENT_POPUP_BASE;
let tier = LayerTier::classify(z);
```

2. **核对 `Toast` / `HoverPreview` 断言**：依赖 `Toast` 或 `HoverPreview` 落入 `TopMost` 的测试或门控逻辑，请更新为 `LayerTier::GlobalNotice`（`32_768..=36_863`）。
3. **模态下通知交互预期**：若存在依赖“模态打开时仍可点击下方 `NoticeHost` 通知卡片”的交互流程，请确认其符合新的模态屏障阻断语义或显式调整呈现时机。
