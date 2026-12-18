# ADR-0145: 领域无关 DAG 泳道布局库、单滚动宿主泳道表格与行内多徽标折叠条

- **状态**：已接受（Accepted）
- **日期**：2026-12-18
- **关联工单**：`#2202`（子工单 `#2203`、`#2204`、`#2205`）
- **关联 ADR**：
  - **承接与演进**：`ADR-0062`（显式 `ScrollPersistence` 与框架零磁盘 I/O 红线）、`ADR-0078`（单色图标与分层风格边界）、`ADR-0085`（数据区纯色底板材质约束）、`ADR-0107`（GPU 帧间图元差分 `diff.rs` 与 Stable Shape 局部脏区裁剪）

---

## 1. 背景与动机

当桌面应用展示大规模拓扑历史、构建流水线依赖或任务派生谱系时，缺少框架级领域无关的 DAG 泳道套件会引发四类系统性缺陷：

1. **跨列滚动错位**：将独立绘图画布与常规表格并排拼接时，惯性滚动、DPI 像素对齐与视口裁剪边界处必然出现泳道节点与数据行错位；
2. **后台预计算依赖污染**：若泳道布局算法耦合在 `unbound-widgets` 内，纯后台工作线程在预计算十万级拓扑行时会被迫引入完整的 UI、GPU 与文本塑形依赖；
3. **行内标签挤压主列**：单行存在多个短标签时缺乏单枚 `140px` 宽度省略与主列宽度预算控制（`<= 45%`），容易撑破或挤压主摘要正文；
4. **主题对比度与色觉可访问性不足**：品牌强调色板未针对 Light / Dark / HighContrast 三主题纯色数据底板做图形对比度校准与高对比度双编码。

---

## 2. 已决方案

### 2.1 三主题泳道调色板令牌与标准图标（`unbound-theme` / `unbound-icons`）

- 在 `unbound-theme` 紧接槽位 156 连续分配 8 槽泳道语义令牌 `Token::DAG_LANE_0..=7`（槽位 `157..=164`），并提供取模访问器 `Token::dag_lane(usize)` 安全循环复用；Light / Dark / HighContrast 三套主题分别完成对比度与防眩光校准。
- 在 `unbound-icons` 补齐 20×20 光学视口、`1.5px` 统一线宽的 T0 单色 `FluentIcon::GitBranch` 图标（归属系统与开发分组，遵循 ADR-0078 单色默认规范）。

### 2.2 零 UI 依赖纯 Rust 流式泳道布局库（`crates/unbound-dag-layout`）

- 独立新建 workspace crate `unbound-dag-layout`，严格限制依赖仅为标准库、`smallvec` 与 `rustc-hash`，**零 UI、零 GPU、零文本、零主题、零窗口依赖**，供后台工作线程无阻塞预计算十万级节点并零拷贝交付界面层。
- 提供领域无关核心类型：`DagNodeId`、`LaneIndex`、`LaneColorSlot`、`DagNodeGlyph::{SolidDot, HollowRing, DoubleRing, Diamond}`、`EdgeStyle::{Solid, Dashed}`、`DagEdgeSegment`（含直通、入顶、出底、分叉/合并弯道、跨行左缩及预留 `TruncatedJump` 扩展变体）与紧凑行切片 `DagRowLayout`。
- `DagLayoutEngine::push_batch` 实现单遍流式增量推进：主干首父优先继承当前泳道与颜色槽位，已活跃父节点汇聚，空槽位即时最左复用并无交叉左缩，未出现父节点自动降级为开放尾边（`DagOpenTail`）而不报错。

### 2.3 行内多徽标溢出折叠原语（`InlineBadgeStrip`）

- 位于 `unbound-widgets::inline_badge_strip`，采用**纯测量（`measure_inline_badge_strip`）与发射（`emit_inline_badge_strip`）分离**设计。
- 复用 `BadgeDesc::tag` 克制短标签视觉（`4px` 圆角、中性柔底、`1px` 细描边、`16px` 高度上限、可选前导泳道色圆点 `with_lane_dot`）。
- 单枚标签受 `max_badge_width`（默认 `140px`）约束执行尾部或中部省略且绝不退化为整枚 `"..."`；整条徽标区占主列宽上限硬封顶 `<= 45%`；超出预算时按 `priority` 降序保留高优先级标签，将余项折叠为尾部 `+N` 中性计数胶囊并输出胶囊矩形、隐藏条目索引与子命中节点 `inline_badge_overflow_node` 供调用方挂载 `ToolTip` / `Flyout`。

### 2.4 单滚动宿主虚拟化泳道表格（`DagTable`）与 Facade 收口

