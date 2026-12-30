#!/usr/bin/env python3
"""Static gate enforcing built-in widget accessibility coverage and non-empty labels.

Checks every non-infrastructure widget module under `crates/unbound-widgets/src/`:
1. Loads `DECORATIVE_PRIMITIVE_MODULES` from `crates/unbound-widgets/src/catalog.rs`
   as the single source of truth for pure visual/decorative primitive exemptions.
2. Verifies every non-whitelisted widget module emits at least one `A11yNode`
   (or delegates to a semantic emitter) in production code outside `#[cfg(test)]`.
3. Rejects empty-label interactive `A11yNode::new(...)` calls (`""` or `String::new()`)
   in production widget code unless explicitly exempted via `a11y-empty-label-ok`.
"""

from __future__ import annotations

import pathlib
import re
import sys

# 仓库根目录与控件源码目录
ROOT = pathlib.Path(__file__).resolve().parent.parent
WIDGETS_SRC = ROOT / "crates" / "unbound-widgets" / "src"
CATALOG_RS = WIDGETS_SRC / "catalog.rs"

# 非控件底层基础设施与根索引模块（不包含独立控件发射器）
INFRASTRUCTURE_MODULES = frozenset(
    {
        "lib",
        "catalog",
        "avoidance",
        "canonical",
        "canvas_scene",
        "viewport_stage",
        "diff",
        "ergonomics",
        "i18n",
        "inventory",
        "layer_contract",  # 运行时分层契约纯逻辑模块（#2251），不渲染控件节点
        "progress_telemetry",  # 通用无状态进度遥测与格式化纯逻辑模块（#2833），不渲染控件节点
        "layout_transition",
        "overlay",
        "primitive",
        "reorder",
        "snapshot",
        "soft_wrap",
        "style_patch",  # 纯数据稀疏样式覆写与应用级默认表基础设施模块（ADR-0169），不渲染控件节点
        "surface_chrome",
        "tab_reorder_motion",
        "tree_search_filter",
        "viewport_stage",  # 统一画板视口与网格舞台纯逻辑求解器（ADR-0159），不渲染控件节点
    }
)

# 必须具备非空可读标签的交互式无障碍角色集合
INTERACTIVE_ROLES = frozenset(
    {
        "Button",
        "CheckBox",
        "ColorWell",
        "ComboBox",
        "DisclosureTriangle",
        "Link",
        "ListBoxOption",
        "ListItem",
        "MenuItem",
        "MenuItemCheckBox",
        "MenuItemRadio",
        "MultilineTextInput",
        "PasswordInput",
        "RadioButton",
        "SearchInput",
        "Slider",
        "SpinButton",
        "Switch",
        "Tab",
        "TextInput",
        "TreeItem",
    }
)

# 显式允许空标签的非交互容器或分隔线角色
NON_INTERACTIVE_EMPTY_LABEL_ROLES = frozenset(
    {
        "ScrollView",
        "Splitter",
        "Window",
    }
)

ESCAPE_EMPTY_LABEL_MARKER = "a11y-empty-label-ok"
DELEGATED_A11Y_EMITTERS = ("emit_splitter_bar",)

# 匹配 `A11yNode::new(<role>, <label>, <bounds>)` 调用（允许跨行）
A11Y_NEW_RE = re.compile(
    r"A11yNode::new\s*\(\s*([^,]+?)\s*,\s*(\"\"|String::new\s*\(\s*\))\s*,",
    re.S,
)
ROLE_IDENT_RE = re.compile(r"Role::([A-Za-z0-9_]+)")
PUB_EMIT_WIDGET_OUTPUT_RE = re.compile(
    r"pub\s+fn\s+emit_[A-Za-z0-9_]+\s*\([^)]*\)\s*->\s*[^{]*WidgetOutput",
    re.S,
)


def load_decorative_whitelist() -> tuple[set[str], list[str]]:
    """Parse `DECORATIVE_PRIMITIVE_MODULES` from `catalog.rs`."""
    errors: list[str] = []
    if not CATALOG_RS.is_file():
        return set(), [f"ERROR: missing catalog source file: {CATALOG_RS.relative_to(ROOT)}"]

    text = CATALOG_RS.read_text(encoding="utf-8", errors="ignore")
    match = re.search(
        r"pub\s+const\s+DECORATIVE_PRIMITIVE_MODULES\s*:\s*&\[&str\]\s*=\s*&\[(.*?)\];",
        text,
        re.S,
    )
    if not match:
        return set(), [
            "ERROR: `DECORATIVE_PRIMITIVE_MODULES` constant not found in crates/unbound-widgets/src/catalog.rs"
        ]

    modules = re.findall(r'"([A-Za-z0-9_]+)"', match.group(1))
    if not modules:
        errors.append("ERROR: `DECORATIVE_PRIMITIVE_MODULES` whitelist is empty")

    whitelist = set(modules)
    for mod_name in sorted(whitelist):
        file_path = WIDGETS_SRC / f"{mod_name}.rs"
        dir_mod = WIDGETS_SRC / mod_name / "mod.rs"
        if not file_path.is_file() and not dir_mod.is_file():
            errors.append(
                f"ERROR: decorative whitelist entry `{mod_name}` does not correspond to any module under crates/unbound-widgets/src/"
            )

    return whitelist, errors


def strip_cfg_test(source: str) -> str:
    """Strip inline `#[cfg(test)]` sections from Rust source text."""
    # 按常见约定 `#[cfg(test)]` 位于文件尾部模块，截断其后测试代码避免误判
    marker = "#[cfg(test)]"
    idx = source.find(marker)
    if idx != -1:
        return source[:idx]
    return source


