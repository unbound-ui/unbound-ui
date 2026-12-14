# ADR-0108：检查器轻量真 3D 爆炸视图渲染管线、无锁三轨交互与双通道射线契约

- **状态**：已采纳（2026-12-13）
- **关联工单**：`unbound-ui/unbound-ui#1541`（父 Spec）、`#1546`（本文档工单）；上游裁决 `#1537`、`#1538`、`#1539`
- **关联 ADR**：ADR-0062、ADR-0093、ADR-0103
- **编号说明**：父 Spec `#1541` 原规划顺延编号为 `0107`，因 `#1508` 已先期合入 `ADR-0107`，按 `ADR-FORMAT.md` 顺延定号为 `ADR-0108`。

## 背景

在排查多层容器嵌套、毛玻璃浮层、弹窗遮挡关系以及透明布局壳误拦截事件时，传统 2D 检查器仅能呈现平面边界框，无法直观揭示界面在逻辑层叠维度上的空间前后关系，也难以在不打断应用活态交互的前提下同时旋转视角与检视节点。

与此同时，`unbound-ui` 已在 **ADR-0093** 中确立了“通用 2D 桌面 UI 框架与外部 3D 渲染生态单向无环解耦”的架构边界。因此，检查器爆炸视图必须在**绝不引入外部 3D 引擎、场景图或 PBR 依赖**、**零扩容核心 2D 渲染数据结构**、且**关闭态严格零 CPU/GPU/显存开销**的前提下，直接复用 `unbound-gpu` 现有 SDF 图元流水线实现高帧率（60fps+）、高清晰度的主窗口原地活态真 3D 爆炸视图。

## 决策

### 1. 架构定位与 ADR-0093 边界兼容

- 本特性严格限定为**检查器内部的图元级轻量真 3D 透视投影路径**，不引入任何外部 3D 引擎、网格资产、材质/光照系统或通用 3D 控件，不修改 `CustomViewport` / `CustomViewportPass` v2 宿主契约，与 **ADR-0093** 的单向无环解耦边界完全兼容。
- **关闭态严格零开销**：爆炸视图未启用（含退出过渡动画收敛归零后）时，不得编译 3D 管线、不得分配或上传 `ExplodedLayerBuf` / `ExplodedViewParamsBuf`，不得改动常规 2D 着色器（`uber.{vert,frag}`、`cull.comp`、`indirect.comp`）或 `Router` 常规 2D 拾取热路径，且必须强制解冻 `Freeze Frame` 并清零跨帧锁面状态。

### 2. 路线 A 真 3D 渲染管线、零扩容侧表与单帧 3D/2D 双段录制

- **按需懒编译着色器变体**：在 `unbound-gpu` 新增图元级轻量 3D 着色器变体 `exploded_uber.{vert,frag}`、`cull_exploded.comp` 与 `indirect_single.comp`，同步签入编译产物并完成着色器注册，仅在首次启用爆炸视图时懒编译。
- **零扩容数据契约与紧凑侧表**：严格保持 64B `GpuPrimitiveInstance` 与 128B `PushConstants` 字节布局零改动。通过图形 Pass 空闲的 `scratch_bda` 传入 `ExplodedViewParamsBuf` BDA（包含 Reverse-Z `mat4 view_proj`、`vec3 cam_pos`、`float z_spacing`、`float dist_quant_scale`、`uint flags`、`uint visible_layer_min`、`uint visible_layer_max`、`uint64_t layer_table_bda`），并以独立紧凑侧表 `ExplodedLayerBuf`（每图元 `u32`：低 16 位 `layer_index`、高 16 位预留 `node_flags`）承载逻辑层号；无树元数据的纯 GPU 单测场景由 CPU 侧对 `z16` 去重排名填充同一侧表作为保底回退。
- **透视画质与标量梯度抗锯齿**：`exploded_uber.vert` 直接在 2D UI 平面构造图元四角并乘 `view_proj` 投影至 `z = layer * z_spacing + z_epsilon`，移除 2D 屏幕 AABB 反算与整数物理像素网格对齐；局部/世界插值量取消 `noperspective` 改为透视校正插值；SDF 与圆角抗锯齿统一升级为真实标量场梯度模长 `max(length(vec2(dFdx(sd), dFdy(sd))), 1e-5)`，并对无阴影图元施加微小几何外扩余量。
- **单帧 3D/2D 双段录制与 Scissor 隔离**：
  1. **段 1（3D 爆炸段 `[0..exploded_3d_count)`）**：覆盖宿主 UI 图元、Canvas 图元、降级毛玻璃 3D 代理图元、语义舞台暗场底板、可选 `Layer Wireframe`、3D `world_space_highlights` 与独立原生 OS 浮窗 3D 线框占位；依次执行 `cull_exploded` → 8 趟稳定 LSD 基数排序 → `indirect_single` → `exploded_uber`，并设置对外扩整数物理像素取整的硬件 `vkCmdSetScissor` 严格裁剪至 `host_content_vp`；
  2. **段 2（2D 屏幕叠加段 `[exploded_3d_count..total)`）**：覆盖 DevTools 停靠抽屉、爆炸视图双胶囊 HUD、2D 投影信息标签与 F9 覆盖层；复用既有 2D `cull` → 8 趟基数排序 → `indirect` → `uber_normal`（`clear_first = false`，全窗口 2D 空间），保证调试界面与标签水平锐利不失真。
