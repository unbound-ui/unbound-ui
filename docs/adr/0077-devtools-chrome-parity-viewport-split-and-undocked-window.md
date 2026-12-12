# ADR 0077: DevTools Chrome 级体验对齐、顶层视口切分与独立原生窗口架构

## 状态

已采纳（2026-12-05）

## 背景

在内置可视化 UI DevTools（ADR-0074、ADR-0075）投入实际桌面应用调试后，围绕字形渲染精度、窗口布局遮挡、多窗口检查与交互深度仍存在五项核心缺口：

1. **文本塑形字重丢失导致字距错位**：`AppRuntime` 在为 `PerformanceMonitor` 与 DevTools 构造文本塑形闭包时，仅调用 `TextStyle::sized(size * scale)` 而未写入 `style.weight = weight`，导致 HarfBuzz 塑形阶段按常规字重（`400`）计算步进，而 `GlyphCache::quads_for` 按粗体/半粗体光栅化，造成加粗标题与标签出现字符粘连或重叠。
2. **遮挡式 Overlay 与脆弱的 `top_inset` 避让**：旧版停靠面板直接覆盖绘制在宿主内容上方，并依赖宿主手工上报 `top_inset` 避让自定义标题栏，不仅遮挡右侧/底部业务控件，还会造成标题栏区域与下方抽屉的视觉台阶割裂。
3. **缺少 Chrome 风格四态停靠与独立原生窗口**：仅支持 `Right`/`Bottom` 两种宿主内嵌停靠，无法切换至 `Left` 停靠或弹出具备原生装饰、可跨屏拖拽的 `Undocked` 独立窗口，也缺乏多窗口场景下的 1-to-1 独立窗口绑定与目标窗口切换能力。
4. **交互与实时调试覆写不完整**：缺少 Elements 树方向键键盘导航、`Ctrl+F` 搜索聚焦与 `Enter`/`Shift+Enter` 匹配跳转、Styles 样式过滤输入框、实时节点隐藏（`H` 键 / 右键隐藏）、强制伪状态覆写（`:hover` / `:active` / `:focus` / `:disabled`）、事件录制暂停/清空/分类过滤以及 120 帧滚动性能历史遥测。
5. **布局偏好无法持久化**：宿主应用缺少统一的布局快照导出/恢复入口，无法在重启后恢复用户的停靠方向、面板尺寸、分割比例与诊断叠层开关。

## 决策

1. **严格对齐塑形与光栅化字重**：
   - 在 `AppRuntime` 的 `PerformanceMonitor`、停靠 DevTools 与独立 DevTools 文本塑形闭包中，统一为 `TextStyle` 显式写入 `style.weight = weight`，确保塑形步进与字形光栅化 100% 同字重。
2. **顶层视口切分（Top-Level Viewport Split）替代遮挡式 Overlay**：
   - `AppRuntime` 独立维护完整窗口逻辑视口 `full_viewport`，每帧在执行 `app.view()` 与 `layout_pending()` 之前调用 `DevToolsState::content_viewport(full_viewport)` 计算安全内容区 `content_vp`，并将 `self.ctx.viewport` 设为 `content_vp.size`，使宿主完整树（含自定义标题栏、菜单栏与工作区）在剩余视口内自然重排。
   - 当 `dock == DevToolsDockSide::Left`（`content_vp.origin.x > 0.0`）时，在布局完成后统一对宿主图元、硬件裁剪节点、后景区域、滚动区、挂载控件矩形与命中热区施加 `+content_vp.origin` 平移，并在派发指针事件至宿主前减去 `content_vp.origin`；DevTools 面板自身始终使用完整窗口坐标 `(0, 0, full_w, full_h)`。
   - 当 `dock == DevToolsDockSide::Undocked` 时，宿主恢复 100% 完整视口且不再发射面板图元与面板热区，仅在宿主画布保留高亮/布局线框/命中热区叠层。
   - 保留 `set_devtools_top_inset` 公开方法签名作为向后兼容记录，不再影响面板顶层全高切分。
