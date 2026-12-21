# ADR-0164：Wave 2 面向使用侧的六大框架接缝深化与唯一域门面收口

- **状态**：已采纳（关联 Spec `#2539`、实现工单 `#2540` / `#2541` / `#2542` / `#2543` / `#2544` / `#2545`）
- **日期**：2026-12-21
- **交叉引用**：[ADR-0147](0147-seven-tier-layer-system-and-adaptive-slider.md)、[ADR-0150](0150-widget-gesture-absorption-and-z-aware-dismiss.md)、[ADR-0158](0158-focus-landmark-folding-lifecycle-and-guardrails.md)、[ADR-0163](0163-core-seam-deepening.md)

## 背景

Wave 1（ADR-0163 / `#2522`）收敛了六条核心框架接缝，但在面向真实大型桌面应用的使用侧上仍暴露出六类高杠杆结构摩擦：

1. **层级类型双轨与裸 `i32` 逃逸（C4 / `#2540`）**：`LayerBand` 只是 `LayerTier` 的 1:1 浅薄包装；`RawNodeDesc::z_index(i32)` 与裸 `OUTLINE_Z_*` 常量允许任意整数跨档越界，迫使下游依赖静态豁免防止魔法层级。
2. **巨型单文件热点与扁平方法膨胀（C1 / `#2541`）**：`crates/unbound-app/src/lib.rs` 膨胀至 55,289 行 / 1,055 个 `pub fn`（含 12,635 行内联单测），成为全仓第一修改热点，认知表面积过大。
3. **手工键哈希与重复键豁免（C3 / `#2542`）**：复杂视图长期手工拼装 `mix_key` / `ui_key!`，缺乏栈式作用域派生与干净的 `MountedKey` 锚点获取路径。
4. **受控表单读方向同步缺位（C5 / `#2543`）**：缺少带显式变更代际的读方向（模型 → 已挂载控件）同步契约，业务层不得不维护大量影子缓存（`last_synced_*`）并易产生同帧回环或覆盖用户编辑态。
5. **焦点自动失焦与消费兜底样板冗余（C7 / `#2544`）**：文本控件切换为只读、隐藏或真卸载时，若业务分支漏写手工失焦请求会残留焦点并泄漏 IME 预编辑串。
6. **门面扁平平铺与双轨 `prelude` 重叠（C2 / `#2545`）**：`crates/unbound-ui/src/lib.rs` 在根部平铺近百条重导出并占用 `app` 域命名，且与 `unbound-app::prelude`（542 行 / 91 条 `pub use` 块）形成双轨重叠。

## 核心决策

本次 Wave 2 严格按自底向上依赖序推进，**允许破坏性变更、零 Rust 兼容层**：

1. **统一 `LayerTier` 单源并类型化 `LayerDepth`（C4 / `#2540`）**：
   - 物理删除 `crates/unbound-widgets/src/layer_contract.rs` 中的 `LayerBand` 浅薄包装；全局唯一五档权威枚举回归 `unbound_abi::LayerTier`（`Flow` / `PageChrome` / `TransientPopup` / `ModalStack` / `TopMost`）。
   - `RawNodeDesc::z_index` 收口为接收强类型 `LayerDepth`：`LayerDepth::local(offset: i8)` 严格夹紧在 `Flow` 档区间内（绝不溢出至更高档）；`LayerDepth::tier(tier: LayerTier, slot: u8)` 与 `pack_layer_z` 单源对齐。
   - `OUTLINE_Z_NORMAL` / `OUTLINE_Z_ELEVATED` / `OUTLINE_Z_MAX` 升级为 `LayerDepth` 语义常量；**严禁**提供 `LayerDepth::raw(i32)` 逃生口。
   - 同步修订 [ADR-0163](0163-core-seam-deepening.md) 中 `#2527` 关于 `LayerBand` 的声明。

2. **物理拆分 `unbound-app` 核心模块并拒绝浅薄纯转发层（C1 / `#2541`）**：
   - 将 `crates/unbound-app/src/lib.rs` 物理拆分为 `context/`（`focus`/`form`/`motion`/`scroll`/`window`）、`view_builder/`（`assets`/`form`/`key_scope`/`motion`/`overlay`/`scroll`/`tooltip`/`widgets`）、`runtime/`（`devtools`/`focus`/`helpers`/`input`/`overlay`/`scroll`/`window`）、`core_types.rs` 与独立 `tests/`（迁出 12,635 行内联单测）。
   - 遵循删除测试与“严禁纯搬家转发”红线：审查后已物理移除零调用、纯 1:1 透传的 `context/handles.rs` 与 `view_builder/handles.rs` 双轨包装句柄，保留各子模块直接挂载在 `AppContext`/`ViewBuilder` 上的唯一权威入口；后续仅当某域需收拢独立状态或不变量时才引入真正的深句柄。

3. **`ViewBuilder` 栈式键作用域与 `MountedKey` 锚点获取（C3 / `#2542`）**：
   - 在 `crates/unbound-app/src/view_builder/key_scope.rs` 提供 `with_key_scope(scope_id, |vb| ...)`（支持嵌套栈式哈希派生）与局部子键派生原语，把键唯一性不变量下沉进框架单点接缝。
   - 为浮层锚点消费者提供干净的 `MountedKey` 获取路径，无缝衔接 Wave 1 `OverlayAnchor::Mounted(MountedKey)`。

