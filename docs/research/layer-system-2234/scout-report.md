# 双仓只读侦察报告：层级/覆盖层架构缺陷与 `dunting` 实证分析

- **侦察日期**：2026-12-18
- **侦察范围**：
  - `unbound-ui/unbound-ui`（本地 `/home/spark/workspace/unbound-ui`，`HEAD = bbd6d1ee`，重点审计 `df9af464` / `#2197` / `#2207`）
  - `DuntingProject/dunting`（本地 `/home/spark/workspace/dunting`，`HEAD = e4dda5e8`，重点审计 `ae7810fc` / `#2871`）
- **约束遵守**：全程只读调研，未修改任何源码，未在沙盒执行 `cargo`/`just` 本地编译测试。

---

## 一、`unbound-ui` 底层层级与覆盖层架构现状

### 1.1 五段 `ZBand` 与 8 类 `OverlayKind` 契约

1. **五段式 `ZBand` 区间**（`crates/unbound-abi/src/desc.rs:345, 365-473`，`GLOSSARY.md:815`，`docs/adr/0060-unified-overlay-surface-channel-and-z-band-invariants.md`）：
   - `ZBand::Flow`：`0..=999`（`FLOW_MAX = 999`，严格低于 `PORTAL_Z_BASE = 1_000`）
   - `ZBand::WindowOverlay`：`1_000..=9_999`（`WINDOW_OVERLAY_BASE = 1_000`，`WINDOW_OVERLAY_MAX = 9_999`；`ZBand::stride()` 声明为 `50`，但运行时 `overlay_layer_z` 实际采用 `WINDOW_OVERLAY_STRIDE = 128`）
   - `ZBand::Popup`：`10_000..=49_999`（`POPUP_BASE = 10_000`，`ZBand::stride = 200`，运行时 `LAYER_STRIDE = 1_000`）
   - `ZBand::Modal`：`50_000..=59_999`（`MODAL_BASE = 50_000`，`ZBand::stride = 500`，运行时 `LAYER_STRIDE = 1_000`）
   - `ZBand::TopMost`：`60_000..=64_999`
     - 低子带 `60_000..=61_999`：`Toast`、`HoverPreview`、拖拽代理等
     - 高子带 `62_000..=64_899`：`Tooltip`（步距 `100`）
     - 保留区 `64_900..=64_999`：`INSPECTOR_Z = 64_999`
   - **DevTools 专用层**（`docs/migrations/2026-12-17-surface-backdrop-capability-and-devtools-z-layer.md`）：`DevToolsZLayer` 显式映射至 `65_200..=65_535`。

2. **8 类 `OverlayKind` 与交互策略**（`crates/unbound-widgets/src/overlay.rs:1032-1121`，`docs/adr/0126-unified-overlay-architecture-and-floating-surface.md`）：
   - 枚举变体：`FloatingChrome`、`WindowOverlay`、`Popover`、`Menu`、`HoverPreview`、`Tooltip`、`Toast`、`Modal`。
   - `is_non_blocking()` = `FloatingChrome | WindowOverlay | HoverPreview | Tooltip | Toast`（不抑制 Tooltip、不抢焦、不拦截兄弟滚轮）。
   - `light_dismiss()` = `Popover | Menu | Tooltip`（点击外部触发级联轻关闭）。
   - `escape_closes()` = `Popover | Menu | Modal`（按 `Esc` 逐层退栈）。

3. **两套并行挂载通道与 Z 值分配**（`crates/unbound-app/src/lib.rs:12545-12858`，`crates/unbound-app/src/window_content_overlay.rs:19`）：
   - **通道 A：`ViewBuilder::overlay_layer`（入 `OverlayStack`）**：
     - `overlay_layer_z(FloatingChrome | WindowOverlay, stack_idx)` = `1_000 + stack_idx * 128`（上限钳制于 `9_872`）。
     - `overlay_layer_z(Popover | Menu, stack_idx)` = `10_000 + stack_idx * 1_000`。
     - `overlay_layer_z(Modal, stack_idx)` = `50_000 + stack_idx.min(8) * 1_000`。
     - `effective_overlay_z`（`lib.rs:12575-12633`）沿 `parent_overlay` 链向上追踪最多 16 层，确保子浮层 `effective_z >= parent_z + 1_000`（封顶 `TOP_MOST_TOOLTIP_MAX = 64_899`），用于支持 `Modal -> Popover/Menu` 抬升。
   - **通道 B：`ViewBuilder::window_content_overlay_slot` / `window_content_overlay`（走 Hub，**不入 `OverlayStack`**）**：
     - 硬编码基址 `WINDOW_CONTENT_OVERLAY_Z_BASE = PORTAL_Z_BASE + 20 = 1_020`（`window_content_overlay.rs:19`）。
     - 仅调用 `self.overlays.register_hub_overlay_with_escape(...)`，不向 `OverlayStack` 推入条目。
     - 当 `opaque_occludes_background = true` 时，在 `z = 1_020` 发射全窗不透明 `BoxSurface` 且附带 `hit_scrim: true`（`lib.rs:12811-12830`）。