- **完整 64 位距离+层内序排序键与单 Run 间接压缩**：
  - `cull_exploded` 剔除 `visible_layer_min..=visible_layer_max` 范围外层与视锥外图元，按相机法向距离 `dz = abs(z_world - cam_pos.z)` 计算 16 位降序 `dist_key`，构造完整 64 位排序键 `[63..48: dist_key 16 | 47..32: z16_eff 16 | 31..29: sub_eff 3 | 28..0: order_eff 29]`；背面观察视角下对 `z16`、`sub`、`order` 同步按位取反，确保 360° 正反视角透明混合均满足严格 Painter's Order；
  - `indirect_single` 仅查找首个 `SENTINEL` 输出单条 `VkDrawIndirectCommand`，彻底绕开既有 2D `indirect` 按 `key >> 36` 分段与 `MAX_RUNS = 16` 静默丢层限制；
  - `exploded_uber` 关闭 `depth_test` 与 `depth_write` 并跳过 `opaque_core` 预 Pass，同时保持 Reverse-Z 投影矩阵约定以预留后续 3D 辅助几何体协同能力。

### 3. 层级深度压实与五类特殊元素降级契约

- **零布局开销侧表与非空压实**：布局后单次发射循环直接读取 `NodeData.depth` 与 `z_base`（归类为 5 段 `ZBand`：`Flow < WindowOverlay < Popup < Modal < TopMost`），同步记录 `prim_layers`、`canvas_prim_layers` 与 `region_layers`（完整覆盖 `BoxSurface` 与 `BoxOutline`）。每帧对实际发射了图元或命中区的有序元组 `(ZBand_rank, z_base_tier, node.depth)` 去重压实为连续层号 `0..N`，并在相邻 `ZBand` 切换边界额外插入 `+1` 个 `z_spacing` 空档。绝不硬截断层号；初次进入或 `Reset` 时按 `max_initial_stack = 640px` 自适应缩放初始 `z_spacing`（手动调滑块后尊重滑块值）；支持 `ExplodedGroupingMode::{TreeDepth, ZBandOnly}`（默认 `TreeDepth`）。
- **五类特殊元素与辅助视觉契约**：
  - **嵌套 `Clip`**：轴对齐图元在 3D 投影前做 2D 平面 AABB 夹紧，片元阶段基于透视校正坐标对 `c.aabb` / `rounded0` / `rounded1` 做解析 SDF 裁剪；
  - **解析阴影**：默认完整保留，在参数标志中提供 `EXPLODED_FLAG_HIDE_SHADOWS` 一键降级开关；
  - **毛玻璃（Backdrop Blur）**：跳过多段切分与全屏 Dual-Kawase 模糊，CPU 侧将每条 `BackdropRequest` 降级转换为同层半透明圆角代理图元；
  - **`CustomViewport`**：零改动直采既有 Bindless 纹理槽并维持单级 mip 双线性采样，提供 `freeze_custom_viewports` 帧率保护开关；
  - **`WebView2` 与独立原生 OS 浮窗**：`WebView2` 随常规宿主表面图元直接参与 3D 分层；独立 OS Popup 窗口在一期不做跨 HWND/WGC 纹理劫持，于主窗对应 `Popup` 层补发半透明 3D 线框占位；
  - **焦点框、舞台衬底与层线框**：控件焦点框随本体携带 `exploded_layer` 天然参与 3D 分层；3D 段最底层渲染基于 `unbound_theme::Token` 衍生的语义舞台暗场底板；默认关闭的 `Layer Wireframe` 复用 3D 描边矩形渲染非空层边界框（`ZBand` 边界加强对比）。

### 4. 无锁三轨并行仲裁、双通道射线求交与跨帧锁面

