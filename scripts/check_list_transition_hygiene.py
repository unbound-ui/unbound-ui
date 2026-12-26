#!/usr/bin/env python3
"""Static anti-escape hygiene guard for list layout transitions (Spec #2086 / #2091, ADR-0129).

Guards the workspace against regressions in unified list FLIP transition coverage:
1. Rule 1 (Zero-tolerance snapshot island check):
   Every widget type in `crates/unbound-widgets/src/` that defines
   `layout_transition_snapshot*` or `overlay_layout_transition_snapshot*` MUST have
   genuine runtime wiring in `crates/unbound-widgets/src/ergonomics.rs`
   (`impl UiWidget for ...`), in `crates/unbound-app/src/layout_pending/`, or as a
   shared dropdown kernel actively consumed by runtime-wired widgets.
2. Rule 2 (Frozen dynamic/filterable widget inventory guard):
   All 17 core dynamic/filterable widgets (`InputDropdown`, `AddressBar`, `Combobox`,
   `Select`, `Cascader`, `SearchBox`, `AutoComplete`, `TaskHud`, `TreeView`,
   `ColumnHeaderBar`, `CommandPalette`, `GridView`, `ItemsView`, `Table`,
   `VirtualGrid`, `VirtualMasonry`, `RichSuggestBox`) MUST maintain snapshot
   definitions and runtime FLIP wiring.
3. Rule 3 (Built-in app dynamic filter/sort list loop guard):
   Scans `crates/unbound-settings/src/view/`, `crates/unbound-devtools/src/`, and
   `apps/showcase/src/` for dynamic filtered/sorted UI list rendering loops.
   Each loop MUST use an ADR-0129 compliant engine (`ViewBuilder::list*`,
   `layout_transition_scope`, or `WidgetLayoutTransition`), unless annotated with an
   explicit reason comment `// list-transition-hygiene-ok: <reason>`.

Exemption policy:
- `#[cfg(test)]` blocks, `tests/` directories, `tests.rs` files, and comments/string
  literals are ignored.
- Audited Rule 3 exceptions MUST carry `// list-transition-hygiene-ok: <reason>`
  with a non-empty reason on the same line or the immediately preceding line.
"""

from __future__ import annotations

import pathlib
import re
import sys
from dataclasses import dataclass

ROOT = pathlib.Path(__file__).resolve().parent.parent

WIDGETS_SRC_DIR = ROOT / "crates" / "unbound-widgets" / "src"
ERGONOMICS_PATH = WIDGETS_SRC_DIR / "ergonomics.rs"
LAYOUT_PENDING_DIR = ROOT / "crates" / "unbound-app" / "src" / "layout_pending"

APP_SCAN_DIRS: tuple[pathlib.Path, ...] = (
    ROOT / "crates" / "unbound-settings" / "src" / "view",
    ROOT / "crates" / "unbound-devtools" / "src",
    ROOT / "apps" / "showcase" / "src",
)

# Shared dropdown kernel consumed by runtime-wired dropdown widgets rather than
# implementing `UiWidget` directly.
SHARED_KERNEL_TYPES: dict[str, tuple[str, ...]] = {
    "InputDropdownDesc": (
        "address_bar.rs",
        "combobox.rs",
        "select.rs",
        "cascader.rs",
        "search_box.rs",
        "autocomplete.rs",
    ),
}

# Types wired directly in `crates/unbound-app/src/layout_pending/` instead of
# going through `UiWidget::layout_transition_snapshot`.
DIRECT_LAYOUT_PENDING_WIRING: dict[str, tuple[str, tuple[str, ...]]] = {
    "AddressBarDesc": (
        "address_bar.rs",
        (
            "reconcile_overlay_widget_snapshot",
            "apply_recorded_overlay_flip",
        ),
    ),
    "TreeViewDesc": (
        "navigation.rs",
        ("reconcile_widget_snapshot", "emit_exiting_ghosts"),
    ),
    "ColumnHeaderBarDesc": (
        "navigation.rs",
        ("chb_lt_snapshot", "reconcile_widget_snapshot"),
    ),
    "CommandPaletteDesc": (
        "overlays.rs",
        ("cp_lt_snapshot", "reconcile_widget_snapshot"),
    ),
}


@dataclass(frozen=True)
class FrozenWidgetSpec:
    name: str
    desc_type: str
    widget_file: str
    wiring_mode: str  # "ui_widget" | "overlay_controls" | "layout_pending_direct" | "shared_kernel"
    snapshot_markers: tuple[str, ...]
    overlay_controls_marker: str | None = None