- 位于 `unbound-widgets::dag_table`，由单一 `FixedVirtualList`（`f64` 高精度偏移）与 `ScrollState` 统一驱动第 0 列独立冻结泳道列与其余数据列，物理消除跨列滚动错位；显式要求 `ScrollPersistence` 满足 ADR-0062。
- 第 0 列自动推荐宽度封顶于 `min(viewport_width / 3.0, 240.0)`，支持表头右缘拖拽调宽与列内裁剪（`GpuClipNode`）。
- 双密度：`Balanced`（行高 `32px`、泳道间距 `14px`）与 `Compact`（行高 `28px`、泳道间距 `12px`）；数据区强制 `SurfaceStyle::Solid` 纯色底板（严禁 Mica / Acrylic）。
- 矢量与合批：分叉/合并弯道采用解析二次贝塞尔曲线（`quad_bezier_stroke`）与圆弧原语（`arc_stroke`），严禁循环贴点；可见窗口内连续同泳道 `PassThrough` 执行纵向游程合并（`merge_passthrough_runs`）；高对比度模式线宽自动加粗至 `2.5px` 并保持 `DagNodeGlyph` 几何双编码；每行维持恒定 `DAG_ROW_CHROME_PRIMITIVE_COUNT = 4` 个行级装饰槽位以遵守 ADR-0107 Stable Shape 局部脏区不变量。
- 解耦状态机 `DagTableState` 以稳定 `DagNodeId` 为主键，支持 `SelectionMode::{Single, Extended}`、`RowEmphasis::{Normal, Bold, Muted}`，发射 6 类解耦事件：`RowClicked`、`RowDoubleClicked`、`SelectionChanged`、`RowContextMenuRequested`、`RowHoverChanged`、`ScrollNearEnd`。
- `crates/unbound-ui` Facade 统一重导出 `unbound_dag_layout`、`dag_table`、`inline_badge_strip` 全部公开符号与 `FluentIcon::GitBranch`；Showcase 新增 `PageId::DagTable` 交互演示页验证全链路能力。

---

## 3. 硬约束与不变量

1. **零业务词红线**：所有新增 crate、模块、类型、字段、枚举变体、方法、测试、Showcase 演示数据与文档严禁出现任何特定版本控制或垂直业务领域词汇（仅标准 Fluent UI System Icons 名称 `FluentIcon::GitBranch` 例外）。
2. **纯算法零 UI 依赖不变量**：`unbound-dag-layout` 严禁依赖任何 UI、GPU、Text、Theme 或窗口系统 crate，仅允许标准库、`smallvec` 与 `rustc-hash`。
3. **职责边界清晰区分**：
   - `unbound-dag-layout`（纯 CPU 拓扑泳道布局算法）与 `unbound-graph`（仅被 `unbound-gpu` 依赖的 GPU 渲染图与离屏纹理池）职责正交、严禁混用；
   - `DagTable` 遵守的 Stable Shape 恒定图元槽位数是面向 `crates/unbound-gpu/src/diff.rs`（ADR-0107 GPU 帧间图元差分与局部脏区裁剪）的渲染协议，与文本内容差异对比无关。
4. **解析矢量与纯色底板不变量**：所有连线与节点必须使用解析矢量原语（通过 `scripts/check_no_dot_stamping.py`），表格数据区强制 `SurfaceStyle::Solid`。
5. **状态持久化与单色图标不变量**：滚动容器必须显式声明 `ScrollPersistence`（ADR-0062），框架层零磁盘 I/O；新增工具栏图标遵循单色默认规范（ADR-0078）。

---

## 4. 已否决方案及原因

| 已否决方案 | 否决原因 |
| :--- | :--- |
| 将泳道布局算法放入 `unbound-graph` | `unbound-graph` 实为 GPU 渲染图与离屏纹理池（仅服务 `unbound-gpu`），语义完全冲突且会引入反向依赖污染。 |
| 仅在 `unbound-widgets` 内建子模块而不拆独立 crate | 迫使后台工作线程消费者引入完整 UI/GPU/Text 控件树，破坏异步零阻塞分层隔离。 |
| 采用复合首列 + 逐行左边距缩进 | 摘要文本左缘呈锯齿状，破坏列对齐并与冻结泳道列宽拖拽、`InlineBadgeStrip` 宽度预算严重耦合。 |
| 复用 `ACCENT_SWATCH_0..=9` 作为泳道色 | 未针对 Light / Dark / HighContrast 三主题纯色数据底板做图形对比度与色觉间距校准。 |
| 在本期改造既有 `TreeTable` 固定 4 行限制或新建通用文本差异查看器 | 超出本次 DAG 泳道套件核心路径，留待独立上游议题演进。 |
