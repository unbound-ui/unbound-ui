# ADR-0078: 统一图标系统、8 大图标形态抽象与物理像素光栅化管线

**Date**: 2026-12-05
**Status**: Accepted
**Related**: [#742](https://github.com/unbound-ui/unbound-ui/issues/742), [#743](https://github.com/unbound-ui/unbound-ui/issues/743), [#744](https://github.com/unbound-ui/unbound-ui/issues/744), [#745](https://github.com/unbound-ui/unbound-ui/issues/745), [#746](https://github.com/unbound-ui/unbound-ui/issues/746), [#749](https://github.com/unbound-ui/unbound-ui/issues/749)

## 背景与问题

在 `unbound-ui` 完成核心渲染管线与 WinUI 3 控件对齐后，图标子系统暴露出五处结构性割裂与视觉质量瓶颈：

1. **硬编码 `ShellIcon` 难以缩放且存在几何重叠畸变**：
   - `crates/unbound-widgets/src/shell.rs` 中的 `ShellIcon`（93 个变体）累计长达约 2,575 行手工拼接的 `RoundedRect` / `Curve` 硬编码像素偏移（例如 `ShellIcon::Refresh` 写死 `c.x ± 4.42` 与 6 条 `PrimType::Curve`），无法随任意逻辑尺寸与 DPI 比例均匀缩放。
   - 在 `16×16 @ 100% DPI` 下，6 条曲线在衔接处产生 **24 px 曲线重绘叠加**（含 **6 px** 三曲线叠加），导致接头鼓包、Alpha 过饱和与明显糊边。
2. **多套图标抽象并存与死代码冗余**：
   - 旧 3 变体 `WidgetIcon` 与 `button.rs` / `menu.rs` / `address_bar.rs` 等 22 个控件中的双字段（`shell_icon` + `widget_icon`）并存；
   - `crates/unbound-widgets/src/image.rs` 存在平行的 66 变体 `IconId` / `IconPack` / `IconDesc`，且 `lib.rs` 将 `FontIconDesc` 定义为 `IconDesc` 的假别名；
   - `crates/unbound-vector/src/icons.rs`（`MaterialIcon` 32 + `FileTypeIcon` 22）全仓零调用；`crates/unbound-ui/src/icon.rs` 与 `crates/unbound-app/src/icon.rs` 存在字节级重复的 `AppIcon` 与 4 份重复 PNG 资产。
3. **5 个 WinUI 3 图标控件为硬编码占位实现**：
   - `PathIcon`（硬编码菱形 + 折线）、`BitmapIcon`（硬编码 2×2 色块）、`ImageIcon`（硬编码太阳圆 + 双矩形）、`AnimatedIcon`（硬编码 3 根横线）及 `SymbolIcon`（未接入 `TextCtx::shape_symbol_glyph` 且缺少确定性矢量回退）总计约 1,065 行占位绘制代码，无法承载真实图标渲染。
4. **缺少全形态统一模型与高分屏像素级锐利管线**：
   - 桌面应用同时需要内置线性/实心语义矢量图标、任意 SVG（单色/原彩/双语义变量）、SVG Path、系统/自定义图标字体、单色遮罩或原彩位图、Win11 菜单风格双色分层图标、操作系统运行时原生图标以及支持 `reduced_motion` 的动态矢量图标；亟需统一的数据抽象、物理像素光栅化图集与严格的版权合规边界。

## 决策

以**零兼容层原子替换**为原则，彻底移除旧 `ShellIcon`、`IconId`/`IconPack` 平行体系、5 个占位图标实现与重复代码，建立基于独立纯 CPU 光栅化 crate、零着色器改动双图集契约与 8 大图标形态的统一图标系统。

### 1. 新建独立纯 CPU Crate：`crates/unbound-icons`

- **架构分层与无环依赖**：
  - 不将 SVG 光栅化塞入 `unbound-vector`、`unbound-asset`（均被底层 `unbound-gpu` 依赖）或 `unbound-text`（专职文本塑形与字形缓存）。
  - 新建纯 CPU、零 GPU 依赖的 `crates/unbound-icons`，仅依赖 `unbound-math`、`unbound-vector`、`rustc-hash`、`resvg` 与 `tiny-skia`，支持全平台无头单元测试；上游由 `unbound-widgets`、`unbound-app` 与 `unbound-ui` 逐层消费，严格满足工作区 DAG 无环约束。
- **最小依赖与宽松许可**：
  - 锁定 `resvg = { version = "0.50", default-features = false }`（MSRV 1.85，与工作区对齐）与 `tiny-skia = { version = "0.12", default-features = false, features = ["std", "simd"] }`。
  - 关闭 `text`、`system-fonts`、`memmap-fonts`、`raster-images`、`svgz`、`cli` 等重型默认特性，避免引入 `fontdb`/`rustybuzz`/`memmap2` 等冗余树。
  - 零 C/C++ FFI，相对现有 `Cargo.lock` 仅净新增 **17 个纯 Rust 轻量 crate**；`resvg 0.50` / `usvg 0.50` 采用 **`Apache-2.0 OR MIT`** 许可，`tiny-skia 0.12` / `tiny-skia-path 0.12` 采用 **`BSD-3-Clause`** 许可，与本仓库 `MIT OR Apache-2.0` 完全兼容且无弱传染性风险。

### 2. 零 GLSL 着色器改动的双图集契约（`IconAtlas`）

完全复用 `unbound-gpu` 现有管线与 `uber.vert` / `uber.frag`（**0 行 GLSL 修改**），遵循 ADR-0049 在每窗 `AtlasSet` 中划定独立高位层段，避免与 `GlyphCache`（`0..8`）及 `AssetHub` 冲突：

| 图标类别 | 目标图集与层段 | Vulkan 格式 | 发射图元 | 显存预算（软 / 硬） | 核心特性 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **单色图标**（`FluentIcon` / 单色 SVG / `PathIcon` / 单色 `BitmapIcon`） | `u_atlas_r8[56..64]`（`base_layer = 56`） | `R8_UNORM`（1 B/px） | `PRIM_GLYPH` | 8 MiB (2 页) / 32 MiB (8 页) | 提取 `px[3]` 覆盖率；主题、Hover/Pressed、Accent 切换仅改语义 `Token`，**0 µs 重光栅化** |
| **双色 / 分层图标**（`LayeredIconSource` / `DuotonePreset` / 双语义 SVG） | `u_atlas_r8[56..64]`（`DuotoneLayer(u8)` 分层槽位） | `R8_UNORM` × N | 同矩形按 Z 序 2+ `PRIM_GLYPH` | 同上（2 层 2 B/px，仅为 RGBA8 一半） | 每层独立绑定语义 `Token` 与 `opacity`，主题与 Accent 切换同样 **0 µs 重光栅化** |
| **多色与系统图标**（多色 SVG / 原彩 `BitmapIcon` / `ImageIcon` / `SystemIcon`） | `u_atlas_rgba[40..48]`（`base_layer = 40`） | `R8G8B8A8_UNORM`（4 B/px） | `PRIM_IMAGE`（`Token::NONE`） | 32 MiB (2 页) / 128 MiB (8 页) | 自动执行 `srgb_to_linear`；上传前做**反预乘直通 Alpha** 与**单趟 Alpha 外扩（1-Pass Alpha Bleeding）**；静止态 `NEAREST` 1:1 锐利，动画态切 `BILINEAR` 无黑晕 |

- **严禁多色图标走 `PRIM_GLYPH_COLOR`**：`uber.frag` 中非 MSDF 的 `PRIM_GLYPH_COLOR` 跳过 `srgb_to_linear()` 且不支持 `NEAREST`/`BILINEAR` 动态滤波切换，会导致 `B8G8R8A8_SRGB` 目标双重伽马发白；多色与系统图标统一走 `PRIM_IMAGE`。
- **物理像素对齐与 1px Padding**：
  - 按 `phys = (logical * scale_factor).round().max(1.0)` 光栅化（单边上限 `512 px`，超大图像走 `AssetHub` 外部纹理槽 `48..560`）。
  - 槽位分配 `(phys_w + 2, phys_h + 2)`，R8 外框填 `0x00`，RGBA8 外框经 8-邻域 1-Pass Alpha Bleeding 填 `(dilated_rgb, 0)`；UV 严格指向有效内容区，静止对齐时 CPU 侧对齐原点与物理尺寸，保证 1:1 纹素与屏幕像素中心重合。
- **缓存键与跨 DPI LRU**：
  - `IconCacheKey { source_hash: u64, phys_w: u16, phys_h: u16, mode: IconRasterMode }` 以物理像素而非 `scale_factor` 索引，天然支持跨 DPI 同物理尺寸复用（如 `16dp@150%` 与 `24dp@100%` 共享 `24×24`）。
  - 复用 Shelf + `FreeRect` 合并 + 帧代际 LRU；DPI 切换时不整表清空，旧尺寸随帧自然老化并按软预算平滑回收，仅 `DeviceLost` 时清空重建。

### 3. 8 大主流图标形态统一抽象与控件升级

统一收敛至 `IconSource`、`IconVariant`（`Regular` / `Filled`）、`IconRenderOptions` 与单槽位 `WidgetIcon::{None, Source(IconSource)}`，提供 `UiCanvas::icon` / `UiCanvas::icon_with_options` 统一绘制入口，并将 6 个 WinUI 3 图标控件（`SymbolIconDesc`、独立新建 `FontIconDesc`、`PathIconDesc`、`BitmapIconDesc`、`ImageIconDesc`、`AnimatedIconDesc`）全部接入真实发射器（保持 24 态图元数恒定与 AccessKit 无障碍契约）：

1. **内置语义矢量（`FluentIcon`）**：收录约 110–130 个高频 UI 语义变体（合并去重旧 `ShellIcon`/`IconId`/`MaterialIcon`），基于 MIT `Fluent UI System Icons` `20×20` 光学视口构建期静态路径表，零运行时 XML 解析开销；`FluentIcon::Refresh` 采用规范 `arrow_clockwise_20_regular` 单路径彻底修复旧版畸变。
2. **SVG 图标（`SvgIconSource`）**：支持 `SvgData::{Static, Owned, Asset}` 与 `SvgColorMode::{Monochrome, Multicolor, SemanticTokens { primary, accent }}`（纯色双语义 SVG 拆分为 2 个 R8 遮罩实现零重光栅化）。
3. **矢量路径图标（`PathIconSource`）**：接收标准 SVG `d` 字符串、`view_box` 与 `PathPaint::{Fill, Stroke, FillAndStroke}`（含 `FillRule` / `LineCap` / `LineJoin`），经 `unbound-icons` 物理像素光栅化至 R8 图集。
4. **系统符号与自定义图标字体（`SymbolIconSource` & `FontIconSource`）**：`Symbol` 枚举映射 WinUI 3 常用码位与确定性 `FluentIcon` 回退；`FontIconSource` 支持 `FontIconFamily::{SystemSymbol, Custom}` 与 `overlay_layers: Vec<FontIconLayer>` 双层叠色字形，统一走 `TextCtx::shape_symbol_glyph` 按物理缩放光栅化，非 Windows 或字体缺失时自动回退至 `FluentIcon` 确保零豆腐块。
5. **位图与图像图标（`BitmapIconSource` & `ImageIconSource`）**：统一承载 `IconImageData::{ExternalTexture, Asset, InlineRgba, InlinePng}`；`BitmapIconSource` 对齐 WinUI 3 `show_as_monochrome`（默认 `true`，提取 Alpha 覆盖率走 R8 随主题着色，`false` 保持原彩），`ImageIconSource` 支持 `ObjectFit` 始终原彩渲染。
6. **分层 / 双色语义图标（`LayeredIconSource` & `DuotonePreset`）**：支持 2+ 独立图层（`IconLayer`）按 `IconLayerColor::{Foreground, Accent, Token}` 与独立 `opacity`/`offset`/`scale` 叠绘；内置 8 组 Win11 资源管理器/导航风格双色预设（`NavigationPane`、`PreviewPane`、`DetailsPane`、`CompactView`、`ItemCheckboxes`、`FileNameExtensions`、`HiddenItems`、`FolderAccent`），全部基于 MIT Fluent 拆层或原创几何。
7. **平台原生系统图标（`SystemIconSource`）**：支持 `SystemIconKind::{Stock(StockIconId), FileExtension, FilePath}`；Windows 运行时在 `crates/unbound-platform/src/win32_icon.rs` 通过公开 Win32 API 按需提取 RGBA8 像素并立即释放句柄，非 Windows、无头测试或调用失败时确定性回退至对应 `FluentIcon`。
8. **动态 / 状态矢量图标（`AnimatedIconSource`）**：内置 8 种真实矢量动画预设（`RefreshSpin`、`SyncSpin`、`Spinner`、`ChevronRotate`、`CheckmarkDraw`、`Pulse`、`MenuToBack`、`MenuToClose`），圆弧类预设统一采用 `primitive::arc_stroke` 解析圆弧直绘并按光学尺寸比例缩放线宽，受 `progress` 与 `reduced_motion` 控制（`reduced_motion` 下循环类停在首帧、状态切换类在 `0.5` 处离散跳变终态且保持图元数恒定）。

同步在 Showcase 新增 `PageId::Icons`（归属 `CategoryId::Design`，`PageTemplate::Workshop`），提供全局控制条与 8 大图标形态实时交互教程，并同步升级 6 个存量图标组件详情页。

### 4. PC1 Windows 11 24H2 实机原型量化验证（#745）

在 PC1 真机（Windows 11 24H2 `Build 26100.9711`，Intel Core i5-14600KF，Release 禁用 sccache，200 次迭代均值）完成了端到端量化验证：

- **编译与依赖开销**：`resvg 0.50.0` + `tiny-skia 0.12.0` 独立冷编译 **4.49 s**，净新增 17 个纯 Rust crate，零 C/C++ FFI。
- **物理像素光栅化耗时（均含 1px Padding）**：
  - 单色 Fluent Refresh（`16×16`–`48×48`）：**5.92–13.82 µs**（含 `usvg::Tree::from_str` 3.72 µs 冷路径为 9.77–18.45 µs）；
  - 双层 R8 Duotone（`16×16`–`32×32`）：**7.96–14.22 µs**，显存较 RGBA8 节省 **50%**，主题/Accent 换色 CPU 重光栅化严格 **`0.00 µs`**；
  - 多色 SVG + 反预乘 + 1-Pass Alpha Bleeding（`16×16`–`32×32`）：**7.13–17.12 µs**（单趟 Bleeding 增量 ~1.96–3.83 µs）；
  - 全部三类常规尺寸热路径均落在 **6–17 µs** 区间；100 个图标同时缓存 4 档 DPI（`16/20/24/32`）仅占 R8 单页（4 MiB）与 RGBA8 单页（16 MiB）容量的 **6.29%**（257 KiB / 1,031 KiB）。
- **锐利度与零暗边验证**：
  - `16×16 @ 100%` Refresh 图标：GPU 图元由 `6` 降为 **`1`**；曲线衔接重绘像素由 **`24 px`（含 6 px 三线叠加）降至 `0 px`**；微弱糊边像素（`1 ≤ α ≤ 63`）由 18 px 降至 11 px（**-38.9%**），边缘梯度均值由 `0.582` 提升至 `0.630`。
  - 深色背景 `#2C2C2C` 下，双色 R8 与多色 SVG（`BILINEAR` `+0.5px` 偏移 + 1-Pass Alpha Bleeding）均实测 **`0 px` 暗边**（无 Bleeding 对照组出现 `2 px` 暗边）。
- **Win11 24H2 原生能力探测**：
  - DirectWrite 验证 `Segoe Fluent Icons`（`SegoeIcons.ttf`）与 `Segoe MDL2 Assets`（`segmdl2.ttf`）均预装且字形索引有效；
  - `SHGetStockIconInfo` 覆盖 7 类库存图标 × `16×16` / `32×32` 共 **14/14 零报错提取成功**，耗时 **71–111 µs**（`SMALL` 71.4–79.3 µs，`LARGE` 85.7–110.7 µs）。

### 5. 版权合规与平台边界红线

1. **内嵌静态资产严格限定 MIT 开源来源**：内置 `FluentIcon` 路径表与 `DuotonePreset` 拆层路径全部源自 MIT 许可的 Microsoft **Fluent UI System Icons**（`Copyright (c) 2020 Microsoft Corporation`，上游仓库 `https://github.com/microsoft/fluentui-system-icons`）或原创基础几何，并在仓库根目录 `THIRD_PARTY_NOTICES.md` 完整声明版权与许可。
2. **微软专有字体与系统图标零再分发红线**：Windows `Segoe Fluent Icons` / `Segoe MDL2 Assets` 字体及 Windows Shell 图标（`SHGetStockIconInfo` / `SHGetFileInfoW` / `IShellItemImageFactory`）**仅在 Windows 运行时通过公开 OS API 按需调用**，像素仅驻留进程内存图集并在提取后立即释放 GDI/USER 句柄；**严禁**将任何微软专有字体或系统图标静态提取、落盘持久化或随源码/安装包打包分发。

## 权衡与后果

- **正面**：彻底消除 2,575 行硬编码 `ShellIcon` 与 1,065 行占位图标代码；以零 GLSL 着色器改动实现全 DPI 1:1 像素锐利、主题/Accent 切换 `0 µs` 重光栅化与深底 `0 px` 暗边；一次性覆盖桌面应用 8 大主流图标形态并建立清晰的 MIT 与 OS 运行时合规边界。
- **代价与约束**：引入 `resvg` + `tiny-skia` 增加约 4.49 s 一次性冷编译开销与 17 个纯 Rust 传递依赖；采用零兼容层直接替换，仓库内引用旧 `ShellIcon`/`IconId` 的控件与测试需在同系列切片中原子迁移。
- **远期观察点**：若后续高分屏实测发现极细 1px 单色 SVG 线条受 `uber.frag` 中面向文本的 `glyph_alpha` 浅底加粗曲线影响偏粗，可在未来单独引入 `PrimFlags` 旁路位；一期直接复用 `PRIM_GLYPH` 保持与 Fluent 符号字形一致的视觉墨量。

## 闭环落地补充（2026-12-05）

在主干合入（#766 / #767–#771）的最终闭环阶段，结合全仓控件迁移实践补齐并固化了以下四项架构细节：

1. **延迟指令与深模块上下文接缝（`IconDrawCommand` / `IconEmitContext`）**：
   - 控件发射器保持无状态与零图集耦合，将图标意图以 `IconDrawCommand` 写入 `WidgetOutput::icons` 与 `OverlaySurface::icons`（携带各自的 `clip_idx` 与 `transform_idx`），统一由 `unbound-app`、`unbound-ui` 与 Showcase 宿主收集器通过 `IconEmitContext::resolve_widget_output` 在每窗共享 `IconAtlas` 上解析，彻底避免为控件签名渗透 `IconAtlas` / `scale` 参数。
2. **CPU 侧 1:1 物理像素取整（`snap_icon_rect_to_physical_pixels`）**：
   - 静止态光栅图标（单色 `PRIM_GLYPH` 与多色/系统 `PRIM_IMAGE`）在发射 GPU 实例前统一按 `(origin * scale).round() / scale` 对齐原点，并以 `phys_w / scale`、`phys_h / scale` 输出逻辑尺寸，确保在 `125%` / `150%` 等非整数 DPI 下 1:1 纹素与屏幕像素中心严格重合。
3. **零私有图集不变式强化**：
   - 严禁在控件层、组件页或临时辅助函数内局部实例化私有 `IconAtlas` 并在帧末丢弃；所有运行时路径均复用每窗唯一 `IconAtlas` 与统一上传通道，保障跨控件缓存命中率与显存预算可控。
4. **旧 `ShellIcon` 与平行 `IconId` 体系彻底清退**：
   - 彻底删除 `shell.rs` 中约 2,575 行旧 `ShellIcon` 及 `emit_shell_icon_primitives` / `emit_widget_icon_primitives` / `emit_duotone_preset_primitives`，将 `WidgetIcon` 严格收敛为两态单槽位 `WidgetIcon::{None, Source(IconSource)}`；同步删除 `image.rs` 中平行的 `IconId` / `IconPack` / `IconDesc` / `emit_icon` 及 `button.rs` / `menu.rs` 旧 `Option<IconDesc>` 字段，实现单一权威图标体系。

## Phase 2 多色图标库与双色预设全栈扩展（2026-12-11 补充，关联 #1151–#1157）

面向桌面设置侧边栏、文件/工作区导航、命令栏与媒体查看器场景，在不新增 GLSL 着色器与零私有图集不变式下，完成以下六项架构升级：

1. **44 项内置多色渐变图标（`IconSource::FluentColor(FluentColorIcon)`）**：
   - 新增 `FluentColorIcon` 枚举（共 44 项，覆盖 `Settings` 21 项与 `FilesAndWorkspace` 23 项，100% 原创精简 MIT 几何渐变 SVG + `linearGradient`），光栅化至 `u_atlas_rgba[40..48]` 并沿用直通 RGBA8 反预乘与 1-Pass Alpha Bleeding；每项均显式映射确定性 `fallback_fluent() -> FluentIcon`。
   - 配套新增 `DuotonePreset` 命令栏（20 项）与查看器/媒体（18 项）预设，连同原有窗格预设（8 项）合计 **46 项** 2 层 R8 语义双色预设，默认消费 `Token::ICON_PRIMARY` / `Token::ICON_ACCENT`。
2. **专用图标语义令牌与高对比度单色回退（`IconEmitContext::with_high_contrast`）**：
   - 在 `unbound-theme` 确立 4 个图标专用语义令牌：`Token::ICON_PRIMARY`、`Token::ICON_SECONDARY`、`Token::ICON_ACCENT`、`Token::ICON_ACCENT_SOFT`，明暗与高对比度主题均自动解析。
   - 宿主将 `ThemeKind::HighContrast` 透传至 `IconEmitContext::with_high_contrast(bool)`：开启时，`FluentColor` 与多色 `Svg(Multicolor)` 确定性回退为单色 `u_atlas_r8` `PRIM_GLYPH` 并按 `Token::TEXT_PRIMARY`（禁用态 `Token::TEXT_DISABLED`）着色；`DuotonePreset` 消费高对比度不透明 `Token::ICON_PRIMARY` / `Token::ICON_ACCENT`，保障无障碍可读性。
3. **三槽位节点级 SVG 语义拆层（`SvgColorMode::SemanticTokens`）**：
   - 升级 `SemanticTokens` 拆层算法，从旧版粗粒度文本替换演进为基于节点属性解析的三语义槽拆层：识别 `currentColor`（主层）、`var(--secondary-color)` / `var(--icon-secondary)`（辅助层）与 `var(--accent-color)` / `var(--icon-accent)`（强调层），分别光栅化为独立 `u_atlas_r8` 掩码层，切换明暗主题与强调色保持严格 `0 µs` CPU 重光栅化。
4. **自适应纹理过滤模式（`IconFilterMode::Auto`）**：
   - 在 `IconRenderOptions` 中引入 `IconFilterMode::{Auto, Nearest, Bilinear}`（默认 `Auto`）：静止且按 1:1 物理像素对齐时自动选 `Nearest` 保证边缘锐利；存在非整数缩放或旋转动画时自动切 `Bilinear`（配合 1-Pass Alpha Bleeding 消除暗边）。
5. **`direct_color` 分层保护与分级禁用态透明衰减**：
   - 确立分层禁用态视觉保护：所有单色 R8 掩码层（含 `Fluent`、`Svg(Monochrome)` 及 `Layered` / `DuotonePreset` 的 R8 子层）统一回退至 `Token::TEXT_DISABLED` 且保持 `opacity = 1.0`；仅全彩 RGBA8 `PRIM_IMAGE` 图标（`FluentColor` / 多色 `Svg` / `Image` / `System` 及分层原彩子层）不篡改色相，保持 `direct_color` 原彩通道并乘以 `0.38` 透明度衰减。
6. **全控件 `WidgetIcon` 增量接入与 Showcase 交互展区**：
   - 为 `ToolbarItem`、`AppBarButtonDesc`、`AppBarToggleButtonDesc`、`SplitButtonDesc`、`ToggleButtonDesc`、`DropDownButtonDesc`、`Breadcrumb::Crumb`、`AlertDesc`、`ToastEntry` 与 `SettingsModuleDescriptor` 统一补齐 `WidgetIcon` 槽位与 `.with_icon(impl Into<WidgetIcon>)` 零破坏构建器，保持 24 态 `Stable Shape` 图元数恒定；Showcase `PageId::Icons` 同步新增 44 项 `FluentColorIcon` 与 46 项 `DuotonePreset` 实时高对比度/禁用态交互展区。
