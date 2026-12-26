# justfile — 项目统一任务入口（由 just 层托管）
# 框架区在下方托管块内，由模板更新原位替换；块外的项目专属区归项目所有。
# 重型任务直接走 `bque run -- <cmd>`，性能跑分走 `bque bench -- <cmd>`（bque 层不再产出包装配方）。
# PENGJ_TEMPLATE_START
set minimum-version := "1.56.0"
[unix]
set shell := ["sh", "-uc"]
[windows]
set shell := ["pwsh", "-NoProfile", "-Command"]
[unix]
export PATH := env('XDG_DATA_HOME', env('HOME', '') + '/.local/share') + '/pengj-templates/bin:' + env('HOME', '') + '/.local/bin:' + env('PATH', '')
# 允许项目专属区用同名 recipe 覆盖框架配方（例如 `test` 前需要先产出某个产物），避免去改受管的 import 文件。
set allow-duplicate-recipes := true


import '.pengj-templates/just/gate.just'


import '.pengj-templates/just/worktree.just'

import '.pengj-templates/just/rust-ci.just'

import '.pengj-templates/just/release.just'

import '.pengj-templates/just/rust-workspace.just'


# 列出所有可用任务
default:
    @just --list

# 环境自检：工具链、提交钩子与工作区链接（可用 .pengj-templates/scripts/doctor.d/ 扩展）
doctor *ARGS:
    @pengj-templates-cli doctor --dir . {{ARGS}}
# PENGJ_TEMPLATE_END

# ---------------------------------------------------------------------------
# 项目专属区：模板更新只替换上方托管块，本区域归项目所有、完整保留。
# 在这里登记项目自己的 recipe；新增重任务请直接调用 `bque run -- <cmd>` / `bque bench -- <cmd>`，
# 不要裸跑 cargo / cmake / ninja / pnpm build / tsc 等编译命令。
# ---------------------------------------------------------------------------

# 排队约定：重型命令整条走 `bque run --` / `bque bench --`（bque 是 Windows 全局锁，`[unix]` 分支直跑）。
# 开窗交互程序（showcase / gallery / example）只把编译段排队，编译完立即释放全局锁并以前台
# 优先级直接运行二进制；若把常驻窗口塞进 bque，会长期阻塞其他工作树编译，还会让窗口跑在 Idle 优先级。

# 运行组件展台（可视验收台：开窗查看所有图元）
# 示例：just showcase 或 just showcase -- --shot shot.png
[windows]
showcase *ARGS:
    @bque run --observer -- cargo build -p showcase
    @& "{{CARGO_TARGET_DIR}}/debug/showcase.exe" {{ARGS}}
[unix]
showcase *ARGS:
    @cargo build -p showcase
    @"{{CARGO_TARGET_DIR}}/debug/showcase" {{ARGS}}

# 运行组件展台 Release 构建（可视验收与冷启动测速：跳过调试断言与默认校验层）
# 示例：just showcase-release 或 just showcase-release -- --shot shot.png
[windows]
showcase-release *ARGS:
    @bque run --observer -- cargo build --release -p showcase
    @& "{{CARGO_TARGET_DIR}}/release/showcase.exe" {{ARGS}}
[unix]
showcase-release *ARGS:
    @cargo build --release -p showcase
    @"{{CARGO_TARGET_DIR}}/release/showcase" {{ARGS}}

# 运行全链路演示程序
# 示例：just gallery 或 just gallery -- --kpi
[windows]
gallery *ARGS:
    @bque run -- cargo build -p gallery
    @& "{{CARGO_TARGET_DIR}}/debug/gallery.exe" {{ARGS}}
[unix]
gallery *ARGS:
    @cargo build -p gallery
    @"{{CARGO_TARGET_DIR}}/debug/gallery" {{ARGS}}

