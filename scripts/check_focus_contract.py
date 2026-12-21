#!/usr/bin/env python3
"""统一焦点契约与确定性键派生静态门禁（ADR-0165 / #2561）。

检查规则：
1. 全仓 `crates/` 与 `apps/` 下所有 `impl ... UiWidget for ...` 块必须显式声明
   `const FOCUS_CONTRACT`。
2. `crates/unbound-widgets/src/` 生产代码中禁止使用 `^ 0x...` 硬编码 XOR 魔数直接构造
   `ScopeId::from_raw` / `FocusId::new` / `with_active_descendant`，应统一调用
   `derive_scope_id` / `derive_focus_id` / `derive_item_id`。
3. `crates/unbound-widgets/src/` 中声明 `FocusContract::VirtualCollection` 或
   `FocusContract::TreeView` 的控件模块，必须在生产代码中包含
   `with_active_descendant`（或 `active_descendant`）与 `with_shortcut_context`。
4. 支持 `--self-test` 校验全部规则的正反样例。
"""

from __future__ import annotations

import argparse
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
WIDGETS_SRC = ROOT / "crates" / "unbound-widgets" / "src"

# 规则 1：匹配 `impl [<...>] [path::]UiWidget for ... {`（排除泛型约束中出现的 UiWidget）
IMPL_UI_WIDGET_RE = re.compile(
    r"\bimpl\b(?:\s*<[^>]*>)?\s+(?:[A-Za-z0-9_]+::)*UiWidget\s+for\s+[^{;]+\{",
    re.S,
)

# 规则 2：禁止在构造焦点/作用域标识或 active_descendant 时直接异或硬编码十六进制魔数
XOR_MAGIC_KEY_RE = re.compile(
    r"(?:ScopeId::from_raw|FocusId::new|with_active_descendant)\s*\([^;\n]*\^\s*0x[0-9A-Fa-f_]+"
)

# 规则 3：匹配声明虚拟集合或树形焦点契约的模块
VIRTUAL_OR_TREE_CONTRACT_RE = re.compile(
    r"FocusContract::(?:VirtualCollection|TreeView)\b"
)

# 基础设施模块（定义 FocusContract 枚举本身，非具体控件实现）
INFRA_MODULES = frozenset({"ergonomics.rs"})

# 既有存量豁免：仅在无法于当前纯静态/免编译收口中安全变更行为或测试断言时登记，
# 后续由对应控件迭代工单逐步清零。
XOR_MAGIC_EXEMPTIONS: dict[str, str] = {
    "crates/unbound-widgets/src/terminal_view.rs": (
        "存量终端作用域键历史魔数，待后续随 terminal_view 焦点收敛单独迁移至 derive_scope_id 并回归验证"
    ),
}

VIRTUAL_TREE_PROJECTION_EXEMPTIONS: dict[str, str] = {
    "crates/unbound-widgets/src/excel_column_filter_table.rs": (
        "存量筛选表控件已显式声明 VirtualCollection 契约，待补齐 active_descendant 与 with_shortcut_context 语义投影"
    ),
    "crates/unbound-widgets/src/hex_view.rs": (
        "存量十六进制视图已接入 with_shortcut_context，待补齐选中字节的 active_descendant 语义投影"
    ),
}


def strip_cfg_test(source: str) -> str:
    """仅剥离受 `#[cfg(test)]` 修饰的单个条目或代码块（保留换行以维持行号），避免跳过文件后续生产代码。"""
    marker = "#[cfg(test)]"
    out: list[str] = []
    n = len(source)
    pos = 0
    while pos < n:
        idx = source.find(marker, pos)
        if idx == -1:
            out.append(source[pos:])
            break
        out.append(source[pos:idx])
        i = idx + len(marker)
        # 跳过属性后的空白、注释和其它伴随属性
        while i < n:
            if source[i] in " \t\r\n":
                i += 1
            elif source.startswith("//", i):
                nl = source.find("\n", i)
                i = n if nl == -1 else nl + 1
            elif source.startswith("#[", i):
                end_attr = source.find("]", i)
                i = n if end_attr == -1 else end_attr + 1
            else:
                break
        # 寻找该条目的结束位置（配对 `{ ... }` 或语句末尾 `;`）
        depth = 0
        seen_brace = False
        in_str = False
        escape = False
        while i < n:
            ch = source[i]
            if in_str:
                if escape:
                    escape = False
                elif ch == "\\":
                    escape = True
                elif ch == '"':
                    in_str = False
                i += 1
                continue
            if ch == '"':
                in_str = True
                i += 1
                continue
            if ch == "{":
                depth += 1
                seen_brace = True
            elif ch == "}":
                depth -= 1
                if seen_brace and depth == 0:
                    i += 1
                    break
            elif ch == ";" and not seen_brace:
                i += 1
                break
            i += 1
        removed_newlines = source[idx:i].count("\n")
        out.append("\n" * removed_newlines)
        pos = i
    return "".join(out)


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