4. **近期 Commit `df9af464`（`#2197` / `#2198` / `#2199` / PR `#2207`，81 文件 `+2693/-351`）做了什么**：
   - 引入 `SurfaceContext::supports_backdrop`（不支持时将 Acrylic 自动降级为 Solid）、`#[must_use]` 约束 `ResolvedSurfaceChrome`、以及类型化 `DevToolsZLayer`（`65_200..=65_535`）。
   - 在 Portal 域（`z_base >= 1_000`）确立原子 Z 包络 `[z_base, z_base + 63]`，为 `FlyoutBatchInput` 增加 `anchor_effective_z` 自动抬升（`>= max(10_000, anchor_effective_z + 128)`），为 `WindowOverlay`/`FloatingChrome` 引入单调步距 `128`。
   - 新增 `OverlayStackAudit` 每帧 4 项不变量校验，并在 `scripts/check_overlay_hygiene.py` 新增 3 条静态卫生规则。
   - **未触及的根问题**：仍将 `WindowContentOverlay`（沉浸全窗覆盖层）与 `FloatingChrome`/`WindowOverlay`（全局常驻浮岛）混放在同一个 `ZBand::WindowOverlay (1_000..=9_999)` 内，且保持 Hub 与 `OverlayStack` 双轨割裂。

### 1.2 四条核心运行时管线顺序

| 管线 | 源码位置 | 排序 / 裁决规则 |
| --- | --- | --- |
| **绘制顺序（Paint Order）** | `crates/unbound-gpu/src/sort.rs:13-64` | 64 位 `SortKey` 位布局：`layer[63:56]` \| `barrier[55:40]` \| `variant[39:36]` \| `z[35:8]` \| `sub[7:0]`，GPU OneSweep 基数排序升序执行画家算法（`z` 越大越晚绘、盖在上面）。 |
| **命中测试顺序（Hit-Test Order）** | `crates/unbound-input/src/hit.rs:27-34, 347-349, 442-476` | `HitRegion::rank(index) = (self.layer, self.z, self.order, index)`，其中 `PORTAL_LAYER = 2`、`DEBUG_LAYER = 255`；`pick()` 取 `max_by_key`。左键 `PointerDown` 阶段（`crates/unbound-app/src/lib.rs:25394-25468`）先执行 `peek_outside_cascade` + `handle_pointer_down_cascade`（关闭所有 `light_dismiss` 且点击不在其子树内的弹层，派发 `AppEvent::OverlayDismissed`），再执行 Modal 拦截（阻止命中 `effective_z < top_modal_z` 的节点）。 |
| **键盘焦点 / Esc 路由** | `crates/unbound-app/src/overlay_manager.rs:190-214, 382-410, 643-691, 905`；`input_arbiter.rs:373` | `handle_escape_outcome_with_filter` **优先**检查 `self.hub.dismiss_top_on_escape_outcome`（即 `WindowContentOverlay` 等 Hub 注册层），其次逆序扫描 `self.stack.entries()`（跳过 Hub 项）。Modal 通过 `register_focus_trap_on_open` 建立焦点陷阱，并由 `top_modal_node()` 与 `InputArbiter::allows_a11y_target` 屏蔽模态下层焦点与无障碍目标。 |
| **DevTools 3D 爆炸图** | `crates/unbound-app/src/exploded_view.rs:66-150`；`docs/adr/0111-inspector-exploded-view-3d-pipeline.md` | `RawLayerTag::sort_key(TreeDepth) = (zband_rank(z_band), z_base, depth)`；`compact_exploded_layers` 将其压实为连续层号 `0..N`，每跨越一个 `ZBand` 边界额外插入 `+1` 视觉层距。 |

