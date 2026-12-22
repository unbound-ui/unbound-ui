# ADR-0120：统一纹理图集装箱、POT/NPOT 硬件对齐、真实显存记账与采样零渗色治理

- **状态**：已采纳（2026-12-14；原 Wayfinder `#1692` / 父 Spec `#1699` 规划编号 `ADR-0117` 因主干已占用，顺延为全局唯一编号 `ADR-0120`）
- **关联**：统一治理并承接 ADR-0020（瓦片金字塔 `512+4px` Halo 契约）、ADR-0038（Native BC7 多页图集与上传节拍）、ADR-0083（`GpuMemoryLedger` 真实 `allocation_bytes` 显存盘点）
- **影响 crate**：`unbound-asset`、`unbound-gpu`、`unbound-app`、`unbound-text`、`unbound-icons`
- **实证来源**：Wayfinder `#1687` 及五项前置实证工单（`#1688` Vulkan NPOT 硬件对齐与显存测量、`#1689` 全链路采样渗色与间隙分析、`#1690` 8 负载 × 6 策略 × 3 种子大规模装箱基准、`#1691` 大图瓦片三条技术路线量化对比、`#1692` 终局架构裁决）；对应父 Spec `#1699`

## 背景

`unbound-ui` 底层渲染引擎当前维护五大纹理图集体系：`Bc7Atlas`、`TileAtlas`、`ImageAtlas`（`ShelfAtlas`）、`IconAtlas` 与 `GlyphAtlas`。经 `#1688`–`#1691` 源码审计与实证基准测量，跨图集体系存在四类结构性短板与治理缺口：

1. **`Bc7Atlas` 单轴装箱朝向不对称与高页数分配尾延迟**：现行 `HybridMultiPageAtlasAllocator` 仅提供精确宽列（Exact-Width Column）+ Guillotine BSSF，在横排短边 POT 纹理负载（`h ∈ {64, 128, 256}, w >= h`）下利用率显著低于竖排对称负载；同时在 30+ 活跃页场景中线性遍历页与条带导致 `alloc` P99 升至 30–43 µs。此外，离线 BC7 编码对非 4 倍数内容尺寸缺少边缘复制规范，`Non-CLAMP_TO_EDGE` 下的平铺不变量也缺少回归护栏。
2. **`TileAtlas` NPOT 容量浪费、双轨显存记账与无差别 `STORAGE_BIT`**：
   - `Thumbnail128` 预设采用非 POT `1980×1980`（`128+2×2=132`，`15×15=225` 格），但在 AMD RDNA `SW_64KB` / Intel Xe `Tile64` 上物理显存已被向上对齐至与 `2048×2048` 完全相同的 `16.00 MiB`，平白浪费 13.78% 单页容量；同时 `2 px Halo` 搭配 `Lanczos3`（6×6 核，需 `h >= 3`）时左边界 tap 越界 1 px 引发跨槽位渗色。
   - GPU 侧 `TileAtlasManager` 已按 `vkGetImageMemoryRequirements::size` 记录真实分配字节，但应用侧 `TileAtlasPool::vram_bytes()` 与 `max_pages_for_budget()` 仍按 `page_px² × 4` 逻辑公式算预算，低估驱动真实显存占用（RGBA8 最高约 **9.44%**，未来若引入 NPOT BC7 最高约 **24.21%**）。
   - 所有瓦片图集页创建时无条件附加 `VK_IMAGE_USAGE_STORAGE_BIT`（及 sRGB 路径的 `MUTABLE_FORMAT | EXTENDED_USAGE`），在 AMD RDNA 等架构上禁用隐式无损色彩压缩（DCC）。
3. **`GlyphAtlas` 双重边距叠加与彩色 Emoji 暗边伪影**：字形级 `GlyphCache::padding = 2`（含入 Quad 与 UV）与图集槽位级 `AtlasConfig::padding = 2`（UV 之外右/下）叠加产生 6 px 墨迹间距，拉低小字号单页密度；同时彩色 Emoji `pad_rgba` 未执行 alpha-bleeding，在非 1:1 缩放下双线性采样跨透明边缘会插值出 `[0, 0, 0]` 暗边。
4. **缺少跨五大图集的统一顶层红线**：各图集的页尺寸对齐原则、采样渗色边界、真实显存口径及未来 Mipmap / BC7 瓦片演进红线分散在局部 ADR 与源码注释中，缺少单一权威事实源。

