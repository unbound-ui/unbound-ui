---
id: 2026-12-16-hybrid-docking-preview-and-tab-sizing
kind: breaking
crates:
  - unbound-theme
  - unbound-platform
  - unbound-workspace
  - unbound-widgets
  - unbound-app
  - unbound-settings
  - unbound-ui
adrs:
  - ADR-0067
  - ADR-0132
summary: 引入标签拖拽混合停靠预览（标签栏 0ms 实时合入 + 内容区 80ms 悬停 L2 Fluent 2 语义预览与撒手原子提交）、被拖窗视觉半透明通道，并将融合/分屏标签栏宽度策略统一收口为 TabSizingSettings（移除旧 min_tab_width/max_tab_width 裸字段）。
verification:
  - cargo check --workspace
  - 确认所有 WorkspaceShellConfig 与 WorkspaceTabStripWidget 构造点已迁移至 tab_sizing: TabSizingSettings，无残留 min_tab_width/max_tab_width 字段引用。
  - 确认所有 WorkspaceTabStripLayout::compute、compute_fused_title_bar_layout、SnapshotLayoutMetrics、WindowCommand、SettingsEvent 与 SettingsStrings 消费者已适配新签名与字段。
---

## 变更摘要

- **混合拖拽停靠预览与撒手原子提交（ADR-0067 / ADR-0132）**：
  - `unbound-workspace`：内容区四象限（及 `Alt` 嵌套）悬停满 `80ms` 后改为纯预览不改树、不隐身（仅在松手 `commit()` 前二次校验 `accepts_dock_drop` 后原子提交），标签栏磁吸带（`tab_bar_rect ±8dp`）仍维持 `0ms` 实时合入；`LiveTabDragStep` 新增 `dim_dragged_window: bool` 字段，`SnapshotLayoutMetrics` 新增 `tab_width_mode`、`tab_fixed_width_dp`、`pinned_tab_width_dp`、`tab_scroll_x_dp`、`group_tab_scroll_x_dp` 字段（因含组级滚动表，不再派生 `Copy`）。
  - `unbound-platform` / `unbound-app`：`WindowCommand` 新增 `SetTargetVisualOpacity { target_window_id, alpha }`，`FloatingLiveSync` 新增 `visual_alpha: f32`，用于在内容区悬停预览期将被拖窗视觉半透明化（`alpha = 0.65`）并在全退出路径幂等还原 `1.0`（绝不触发 `SW_HIDE`）。
  - `unbound-widgets` / `unbound-app`：新增 `WorkspaceDockingPreviewWidget` 与 `WorkspaceDockingPreviewMotionState`，在目标窗自身 `WorkspaceZLayer::DockingOverlay`（`z = 620`）渲染 Fluent 2 语义分屏/嵌套预览，支持 `120ms` ease-out 淡入淡出与象限插值（`reduced_motion = true` 退化 `0ms` 瞬切）。
- **标签页宽度策略统一收口为 `TabSizingSettings`**：
  - `unbound-theme`：新增 `TabWidthModePreference`（`Adaptive` / `Fixed`）与 `TabSizingSettings`（含 `sanitize()` 与 `clamped_fixed_width()`）。
  - `unbound-widgets` / `unbound-app`：彻底移除 `WorkspaceShellConfig::{min_tab_width, max_tab_width}` 与 `WorkspaceTabStripWidget::{min_tab_width, max_tab_width}`，统一替换为 `tab_sizing: TabSizingSettings`；`WorkspaceTabStripLayout::compute` 与 `compute_fused_title_bar_layout` 签名改为接收 `tab_sizing: TabSizingSettings`。
  - `unbound-settings` / `unbound-ui`：`AppearanceSettings` 新增 `tab_sizing: TabSizingSettings`（支持旧 JSON `#[serde(default)]` 反序列化）；`SettingsEvent` 新增 `TabWidthModeChanged`、`TabFixedWidthChanged`、`TabSizingChanged`；`SettingsStrings` 新增 6 个标签宽度本地化字段；`apply_settings_to_context`、`apply_settings_to_facade_context` 与门面 `AppContext::{tab_sizing, set_tab_sizing}` 同步闭环。

## 迁移步骤

1. **迁移 `WorkspaceShellConfig` 与 `WorkspaceTabStripWidget` 的标签宽度配置**：

```rust
// Before
let mut cfg = WorkspaceShellConfig::default();
cfg.min_tab_width = 100.0;
cfg.max_tab_width = 240.0;

// After
let mut cfg = WorkspaceShellConfig::default();
cfg.tab_sizing = TabSizingSettings {
    mode: TabWidthModePreference::Adaptive,
    min_width: 100.0,
    max_width: 240.0,
    ..TabSizingSettings::default()
};
// 或固定宽度模式（100..=280dp）
cfg.tab_sizing = TabSizingSettings {
    mode: TabWidthModePreference::Fixed,
    fixed_width: 160.0,
    ..TabSizingSettings::default()
};
```

2. **适配 `WorkspaceTabStripLayout::compute`、`compute_fused_title_bar_layout` 与 `SnapshotLayoutMetrics`**：

```rust
// Before
let layout = WorkspaceTabStripLayout::compute(rect, &items, scroll_x, 100.0, 240.0, true, 0.0, 0.0);

// After
let layout = WorkspaceTabStripLayout::compute(
    rect,
    &items,
    scroll_x,
    TabSizingSettings::default(),
    true,
    0.0,
    0.0,
);
// 多分屏场景通过 SnapshotLayoutMetrics::group_tab_scroll_x_dp 传入各 Pane 独立滚动偏移
// （SnapshotLayoutMetrics 已移除 Copy，多次复用时请调用 `.clone()`）
```

3. **适配新增枚举变体与结构体字段**：
   - 穷举匹配 `WindowCommand` 的平台宿主需处理 `WindowCommand::SetTargetVisualOpacity { target_window_id, alpha }`。
   - 穷举匹配 `SettingsEvent` 或手写 `SettingsStrings` 字面量的下游需补齐标签宽度相关变体与文案字段；通过 `unbound-ui` 门面调用 `apply_settings_to_facade_context` 即可自动同步 `tab_sizing`。

## 验证要点

- 执行 `cargo check --workspace` 确认所有移除字段与变更签名已全部完成迁移。
- 在亮/暗主题与默认 `reduced_motion = false` 下验证跨窗拖拽内容区悬停 `80ms` 后 L2 预览平滑淡入、松手原子分屏且被拖窗不透明度还原 `1.0`。
- 在设置中心切换自适应/固定标签宽度并验证融合顶栏与分屏内嵌标签栏实时生效。