- **无锁三轨并行与双开关解耦**：
  - **默认无锁态**：左键点击/拖拽/双击与命中宿主可滚动区的普通滚轮经 3D 射线逆投影直达宿主 `Router` 与 `scroll_areas`；相机手势插在 2D HUD 预拦截之后、`Router` 之前——右键拖拽（位移 `> 3.0px` 旋转并吞噬配对 `pointer_up`，`<= 3.0px` 放行宿主）或 `Alt + 左键拖拽` 旋转，中键拖拽或 `Shift + 右键拖拽`（`> 3.0px` 平移，`<= 3.0px` 保留既有检查）平移，`Ctrl/Cmd + 滚轮` 或指向 3D 空白背景的普通滚轮缩放；默认开启非阻断 3D 悬停高亮（独立于 2D `pick_mode`，关闭态严禁触发非 Pick 悬停高亮），`Alt + 左键单击` / `Shift + 右键单击` 直接定位 Elements 树；
  - **双开关解耦**：`Lock Camera` 冻结全部相机手势并将右键/中键/滚轮 100% 归还宿主；既有 `Pick Mode` 冻结宿主点击专心拾取元素；
  - **非侵入键盘仲裁**：禁止全局劫持单字母键；全局仅绑定 `Ctrl/Cmd+Shift+E` 与 `Alt+R`，单键 `R` 仅在 DevTools 非文本输入焦点生效，`Esc` 严格礼让宿主弹窗后依次退出 `Pick Mode` 与爆炸视图。
- **统一双通道射线求交（`ExplodedRaycastResolver`）**：
  - 与渲染段严格共享同一份压实层表、`ExplodedGroupingMode`、`visible_layer_min..=max`、`z_spacing` 与相机视线方向（正面降序、背面升序），输出宿主本地坐标 `host_p_2d` 与全窗口坐标 `win_p_2d = host_p_2d + host_offset`（消除 Left 停靠错位）；
  - **宿主通道**仅测非 `DEBUG_LAYER` 的 `HitRegion`（透明布局壳天然穿透），`Router` 在爆炸视图下刷新 Hover 必须经该解析器重算；
  - **检查器通道**自近向远逐层联合判定 `HitRegion` 与实际发射可见图元且通过有效 `clip` 校验的节点 `world_rect`（`Pick Mode` 全无可见命中时回退最近容器）。
- **跨帧锁面（`captured_exploded_layer`）与掠射角保护**：
  - 统一维护 `captured_exploded_layer: Option<u16>` 与 `last_valid_locked_host_pos: Option<Vec2>`，覆盖 `Router` 捕获、`reduce_pointer` 托管拖拽（滚动条/滑块/分栏）与 `DragSessionArbitrator` 活跃拖拽；拖拽期间仅与起始平面 `z = L_0 * z_spacing` 求交，`pointer_up` 后清零并刷新全平面 Hover，且所有异常取消路径（`cancel_pointer`、`handoff_pointer_to_outbound_drag`、失焦、`CaptureLost`、退出爆炸视图）必须强制清零；
  - 单平面求交前置校验 `|ray_dir.z| >= 1e-3 && t > 0.0` 并将交点钳制在 `host_content_vp` 外扩 `±2x` 缓冲带内，奇异态安全沿用 `last_valid_locked_host_pos`；近侧面死区抑制新发起宿主点击。

### 5. 混合高亮、双胶囊 2D HUD、Freeze/过滤与过渡/高 DPI 契约

