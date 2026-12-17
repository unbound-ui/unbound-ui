---
id: 2026-12-16-overlay-style-plan-a-base
kind: breaking
crates:
  - unbound-theme
  - unbound-widgets
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0126
summary: 落地浮层样式底座（Spec #1999）：新增 Token::SURFACE_TOP_HIGHLIGHT 与五档 OverlayElevationTier 阴影阶梯、收窄 SurfaceOverride/BackdropRequest/Flyout 裸样式逃逸面、补齐 StandardModal 双区沉降托盘与 36dp 紧凑浮岛预设，并强制单浮层单 PRIMARY 主 CTA 与静态门禁升级。
verification:
  - cargo fmt --all -- --check
  - cargo clippy -p unbound-theme -p unbound-widgets -p unbound-app -p unbound-ui --lib --tests -- -D warnings
  - cargo nextest run -p unbound-theme -p unbound-widgets -p unbound-ui --lib
  - cargo nextest run -p unbound-app --test integration_a --test integration_b --test integration_c
  - python3 scripts/check_overlay_hygiene.py --self-test && python3 scripts/check_overlay_hygiene.py
  - python3 scripts/check_popup_adaptive_height.py --self-test && python3 scripts/check_popup_adaptive_height.py
---

## 变更摘要

- **主题令牌与五档阴影阶梯（`unbound-theme` / `unbound-ui`）**：
  - 新增 `Token::SURFACE_TOP_HIGHLIGHT`（1px 顶部微高光令牌），仅在 `SurfaceRecipe::resolve` 的 `(Acrylic | Translucent, Overlay | Panel)` 且透明开启、非高对比度分支启用；`Dialog` / `Solid` / `Flat` 保持 `Token::NONE`。
  - 新增五档解析阴影阶梯 `OverlayElevationTier`（`Tooltip(8)` / `Menu(18)` / `Island(20)` / `Flyout(24)` / `Modal(40)`）并同步在 `unbound-ui` 顶层门面重导出。
  - **破坏性收口**：移除 `SurfaceOverride::Recipe`，仅保留 `SurfaceOverride::Style(SurfaceStyle)`；将 `BackdropRequest::new` 与 `BackdropRequest::acrylic` 降级为 `pub(crate)`，禁止下游绕过 `SurfaceChrome::overlay` 构造独立模糊请求。
- **核心浮层控件与几何/材质收敛（`unbound-widgets`）**：
  - 统一 `Tooltip` / `Menu` / `Island`（`Toast`、`ScaleOsd`、`DragFeedbackHud`、`TaskHud`、`CanvasToolbar`）/ `Flyout`（`Popover`、`Popconfirm`、`HoverCard`、`TeachingTip`、`Tour`、`CommandBarFlyout`、`TabActionsFlyout`、`WorkspaceSpacesFlyout`）/ `Modal`（`Modal`、`AlertDialog`、`Drawer`、`CommandPalette`）阴影至 `OverlayElevationTier`。
  - `ScaleOsd`、`ComboBox`、`DragFeedbackHud` 几何圆角统一收口为 `8dp` 外框 + `4dp` 内部控件（2:1 嵌套），移除全圆药丸与 `DragFeedbackHud` 手写顶部高光条带。
  - `CanvasToolbar` 收口至 `36dp` 紧凑高度、`28×28` 按钮与 `2px` 底部 Accent 指示条。
  - **破坏性收口与弃用**：私有化/移除 `AnchoredFlyoutStyle` 等裸圆角与阴影字段；将 `PopupDesc`、`emit_popup*`、`ButtonDesc::pill_filter` 标记为 `#[deprecated]`。