# ---------------------------------------------------------------------------
# 参考图与像素差分（WinUI 3 基准）
#
# 唯一入口是 `just parity <动词>`，五个动词分别对应「全闭环 / 采参考图 / 跑差分 /
# 人工翻页 / 看报告」。两侧的 `--refresh` 同义：不要相信缓存。
# 参考图固定在 tools/winui-reference/captures（绝对路径），与调用者的工作目录无关。
# 宿主已把强调色钉死为 Fluent 蓝；系统强调色变化、或参考图早于「钉死强调色」改动时，
# 必须 `just parity capture --refresh --theme all`。
# ---------------------------------------------------------------------------

# parity 统一入口（动词：all | capture | diff | review | report，缺省 all）
# 示例：just parity / just parity review / just parity diff --control Button --refresh
parity action="all" *ARGS:
    @just "parity-{{action}}" {{ARGS}}

# 全闭环：增量采集参考图 → ROI 四门禁差分；`--refresh` 等公共旗标会同时作用于两段
[windows]
parity-all *ARGS:
    @just parity-capture {{ARGS}}
    @just parity-diff {{ARGS}}
[unix]
parity-all *ARGS:
    @echo "parity-all needs Windows (WinUI 3 reference host)" >&2
    @exit 1

# 采集 WinUI 3 参考图（增量；命中指纹缓存的用例毫秒级跳过）
[windows]
parity-capture *ARGS:
    @just _parity-build
    @just _parity-exe --out "{{justfile_directory()}}/tools/winui-reference/captures" {{ARGS}}
[unix]
parity-capture *ARGS:
    @echo "parity-capture needs Windows (WinUI 3 reference host)" >&2
    @exit 1

# 人工翻页检视：打开参考宿主逐页看（←/→ 或 PgUp/PgDn 翻页、Ctrl+S 导出本页、Esc 退出）
# 缺省同时装载浅色与深色两套页面；需要只看一套时再传 `--theme light|dark` 覆盖。
[windows]
parity-review *ARGS:
    @just _parity-build
    @just _parity-exe --review --theme all --out "{{justfile_directory()}}/tools/winui-reference/captures" {{ARGS}}
[unix]
parity-review *ARGS:
    @echo "parity-review needs Windows (WinUI 3 reference host)" >&2
    @exit 1

# 只跑差分：本框架侧离屏渲染 + ROI 四门禁，产出 target/parity/report.json
# 本命令绝不重采 WinUI 3 参考图；参考图过期请先 `just parity capture --refresh --theme all`。
# 示例：just parity diff --control Button --refresh / just parity diff --only-failed
[windows]
parity-diff *ARGS:
    @bque run -- cargo run -p showcase -- parity-diff --reference tools/winui-reference/captures --out target/parity {{ARGS}}
[unix]
parity-diff *ARGS:
    @cargo run -p showcase -- parity-diff --reference tools/winui-reference/captures --out target/parity {{ARGS}}

# 打开展台的 Pixel parity 报告页（参考图 / 本框架 / 热力图三列并排）
[windows]
parity-report *ARGS:
    @bque run -- cargo build -p showcase
    @& "{{CARGO_TARGET_DIR}}/debug/showcase.exe" gallery --page ParityReport {{ARGS}}
[unix]
parity-report *ARGS:
    @cargo build -p showcase
    @"{{CARGO_TARGET_DIR}}/debug/showcase" gallery --page ParityReport {{ARGS}}

# WinUI 3 参考宿主的唯一构建入口；WinAppSDK 走自包含，不要求机器预装 Windows App Runtime。
# Windows 的 PATH 里 `C:\Program Files\dotnet` 只有 runtime、没有 SDK，直接写 `dotnet build`
# 会解析到空壳并报 "No .NET SDKs were found"；前置解析脚本会挑出带 SDK 的 dotnet，
# 找不到时直接给出可照做的建议（安装 SDK / 设置 DOTNET_ROOT）并以非零退出。
[windows]
_parity-build:
    @$sdk = & pwsh -NoProfile -File "{{justfile_directory()}}/scripts/parity/resolve-dotnet-sdk.ps1"; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; bque run -- "$sdk" build tools/winui-reference/WinUiReference.csproj -c Release -p:Platform=x64 -p:WindowsAppSDKSelfContained=true -r win-x64