### 1.3 为何当前底层无法表达「大层级（Tier）+ 层内局部排序」

业务侧真实期望的宏观层级序为：
> **常规内容（Flow） < 沉浸预览（ImmersivePreview） < 全局浮岛（GlobalIsland） < 模态弹窗（Modal） < 模态内弹窗/菜单/提示（ModalChild Popup/Menu/Tooltip）**

当前底层存在 **4 处结构性矛盾**，导致应用层反复踩坑：
1. **单带混装与天然倒挂**：`ZBand::WindowOverlay (1_000..=9_999)` 同时承载「沉浸全窗内容覆盖层」（`WindowContentOverlay` 起步 `1_020`，应用内部子层还占据 `3_000`/`4_000`/`5_000`）与「全局浮岛」（`OverlayKind::WindowOverlay`/`FloatingChrome` 起步 `1_000 + stack_idx * 128`）。当全局浮岛位于栈底（`stack_idx = 0`）时，其 `z_base = 1_000` **严格小于**沉浸预览的 `1_020` 及内部控件 `3_000..5_000`，形成必然倒挂。
2. **双轨注册割裂（Hub vs `OverlayStack`）**：`WindowContentOverlay` 只注册进 Hub，不进入 `OverlayStack`，导致 `OverlayStack` 既无法感知沉浸预览占用的 Z 跨度（`1_020..5_000`），也无法在 `Esc` 退栈、点击穿透、模态屏蔽上统一仲裁。
3. **绝对 Z 魔数与自动 Z 分配互踩**：缺少「大层级（Tier/Band）+ 层内相对局部 Z（Local Offset / Sub-layer）」的二维模型，应用层被迫在沉浸预览内硬编码绝对 Z（如 `3_000`、`4_000`、`5_000`、`30_000`、`1_704`），直接侵占同带或其他带的自动分配空间。
4. **锚点归属与轻关闭耦合过死**：`Popover` 挂载在 `WindowOverlay` 浮岛上时，点击浮岛本体（即 `Popover` 的 `anchor` 控件）落在 `panel_rect` 之外，`handle_pointer_down_cascade` 仍判定为「外部点击」并立即触发 `OverlayDismissed`，除非框架层面支持「关联宿主/锚点子树豁免轻关闭」。

### 1.4 `unbound-ui/unbound-ui` 治理与验证规则要点

- **`docs/agents/issue-tracker.md`**：
  - 统一使用 GitHub Issues（`gh` CLI + `node .agents/skills/setup-matt-pocock-skills/scripts/gh-issue-ops.mjs`）；严禁将需求写死在本地临时文档。
  - 标题规范：Spec 为 `spec(<scope>): <标题>`，拆解子任务为 `<type>(<scope>): [i/N] <标题>`。
  - 状态机：GitHub Project 原生 `Status`（`Backlog` → `Todo` → `In progress` → `In review` → `Done`），必须使用原生 Sub-issues 与 Blocked-by 关系 API，并通过 `verify-issue` / `verify-spec` 门禁。
- **`.agents/skills/verify-routing/SKILL.md`**：
  - 当环境命中云端无编译沙盒（`PENGJ_CLOUD_SANDBOX=1` 或 `<= 2` 核 / `<= 4GiB` RAM）时，**严禁本地运行 `cargo`/`just`**。
  - 编译、单测与视觉/门禁验证必须路由至远端执行面：优先 Dagu（PC1 Windows+WSL2 热机，严禁干扰交互桌面），其次云端 DevBox（`devbox sync-exec`）、GitHub Actions（`ci-ctl.py`）或私有 `ci-worker`。

---

## 二、`dunting` 具体缺陷实证（对照 3 张截图）

### 2.1 缺陷 1（图 1 & 图 2）：外部底部控制条无法控制上方「播放队列与混音」面板 / 预览音频，且音量滑块与队列按钮 `1` 重叠

对照截图 1（`image_f8e40f.png`）与截图 2（`image_f8e4b1.jpg`），实证存在 **三条叠加根因**：