def check_impl_focus_contract(rel_path: str, source: str) -> tuple[int, list[str]]:
    """检查 1：所有 `impl ... UiWidget for ...` 块必须声明 `const FOCUS_CONTRACT`。"""
    cleaned = strip_line_comments(source)
    count = 0
    violations: list[str] = []
    for match in IMPL_UI_WIDGET_RE.finditer(cleaned):
        count += 1
        block = extract_brace_block(cleaned, match.end() - 1)
        if "const FOCUS_CONTRACT" not in block:
            line_no = cleaned[: match.start()].count("\n") + 1
            header = " ".join(match.group(0).split())
            violations.append(
                f"ERROR [R1]: missing `const FOCUS_CONTRACT` in {rel_path}:{line_no}: {header}"
            )
    return count, violations


def check_no_xor_magic_keys(
    rel_path: str, source: str, exemptions: dict[str, str] | None = None
) -> list[str]:
    """检查 2：禁止使用 `^ 0x...` 硬编码魔数直接构造 ScopeId/FocusId/active_descendant。"""
    exempt_map = XOR_MAGIC_EXEMPTIONS if exemptions is None else exemptions
    if rel_path in exempt_map:
        return []
    prod = strip_line_comments(strip_cfg_test(source))
    violations: list[str] = []
    for match in XOR_MAGIC_KEY_RE.finditer(prod):
        line_no = prod[: match.start()].count("\n") + 1
        snippet = " ".join(match.group(0).split())
        violations.append(
            f"ERROR [R2]: hardcoded XOR magic key construction at {rel_path}:{line_no}: {snippet}\n"
            f"            Use `derive_scope_id` / `derive_focus_id` / `derive_item_id` instead."
        )
    return violations


def check_virtual_tree_projection(
    rel_path: str, source: str, exemptions: dict[str, str] | None = None
) -> list[str]:
    """检查 3：VirtualCollection / TreeView 模块须具备 active_descendant 与 with_shortcut_context。"""
    exempt_map = (
        VIRTUAL_TREE_PROJECTION_EXEMPTIONS if exemptions is None else exemptions
    )
    if rel_path in exempt_map:
        return []
    if pathlib.Path(rel_path).name in INFRA_MODULES:
        return []
    prod = strip_line_comments(strip_cfg_test(source))
    if not VIRTUAL_OR_TREE_CONTRACT_RE.search(prod):
        return []
    violations: list[str] = []
    has_active_descendant = (
        "with_active_descendant" in prod or "active_descendant" in prod
    )
    has_shortcut_context = "with_shortcut_context" in prod
    if not has_active_descendant:
        violations.append(
            f"ERROR [R3]: {rel_path} declares VirtualCollection/TreeView but lacks "
            f"`with_active_descendant` (or `active_descendant`) projection."
        )
    if not has_shortcut_context:
        violations.append(
            f"ERROR [R3]: {rel_path} declares VirtualCollection/TreeView but lacks "
            f"`with_shortcut_context` declaration."
        )
    return violations