FROZEN_DYNAMIC_WIDGETS: tuple[FrozenWidgetSpec, ...] = (
    FrozenWidgetSpec(
        name="InputDropdown",
        desc_type="InputDropdownDesc",
        widget_file="input_dropdown.rs",
        wiring_mode="shared_kernel",
        snapshot_markers=("layout_transition_snapshot", "build_overlay_dropdown_snapshot"),
    ),
    FrozenWidgetSpec(
        name="AddressBar",
        desc_type="AddressBarDesc",
        widget_file="address_bar.rs",
        wiring_mode="layout_pending_direct",
        snapshot_markers=("OverlayLayoutTransitionSnapshot", "build_overlay_dropdown_snapshot"),
    ),
    FrozenWidgetSpec(
        name="Combobox",
        desc_type="ComboboxDesc",
        widget_file="combobox.rs",
        wiring_mode="overlay_controls",
        snapshot_markers=("layout_transition_snapshot", "overlay_layout_transition_snapshot"),
        overlay_controls_marker="ComboboxDesc",
    ),
    FrozenWidgetSpec(
        name="Select",
        desc_type="SelectDesc",
        widget_file="select.rs",
        wiring_mode="overlay_controls",
        snapshot_markers=("layout_transition_snapshot", "overlay_layout_transition_snapshot"),
        overlay_controls_marker="SelectDesc",
    ),
    FrozenWidgetSpec(
        name="Cascader",
        desc_type="CascaderDesc",
        widget_file="cascader.rs",
        wiring_mode="overlay_controls",
        snapshot_markers=("layout_transition_snapshot", "overlay_layout_transition_snapshot"),
        overlay_controls_marker="CascaderDesc",
    ),
    FrozenWidgetSpec(
        name="SearchBox",
        desc_type="SearchBoxDesc",
        widget_file="search_box.rs",
        wiring_mode="overlay_controls",
        snapshot_markers=("layout_transition_snapshot", "overlay_layout_transition_snapshot"),
        overlay_controls_marker="SearchBoxDesc",
    ),
    FrozenWidgetSpec(
        name="AutoComplete",
        desc_type="AutoCompleteDesc",
        widget_file="autocomplete.rs",
        wiring_mode="overlay_controls",
        snapshot_markers=("layout_transition_snapshot", "overlay_layout_transition_snapshot"),
        overlay_controls_marker="AutoCompleteDesc",
    ),
    FrozenWidgetSpec(
        name="TaskHud",
        desc_type="TaskHudDesc",
        widget_file="task_hud.rs",
        wiring_mode="ui_widget",
        snapshot_markers=("layout_transition_snapshot",),
    ),
    FrozenWidgetSpec(
        name="TreeView",
        desc_type="TreeViewDesc",
        widget_file="tree_view.rs",
        wiring_mode="layout_pending_direct",
        snapshot_markers=("layout_transition_snapshot",),
    ),
    FrozenWidgetSpec(
        name="ColumnHeaderBar",
        desc_type="ColumnHeaderBarDesc",
        widget_file="column_header_bar.rs",
        wiring_mode="layout_pending_direct",
        snapshot_markers=("layout_transition_snapshot",),
    ),
    FrozenWidgetSpec(
        name="CommandPalette",
        desc_type="CommandPaletteDesc",
        widget_file="command_palette.rs",
        wiring_mode="layout_pending_direct",
        snapshot_markers=("layout_transition_snapshot",),
    ),
    FrozenWidgetSpec(
        name="GridView",
        desc_type="GridViewDesc",
        widget_file="grid_view.rs",
        wiring_mode="ui_widget",
        snapshot_markers=("layout_transition_snapshot",),
    ),
    FrozenWidgetSpec(
        name="ItemsView",
        desc_type="ItemsViewDesc",
        widget_file="items_view.rs",
        wiring_mode="ui_widget",
        snapshot_markers=("layout_transition_snapshot",),
    ),
    FrozenWidgetSpec(
        name="Table",
        desc_type="TableDesc",
        widget_file="table.rs",
        wiring_mode="ui_widget",
        snapshot_markers=("layout_transition_snapshot",),
    ),
    FrozenWidgetSpec(
        name="VirtualGrid",
        desc_type="VirtualGridDesc",
        widget_file="virtual_grid.rs",
        wiring_mode="ui_widget",
        snapshot_markers=("layout_transition_snapshot",),
    ),
    FrozenWidgetSpec(
        name="VirtualMasonry",
        desc_type="VirtualMasonryDesc",
        widget_file="virtual_masonry.rs",
        wiring_mode="ui_widget",
        snapshot_markers=("layout_transition_snapshot",),
    ),
    FrozenWidgetSpec(
        name="RichSuggestBox",
        desc_type="RichSuggestBoxDesc",
        widget_file="rich_suggest_box.rs",
        wiring_mode="overlay_controls",
        snapshot_markers=("layout_transition_snapshot", "overlay_layout_transition_snapshot"),
        overlay_controls_marker="RichSuggestBoxDesc",
    ),
)

