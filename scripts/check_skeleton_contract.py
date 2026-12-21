#!/usr/bin/env python3
"""统一骨架屏契约与结构化推导静态门禁（ADR-0166 / #2625）。

检查规则：
1. R1（零存量豁免）：全部 12 个核心集合/列头 Desc（ColumnHeaderBarDesc、TableDesc、
   DataGridDesc、TreeViewDesc、ListBoxDesc、VirtualGridDesc、VirtualMasonryDesc、
   DagTableDesc、PropertyGridDesc、TreeTableDesc、GenericDataTableDesc、
   ExcelColumnFilterTableDesc）均必须在 `crates/unbound-widgets/src/` 下实现
   `SkeletonDerivable`。
2. R2：全仓 `crates/` 与 `apps/` 下所有声明 `FocusContract::VirtualCollection` /
   `FocusContract::TreeView` 或位于集合容器模块中的 `impl ... UiWidget for ...` 块，
   必须显式声明非默认 `const SKELETON_CONTRACT` 为 `SkeletonContract::Structured`
   或 `SkeletonContract::Custom { ... }`（禁止省略或退回默认 `AutoRedact`）。
3. 支持 `--self-test` 校验全部规则的正反样例。
"""

from __future__ import annotations

import argparse
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
WIDGETS_SRC = ROOT / "crates" / "unbound-widgets" / "src"

# 规则 1：全部 12 个核心集合/列头 Desc（零存量豁免）
CORE_SKELETON_DERIVABLE_DESCS: tuple[str, ...] = (
    "ColumnHeaderBarDesc",
    "TableDesc",
    "DataGridDesc",
    "TreeViewDesc",
    "ListBoxDesc",
    "VirtualGridDesc",
    "VirtualMasonryDesc",
    "DagTableDesc",
    "PropertyGridDesc",
    "TreeTableDesc",
    "GenericDataTableDesc",
    "ExcelColumnFilterTableDesc",
)

# 规则 2：集合/表格容器模块文件名
COLLECTION_MODULE_NAMES: frozenset[str] = frozenset(
    {
        "column_header_bar.rs",
        "table.rs",
        "data_grid.rs",
        "tree_view.rs",
        "list_box.rs",
        "virtual_grid.rs",
        "virtual_masonry.rs",
        "dag_table.rs",
        "property_grid.rs",
        "tree_table.rs",
        "generic_data_table.rs",
        "excel_column_filter_table.rs",
    }
)

# 匹配 `impl [<...>] [path::]SkeletonDerivable for <TypeName> ...`
IMPL_SKELETON_DERIVABLE_RE = re.compile(
    r"\bimpl\b(?:\s*<[^>]*>)?\s+(?:[A-Za-z0-9_]+::)*SkeletonDerivable\s+for\s+([A-Za-z0-9_]+)\b"
)

# 匹配 `impl [<...>] [path::]UiWidget for <TypeName> ... {`（排除泛型约束）
IMPL_UI_WIDGET_RE = re.compile(
    r"\bimpl\b(?:\s*<[^>]*>)?\s+(?:[A-Za-z0-9_]+::)*UiWidget\s+for\s+([A-Za-z0-9_]+)[^{;]*\{",
    re.S,
)

# 匹配虚拟集合或树形焦点契约
VIRTUAL_OR_TREE_CONTRACT_RE = re.compile(
    r"FocusContract::(?:VirtualCollection|TreeView)\b"
)

# 匹配显式声明的 `const SKELETON_CONTRACT: ... = ...;`
SKELETON_CONTRACT_DECL_RE = re.compile(
    r"\bconst\s+SKELETON_CONTRACT\b[^=]*=\s*([^;]+);",
    re.S,
)

# 允许的非默认骨架契约变体
NON_DEFAULT_CONTRACT_RE = re.compile(
    r"\bSkeletonContract::(?:Structured|Custom)\b"
)