3. **Chrome 风格独立原生窗口 `DevToolsWindowSurface` 与单/多窗协调**：
   - 新增 `crates/unbound-app/src/devtools_window.rs` 实现 `DevToolsWindowSurface`：复用宿主同一份 `Arc<Gpu>`（同 `VkDevice`），独立持有原生窗口的 `Surface`、`Swapchain`、`Renderer`、`AtlasSet`、`TextEngine` 与 `GlyphCache`，采用标准原生窗口装饰（默认 `960x640`、最小 `480x360`、标题 `"DevTools - <target_title>"`）。
   - `AppRuntime` 暴露 `devtools_wants_undocked_window`、`take_devtools_target_switch_request`、`set_devtools_target_windows`、`render_undocked_devtools_frame`、`render_undocked_devtools_primitives` 与 `handle_undocked_devtools_window_event`，通过独立的 `devtools_undocked_router` 实现独立窗口渲染与输入闭环。
   - 单窗 `WindowedRunner` 按需创建/销毁单个 `Option<DevToolsWindowSurface>`，独立窗口关闭仅关闭 DevTools 而不影响主应用窗口。
   - 多窗 `MultiWindowCoordinator` 维护按目标宿主 `WindowId` 1-to-1 索引的 `devtools_windows` 映射表，实时同步存活标准窗与幽灵窗列表（标注 `is_ghost`），禁止 `Ghost` 窗口内部开启停靠 DevTools，在宿主关闭时级联销毁绑定的独立 DevTools 窗口，并支持通过目标切换请求将 `DevToolsWindowSurface` 平滑迁移绑定至新目标窗口。
4. **全量交互闭环、实时调试覆写与布局快照持久化**：
   - `Inspector` 事件历史容量扩至 `200`，尊重 `events_paused` 暂停写入，并支持 `clear_events()` 清空历史；每帧采集宿主命中热区矩形填充 `DevToolsSnapshot::hit_region_rects`，并调用 `record_perf_frame` 记录帧耗时、布局耗时、渲染耗时、热区数与字形数。
   - `layout_pending` 阶段接入实时覆写：对 `hidden_nodes` 及其后代子树跳过图元与热区发射；通过 `effective_control_state` 将 `forced_states`（`:hover` / `:active` / `:focus` / `:disabled`）实时叠加到控件 `ControlState`。
   - 补齐树方向键导航、`Ctrl+F`、`H`、`Enter`/`Shift+Enter`、`Escape` 分层退栈、`Ctrl+V` 粘贴与 `style_filter` 独立焦点隔离，完整处理全部新增 `DevToolsAction` 与右键 `ToggleHideElement`。
   - 在 `unbound-widgets`、`unbound-app`、`unbound-ui` 重导出 `DevToolsLayoutSnapshot`、`DevToolsTargetWindow`、`ForcedPseudoStates`、`PseudoStateKind`、`DevToolsEventFilter`、`DevToolsPerfStats`，并在 `AppContext` 与 `AppRuntime` 暴露 `devtools_layout_snapshot` / `apply_devtools_layout_snapshot`。

5. **停靠与独立窗共享的显存检视元数据底座对齐（联动 ADR-0083）**：
   - 停靠面板与 `DevToolsWindowSurface` 独立窗口在消费 VRAM 检查器快照与零拷贝预览时，统一以 `unbound-gpu::vram_inventory` 导出的 `vram_format_is_single_channel_r8` / `vram_format_needs_linear_source` 为格式判定单一真源，读取外部纹理的真实 `vk::Format` 与通过 `Renderer::upload_external_texture_labeled` 注入的资源标签，并以 `VideoSurfaceManager` 逐帧递增的 `content_generation` 驱动视频纹理预览刷新，消除停靠与独立窗两侧的格式误判与同分辨率视频预览停滞。

## 权衡与后果

- **正面**：彻底消除粗体文本字距错位与停靠面板遮挡宿主内容的问题；支持与 Chrome DevTools 一致的四态停靠与独立原生窗口跨屏调试；实时隐显与伪状态覆写在不修改业务代码的前提下即可验证控件各交互态。
- **约束**：独立 DevTools 窗口与宿主共享 `VkDevice` 但各自维护独立 `AtlasSet` 与 `GlyphCache`，避免跨窗口字形图集竞争；左侧停靠的坐标平移统一收敛于 `AppRuntime` 帧尾与指针入口，业务应用无需感知停靠偏移。
