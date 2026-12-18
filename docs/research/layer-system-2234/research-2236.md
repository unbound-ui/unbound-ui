# 双仓内部约束核查报告（Wayfinder #2236）

- **核查日期**：2026-12-18
- **关联工单**：`unbound-ui/unbound-ui#2236`（父地图 `#2234`，阻塞 `#2237`）
- **核查范围**：
  - `unbound-ui/unbound-ui`（`/home/spark/workspace/unbound-ui`）
  - `DuntingProject/dunting`（`/home/spark/workspace/dunting`）
- **合规声明**：全程只读核查，未修改任何源码，未在本地执行 `cargo`/`just`。

---

## 一、`unbound-ui` 四条运行时管线的硬位宽与结构约束

### 1.1 绘制管线（`unbound-gpu` 64 位 `SortKey` 精确位预算）

`unbound-gpu` 存在 **CPU 通用构建布局** 与 **GPU 实际剔除管线布局** 两套位域定义，其中**实际运行时硬上限受 GPU 图元结构体与 `cull.comp` 锁死为 16 位 `z16`**：

1. **通用 `SortKey::new` 布局**（`crates/unbound-gpu/src/sort.rs:13-64`）：
   - `layer[63:56]`（8 bit，`PASS_SHIFT = 56`，`PassLayer`: `Canvas=0, Ui=1, Overlay=2, Modal=3, Debug=255`，定义见 `crates/unbound-gpu/src/data.rs:122-132`）
   - `barrier[55:40]`（16 bit，`BARRIER_SHIFT = 40`，`MAX_BARRIER = 0xffff`）
   - `variant[39:36]`（4 bit，`VARIANT_SHIFT = 36`，`MAX_VARIANT = 0x0f`）
   - `z[35:8]`（28 bit，`Z_SHIFT = 8`，`MAX_Z = 0x0fff_ffff`）
   - `sub[7:0]`（8 bit，`SUB_MASK = 0xff`，`SubElement`: `Shadow=0..FocusRing=5`，定义见 `crates/unbound-gpu/src/data.rs:109-117`）
   - 批次折叠：`SortKey::run_id()`（`sort.rs:145-147`）提取 `(layer, barrier, variant)` 三元组；`build_indirect_runs`（`sort.rs:201-218`）在三元组变化时切分 `VkDrawIndirectCommand`。

2. **GPU 实际剔除管线硬约束（`cull.comp` & `SortKey::from_cull`）**：
   - `GpuPrimitiveInstance`（`crates/unbound-gpu/src/data.rs:189-218`）为严格 `#[repr(C, align(64))]` 64 字节单缓存行结构体，其 `z_and_opacity: u32`（`data.rs:215`，偏移 `56`）硬打包为 **`[16 位 z16 | 16 位 UNORM opacity]`**。
   - `crates/unbound-gpu/shaders/cull.comp:39, 114-123` 与 `SortKey::from_cull`（`crates/unbound-gpu/src/sort.rs:31-36, 72-91`）实际生成的 64 位排序键为：
     ```text
     [63:56] layer (8b) | [55:40] barrier (16b) | [39:36] variant (4b) | [35:20] z16 (16b) | [19:17] sub (3b) | [16:0] order (17b, max 131_071)
     ```
   - 下游全链路均直接解包 16 位 `z16 = p.z_opacity >> 16`：
     - `cull.comp:40-45`：毛玻璃 Backdrop 分段过滤（`pc.digit` 下界 / `pc.aux` 上界）直接与 `z16` 比较；
     - `cull_exploded.comp:85-119` & `exploded_uber.vert:113-114`：3D 爆炸图背面翻转与深度微偏移直接读取 `z16`。

