# ADR 0082: 直接 RGBA 字形着色、虚拟化 ANSI 控制台、纯 Rust 多语言语法高亮与 DevTools Console

## 状态

已采纳（2026-12-09）

## 背景

在单行富文本 `RichTextLine`、代码块 `CodeBlock`、代码编辑器 `CodeEditor`、终端视图 `TerminalView` 与 Chrome 风格 UI DevTools（ADR-0077、ADR-0080）落地之后，框架在控制台日志、代码展示与诊断排错场景仍存在四项结构性缺口：

1. **富文本与字形管线仅支持语义 `Token`，无法承载任意 256 色 / 24-bit TrueColor**：`TextSpan`、`ColoredGlyphQuad` 与 `SpanDecoration` 硬编码 `Token`，而 `unbound-gpu` 的 `uber.frag` 与 `GpuPrimitiveInstance` 早已通过 `PrimFlags::DIRECT_RGBA_FILL` 与 `pack_rgba8` 原生支持单批次直接 sRGB RGBA8 字形着色与自动明暗字干加粗（`glyph_on_dark_surface`）；此外 `TextEngine::shape_rich` 将颜色与装饰混入塑形缓存键，导致仅改高亮颜色也触发全量重新塑形。
2. **缺少零重依赖 ANSI SGR 解析与高吞吐虚拟化控制台**：`TerminalView` 目前仅接收单色 `Vec<String>`，缺少主题自适应 16 色 ANSI 语义槽位、xterm-256 / 24-bit TrueColor、流隔离（`Stdout`/`Stderr` 独立 `\r` 覆写与跨行 SGR 续态）、`ConsoleBuffer` 有界环形缓冲、视口虚拟化（`FixedVirtualList::visible_range_f64`）与 `ScrollableArea`（`ScrollPersistence::Ephemeral`）联动。
3. **语法高亮词法器割裂且仅硬编码少量 Rust 关键字**：`CodeBlock` 的 `highlight_line` 忽略语言参数且无跨行状态，`CodeBlockDesc` / `CodeEditor` / `MarkdownTextBlock` 仍存在单色回退或各写一套词法逻辑的问题，无法以零外部重依赖方式优雅覆盖 52 种主流语言与十万行级增量编辑。
4. **DevTools 缺少与 Chrome 对齐的 `Console` 顶层面板**：开发者与 AI Agent 尚无法在 `F12` DevTools 内实时查看带 ANSI 色彩的运行时/应用日志流、按级别与流向过滤搜索、或复用同一套 `ConsoleBuffer` 与 `TerminalView` 能力。

## 决策

### 1. `SpanColor` 双源着色与零着色器改动直接 RGBA 管线

- 在 `unbound-text` 中引入 `SpanColor::{Token(Token), Rgba([u8; 4])}`，统一升级 `TextSpan`（增加 `strikethrough: bool`、`dim: bool`、`color: SpanColor`、`background: Option<SpanColor>` 与链式构造器）。
- 优化 `TextEngine::shape_rich` 缓存键：仅哈希 `span.range` 与 `span.style`，剥离 `color`、`background`、`underline`、`strikethrough`、`dim` 与 `link_id`，使纯着色变更保持近 100% 塑形缓存命中。
- 在 `unbound-widgets::primitive` 中新增 `surface_colored` 与 `glyphs_colored`，对 `SpanColor::Token` 走 4 KiB 主题 LUT，对 `SpanColor::Rgba` 复用既有 `pack_rgba8` + `PrimFlags::DIRECT_RGBA_FILL` 在同一 GPU 实例批次发射（零 GLSL/WGSL/SPIR-V 修改，零额外 Draw Call），并通过 `z_and_opacity` 原生承载 `dim`（不透明度 `0.58`）。
- 升级 `ColoredGlyphQuad`、`SpanDecoration`、`RichTextLineDesc` 与 `TextCtx::shape_rich_line` 支持删除线装饰与禁用态语义覆写，同时严格维持 `Stable Shape` 跨状态恒定图元数不变量。

### 2. 16 色主题自适应 ANSI 槽位与零/低分配 ANSI SGR 解析器

