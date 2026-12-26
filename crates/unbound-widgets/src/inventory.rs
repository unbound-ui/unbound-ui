// lang-allow: 自动生成中文 WinUI 3 生态控件清单文档（docs/winui3-control-inventory.md）

use std::fmt::Write as _;

use crate::WidgetCatalogId;
use crate::canonical::{
    BASELINE_COUNT, COMMUNITY_COUNT, ControlCategory, ControlClass, ControlOrigin, ControlRoadmap,
    EXCLUSIVE_COUNT, ParityCoverage, RoadmapTier,
};

#[must_use]
pub fn render_winui3_inventory_markdown() -> String {
    let mut out = String::with_capacity(24 * 1024);
    let implemented_total = WidgetCatalogId::COUNT;
    let planned_total = ControlRoadmap::COUNT;
    let ecosystem_total = implemented_total + planned_total;

    let _ = writeln!(out, "# WinUI 3 控件对齐、缺失与自有独有控件全量清单\n");
    let _ = writeln!(
        out,
        "> 本文档由 `just gen-inventory` 基于 `crates/unbound-widgets` 编译期元数据（`WidgetCatalogId` 与 `ControlRoadmap`）自动生成，请勿手工编辑。一致性由 `just gate-check` 自动校验。\n"
    );
    let _ = writeln!(
        out,
        "所有命名均以官方/原项目规范名为主键，按四正交维度管理：**`ControlClass`（工程对齐层级） × `ControlOrigin`（具体出处项目） × `ControlStatus`（实现状态） × `ParityCoverage`（真机像素对照边界）**。\n"
    );

    let _ = writeln!(out, "## 一、总览统计\n");
    let _ = writeln!(out, "| 维度 | `ControlClass` | 数量 | 说明 |");
    let _ = writeln!(out, "| --- | --- | --- | --- |");
    let _ = writeln!(
        out,
        "| **已实现 · WinUI 3 官方基准对齐控件** | `Baseline` | **{BASELINE_COUNT}** | 已实现真实发射器并纳入 `WidgetCatalogId`，直接参与 1:1 像素差分（含 1 项内部原语） |"
    );
    let _ = writeln!(
        out,
        "| **已实现 · 社区生态扩展控件** | `Community` | **{COMMUNITY_COUNT}** | 对应 Windows Community Toolkit 与主流开源社区库扩展组件（含 `SettingsCard` / `SettingsExpander`） |"
    );
    let _ = writeln!(
        out,
        "| **已实现 · Unbound 自有独有控件** | `Exclusive` | **{EXCLUSIVE_COUNT}** | WinUI 3 无对应物，面向节点图、时间轴、代码/终端与数据工作台的自有组件 |"
    );
    let _ = writeln!(
        out,
        "| **已实现小计（`WidgetCatalogId`）** | — | **{implemented_total}** | 全部受 `Stable Shape` 探针与 100% 展台发射器覆盖率门禁约束 |"
    );
    let _ = writeln!(
        out,
        "| **未实现 · 生态规划路线图（`ControlRoadmap`）** | `Baseline` / `Community` | **{planned_total}** | T1: {} / T2: {} / T3: {}，在 `apps/showcase` 以虚线占位呈现 |",
        ControlRoadmap::T1_COUNT,
        ControlRoadmap::T2_COUNT,
        ControlRoadmap::T3_COUNT
    );
    let _ = writeln!(
        out,
        "| **生态总计** | — | **{ecosystem_total}** | 已实现 ({implemented_total}) + 规划中 ({planned_total}) |\n"
    );

    let _ = writeln!(out, "## 二、按真机对照覆盖边界（`ParityCoverage`）汇总\n");
    let _ = writeln!(
        out,
        "| `ParityCoverage` | 显示标签 | Baseline | Community | Exclusive | 合计 | 真机对照资格 | 说明 |"
    );
    let _ = writeln!(out, "| --- | --- | --- | --- | --- | --- | --- | --- |");
    for coverage in ParityCoverage::ALL {
        let baseline_cnt = WidgetCatalogId::ids_with_parity_coverage(coverage)
            .filter(|id| id.class() == ControlClass::Baseline)
            .count();
        let community_cnt = WidgetCatalogId::ids_with_parity_coverage(coverage)
            .filter(|id| id.class() == ControlClass::Community)
            .count();
        let exclusive_cnt = WidgetCatalogId::ids_with_parity_coverage(coverage)
            .filter(|id| id.class() == ControlClass::Exclusive)
            .count();
        let total = baseline_cnt + community_cnt + exclusive_cnt;
        let eligibility = if coverage.expects_reference_parity() {
            "纳入 1:1 真机差分"
        } else {
            "不纳入 1:1 差分"
        };
        let description = match coverage {
            ParityCoverage::ReferenceBacked => "具备真实 WinUI 3 / 社区 8.x NuGet 真机参考宿主配方",
            ParityCoverage::NoUpstreamWinUi3Package => {
                "停留在 UWP 7.x 或无原生 WinUI 3 对应包，严禁手写假人凑对照"
            }
            ParityCoverage::InternalPrimitive => "行级或内部合成原语，由上层完整控件承担真机对照",
            ParityCoverage::HostOrHardwareDependent => {
                "依赖外部进程、硬件流或顶层 OS 窗口宿主，无法静态离屏截图，走契约与结构单测"
            }
            ParityCoverage::ExclusiveNative => {
                "Unbound 自有独有控件，WinUI 3 无对应物，走 Fluent 规律巡检"
            }
        };
        let _ = writeln!(
            out,
            "| `{coverage:?}` | {} | {baseline_cnt} | {community_cnt} | {exclusive_cnt} | **{total}** | {eligibility} | {description} |",
            coverage.label()
        );
    }
    let _ = writeln!(out);

    let _ = writeln!(out, "## 三、按具体出处项目（`ControlOrigin`）汇总\n");
    let _ = writeln!(
        out,
        "| `ControlOrigin` | 显示名称 | `ControlClass` | 已实现 | 规划中 | 合计 | 参考来源 |"
    );
    let _ = writeln!(out, "| --- | --- | --- | --- | --- | --- | --- |");
    for origin in ControlOrigin::ALL {
        let impl_cnt = WidgetCatalogId::ids_in_origin(origin).count();
        let plan_cnt = ControlRoadmap::by_origin(origin).count();
        let total = impl_cnt + plan_cnt;
        let _ = writeln!(
            out,
            "| `{origin:?}` | {} | `{:?}` | {impl_cnt} | {plan_cnt} | {total} | [Link]({}) |",
            origin.label(),
            origin.default_class(),
            origin.reference_url()
        );
    }
    let _ = writeln!(out);

    let _ = writeln!(out, "## 四、按功能分类（`ControlCategory`）汇总\n");
    let _ = writeln!(
        out,
        "| `ControlCategory` | 英文标签 | 已实现 | 规划中 | 合计 |"
    );
    let _ = writeln!(out, "| --- | --- | --- | --- | --- |");
    for cat in ControlCategory::ALL {
        let impl_cnt = cat.count();
        let plan_cnt = ControlRoadmap::by_category(cat).count();
        let total = impl_cnt + plan_cnt;
        let _ = writeln!(
            out,
            "| `{cat:?}` | {} | {impl_cnt} | {plan_cnt} | {total} |",
            cat.label()
        );
    }
    let _ = writeln!(out);

    let _ = writeln!(
        out,
        "## 五、已实现控件清单（`WidgetCatalogId` · 共 {implemented_total} 项）\n"
    );
    for (section_title, class) in [
        (
            "5.1 WinUI 3 官方基准对齐控件（Baseline）",
            ControlClass::Baseline,
        ),
        ("5.2 社区生态扩展控件（Community）", ControlClass::Community),
        (
            "5.3 Unbound 自有独有控件（Exclusive）",
            ControlClass::Exclusive,
        ),
    ] {
        let items: Vec<WidgetCatalogId> = WidgetCatalogId::ids_in_class(class).collect();
        let _ = writeln!(out, "### {section_title}（{} 项）\n", items.len());
        let _ = writeln!(
            out,
            "| `WidgetCatalogId` | 规范名 | `ControlCategory` | `ControlOrigin` | `ParityCoverage` | 源码模块 |"
        );
        let _ = writeln!(out, "| --- | --- | --- | --- | --- | --- |");
        for id in items {
            let _ = writeln!(
                out,
                "| `{id:?}` | {} | `{}` | `{}` | `{:?}` | `{}.rs` |",
                id.winui3_name(),
                id.category().label(),
                id.origin().label(),
                id.parity_coverage(),
                id.module_name()
            );
        }
        let _ = writeln!(out);
    }

    let _ = writeln!(
        out,
        "## 六、未实现生态扩充路线图（`ControlRoadmap` · 共 {planned_total} 项）\n"
    );
    for (title, tier) in [
        (
            "6.1 T1 · Microsoft WinUI 3 官方未覆盖 / 扩展控件",
            RoadmapTier::T1,
        ),
        (
            "6.2 T2 · Windows Community Toolkit 8.x & Labs",
            RoadmapTier::T2,
        ),
        ("6.3 T3 · 主流开源社区项目标杆控件", RoadmapTier::T3),
    ] {
        let entries: Vec<_> = ControlRoadmap::by_tier(tier).collect();
        let _ = writeln!(out, "### {title}（{} 项）\n", entries.len());
        let _ = writeln!(
            out,
            "| ID | 规范名 | `ControlOrigin` | `ControlCategory` | 梯队 | 目标定位 |"
        );
        let _ = writeln!(out, "| --- | --- | --- | --- | --- | --- |");
        for entry in entries {
            let _ = writeln!(
                out,
                "| `{}` | **{}** | `{}` | `{}` | `{}` | {} |",
                entry.id,
                entry.canonical_name,
                entry.origin.label(),
                entry.category.label(),
                entry.tier.label(),
                entry.summary
            );
        }
        let _ = writeln!(out);
    }

    out
}