3. **编码可行性结论（「大层级 Tier + 嵌套深度/模态代际 + 局部相对 z」）**：
   - **不可扩充 `GpuPrimitiveInstance` 字节数**（破坏 64B 缓存行对齐与全部着色器 ABI）。
   - **纯 `z16`（`0..=65_535`）预算现状**：`65_200..=65_535` 已划给 `DevToolsZLayer`，`64_900..=64_999` 保留给 `INSPECTOR_Z`，实际可用业务空间为 **`0..=64_899`**（`crates/unbound-abi/src/desc.rs:365-409`）。
   - **可无损编码，但须收敛局部 Z 包络**：若继续保持单 `PassLayer` 走 `z16` 分区（无需新增 Pass/DrawIndirect 切分），必须将 `ZBand::WindowOverlay` 拆分为独立的「沉浸内容层（如 `ImmersiveContent`）」与「全局常驻浮岛层（如 `GlobalChrome` / `GlobalIsland`）」，并将 Portal 域内的局部偏移严格收口（如原子包络 `[0..=63]` 或 `[0..=255]`），以支持多代嵌套（如 `Modal -> Popup -> Submenu`）而不挤爆 `64_899` 上限。
   - **利用 `PassLayer` 高 8 位（`4..=254`）的代价**：`cull.comp:120` 的 `pc.scratch_bda4`（`key_prefix`）按单次 Dispatch 整批注入，若拆成多个 `PassLayer`，会增加 GPU 剔除/绘制 Pass 调度次数与 `HitRegion::layer` 跨层同步成本；仅当 `z16` 分区空间不足时才需启用。

---

### 1.2 命中测试、轻关闭与双轨合并（`unbound-input` & `unbound-app`）

1. **`HitRegion::rank` 与 `hit_scrim` 截获路径**：
   - `crates/unbound-input/src/hit.rs:28-34`：`UI_LAYER = 1`、`PORTAL_LAYER = 2`、`DEBUG_LAYER = 255`。
   - `crates/unbound-input/src/hit.rs:347-349`：`HitRegion::rank(&self, index) -> (self.layer, self.z, self.order, index)`；`pick()`（`hit.rs:442-449`）取 `max_by_key`。
   - `crates/unbound-app/src/lib.rs:12811-12830`：`window_content_overlay` 在 `opaque_occludes_background = true` 时发射全窗 `WidgetSpec::BoxSurface { z: overlay_z, hit_scrim: true }`（默认 `overlay_z = WINDOW_CONTENT_OVERLAY_Z_BASE = 1_020`，`window_content_overlay.rs:19`）。
   - `crates/unbound-app/src/layout_pending/surfaces.rs:249-255`：将 `hit_scrim == true` 转为 `HitRegion::new(entry.key, 2, u32::from(*z), rect)`（即 `layer = 2, z = 1_020`）。
   - **倒挂截获实证**：`OverlayEntry::window_overlay` 在 `stack_idx = 0` 时分配 `layer = 2, z = 1_000`（`lib.rs:12562-12568`），其 `rank = (2, 1000, ...)` **严格小于** `hit_scrim` 的 `(2, 1020, ...)`，导致全窗沉浸覆盖层在命中阶段直接吞噬底部的全局浮岛点击。

2. **`PointerDown` 轻关闭级联判定**：
   - `crates/unbound-app/src/lib.rs:25394-25432`：左键 `PointerDown` 先判定 `!self.pointer_hits_top_light_dismiss_overlay_subtree(effective_pos)`（`lib.rs:33769-33820`）。该函数**仅沿 DOM 父链检查命中节点是否属于 `top.node`（弹层自身）子树**（及内置 ContextMenu 页脚气泡），**不豁免 `geometry_anchor` / `lifecycle_anchor`（宿主浮岛）子树**。
   - 随后调用 `OverlayStack::peek_outside_cascade(effective_pos)`（`crates/unbound-widgets/src/overlay.rs:1717-1754`）与 `OverlayManager::handle_pointer_down_cascade`（`crates/unbound-app/src/overlay_manager.rs:460-478`）：
     - 按 `OverlayStack::key_of_index`（`overlay.rs:1892-1900`，`(effective_layer << 56) | (effective_order << 8) | depth`）降序扫描；
     - `Tooltip` 直接关闭不设屏障；`HoverPreview` 透明跳过；遇首个 `!entry.kind.light_dismiss() || entry.bounds.contains_point(point)` 置 `hit_barrier = true` 终止；
     - 其余未命中 `bounds` 的 `Popover`/`Menu` 均被关闭并派发 `AppEvent::OverlayDismissed`；若 `pass_through_outside_pointer == true`，则 `consumes_outside_pointer == false`，点击继续向下穿透。
   - 模态阻断紧随其后（`lib.rs:25436-25468`）：按 `ViewBuilder::effective_overlay_z`（`lib.rs:12587-12633`）计算 `top_modal_z`，仅放行 `effective_z >= top_modal_z` 的浮层。