4. **声明式受控表单双向代际同步（C5 / `#2543`）**：
   - 在 `FormBindingStore` 引入 `BoundSyncState`、`SyncOutcome` 与 `sync_bound_value(key, value, revision: u64, is_mounted: bool)` 及快捷入口 `sync_bound_text` / `sync_bound_slider` / `sync_bound_switch`。
   - 锁定四条硬不变量：
     1. 未挂载节点不预写基线，且在 `runtime/mod.rs` 帧尾构建结束处调用 `form_bindings.retain_mounted_keys(&self.seen_keys)` 自动清除已卸载节点基线；
     2. 首次挂载以模型当前值初始化控件状态，零反向事件发射；
     3. 仅当 `revision` 严格递增且值发生变化时才回写已挂载控件（保护本地草稿态与同帧防回环）；
     4. 仅真实用户交互触发反向 `FormMutator`。

5. **自动安全失焦归还与未消费事件路由兜底（C7 / `#2544`）**：
   - 文本控件变为只读、显式不可见/禁用或从树真卸载时，运行时默认自动执行失焦并按焦点树规则归还焦点；处于 IME 预编辑期间先优雅提交/取消组合状态再失焦，严禁组合串泄漏至新焦点控件。
   - 保留 `FocusScope` 对虚拟列表临时回收与跨标签页切换的逻辑焦点记忆（对齐 ADR-0158）。
   - 明确仅未消费事件进入应用兜底分支，减少冗余 `!ctx.is_widget_consumed()` 样板。

6. **`unbound-ui` 唯一域门面与精简 `prelude`（C2 / `#2545`）**：
   - 删除 `crates/unbound-ui/src/lib.rs` 顶层近百条平铺 `pub use`；将桌面宿主适配器（`FacadeAppAdapter`、`UnboundApp`、`run_app`、`AppConfig`、`AppContext`、`WakeHandle`）迁至 `unbound_ui::desktop`，释放 `unbound_ui::app` 作为 `unbound-app` 域模块命名。
   - 确立按域具名子模块：`app`、`desktop`、`widgets`、`theme`、`input`、`abi`、`gpu`、`asset`、`canvas`、`text`、`settings`、`workspace`、`platform`、`math`、`icons`、`devtools` 与可选 `#[cfg(feature = "updater")] updater`；独立引擎与低频工具包（如 3D 渲染管线、DAG 布局、MCP 与独立更新器）保持直连，不塞入门面平铺导出。
   - 将 `unbound_ui::prelude` 收敛为唯一权威精简预导入集合（46 个核心高频符号，严格 ≤ 50，包含 `AppRuntime`、`AssetHub`、`PointerButton`、`Edges`、`LayerTier`、`LayerDepth`、`BoundSyncState`、`SyncOutcome`、`MountedKey` 等）；同步清理 `crates/unbound-app/src/prelude.rs` 中 29 个零引用 `pub use` 块（195 个死符号）。
   - 在 `crates/unbound-ui` 新增 `facade_contract_tests` 守护核心域模块路径与 `prelude` 完整性。

## 已否决方案及原因

- **C1 仅做物理拆文件而不引入域能力句柄**：属于机械搬家，未收敛认知表面积。
- **C1 将基础构树原语也一律迁入域句柄**：导致 `vb.core().container(...)` 过度啰嗦，损害日常 Ergonomics。
- **C2 强行将 3D / DAG / MCP / 独立更新器全部塞进 UI 门面**：造成门面膨胀与 Cargo feature 爆炸。
- **C2 保留 `unbound-app::prelude` 作为底层权威并由 `unbound-ui::prelude` 整包转发**：导致底层决定门面体积且无法覆盖其他域。
- **C3 本轮全仓机械重写全部 `mix_key` / `ui_key!`**：回归半径远超收益，留待业务热点渐进迁移。
- **C4 保留 `LayerBand` 包装层**：无意义 1:1 映射。
- **C4 开放 `LayerDepth::raw(i32)` 逃生口**：会令编译期层级越界护栏失效。
- **C5 无 `revision` 的纯值比对双向同步**：无法区分外部重设回同值与旧帧回流，易漏同步或覆盖编辑态。
- **C6 无头测试 `Harness` 深化并入 Wave 2**：与核心运行时深化正交，留待独立工单推进。
- **C7 自动失焦时硬清 `FocusScope` 记忆**：破坏虚拟列表与跨标签页切回的焦点恢复体验，与 ADR-0158 冲突。

## 权衡与后果

- **收益**：层级越界在编译期封死；`unbound-app` 拆分为高内聚子模块与紧凑域句柄；键作用域、受控表单代际同步与安全自动失焦三大不变量全面下沉框架单点接缝；`unbound-ui` 成为结构清晰的唯一按域门面。
- **约束**：本轮包含多项破坏性 API 变更且零 Rust 兼容层，下游应用须按 [2026-12-21-wave2-framework-usage-deepening.md](../migrations/2026-12-21-wave2-framework-usage-deepening.md) 迁移账本逐项适配。
