---
id: 2026-12-21-wave2-framework-usage-deepening
kind: breaking
crates:
  - unbound-abi
  - unbound-app
  - unbound-devtools
  - unbound-ui
  - unbound-widgets
  - unbound-world
adrs:
  - ADR-0147
  - ADR-0150
  - ADR-0158
  - ADR-0163
  - ADR-0164
summary: Wave 2 面向使用侧的六大框架接缝深化收口：删除 LayerBand 并统一为 LayerTier + 强类型 LayerDepth（C4）、物理拆分 unbound-app 核心模块并清理纯转发句柄双轨（C1）、新增 ViewBuilder::with_key_scope 栈式键作用域与 MountedKey 锚点路径（C3）、引入带显式 revision 代际的受控表单双向同步与帧尾卸载基线清理（C5）、实现控件自动安全失焦归还与未消费事件路由兜底（C7）、重构 unbound-ui 为唯一按域门面并收敛 46 符号精简 prelude（C2）。
verification:
  - cargo nextest run -p unbound-abi -p unbound-widgets -p unbound-devtools
  - cargo nextest run -p unbound-app --lib --tests
  - cargo nextest run -p unbound-ui
  - cargo check -p showcase --bin showcase
---

## 变更摘要

本次迁移账本汇总 Wave 2（Spec `#2539` / 工单 `#2540`–`#2545` / ADR-0164）的全部破坏性变更与新增核心契约，**零 Rust 兼容层**：

| 编号 / 工单 | 领域 | 变更类型 | 核心变化 |
| :--- | :--- | :--- | :--- |
| **C4 / `#2540`** | 层级与深度 | `breaking` | 删除 `LayerBand`；全局唯一五档权威枚举回归 `unbound_abi::LayerTier`；`RawNodeDesc::z_index` 改为接收强类型 `LayerDepth`（无 `raw(i32)` 后门）；`OUTLINE_Z_*` 升级为 `LayerDepth` 常量。 |
| **C1 / `#2541`** | 核心模块拆分 | `breaking` | 将 `crates/unbound-app/src/lib.rs` 物理拆分为 `context/`、`view_builder/`、`runtime/`、`core_types.rs` 与独立 `tests/`；移除零调用、纯 1:1 转发的 `context/handles.rs` 与 `view_builder/handles.rs` 双轨包装层，保持 `AppContext`/`ViewBuilder` 为唯一权威入口。 |
| **C3 / `#2542`** | 键作用域 | `new-system` | 在 `ViewBuilder` 新增栈式 `with_key_scope(scope_id, |vb| ...)` 与局部子键派生原语，并打通 `MountedKey` 锚点获取路径。 |
| **C5 / `#2543`** | 受控表单同步 | `new-system` | 在 `FormBindingStore` 引入 `BoundSyncState`、`SyncOutcome` 与 `sync_bound_value` / `sync_bound_text` / `sync_bound_slider` / `sync_bound_switch`（显式 `revision: u64` 代际契约），并在 `runtime/mod.rs` 帧尾自动调用 `retain_mounted_keys` 清理卸载节点基线。 |
| **C7 / `#2544`** | 焦点与路由 | `behavior` / `breaking` | 文本控件转只读、隐藏/禁用或真卸载时默认自动安全失焦并归还焦点（IME 预编辑先提交/取消，保留 `FocusScope` 记忆）；仅未消费事件进入应用兜底分支。 |
| **C2 / `#2545`** | 唯一域门面 | `breaking` | 删除 `unbound-ui` 顶层近百条平铺 `pub use`；桌面宿主适配器迁至 `unbound_ui::desktop` 并释放 `unbound_ui::app`；`unbound_ui::prelude` 收敛为 46 个核心高频符号；清理 `unbound_app::prelude` 中 29 个零引用 `pub use` 块（195 个死符号）。 |

## 迁移步骤

### 1. C4：`LayerBand` 移除与 `LayerDepth` 类型化（`#2540`）
- **Before**: 引用 `unbound_widgets::layer_contract::LayerBand`；调用 `.z_index(2)` 或传入 `OUTLINE_Z_NORMAL as i32`。
- **After**: 改用 `unbound_abi::LayerTier`；局部叠序改用 `.z_index(LayerDepth::local(2))`（严格夹紧在 `Flow` 档区间内）；全局层级改用 `.z_index(LayerDepth::tier(LayerTier::TransientPopup, slot))`；轮廓层级直接传入 `OUTLINE_Z_NORMAL` / `OUTLINE_Z_ELEVATED` / `OUTLINE_Z_MAX`（已升级为 `LayerDepth`）。