3. **`OverlayHub` / `WindowContentOverlay` 与 `OverlayStack` 合并的调用面与技术难点**：
   - **当前调用面**：
     - `OverlayHub`（`crates/unbound-widgets/src/overlay.rs:2261-2470`）通过 `OverlayManager::register_hub_overlay_with_escape`（`overlay_manager.rs:131-141`）被 3 处直接注册：`lib.rs:12769`（`window_content_overlay`）、`lib.rs:18119`（内置浮层）、`layout_pending/address_bar.rs:182`（地址栏下拉）；`unregister_hub_overlay` 散布于 `lib.rs` 8 处（`25280, 25352, 27805, 28028, 29188, 29205, 36793, 37652`）及 `layout_pending/mod.rs:1129`。
     - `OverlayManager::open` / `open_declared_with_escape_policy`（`overlay_manager.rs:360-421`）同时写 `stack` 与 `hub`，而 `window_content_overlay` **只写 `hub` 不入 `stack`**，形成单边注册。
   - **合并技术难点**：
     1. **遮挡剔除与冻结语义**：`WindowContentOverlay` 承载 `opaque_occludes_background`（`workspace_content` 跳过构建，`lib.rs:12739-12750`）、`WINDOW_CONTENT_OVERLAY_FREEZE_SCOPE_ID` 作用域冻结（`window_content_overlay.rs:25-26, 246-251`）、`allow_file_drop` 与 `blocks_unfocused_keys` 策略，入栈后须保留为 `OverlayEntry` 的显式能力位而非丢失；
     2. **退栈序与视觉 Z 序对齐**：`OverlayHub` 按 `(priority: i32, order: u64)` 裁决 `Esc`（支持 `OverlayEscapeFilter::{TransientOnly, ModalOnly, All}` 与 `EscapePolicy::StrongModal` 屏障，`overlay.rs:2163-2243, 2411-2457`），而 `OverlayStack` 按 `PassLayer` + `parent_overlay` 链排序。合并时必须保证 `Esc` 退栈序与宏观 Tier/模态代际序严格一致（如 `Modal` > `GlobalIsland Popover` > `ImmersiveContent`），且确保沉浸内容层不会在 `peek_outside_cascade` 中被当作普通 `light_dismiss` 误关闭或错误截断上层弹层。

---

### 1.3 焦点陷阱、`Esc` 退栈、`InputArbiter` 与 3D 爆炸图（`unbound-app`）

1. **`FocusTrap` 机制**：
   - `OverlayManager::trap_spec_for`（`crates/unbound-app/src/overlay_manager.rs:285-305`）：`Modal` -> `FocusTrapLevel::Modal`；`Menu | Popover` -> `FocusTrapLevel::LightDismiss`；`FloatingChrome | HoverPreview | Tooltip | WindowOverlay | Toast` -> `None`。
   - `register_focus_trap_on_open`（`overlay_manager.rs:905-925`）在首次打开时调用 `focus.push_return_focus_for(scope)` + `focus.push_trap(scope, level)`（`crates/unbound-input/src/focus/manager.rs:663-680`）；关闭时通过 `restore_and_sync_with_cause`（`overlay_manager.rs:940-955`）释放陷阱并还原焦点（指针关闭强制 `inherit_visible: false`）。
   - `WindowContentOverlay` 不入 `OverlayStack`，仅建立 `landmark_scope`（`lib.rs:12832`），不压入 `FocusTrap` 与恢复栈。

2. **`Esc` 退栈与 `InputArbiter` 耦合**：
   - `OverlayManager::handle_escape_outcome_with_filter`（`overlay_manager.rs:643-691`）：**优先**调用 `self.hub.dismiss_top_on_escape_outcome(filter)`，未命中时再逆序扫描 `self.stack.entries()`（跳过已在 `hub` 注册的项）。
   - `InputArbiter::resolve_key`（`crates/unbound-app/src/input_arbiter.rs:293-361`）锁定 6 级全序：`1. EngineDebugAndTransient` → `2. ImeComposition` → `2.8. WidgetCommandDispatch` → `3. TextEditAndFocusedBubble` → `3.5. ScopeKeyCapture` → `4. FrameworkNavAndOverlayEscape` → `5. ScopedAndGlobalShortcuts` → `6. UnfocusedFallbackBroadcast / Blocked`。
   - 无障碍与滚轮门控：`InputArbiter::allows_a11y_target(top_modal_node, target_in_modal)`（`input_arbiter.rs:373-378`）拦截模态外无障碍目标；`InputArbiter::resolve_wheel`（`input_arbiter.rs:412-423`）依据 `PointerArbiterSnapshot::overlay_blocks_input` 阻断被覆盖层遮蔽的背景滚轮。