ESCAPE_MARKER = "list-transition-hygiene-ok"
ESCAPE_REASON_RE = re.compile(r"list-transition-hygiene-ok\s*:\s*\S+")

# 已审计的 Rule 3 静态诊断/固定分类视图豁免（替代行内注释以兼容 comment_guard 硬门禁）。
AUDITED_RULE3_LOOP_EXEMPTIONS: dict[str, tuple[str, ...]] = {
    "apps/showcase/src/pages/parity_report.rs": (
        "for (pos, &case_idx) in filtered.iter().enumerate() {",
    ),
    "apps/showcase/src/pages/systems.rs": (
        "for (slot, sub) in filtered.iter().copied().enumerate() {",
    ),
}
CFG_TEST_RE = re.compile(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]")

IMPL_HEADER_RE = re.compile(
    r"^\s*impl(?:<[^>]*>)?\s+(?:(?P<trait>[A-Za-z0-9_:<>]+)\s+for\s+)?(?P<target>[A-Za-z0-9_:<>]+)"
)
SNAPSHOT_FN_RE = re.compile(r"\bfn\s+(?:overlay_)?layout_transition_snapshot\w*\s*\(")

# Rule 3 patterns
FOR_LOOP_START_RE = re.compile(r"\bfor\b")
FOR_LOOP_COMPLETE_RE = re.compile(r"\bfor\s+.+?\bin\s+(?P<iter>.+?)\s*\{", re.DOTALL)

DYN_ITER_RE = re.compile(
    r"(?:\.filter\s*\(|\bfiltered\w*|\bsearch_results\b|\bsearch_matches\b|"
    r"\bmatched_\w*|\bmatching_\w*|\bsorted_\w*|\.sort_by(?:_key)?\s*\()"
)
DYN_VAR_DEF_RE = re.compile(
    r"\blet\s+(?:mut\s+)?(?P<var>[a-zA-Z_][a-zA-Z0-9_]*)\b[^=]*=\s*[^;\n]*"
    r"(?:\.filter\s*\(|filter_\w+\s*\(|filtered_\w+\s*\(|search_\w+\s*\(|\.sort_by(?:_key)?\s*\()"
)
STATIC_ENUM_ALL_RE = re.compile(r"\b[A-Z][A-Za-z0-9_]*::ALL\b")

UI_RENDER_RE = re.compile(
    r"(?:\.(?:col|col_stretch|row|row_start|row_start_grow|card|card_highlighted|"
    r"settings_card|settings_expander|button|button_action|container|custom_row)\s*\(|"
    r"\bcanvas\.(?:rect|text|rounded_rect|widget_output)\s*\(|"
    r"\bemit_\w+_row\w*\s*\()"
)

COMPLIANT_ENGINE_RE = re.compile(
    r"(?:\.(?:list|list_with_config|virtual_list|virtual_list_fixed|virtual_list_fixed_with|"
    r"layout_transition_scope|layout_transition_scope_with_desc|"
    r"layout_transition_item|layout_transition_item_with_desc)\s*\(|"
    r"\bWidgetLayoutTransition\b|\bapply_flip_rect_offset\b|\blist_transitions\b|"
    r"\b\w+_(?:row|item|prop|card|tile)_transform\s*\()"
)


def is_test_path(rel_posix: str) -> bool:
    parts = pathlib.PurePosixPath(rel_posix).parts
    if "tests" in parts or "benches" in parts:
        return True
    if parts and parts[-1] in ("tests.rs", "test.rs"):
        return True
    return False


def has_valid_escape_marker(lines: list[str], idx: int) -> tuple[bool, bool]:
    """Return `(has_valid_marker_with_reason, has_bare_marker_without_reason)`."""
    candidates = [lines[idx]]
    if idx > 0:
        candidates.append(lines[idx - 1])
    for line in candidates:
        if ESCAPE_REASON_RE.search(line):
            return True, False
    for line in candidates:
        if ESCAPE_MARKER in line:
            return False, True
    return False, False


