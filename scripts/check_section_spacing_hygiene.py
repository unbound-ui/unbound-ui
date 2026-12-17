#!/usr/bin/env python3
"""Static anti-regression gate for section spacing & strongly-typed settings hygiene (Spec #2017 / #2021).

Guards `crates/` and `apps/` production Rust sources against regressions that cause
section headers to stick to preceding cards (Gestalt proximity violation):
1. Global guard across `crates/` and `apps/`:
   - Re-introduction of removed escape-hatch APIs `settings_group_header(...)`,
     `settings_card_stack(...)`, and removed orphan font-size constant
     `font_size::SECTION_TITLE` / `SECTION_TITLE`.
2. Non-`SettingsPage`/`SectionStack` container guard (outside internal settings
   container implementation modules):
   - Hand-assembling settings sections or card groups inside a `.gap(0.0)` / `.gap(0)`
     container block (e.g. `.gap(0.0)` directly hosting `settings_section`,
     `settings_card_group`, or multiple `settings_card` / `settings_expander` calls).
   - Hand-assembling naked section headers (e.g. `BODY_STRONG` + `SEMIBOLD` or
     standalone header text) alongside cards (`settings_card` / `settings_expander` /
     `settings_card_group`) inside a uniform-gap `col_stretch(...)` column instead of
     using `SettingsPage` or `SectionStack` + `SectionDensity`.

Exemption policy:
- `#[cfg(test)]` blocks, `tests/` directories, `tests.rs` files, and comments/string
  literals are ignored.
- Audited exceptions may carry an inline `section-spacing-hygiene-ok` marker on the
  same line or the immediately preceding line.
"""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

SCAN_DIRS = [
    ROOT / "crates",
    ROOT / "apps",
]

# Internal container implementation files that legitimately implement SettingsPage,
# SettingsSection, SettingsExpander, and SectionStack primitives.
INTERNAL_IMPL_FILES: tuple[str, ...] = (
    "crates/unbound-app/src/settings.rs",
    "crates/unbound-app/src/settings_archetypes.rs",
)

ESCAPE_MARKER = "section-spacing-hygiene-ok"

CFG_TEST_RE = re.compile(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]")

# Rule 1: Removed escape-hatch APIs & orphan font-size constant.
REMOVED_API_PATTERNS: tuple[tuple[re.Pattern[str], str], ...] = (
    (
        re.compile(r"\bsettings_group_header\s*\("),
        "removed escape-hatch API `settings_group_header(...)` (use `SettingsPage::section*` or `SectionStack::section*`)",
    ),
    (
        re.compile(r"\bsettings_card_stack\s*\("),
        "removed escape-hatch API `settings_card_stack(...)` (use `SettingsSection` / `SettingsCardGroup` or `SectionStack`)",
    ),
    (
        re.compile(r"\b(?:font_size::)?SECTION_TITLE\b"),
        "removed orphan font-size constant `SECTION_TITLE` (use `font_size::BODY_STRONG` + `weight::SEMIBOLD`)",
    ),
)

# Rule 2: Zero-gap container or uniform-gap `col_stretch` hand-assembling sections + cards.
ZERO_LITERAL_RE = re.compile(r"^0(?:\.0+)?(?:_?f32)?$")
ZERO_GAP_RE = re.compile(r"\.gap\s*\(\s*0(?:\.0+)?(?:_?f32)?\s*\)")
COL_STRETCH_RE = re.compile(r"\.col_stretch\s*\(")
SECTION_OR_GROUP_CALL_RE = re.compile(r"\.(?:settings_section|settings_card_group)\s*\(")
CARD_CALL_RE = re.compile(
    r"\.(?:settings_card|settings_expander|settings_card_group|settings_section)\s*\("
)
NAKED_HEADER_HINT_RE = re.compile(
    r"(?:\bBODY_STRONG\b|\bSEMIBOLD\b|\btext_semibold\s*\(|\bsection_header\s*\(|\bgroup_header\s*\()"
)
STRUCTURED_CONTAINER_RE = re.compile(
    r"\.(?:settings_page(?:_with_width|_with_title)?|section_stack)\s*\("
)


def has_escape_marker(lines: list[str], idx: int) -> bool:
    if ESCAPE_MARKER in lines[idx]:
        return True
    if idx > 0 and ESCAPE_MARKER in lines[idx - 1]:
        return True
    return False


def is_test_path(rel_posix: str) -> bool:
    parts = pathlib.PurePosixPath(rel_posix).parts
    if "tests" in parts or "benches" in parts:
        return True
    if parts and parts[-1] in ("tests.rs", "test.rs"):
        return True
    return False