3. **3D 爆炸图排序与层距压实（`exploded_view.rs`）**：
   - `RawLayerTag::sort_key`（`crates/unbound-app/src/exploded_view.rs:66-84`）：`TreeDepth` 模式下键为 `(zband_rank(self.z_band), self.z_base, self.depth)`；`ZBandOnly` 模式为 `(band_rank, 0, 0)`。
   - `zband_rank`（`exploded_view.rs:89-97`）硬编码 5 档：`Flow=0, WindowOverlay=1, Popup=2, Modal=3, TopMost=4`。
   - `compact_exploded_layers`（`exploded_view.rs:125-242`）：对全部图元/画布/命中区标签排序去重，同 Band 相邻层 `current_layer += 1`，**跨 `ZBand` 边界 `current_layer += 2`**（额外插入 `+1` 个 `z_spacing` 视觉空档，记录至 `zband_boundary_layers`），并输出 `prim_layers` / `region_layers` / `node_layers`。
   - **耦合影响**：只要底层拆分出新 `ZBand`（如区分 `ImmersiveContent` 与 `GlobalIsland`），须同步扩展 `unbound_devtools::ExplodedZBand` 与 `zband_rank`，3D 爆炸图即可自动按新宏观层级排序并插入跨带视觉空档。

---

### 1.4 `SliderDesc` 宽度溢出根因与全仓影响面（`unbound-widgets` & `unbound-app`）

1. **精确溢出链路**：
   - `crates/unbound-widgets/src/slider.rs:35`：`pub const SLIDER_DEFAULT_LENGTH: f32 = 160.0;`。
   - `crates/unbound-widgets/src/ergonomics.rs:1689-1710`：`SliderDesc::intrinsic_size` 在 `self.rect.width() <= 0.0` 时返回 `Vec2::new(160.0.max(label_w), min_height)`（水平无标签高 `32.0px`，有标签 `44.0px`）。
   - `crates/unbound-app/src/lib.rs:10507-10509`：`ViewBuilder::slider(key, desc)` 直接委托 `self.add(key, desc)`；而 `ViewBuilder::add`（`lib.rs:10347-10351`）构造的布局描述符为 `RawNodeDesc::container()`（`width = Dim::auto()`）且**硬编码 `desc.flex_shrink = 0.0`**。
   - 布局求解前 `lib.rs:34404, 34536-34540` 将 `intrinsic_size_erased()` 返回的 `(160.0, 32.0)` 写入 `data.measure = Some(size)`。
   - 当父容器定宽小于 `160px`（如 `vol_wrap = RawNodeDesc::container().width(Dim::px(76.0))` 且无 `NodeFlags::CLIP`）时，子 `Slider` 因 `width = Auto` + `flex_shrink = 0.0` + `measure = 160.0`，Taffy 拒绝收缩它，导致 `Slider` 被分配 `160px` 宽度并向右溢出 `84px`。
   - **绘制与交互本身无硬下限**：`SliderDesc::reduce`（`ergonomics.rs:1738-1740`）与 `SliderDesc::emit_laid_out`（`ergonomics.rs:1778-1782`）均直接 `desc.rect = rect` 使用布局引擎分配的矩形，完全支持任意窄宽度渲染与点击映射。

