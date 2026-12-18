---
name: winui3-parity
description: >-
  指导在 unbound-ui 中设计、编写、自检与调优 WinUI 3 及社区生态控件的真机像素对照（Parity）配方与覆盖边界。当新增或修改 WinUI 3 控件的 Parity 用例、扩展 `Catalog.cs` 与 `parity.rs`、分析 `parity-smoke` 报告/热力图进行像素调优、裁决 `ParityCoverage` 边界或登记豁免时使用。
---

# WinUI 3 像素对照（Parity）编写与调优规范

本技能约束所有 `ReferenceBacked` 控件的 Parity 配方编写、代表性用例设计、双端镜像一致性与像素调优闭环，与 `ui-design` L1（`.agents/skills/ui-design/references/L1-fluent-style/`，管视觉 Token、24 态 `Stable Shape` 与 `WidgetCapabilities`）职责正交。详细模板、T1 归类终态与 CI 命令见 [REFERENCE.md](REFERENCE.md)。

## 四条不可违背的铁律

1. **禁止空壳对比（代表性对比用例）**：每个控件必须构造能触发其核心视觉与布局特征的最小代表性场景，严禁用空白默认态凑通过。
2. **按控件类别覆盖最小代表性状态集**：交互控件必测 `normal` + `disabled`（具备选中/聚焦态时补齐 `checked` / `focused`）；纯布局与展示容器必测 `normal` + 代表性子项组合。
3. **双端镜像契约（Mirror Recipe Contract）**：`tools/winui-reference/Catalog.cs` 与 `apps/showcase/src/parity.rs` 对同一控件的尺寸约束、文案、字号、子项数量、初始选中/展开态、固定区域/时间（`en-US`、`24HourClock`）、确定性位图/矢量源与递归 `disabled` 传播必须 1:1 镜像，严禁回退 `catalog.rs` 展台 mock。
4. **诚实边界与零假人红线（No-Dummy Rule）**：严禁为外部进程/硬件/顶层窗口宿主（`HostOrHardwareDependent`）或无 WinUI 3 上游包的控件（`NoUpstreamWinUi3Package`）手写 XAML 假人凑对照。

## 标准工作流

### 1. 先判 `ParityCoverage` 边界（ADR-0053 / ADR-0058）

- 真实 WinUI 3 / 社区 8.x（或 Labs）NuGet 可静态离屏渲染 → `ReferenceBacked`。
- 依赖外部进程、硬件流或顶层 OS 窗口 → `HostOrHardwareDependent`（不写假人，走契约单测）。
- 纯内部合成原语或纯数据源 → `InternalPrimitive`。
- 无 WinUI 3 原生包 → `NoUpstreamWinUi3Package`。

### 2. 同步接入双端代码并跑秒级静态自检

1. `crates/unbound-widgets/src/canonical.rs`、`lib.rs`、`catalog.rs`、`stable_shape.rs` 与 `docs/winui3-control-inventory.md` 同步更新。
2. `tools/winui-reference/Catalog.cs` 与 `apps/showcase/src/parity.rs` 同步接入并标注 `// Mirror:` 参数摘要。
3. 提交前必跑静态契约自检：

```bash
python3 .agents/skills/winui3-parity/scripts/check_parity_contract.py
```

### 3. 原生 CI 与 Windows 真机像素差分闭环

- **门禁与单测主轨**：推送分支后由本仓库原生 `gate.yml`（commit-msg、lang-guard、`cargo fmt --check`）与分区 `ci.yml`（`linux-clippy`、`windows-check`、`linux-test (widgets)`）自动验收。
- **真机采图与像素差分**：触发 `.github/workflows/parity-smoke.yml`（按 `--control <Names>` 精准回归），或本机执行 `just parity capture` + `just parity diff`。
- **归因与像素调优（每批 ≤ 2 轮防负收益）**：下载 `parity-smoke` 上传的 `parity-report-*` Artifact，运行：

```bash
python3 .agents/skills/winui3-parity/scripts/summarize_parity_report.py <report.json_or_zip>
```

按 `invalid` → `intrinsicMismatch` → `bboxMismatch` → `mean_de` 优先级逐项修复结构性差异；满足 `bbox ±1px`、`intrinsic ±1px` 与 `mean_de ≤ 2.0` 且仅剩字形/边缘混合残差的用例，按 ADR-0028 登记 `EXEMPT_CASES` 并写明具体 `reason`；深层复合模板残差诚实保留 `fail` 追踪。
