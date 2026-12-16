---
id: 2026-12-13-keyboard-semantics-and-command-pipeline
kind: breaking
crates:
  - unbound-input
  - unbound-widgets
  - unbound-app
  - unbound-a11y
  - unbound-ui
adrs:
  - ADR-0108
  - ADR-0109
  - ADR-0119
summary: 统一键盘语义层、Widget-scoped CommandId 优先分派管线（Step 2.8）、强模态 EscapePolicy 与 KeyCapturePolicy::CAPTURE_PAGE_KEYS 落地，并移除 5 个遗留扁平 WidgetSpec 旁路。
verification:
  - cargo check --workspace
  - 确认自定义 UiWidget::reduce 均已升级至 WidgetReduceCtx / WidgetReduceOutcome 签名，且无遗留 WidgetSpec::{Button, Checkbox, Switch, Slider, Alert} 引用。
  - 确认强模态与高危确认弹窗已切换至 EscapePolicy 与 DefaultActionPolicy，且动态改键与静态防回潮门禁通过。
---

## 变更摘要

- **统一键盘语义与单向意图流（ADR-0108）**：
  - `UiWidget::reduce` 签名升级为接收 `ctx: &WidgetReduceCtx`（携带 `host_key`、`active_sub_key`、`is_key_repeat`）并返回 `WidgetReduceOutcome { consumed, intent: Option<WidgetIntent> }`。
  - 彻底移除 `WidgetSpec::{Button, Checkbox, Switch, Slider, Alert}` 5 个遗留扁平旁路变体，`AddressBar` 收口至 `UiWidget(AddressBarDesc)`。
  - `FocusNode` 新增声明式 `ActivationPolicy::{None, Button, Toggle, Link, Custom}`，`RovingPolicy` 新增 `RovingActivation::{ManualActivate, FollowFocus}`，`FocusScope` 新增 `KeyCapturePolicy`（含 `CAPTURE_TAB`、`CAPTURE_ARROWS`、`CAPTURE_SPACE`、`CAPTURE_PAGE_KEYS`、`TYPE_TO_FILTER`）。
- **浮层键盘会话与弹窗安全策略（ADR-0109）**：
  - 以枚举 `EscapePolicy::{Dismiss, StrongModal}` 取代布尔 `escape_dismissible`，阻断强模态下 `Esc` 穿透底层浮层。
  - 弹窗挂载声明式 `DefaultActionPolicy::{Confirm(u64), CancelSafe(u64), None}`，废弃 `AlertDialogState::handle_key` 中无条件将 `Enter` 映射为 `Confirmed` 的不安全行为。
- **Widget-scoped `CommandId` 优先分派（ADR-0119）**：
  - `FocusNode` 与 `FocusScope` 新增 `const fn with_shortcut_context(&'static str)`，`WidgetInputEvent` 新增 `Command { id: CommandId, phase: TriggerPhase }`。
  - `InputArbiter` 在 Step 2 与 Step 3 之间新增 Step 2.8 `WidgetCommandDispatch` 与 L0 文本/IME/`Tab` 护栏，取代组件/宿主中直接硬编码物理按键分支的做法。

## 迁移步骤

1. **升级自定义 `UiWidget::reduce` 并优先响应 `WidgetInputEvent::Command`**：

```rust
// Before
fn reduce(&self, state: &mut Self::State, rect: Rect, event: WidgetInputEvent) -> bool {
    match event {
        WidgetInputEvent::KeyDown(chord) if chord.key == Key::F2 => {
            state.begin_rename();
            true
        }
        _ => false,
    }
}

// After
fn reduce(
    &self,
    state: &mut Self::State,
    rect: Rect,
    event: WidgetInputEvent,
    ctx: &WidgetReduceCtx,
) -> WidgetReduceOutcome {
    match event {
        WidgetInputEvent::Command { id, .. } if id == commands::INLINE_RENAME => {
            state.begin_rename();
            WidgetReduceOutcome::consumed()
        }
        _ => WidgetReduceOutcome::ignored(),
    }
}
```

2. **为自定义控件或作用域声明快捷键上下文与页键捕获**：

```rust
// After
let node = FocusNode::new(node_id)
    .with_activation(ActivationPolicy::Button)
    .with_shortcut_context(builtin_contexts::INLINE_EDIT);

let scope = FocusScope::new(scope_id)
    .with_key_capture(KeyCapturePolicy::CAPTURE_ARROWS | KeyCapturePolicy::CAPTURE_PAGE_KEYS);
```

3. **替换遗留扁平 `WidgetSpec` 与旧弹窗 `escape_dismissible`**：

```rust
// Before
let spec = WidgetSpec::Button(btn_desc);
let entry = OverlayEntry::modal(id).with_escape_dismissible(false);

// After
let spec = WidgetSpec::UiWidget(Box::new(btn_desc));
let entry = OverlayEntry::modal(id)
    .with_escape_policy(EscapePolicy::StrongModal)
    .with_default_action(DefaultActionPolicy::CancelSafe(cancel_btn_id));
```

## 验证要点

- 执行 `cargo check --workspace` 与相关键盘/焦点集成测试。
- 若下游接入了 `scripts/check_no_hardcoded_shortcuts.py`，运行该脚本确认无绕过 `CommandId` 的物理按键硬编码。