2. **修改默认行为的全仓影响面**：
   - **`unbound-ui` 内部**：`crates/unbound-widgets/src/catalog.rs:2226`（显式 `ctrl_rect`）、`crates/unbound-app/src/lib.rs:42009, 42552, 45961, 46355, 46424, 46502`（其中 `45961` 传 `Rect::ZERO` 依赖默认固有宽）。
   - **`dunting` 全量受影响调用方（共 17 处，其中 4 处高危窄容器溢出）**：
     - **高危窄容器（父宽 < `160px`）**：
       1. `src/媒体/后台小岛视图.rs:2267-2273`：底栏总音量滑块（父宽 `76px`，溢出 `84px`，直接压住队列按钮 `[≡ 1]`）；
       2. `src/媒体/后台小岛视图.rs:2227-2234`：底栏主进度滑块（父宽 `100px` 紧凑 / `132px` 常规，溢出 `60px / 28px`）；
       3. `src/媒体/后台小岛视图.rs:2751-2758`：多轨抽屉单轨音量滑块（并发模式，父宽 `64px`，溢出 `96px`）；
       4. `src/媒体/后台小岛视图.rs:2861-2868`：多轨抽屉单轨进度滑块（`flex_grow(1.0)` + `min_width: 80px`，在窄抽屉下若可用宽 < `160px` 同样被 `flex_shrink = 0.0` 撑破）。
     - **其余 `Rect::ZERO` / `horizontal` / `vertical` 调用方**：
       - `src/媒体/悬浮播控视图.rs:1505, 1507, 1606, 1803`（垂直音量弹层与进度条）；
       - `src/三维查看视图.rs:2920-2923`（进度滑块）；
       - `crates/dunting-ui-canvas/src/属性浮岛.rs:885-887`（不透明度滑块）；
       - `crates/dunting-ui-settings/src/设置与任务视图/{设置视图_分区.rs:1755, 快捷键分区.rs:273, 设置视图.rs:1033}`（设置页 12 个滑块，依赖 `in_settings_trailing_slot` 或 `160px` 默认宽）；
       - 显式传非零 `Rect`（不受影响）：`src/查看器/多格式视图.rs:1944, 3121`、`src/查看器/嵌入式纯舞台.rs:965, 1410`、`crates/dunting-ui-viewer/src/设置弹窗.rs:1558, 1585, 1719, 1844, 2073, 2088`、`crates/dunting-ui-viewer/src/纹理检视/主控胶囊.rs:706, 743`。
   - **设计约束建议**：参考 `unbound-app` 既有先例 `text_input_fill` / `text_input_sized`（`crates/unbound-app/src/lib.rs:10527-10565`），**不宜直接改小 `SLIDER_DEFAULT_LENGTH = 160.0`**（会破坏无界容器与设置页既有布局），而应提供 `slider_fill` / `slider_sized`（设置 `width: 100% / px(w)`, `min_width: 0`, `flex_shrink: 1.0`）或在 `ViewBuilder::slider` 保持 `160px` 首选宽的同时允许收缩（`min_width: 0`, `flex_shrink: 1.0`）并做全仓回归核验。

---

## 二、`dunting` 双音频引擎分裂与全量覆盖层清单核查

### 2.1 前后台双音频引擎状态机与事件流（图 1 & 图 2 根因实证）

| 维度 | 前景沉浸预览音频引擎 | 后台音频播放小岛引擎 |
| --- | --- | --- |
| **引擎实例** | `self.媒体管线.音频播放后端: RealAudioBackend`（`src/外壳/mod.rs:962`, `src/外壳/子上下文.rs:982`） | `self.媒体管线.后台音频驱动: 后台音频播放器驱动`（`src/外壳/mod.rs:968`, `src/外壳/子上下文.rs:990`，内置 `BackgroundAudioMixer` 软件混音器）+ `self.媒体管线.后台小岛: BackgroundIsland` |
| **播放/暂停/Seek/音量事件流** | 查看器与舞台交互直接调 `音频播放后端.{start_playback, pause_playback, resume_playback, seek_ms, set_volume}`（`查看器.rs:2001-2555, 4023-4044`、`查看器与画布交互辅助.rs:2872-2911`） | 按钮点击走 `指针与点击.rs:1253-1273`（`处理后台小岛单击` → `处理迷你播放器节点点击` → `执行迷你播放器交互指令` → `后台音频驱动.执行视图交互指令` `后台音频播放器.rs:554-653`）；滑块走 `主分派.rs:1779-1787` 每帧 `Tick` 轮询 `轮询迷你播放器滑块与开关`（`后台小岛视图.rs:1063-1219`） |
| **跨引擎联动现状** | 仅通过 `声明前景声源并暂停冲突`（`src/外壳/隐私与后台小岛.rs:52-97`）单向暂停另一方：`查看器音频` 起播时调 `后台小岛.manager.pause_all_for_foreground()` + `mixer.pause_track`（`83-96`）；`后台播放岛` 起播时调 `音频播放后端.pause_playback()`（`64-66`） | **无同曲目状态/进度/播停/音量双向同步**：`执行视图交互指令`（`后台音频播放器.rs:554-653`）只写 `BackgroundAudioMixer` 与 `BackgroundPlaybackManager`，绝不更新 `RealAudioBackend` 或查看器视图快照；仅历史兼容的旧单卡节点（`指针与点击.rs:1312-1395` 的 `row_key + 12/13/14`）及 `处理后台小岛切换播停动作`（`隐私与后台小岛.rs:2150-2191`）仍残留直接操作 `音频播放后端` 的孤立分支 |