def run_self_test() -> int:
    """运行规则 1/2/3 的正反样例自检。"""
    failures: list[str] = []

    # R1 正例：包含 const FOCUS_CONTRACT
    ok_r1 = """
    impl UiWidget for MyButton {
        type State = ();
        const FOCUS_CONTRACT: FocusContract = FocusContract::Decorative;
    }
    """
    cnt, errs = check_impl_focus_contract("self_test/ok_r1.rs", ok_r1)
    if cnt != 1 or errs:
        failures.append(f"R1 positive case failed: cnt={cnt}, errs={errs}")

    # R1 反例：缺少 const FOCUS_CONTRACT
    bad_r1 = """
    impl UiWidget for MissingContract {
        type State = ();
    }
    """
    cnt, errs = check_impl_focus_contract("self_test/bad_r1.rs", bad_r1)
    if cnt != 1 or len(errs) != 1:
        failures.append(f"R1 negative case failed: cnt={cnt}, errs={errs}")

    # R1 边界：泛型约束含 UiWidget 不应误报
    generic_bound_r1 = """
    impl<W: unbound_widgets::UiWidget> ErasedUiWidget for W {
        fn foo(&self) {}
    }
    """
    cnt, errs = check_impl_focus_contract("self_test/generic_r1.rs", generic_bound_r1)
    if cnt != 0 or errs:
        failures.append(f"R1 generic bound case failed: cnt={cnt}, errs={errs}")

    # R2 正例：使用 derive_scope_id
    ok_r2 = "let id = derive_scope_id(FocusId::new(node), 1);"
    errs = check_no_xor_magic_keys("self_test/ok_r2.rs", ok_r2, exemptions={})
    if errs:
        failures.append(f"R2 positive case failed: {errs}")

    # R2 反例：硬编码 XOR 魔数
    bad_r2 = "let id = ScopeId::from_raw(node ^ 0xDEAD_BEEF);"
    errs = check_no_xor_magic_keys("self_test/bad_r2.rs", bad_r2, exemptions={})
    if len(errs) != 1:
        failures.append(f"R2 negative case failed: {errs}")

    # R3 正例：包含 active_descendant 与 with_shortcut_context
    ok_r3 = """
    impl UiWidget for MyList {
        const FOCUS_CONTRACT: FocusContract = FocusContract::VirtualCollection { kind: List };
    }
    fn emit() {
        out.with_active_descendant(id).with_shortcut_context(ctx);
    }
    """
    errs = check_virtual_tree_projection("self_test/ok_r3.rs", ok_r3, exemptions={})
    if errs:
        failures.append(f"R3 positive case failed: {errs}")

    # R3 反例：缺少 active_descendant 与 with_shortcut_context
    bad_r3 = """
    impl UiWidget for BadTree {
        const FOCUS_CONTRACT: FocusContract = FocusContract::TreeView;
    }
    """
    errs = check_virtual_tree_projection("self_test/bad_r3.rs", bad_r3, exemptions={})
    if len(errs) != 2:
        failures.append(f"R3 negative case failed: {errs}")

    # Case 8: mid-file #[cfg(test)] must NOT hide subsequent production impl UiWidget
    mid_test_src = (
        "#[cfg(test)]\n"
        "fn helper_only_for_tests() { let _ = 1; }\n"
        "impl UiWidget for ProdAfterTest {\n"
        "    type State = ();\n"
        "}\n"
    )
    stripped_mid = strip_cfg_test(mid_test_src)
    _, errs = check_impl_focus_contract("mid_test.rs", stripped_mid)
    if not errs:
        failures.append("Case 8 failed: mid-file #[cfg(test)] hid subsequent production impl UiWidget")

    if failures:
        for msg in failures:
            print(f"SELF-TEST FAIL: {msg}")
        return 1

    print("check_focus_contract --self-test: OK (8/8 cases passed).")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Static gate for UiWidget FOCUS_CONTRACT and deterministic focus key derivation."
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
    impl_count = 0
    widget_files_checked = 0

    # 检查 1：全仓 crates/ 与 apps/ 下所有 impl UiWidget 块
    for base_name in ("crates", "apps"):
        base_dir = ROOT / base_name
        if not base_dir.is_dir():
            continue
        for rs_path in sorted(base_dir.rglob("*.rs")):
            rel = str(rs_path.relative_to(ROOT)).replace("\\", "/")
            text = rs_path.read_text(encoding="utf-8", errors="ignore")
            cnt, errs = check_impl_focus_contract(rel, text)
            impl_count += cnt
            violations.extend(errs)

    # 检查 2 与检查 3：crates/unbound-widgets/src/ 下所有 .rs 文件
    if WIDGETS_SRC.is_dir():
        for rs_path in sorted(WIDGETS_SRC.rglob("*.rs")):
            rel = str(rs_path.relative_to(ROOT)).replace("\\", "/")
            text = rs_path.read_text(encoding="utf-8", errors="ignore")
            widget_files_checked += 1
            violations.extend(check_no_xor_magic_keys(rel, text))
            violations.extend(check_virtual_tree_projection(rel, text))

    if violations:
        for msg in violations:
            print(msg)
        print(
            f"\ncheck_focus_contract failed with {len(violations)} violation(s) "
            f"(impl_ui_widget={impl_count}, widget_files={widget_files_checked})."
        )
        return 1

    print(
        f"check_focus_contract: OK "
        f"({impl_count} UiWidget impls verified, {widget_files_checked} widget files scanned, "
        f"{len(XOR_MAGIC_EXEMPTIONS)} xor exemptions, "
        f"{len(VIRTUAL_TREE_PROJECTION_EXEMPTIONS)} virtual/tree exemptions, 0 violations)."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