- 在 `unbound-theme` 保留连续槽位 `128..=143` 定义 `Token::ANSI_BLACK..=Token::ANSI_BRIGHT_WHITE` 与 `Token::ansi16(idx: u8)`，并在 Win11 / Standard 的 Dark、Light 与 HighContrast 调色板中校准高对比度色值；明暗主题切换仅刷新 4 KiB LUT，无需重解析历史日志行。
- 在 `unbound-text::ansi` 实现零外部依赖 SGR 解析器（`parse_ansi_line`、`parse_ansi_single_line`、`strip_ansi`、`ansi_256_to_span_color`、`ansi_spans_to_text_spans`）：支持 SGR 0/1/2/3/4/7/9/22/23/24/27/29、16 色（30..=37 / 90..=97 / 40..=47 / 100..=107）、256 色（`38;5;n` / `48;5;n`）与 24-bit TrueColor（`38;2;r;g;b` / `48;2;r;g;b` 及冒号 ISO-8613-6 变体），安全剥离非 SGR CSI 与有界 OSC/DCS/APC/PM/SOS 控制序列，并对无 ESC 字节的普通行提供零额外解析开销快路径。
- 在 `unbound-widgets` 中以有界环形缓冲 `ConsoleBuffer`（`Stdout`/`Stderr` 各自维护独立 `AnsiStyle` 与 `\r` 覆写游标）驱动虚拟化 `TerminalView`，配合 `FixedVirtualList::visible_range_f64` 与 `ScrollableArea`（显式声明 `ScrollPersistence::Ephemeral`，遵守 ADR-0062）仅对视口可见行进行富文本塑形与渲染。

### 3. 纯 Rust 52 语言增量语法高亮引擎（`unbound-text::syntax`）

- 在 `unbound-text::syntax` 构建零外部依赖的多语言状态机词法引擎，按 8 大可复用词法家族覆盖 52 种语言（`SyntaxLanguage` + `from_tag` + `from_extension`），关键字/类型/常量表采用编译期严格字典序静态切片并经 `binary_search` 零分配查询。
- 跨行状态压缩为 4 字节 POD 结构 `LineHighlightState`（`#[repr(C)]`，编译期断言 `size_of == 4`），10 万行仅占 400 KiB 状态表；配合零分配 `advance_line_state` 与惰性增量缓存 `SyntaxHighlightCache` 实现 `O(visible)` 滚动渲染与单行编辑收敛即停。
- 16 种 `SyntaxToken` 全部映射至主题自适应 `Token`（含新增 `Token::ANSI_*` 槽位），并统一服务 `CodeBlock`、`CodeEditor` 与 `MarkdownTextBlock`，消除重复词法器与单色回退。

### 4. DevTools `Console` 顶层面板扩展

- 在既有 DevTools 顶层面板注册表（ADR-0080）中扩展 `DevToolsPanel::Console`，直接复用 `ConsoleBuffer` 与虚拟化 `TerminalView` 管线承载框架诊断日志与宿主输出流，支持流向/级别过滤、关键字搜索、尾随滚动（`follow_tail`）与纯文本复制，同时遵守 ADR-0080 观察者效应隔离原则。

## 备选方案对比

- **方案 A：为 256 色 / TrueColor 动态扩展主题 LUT 槽位或拆分独立 Draw Call**
  - 否决原因：动态分配 LUT 槽位在高频流式彩色日志下易造成槽位耗尽与整表抖动；拆分 Draw Call 会破坏单批次 GPU 实例化性能优势。直接复用既有 `PrimFlags::DIRECT_RGBA_FILL` 在零着色器改动下即可同批混合渲染。
- **方案 B：引入 `syntect` 或 `tree-sitter` 作为核心语法高亮依赖**
  - 否决原因：会显著增加编译体积、二进制膨胀与跨平台 C 工具链维护成本，违背核心 crate 零重依赖原则。8 大家族声明式静态词法表 + 4 字节跨行状态机足以以微秒级延迟覆盖 52 种常见语言并满足增量编辑需求。
- **方案 C：在 `CodeBlock`、`CodeEditor`、`MarkdownTextBlock` 各自维护轻量词法器**
  - 否决原因：多套词法器必然导致语言支持不一致、跨行注释/原始字符串边界反复踩坑与主题映射分叉；统一收敛至 `unbound-text::syntax` 保持单一真相来源。

## 权衡与后果

- **正面**：
  - 主题自适应 16 色与任意 24-bit TrueColor 在单 GPU 批次内无缝共存，明暗主题切换零重解析。
  - `shape_rich` 缓存键剥离颜色后，搜索高亮、链接悬停与语法重着色几乎零重新塑形开销。
  - 52 语言增量高亮与 ANSI 控制台解析均不引入外部重依赖，支持在无头环境完整确定性测试。
  - `CodeBlock`、`CodeEditor`、`MarkdownTextBlock`、`TerminalView` 与 `DevToolsPanel::Console` 共享同一套文本着色与高亮基础设施。
- **约束**：
  - 轻量状态机词法引擎面向高速语法着色而非完整语义 AST 解析，不提供基于类型推导的语义高亮（如 LSP semantic tokens）；若未来需要语义级着色，可在同一 `TextSpan` 管线上叠加扩展。
  - `ConsoleBuffer` 与 `SyntaxHighlightCache` 均遵循有界内存与延迟计算策略，确保超大日志或大文件场景下不突破内存预算。