1. **根因 1A（图 1：点击底部控制条触发 `Popover` 轻关闭，打断/关闭上方「播放队列与混音」抽屉）**：
   - 底部控制条 `capsule_key` 挂载为 `OverlayEntry::window_overlay(capsule_key, geom.胶囊矩形)`（`src/媒体/后台小岛视图.rs:1832`，`z_base = 1_000`）。
   - 上方「播放队列与混音」抽屉 `panel_key` 挂载为 `OverlayEntry::popover(panel_key, capsule_key, panel_rect).with_pass_through_outside_pointer(true)`（`src/媒体/后台小岛视图.rs:2330-2333`，`z_base = 10_000`，`light_dismiss() == true`）。
   - 当用户点击或拖动底部控制条时，点击点位于 `panel_rect` 之外。`unbound-app` 在左键 `PointerDown` 阶段执行 `handle_pointer_down_cascade`（`crates/unbound-app/src/lib.rs:25394-25429`），直接将点击判为 `panel_key` 的「外部点击」并派发 `AppEvent::OverlayDismissed { node: panel_key }`。
   - `dunting` 的 `src/外壳/工作区/浮层退栈中枢.rs:2098-2112` 收到该事件后调用 `后台小岛.处理Esc或外部点击()`（`src/媒体/后台小岛视图.rs:1743-1758`），立即将 `view_mode` 从 `多轨抽屉` 退回 `完整迷你条`（收起上方抽屉）。
   - 此外，底部进度/音量滑块的值回读依赖 `主分派.rs:1779-1787` 的 `Tick` 轮询调用 `轮询迷你播放器滑块与开关(...)`，若首帧按下即触发轻关闭或焦点/重挂载抖动，拖动指令极易丢失或被重置。

2. **根因 1B（图 2：沉浸预览下全窗幕布 Z 序盖过底部小岛吞噬点击 + 前后台双音频后端割裂）**：
   - **命中被遮挡**：在全窗沉浸音频预览态，`window_content_overlay_slot`（`src/外壳/视图构建.rs:1268`）发射的 `全窗沉浸预览覆盖层` 在 `z = 1_020` 带有全窗 `hit_scrim: true`（`unbound-app/src/lib.rs:12811-12830`），其 `z = 1_020` **大于** `后台音频播放小岛` 的 `z = 1_000`。由 `HitRegion::rank`（`hit.rs:347-349`）可知，点击屏幕底部的后台小岛区域会被 `z = 1_020` 的沉浸预览幕布优先拦截，事件根本送不到底部的 `后台音频播放小岛`！
   - **双音频引擎无双向同步**：沉浸音频预览操控的是前景 `self.媒体管线.音频播放后端: RealAudioBackend`（`src/外壳/mod.rs:962`、`src/外壳/事件归约/指针与点击.rs:1326-1387`、`src/外壳/事件归约/查看器与画布交互辅助.rs:2872-2911`），而后台小岛操控的是独立的 `self.媒体管线.后台音频驱动`（`src/外壳/事件归约/主分派.rs:1768-1771`、`src/外壳/隐私与后台小岛.rs:1870-2130`）。两者仅通过 `声明前景声源并暂停冲突`（`隐私与后台小岛.rs:1-420`）做单向冲突暂停，没有同曲目控制权绑定与进度同步——这直接解释了图 2 中同一首《カルマ (feat. 初音ミク)》上方沉浸预览停在 `02:00 / 03:05`（暂停态）而下方小岛仍在 `01:44 / 03:05`（播放态），外部控制条无法操控上方预览音频。

3. **根因 1C（图 1 布局与命中重叠：音量滑块向右溢出覆盖队列按钮 `[≡ 1]`）**：
   - `src/媒体/后台小岛视图.rs:2267-2273` 为总音量滑块构造外包容器 `let vol_wrap = RawNodeDesc::container().width(Dim::px(76.0));`（未设置 `NodeFlags::CLIP`），内部调用 `vw.slider(键_迷你条总音量滑块(key_base), SliderDesc::horizontal(self.master_volume, 0.0, 1.0).with_step(0.02))`（此时 `SliderDesc.rect` 为 `Rect::ZERO`）。
   - 然而 `unbound-ui` 的 `SliderDesc::intrinsic_size`（`crates/unbound-widgets/src/ergonomics.rs:1704-1709`）规定：当 `self.rect.width() <= 0.0` 时，返回固有宽度 `crate::slider::SLIDER_DEFAULT_LENGTH = 160.0`（`crates/unbound-widgets/src/slider.rs:35`）！
   - 结果：`160px` 宽的音量滑块从 `76px` 宽的 `vol_wrap` 向右溢出 `84px`，其蓝条右端与圆形拇指直接压在紧邻的队列按钮 `[≡ 1]`（`键_迷你条展开抽屉按钮`，`后台小岛视图.rs:2276-2291`）左侧之上，与截图 1 肉眼所见像素级吻合。