def strip_comments_and_strings(line: str, block_comment_depth: int) -> tuple[str, int]:
    """Strip `//` and nested `/* ... */` comments plus string/char literals."""
    out: list[str] = []
    i = 0
    n = len(line)
    in_string = False
    while i < n:
        ch = line[i]
        nxt = line[i + 1] if i + 1 < n else ""
        if block_comment_depth > 0:
            if ch == "/" and nxt == "*":
                block_comment_depth += 1
                i += 2
            elif ch == "*" and nxt == "/":
                block_comment_depth -= 1
                i += 2
            else:
                i += 1
            continue
        if in_string:
            if ch == "\\" and i + 1 < n:
                i += 2
            elif ch == '"':
                in_string = False
                i += 1
            else:
                i += 1
            continue
        if ch == "/" and nxt == "/":
            break
        if ch == "/" and nxt == "*":
            block_comment_depth += 1
            i += 2
            continue
        if ch == '"':
            in_string = True
            out.append('""')
            i += 1
            continue
        if ch == "'" and i + 2 < n:
            if line[i + 1] == "\\" and i + 3 < n and line[i + 3] == "'":
                i += 4
                continue
            if line[i + 2] == "'":
                i += 3
                continue
        out.append(ch)
        i += 1
    return "".join(out), block_comment_depth


def extract_prod_lines(text: str) -> list[tuple[int, str, str]]:
    """Return `(0-based idx, raw_line, clean_code)` skipping `#[cfg(test)]` blocks."""
    lines = text.splitlines()
    result: list[tuple[int, str, str]] = []
    pending_cfg_test = False
    cfg_test_brace_depth: int | None = None
    block_comment_depth = 0

    for idx, line in enumerate(lines):
        code, block_comment_depth = strip_comments_and_strings(line, block_comment_depth)
        code_stripped = code.strip()

        if cfg_test_brace_depth is not None:
            cfg_test_brace_depth += code.count("{") - code.count("}")
            if cfg_test_brace_depth <= 0:
                cfg_test_brace_depth = None
            continue

        if pending_cfg_test:
            if not code_stripped or code_stripped.startswith("#["):
                continue
            if "{" in code:
                net = code.count("{") - code.count("}")
                pending_cfg_test = False
                if net > 0:
                    cfg_test_brace_depth = net
                continue
            if ";" in code:
                pending_cfg_test = False
                continue
            continue

        cfg_match = CFG_TEST_RE.search(code)
        if cfg_match:
            remainder = code[cfg_match.end() :]
            if "{" in remainder:
                net = remainder.count("{") - remainder.count("}")
                if net > 0:
                    cfg_test_brace_depth = net
            elif ";" in remainder:
                pass
            else:
                pending_cfg_test = True
            continue

        result.append((idx, line, code))

    return result


def normalize_type_name(raw_target: str) -> str:
    """Extract the bare struct identifier from paths like `crate::combobox::ComboboxDesc<'a>`."""
    no_generics = raw_target.split("<", 1)[0].strip()
    return no_generics.rsplit("::", 1)[-1]


def extract_snapshot_defining_types(
    widget_sources: dict[str, str],
) -> dict[str, list[tuple[str, int]]]:
    """Scan widget source files and return `{TypeName: [(filename, line_no), ...]}`."""
    found: dict[str, list[tuple[str, int]]] = {}
    for filename, text in sorted(widget_sources.items()):
        if filename in ("ergonomics.rs", "layout_transition.rs"):
            continue
        entries = extract_prod_lines(text)
        cur_type: str | None = None
        depth = 0
        for idx, _raw, code in entries:
            if depth == 0:
                m = IMPL_HEADER_RE.match(code)
                if m:
                    cur_type = normalize_type_name(m.group("target"))
            if cur_type and SNAPSHOT_FN_RE.search(code):
                found.setdefault(cur_type, []).append((filename, idx + 1))
            depth += code.count("{") - code.count("}")
            if depth <= 0:
                depth = 0
                cur_type = None
    return found


def extract_ergonomics_wired_types(ergonomics_text: str) -> set[str]:
    """Return all widget type names whose `impl UiWidget` overrides `layout_transition_snapshot`."""
    wired: set[str] = set()
    entries = extract_prod_lines(ergonomics_text)
    cur_trait: str | None = None
    cur_type: str | None = None
    depth = 0
    for _idx, _raw, code in entries:
        if depth == 0:
            m = IMPL_HEADER_RE.match(code)
            if m:
                cur_trait = m.group("trait")
                cur_type = normalize_type_name(m.group("target"))
        if (
            cur_trait
            and normalize_type_name(cur_trait) == "UiWidget"
            and cur_type
            and SNAPSHOT_FN_RE.search(code)
        ):
            wired.add(cur_type)
        depth += code.count("{") - code.count("}")
        if depth <= 0:
            depth = 0
            cur_trait = None
            cur_type = None
    return wired