# R2 临时存量豁免（按 (相对路径, 类型名) 精确登记；不得新增条目，R1 零豁免）：
# 下列 6 个 impl UiWidget 位于 #2623 未触及的 ergonomics.rs / hex_view.rs，
# 后续由单点收口 PR 补写 `const SKELETON_CONTRACT = SkeletonContract::Structured;`（或 Custom）后清空。
R2_MISSING_CONTRACT_EXEMPTIONS: dict[tuple[str, str], str] = {
    ("crates/unbound-widgets/src/ergonomics.rs", "TableDesc"): (
        "已实现 SkeletonDerivable，待在 ergonomics.rs impl UiWidget 中补写 Structured 契约"
    ),
    ("crates/unbound-widgets/src/ergonomics.rs", "DataGridDesc"): (
        "已实现 SkeletonDerivable，待在 ergonomics.rs impl UiWidget 中补写 Structured 契约"
    ),
    ("crates/unbound-widgets/src/ergonomics.rs", "TreeTableDesc"): (
        "已实现 SkeletonDerivable，待在 ergonomics.rs impl UiWidget 中补写 Structured 契约"
    ),
    ("crates/unbound-widgets/src/ergonomics.rs", "VirtualMasonryDesc"): (
        "已实现 SkeletonDerivable，待在 ergonomics.rs impl UiWidget 中补写 Structured 契约"
    ),
    ("crates/unbound-widgets/src/ergonomics.rs", "GenericDataTableDesc"): (
        "已实现 SkeletonDerivable，待在 ergonomics.rs impl UiWidget 中补写 Structured 契约"
    ),
    ("crates/unbound-widgets/src/hex_view.rs", "HexViewDesc"): (
        "存量十六进制流式视图，待显式声明 SkeletonContract::Custom { reason }"
    ),
}


def strip_cfg_test(source: str) -> str:
    """截断文件尾部的 `#[cfg(test)]` 测试段，避免测试样例触发生产规则误报。"""
    marker = "#[cfg(test)]"
    idx = source.find(marker)
    if idx != -1:
        return source[:idx]
    return source


def strip_line_comments(source: str) -> str:
    """去除 `//` 行注释内容（保留换行以维持准确行号）。"""
    out_lines: list[str] = []
    for line in source.splitlines():
        stripped = line.lstrip()
        if stripped.startswith("//"):
            out_lines.append("")
        else:
            out_lines.append(line)
    return "\n".join(out_lines)


def extract_brace_block(source: str, open_brace_idx: int) -> str:
    """从 `{` 位置提取配对大括号代码块。"""
    depth = 0
    n = len(source)
    i = open_brace_idx
    while i < n:
        ch = source[i]
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0:
                return source[open_brace_idx : i + 1]
        i += 1
    return source[open_brace_idx:]


def collect_skeleton_derivable_impls(sources: dict[str, str]) -> set[str]:
    """收集生产源码中全部实现 `SkeletonDerivable` 的类型名集合。"""
    found: set[str] = set()
    for text in sources.values():
        prod = strip_line_comments(strip_cfg_test(text))
        for match in IMPL_SKELETON_DERIVABLE_RE.finditer(prod):
            found.add(match.group(1))
    return found


def check_core_derivable_coverage(
    sources: dict[str, str],
    required_descs: tuple[str, ...] = CORE_SKELETON_DERIVABLE_DESCS,
) -> list[str]:
    """R1：校验全部核心集合/列头 Desc 均实现 `SkeletonDerivable`（零存量豁免）。"""
    found = collect_skeleton_derivable_impls(sources)
    violations: list[str] = []
    for desc in required_descs:
        if desc not in found:
            violations.append(
                f"ERROR [R1]: core descriptor `{desc}` is missing `impl SkeletonDerivable for {desc}`."
            )
    return violations