def strip_comments_and_strings(line: str, block_comment_depth: int) -> tuple[str, int]:
    """Strip `//` and nested `/* ... */` comments plus string/char literals for safe scanning."""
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


def collect_closure_body(
    entries: list[tuple[int, str, str]],
    start_pos: int,
    max_lookahead_lines: int = 8,
    max_body_lines: int = 120,
) -> tuple[list[tuple[int, str, str]], int | None]:
    """Collect lines belonging to the first `{ ... }` closure body starting near `start_pos`."""
    open_pos: int | None = None
    brace_depth = 0
    end_search = min(len(entries), start_pos + max_lookahead_lines)
    for pos in range(start_pos, end_search):
        _, _, code = entries[pos]
        if "{" in code:
            open_pos = pos
            # Start tracking from the first '{' on this line
            first_brace = code.find("{")
            tail = code[first_brace:]
            brace_depth = tail.count("{") - tail.count("}")
            break
        if ";" in code and pos > start_pos:
            return [], None

    if open_pos is None:
        return [], None

    body = [entries[open_pos]]
    if brace_depth <= 0:
        return body, open_pos

    limit = min(len(entries), open_pos + max_body_lines)
    for pos in range(open_pos + 1, limit):
        entry = entries[pos]
        body.append(entry)
        brace_depth += entry[2].count("{") - entry[2].count("}")
        if brace_depth <= 0:
            break
    return body, open_pos


def is_zero_gap_col_stretch(
    entries: list[tuple[int, str, str]],
    start_pos: int,
    open_pos: int,
) -> bool:
    """Return True when `col_stretch(key, gap, |...| { ... })` passes a literal `0` / `0.0` gap."""
    header = "\n".join(entries[p][2] for p in range(start_pos, open_pos + 1))
    m = COL_STRETCH_RE.search(header)
    if not m:
        return False
    i = m.end()
    n = len(header)
    paren_depth = 0
    bracket_depth = 0
    brace_depth = 0
    args: list[str] = []
    buf: list[str] = []
    while i < n:
        ch = header[i]
        if ch == "(":
            paren_depth += 1
            buf.append(ch)
        elif ch == ")":
            if paren_depth == 0:
                args.append("".join(buf))
                break
            paren_depth -= 1
            buf.append(ch)
        elif ch == "[":
            bracket_depth += 1
            buf.append(ch)
        elif ch == "]":
            bracket_depth = max(0, bracket_depth - 1)
            buf.append(ch)
        elif ch == "{":
            if paren_depth == 0 and bracket_depth == 0 and brace_depth == 0:
                args.append("".join(buf))
                break
            brace_depth += 1
            buf.append(ch)
        elif ch == "}":
            brace_depth = max(0, brace_depth - 1)
            buf.append(ch)
        elif ch == "," and paren_depth == 0 and bracket_depth == 0 and brace_depth == 0:
            args.append("".join(buf))
            buf = []
        else:
            buf.append(ch)
        i += 1
    if len(args) < 2:
        return False
    return bool(ZERO_LITERAL_RE.match(args[1].strip()))


def strip_structured_subblocks(
    body: list[tuple[int, str, str]],
    max_lookahead_lines: int = 8,
) -> list[tuple[int, str, str]]:
    """Exclude nested `.settings_page*(...)` / `.section_stack(...)` closure sub-blocks.

    Only code inside those nested structured container closures is omitted; sibling code
    directly hosted in the outer `.gap(0.0)` / `col_stretch(...)` block remains checked.
    """
    filtered: list[tuple[int, str, str]] = []
    i = 0
    n = len(body)
    while i < n:
        idx, raw, code = body[i]
        m = STRUCTURED_CONTAINER_RE.search(code)
        if not m:
            filtered.append((idx, raw, code))
            i += 1
            continue

        prefix = code[: m.start()]
        if prefix.strip():
            filtered.append((idx, raw, prefix))

        open_idx: int | None = None
        brace_depth = 0
        search_end = min(n, i + max_lookahead_lines)
        for j in range(i, search_end):
            seg = body[j][2][m.end() :] if j == i else body[j][2]
            if "{" in seg:
                open_idx = j
                tail = seg[seg.find("{") :]
                brace_depth = tail.count("{") - tail.count("}")
                break
            if ";" in seg and j > i:
                break

        if open_idx is None:
            i += 1
            continue

        j = open_idx
        while brace_depth > 0 and j + 1 < n:
            j += 1
            brace_depth += body[j][2].count("{") - body[j][2].count("}")
        i = j + 1

    return filtered