def load_cfg_test_modules() -> set[str]:
    """Parse `#[cfg(test)] mod <name>;` declarations in `lib.rs`."""
    lib_rs = WIDGETS_SRC / "lib.rs"
    if not lib_rs.is_file():
        return set()
    text = lib_rs.read_text(encoding="utf-8", errors="ignore")
    return set(
        re.findall(
            r"#\[cfg\(test\)\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z0-9_]+)\s*;",
            text,
        )
    )


def collect_widget_modules() -> list[tuple[str, list[pathlib.Path]]]:
    """Collect top-level widget modules (single files and module directories)."""
    cfg_test_mods = load_cfg_test_modules()
    modules: list[tuple[str, list[pathlib.Path]]] = []
    for entry in sorted(WIDGETS_SRC.iterdir()):
        if entry.is_file() and entry.suffix == ".rs":
            if entry.stem in cfg_test_mods:
                continue
            modules.append((entry.stem, [entry]))
        elif entry.is_dir() and (entry / "mod.rs").is_file():
            if entry.name in cfg_test_mods:
                continue
            rs_files = sorted(entry.rglob("*.rs"))
            modules.append((entry.name, rs_files))
    return modules


def check_empty_interactive_labels(
    path: pathlib.Path, prod_source: str
) -> list[str]:
    """Reject empty-label interactive `A11yNode::new(...)` calls in production code."""
    violations: list[str] = []
    rel = path.relative_to(ROOT)

    for match in A11Y_NEW_RE.finditer(prod_source):
        role_expr = match.group(1).strip()
        line_no = prod_source[: match.start()].count("\n") + 1
        # 检查所在行及前后少量上下文是否包含豁免标记
        stmt_end = prod_source.find(";", match.end())
        if stmt_end == -1:
            stmt_end = min(len(prod_source), match.end() + 200)
        stmt_window = prod_source[max(0, match.start() - 80) : min(stmt_end + 40, len(prod_source))]
        if ESCAPE_EMPTY_LABEL_MARKER in stmt_window:
            continue

        role_match = ROLE_IDENT_RE.search(role_expr)
        role_name = role_match.group(1) if role_match else None
        if role_name in NON_INTERACTIVE_EMPTY_LABEL_ROLES:
            continue

        stmt_tail = prod_source[match.end() : stmt_end]
        is_interactive_role = role_name in INTERACTIVE_ROLES
        has_interactive_chain = any(
            token in stmt_tail
            for token in (
                ".clickable(",
                ".focusable(true)",
                "A11yAction::Click",
                "A11yAction::SetValue",
                "A11yAction::Increment",
                "A11yAction::Decrement",
                "A11yAction::Expand",
                "A11yAction::Collapse",
            )
        )
        if is_interactive_role or has_interactive_chain:
            snippet = " ".join(match.group(0).split())
            violations.append(
                f"ERROR: empty label on interactive A11yNode at {rel}:{line_no}: {snippet}\n"
                f"       Provide a meaningful accessible label (or annotate `{ESCAPE_EMPTY_LABEL_MARKER}` only if intentional)."
            )

    return violations


def main() -> int:
    whitelist, violations = load_decorative_whitelist()
    modules = collect_widget_modules()

    checked_widget_modules = 0
    whitelisted_count = 0

    for mod_name, files in modules:
        prod_chunks: list[tuple[pathlib.Path, str]] = []
        for path in files:
            raw = path.read_text(encoding="utf-8", errors="ignore")
            prod_chunks.append((path, strip_cfg_test(raw)))

        combined_prod = "\n".join(chunk for _, chunk in prod_chunks)

        if mod_name in INFRASTRUCTURE_MODULES:
            # 防止纯基础设施模块被误塞入独立控件发射器而绕过无障碍覆盖校验
            if mod_name not in ("lib", "catalog") and PUB_EMIT_WIDGET_OUTPUT_RE.search(
                combined_prod
            ):
                violations.append(
                    f"ERROR: infrastructure module `{mod_name}` defines a public `emit_* -> WidgetOutput` function; "
                    f"remove it from INFRASTRUCTURE_MODULES or move the widget to its own module."
                )
            continue

        if mod_name in whitelist:
            whitelisted_count += 1
            continue

        checked_widget_modules += 1

        # 规则 1：所有非装饰白名单控件模块必须在生产代码中产出无障碍语义节点（或委托已含语义节点的共享原语发射器）
        if "A11yNode" not in combined_prod and not any(
            emitter in combined_prod for emitter in DELEGATED_A11Y_EMITTERS
        ):
            rel_list = ", ".join(str(p.relative_to(ROOT)) for p in files)
            violations.append(
                f"ERROR: widget module `{mod_name}` ({rel_list}) does not emit any `A11yNode` in production code.\n"
                f"       Emit semantic accessibility nodes or register pure visual primitives in `DECORATIVE_PRIMITIVE_MODULES`."
            )

        # 规则 2：禁止在生产控件代码中构造空标签的交互式无障碍节点
        for path, prod_source in prod_chunks:
            violations.extend(check_empty_interactive_labels(path, prod_source))

    if violations:
        for msg in violations:
            print(msg)
        print(
            f"\ncheck_a11y_coverage failed with {len(violations)} violation(s) "
            f"(checked={checked_widget_modules}, decorative_whitelist={whitelisted_count})."
        )
        return 1

    print(
        f"check_a11y_coverage: OK "
        f"({checked_widget_modules} widget modules verified, "
        f"{whitelisted_count} decorative primitives whitelisted, 0 violations)."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