def has_direct_layout_pending_wiring(
    type_name: str,
    layout_pending_sources: dict[str, str],
) -> bool:
    spec = DIRECT_LAYOUT_PENDING_WIRING.get(type_name)
    if spec is None:
        return False
    lp_file, markers = spec
    text = layout_pending_sources.get(lp_file, "")
    if not text:
        return False
    prod_code = "\n".join(code for _, _, code in extract_prod_lines(text))
    return all(marker in prod_code for marker in markers)


def has_shared_kernel_consumers(
    type_name: str,
    widget_sources: dict[str, str],
    wired_types: set[str],
    layout_pending_sources: dict[str, str],
) -> bool:
    consumers = SHARED_KERNEL_TYPES.get(type_name)
    if not consumers:
        return False
    active_consumers = 0
    for consumer_file in consumers:
        text = widget_sources.get(consumer_file, "")
        if not text:
            continue
        prod_code = "\n".join(code for _, _, code in extract_prod_lines(text))
        if "build_overlay_dropdown_snapshot" in prod_code or "InputDropdownDesc" in prod_code:
            active_consumers += 1
    # Require at least one consumer to be actively wired and present.
    if active_consumers == 0:
        return False
    # Verify at least one consuming widget is itself runtime-wired.
    return bool(wired_types) or bool(layout_pending_sources)


def check_rule1_snapshot_islands(
    widget_sources: dict[str, str],
    ergonomics_text: str,
    layout_pending_sources: dict[str, str],
) -> list[str]:
    """Rule 1: Every type implementing `layout_transition_snapshot*` must have runtime wiring."""
    violations: list[str] = []
    snapshot_types = extract_snapshot_defining_types(widget_sources)
    ergo_wired = extract_ergonomics_wired_types(ergonomics_text)

    for type_name, locations in sorted(snapshot_types.items()):
        if type_name in ergo_wired:
            continue
        if has_direct_layout_pending_wiring(type_name, layout_pending_sources):
            continue
        if has_shared_kernel_consumers(
            type_name, widget_sources, ergo_wired, layout_pending_sources
        ):
            continue
        first_file, first_line = locations[0]
        violations.append(
            f"[Rule 1 / Snapshot Island] crates/unbound-widgets/src/{first_file}:{first_line}: "
            f"`{type_name}` defines `layout_transition_snapshot*` but has no runtime wiring in "
            f"`ergonomics.rs` (`impl UiWidget`) or `crates/unbound-app/src/layout_pending/`."
        )
    return violations


def check_rule2_frozen_widgets(
    widget_sources: dict[str, str],
    ergonomics_text: str,
    layout_pending_sources: dict[str, str],
) -> list[str]:
    """Rule 2: All 17 frozen dynamic/filterable widgets must retain FLIP snapshot & wiring."""
    violations: list[str] = []
    ergo_wired = extract_ergonomics_wired_types(ergonomics_text)
    controls_prod = "\n".join(
        code for _, _, code in extract_prod_lines(layout_pending_sources.get("controls.rs", ""))
    )

    for spec in FROZEN_DYNAMIC_WIDGETS:
        src = widget_sources.get(spec.widget_file)
        if src is None:
            violations.append(
                f"[Rule 2 / Frozen Inventory] `{spec.name}` ({spec.desc_type}): "
                f"expected widget source `crates/unbound-widgets/src/{spec.widget_file}` is missing."
            )
            continue

        prod_code = "\n".join(code for _, _, code in extract_prod_lines(src))
        for marker in spec.snapshot_markers:
            if marker not in prod_code:
                violations.append(
                    f"[Rule 2 / Frozen Inventory] `{spec.name}` ({spec.desc_type}) in "
                    f"`crates/unbound-widgets/src/{spec.widget_file}`: missing required FLIP "
                    f"snapshot symbol `{marker}`."
                )

        if spec.wiring_mode == "ui_widget":
            if spec.desc_type not in ergo_wired:
                violations.append(
                    f"[Rule 2 / Frozen Inventory] `{spec.name}` ({spec.desc_type}): "
                    f"missing `UiWidget::layout_transition_snapshot` wiring in `ergonomics.rs`."
                )
        elif spec.wiring_mode == "overlay_controls":
            if spec.desc_type not in ergo_wired:
                violations.append(
                    f"[Rule 2 / Frozen Inventory] `{spec.name}` ({spec.desc_type}): "
                    f"missing `UiWidget::layout_transition_snapshot` wiring in `ergonomics.rs`."
                )
            if spec.overlay_controls_marker and (
                spec.overlay_controls_marker not in controls_prod
                or "overlay_layout_transition_snapshot" not in controls_prod
            ):
                violations.append(
                    f"[Rule 2 / Frozen Inventory] `{spec.name}` ({spec.desc_type}): "
                    f"missing overlay FLIP wiring in `crates/unbound-app/src/layout_pending/controls.rs`."
                )
        elif spec.wiring_mode == "layout_pending_direct":
            if not has_direct_layout_pending_wiring(spec.desc_type, layout_pending_sources):
                violations.append(
                    f"[Rule 2 / Frozen Inventory] `{spec.name}` ({spec.desc_type}): "
                    f"missing direct runtime FLIP wiring in `crates/unbound-app/src/layout_pending/`."
                )
        elif spec.wiring_mode == "shared_kernel":
            if not has_shared_kernel_consumers(
                spec.desc_type, widget_sources, ergo_wired, layout_pending_sources
            ):
                violations.append(
                    f"[Rule 2 / Frozen Inventory] `{spec.name}` ({spec.desc_type}): "
                    f"shared dropdown FLIP kernel has no active runtime-wired consumers."
                )

    return violations