def scan_text(rel_posix: str, text: str) -> list[tuple[int, str, str]]:
    """Scan a single Rust source file and return `(line_no, message, snippet)` list."""
    if is_test_path(rel_posix):
        return []

    raw_lines = text.splitlines()
    entries = extract_prod_lines(text)
    violations: list[tuple[int, str, str]] = []
    is_internal = rel_posix in INTERNAL_IMPL_FILES

    # Rule 1 (global): Removed escape-hatch APIs & orphan constant must never return.
    for idx, raw, code in entries:
        if not code.strip() or has_escape_marker(raw_lines, idx):
            continue
        for pattern, reason in REMOVED_API_PATTERNS:
            if pattern.search(code):
                violations.append((idx + 1, reason, raw.strip()))

    if is_internal:
        return violations

    # Rule 2: Hand-assembled section headers + card groups inside `.gap(0.0)` or
    # `col_stretch(...)` outside `SettingsPage` / `SectionStack`.
    reported_lines: set[int] = set()
    for pos, (idx, raw, code) in enumerate(entries):
        if not code.strip() or has_escape_marker(raw_lines, idx):
            continue

        # Rule 2a: `.gap(0.0)` container hosting sections / card groups / naked headers + cards.
        if ZERO_GAP_RE.search(code):
            body, _ = collect_closure_body(entries, pos)
            if not body:
                continue
            effective_body = strip_structured_subblocks(body)
            body_text = "\n".join(c for _, _, c in effective_body)
            has_section_or_group = bool(SECTION_OR_GROUP_CALL_RE.search(body_text))
            has_card = bool(CARD_CALL_RE.search(body_text))
            has_naked_header = bool(NAKED_HEADER_HINT_RE.search(body_text))
            if has_section_or_group or (has_card and has_naked_header):
                if (idx + 1) not in reported_lines:
                    reported_lines.add(idx + 1)
                    violations.append(
                        (
                            idx + 1,
                            "`.gap(0.0)` container hosting settings section/cards or naked section header "
                            "(use `SettingsPage` or `SectionStack` with `SectionDensity`)",
                            raw.strip(),
                        )
                    )

        # Rule 2b: `col_stretch(..., 0.0, ...)` hosting sections/card groups/naked headers + cards,
        # or non-zero uniform-gap `col_stretch(...)` hand-assembling naked section header + cards.
        if COL_STRETCH_RE.search(code):
            body, open_pos = collect_closure_body(entries, pos)
            if not body or open_pos is None:
                continue
            effective_body = strip_structured_subblocks(body)
            body_text = "\n".join(c for _, _, c in effective_body)
            zero_gap = is_zero_gap_col_stretch(entries, pos, open_pos)
            has_section_or_group = bool(SECTION_OR_GROUP_CALL_RE.search(body_text))
            has_card = bool(CARD_CALL_RE.search(body_text))
            has_naked_header = bool(NAKED_HEADER_HINT_RE.search(body_text))
            if zero_gap and (has_section_or_group or (has_card and has_naked_header)):
                if (idx + 1) not in reported_lines:
                    reported_lines.add(idx + 1)
                    violations.append(
                        (
                            idx + 1,
                            "zero-gap `col_stretch(..., 0.0, ...)` hosting settings section/card group or naked section header "
                            "(use `SettingsPage` or `SectionStack` with `SectionDensity`)",
                            raw.strip(),
                        )
                    )
            elif has_card and has_naked_header:
                if (idx + 1) not in reported_lines:
                    reported_lines.add(idx + 1)
                    violations.append(
                        (
                            idx + 1,
                            "uniform-gap `col_stretch(...)` hand-assembling naked section header alongside cards "
                            "(use `SettingsPage` or `SectionStack` with `SectionDensity`)",
                            raw.strip(),
                        )
                    )

    return violations


def scan_file(path: pathlib.Path) -> list[tuple[int, str, str]]:
    rel_posix = path.relative_to(ROOT).as_posix()
    text = path.read_text(encoding="utf-8", errors="ignore")
    return scan_text(rel_posix, text)


