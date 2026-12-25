<!-- PENGJ_TEMPLATE_START -->

# unbound-ui 编码规范

- **云端沙盒前置门禁**：在云端沙盒（非 CI 虚拟机且未检测到 `PENGJ_CLOUD_SANDBOX=1` 或 `~/.config/pengj-cloud-env.sh`）中，**严禁**直接改码、跑构建/检查或提 PR——必须先回到技能远端入口完成 `bootstrap.sh` 初始化。进仓首步运行 `repo-skills .` 扫描 `.agents/skills/`；凡用户消息含 `/<name>` 指令或命中 `[AUTO]` 技能，必须先实读对应 `SKILL.md` 再动工。
- **构建与测试**：统一走 `just check` / `just test`；定向测试一律用 `cargo nextest run`（禁用 `cargo test`，`--doc` 除外）。在云端沙盒或免编译环境下，所有构建、检查与测试一律按 `verify-routing` 技能路由至远程执行，不在本地运行。
- **Rust 风格与静态检查**：编写地道 Rust，默认满足 `clippy::all`（`-D warnings` 零告警）并保持 `clippy::pedantic` 意识，遵循官方 Rust API Guidelines、Microsoft Pragmatic Rust Guidelines 与 Google Rust Style Guide（禁用 glob import、库代码避免 `unwrap`/`expect`、优先 `#[expect]` 替代 `#[allow]`）；与项目自身约定（含中文编程及本块外规则）冲突时以项目约定为准。
- **三拍验证、常驻热机与测试布局**：日常开发严格按三拍提速节奏——内循环（5–15 秒）跑 `cargo nextest run --no-tests=fail --profile fast -p <crate> -E 'test(<module>)'`；PR 合并前快测门禁（30–90 秒）优先跑 `just test-affected-closure`（或 `just test-pr` / `just test-affected`）+ `just clippy-affected` + `just fmt-diff-check` + `just gate-check`；全量回归交由每 30 分钟 `scheduled-full-sweep.yml` 异步兜底（避免小改动反复跑全量编测）。云端迭代通过 `devbox acquire` 租用 1 台热机并用 `devbox sync-exec` 单往返增量验证，`Verify ↔ Fix` 循环全程长持租约、收尾统一 `devbox release`。已有 `tests/integration/main.rs` 或分片 `tests/integration_*/main.rs` 的 crate 新增集成测试时，一律并入既有分片（`mod foo;`），禁止在 `tests/` 根目录新增散落 `.rs` 测试二进制。
- **第三方依赖特性统一（`cargo-hakari`）**：若仓库存在 `.config/hakari.toml`，仅在修改 `Cargo.toml` 依赖、增删工作区成员或升级子模块导致 `Cargo.lock` 变动时，提交前运行 `just hakari`（`cargo hakari generate && cargo hakari manage-deps -y`）；纯 `.rs` 源码改动无需运行。
- **零“人肉定时器”红线（异步等待自主闭环）**：严禁让用户“等 CI / 远端任务 / 预热测试跑完再告诉我或提醒我”。凡由 Agent 触发或依赖的异步任务，必须自行等待（优先带 ETag 的 `ci-ctl.py` 轮询）并自动衔接下一步；若受单回合时长限制，使用 `【等待子任务：...】` / `【自动续跑：...】` 或脚本/CI 链式续接，**严禁**把异步等待标为 `【待人工】`。
- **默认 `go` 与免点名仓库定位**：用户发送开发、修复、重构或流程优化需求且未显式调用任何 `/<skill>` 时，默认读取并执行 `.agents/skills/go/SKILL.md`（用户显式指定 `/<other>` 时优先服从，纯只读查询保持轻量直答）。用户未点名仓库时，先结合界面截图、需求语义与仓库配置元数据自主推断目标仓库并直接推进，仅在证据确实无法消歧时才询问。
- **依赖迁移静默自动升级**：只要仓库存在 `.pengj-templates/migrations.toml` 且任一已登记上游满足 `current_ref != last_migrated_ref`，无需人工提醒或二次请示，静默运行 `dependency-migrate` 消化 `(old_ref, new_ref]` 区间内的全部 `docs/migrations/*.md` 账本条目、完成适配并推进 `.pengj-templates/migrations.toml` 水位线；同时，在普通无关功能或修 bug PR 中**严禁**擅自拉取远端新版本 bump 上游依赖。
- **回复前提交**：验证通过后只提交自己改的路径，按所在仓库自己的提交流程 commit & push 再回复，不得征询是否提交；工作区还有别人未提交的改动时只提交不推送，也不去修那些文件；跨仓改动（submodule、模板下游）逐仓分别提交，先子仓后父仓指针（约定式提交：`type(scope): 中文摘要`）。
- **仓库主语言与 CI 语言门禁**：由 `.pengj-templates/manifest.json` 与 `.pengj-templates/gate.toml` 的 `repo_lang`（`zh` | `en`）统一驱动文档文案、提交主题与 GitHub Actions 工作流语言（`pengj-templates-cli gate check-ci-lang`）。
- **UI 文案防泄露红线**：禁止面向用户的 UI 文案泄露开发态内部信息（ADR/Issue/PR 编号、内部文件路径、数据库/引擎名与架构工程黑话），调试细节仅限日志或开发者工具（`pengj-templates-cli gate check-ui-copy`）。
- **代码注释**：注释强制中文，专有名词保留英文。
- **代码语言守卫**：代码与字符串一律英文（中文仅限注释）；例外标 `lang-ok` / `lang-allow`，自检跑 `just gate-check`。
<!-- PENGJ_TEMPLATE_END -->