- **宿主浮层、双区模态托盘与单主 CTA 守卫（`unbound-app`）**：
  - `StandardModal` 新增结构化 `.actions(Vec<ModalAction>)` 与兜底 `.footer(...)` 双区沉降操作托盘（顶部 `1px Token::DIVIDER` + `Token::SURFACE_SUNKEN`），`StandardAlertDialog` 同步接入 `Token::SURFACE_SUNKEN` 托盘；模态对话框走 `SurfaceRole::Dialog` 实底，左右抽屉保持 `SurfaceRole::Panel` 亚克力；关闭按钮统一为透明 `FluentIcon::Close`。
  - 新增 `FloatingSurfaceDesc::compact_toolbar(origin)`（`36dp` 紧凑浮岛预设）与 `CompactToolbarButtonDesc`；私有化 `FlyoutDesc` / `FloatingSurfaceDesc` 裸圆角与阴影配置。
  - 在 `Flyout`、`FloatingSurface`、`StandardModal`（含正文、`.footer(...)` 与 `.actions(...)`）及 `StandardAlertDialog` 启用单浮层单 `PRIMARY` 主 CTA 运行时自动降级与 `tracing::debug!` 诊断。
  - 将 `FlyoutPadding::Custom`、`StandardModal::{radius, content_padding, backdrop_blur}`、`ViewBuilder::toast_host` 标记为 `#[deprecated]`。
- **静态门禁升级（`scripts/`）**：
  - `check_overlay_hygiene.py` 扩展至 `unbound-devtools`、`unbound-settings`、`showcase`，新增 `magic-z-index`、`unofficial-portal-root`、`handwritten-prim-shadow`、`deprecated-popup`、`deprecated-pill-filter`、`text-close-button`（含跨行匹配）规则与存量豁免棘轮；`check_popup_adaptive_height.py` 同步覆盖 5 目录。

## 迁移步骤

1. **移除 `SurfaceOverride::Recipe` 与裸 `BackdropRequest::new/acrylic` 调用**：

```rust
// Before
let chrome = SurfaceChrome::overlay(rect, z)
    .with_override(SurfaceOverride::Recipe(custom_recipe));
let backdrop = BackdropRequest::acrylic(key, rect, AcrylicPreset::Overlay);

// After: 仅使用受控 SurfaceStyle 覆写，底板模糊统一由 SurfaceChrome::overlay 派生
let chrome = SurfaceChrome::overlay(rect, z)
    .with_elevation(OverlayElevationTier::Flyout)
    .with_override(SurfaceOverride::Style(SurfaceStyle::Translucent));
```

2. **将魔数阴影、旧 `PopupDesc` 与 `ButtonDesc::pill_filter` 迁移至语义 API**：

```rust
// Before
let chrome = SurfaceChrome::overlay(rect, z).with_shadow(22.0);
let btn = ButtonDesc::pill_filter("All", active);

// After
let chrome = SurfaceChrome::overlay(rect, z)
    .with_elevation(OverlayElevationTier::Flyout);
let btn = ButtonDesc::toggle_button("All", active);
```

3. **使用 `StandardModal::actions` / `ModalAction` 构建双区沉降托盘并遵守单主 CTA 约束**：

```rust
let modal = StandardModal::new(MODAL_KEY, ModalSizePreset::Md)
    .title("Preferences")
    .actions(vec![
        ModalAction::secondary(CANCEL_KEY, "Cancel"),
        ModalAction::primary(SAVE_KEY, "Save"),
    ]);
```

4. **使用 `FloatingSurfaceDesc::compact_toolbar` 替代手拼紧凑工具浮岛**：

```rust
let toolbar = FloatingSurfaceDesc::compact_toolbar(origin);
```

## 验证要点

- 运行 `cargo check --workspace --lib` 确认已移除所有 `SurfaceOverride::Recipe`、`BackdropRequest::new/acrylic` 及私有化裸圆角/阴影字段调用。
- 运行 `python3 scripts/check_overlay_hygiene.py` 与 `python3 scripts/check_popup_adaptive_height.py` 确认 0 新增违规。
- 在 `Acrylic` / `Translucent` / `Solid` / `Flat` 与高对比度模式下确认浮层顶边微高光严格遵循 4×4×3 矩阵，且任意浮层内最多仅渲染 1 个 `Token::PRIMARY` 实心主 CTA。