---

### 2.2 缺陷 2（图 2 & 图 3）：3D 爆炸图层级错乱与 `ae7810fc`（`#2871`）复盘

1. **当前精确 Z 序账本（倒挂实证）**：
   - `后台音频播放小岛`（`src/外壳/视图构建.rs:1742` → `src/媒体/后台小岛视图.rs:1832`）：`OverlayEntry::window_overlay` → `stack_idx = 0` → **`z_base = 1_000`**（`ZBand::WindowOverlay`）
   - `全窗沉浸预览覆盖层`（`src/外壳/视图构建.rs:1268` → `src/查看器/覆盖层宿主.rs:3422-3450, 3496`）：`window_content_overlay_slot` → **`z_base = 1_020`**（`WINDOW_CONTENT_OVERLAY_Z_BASE`，含红色模糊音频氛围背景层与全窗 `hit_scrim: true`）
   - 沉浸预览 L4 标题栏控制区（`src/外壳/视图构建.rs:1622-1662`）：`WorkspaceZLayer::TitleBarControls (704)` + `PORTAL_Z_BASE (1_000)` → **`z = 1_704`**
   - 沉浸预览悬浮控件（`crates/dunting-ui-viewer/src/覆盖层状态.rs:79`、`src/查看器/覆盖层宿主.rs:3569, 6644`）：`覆盖层悬浮控件层级Z = 1_020 + 1_980` → **`z = 3_000`**
   - 沉浸预览鸟瞰导航卡（`crates/dunting-ui-viewer/src/鸟瞰导航.rs:56`）：`覆盖层鸟瞰层级Z = 1_020 + 2_980` → **`z = 4_000`**
   - 沉浸预览旋转徽标（`crates/dunting-ui-viewer/src/覆盖层状态.rs:83`）：`覆盖层旋转提示徽标层级Z = 1_020 + 3_980` → **`z = 5_000`**
   - 后台小岛「播放队列与混音」抽屉（`src/媒体/后台小岛视图.rs:2330`）：`OverlayEntry::popover` → **`z_base = 10_000`**（`ZBand::Popup`）
   - 沉浸预览悬浮信息面板（`crates/dunting-ui-viewer/src/信息面板.rs:32`、`src/查看器/覆盖层宿主.rs:6622`）：`覆盖层信息面板层级Z` → **`z = 30_000`**（`ZBand::Popup`）

2. **对照图 3（`image_f93746.png`，`3D · 21L`）**：
   - Elements 树根下并列挂着：`主窗口根容器 <Window> #WindowRoot`、`全窗沉浸预览覆盖层 <Overlay> #ImmersivePreviewOverlay`、`后台音频播放小岛 <OverlayLayer> #OverlayLayer`。
   - 由于 `exploded_view.rs:66-150` 按 `(zband_rank(WindowOverlay)=1, z_base, depth)` 排序，`z_base = 1_000` 的 `后台音频播放小岛` 被严格排在 `z_base = 1_020` 的巨大红色模糊背景幕布**后方**（图 3 左侧为背景幕布正面、波形与悬浮控件，右侧被幕布隔开在背面的就是小岛），与图 2 中小岛被幕布吞噬点击的缺陷同源。

3. **近期 Commit `ae7810fc`（PR `#2871`，Wave 3）复盘**：
   - 改动范围（4 文件）：将 `src/媒体/悬浮播控视图.rs` 的擦洗缩略图气泡改为 `OverlayEntry::hover_preview`、播放模式菜单改回 `Popover`；清理 `crates/dunting-ui-browser/src/菜单与浮层.rs` 的标签筛选 HUD；并在 `scripts/dep-guard.py` 收紧 `window_overlay` 守卫。
   - **为何问题仍在**：`ae7810fc` 直接在 `src/媒体/后台小岛视图.rs:1831` 添加了 `// dep-guard: allow-overlay-window-overlay` 白名单豁免，继续让后台小岛停留在 `OverlayEntry::window_overlay`（`z = 1_000`），完全未解决「全局浮岛（`1_000`）低于沉浸预览覆盖层（`1_020..5_000`）」的底层 Band 缺失与双轨注册矛盾。