# 直接运行参考宿主（开窗程序不占全局锁；编译段已经在 _parity-build 里排过队）
[windows]
_parity-exe *ARGS:
    @& "{{justfile_directory()}}/tools/winui-reference/bin/x64/Release/net8.0-windows10.0.19041.0/win-x64/WinUiReference.exe" {{ARGS}}

# 编译 Vulkan 着色器（slangc 逐个编译并校验，同样纳入排队）
[windows]
compile-shaders:
    @bque run -- bash scripts/compile-shaders.sh
[unix]
compile-shaders:
    @bash scripts/compile-shaders.sh

# 运行指定示例程序
# 示例：just example 01_hello_counter
[windows]
example NAME *ARGS:
    @bque run -- cargo build -p unbound-app --example {{NAME}}
    @& "{{CARGO_TARGET_DIR}}/debug/examples/{{NAME}}.exe" {{ARGS}}
[unix]
example NAME *ARGS:
    @cargo build -p unbound-app --example {{NAME}}
    @"{{CARGO_TARGET_DIR}}/debug/examples/{{NAME}}" {{ARGS}}

# 运行所有示例程序的无头自检套件
[windows]
test-examples:
    @bque run -- cargo nextest run -p unbound-app --examples
[unix]
test-examples:
    @cargo nextest run -p unbound-app --examples

# 运行文本渲染性能与构建裁剪基准测试套件（走 bque bench，秒级挂起后台编译）
[windows]
text-baseline *ARGS:
    @bque bench -- cargo nextest run -p unbound-text --test text_render_baseline --all-features --release --no-capture {{ARGS}}
[unix]
text-baseline *ARGS:
    @cargo nextest run -p unbound-text --test text_render_baseline --all-features --release --no-capture {{ARGS}}

# app-guest 的 host_roundtrip 集成测试要加载真实 cdylib，而 `cargo nextest run`
# 不保证在 target/<profile> 下生成该产物，故先显式构建一次，避免干净环境硬失败。
# 覆盖机制见托管块的 allow-duplicate-recipes。

# 快速测试：跳过 doc-tests，支持按包（-p <crate>）或用例名过滤；未指定 -p 时覆盖全工作区；
# 强制通过 cargo-nextest 的 fast 档位执行（零回退）。
# 提示：跑 unbound-app 测试请优先用 just test-fast -p unbound-app（或手跑 cargo nextest run -p unbound-app --lib --tests），跳过 10 个 examples/ 二进制避免无谓重编。
# 示例：just test-fast / just test-fast -p unbound-app / just test-fast -p showcase text_render
[windows]
test-fast *ARGS:
    @$raw = '{{ARGS}}'; $hasPkg = $raw -match '(^|\s)(-p|--package)(\s|=|$)'; $needGuest = (-not $hasPkg) -or ($raw -match '(^|\s|=)app-guest(\s|$)'); if ($needGuest) { bque run -- cargo build -p app-guest; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE } }; if ($hasPkg) { bque run -- cargo nextest run --profile fast --all-features --lib --bins --tests {{ARGS}} } else { bque run -- cargo nextest run --profile fast --workspace --all-features --lib --bins --tests {{ARGS}} }
[unix]
test-fast *ARGS:
    @set -e; has_pkg=0; need_guest=0; \
    for arg in {{ARGS}}; do \
        case "$arg" in \
            -p=app-guest|--package=app-guest) has_pkg=1; need_guest=1 ;; \
            -p|--package|-p=*|--package=*) has_pkg=1 ;; \
            app-guest) need_guest=1 ;; \
        esac; \
    done; \
    if [ "$has_pkg" -eq 0 ] || [ "$need_guest" -eq 1 ]; then cargo build -p app-guest; fi; \
    if [ "$has_pkg" -eq 1 ]; then \
        cargo nextest run --profile fast --all-features --lib --bins --tests {{ARGS}}; \
    else \
        cargo nextest run --profile fast --workspace --all-features --lib --bins --tests {{ARGS}}; \
    fi