- **3D/2D 混合高亮与 Elements 树双向联动**：将检查器高亮拆分为 3D `world_space_highlights`（注入 `z_target + epsilon`，支持 Selected + Hover 双目标同显与 `1.5–2.0px` 高对比边线）与 2D `screen_space_labels`（单焦点防遮挡浮标，含 `组件名 W×H · L{layer} · {ZBand}`，锚定目标 3D 四角经 `view_proj` 投影后的 2D 屏幕外接框顶/底边）。Elements 树行悬停同步 3D 高亮，单击保持视角不动，双击或点击“聚焦”平滑移动相机对准目标层，画布快捷拾取自动展开定位树节点。
- **独立于 `if docked` 门控的双胶囊 2D HUD**：发射于 2D 调试段（`DEBUG_LAYER = 255`、`EXPLODED_HUD_KEY_BASE`、`Z = 65_150..=65_199`），遵循 Fluent 2 Compact 规范与 `unbound_theme::Token` 语义令牌（顶栏 `32px` 主控胶囊 + 底栏 `28px` 开关与提示条，宿主内容区宽 `< 720px` 时收拢次要开关至溢出菜单）。其 2D 预拦截、吞噬与拖拽捕获必须移出 `if docked` 门控之外，保障 `Undocked` 模式下 100% 可用；任何含滚动区的弹出面板必须显式声明 `ScrollPersistence::Ephemeral`（**ADR-0062**）。
- **轨道相机、`Persp`/`Ortho` 无缝切换、Freeze Frame 与层过滤**：
  - 逻辑像素空间轨道相机默认锚定 `host_content_vp.center()`，`fov_y = 35°`、Yaw `360°`、Pitch `[-85°, +85°]`、Zoom `[0.25x, 4.0x]`、Pan 钳制 `±1.5x`、`Z` 间距 `[0.0, 96.0] px`（默认 `1.0px`、`Shift` `0.5px`）；`Persp`↔`Ortho` 按等效视距 `cam_dist * tan(fov_y / 2)` 零跳变切换（正交射线 `ray_dir = -cam_forward`）；内置 `Iso (32°, 24°)`、`Top (0°, 0°)`、`Side (75°, 0°)` 与 `Reset`；
  - `Freeze Frame` 锁定当前 3D 图元、层级侧表、`HitRegion` 与检查器快照，暂停宿主输入转发与 `CustomViewport` 刷新，保留相机、拾取、树联动与层过滤并展示 `FROZEN` 语义徽章，退出爆炸视图自动解冻；支持 `visible_layer_min..=max` 层范围过滤与一键 `Solo` 单层隔离，渲染与射线同步剔除。
- **过渡动画、`reduced-motion` 与高 DPI 稳定性**：
  - 进入/退出/预设/`Reset`/聚焦统一采用 `220ms` Ease-Out-Cubic 缓动，收敛至阈值后立即停止重绘调度（严守 **ADR-0103** 零空闲自激重绘）；`prefers_reduced_motion() == true` 时一律 0ms 瞬切终态；
  - 全量相机参数与射线求交严格限定在逻辑像素空间，仅在硬件 `vkCmdSetScissor`（外扩整数物理像素取整防分数缩放 1px 裁边）与 `view_proj` 映射至物理 NDC 时应用 `scale_factor`；`ScaleFactorChanged` 与 Resize 保持相机、冻结与过滤状态零漂移，仅重算视口中心与宽高比。

## Considered Options

- **路线 B（分层离屏 RT + 3D 纹理平面合批）**：25 层 1440p 需 `368–737 MB` VRAM（4K 达 `829 MB–1.66 GB`）与 `> 737 MB/帧` 离屏带宽，且导致 SDF 与字形二次光栅化重采样模糊闪烁，核显无法守住 60fps+；予以否决。
- **扩容 64B `GpuPrimitiveInstance` 或借用 `Transform`/`ClipNode`/`Payload` 塞入 `layer_index`**：64B 缓存行与 32 位 flags 已全满，且并非所有图元均独占上述结构，扩容将直接污染常规 2D 热路径带宽与显存；予以否决。
- **将 `dist_key` 塞入既有 2D `indirect` 的 `key >> 36` 高位或覆盖 `z16`**：前者超过 16 层即触发 `MAX_RUNS = 16` 静默丢层，后者破坏同层 `z16` 相对遮挡序导致复合控件闪烁；予以否决。
- **开启硬件深度写入或保留 `opaque_core` 作为主排序机制**：UI 图元普遍含 1px SDF AA 边缘、字形、阴影与半透明表面，先写深度会造成黑边与混合顺序颠倒；予以否决。
- **在爆炸视图下继续运行全屏 Dual-Kawase 毛玻璃或将 2D DevTools/HUD 并入 3D Pass**：全屏 2D 模糊在 3D 透视下几何与光学双失效且超出 `MAX_BACKDROP_TIERS = 4`；2D 调试层进入 3D 会导致抽屉、HUD 与标签倾斜失真；予以否决。
- **默认“左键旋转 + 显式解锁交互”模态设计**：违背无锁同时旋转、检查与操作宿主控件的核心诉求，增加频繁切换模式的心智负担；予以否决。
- **检查器在 3D 沿用 2D“全树 `HitRegion` 优先再回退 `world_rect`”两阶段拾取**：会导致近处无热区静态卡片被远处底层按钮抢走悬停高亮，破坏所见即所得；予以否决。
- **硬限偏航/俯仰在 `±65°` 以规避掠射角**：废除 360° 背面观察能力，改为单平面求交奇异阈值保护与俯仰 `[-85°, +85°]`；予以否决。
- **单目标高亮覆盖或 Elements 树单击自动飞镜**：悬停其他层时会丢失已选中节点的 3D 空间锚点，单击自动飞镜会打断用户当前观察视角；予以否决。
- **将 HUD 2D 拦截塞入 `if docked` 分支或全局劫持单字母键**：前者导致 `Undocked` 模式下 HUD 失效穿透，后者破坏活态宿主文本输入；予以否决。
- **砍掉 `Ortho`、预设视角、`Freeze Frame`、`Solo`/层过滤、过渡动画、舞台衬底或 `Layer Wireframe`**：这些能力复用既有矩阵、侧表与描边图元成本极低，缺失会显著削弱像素对齐核查、瞬态浮层调试与空间辨识效率；予以否决。