<!-- 项目专属规范可写在下方（锚点之外），模板更新时将完整保留用户内容 -->

## 跨平台云端热机池与合入终检规范

- **全面切换至热机池**：本仓库已裁撤传统 PR/push 冷启动重型 CI（`ci.yml`）与临时运行工作流（`adhoc.yml`），保留 `gate.yml`（静态门禁）、`cache-cleanup.yml`、`parity-smoke.yml` 与跨平台云端热机池入口 `live-desktop.yml`。
- **双平台与桌面模式**：通过 `.github/workflows/live-desktop.yml` 按需扩容，支持 `os_mode=linux`（默认 `enable_desktop=false` 无头快编，`enable_desktop=true` 自动拉起 Xvfb + openbox + Mesa Lavapipe 桌面）与 `os_mode=windows`（默认 `enable_desktop=true` Lavapipe + VDD 1080p 双屏桌面，`enable_desktop=false` 纯编译）。热机内强制开启 `CARGO_INCREMENTAL=1` 且停用 `RUSTC_WRAPPER=sccache`，退出阶段按 `Cargo.lock` 回写第三方依赖缓存。
- **Agent 标准四步闭环**（统一使用 `live_desktop_client.py --repo unbound-ui/unbound-ui ...`）：
  1. `acquire` 原子抢租匹配的 `idle` 热机（无空闲机时再触发 `live-desktop.yml` 扩容）；
  2. 通过 `sync git_ref` / `sync apply_patch` + `exec` 原地增量改错与定向测试，桌面模式下使用 `screenshot` / `window` / `input` / `app` 验 UI；
  3. 准备合入 `main` 前，在当前活热机原地执行 `sync merge_main`（强制工作区洁净）跑通终检，再推送分支并确认远端 `gate` 全绿后合并 PR；
  4. 任务结束执行 `release` 洗净源码并**完整保留 `target/`** 归还热机池供下个任务复用（仅主动缩容时 `shutdown`）。
- **跨 crate `showcase` 编译守卫**：修改 `unbound-settings`、`unbound-app` 或 `unbound-ui` 后执行增量检查时，必须顺带运行 `cargo check -p showcase --bin showcase`（可直接调用 `just check-settings` 或 `just check-ui`），以在增量阶段尽早捕获跨 crate 穷尽 `match` 断裂。
- **`unbound-app` 定向测试提示**：`unbound-app` 包含 10 个 `examples/` 二进制；运行 `unbound-app` 单元与集成测试时务必加 `--lib --tests`（例如 `cargo nextest run -p unbound-app --lib --tests` 或 `just test-fast -p unbound-app`），跳过示例二进制以避免无谓重编耗时；需要验收示例时单独运行 `just test-examples`。

## 命令排队

- 所有重型命令（编译、测试、跑分、着色器编译、.NET 构建与截图采集）必须经 `just` 配方；没有现成配方时用 `just q-run <cmd>`，跑分用 `just q-bench <cmd>`，严禁裸跑 `cargo` / `dotnet` / `glslc` 等。
- 开窗交互程序只把编译段排队，编译完直接运行二进制，避免常驻窗口长期占用全局锁或被降到 Idle 优先级。

## Agent skills

### Issue tracker

issue 与 spec 存放在本仓库的 GitHub Issues 中，使用 `gh` CLI 操作。详见 `docs/agents/issue-tracker.md`。

### Triage labels

工作流状态由 GitHub 原生 Issue Status（`Backlog` / `Todo` / `In progress` / `In review`）承载，例外分诊标签为 `needs-triage` / `needs-info` / `ready-for-human`（默认工单归 Agent）。详见 `docs/agents/triage-labels.md`。

### Domain docs

单上下文（single-context）布局：根目录 `GLOSSARY.md` + `docs/adr/`，缺失时静默继续。详见 `docs/agents/domain.md`。

## 状态持久化红线（ADR-0062）

