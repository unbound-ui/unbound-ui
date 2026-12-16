---
id: 2026-12-16-single-surface-ownership-and-four-way-split
kind: breaking
crates:
  - unbound-widgets
  - unbound-workspace
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0132
summary: 确立单一底板所有权与零同色叠压契约（标准容器默认背景归零为 Token::NONE、新增无横带融合标签模式与帧级防叠压门禁），同时将内容区拖拽停靠收口为全域对角线四向分屏并废除中心合入。
verification:
  - cargo check --workspace
  - 确认顶层工作区由唯一容器声明 WORKSPACE_SURFACE，移除了地址栏冗余 CHROME_SURFACE 横带并接入 assert_frame_no_same_color_surface_overlap 门禁。
  - 确认 unbound-workspace 拖拽消费者已移除 DockCandidate::CenterMerge 与旧 edge_zone_* 字段引用。
---

## 变更摘要

- **单一底板所有权与默认背景归零（ADR-0132）**：
  - `TabView::Standard`、`TreeView::standard()`、`TreeTable`、`VirtualRow::standard()`、`VirtualGrid`、`VirtualMasonry`、`MultiSplit`、`ItemsView`、`PropertyGrid` 与 `ScrollViewer`/`ScrollPresenter` 默认背景归零为 `Token::NONE`（`ScrollViewer`/`ScrollPresenter` 提供显式 `show_card_chrome: bool` opt-in）。
  - `WorkspacePaneFrameWidget` 在 `depth == 0 && !is_split` 单窗格态跳过 `SurfaceChrome::panel` 全幅底板，消除单窗格常驻模糊；`GenericDataTable` 外框与偶数行归零为 `Token::NONE` 形成清晰斑马纹。
  - `TabView` 在 `ShellChrome` 样式下新增无底部横带独立浮起选中标签配置，消除移除地址栏背景带后的外凹圆角断层。
  - `unbound_app::testing` 新增跨仓帧级防回归门禁 `assert_frame_no_same_color_surface_overlap` 与 `check_frame_surface_overlaps`。
- **内容区拖拽停靠收口为四向分屏（PR #1876 / #1877）**：
  - `unbound-workspace` 废除 `DockCandidate::CenterMerge` 与旧 `edge_zone_ratio` / `edge_zone_min_dp` / `edge_zone_max_dp` 字段，内容区统一按全域对角线四象限判定 `DockCandidate::EdgeSplit`（提供 `detect_content_quadrant_edge` 与 `is_within_content_quadrant_hysteresis`）；同步移除水平/垂直标签栏 2px 插入线预览。

## 迁移步骤

1. **为业务工作区确立唯一底板并在卡片态滚动容器显式 opt-in**：

```rust
// Before: 依赖 ScrollViewer 默认绘制卡片底色，并在地址栏外层叠铺 CHROME_SURFACE
let sv = ScrollViewerDesc::new(id);

// After: 仅在需要卡片态边框与底色时显式开启 show_card_chrome
let sv = ScrollViewerDesc::new(id).with_card_chrome(true);
// 在集成测试中接入双主题帧级零同色叠压门禁
unbound_app::testing::assert_frame_no_same_color_surface_overlap(&frame_output, &palette);
```

2. **清理 `DockCandidate::CenterMerge` 与旧边缘占比配置**：

```rust
// Before
match candidate {
    DockCandidate::CenterMerge { target_group_id, .. } => { /* ... */ }
    DockCandidate::EdgeSplit { target_group_id, edge, .. } => { /* ... */ }
    _ => {}
}

// After
match candidate {
    DockCandidate::EdgeSplit { target_group_id, edge, .. } => { /* ... */ }
    _ => {}
}
```

## 验证要点

- 执行 `cargo check --workspace` 确认所有 `DockCandidate` 模式匹配与拖拽策略字段已更新。
- 在亮/暗双主题下运行 `assert_frame_no_same_color_surface_overlap` 与爆炸视图检查，确认无大面积同色底板叠压。