## 决策

### 1. 五大图集统一架构总览

全图集体系继续维持 `mip_levels = 1` 与 `VK_IMAGE_TILING_OPTIMAL`，各图集按数据特征与采样路径分工治理如下：

| 图集 | 物理页尺寸与格式 | 装箱策略 | 边距 / Halo 契约 | 采样路径与零渗色保护 | 显存记账与生命周期 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **`Bc7Atlas`** | 固定 `2048×2048`（4.00 MiB/页，POT）`VK_FORMAT_BC7_UNORM_BLOCK` | **`S5_DualAxis_Shared2048`**：同页精确宽列 + 精确高行（`[64, 128, 256, 512]`，4×4 块对齐）+ Guillotine BSSF + 活跃页索引 | **0 px**（4×4 块对齐紧密排布）；非 4 倍数内容右/下 edge-replicate | `PRIM_IMAGE`（`halo_uv = false`）+ `uber.frag` 半纹素内缩；`Non-CLAMP_TO_EDGE` 必须置位 `subrect_tile` | 驱动真实 `allocation_bytes`；整页空置满 60 帧回收 |
| **`TileAtlas`** | `Thumbnail128`: **`2048×2048`**（POT）；`Standard2080` / `Large4160`: `2080²` / `4160²`（当前纯 RGBA8） | 固定网格槽位 + `4×u64` 零堆位图（`MAX_TILE_GRID_DIM = 16`） | `Thumbnail128`: `128+0`（16×16=256 格，路线 C）；`Standard`/`Large`: `512+4×2=520`（4×4 / 8×8，路线 A） | `Thumbnail128`: `halo_uv = false` + 半纹素内缩；大图瓦片：`halo_uv = true` + 4 px Halo；契约层严禁 `halo_px < 3` 与 `halo_uv = true + LANCZOS3` 组合 | 驱动真实 `allocation_bytes` 回写 `TileAtlasPool`（对齐 ADR-0083）；按需启用 `STORAGE_BIT` |
| **`ImageAtlas`** (`ShelfAtlas`) | 固定 `2048×2048` `R8G8B8A8_UNORM` | 货架装箱（保持现状） | 1 px 右/下（空间开销 < 0.5%） | `PRIM_IMAGE`（`halo_uv = false`）+ 半纹素内缩（mip=0 安全） | `GpuMemoryLedger` 汇总真实 `allocation_bytes` |
| **`IconAtlas`** | 固定 `2048×2048` `R8_UNORM` / `R8G8B8A8_UNORM` | 货架装箱（保持现状） | **1 px 四周**（相邻间距 2 px）；R8 填 `0x00`，RGBA8 执行 `apply_alpha_bleeding_1pass` | R8 走 `PRIM_GLYPH`（无内缩，1 px 四周为最小必需值）；RGBA8 走 `PRIM_IMAGE`（半纹素内缩 + alpha-bleeding） | `GpuMemoryLedger` 汇总真实 `allocation_bytes` |
| **`GlyphAtlas`** | 固定 `2048×2048` `R8_UNORM` / `R8G8B8A8_UNORM`（RGBA 懒分配） | 货架 + 空闲矩形合并 + 帧代际 LRU | 字形级 `GlyphCache::padding = 2` 四周 + **槽位级 `AtlasConfig::padding = 1`**（墨迹总间距 5 px，UV 间隙 1 px）；彩色 Emoji `pad_rgba` 执行 1-pass alpha-bleeding | `PRIM_GLYPH` / `PRIM_GLYPH_COLOR` / `FLAG_MSDF`（无半纹素内缩，由字形四周 2 px + 槽位 1 px 隔离） | `GpuMemoryLedger` 汇总真实 `allocation_bytes` |

### 2. `Bc7Atlas`：`S5_DualAxis_Shared2048` 双轴装箱、活跃页索引与编码/平铺护栏