- 新增 `ScrollableArea` 或可恢复 UI 控件状态时，必须显式声明 `ScrollPersistence::Persist(PersistKey)` 或 `ScrollPersistence::Ephemeral`（禁止绕过或隐式忽略），且框架层严禁引入磁盘 I/O；接入细节按需查阅 `docs/persistence-guide.md`。

## 外部桌面应用接入规范（Facade 优先）

- **唯一推荐入口**：外部桌面应用（如子模块调用方）应直接依赖 `crates/unbound-ui`（即 `unbound-ui` crate），实现 `UnboundApp` trait 并调用 `run_app(AppConfig::default(), app)`；**禁止**在应用业务层直接手拼底层 `Gpu` / `Swapchain` / `AtlasSet` / `PlatformWindow` 样板。
- **默认无边框自绘标题栏**：`AppConfig::default()` 已启用 `custom_title_bar: true`（`decorations: false` + 内置 `TitleBarWidget` 拖拽、双击最大化与三键控制），应用只需绘制 `ctx.content_rect()` 内的内容区。
- **文本与零卡顿刷新**：文本统一经 `UiCanvas::text` / `UiCanvas::text_elided` 渲染（自动走 `TextSystem` + `AtlasSet` 上传）；后台 I/O 必须在独立线程执行，并通过 `WakeHandle::wake()` 唤醒静止的 `FramePacer`，严禁在绘制或事件回调中阻塞网络/IPC。
- **极简参考**：直接参照 `crates/unbound-ui/examples/hello_window.rs`（约 50 行即可完整运行）。

## 解析矢量描边原语红线

- 绘制圆弧或圆环必须使用单图元解析原语 `primitive::arc_stroke`（`PRIM_ARC`），绘制二/三次贝塞尔曲线使用 `quad_bezier_stroke` / `cubic_bezier_stroke`；严禁在三角函数或参数循环中通过 `surface()` 贴点或 `curve_stroke()` 折线逼近圆弧/曲线（由 `scripts/check_no_dot_stamping.py` 静态门禁强制拦截）。
- 通用矢量与动画图标的描边线宽必须随光学尺寸比例缩放（覆盖 `16px` 控件图标至 `72px+` Hero 大图标），禁止写死小尺寸像素上限导致大图标笔触失真。

## 图标色彩与分层风格红线（ADR-0078）

- **默认单色、受控分层**：工具栏/菜单/HUD/普通设置卡等 Chrome 操作图标一律使用单色（`FluentIcon` / `SvgColorMode::Monochrome`）或仅消费主题令牌的双色预设（`DuotonePreset`）；严禁在普通操作控件中引入硬编码多色图标。
- **彩色白名单**：`FluentColorIcon` 与 `SvgColorMode::Multicolor` 仅限用于文件/媒体/磁盘/标签等实体对象（`FilesAndWorkspace`）、设置中心顶层 `NavigationView` 分类轨（`Settings`）及 `72px+` Hero/品牌空状态；完整分层矩阵与下游应用约束按需查阅 `docs/icon-style-guide.md`。

## 统一焦点契约与导航红线（ADR-0165）

- **强制显式声明 `FOCUS_CONTRACT`**：新建任何 `UiWidget` 实现时必须在 `impl ... UiWidget for ...` 块内显式声明 `const FOCUS_CONTRACT: FocusContract`（严禁提供默认值或静默依赖裸 `FocusNode` 补发）；纯装饰控件须明确标注 `FocusContract::Decorative`，复合自定义控件须标注 `FocusContract::CompositeCustom { reason }` 并说明原因。
- **复用 `NavTopology` / `step_nav` 并分离焦点与选中**：集合、网格、虚拟集合、树形与独占视图的方向键/翻页/首尾导航必须复用 `unbound_input::focus::nav::{NavTopology, step_nav}`（不规则几何走 `step_nav_with_custom`），严禁在控件内重复手写方向键算术；状态设计必须严格分离 `focused_index`（焦点/`ActiveDescendant`）与 `selected_index`（仅 `FollowFocus` 移焦或显式 `Confirm` 时更新）。
- **子键派生禁用硬编码魔数**：禁止在控件代码中以 `^ 0x...` 硬编码 XOR 魔数直接构造 `ScopeId::from_raw` / `FocusId::new` / `with_active_descendant`，必须统一使用 `unbound_input::{derive_scope_id, derive_focus_id, derive_item_id}`；虚拟化集合与树控件须具备 `active_descendant` 与 `with_shortcut_context` 语义投影。
- **提交前静态门禁**：涉及控件或焦点改动提交前须通过 `python3 scripts/check_focus_contract.py --self-test && python3 scripts/check_focus_contract.py`（已接入 `just check-focus-contract`、`just gate-check` 与 `.github/workflows/gate.yml`）。