1. **图 2「预览停在 `02:00` 暂停而底条在 `01:44` 播放」的精确成因**：
   - 两套引擎对同一音频文件各自维护独立的解码游标与播放状态。当用户先在沉浸预览中播放到 `02:00`，随后由后台小岛播放同一音频（或反之），`声明前景声源并暂停冲突`（`隐私与后台小岛.rs:64-66`）将前景 `RealAudioBackend` 硬暂停在 `02:00`，而 `后台音频驱动` 在 `BackgroundAudioMixer` 中独立从 `01:44` 继续推进，两者既不共享声源句柄，也不回写进度/状态，形成同一首歌的视觉与听觉双态分裂。

2. **点击底条无法控制上方混音抽屉的 4 重叠加成因**：
   - **叠加因 1（Popover light-dismiss + 透传双翻转）**：上方「播放队列与混音」抽屉挂载为 `OverlayEntry::popover(panel_key, capsule_key, panel_rect).with_pass_through_outside_pointer(true)`（`src/媒体/后台小岛视图.rs:2330-2331`）。点击底条（`capsule_key`）落在 `panel_rect` 之外，`unbound-app` 在 `PointerDown` 阶段即触发 `handle_pointer_down_cascade`（`lib.rs:25399-25429`）派发 `AppEvent::OverlayDismissed { node: panel_key }`，`dunting` 的 `浮层退栈中枢.rs:2098-2112` 调 `后台小岛.处理Esc或外部点击()`（`后台小岛视图.rs:1743-1758`）立即收起抽屉；因 `pass_through_outside_pointer = true`，点击穿透到底条的 `[≡ 1]` 按钮后，`Click` 阶段 `toggle_drawer()`（`后台小岛视图.rs:1247`）又会将其二次翻转。
   - **叠加因 2（沉浸预览下 `hit_scrim` Z 序倒挂吞噬事件）**：`window_content_overlay_slot`（`z = 1_020`, `hit_scrim = true`）> 后台小岛（`z = 1_000`），沉浸态下点击底条根本送不到 `处理后台小岛单击`。
   - **叠加因 3（滑块 Tick 轮询基线重置）**：`轮询迷你播放器滑块与开关`（`后台小岛视图.rs:1063-1219`）在控件失挂（抽屉收起/重挂载）时清零 `last_*` 基线，首帧仅对齐不发指令，易吞掉首帧拖动。
   - **叠加因 4（音量滑块布局溢出覆盖点击区）**：`vol_wrap`（`76px`）内的 `160px` 音量滑块溢出 `84px` 盖在 `[≡ 1]` 按钮之上，导致点击队列按钮左侧被滑块截获。

---

### 2.2 `dunting` 全量硬编码 Z 常量、覆盖层通道与 `dep-guard.py` 规则清单

#### A. 硬编码 Z 常量全量账本