### 2. C1：`unbound-app` 核心模块物理拆分（`#2541`）
- **Before**: 单文件 `crates/unbound-app/src/lib.rs` 膨胀至 55,289 行。
- **After**: 内部源码已按职责拆分为 `context/`、`view_builder/`、`runtime/`、`core_types.rs` 与独立 `tests/`，并已移除零调用的 1:1 纯转发句柄双轨包装（`context/handles.rs`、`view_builder/handles.rs`）；外部调用继续直接通过 `AppContext` 与 `ViewBuilder` 的公开方法访问，零破坏性变更。

### 3. C3：栈式键作用域与 `MountedKey`（`#2542`）
- **Before**: 在重复循环或嵌套面板中手工拼装 `mix_key` / `ui_key!` 并申请重复键豁免。
- **After**: 使用 `vb.with_key_scope(scope_id, |vb| { ... })` 自动隔离嵌套键空间，并通过框架提供的 `MountedKey` 获取路径向 `OverlayAnchor::Mounted(...)` 传参。

### 4. C5：代际受控表单同步（`#2543`）
- **Before**: 在业务视图中维护 `last_synced_*` 影子缓存手动对比回写控件状态。
- **After**: 改用 `FormBindingStore::sync_bound_value(key, value, revision, is_mounted)`（或 `sync_bound_text` / `sync_bound_slider` / `sync_bound_switch`），依据 `SyncOutcome::should_apply_to_widget()` 决定是否写入控件；节点从树卸载时由运行时帧尾 `retain_mounted_keys(&self.seen_keys)` 自动清理基线。

### 5. C7：自动安全失焦归还与未消费路由兜底（`#2544`）
- **Before**: 在每个只读/禁用/关闭分支手工设置 `request_blur = true`；在兜底分支反复手写 `!ctx.is_widget_consumed()`。
- **After**: 移除冗余手工失焦与兜底守卫，仅在确需覆写默认行为时显式干预；需要虚拟列表回收或跨标签切回保留焦点记忆的场景保持既有 `FocusScope` 配置即可。

### 6. C2：`unbound-ui` 唯一按域门面与精简 `prelude`（`#2545`）
- **Before**:
  - `use unbound_ui::{AppConfig, UnboundApp, run_app, FacadeAppAdapter, ...};`
  - `use unbound_ui::{Token, Rect, ...};`（依赖根部平铺导出）
  - 依赖 `unbound_ui::unbound_dag_layout` 或 `unbound_ui::unbound_settings_core`
- **After**:
  - 常用高频入口统一使用 `use unbound_ui::prelude::*;`（46 个核心符号，含 `AppRuntime`、`AssetHub`、`PointerButton`、`Edges`、`LayerTier`、`LayerDepth`、`BoundSyncState`、`SyncOutcome`、`MountedKey` 等）。
  - 按域显式导入：`unbound_ui::desktop::{UnboundApp, run_app, FacadeAppAdapter, AppConfig, AppContext, WakeHandle}`、`unbound_ui::app`、`unbound_ui::widgets`、`unbound_ui::theme`、`unbound_ui::input`、`unbound_ui::abi`、`unbound_ui::gpu`、`unbound_ui::asset`、`unbound_ui::canvas`、`unbound_ui::text`、`unbound_ui::settings`、`unbound_ui::workspace`、`unbound_ui::platform`、`unbound_ui::math`、`unbound_ui::icons`、`unbound_ui::devtools`（以及 `#[cfg(feature = "updater")] unbound_ui::updater`）。
  - 独立引擎与低频工具包（如 3D 渲染管线、DAG 布局、MCP 与独立更新器）直接依赖对应 crate，不经由 `unbound-ui` 门面平铺导出。

## 验证要点

- `cargo nextest run -p unbound-abi -p unbound-widgets -p unbound-devtools`
- `cargo nextest run -p unbound-app --lib --tests`
- `cargo nextest run -p unbound-ui`
- `cargo check -p showcase --bin showcase`