- **维持单池固定 `2048×2048`（4.00 MiB/页，POT）**：零小目录尾页税（13–30 张小负载仅 1 页 4.00 MiB）且保持全局最低 `VkImage` 页数。
- **页内双向精确条带 + Guillotine BSSF**：将单轴精确宽列升级为同页「精确宽列（Exact-Width Column）+ 精确高行（Exact-Height Row）」（档位 `[64, 128, 256, 512]`，4×4 块对齐）+ Guillotine BSSF 兜底；空列/空行清空后即时归还同页 Guillotine 空闲矩形池并执行有界前沿共边合并。
  - 实证依据（`#1690`）：横排短边 POT 负载（`L6a`）静态利用率由 86.3% 提升至 **89.7%**（与竖排完全对称），100 轮 Churn 均值利用率 **+4.4 pp**（73.1% → 77.5%），Mean VRAM **-5.6%**，CPU `alloc` 降 **35%**、`free` 提速 **4×**，彻底消除横/竖朝向不对称。
- **活跃页索引与容量提示**：为活跃页维护按档位可用条带索引（位图/自由链表）与最大空闲矩形面积缓存（max-free-rect hint），将 30+ 页场景（`L2`/`L7`）的 `alloc` P99 从 30–43 µs 压降至 $O(1)$ 摊还（< 2 µs）。
- **编码与平铺不变量**：
  - 离线 BC7 编码器对非 4 倍数 `stored_content_size` 的右/下补齐像素必须执行 **edge-replicate** 填充（严禁填透明黑），杜绝 4×4 压缩块内部色度渗色；
  - 回归测试永久守住 `Non-CLAMP_TO_EDGE` 必须置位 `subrect_tile` 的不变量。

### 3. `TileAtlas`：四项统一改造与两阶段 POT 契约

1. **`Thumbnail128` 迁移至 `2048×2048` 路线 C**：
   - 从 `1980×1980`（`128+2×2=132`，`15×15=225` 格）升级为 **`2048×2048`（`128+0=128`，`16×16=256` 格）**，零改动契合既有 `MAX_TILE_GRID_DIM = 16` 与 `4×u64` 零堆位图。
   - 渲染侧固定 `halo_uv = false` 并复用 `uber.frag` 半纹素内缩。在 AMD RDNA / Intel Tile64 上物理显存维持 16.00 MiB 零增量，单页容量 **+13.78%**（250 / 500 / 1000 缩略图批物理显存立省 **50% / 33% / 20%**），零分辨率损失（PSNR ∞），并根除 `2 px Halo + LANCZOS3` 越界渗色。
2. **驱动真实显存记账（与 ADR-0083 对齐）**：
   - `TileAtlasManager` 创建页时记录并暴露驱动真实 `TileAtlasPageInfo::allocation_bytes`（来自 `vkGetImageMemoryRequirements::size`），经运行器回写 `TileAtlasPool`，使 `TileAtlasPool::vram_bytes()` 与 `max_pages_for_budget()` 统一按真实分配字节计算预算（无头或未提交页安全回退至逻辑页字节估算），消除 RGBA8 最高 ~9.44% 与 BC7 最高 ~24.21% 的预算低估。
3. **按需解耦非 Blit 页 `VK_IMAGE_USAGE_STORAGE_BIT`**：
   - 普通采样页移除 `VK_IMAGE_USAGE_STORAGE_BIT`（及非必需的 `MUTABLE_FORMAT` / `EXTENDED_USAGE` 与独立 `storage_view`），恢复 AMD RDNA 等硬件的隐式无损色彩压缩（DCC）；
   - 仅对需要计算着色器 `tile_atlas_blit.comp` 直接写入的 Blit 目标页按需启用 `STORAGE_BIT`；向非 Blit 页提交外部 Blit 请求时返回结构化 `GpuError::InvalidArgument`。
4. **两阶段 POT 契约与渗色组合拦截**：
   - 契约与代码层严格拒绝 `halo_px < 3` 与 `halo_uv = true + ExternalTextureFilter::Lanczos3` 的非法组合（`#1689` 实证 `Lanczos3` 6×6 核需 `h >= 3`）。
   - 当前纯 **RGBA8** 阶段维持 `Standard2080`（`512+4×2=520`，4×4）与 `Large4160`（`520`，8×8）路线 A，守住 ADR-0020 的 `512 px` 逻辑瓦片契约与零额外切块 DrawCall（RGBA8 下硬件对齐开销仅 0%–9.44%）。