| 类别 | 常量/表达式 | 实际 Z 值 | 所属 Band | 源码路径与行号 |
| --- | --- | --- | --- | --- |
| 沉浸预览根 | `覆盖层门户基础Z序` (`WINDOW_CONTENT_OVERLAY_Z_BASE`) | `1_020` | `WindowOverlay` | `crates/dunting-ui-viewer/src/覆盖层状态.rs:73`、`src/外壳/视图构建.rs:1268`、`src/查看器/覆盖层宿主.rs:3426, 3445` |
| 沉浸预览 L4 标题栏 | `PORTAL_Z_BASE + 顶栏Z序` (`1_000 + 704`) | `1_704` | `WindowOverlay` | `src/外壳/视图构建.rs:1630, 1662` |
| 沉浸预览内部层 | `覆盖层门户基础Z序 + 780` | `1_800` | `WindowOverlay` | `src/查看器/覆盖层宿主.rs:6307` |
| 沉浸预览悬浮控件 | `覆盖层悬浮控件层级Z` (`1_020 + 1_980`) | `3_000`（局部 `+20` → `3_020`） | `WindowOverlay` | `crates/dunting-ui-viewer/src/覆盖层状态.rs:79`、`src/查看器/覆盖层宿主.rs:3569, 6644-6922` |
| 沉浸预览鸟瞰导航 | `覆盖层鸟瞰层级Z` (`1_020 + 2_980`) | `4_000` | `WindowOverlay` | `crates/dunting-ui-viewer/src/鸟瞰导航.rs:56, 171` |
| 沉浸预览旋转徽标 | `覆盖层旋转提示徽标层级Z` (`1_020 + 3_980`) | `5_000` | `WindowOverlay` | `crates/dunting-ui-viewer/src/覆盖层状态.rs:83`、`src/查看器/覆盖层宿主.rs:7169` |
| 查看器设置齿轮 | `设置齿轮层级Z` (`1_000 + 4_000`) | `5_000` | `WindowOverlay` | `crates/dunting-ui-viewer/src/设置弹窗.rs:45` |
| 沉浸预览信息面板 | `覆盖层信息面板层级Z` | `30_000` | `Popup` | `crates/dunting-ui-viewer/src/信息面板.rs:32` |
| 查看器设置弹窗 | `设置弹窗层级Z` (`10_000 + 25_000`) | `35_000` | `Popup` | `crates/dunting-ui-viewer/src/设置弹窗.rs:47` |
| PDF 查看器浮件 | `PDF降级横幅/浮动工具岛/浮动抽屉/查找条/加密解锁卡层级Z` | `1_150 / 1_160 / 1_170 / 1_180 / 1_180` | `WindowOverlay` | `src/查看器/多格式视图.rs:107-115`、`src/查看器/pdf左侧抽屉.rs:316, 418` |
| 画布小地图 | `画布小地图层级Z` (`1_020 + 60`) | `1_080` | `WindowOverlay` | `crates/dunting-ui-canvas/src/小地图.rs:29, 139` |
| 单图/三维/画布局部抬升 | `ZBand::WINDOW_OVERLAY_BASE (+ 50)` | `1_000 / 1_050` | `WindowOverlay` | `src/三维查看视图.rs:2214, 2432`、`src/单图查看视图.rs:4815, 4970`、`dunting-ui-kit/src/辅助原语.rs:989, 1052`、`dunting-ui-canvas/src/{属性浮岛.rs:507, 浮岛与菜单.rs:1212, 1762}` |
| 窗内拖拽回退代理 | `ZBand::POPUP_BASE + 160` | `10_160` | `Popup`（**低于 Modal**） | `src/外壳/视图构建.rs:1762, 1988` |
| Flow 带内局部常量 | `融合标题栏停靠挂点层Z序 (100)`、`嵌入式舞台媒体Z基线 (500)`、`嵌入式舞台浮控Z基线 (460)`、`画布隐私锁角标/性能统计 (240/260)`、`覆盖层舞台内提示/浮层 (46/45)`、`单图/多格式/纹理检视 (31..36, 520)` | `10..520` | `Flow` | `停靠交互.rs:54`、`dunting-ui-viewer/src/lib.rs:372-383`、`覆盖层宿主.rs:3225-3227`、`渲染主舞台.rs:333-336`、`单图查看视图.rs:5573, 5712` |

#### B. `WindowContentOverlay` 与 `OverlayEntry` / `OverlayKind` 使用清单