def check_impl_skeleton_contract(
    rel_path: str,
    source: str,
    exemptions: dict[tuple[str, str], str] | None = None,
) -> tuple[int, list[str]]:
    """R2：虚拟集合/树形控件及集合容器模块中的 impl UiWidget 必须声明 Structured 或 Custom。"""
    exempt_map = R2_MISSING_CONTRACT_EXEMPTIONS if exemptions is None else exemptions
    prod = strip_line_comments(strip_cfg_test(source))
    in_collection_module = pathlib.Path(rel_path).name in COLLECTION_MODULE_NAMES
    checked = 0
    violations: list[str] = []

    for match in IMPL_UI_WIDGET_RE.finditer(prod):
        type_name = match.group(1)
        block = extract_brace_block(prod, match.end() - 1)
        is_virtual_or_tree = bool(VIRTUAL_OR_TREE_CONTRACT_RE.search(block))
        if not (is_virtual_or_tree or in_collection_module):
            continue

        checked += 1
        if (rel_path, type_name) in exempt_map:
            continue

        decl = SKELETON_CONTRACT_DECL_RE.search(block)
        line_no = prod[: match.start()].count("\n") + 1
        if decl is None:
            violations.append(
                f"ERROR [R2]: missing explicit `const SKELETON_CONTRACT` in {rel_path}:{line_no} "
                f"(`impl UiWidget for {type_name}`). Must be `SkeletonContract::Structured` or "
                f"`SkeletonContract::Custom {{ reason }}`."
            )
            continue

        rhs = " ".join(decl.group(1).split())
        if not NON_DEFAULT_CONTRACT_RE.search(rhs):
            violations.append(
                f"ERROR [R2]: non-structured `const SKELETON_CONTRACT` in {rel_path}:{line_no} "
                f"(`impl UiWidget for {type_name}`): `{rhs}`. Must be `SkeletonContract::Structured` "
                f"or `SkeletonContract::Custom {{ reason }}`."
            )

    return checked, violations