def run_self_tests() -> int:
    # 1. Removed escape-hatch APIs & orphan constant must be rejected globally,
    #    while `#[cfg(test)]` blocks are ignored and post-test prod code is still checked.
    sample_removed_apis = """
#[cfg(test)]
mod tests {
    fn ignored(v: &mut ViewBuilder<'_>) {
        v.settings_group_header("k", "t");
        v.settings_card_stack("k", |_| {});
        let _ = font_size::SECTION_TITLE;
    }
}

fn bad_prod(v: &mut ViewBuilder<'_>) {
    v.settings_group_header("k", "Title");
    v.settings_card_stack("s", |_| {});
    let _sz = font_size::SECTION_TITLE;
}
"""
    hits = scan_text("crates/unbound-settings/src/view.rs", sample_removed_apis)
    assert len(hits) == 3, f"Expected 3 removed-API violations, got {hits}"
    assert any("settings_group_header" in h[1] for h in hits)
    assert any("settings_card_stack" in h[1] for h in hits)
    assert any("SECTION_TITLE" in h[1] for h in hits)

    # 2. `.gap(0.0)` hosting `settings_section` or naked header + `settings_card` must fail.
    sample_zero_gap_bad = """
fn bad_zero_gap(v: &mut ViewBuilder<'_>) {
    v.container("root", RawNodeDesc::container().column().gap(0.0), |col| {
        col.settings_section("sec", "General", |s| {});
    });
    v.container("root2", RawNodeDesc::container().column().gap(0.0), |col| {
        col.text("hdr", "Section", font_size::BODY_STRONG, weight::SEMIBOLD, Token::TEXT_PRIMARY);
        col.settings_card("c1", |c| {});
    });
}
"""
    hits = scan_text("apps/showcase/src/pages/settings.rs", sample_zero_gap_bad)
    assert len(hits) == 2, f"Expected 2 zero-gap violations, got {hits}"

    # 3. Uniform-gap `col_stretch` hand-assembling naked section header + `settings_card` must fail.
    sample_col_stretch_bad = """
fn bad_col_stretch(v: &mut ViewBuilder<'_>) {
    v.col_stretch("body", 8.0, |col| {
        col.text("h1", "Release Notes", font_size::BODY_STRONG, weight::SEMIBOLD, Token::TEXT_PRIMARY);
        col.settings_card("card_a", |c| {});
        col.text("h2", "History", font_size::BODY_STRONG, weight::SEMIBOLD, Token::TEXT_PRIMARY);
        col.settings_expander("exp_b", |e| {});
    });
}
"""
    hits = scan_text("crates/unbound-settings/src/view.rs", sample_col_stretch_bad)
    assert len(hits) == 1 and "col_stretch" in hits[0][1], (
        f"Expected 1 col_stretch violation, got {hits}"
    )

    # 4. Compliant `SettingsPage` / `SectionStack`, non-card `col_stretch`, and explicit
    #    `// section-spacing-hygiene-ok` escape markers must pass with 0 violations.
    sample_good = """
fn good_views(v: &mut ViewBuilder<'_>) {
    v.settings_page("page", |page| {
        page.section("sec", "General", |sec| {
            sec.card("c1", |_| {});
        });
    });

    v.section_stack("wizard", SectionDensity::Spacious, |stack| {
        stack.section("step1", "Overview", |sec| {
            sec.text_muted("desc", "Details");
        });
    });

    // Regular text-only column without cards is fine.
    v.col_stretch("notes", 8.0, |col| {
        col.text("t", "Title", font_size::BODY_STRONG, weight::SEMIBOLD, Token::TEXT_PRIMARY);
        col.text_muted("m", "Body");
    });

    // Audited exemption on same or preceding line.
    // section-spacing-hygiene-ok
    v.col_stretch("audited", 8.0, |col| {
        col.text("h", "Audited", font_size::BODY_STRONG, weight::SEMIBOLD, Token::TEXT_PRIMARY);
        col.settings_card("c", |_| {});
    });

    // Unrelated constant containing SECTION_TITLE as substring must not false-positive.
    let _h = FLYOUT_SECTION_TITLE_HEIGHT;
}
"""
    hits = scan_text("crates/unbound-welcome/src/view.rs", sample_good)
    assert len(hits) == 0, f"Expected 0 violations on compliant sample, got {hits}"

    # 5. Internal settings implementation files are exempt from Rule 2 but still subject to Rule 1.
    sample_internal = """
fn impl_expander(v: &mut ViewBuilder<'_>) {
    v.container("exp", RawNodeDesc::container().column().gap(0.0), |col| {
        col.text("h", "Header", font_size::BODY_STRONG, weight::SEMIBOLD, Token::TEXT_PRIMARY);
        col.settings_card("inner", |_| {});
    });
}
"""
    hits = scan_text("crates/unbound-app/src/settings.rs", sample_internal)
    assert len(hits) == 0, f"Expected 0 violations for internal settings.rs, got {hits}"

    # 6. Zero-gap `col_stretch(..., 0.0, ...)` hosting `settings_section` or `settings_card_group`
    #    (single-line and multi-line) must fail.
    sample_zero_col_stretch_bad = """
fn bad_zero_col_stretch(v: &mut ViewBuilder<'_>) {
    v.col_stretch("k1", 0.0, |col| {
        col.settings_section("s1", "General", |s| {});
    });
    v.col_stretch(
        mix_key(root, 0x02),
        0.0f32,
        |col| {
            col.settings_card_group("g1", |g| {});
        },
    );
}
"""
    hits = scan_text("crates/unbound-settings/src/view.rs", sample_zero_col_stretch_bad)
    assert len(hits) == 2 and all("zero-gap" in h[1] for h in hits), (
        f"Expected 2 zero-gap col_stretch violations, got {hits}"
    )

    # 7. A sibling `.settings_page(...)` or `.section_stack(...)` inside a `.gap(0.0)` or
    #    `col_stretch(..., 0.0, ...)` closure must NOT cause the entire closure to be skipped.
    sample_mixed_structured_and_bad = """
fn mixed_zero_gap(v: &mut ViewBuilder<'_>) {
    v.container("outer", RawNodeDesc::container().column().gap(0.0), |col| {
        col.settings_page("ok_page", |page| {
            page.section("s1", "Valid", |sec| {
                sec.card("c1", |_| {});
            });
        });
        col.settings_card_group("bad_sibling", |g| {});
    });
    v.col_stretch("outer2", 0.0, |col| {
        col.section_stack("ok_stack", SectionDensity::Balanced, |stack| {
            stack.section("s1", "Valid", |_| {});
        });
        col.text("hdr", "Naked", font_size::BODY_STRONG, weight::SEMIBOLD, Token::TEXT_PRIMARY);
        col.settings_card("bad_card", |c| {});
    });
}
"""
    hits = scan_text("apps/showcase/src/pages/settings.rs", sample_mixed_structured_and_bad)
    assert len(hits) == 2, f"Expected 2 violations despite sibling structured containers, got {hits}"

    # 8. An outer `.gap(0.0)` / `col_stretch(..., 0.0, ...)` wrapper that ONLY delegates to
    #    `.settings_page*(...)` or `.section_stack(...)` must pass with 0 violations.
    sample_wrapper_only_structured = """
fn good_wrapper(v: &mut ViewBuilder<'_>) {
    v.container("shell", RawNodeDesc::container().column().gap(0.0), |col| {
        col.settings_page_with_width("p1", 1000.0, |page| {
            page.custom_block("b1", |b| {
                b.text("h", "Inside", font_size::BODY_STRONG, weight::SEMIBOLD, Token::TEXT_PRIMARY);
                b.settings_card("c", |_| {});
            });
        });
    });
    v.col_stretch("shell2", 0.0, |col| {
        col.section_stack("st1", SectionDensity::Spacious, |stack| {
            stack.section("s1", "Title", |sec| {
                sec.custom_item("i1", |ui| {
                    ui.text("h", "Inside", font_size::BODY_STRONG, weight::SEMIBOLD, Token::TEXT_PRIMARY);
                    ui.settings_card("c", |_| {});
                });
            });
        });
    });
}
"""
    hits = scan_text("crates/unbound-settings/src/view.rs", sample_wrapper_only_structured)
    assert len(hits) == 0, f"Expected 0 violations for structured-only wrappers, got {hits}"

    print("check_section_spacing_hygiene self-tests: OK (8/8 passed).")
    return 0


def main(argv: list[str]) -> int:
    if "--self-test" in argv:
        return run_self_tests()

    total = 0
    checked_files = 0
    for base in SCAN_DIRS:
        if not base.exists():
            continue
        for rs_file in sorted(base.rglob("*.rs")):
            checked_files += 1
            hits = scan_file(rs_file)
            for line_no, reason, snippet in hits:
                rel = rs_file.relative_to(ROOT).as_posix()
                print(
                    f"ERROR: section spacing hygiene violation at {rel}:{line_no}: {reason}\n"
                    f"       {snippet}\n"
                    f"       Use `SettingsPage` / `SectionStack` + `SectionDensity` (ADR-0079 Phase 7),\n"
                    f"       or annotate an audited exception with `// section-spacing-hygiene-ok`."
                )
                total += 1

    if total > 0:
        print(f"\ncheck_section_spacing_hygiene failed with {total} violation(s).")
        return 1

    print(
        f"check_section_spacing_hygiene: OK "
        f"({checked_files} Rust source files checked, 0 violations)."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
