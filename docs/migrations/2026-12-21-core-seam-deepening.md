---
id: 2026-12-21-core-seam-deepening
kind: breaking
crates:
  - unbound-app
  - unbound-input
  - unbound-settings
  - unbound-settings-core
  - unbound-theme
  - unbound-ui
  - unbound-widgets
adrs:
  - ADR-0147
  - ADR-0150
  - ADR-0158
  - ADR-0162
  - ADR-0163
summary: 六条核心框架接缝深化收口：移除 AppEvent::Occluded 双发、三态化 WidgetEventHandling、统一六态 BackdropPreference、移除 unbound-ui 的 PendingContextOp 镜像上下文并建立分级导出、移除 bind_slider/bind_switch 与 9 个 scroll_view* 变体并收口 ScrollViewConfig、引入 OverlayAnchor/MountedKey/LayerBand/blur_on_dismiss 并清理未接线草稿、新增统一输入路由四级仲裁管线与 AppEvent::Text 兜底过滤。
verification:
  - cargo nextest run -p unbound-input -p unbound-widgets -p unbound-settings-core -p unbound-theme
  - cargo nextest run -p unbound-app --test integration_c
  - cargo check -p showcase --bin showcase
---

## 变更摘要

本次迁移账本汇总工单 `#2523`–`#2528`（ADR-0163）的全部破坏性变更与新增核心契约，零 Rust 兼容层（仅保留 `BackdropPreference` 在 JSON 反序列化边界的历史别名豁免）：

| 工单 | 领域 | 变更类型 | 核心变化 |
| :--- | :--- | :--- | :--- |
| `#2523` | 事件与控件消费 | `breaking` | 删除 `AppEvent::Occluded(bool)`（保留 `AppEvent::WindowOccluded(bool)`）；`WidgetReduceOutcome` 布尔字段收口为三态 `WidgetEventHandling`（`Ignored` / `Observed` / `Absorbed`）。 |
| `#2524` | 后景材质偏好 | `breaking` | 删除 `unbound_theme::BackdropPreferenceKind` 与 `backdrop_kind_to_core`，全链路统一重导出六态 `unbound_settings_core::BackdropPreference`。 |
| `#2525` | 门面与分级导出 | `breaking` | 删除 `unbound-ui` 的 `PendingContextOp` 排队枚举与镜像 `AppContext`；新增精简 `prelude` 与 `widgets` / `theme` / `input` / `math` / `abi` / `platform` 子模块。 |
| `#2526` | 表单与滚动 | `breaking` | 删除 `bind_slider` / `bind_switch`（统一使用 `*_bound`）；滚动写入对读取端原子可见；以 `scroll_view(key, ScrollViewConfig, build)` 取代其余 9 个 `scroll_view*` / `adaptive_scroll_view*` 变体。 |
| `#2527` | 浮层与分层 | `breaking` | 新增 `MountedKey`、`OverlayAnchor`、`LayerBand` 与 `blur_on_dismiss`；`popover()` 参数改为 `OverlayAnchor`；删除 `layer_contract.rs` 中未接线的 5 个草稿符号与遗留槽位入口。 |
| `#2528` | 输入路由仲裁 | `new-system` / `breaking` | 新增 `unbound_input::routing_pipeline` 四级单向有序仲裁管线（`ModalTrap` → `OverlayLayer` → `TextInputCapture` → `ShortcutScope`）；普通 `AppEvent::Text` 仅在未被焦点控件消费时进入 `Application::reduce` 兜底。 |

## 迁移步骤

### 1. 窗口遮挡事件与三态 `WidgetEventHandling`（`#2523`）
- **Before**: 监听 `AppEvent::Occluded(bool)` 与 `AppEvent::WindowOccluded(bool)`；在自定义 `UiWidget::reduce` 中直接读写 `consumed: bool` / `absorb_gesture: bool`。
- **After**: 删除 `AppEvent::Occluded(_)` 分支，仅处理 `AppEvent::WindowOccluded(occluded)`；改用 `WidgetEventHandling::{Ignored, Observed, Absorbed}` 与 `WidgetReduceOutcome::{ignored, observed, absorbed}`。