### 4. `GlyphAtlas` 轻优化与 `ImageAtlas` / `IconAtlas` 维持现状

- **`GlyphAtlas`**：
  - 将 `AtlasConfig::default().padding` 从 `2` 收紧至 `1`，保留字形级 `GlyphCache::padding = 2`（相邻字形墨迹总间距仍为 `2 + 1 + 2 = 5 px`、UV 间隙 `1 px`）。单页 `2048×2048` 容纳 `18×18` 小字号槽位从 `10,404` 提升至 `11,449`（**+10.0%**），且零渗色风险。
  - 在 `unbound-text` 的彩色字形 `pad_rgba` 路径中补齐与 `unbound-icons` 同源的 1-pass 8-邻域 alpha-bleeding（对 `a == 0` 透明边距及内部孔洞边缘像素扩散非透明邻域 RGB 均值并保持 `a == 0`），消除彩色 Emoji 非 1:1 缩放时的暗边伪影。
- **`ImageAtlas` 与 `IconAtlas` 维持现状**：`ImageAtlas` 在 `mip = 0` + 半纹素内缩下安全且 1 px 右/下边距空间开销 < 0.5%；`IconAtlas` 的 R8 路径无半纹素内缩（1 px 四周为最小必需值）且 RGBA8 路径已具备 1-pass alpha-bleeding，两者均无需改动。

### 5. 未来演进硬红线与不变量

1. **未来 Mipmap 公式硬约束**：
   - 全图集当前维持 `mip_levels = 1`。若未来任意图集开启硬件 Mipmap 至 `max_mip = M`（$M \ge 1$），**必须同时满足**：
     - 槽位原点与物理尺寸满足 $2^M$ 像素对齐；
     - 每侧提供至少 $\ge 2^M\text{ px}$（Bilinear 滤波）或 $\ge 2 \cdot 2^M\text{ px}$（Bicubic / Lanczos2 滤波）的隔离带（Halo / Padding）。
   - 动态小图图集（`Bc7Atlas`、`ImageAtlas`、`IconAtlas`、`GlyphAtlas`）**禁止**直接开启全链 Mipmap；需要多级缩放滤波的资产必须使用独立外部纹理或离散 LOD 瓦片金字塔。
2. **未来 BC7 压缩大图瓦片硬红线**：
   - 经 `#1688` / `#1691` 实证，BC7（1 B/px）在 `2080×2080` 会触发跨 2048 宏瓦片峭壁（NVIDIA Block Linear `16×512` 膨胀 **+24.21%**，AMD RDNA `SW_64KB` / Intel Xe `Tile64` `256×256` 膨胀 **+22.70%**）。
   - 一旦规划引入 **BC7 压缩大图瓦片**，**严禁沿用 `2080×2080` / `4160×4160`**，必须强制切换 **路线 B（`2048×2048` / `4096×4096` POT 页 + `504 + 4×2 = 512 px` 物理瓦片）**，在严格满足 BC7 4×4 块对齐与 `Lanczos3` 4 px Halo 安全的同时，将有效像素/物理显存效率提升 **+22.6%–+24.2%**（4K–24K 整图净省 11%–21% 物理显存）。
3. **采样零渗色与冷页回收不变量**：
   - `halo_px < 3` 时严禁 `halo_uv = true + LANCZOS3`；
   - `Bc7Atlas` 非 4 对齐内容右/下边缘必须 edge-replicate，`Non-CLAMP_TO_EDGE` 必须置位 `subrect_tile`；
   - 冷页回收统一维持整页空置满 `DEFAULT_COLD_PAGE_RETAIN_FRAMES = 60` 帧回收，不引入大页降级小页动态缩容。
4. **领域纯洁性不变量**：
   - 所有接口、实现、测试与文档均保持通用 UI 框架底层 GPU 图集领域术语，不耦合任何宿主业务概念。

## 已否决方案及实证依据