---

### 2.3 `dunting` 全量层级实体盘点

| 预期大层级（目标 Tier） | 组件 / 实体名称 | 源码路径与行号 | 当前挂法与实际 Z |
| --- | --- | --- | --- |
| **沉浸预览层** | 全窗沉浸预览覆盖层（Space 预览 / 音频沉浸舞台 / 画布全窗裁剪） | `src/外壳/视图构建.rs:1268, 1585-1610`；`src/查看器/覆盖层宿主.rs:3426, 3445, 3496` | `window_content_overlay_slot`（Hub，不入栈），`z_base = 1_020` + 全窗 `hit_scrim` |
| **沉浸预览内子层** | 预览悬浮播控 / 左右切图 / 顶条 / 导航条 | `crates/dunting-ui-viewer/src/覆盖层状态.rs:79`；`src/查看器/覆盖层宿主.rs:3569, 6644` | 硬编码 `.z_index(3_000)`（落在 `WindowOverlay` 带） |
| **沉浸预览内子层** | 预览鸟瞰导航卡 | `crates/dunting-ui-viewer/src/鸟瞰导航.rs:56, 3095` | 硬编码 `z_index = 4_000` |
| **沉浸预览内子层** | 预览旋转提示徽标 | `crates/dunting-ui-viewer/src/覆盖层状态.rs:83` | 硬编码 `z_index = 5_000` |
| **沉浸预览内子层** | 沉浸预览 L4 原生标题栏与窗口三键 | `src/外壳/视图构建.rs:1622-1662` | Raw `.portal_root()`（dep-guard 豁免）+ `z = 704 / 1_704` |
| **沉浸预览内弹层** | 悬浮信息面板（属性 / 标签） | `crates/dunting-ui-viewer/src/信息面板.rs:32, 1877`；`src/查看器/覆盖层宿主.rs:6622` | `view.flyout` + 硬编码 `30_000`（`Popup` 带） |
| **页面内悬浮面** | 无限画布悬浮工具岛 / 面板 / 小地图 | `crates/dunting-ui-canvas/src/浮岛与菜单.rs:89`；`渲染主舞台.rs:2016, 2087` | `view.floating_surface`（`FloatingChrome`，`1_000 + idx*128`） |
| **页面内悬浮面** | 3D 查看器悬浮扩展条 / 播控 / 遮蔽卡 | `src/三维查看视图.rs:2390, 2413, 2842, 3117` | `view.floating_surface`（`FloatingChrome`） |
| **页面内悬浮面** | 单图查看器标签/徽标/顶条/切图/导航条 | `src/单图查看视图.rs:4852-5560, 6137` | `view.floating_surface`（`FloatingChrome`） |
| **页面内悬浮面** | 文件浏览器悬浮筛选条 / 标签过滤 HUD | `crates/dunting-ui-browser/src/筛选浮层与芯片.rs:1299`；`菜单与浮层.rs:2658` | `view.floating_surface`（`FloatingChrome`） |
| **页面内悬浮面** | 纹理检视主控胶囊 / 徽章 | `crates/dunting-ui-viewer/src/纹理检视/主控胶囊.rs:308-345` | `OverlayEntry::floating_chrome` + `overlay_layer` |
| **全局浮岛层** | 后台音频播放小岛（胶囊 / 完整迷你条） | `src/外壳/视图构建.rs:1742`；`src/媒体/后台小岛视图.rs:1832` | `OverlayEntry::window_overlay`（dep-guard 豁免），**`z = 1_000`（被沉浸预览压在下面）** |
| **全局浮岛子弹层** | 后台小岛「播放队列与混音」多轨抽屉 | `src/媒体/后台小岛视图.rs:2330-2333` | `OverlayEntry::popover`（`z = 10_000`，外部点击触发轻关闭） |
| **瞬态弹层 / 菜单** | 镜面速览层（Loupe Quick Peek） | `crates/dunting-ui-browser/src/镜面速览层.rs:1004, 1068` | `OverlayEntry::popover` + `overlay_layer`（`Popup` 带） |
| **瞬态弹层 / 菜单** | 浏览器筛选 / 工作台 / 面包屑 / 元信息 / 查看器设置 Flyout | `crates/dunting-ui-browser/src/{分组与轮播,工作台增强,筛选浮层与芯片,菜单与浮层}.rs`；`dunting-ui-viewer/src/设置弹窗.rs:1068` | `view.flyout`（`Popup` 带） |
| **瞬态弹层 / 菜单** | 全局菜单、浏览器/画布/设置页右键菜单 | `src/外壳/扩展与运维/全局菜单与外观.rs:1049, 1057`；`src/外壳/视图构建.rs:1692-1702`；`dunting-ui-{browser,canvas,settings}` | `OverlayEntry::menu` / `view.context_menu`（`Popup` 带） |
| **瞬态弹层 / 菜单** | 历史面板、窗口内快捷浮层 | `src/外壳/视图构建.rs:1690-1691` | 无焦点原生浮层（先于菜单挂载） |
| **模态弹窗层** | 统一模态单栈（Confirm/Input/关窗/删除/归档/权限/打开策略/文件冲突）、缺失资产清理、文件占用检查、未知字段详情、分类/迁移确认弹窗 | `src/外壳/视图构建.rs:1703-1707, 1751`；`src/外壳/文件浏览/打开策略弹窗视图.rs:129`；`dunting-ui-settings/src/{分类工作台视图/弹窗与工具,迁移工作台视图,迁移撤销视图,未知字段弹窗视图}.rs` | `view.alert_dialog` / `standard_modal`（`Modal` 带 `50_000..=59_999`） |
| **顶层反馈 / 提示** | `NoticeHost`（Toast 四轨通知 + 历史抽屉）与 `TaskHud` | `src/外壳/视图构建.rs:1687`；`dunting-ui-settings/src/设置与任务视图/隐私与安全分区.rs:1408` | `view.notice_host`（`Toast` / `TopMost` 低子带 `60_000..=61_999`） |
| **顶层反馈 / 提示** | 悬浮播控擦洗缩略图气泡 | `src/媒体/悬浮播控视图.rs:972-973` | `OverlayEntry::hover_preview`（`TopMost` 低子带） |
| **顶层反馈 / 提示** | `ScaleOSD` 矢量缩放浮标 | `src/外壳/视图构建.rs:1710`；`src/外壳/鼠标防抖与缩放.rs:713-715` | `OverlayEntry::tooltip`（`TopMost` 高子带 `62_000..=64_899`） |
| **顶层反馈 / 提示** | 全站控件 `Tooltip` | 各视图 `tooltip_for(...)` | `OverlayKind::Tooltip`（托管于 `TopMost` 高子带） |
| **拖拽幽灵 / 反馈** | 原样拖拽快照复合体与 `DragFeedbackHud`（跨窗 `GhostPurpose::DragProxy` 或窗内回退） | `src/外壳/视图构建.rs:1758-1818` | 独立透明代理窗；窗内回退硬编码 `ZBand::POPUP_BASE + 160 = 10_160`（**低于 Modal 且可能被高栈 Popup 遮挡**） |