## Consequences

- **性能与内存红线**：20–30 层、数千图元场景下旋转与调间距可稳定保持 60fps+，`ExplodedRaycastResolver` 单次求交 `< 0.5ms`，紧凑侧表每 5,000 图元仅约 `20 KiB`，且关闭爆炸视图时零额外开销、零 2D 热路径回归。
- **架构纪律守护**：严格维持 **ADR-0093**（零外部 3D 依赖与单向无环边界）、**ADR-0103**（过渡收敛停帧与冻结静止零自激重绘）与 **ADR-0062**（HUD 弹出滚动区显式声明 `ScrollPersistence::Ephemeral`），且全部 HUD 与辅助视觉严格使用 `unbound_theme::Token` 适配浅色/深色/高对比度三主题。
- **一期范围边界**：独立原生 OS 浮动 Popup 窗口在一期仅提供 3D 线框占位，不做跨 HWND/WGC 实时纹理贴图投影；按组件类型、文本、正则或样式属性的多维复杂过滤查询留待二期扩展。

## Amendment（工单 #2322：图层树、同色背景归并与逐层只读清单）

### 6. 图层可解释性与逐层导出

- **同色纯背景层归并**：新增加压层分析（`unbound-app/src/exploded_layers.rs`），逐层统计图元数、是否仅含不透明背景表面（面积覆盖率 ≥ `0.60` 且无渐变/棋盘/内阴影）、背景主色填充键（主题令牌号或 `0x8000_0000` 直接 RGBA）。相邻层若同为纯背景且填充键一致，则判定为冗余背景层并折叠进下层；HUD 弹出菜单新增 `Merge Same BG` 开关（默认开启），关闭后保留逐层原貌。归并同时重写 `prim_layers` / `canvas_prim_layers` / `region_layers` / `node_layers` / `active_layers` / `zband_boundary_layers` / `popup_layer`，保证 GPU 渲染、HUD 层数与 3D 射线求交 100% 同源。该项直接回答“多层背景一个颜色”是真重复还是爆炸视图叠加失真，并给出可视化归并手段。
- **图层树（Layers Tree）**：视觉与层过滤弹出菜单在既有 5 行开关之后追加 `Merge Same BG` 开关与逐层行（眼睛可见性开关 + 主色色块 + 省略截断标签 `L{layer} · {组件名} · {n}p` + `Solo` 按钮），行数随压实层数动态增长并在既有 `Ephemeral` 滚动区内滚动。逐层隐藏通过紧凑侧表高 16 位 `EXPLODED_NODE_FLAG_HIDDEN` 生效（`cull_exploded` 既有单图元隐藏标记，零着色器改动），隐藏层同时从 `ExplodedRaycastResolver` 的可见层列表中剔除，避免“看不见却点得中”。
- **逐层只读清单（Agent / 开发者共用）**：`AppRuntime::exploded_layer_manifest()` / `exploded_layer_manifest_json()` 输出 `dunting.exploded-layers.v1` 稳定 JSON（层号、ZBand、树深、图元/节点计数、隐藏态、背景判定、主色、代表节点名与语义路径），零磁盘 I/O、零额外帧。下游宿主（如 dunting）通过原生控制面 `app.*` 扩展 `app.exploded_layers` 读取清单、`app.exploded_layer_visibility` 切换逐层可见性；配合既有 `/screenshot` 即可由脚本或 Agent 逐层导出 PNG（dunting 提供 `scripts/export-exploded-layers.py` 一键导出 `layers.json` 与逐层 `layer-XX.png`），开发者亦可在 HUD 中手动逐层隐藏查看。

### 边界与验收

- 关闭爆炸视图时 `layer_infos` / `hidden_layers` 立即清空，零 2D 热路径开销；分析仅在爆炸视图激活时执行，且不复制整张宿主图元表。
- 单测覆盖：`crates/unbound-app/src/exploded_layers.rs`（归并判定、侧表重写、隐藏标志、清单 JSON）、`crates/unbound-devtools/tests/exploded_layers_2322.rs`（动态行内键解码、可见性/Solo/归并热区、HUD z 区间）。