# 覆盖框架 test：先产出 app-guest cdylib，再强制通过 cargo-nextest 跑全量测试并补跑 doc-tests 保证覆盖等价（零回退）。
[windows]
test *ARGS:
    @bque run -- cargo build -p app-guest
    @bque run -- cargo nextest run --workspace --all-features {{ARGS}}
    @bque run -- cargo test --workspace --all-features --doc {{ARGS}}
[unix]
test *ARGS:
    @cargo build -p app-guest
    @cargo nextest run --workspace --all-features {{ARGS}}
    @cargo test --workspace --all-features --doc {{ARGS}}


# ---------- 共享编译目录（worktree 层） ----------

# 编译产物落在仓库外、按机器推导的共享目录，多个工作树/多份克隆复用同一份依赖产物。
# 推导逻辑只有 CLI 一份；框架配方与 `just wt-check` 读的是同一个值，这里导出给整份
# justfile，showcase/gallery/example 这类直连 cargo 的 recipe 同样继承。
export CARGO_TARGET_DIR := if os_family() == "windows" {
    `$d = if (Get-Command pengj-templates-cli -ErrorAction SilentlyContinue) { pengj-templates-cli worktree target-dir --dir . 2>$null }; if ($LASTEXITCODE -eq 0 -and $d) { $d } elseif ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }`
} else {
    `PATH="${XDG_DATA_HOME:-$HOME/.local/share}/pengj-templates/bin:$HOME/.local/bin:$PATH"; command -v pengj-templates-cli >/dev/null 2>&1 && pengj-templates-cli worktree target-dir --dir . 2>/dev/null || printf '%s' "${CARGO_TARGET_DIR:-target}"`
}

# ---------------------------------------------------------------------------
# 控件清单单源自动生成与一致性门禁（ADR-0048）
# ---------------------------------------------------------------------------

# 由 WidgetCatalogId 与 ControlRoadmap 自动生成 docs/winui3-control-inventory.md
[windows]
gen-inventory:
    @bque run -- cargo run -p unbound-widgets --example gen_inventory -- --write docs/winui3-control-inventory.md
[unix]
gen-inventory:
    @cargo run -p unbound-widgets --example gen_inventory -- --write docs/winui3-control-inventory.md

# 只读校验 docs/winui3-control-inventory.md 是否与编译期元数据一致
[windows]
check-inventory:
    @bque run -- cargo run -p unbound-widgets --example gen_inventory -- --check docs/winui3-control-inventory.md
[unix]
check-inventory:
    @cargo run -p unbound-widgets --example gen_inventory -- --check docs/winui3-control-inventory.md

# 校验组件层是否存在循环贴点画线反模式（零编译门禁）
check-no-dot-stamping:
    @python3 scripts/check_no_dot_stamping.py

# 校验已收口的集成测试目录禁止新增顶层散落 *.rs 文件（零编译门禁）
check-integration-test-layout:
    @python3 scripts/check_integration_test_layout.py

# 校验弹窗与模态框自适应高度防回退门禁（零编译门禁，ADR-0106）
check-popup-adaptive-height:
    @python3 scripts/check_popup_adaptive_height.py

# 校验核心浮层材质通道与遗留 Z 序常量静态防回退门禁（零编译门禁，ADR-0126）
check-overlay-hygiene:
    @python3 scripts/check_overlay_hygiene.py --self-test
    @python3 scripts/check_overlay_hygiene.py

# 校验组件与宿主是否存在绕过 CommandId 的物理按键硬编码反模式（零编译门禁，ADR-0119）
check-no-hardcoded-shortcuts:
    @python3 scripts/check_no_hardcoded_shortcuts.py --self-test
    @python3 scripts/check_no_hardcoded_shortcuts.py

# 校验工作区 UTF-8 字符串切片安全防回潮门禁（零编译门禁，#1929）
check-utf8-slice:
    @python3 scripts/check_utf8_slice.py --self-test
    @python3 scripts/check_utf8_slice.py

# 校验图标交互微动效 M0-M4 静态防回潮守卫（零编译门禁，Spec #1918）
check-icon-motion-hygiene:
    @python3 scripts/check_icon_motion_hygiene.py --self-test
    @python3 scripts/check_icon_motion_hygiene.py