def run_self_test() -> int:
    """运行 R1 / R2 的正反样例与边界自检。"""
    failures: list[str] = []

    # R1 正例：全部目标 Desc 均有 SkeletonDerivable 实现
    ok_r1_sources = {
        "crates/unbound-widgets/src/table.rs": "impl crate::skeleton::SkeletonDerivable for TableDesc { fn derive_skeleton(&self, _v: SkeletonViewport) -> SkeletonPreset { todo!() } }",
        "crates/unbound-widgets/src/tree_view.rs": "impl SkeletonDerivable for TreeViewDesc { fn derive_skeleton(&self, _v: SkeletonViewport) -> SkeletonPreset { todo!() } }",
    }
    errs = check_core_derivable_coverage(ok_r1_sources, ("TableDesc", "TreeViewDesc"))
    if errs:
        failures.append(f"R1 positive case failed: {errs}")

    # R1 反例：缺失其中一个核心 Desc 实现
    bad_r1_sources = {
        "crates/unbound-widgets/src/table.rs": "impl SkeletonDerivable for TableDesc {}",
    }
    errs = check_core_derivable_coverage(bad_r1_sources, ("TableDesc", "TreeViewDesc"))
    if len(errs) != 1 or "TreeViewDesc" not in errs[0]:
        failures.append(f"R1 negative case failed: {errs}")

    # R2 正例 1：VirtualCollection 显式声明 Structured
    ok_r2_structured = """
    impl UiWidget for MyList {
        const FOCUS_CONTRACT: FocusContract = FocusContract::VirtualCollection { kind: List };
        const SKELETON_CONTRACT: SkeletonContract = SkeletonContract::Structured;
    }
    """
    cnt, errs = check_impl_skeleton_contract("self_test/ok_structured.rs", ok_r2_structured, {})
    if cnt != 1 or errs:
        failures.append(f"R2 structured positive case failed: cnt={cnt}, errs={errs}")

    # R2 正例 2：TreeView 显式声明 Custom
    ok_r2_custom = """
    impl UiWidget for MyStreamView {
        const FOCUS_CONTRACT: FocusContract = FocusContract::TreeView;
        const SKELETON_CONTRACT: crate::skeleton::SkeletonContract =
            crate::skeleton::SkeletonContract::Custom { reason: "streaming waveform" };
    }
    """
    cnt, errs = check_impl_skeleton_contract("self_test/ok_custom.rs", ok_r2_custom, {})
    if cnt != 1 or errs:
        failures.append(f"R2 custom positive case failed: cnt={cnt}, errs={errs}")

    # R2 反例 1：VirtualCollection 缺失 const SKELETON_CONTRACT
    bad_r2_missing = """
    impl UiWidget for MissingSkeleton {
        const FOCUS_CONTRACT: FocusContract = FocusContract::VirtualCollection { kind: List };
    }
    """
    cnt, errs = check_impl_skeleton_contract("self_test/bad_missing.rs", bad_r2_missing, {})
    if cnt != 1 or len(errs) != 1:
        failures.append(f"R2 missing negative case failed: cnt={cnt}, errs={errs}")

    # R2 反例 2：集合容器模块中退回默认 AutoRedact
    bad_r2_default = """
    impl UiWidget for DefaultTable {
        const FOCUS_CONTRACT: FocusContract = FocusContract::RovingGroup;
        const SKELETON_CONTRACT: SkeletonContract = SkeletonContract::AutoRedact;
    }
    """
    cnt, errs = check_impl_skeleton_contract(
        "crates/unbound-widgets/src/table.rs", bad_r2_default, {}
    )
    if cnt != 1 or len(errs) != 1:
        failures.append(f"R2 default AutoRedact negative case failed: cnt={cnt}, errs={errs}")

    # R2 边界：普通叶子控件不受影响；泛型约束含 UiWidget 不误报
    ok_r2_leaf = """
    impl<W: UiWidget> ErasedWidget for W {}
    impl UiWidget for PlainButton {
        const FOCUS_CONTRACT: FocusContract = FocusContract::LeafAction { activation: Button };
    }
    """
    cnt, errs = check_impl_skeleton_contract("self_test/leaf.rs", ok_r2_leaf, {})
    if cnt != 0 or errs:
        failures.append(f"R2 leaf/generic boundary case failed: cnt={cnt}, errs={errs}")

    if failures:
        for msg in failures:
            print(f"SELF-TEST FAIL: {msg}")
        return 1

    print("check_skeleton_contract --self-test: OK (7/7 cases passed).")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Static gate for SkeletonDerivable coverage and explicit UiWidget::SKELETON_CONTRACT."
    )
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="Run built-in positive/negative self-tests and exit.",
    )
    args = parser.parse_args()

    if args.self_test:
        return run_self_test()

    violations: list[str] = []

    # R1：扫描 crates/unbound-widgets/src/ 校验全部 12 个核心 Desc 实现 SkeletonDerivable（零豁免）
    widget_sources: dict[str, str] = {}
    if WIDGETS_SRC.is_dir():
        for rs_path in sorted(WIDGETS_SRC.rglob("*.rs")):
            rel = str(rs_path.relative_to(ROOT)).replace("\\", "/")
            widget_sources[rel] = rs_path.read_text(encoding="utf-8", errors="ignore")
    violations.extend(check_core_derivable_coverage(widget_sources))

    # R2：扫描 crates/ 与 apps/ 下所有生产源码中的集合/树形 impl UiWidget 块（跳过 /tests/ 集成测试桩）
    checked_impls = 0
    for base_name in ("crates", "apps"):
        base_dir = ROOT / base_name
        if not base_dir.is_dir():
            continue
        for rs_path in sorted(base_dir.rglob("*.rs")):
            rel = str(rs_path.relative_to(ROOT)).replace("\\", "/")
            if "/tests/" in rel:
                continue
            text = rs_path.read_text(encoding="utf-8", errors="ignore")
            cnt, errs = check_impl_skeleton_contract(rel, text)
            checked_impls += cnt
            violations.extend(errs)

    if violations:
        for msg in violations:
            print(msg)
        print(
            f"\ncheck_skeleton_contract failed with {len(violations)} violation(s) "
            f"(r1_core_descs={len(CORE_SKELETON_DERIVABLE_DESCS)}, r2_checked_impls={checked_impls})."
        )
        return 1

    print(
        f"check_skeleton_contract: OK "
        f"({len(CORE_SKELETON_DERIVABLE_DESCS)}/{len(CORE_SKELETON_DERIVABLE_DESCS)} core Descs implement SkeletonDerivable, "
        f"{checked_impls} collection/tree UiWidget impls checked, "
        f"0 R1 exemptions, {len(R2_MISSING_CONTRACT_EXEMPTIONS)} R2 exemptions, 0 violations)."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
