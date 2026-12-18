---
id: 2026-12-19-shortcut-hint-plain-and-aligned-column
kind: behavioral
crates:
  - unbound-widgets
  - unbound-app
adrs:
  - "0101"
summary: 将全仓 ShortcutHint 默认变体统一为 KbdVariant::Plain，建立多行容器右侧快捷键列统一左对齐与过滤全集防抖动列宽仲裁，并同步收敛 ShortcutBar 聚焦浮层、HotkeyInput 三态、SearchBox 与 Settings 溢出菜单。
verification:
  - cargo clippy --no-deps -p unbound-widgets -p unbound-app --lib --tests -- -D warnings
  - cargo check -p showcase --bin showcase
  - cargo nextest run -p unbound-widgets --lib -E 'test(kbd) | test(shortcut) | test(menu) | test(command_palette) | test(list_box) | test(tree_view) | test(hotkey_input) | test(tooltip) | test(input_dropdown) | test(search_box)'
  - cargo nextest run -p unbound-widgets --test integration_a -E 'test(shortcut_hint) | test(shortcut_hosts) | test(stable_shape) | test(fluent_conformance)'
  - cargo nextest run -p unbound-app --lib -E 'test(settings)'
---

## 变更摘要

- **`unbound-widgets` — `ShortcutHint` 全仓默认收敛为 `KbdVariant::Plain`**：
  - `ShortcutHintDesc::from_spec`、`TooltipDesc`、`ShortcutHintPopoverDesc` 等宿主默认变体由 `Subtle`/`Outline` 切换为 `KbdVariant::Plain`（纯次级弱文本、无键帽底板与描边）。
  - 底层单键帽原语 `KbdVariant::default()` 与 `KbdDesc::new` 保持 `KbdVariant::Subtle`，完整保留 `Subtle / Outline / Solid / Inverted / Plain` 五变体及唯一豁免控件 `ShortcutKeyVisual`。
  - `KbdVariant` 新增 `pub const fn font_weight(self) -> u16`（`Plain` 返回 `400`，其余键帽变体返回 `500`）；`Plain` 聚焦态（`!disabled && focused`）仅升级前景至 `Token::TEXT_PRIMARY`，保持 24 态图元恒定。
- **`unbound-widgets` — 多行容器右侧快捷键列统一左对齐与防滚动抖动**：
  - 根导出新增 `measure_shortcut_column_width` 与 `arbitrate_row_shortcut_aligned`，供 `Menu`、`SplitMenuFlyoutItem`、`CommandPalette`、`ListBox`、`TreeView`、`ShortcutHintPopover`、`ShortcutManager` 与 `TabActionsFlyout` 统一按全集/过滤集计算并钳制共享列宽，所有行快捷键起始 X 左对齐。
  - `CommandPaletteState` 新增 `shortcut_column_width(&self, text_ctx)`（基于完整过滤集 `self.results()` 而非视口切片 `visible_results` 计算列宽，彻底杜绝滚动抖动），并新增帧级预计算列宽入口 `emit_command_row_with_text_ctx_aligned` 避免逐行重复测宽。
  - `TreeRowOptions` 与 `SplitMenuFlyoutItemDesc` 新增 `pub shortcut_column_width: Option<f32>`；传入 `Some(w)` 时按统一列左对齐，未传（`None`）时安全回退单行右对齐。
- **`unbound-widgets` / `unbound-app` — 独立路径与对比度闭环**：
  - `ShortcutBar` 移除栏内 `Inverted` 反色黑块，聚焦浮层改为标准 `Token::SURFACE_RAISED` + `Token::CONTROL_STROKE` + `Token::TEXT_PRIMARY` + `Plain`。
  - `HotkeyInput` 移除空态/录制态内嵌胶囊，统一由外框承担状态语义。
  - `SearchBox` 清除硬编码整串单胶囊，迁移至 `ShortcutHint(Plain, Sm)`。
  - `unbound-app` 的 `Settings` 溢出菜单与 `CommandPalette` 覆盖层同步接入全集共享列宽预计算与左对齐仲裁。

## 迁移步骤

1. **普通业务调用方无需修改代码**：直接升级 `unbound-ui` 后，全仓快捷键提示自动呈现 `Plain` 纯弱文本，多行菜单与列表右侧快捷键列自动左对齐。
2. **显式需要键帽样式的场景**：若下游页面需展示独立按键教学键帽，可继续使用 `KbdDesc::new`（默认 `Subtle`）或显式调用 `.with_variant(KbdVariant::Subtle)`。
3. **结构体字面量与单测断言适配**：
   - 若手动构造 `TreeRowOptions` 或 `SplitMenuFlyoutItemDesc` 字面量且未使用 `..Default::default()`，请补齐 `shortcut_column_width: None`（或传入经 `measure_shortcut_column_width` 计算的共享列宽）。
   - 命令面板帧级循环绘制多行时，建议在循环外单次调用 `state.shortcut_column_width(Some(&mut text_ctx))` 并通过 `emit_command_row_with_text_ctx_aligned` 下传。
   - 若下游单测硬编码旧版键帽背景图元数或逐行右对齐 X 坐标，请按 `Plain` 零键帽底板与共享列左对齐契约同步更新断言。