- **`window_content_overlay_slot`**：唯一调用点 `src/外壳/视图构建.rs:1268`（承载全窗沉浸预览覆盖层与画布全窗裁剪）。
- **`OverlayEntry::window_overlay`**（**唯一留存处**）：`src/媒体/后台小岛视图.rs:1832`（`// dep-guard: allow-overlay-window-overlay` 白名单豁免，`z = 1_000`）。
- **`OverlayEntry::popover` / `OverlayKind::Popover`**：`src/媒体/后台小岛视图.rs:2330`（多轨混音抽屉）、`src/媒体/悬浮播控视图.rs:1985`（播放模式菜单）、`src/查看器/覆盖层宿主.rs:7381`、`src/历史面板视图.rs:356`、`crates/dunting-ui-browser/src/镜面速览层.rs:1004, 1068`、以及各 `view.flyout(...)`。
- **`OverlayEntry::menu` / `OverlayKind::Menu`**：`src/外壳/扩展与运维/全局菜单与外观.rs:1049`、`src/外壳/工作区/拖拽视觉与菜单.rs:490`、及 `view.context_menu(...)`。
- **`OverlayEntry::hover_preview` / `OverlayKind::HoverPreview`**：`src/媒体/悬浮播控视图.rs:972`（擦洗缩略图气泡）、标签悬停预览（`src/工作区视图.rs:3387`）。
- **`OverlayEntry::tooltip`**：`src/外壳/鼠标防抖与缩放.rs:715`（`ScaleOSD`）及全站 `tooltip_for(...)`。
- **`view.floating_surface`（`FloatingChrome`）**：`src/三维查看视图.rs:2390, 2413, 2842, 3117`、`src/单图查看视图.rs:4852-5560, 6137`、`crates/dunting-ui-canvas/src/{浮岛与菜单.rs:89, 渲染主舞台.rs:2016, 2087}`、`crates/dunting-ui-browser/src/{筛选浮层与芯片.rs:1299, 菜单与浮层.rs:2658}`、`crates/dunting-ui-viewer/src/纹理检视/主控胶囊.rs:308-345`。
- **`Modal` / `Toast`**：`view.alert_dialog` / `standard_modal`（`src/外壳/视图构建.rs:1703-1707, 1751`）、`view.notice_host`（`src/外壳/视图构建.rs:1687`）。

#### C. `dep-guard.py` 浮层护栏规则与全仓白名单清单

`scripts/dep-guard.py:1990-2400`（`_scan_overlay_ratchet_guards`）共实施 **8 类浮层机械护栏**：
1. `overlay-raw-portal`（`dep-guard.py:2105, 2353`，棘轮上限已清零）：禁裸 `.portal_root()`；全仓白名单 **3 处**（`src/外壳/视图构建.rs:1631` L4 标题栏、`src/查看器/覆盖层宿主.rs:3446` L3 覆盖层宿主、`crates/dunting-ui-viewer/src/鸟瞰导航.rs:1665` 八路手柄）。
2. `overlay-magic-z-index`（`dep-guard.py:2110, 2371`）：禁新增非零魔法整数 `.z_index(N)`（放行 `ZBand::*` 与 `0`）；全仓白名单 **18 处**（均为 `allow-overlay-magic-z`，分布在 `覆盖层宿主.rs:4230`、`鸟瞰导航.rs` 4 处、`幽灵窗快览.rs:2532`、`dunting-ui-browser` 12 处卡片/角标相对叠序）。
3. `overlay-non-unified-chrome`（`dep-guard.py:2118-2155, 2389`）：禁 `FLOATING_ACRYLIC_Z_BASE`、`Token::OVERLAY_BG`、独立 `BackdropRequest` 及浮层手写 `Token::SURFACE_RAISED`；全仓白名单 **5 处**（`allow-overlay-chrome`：`pdf左侧抽屉.rs:428`、`幽灵窗快览.rs:2528`、`条目卡片与列表.rs:2687, 2754`、`工作台增强.rs:3234`）。
4. `overlay-deprecated-popup` / `overlay-deprecated-pill-filter` / `overlay-handwritten-prim-shadow` / `overlay-deprecated-api`（`dep-guard.py:2166-2215`）：零容忍禁用旧弹窗/手写阴影 API。
5. `overlay-magic-shadow`（`dep-guard.py:2233`）：禁 `SurfaceChrome::overlay(...).with_shadow(...)`，须走 `OverlayElevationTier`（豁免标签 `allow-overlay-shadow`，当前 0 处）。
6. `overlay-invalid-popover-anchor`（`dep-guard.py:2274`）：拦截无效 Popover 锚点键（豁免标签 `allow-overlay-popover-anchor`，当前 0 处）。
7. `overlay-transient-window-overlay`（`dep-guard.py:2282-2295`，PR `#2871` 新增）：禁瞬态气泡/菜单使用 `OverlayEntry::window_overlay`；全仓白名单 **1 处**（`src/媒体/后台小岛视图.rs:1831` `// dep-guard: allow-overlay-window-overlay`）。
8. `overlay-anchored-window-overlay`（`dep-guard.py:2335`）：禁 `FlyoutDesc::anchored` 降级为 `WindowOverlay`/`FloatingChrome`（豁免标签 `allow-overlay-anchored-kind`，当前 0 处）。