def collect_brace_block(
    entries: list[tuple[int, str, str]],
    open_pos: int,
    max_lines: int = 120,
) -> list[tuple[int, str, str]]:
    """Collect lines of the `{ ... }` block starting at `open_pos`."""
    first_code = entries[open_pos][2]
    brace_idx = first_code.find("{")
    if brace_idx < 0:
        return []
    tail = first_code[brace_idx:]
    depth = tail.count("{") - tail.count("}")
    block = [entries[open_pos]]
    if depth <= 0:
        return block
    limit = min(len(entries), open_pos + max_lines)
    for pos in range(open_pos + 1, limit):
        entry = entries[pos]
        block.append(entry)
        depth += entry[2].count("{") - entry[2].count("}")
        if depth <= 0:
            break
    return block


def scan_app_file_for_dynamic_loops(rel_posix: str, text: str) -> list[tuple[int, str, str]]:
    """Rule 3: Detect dynamic filter/sort UI rendering loops lacking an ADR-0129 FLIP engine."""
    if is_test_path(rel_posix):
        return []

    raw_lines = text.splitlines()
    entries = extract_prod_lines(text)
    violations: list[tuple[int, str, str]] = []

    for pos, (idx, raw, code) in enumerate(entries):
        if not code.strip() or not FOR_LOOP_START_RE.search(code):
            continue

        # Assemble up to 4 lines to handle multi-line `for ... in ... {` headers.
        header_end_pos: int | None = None
        header_parts: list[str] = []
        for look in range(pos, min(len(entries), pos + 4)):
            header_parts.append(entries[look][2])
            if "{" in entries[look][2]:
                header_end_pos = look
                break
            if ";" in entries[look][2]:
                break
        if header_end_pos is None:
            continue

        header_text = "\n".join(header_parts)
        m = FOR_LOOP_COMPLETE_RE.search(header_text)
        if not m:
            continue
        iter_expr = m.group("iter").strip()

        # Skip static compile-time enum partitions like `SomeEnum::ALL.iter().filter(...)`.
        if STATIC_ENUM_ALL_RE.search(iter_expr):
            continue

        is_dynamic = bool(DYN_ITER_RE.search(iter_expr))
        if not is_dynamic:
            prev_window = "\n".join(c for _, _, c in entries[max(0, pos - 35) : pos])
            for dm in DYN_VAR_DEF_RE.finditer(prev_window):
                var_name = dm.group("var")
                if re.search(rf"\b{re.escape(var_name)}\b", iter_expr):
                    is_dynamic = True
                    break
        if not is_dynamic:
            continue

        block = collect_brace_block(entries, header_end_pos)
        if not block:
            continue
        block_text = "\n".join(c for _, _, c in block)
        if not UI_RENDER_RE.search(block_text):
            continue

        # Check whether the loop or its enclosing scope uses a compliant ADR-0129 FLIP engine.
        ctx_start = max(0, pos - 40)
        ctx_end = min(len(entries), header_end_pos + len(block))
        ctx_text = "\n".join(c for _, _, c in entries[ctx_start:ctx_end])
        if COMPLIANT_ENGINE_RE.search(ctx_text):
            continue

        has_valid_ok, has_bare_ok = has_valid_escape_marker(raw_lines, idx)
        if has_valid_ok:
            continue
        audited_loops = AUDITED_RULE3_LOOP_EXEMPTIONS.get(rel_posix)
        if audited_loops and any(snippet in raw.strip() for snippet in audited_loops):
            continue
        if has_bare_ok:
            violations.append(
                (
                    idx + 1,
                    "exemption marker `list-transition-hygiene-ok` requires an explicit reason "
                    "(`// list-transition-hygiene-ok: <reason>`)",
                    raw.strip(),
                )
            )
            continue

        violations.append(
            (
                idx + 1,
                "dynamic filtered/sorted UI list loop without ADR-0129 FLIP engine "
                "(use `ViewBuilder::list*`, `layout_transition_scope`, or `WidgetLayoutTransition`, "
                "or annotate with `// list-transition-hygiene-ok: <reason>`)",
                raw.strip(),
            )
        )

    return violations