- **否决 `S2_PerTier_Fixed2048`（按档位固定 2048 硬分治多池）**：`#1690` 实证 11 项负载 Peak VRAM 全面垫底（小目录 **+100%–+200%**、长周期 Churn **+50%**、多轮切档 **+25%**、极端长条 **+28%**）。
- **否决 `S3` / `S4` / `S6`（`512×512` 或 `1024×1024` 异构小页拆分 / 动态阈值拆分）**：`#1690` 实证在 `L6` 负载下引发 **67–77 页 `VkImage` 爆炸**（单池仅 9–10 页）并令 `alloc` P99 翻倍（12 µs → 22–25 µs）；`S4` 消融实验证实拆分阈值 `K` 越高（越趋近单池）综合表现单调更优，且多池在混合流转负载引入 **+1.5–+6.2 MiB** 尾页叠加税。
- **否决 `TileAtlas` 路线 C（零 Halo + 半纹素钳制）用于无缝大图瓦片拼接**：`#1689` / `#1691` 实证在非整数缩放下于瓦片接缝处产生 1 纹素宽平顶阶跃断层，最大误差高达 **80.6–84.4 / 255**（接缝带 PSNR 跌至 **19.9–20.3 dB**），仅限独立非拼接图（如 `Thumbnail128`）使用。
- **否决 `TileAtlas` 路线 B2（`508+2×2=512`）**：`#1691` 实证在全部 4K–24K 负载上切块数与 `504+4×2=512` 完全相同，却牺牲 `Lanczos3` 采样安全与 BC7 4×4 Halo 边界对齐，严格帕累托劣势。
- **否决大页→小页动态缩容降级**：异构小页导致页数爆炸与额外分配器复杂度，冷页回收继续沿用整页空置 60 帧回收。

## 范围之外（Out of Scope）

以下演进项明确不在本轮施工范围内，保留清晰边界供未来独立评估：

- 跨页在线碎片整理（GPU Copy Compaction）：`S5` 单池 200 轮 Churn 稳态仅 6 页（24 MiB），仅当未来长驻会话观测到严重跨页空洞时单独立项；
- 将常驻 32 MiB RGBA8 `ImageAtlas` / `IconAtlas` 或独立外部纹理收编进统一图集池（继续通过 `GpuMemoryLedger` 维持统一可见性）；
- 动态页缩容（大页降级小页）；
- 硬件 Mipmap 链实现（全图集继续维持 `mip_levels = 1`）。

## 后果

- **正面**：
  - `Bc7Atlas` 彻底消除横/竖朝向不对称并压低高页数 CPU 分配尾延迟；
  - `TileAtlas` 的 `Thumbnail128` 零成本获得 +13.78% 单页容量与零渗色保障，驱动真实显存记账消除预算低估，普通采样页恢复 AMD RDNA DCC 压缩；
  - `GlyphAtlas` 小字号单页容量提升约 10% 且消除彩色 Emoji 缩放暗边；
  - 跨五大图集的架构红线、未来 Mipmap 与 BC7 瓦片演进契约收敛至单一权威文档。
- **工程约束**：
  - 所有图集测试与静态门禁必须持续守住本文档定义的采样零渗色、真实 `allocation_bytes` 记账与 POT/NPOT 红线。

## 2026-12-22 修订注记（轻量块式子分配器与多窗口 `VramBudgetSummary` 聚合口径，#2727）

1. **轻量块式显存子分配器（`SubAllocator`）**：针对图集外的小到中型托管外部纹理、缓冲及单实例共享 `DepthAttachment`，`unbound-gpu` 通过自研块式子分配器（`4 MiB` 初始块，倍增上限 `16 MiB`，全空闲块自动 `free_memory`）消除逐资源 `vkAllocateMemory` 带来的 WDDM 页对齐放大，避免在本期强耦合改造跨仓共享图集协议。
2. **多窗口聚合与共享图集去重**：`VramBudgetSummary::uncategorized_delta_bytes` 改为扣除 `tracked_total_bytes + pipeline_internal_bytes`；同 `VkDevice` 多窗口 `Renderer` 聚合（`Renderer::vram_inventory_snapshot_aggregated`）对共享 `Arc<AtlasSet>` 按指针去重 `glyph_atlas_bytes`、`image_atlas_bytes` 与 `atlas_staging_bytes`，维持图集账本与驱动总占用口径严格一致。