### 2. 六态 `BackdropPreference` 单源统一（`#2524`）
- **Before**: 使用 `unbound_theme::BackdropPreferenceKind`、`BackdropPreference::MicaAlt` 或 `unbound_settings::state::backdrop_kind_to_core(...)`。
- **After**: 统一改为 `unbound_settings_core::BackdropPreference`（`None` / `Mica` / `Tabbed` / `Acrylic` / `System` / `Transparent`）；`MicaAlt` 迁移为 `Tabbed`；移除 `backdrop_kind_to_core` 调用点。存量 JSON 配置可通过 `serde(alias)` 自动反序列化。

### 3. 门面分级导出与单一 `AppContext`（`#2525`）
- **Before**: 依赖 `unbound-ui` 内部的 `PendingContextOp` 排队操作或平行上下文模型，或绕过门面直接引入大量底层 crate。
- **After**: 门面直接借用唯一 `unbound_app::AppContext`；通过 `unbound_ui::prelude::*` 或 `unbound_ui::{widgets, theme, input, math, abi, platform}` 访问核心能力。

### 4. 受控绑定命名、原子滚动与 `ScrollViewConfig`（`#2526`）
- **Before**: 调用 `bind_slider` / `bind_switch`；或调用 `scroll_view_with`、`scroll_view_with_persistence`、`scroll_view_with_visibility`、`scroll_view_with_visibility_and_persistence`、`adaptive_scroll_view`、`adaptive_scroll_view_with`、`adaptive_scroll_view_with_visibility`、`scroll_view_both_with_visibility`、`scroll_view_both_with_visibility_and_persistence`。
- **After**: 改用 `slider_bound` / `switch_bound`；所有滚动容器统一迁移至：
  ```rust
  ui.scroll_view(
      key,
      ScrollViewConfig::vertical() // 或 horizontal() / both()
          .visibility(visibility)
          .persistence(persistence)
          .adaptive(adaptive),
      |ui| { /* ... */ },
  );
  ```

### 5. 浮层强类型锚点、公开 `LayerBand` 与失焦闭环（`#2527`）
- **Before**: 向 `OverlayManager::popover(node, anchor_u64, bounds)` 传入裸整数；引用 `layer_contract::{OwnerScope, OwnerScopeResolution, resolve_owner_scope, StageFocusScope, is_narrow_dismiss_exempt}`。
- **After**: 使用 `OverlayAnchor::Mounted(MountedKey::from_raw(key))` 或 `OverlayAnchor::SelfKey`；层级声明改用公开的 `LayerBand::{Flow, Chrome, Popup, Modal, TopMost}`；需要关闭浮层时自动失焦归还的场景显式调用 `.with_blur_on_dismiss(true)`；移除对已删除草稿符号的引用。

### 6. 统一输入路由仲裁管线与 `AppEvent::Text` 兜底过滤（`#2528`）
- **Before**: 在业务层自行拼装多级键盘优先级判断，或在 `Application::reduce` 中对已由焦点文本控件消费的普通 `AppEvent::Text` 重复执行兜底过滤。
- **After**: 使用 `unbound_input::InputRoutingPipeline::arbitrate(&snapshot, key)` 或 `unbound_app::input_arbiter::InputArbiter::arbitrate_routing_pipeline(&snapshot, key, modifiers)` 执行 `ModalTrap → OverlayLayer → TextInputCapture → ShortcutScope` 单向仲裁；普通 `AppEvent::Text` 在已被焦点控件消费时将自动短路，不再进入应用兜底（`ctx.is_widget_consumed()` 仍保留供观测，未绑定 `form_bindings` 的 IME 提交仍按 ADR-0011 通知 `sync_text`）。

## 验证要点

- `cargo nextest run -p unbound-input -p unbound-widgets -p unbound-settings-core -p unbound-theme`
- `cargo nextest run -p unbound-app --test integration_c`
- `cargo check -p showcase --bin showcase`