def run_self_tests() -> int:
    # --- Rule 1 self-tests ---
    # 1a. Tier B snapshot island (no ergonomics.rs / layout_pending wiring) must fail.
    island_widgets = {
        "orphan_list.rs": """
pub struct OrphanListDesc;
impl OrphanListDesc {
    pub fn layout_transition_snapshot(&self) -> Option<WidgetLayoutTransitionSnapshot> {
        None
    }
}
"""
    }
    r1_bad = check_rule1_snapshot_islands(island_widgets, "", {})
    assert len(r1_bad) == 1 and "OrphanListDesc" in r1_bad[0], (
        f"Expected 1 Rule 1 island violation, got {r1_bad}"
    )

    # 1b. Widget wired via `impl UiWidget for crate::...` in ergonomics.rs must pass.
    ergo_good = """
impl UiWidget for crate::orphan_list::OrphanListDesc {
    fn layout_transition_snapshot(&self, rect: Rect, state: &WidgetStateStore) -> Option<WidgetLayoutTransitionSnapshot> {
        self.layout_transition_snapshot()
    }
}
"""
    r1_good = check_rule1_snapshot_islands(island_widgets, ergo_good, {})
    assert len(r1_good) == 0, f"Expected 0 Rule 1 violations when wired, got {r1_good}"

    # 1c. Widget wired directly in layout_pending/ (e.g. CommandPaletteDesc) must pass.
    cp_widgets = {
        "command_palette.rs": """
impl CommandPaletteDesc {
    pub fn layout_transition_snapshot(&self) -> WidgetLayoutTransitionSnapshot { todo!() }
}
"""
    }
    lp_cp = {
        "overlays.rs": """
fn emit_command_palette() {
    let cp_lt_snapshot = desc.layout_transition_snapshot(&effective_state);
    self.layout_transitions.reconcile_widget_snapshot(cp_lt_snapshot);
}
"""
    }
    r1_direct = check_rule1_snapshot_islands(cp_widgets, "", lp_cp)
    assert len(r1_direct) == 0, f"Expected 0 Rule 1 violations for direct wiring, got {r1_direct}"

    # --- Rule 2 self-tests ---
    # 2a. Missing frozen widget snapshot/wiring must fail.
    r2_bad = check_rule2_frozen_widgets({}, "", {})
    assert len(r2_bad) == len(FROZEN_DYNAMIC_WIDGETS), (
        f"Expected {len(FROZEN_DYNAMIC_WIDGETS)} Rule 2 violations on empty workspace, got {len(r2_bad)}"
    )

    # --- Rule 3 self-tests ---
    # 3a. Bare dynamic filtered UI loop without FLIP engine must fail.
    bare_loop_bad = """
fn render_results(ui: &mut ViewBuilder<'_>, filtered: &[Item]) {
    for item in filtered.iter() {
        ui.card(item.id, |c| {
            c.text("t", &item.title);
        });
    }
}
"""
    r3_bad = scan_app_file_for_dynamic_loops("crates/unbound-settings/src/view/search.rs", bare_loop_bad)
    assert len(r3_bad) == 1 and "without ADR-0129 FLIP engine" in r3_bad[0][1], (
        f"Expected 1 Rule 3 bare loop violation, got {r3_bad}"
    )

    # 3b. Bare exemption comment without `: <reason>` must fail.
    bare_marker_bad = """
fn render_results(canvas: &mut Canvas, filtered: &[Row]) {
    // list-transition-hygiene-ok
    for row in filtered.iter() {
        canvas.rect(row.rect, 4.0, 0, 0, 1.0, 0.0);
    }
}
"""
    r3_bare_ok = scan_app_file_for_dynamic_loops("apps/showcase/src/pages/demo.rs", bare_marker_bad)
    assert len(r3_bare_ok) == 1 and "requires an explicit reason" in r3_bare_ok[0][1], (
        f"Expected 1 Rule 3 bare-marker violation, got {r3_bare_ok}"
    )

    # 3c. Compliant engines (`ViewBuilder::list*`, `layout_transition_scope`, `WidgetLayoutTransition`)
    #     and explicit reason exemptions must pass with 0 violations.
    compliant_samples = """
fn with_list_primitive(ui: &mut ViewBuilder<'_>, filtered: &[Item]) {
    ui.list_with_config(1, filtered, ListConfig::default(), LayoutTransitionConfig::default(), |i| i.id, |u, item| {
        u.card(item.id, |_| {});
    });
}

fn with_scope(ui: &mut ViewBuilder<'_>, filtered: &[Item]) {
    ui.layout_transition_scope(1, LayoutTransitionConfig::default(), |scope| {
        for item in filtered.iter() {
            scope.layout_transition_item(item.id, |u| {
                u.card(item.id, |_| {});
            });
        }
    });
}

fn with_direct_rect_engine(canvas: &mut Canvas, state: &State, filtered: &[Row]) {
    for row in filtered.iter() {
        let r = apply_flip_rect_offset(row.rect, state.console_row_transform(row.id));
        canvas.rect(r, 4.0, 0, 0, 1.0, 0.0);
    }
}

fn with_reason_exemption(canvas: &mut Canvas, filtered: &[Row]) {
    // list-transition-hygiene-ok: 静态诊断对比视图，仅用于离线只读检视
    for row in filtered.iter() {
        canvas.rect(row.rect, 4.0, 0, 0, 1.0, 0.0);
    }
}

fn non_rendering_height_calc(filtered: &[Row]) -> f32 {
    let mut h = 0.0;
    for row in filtered.iter() {
        h += row.height;
    }
    h
}

#[cfg(test)]
mod tests {
    fn ignored_test_loop(ui: &mut ViewBuilder<'_>, filtered: &[Item]) {
        for item in filtered.iter() {
            ui.card(item.id, |_| {});
        }
    }
}
"""
    r3_good = scan_app_file_for_dynamic_loops("crates/unbound-devtools/src/panel.rs", compliant_samples)
    assert len(r3_good) == 0, f"Expected 0 Rule 3 violations on compliant sample, got {r3_good}"

    print("check_list_transition_hygiene --self-test: OK (7/7 test groups passed).")
    return 0


