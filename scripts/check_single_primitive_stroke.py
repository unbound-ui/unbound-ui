#!/usr/bin/env python3
"""Zero-compile static guard for single-primitive outlined strokes (PR #2109).

Mirrors the mechanical source-scan logic from
`crates/unbound-widgets/tests/integration/fluent_conformance.rs`
(`single_background_widgets_forbid_inset_and_split_hollow_border`) so it runs
in seconds during `just gate-check` and GitHub Actions `gate.yml` without
compiling Rust:

1. `inset-fill-anti-pattern`: Zero-exemption ban on `.inflate(-1.0)` inset fill
   anti-pattern across all non-test `.rs` files in `crates/unbound-widgets/src/`.
2. `split-hollow-border`: Bans splitting same-rect background fill
   (`surface`, `surface_color`, or `instance(..., SubElement::Background, ...)`)
   + hollow border (`outlined(..., Token::NONE, border, ...)` or
   `instance(..., Token::NONE, border, ..., SubElement::Border, ...)`) within
   25 lines on the same normalized rect expression. The 12 target single-bg
   widgets are strictly zero-exemption; only dual-zone fills and explicitly
   audited decorative/fixture files are exempt.
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
WIDGETS_SRC_DIR = ROOT / "crates" / "unbound-widgets" / "src"

# 12 个目标单背景控件（A 组 5 个内缩控件 + B 组 7 个同位双图元控件）：严禁任何豁免。
TARGET_12_SINGLE_BG_WIDGETS: tuple[str, ...] = (
    "button.rs",
    "drop_down_button.rs",
    "repeat_button.rs",
    "select.rs",
    "text_input.rs",
    "toggle_button.rs",
    "password_box.rs",
    "text_area.rs",
    "number_input.rs",
    "calendar_date_picker.rs",
    "date_picker_wheel.rs",
    "tag_input.rs",
)

# 左右双区异色填充控件：必须由两块异色填充与外框空心边框组成，属架构允许豁免。
DUAL_ZONE_FILL_EXEMPT: frozenset[str] = frozenset(
    {
        "split_button.rs",
        "toggle_split_button.rs",
    }
)

# 非单背景装饰框、动态叠加环与像素对照夹具的显式豁免清单。
NON_SINGLE_BG_DECORATIVE_EXEMPT: frozenset[str] = frozenset(
    {
        "address_bar.rs",
        "color_picker.rs",
        "color_swatch.rs",
        "combobox.rs",
        "command_palette.rs",
        "curve_editor.rs",
        "date_picker.rs",
        "slot_fixture.rs",
        "workspace_chrome.rs",
    }
)

MAX_SPLIT_LINE_DISTANCE = 25


@dataclass(frozen=True)
class Violation:
    rel_path: str
    rule_id: str
    message: str


def skip_non_code(source: str, i: int) -> int | None:
    """Skip comments, strings, raw strings, and char literals starting at `i`."""
    n = len(source)
    if i >= n:
        return None

    # 单行注释
    if source.startswith("//", i):
        nl = source.find("\n", i + 2)
        return n if nl == -1 else nl

    # 块注释（支持嵌套）
    if source.startswith("/*", i):
        depth = 1
        j = i + 2
        while j < n and depth > 0:
            if source.startswith("/*", j):
                depth += 1
                j += 2
            elif source.startswith("*/", j):
                depth -= 1
                j += 2
            else:
                j += 1
        return j

    # 原始字符串 r#"..."# / br#"..."#
    raw_start: int | None = None
    if source[i] == "r":
        raw_start = i + 1
    elif source.startswith("br", i):
        raw_start = i + 2
    if raw_start is not None:
        j = raw_start
        hashes = 0
        while j < n and source[j] == "#":
            hashes += 1
            j += 1
        if j < n and source[j] == '"':
            j += 1
            closing = '"' + ("#" * hashes)
            end = source.find(closing, j)
            return n if end == -1 else end + len(closing)

    # 普通字符串 "..." / b"..."
    str_start: int | None = None
    if source[i] == '"':
        str_start = i + 1
    elif source.startswith('b"', i):
        str_start = i + 2
    if str_start is not None:
        j = str_start
        while j < n:
            if source[j] == "\\":
                j += 2
            elif source[j] == '"':
                return j + 1
            else:
                j += 1
        return n

    # 字符字面量 'x' / '\x' / b'x'（避开生命周期标注）
    char_start: int | None = None
    if source[i] == "'":
        char_start = i + 1
    elif source.startswith("b'", i):
        char_start = i + 2
    if char_start is not None and char_start < n:
        if source[char_start] == "\\":
            k = char_start + 2
            while k < n and k <= char_start + 10:
                if source[k] == "'":
                    return k + 1
                k += 1
        else:
            ch = source[char_start]
            nxt = char_start + 1
            if ch != "'" and ch != "\n" and nxt < n and source[nxt] == "'":
                return nxt + 1

    return None


def production_source(source: str) -> str:
    """Strip `#[cfg(test)]` items/modules while preserving line numbers."""
    n = len(source)
    out: list[str] = []
    i = 0

    while i < n:
        nxt = skip_non_code(source, i)
        if nxt is not None:
            out.append(source[i:nxt])
            i = nxt
            continue

        if source.startswith("#[cfg(test)]", i):
            i += len("#[cfg(test)]")
            brace_depth = 0
            bracket_depth = 0
            paren_depth = 0
            seen_brace = False
            while i < n:
                nxt_inner = skip_non_code(source, i)
                if nxt_inner is not None:
                    out.append("\n" * source[i:nxt_inner].count("\n"))
                    i = nxt_inner
                    continue
                ch = source[i]
                if ch == "{":
                    brace_depth += 1
                    seen_brace = True
                elif ch == "}":
                    if brace_depth > 0:
                        brace_depth -= 1
                    if seen_brace and brace_depth == 0:
                        i += 1
                        break
                elif ch == "[":
                    bracket_depth += 1
                elif ch == "]" and bracket_depth > 0:
                    bracket_depth -= 1
                elif ch == "(":
                    paren_depth += 1
                elif ch == ")" and paren_depth > 0:
                    paren_depth -= 1
                elif (
                    ch == ";"
                    and not seen_brace
                    and brace_depth == 0
                    and bracket_depth == 0
                    and paren_depth == 0
                ):
                    i += 1
                    break
                elif ch == "\n":
                    out.append("\n")
                i += 1
            continue

        out.append(source[i])
        i += 1

    return "".join(out)


def strip_line_comments(source: str) -> str:
    """Strip single-line `//` comments while preserving line count."""
    lines: list[str] = []
    for line in source.splitlines():
        idx = line.find("//")
        lines.append(line if idx == -1 else line[:idx])
    return "\n".join(lines) + ("\n" if source.endswith("\n") else "")


def extract_fn_calls(source: str, fn_name: str) -> list[tuple[int, list[str]]]:
    """Extract `(line_no, args)` for calls to `fn_name(...)`."""
    n = len(source)
    name_len = len(fn_name)
    calls: list[tuple[int, list[str]]] = []
    i = 0

    while i + name_len < n:
        if source[i : i + name_len] == fn_name:
            prev_is_ident = i > 0 and (
                source[i - 1].isalnum() or source[i - 1] == "_"
            )
            if not prev_is_ident:
                j = i + name_len
                while j < n and source[j].isspace():
                    j += 1
                if j < n and source[j] == "(":
                    line_no = source.count("\n", 0, i) + 1
                    depth = 1
                    k = j + 1
                    args: list[str] = []
                    cur_start = k
                    while k < n and depth > 0:
                        ch = source[k]
                        if ch in "([{":
                            depth += 1
                        elif ch in ")]}":
                            depth -= 1
                            if depth == 0:
                                args.append(source[cur_start:k].strip())
                        elif ch == "," and depth == 1:
                            args.append(source[cur_start:k].strip())
                            cur_start = k + 1
                        k += 1
                    calls.append((line_no, args))
                    i = k
                    continue
        i += 1

    return calls


def normalize_expr(expr: str) -> str:
    """Strip all whitespace from an expression for structural equality."""
    return "".join(ch for ch in expr if not ch.isspace())


def find_split_hollow_border_violations(prod: str) -> list[str]:
    """Find same-rect fill + hollow-border split violations in production code."""
    fill_calls: list[tuple[str, int, str]] = []
    for line, args in extract_fn_calls(prod, "surface"):
        if args:
            fill_calls.append(("surface", line, normalize_expr(args[0])))
    for line, args in extract_fn_calls(prod, "surface_color"):
        if args:
            fill_calls.append(("surface_color", line, normalize_expr(args[0])))
    for line, args in extract_fn_calls(prod, "instance"):
        if (
            len(args) >= 8
            and normalize_expr(args[2]) != "Token::NONE"
            and normalize_expr(args[3]) == "Token::NONE"
            and normalize_expr(args[7]) == "SubElement::Background"
        ):
            fill_calls.append(("instance(Background)", line, normalize_expr(args[0])))

    hollow_border_calls: list[tuple[str, int, str]] = []
    for line, args in extract_fn_calls(prod, "outlined"):
        if (
            len(args) >= 4
            and normalize_expr(args[2]) == "Token::NONE"
            and normalize_expr(args[3]) != "Token::NONE"
        ):
            hollow_border_calls.append(("outlined", line, normalize_expr(args[0])))
    for line, args in extract_fn_calls(prod, "instance"):
        if (
            len(args) >= 8
            and normalize_expr(args[2]) == "Token::NONE"
            and normalize_expr(args[3]) != "Token::NONE"
            and normalize_expr(args[7]) == "SubElement::Border"
        ):
            hollow_border_calls.append(("instance(Border)", line, normalize_expr(args[0])))

    violations: list[str] = []
    for fill_kind, fill_line, fill_rect in fill_calls:
        for border_kind, border_line, border_rect in hollow_border_calls:
            if (
                border_rect == fill_rect
                and abs(border_line - fill_line) <= MAX_SPLIT_LINE_DISTANCE
            ):
                violations.append(
                    f"split {fill_kind}(L{fill_line}) + hollow {border_kind}(L{border_line}) "
                    f"on same rect `{fill_rect}`"
                )
    return violations


def collect_non_test_rs_files(src_dir: pathlib.Path) -> list[pathlib.Path]:
    """Recursively collect non-test `.rs` files under `src_dir`."""
    out: list[pathlib.Path] = []
    for path in sorted(src_dir.rglob("*.rs")):
        rel_parts = path.relative_to(src_dir).parts
        if "tests" in rel_parts[:-1]:
            continue
        if path.name == "tests.rs":
            continue
        out.append(path)
    return out


def scan_source(rel: str, source: str) -> list[Violation]:
    """Run Rules 1 & 2 against a single widget source file."""
    prod = strip_line_comments(production_source(source))
    violations: list[Violation] = []

    if ".inflate(-1.0)" in prod:
        violations.append(
            Violation(
                rel_path=rel,
                rule_id="inset-fill-anti-pattern",
                message="forbidden .inflate(-1.0) inset fill anti-pattern",
            )
        )

    if rel in DUAL_ZONE_FILL_EXEMPT or rel in NON_SINGLE_BG_DECORATIVE_EXEMPT:
        return violations

    for msg in find_split_hollow_border_violations(prod):
        violations.append(
            Violation(
                rel_path=rel,
                rule_id="split-hollow-border",
                message=msg,
            )
        )
    return violations


def run_workspace_scan() -> list[Violation]:
    """Validate target widget invariants and scan `crates/unbound-widgets/src/`."""
    violations: list[Violation] = []

    for target in TARGET_12_SINGLE_BG_WIDGETS:
        if not (WIDGETS_SRC_DIR / target).is_file():
            violations.append(
                Violation(
                    rel_path=target,
                    rule_id="missing-target-widget",
                    message=f"expected target widget source file to exist: {target}",
                )
            )
        if target in DUAL_ZONE_FILL_EXEMPT or target in NON_SINGLE_BG_DECORATIVE_EXEMPT:
            violations.append(
                Violation(
                    rel_path=target,
                    rule_id="illegal-target-exemption",
                    message=f"target single-background widget must never be exempt: {target}",
                )
            )

    files = collect_non_test_rs_files(WIDGETS_SRC_DIR)
    if not files:
        violations.append(
            Violation(
                rel_path="crates/unbound-widgets/src",
                rule_id="empty-scan",
                message="expected widget source files under crates/unbound-widgets/src/",
            )
        )
        return violations

    for path in files:
        rel = path.relative_to(WIDGETS_SRC_DIR).as_posix()
        source = path.read_text(encoding="utf-8")
        violations.extend(scan_source(rel, source))

    return violations


def run_self_test() -> int:
    """Verify positive and negative cases for single-primitive stroke detection."""
    # 1. 合法单图元 `outlined` 必须零告警
    clean = """
        out.push(outlined(bounds, radius, Token::CONTROL_FILL, Token::CONTROL_STROKE, 1.0, z));
    """
    assert scan_source("button.rs", clean) == [], f"clean case failed: {scan_source('button.rs', clean)}"

    # 2. 禁止 `.inflate(-1.0)` 内缩填充
    inset = """
        let inner = bounds.inflate(-1.0);
        out.push(surface(inner, radius, Token::CONTROL_FILL, z));
    """
    v_inset = scan_source("button.rs", inset)
    assert any(v.rule_id == "inset-fill-anti-pattern" for v in v_inset), f"inset case missed: {v_inset}"

    # 3. 拦截 `surface` + 空心 `outlined(..., Token::NONE, ...)` 拆分
    split_outlined = """
        out.push(surface(bounds, radius, Token::CONTROL_FILL, z));
        out.push(outlined(bounds, radius, Token::NONE, Token::CONTROL_STROKE, 1.0, z));
    """
    v_split = scan_source("select.rs", split_outlined)
    assert any(v.rule_id == "split-hollow-border" for v in v_split), f"split outlined missed: {v_split}"

    # 4. 拦截 `surface` + 直接手写 `instance(..., Token::NONE, ..., SubElement::Border, ...)` 拆分
    split_instance = """
        out.push(surface(bounds, radius, Token::CONTROL_FILL, z));
        out.push(instance(
            bounds,
            [radius; 4],
            Token::NONE,
            Token::CONTROL_STROKE,
            1.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Border,
            z,
        ));
    """
    v_inst = scan_source("text_input.rs", split_instance)
    assert any(v.rule_id == "split-hollow-border" for v in v_inst), f"split instance missed: {v_inst}"

    # 5. `#[cfg(test)]` 块与注释中的示例代码不触发误报
    in_tests = """
        // bounds.inflate(-1.0)
        #[cfg(test)]
        mod tests {
            fn demo() {
                let _ = bounds.inflate(-1.0);
                out.push(surface(bounds, r, Token::CONTROL_FILL, z));
                out.push(outlined(bounds, r, Token::NONE, Token::CONTROL_STROKE, 1.0, z));
            }
        }
    """
    assert scan_source("button.rs", in_tests) == [], f"test block leaked: {scan_source('button.rs', in_tests)}"

    print("[single-primitive-stroke] self-test passed (5 cases).")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Zero-compile single-primitive outlined stroke anti-regression guard."
    )
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="Run built-in self-tests and exit.",
    )
    args = parser.parse_args(argv)

    if args.self_test:
        return run_self_test()

    violations = run_workspace_scan()
    if violations:
        print(
            f"[single-primitive-stroke] FAILED with {len(violations)} violation(s):",
            file=sys.stderr,
        )
        for v in violations:
            print(f"  - {v.rel_path} [{v.rule_id}]: {v.message}", file=sys.stderr)
        return 1

    scanned = len(collect_non_test_rs_files(WIDGETS_SRC_DIR))
    print(f"[single-primitive-stroke] passed ({scanned} widget source file(s), 0 violations).")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