# 校验分节间距与强类型设置容器静态防回潮守卫（零编译门禁，Spec #2017 / ADR-0079 Phase 7）
check-section-spacing-hygiene:
    @python3 scripts/check_section_spacing_hygiene.py --self-test
    @python3 scripts/check_section_spacing_hygiene.py

# 校验设置视图 i18n、水平容器嵌套 row_start 与 TextInputDesc::with_label 静态防错守卫（零编译门禁，Spec #2052 / #2055）
check-settings-i18n-and-layout-hygiene:
    @python3 scripts/check_settings_i18n_and_layout_hygiene.py --self-test
    @python3 scripts/check_settings_i18n_and_layout_hygiene.py

# 校验 Showcase 零豁免视觉卫生防回退门禁（零编译门禁，Spec #2074 / #2077）
check-showcase-visual-hygiene:
    @python3 scripts/check_showcase_visual_hygiene.py --self-test
    @python3 scripts/check_showcase_visual_hygiene.py

# 校验面向用户 UI 文案不泄露内部开发信息静态门禁（零编译门禁）
check-ui-copy-hygiene:
    @python3 scripts/check_ui_copy_hygiene.py --self-test
    @python3 scripts/check_ui_copy_hygiene.py

# 校验防误触拖拽守卫防绕过静态门禁（零编译门禁，ADR-0140 / #2069）
check-drag-guard-hygiene:
    @python3 scripts/check_drag_guard_hygiene.py --self-test
    @python3 scripts/check_drag_guard_hygiene.py

# 校验分割条 Resize 光标白名单与旧手写分割条防回潮静态门禁（零编译门禁，Spec #2256 / #2261）
check-splitter-hygiene:
    @python3 scripts/check_splitter_hygiene.py --self-test
    @python3 scripts/check_splitter_hygiene.py

# 校验单背景控件单图元描边防回退静态门禁（零编译门禁，PR #2109）
check-single-primitive-stroke:
    @python3 scripts/check_single_primitive_stroke.py --self-test
    @python3 scripts/check_single_primitive_stroke.py

# 校验技能文档与术语表中的 ADR 引用是否存在对应 ADR 文件（零编译门禁）
check-adr-refs:
    @python3 scripts/check_adr_refs.py --self-test
    @python3 scripts/check_adr_refs.py

# 校验非测试 Rust 源码不新增裸 #[allow(clippy::...)] 棘轮门禁（零编译门禁）
check-bare-allow:
    @python3 scripts/check_bare_allow.py --self-test
    @python3 scripts/check_bare_allow.py

check-i18n-escape-ratchet:
    @python3 scripts/check_i18n_escape_ratchet.py --self-test
    @python3 scripts/check_i18n_escape_ratchet.py

# 校验 unbound-ui 门面 crate 公开函数签名引用的子 crate 类型均已顶层重导出（零编译门禁）
check-facade-reexports:
    @python3 scripts/check_facade_reexports.py --self-test
    @python3 scripts/check_facade_reexports.py

# 校验 docs/migrations/*.md 中 Rust 迁移示例引用的 Type::method() 与现行源码一致（零编译门禁）
check-migration-snippets:
    @python3 scripts/check_migration_snippets.py --self-test
    @python3 scripts/check_migration_snippets.py

# 校验列表过渡快照孤岛、冻结动态控件清单与内建应用动态列表循环静态防逃逸守卫（零编译门禁，Spec #2086 / ADR-0129）
check-list-transition-hygiene:
    @python3 scripts/check_list_transition_hygiene.py --self-test
    @python3 scripts/check_list_transition_hygiene.py

# 校验 UiWidget::FOCUS_CONTRACT 显式声明、禁用硬编码 XOR 魔数键与虚拟/树控件语义投影（零编译门禁，ADR-0164）
check-focus-contract:
    @python3 scripts/check_focus_contract.py --self-test
    @python3 scripts/check_focus_contract.py