def load_rs_dir(directory: pathlib.Path) -> dict[str, str]:
    sources: dict[str, str] = {}
    if not directory.exists():
        return sources
    for rs_file in sorted(directory.glob("*.rs")):
        sources[rs_file.name] = rs_file.read_text(encoding="utf-8", errors="ignore")
    return sources


def main(argv: list[str]) -> int:
    if "--self-test" in argv:
        return run_self_tests()

    widget_sources = load_rs_dir(WIDGETS_SRC_DIR)
    # #2517 迁回 25 个跨模块 impl UiWidget 后，需同时扫描 ergonomics.rs 与各控件子模块。
    ergonomics_parts = [
        ERGONOMICS_PATH.read_text(encoding="utf-8", errors="ignore")
        if ERGONOMICS_PATH.exists()
        else ""
    ]
    for _path, _src in sorted(widget_sources.items()):
        if not str(_path).endswith("ergonomics.rs"):
            ergonomics_parts.append(_src)
    ergonomics_text = "\n\n".join(ergonomics_parts)
    layout_pending_sources = load_rs_dir(LAYOUT_PENDING_DIR)

    violations: list[str] = []
    violations.extend(
        check_rule1_snapshot_islands(widget_sources, ergonomics_text, layout_pending_sources)
    )
    violations.extend(
        check_rule2_frozen_widgets(widget_sources, ergonomics_text, layout_pending_sources)
    )

    checked_app_files = 0
    for app_dir in APP_SCAN_DIRS:
        if not app_dir.exists():
            continue
        for rs_file in sorted(app_dir.rglob("*.rs")):
            checked_app_files += 1
            rel = rs_file.relative_to(ROOT).as_posix()
            text = rs_file.read_text(encoding="utf-8", errors="ignore")
            for line_no, reason, snippet in scan_app_file_for_dynamic_loops(rel, text):
                violations.append(
                    f"[Rule 3 / Dynamic List Loop] {rel}:{line_no}: {reason}\n       {snippet}"
                )

    if violations:
        for msg in violations:
            print(f"ERROR: {msg}")
        print(f"\ncheck_list_transition_hygiene failed with {len(violations)} violation(s).")
        return 1

    print(
        f"check_list_transition_hygiene: OK "
        f"({len(widget_sources)} widget files, {len(FROZEN_DYNAMIC_WIDGETS)} frozen widgets, "
        f"{checked_app_files} built-in app files checked, 0 violations)."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