### 2.4 `DuntingProject/dunting` 治理规则与关键 ADR

- **`docs/agents/issue-tracker.md`**：沿用与 `unbound-ui` 一致的 GitHub Issues + `gh-issue-ops.mjs` 工作流与原生状态机/Sub-issues/Blocked-by 契约；额外强调 Windows 符号链接/目录联接下脚本执行异常（`exit 0` 但空 stdout 视为失败）须按真路径执行。
- **核心关联 ADR**：
  - `docs/adr/0017-m3-conventional-pages-and-overlay-contracts.md`：常规页面投影与窗内弹层基础契约。
  - `docs/adr/0032-audio-waveform-background-island-and-power.md`：音频波形金字塔、三态后台迷你播放器（胶囊/迷你条/多轨混音抽屉）与软件混音总线契约。
  - `docs/adr/0034-multi-format-viewer-quick-peek-and-avoidance-hud.md` & `docs/adr/0049-viewer-layered-avoidance-and-idle-auto-hide.md`：多格式查看器、Quick Peek、分层避让引擎（`AvoidanceLayerId`）与悬浮 Chrome 静止自动隐藏。
  - `docs/adr/0060-floating-fluent-canvas-chrome-and-draggable-avoidance.md`：无限画布全悬浮 Fluent 浮岛与拖动优先避让。