# 校验核心集合/列头 Desc SkeletonDerivable 全覆盖与显式非默认 SKELETON_CONTRACT（零编译门禁，ADR-0166）
check-skeleton-contract:
    @python3 scripts/check_skeleton_contract.py --self-test
    @python3 scripts/check_skeleton_contract.py

# ---------------------------------------------------------------------------
# Diff-scoped 增量静态检查（仅覆盖相对 origin/main 变动文件与受影响 crate）
# ---------------------------------------------------------------------------

# 仅对相对 origin/main 变动的 .rs 文件执行 `rustfmt --skip-children --check`（支持 `--base <ref>` / `--fix` / `--dry-run`）
fmt-diff *ARGS:
    @python3 scripts/diff_scoped_check.py fmt-diff {{ARGS}}

# 增量编译守卫：检查 unbound-settings 及跨 crate showcase 二进制（尽早捕获穷尽 match 断裂）
[windows]
check-settings:
    @bque run -- cargo check -p unbound-settings --all-targets --all-features
    @bque run -- cargo check -p showcase --bin showcase
[unix]
check-settings:
    @cargo check -p unbound-settings --all-targets --all-features
    @cargo check -p showcase --bin showcase

# 增量编译守卫：检查 unbound-ui / unbound-app / unbound-settings 及跨 crate showcase 二进制
[windows]
check-ui:
    @bque run -- cargo check -p unbound-ui -p unbound-app -p unbound-settings --lib --tests --all-features
    @bque run -- cargo check -p showcase --bin showcase
[unix]
check-ui:
    @cargo check -p unbound-ui -p unbound-app -p unbound-settings --lib --tests --all-features
    @cargo check -p showcase --bin showcase

# 跨 crate 反向依赖闭包增量测试（计算受改动影响的反向依赖闭包并执行 nextest + showcase 编译守卫）
[windows]
test-affected-closure *ARGS:
    @python3 scripts/affected_closure.py --bque {{ARGS}}
[unix]
test-affected-closure *ARGS:
    @python3 scripts/affected_closure.py {{ARGS}}

# 仅对相对 origin/main 发生 Rust 源码或清单变动的 crate 执行 `cargo clippy --all-targets --all-features -- -D warnings`
[windows]
clippy-changed *ARGS:
    @python3 scripts/diff_scoped_check.py clippy-changed --bque {{ARGS}}
[unix]
clippy-changed *ARGS:
    @python3 scripts/diff_scoped_check.py clippy-changed {{ARGS}}

# 覆盖框架 gate-check：在注释与提交门禁之外同步校验清单文档、矢量描边、集成测试单二进制布局、弹窗自适应高度与快捷键静态防回潮门禁
gate-check:
    @pengj-templates-cli gate check
    @just check-no-dot-stamping
    @just check-integration-test-layout
    @just check-popup-adaptive-height
    @just check-overlay-hygiene
    @just check-no-hardcoded-shortcuts
    @just check-utf8-slice
    @just check-icon-motion-hygiene
    @just check-section-spacing-hygiene
    @just check-settings-i18n-and-layout-hygiene
    @just check-ui-copy-hygiene
    @just check-showcase-visual-hygiene
    @just check-drag-guard-hygiene
    @just check-splitter-hygiene
    @just check-single-primitive-stroke
    @just check-adr-refs
    @just check-list-transition-hygiene
    @just check-focus-contract
    @just check-skeleton-contract
    @just check-bare-allow
    @just check-i18n-escape-ratchet
    @just check-facade-reexports
    @just check-migration-snippets
    @just check-inventory
# ---------------------------------------------------------------------------
# L4 Windows 真机双进程 UIPI 跨权限拖拽自动化验收（ADR-0052）
# ---------------------------------------------------------------------------

# 在 Windows 交互式真机桌面运行双进程 UIPI 探针（CI 或非 Windows 环境显式打印原因并跳过）
[windows]
verify-uipi-l4 *ARGS:
    @bque run -- cargo run -p uipi-probe -- {{ARGS}}
[unix]
verify-uipi-l4 *ARGS:
    @echo "SKIP: verify-uipi-l4 requires an interactive Windows desktop session (non-Windows host)"
