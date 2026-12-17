#!/usr/bin/env python3
"""Zero-exemption static visual hygiene gate for `apps/showcase/src/` (#2077 / ADR-0124 / ADR-0127).

Enforces five hard anti-regression rules across `apps/showcase/src/` with zero legacy
exemptions:
1. `deprecated-badge-or-rainbow`: forbids calls/references to removed `widgets::badge*`,
   `measure_badge`, `category_accent`, and `origin_badge_colors*` helpers.
2. `non-standard-rect-radius`: forbids `canvas.rect` / `canvas.rect_faded` literal corner
   radii outside `{0.0, 2.0, 4.0, 8.0}` (allowing `3.0` for standard 6px scrollbar tracks,
   thumbs, and status dots).
3. `micro-text-size`: forbids `canvas.text*` literal font sizes strictly below `12.0`.
4. `primary-scrollbar-thumb`: forbids painting scrollbar thumbs with `palette.primary` /
   `pal.primary` / `Token::PRIMARY`.
5. `pill-filter-outside-demo`: forbids any `ButtonDesc::pill_filter` usage across all
   showcase files (physically removed, zero demo-stage exemption).

Exclusion policy (structural only, zero legacy debt table):
- `#[cfg(test)]` blocks, comments, and string literals (including Rust raw strings).
- Reference parity tooling files: `parity.rs`, `parity_fixtures.rs`, `png_diff.rs`.
- Explicit control showcase stage match arms (`Badge`/`InfoBadge`/`Chip`/`Shield` self-demo
  stages in `status_media_and_scrolling.rs` and `basic_input.rs`) for demo-only constructs.
"""

from __future__ import annotations

from dataclasses import dataclass
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SCAN_DIR = ROOT / "apps" / "showcase" / "src"

EXCLUDED_FILES: frozenset[str] = frozenset(
    {
        "apps/showcase/src/parity.rs",
        "apps/showcase/src/parity_fixtures.rs",
        "apps/showcase/src/png_diff.rs",
    }
)

# Files that host self-demonstrating control stages for Badge/InfoBadge/Chip/Shield.
CONTROL_STAGE_WHITELIST_FILES: frozenset[str] = frozenset(
    {
        "apps/showcase/src/pages/components/status_media_and_scrolling.rs",
        "apps/showcase/src/pages/components/basic_input.rs",
    }
)

CONTROL_STAGE_ARM_RE = re.compile(
    r"\bWidgetCatalogId::(?:InfoBadge|Chip|Shield|Badge)\s*=>\s*\{"
)

ALLOWED_RECT_RADII: frozenset[float] = frozenset({0.0, 2.0, 3.0, 4.0, 8.0})
MIN_TEXT_SIZE: float = 12.0

CFG_TEST_RE = re.compile(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]")

# Rule 1: removed badge amplifier & 4-color rainbow helpers (does not match `unbound_widgets::badge`).
DEPRECATED_BADGE_OR_RAINBOW_RE = re.compile(
    r"(?:(?<![A-Za-z0-9_])widgets::badge(?:_[A-Za-z0-9_]+)?\b"
    r"|\bmeasure_badge\b"
    r"|\bcategory_accent\b"
    r"|\borigin_badge_colors(?:_[A-Za-z0-9_]+)?\b)"
)

# Rule 2 & 3 call-site heads (require `canvas` receiver so `scene.rect(...)` is not misparsed).
CANVAS_RECT_CALL_RE = re.compile(r"\bcanvas\s*\.\s*(?:rect|rect_faded)\s*\(")
CANVAS_TEXT_CALL_RE = re.compile(
    r"\bcanvas\s*\.\s*(?:text|text_wrapped|text_elided|text_wrapped_clamped)\s*\("
)
FLOAT_LITERAL_RE = re.compile(r"^(\d+(?:\.\d+)?)(?:_?f32)?$")

# Rule 4: scrollbar thumb using primary accent color.
PRIMARY_COLOR_RE = re.compile(
    r"\b(?:(?:palette|pal)\s*\.\s*primary\b|Token::PRIMARY\b)"
)
SCROLLBAR_THUMB_HINT_RE = re.compile(
    r"\b(?:thumb|thumb_y|thumb_h|thumb_rect|thumb_fill|thumb_color|scrollbar|scroll_bar)\b",
    re.IGNORECASE,
)

# Rule 5: removed ButtonDesc::pill_filter (zero exemption, including demo stages).
PILL_FILTER_RE = re.compile(r"\bButtonDesc::pill_filter\b")


@dataclass(frozen=True)
class Violation:
    line_no: int
    rule_id: str
    reason: str
    snippet: str


def strip_rust_comments_and_strings(text: str) -> str:
    """Strip comments, string literals, raw strings, and char literals while preserving newlines."""
    out: list[str] = []
    i = 0
    n = len(text)
    block_depth = 0

    while i < n:
        ch = text[i]
        nxt = text[i + 1] if i + 1 < n else ""

        if block_depth > 0:
            if ch == "/" and nxt == "*":
                block_depth += 1
                out.append("  ")
                i += 2
            elif ch == "*" and nxt == "/":
                block_depth -= 1
                out.append("  ")
                i += 2
            else:
                out.append("\n" if ch == "\n" else " ")
                i += 1
            continue

        # Line comment `// ...`
        if ch == "/" and nxt == "/":
            while i < n and text[i] != "\n":
                out.append(" ")
                i += 1
            continue

        # Nested block comment `/* ... */`
        if ch == "/" and nxt == "*":
            block_depth = 1
            out.append("  ")
            i += 2
            continue

        # Raw string literal: r"...", r#"..."#, br#"..."#
        if ch == "r" and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            j = i + 1
            while j < n and text[j] == "#":
                j += 1
            if j < n and text[j] == '"':
                hashes = j - (i + 1)
                closing = '"' + ("#" * hashes)
                out.append(" " * (j - i + 1))
                i = j + 1
                while i < n:
                    if text.startswith(closing, i):
                        out.append(" " * len(closing))
                        i += len(closing)
                        break
                    out.append("\n" if text[i] == "\n" else " ")
                    i += 1
                continue

        # Standard string literal `"..."`
        if ch == '"':
            out.append(" ")
            i += 1
            while i < n:
                c = text[i]
                if c == "\\" and i + 1 < n:
                    out.append("\n" if text[i + 1] == "\n" else "  ")
                    i += 2
                elif c == '"':
                    out.append(" ")
                    i += 1
                    break
                else:
                    out.append("\n" if c == "\n" else " ")
                    i += 1
            continue

        # Char literal `'a'` or `'\n'` (avoid eating Rust lifetimes like `'a`)
        if ch == "'":
            if i + 2 < n and text[i + 1] == "\\":
                k = i + 2
                while k < n and k < i + 8 and text[k] != "'" and text[k] != "\n":
                    k += 1
                if k < n and text[k] == "'":
                    out.append(" " * (k - i + 1))
                    i = k + 1
                    continue
            elif i + 2 < n and text[i + 2] == "'" and text[i + 1] != "\n":
                out.append("   ")
                i += 3
                continue

        out.append(ch)
        i += 1

    return "".join(out)


def mask_cfg_test_blocks(clean_text: str) -> str:
    """Replace lines inside `#[cfg(test)]` items/modules with blank lines (preserving line numbers)."""
    lines = clean_text.splitlines()
    out: list[str] = []
    pending_cfg_test = False
    brace_depth: int | None = None

    for line in lines:
        stripped = line.strip()
        if brace_depth is not None:
            brace_depth += line.count("{") - line.count("}")
            if brace_depth <= 0:
                brace_depth = None
            out.append("")
            continue

        if pending_cfg_test:
            if not stripped or stripped.startswith("#["):
                out.append("")
                continue
            if "{" in line:
                net = line.count("{") - line.count("}")
                pending_cfg_test = False
                if net > 0:
                    brace_depth = net
                out.append("")
                continue
            if ";" in line:
                pending_cfg_test = False
                out.append("")
                continue
            out.append("")
            continue

        m = CFG_TEST_RE.search(line)
        if m:
            remainder = line[m.end() :]
            if "{" in remainder:
                net = remainder.count("{") - remainder.count("}")
                if net > 0:
                    brace_depth = net
            elif ";" in remainder:
                pass
            else:
                pending_cfg_test = True
            out.append("")
            continue

        out.append(line)

    return "\n".join(out)


def find_control_stage_ranges(rel_posix: str, code_text: str) -> list[tuple[int, int]]:
    """Return 1-based inclusive line ranges for self-demonstrating control stages."""
    if rel_posix not in CONTROL_STAGE_WHITELIST_FILES:
        return []

    ranges: list[tuple[int, int]] = []
    n = len(code_text)
    for m in CONTROL_STAGE_ARM_RE.finditer(code_text):
        start_line = code_text.count("\n", 0, m.start()) + 1
        depth = 1
        i = m.end()
        while i < n and depth > 0:
            if code_text[i] == "{":
                depth += 1
            elif code_text[i] == "}":
                depth -= 1
            i += 1
        end_line = code_text.count("\n", 0, i) + 1
        ranges.append((start_line, end_line))
    return ranges


def in_ranges(line_no: int, ranges: list[tuple[int, int]]) -> bool:
    return any(start <= line_no <= end for start, end in ranges)


def split_call_args(text: str, open_paren_pos: int) -> tuple[list[str], int]:
    """Split top-level call arguments starting from `open_paren_pos` (`(`)."""
    depth = 0
    args: list[str] = []
    cur: list[str] = []
    i = open_paren_pos + 1
    n = len(text)
    while i < n:
        ch = text[i]
        if ch in "([{":
            depth += 1
            cur.append(ch)
        elif ch in ")]}":
            if depth == 0 and ch == ")":
                arg = "".join(cur).strip()
                if arg or args:
                    args.append(arg)
                return args, i
            depth -= 1
            cur.append(ch)
        elif ch == "," and depth == 0:
            args.append("".join(cur).strip())
            cur = []
        else:
            cur.append(ch)
        i += 1
    return args, n


def scan_text(rel_posix: str, text: str) -> list[Violation]:
    if rel_posix in EXCLUDED_FILES:
        return []

    raw_lines = text.splitlines()
    clean_text = strip_rust_comments_and_strings(text)
    code_text = mask_cfg_test_blocks(clean_text)
    code_lines = code_text.splitlines()
    stage_ranges = find_control_stage_ranges(rel_posix, code_text)

    violations: list[Violation] = []

    # Line-level rules: Rule 1, Rule 4 (assignment form), Rule 5.
    for idx, code_line in enumerate(code_lines):
        line_no = idx + 1
        if not code_line.strip():
            continue
        snippet = raw_lines[idx].strip() if idx < len(raw_lines) else ""

        # Rule 1: forbidden deprecated badge amplifier and rainbow rotation helpers.
        if DEPRECATED_BADGE_OR_RAINBOW_RE.search(code_line):
            violations.append(
                Violation(
                    line_no,
                    "deprecated-badge-or-rainbow",
                    "forbidden deprecated `widgets::badge*` / `measure_badge` or rainbow helper (`category_accent` / `origin_badge_colors*`)",
                    snippet,
                )
            )

        # Rule 5: forbidden `ButtonDesc::pill_filter` globally (physically removed, zero demo-stage exemption).
        if PILL_FILTER_RE.search(code_line):
            violations.append(
                Violation(
                    line_no,
                    "pill-filter-outside-demo",
                    "forbidden removed `ButtonDesc::pill_filter` (use `Segmented` or `ButtonDesc::list_item`)",
                    snippet,
                )
            )

    # Call-level Rule 2 & Rule 4 (canvas.rect / canvas.rect_faded).
    for m in CANVAS_RECT_CALL_RE.finditer(code_text):
        args, end_pos = split_call_args(code_text, m.end() - 1)
        line_no = code_text.count("\n", 0, m.start()) + 1
        snippet = raw_lines[line_no - 1].strip() if line_no - 1 < len(raw_lines) else ""

        if len(args) >= 2:
            r_arg = args[1]
            fm = FLOAT_LITERAL_RE.match(r_arg)
            if fm:
                val = float(fm.group(1))
                if val not in ALLOWED_RECT_RADII:
                    violations.append(
                        Violation(
                            line_no,
                            "non-standard-rect-radius",
                            f"non-standard `canvas.rect` radius `{val}` (allowed: 0.0, 2.0, 3.0, 4.0, 8.0)",
                            snippet,
                        )
                    )

        # Rule 4: scrollbar thumb painted with primary accent color.
        if len(args) >= 3:
            rect_expr = args[0]
            fill_expr = args[2]
            if PRIMARY_COLOR_RE.search(fill_expr) and SCROLLBAR_THUMB_HINT_RE.search(rect_expr):
                    violations.append(
                        Violation(
                            line_no,
                            "primary-scrollbar-thumb",
                            "scrollbar thumb must use neutral `Token::SCROLLBAR_THUMB` / `palette.text_muted`, not `palette.primary`",
                            snippet,
                        )
                    )

    # Rule 4 (variable form): `let thumb_fill = ... palette.primary ...`
    for idx, code_line in enumerate(code_lines):
        if not code_line.strip():
            continue
        if PRIMARY_COLOR_RE.search(code_line):
            ctx_start = max(0, idx - 4)
            ctx_end = min(len(code_lines), idx + 2)
            nearby = "\n".join(code_lines[ctx_start:ctx_end])
            if re.search(r"\bthumb_(?:fill|color|bg)\b", nearby):
                line_no = idx + 1
                if not any(
                    v.line_no == line_no and v.rule_id == "primary-scrollbar-thumb"
                    for v in violations
                ):
                    snippet = raw_lines[idx].strip() if idx < len(raw_lines) else ""
                    violations.append(
                        Violation(
                            line_no,
                            "primary-scrollbar-thumb",
                            "scrollbar thumb color variable must not use `palette.primary`",
                            snippet,
                        )
                    )

    # Call-level Rule 3: `canvas.text*` font size < 12.0.
    for m in CANVAS_TEXT_CALL_RE.finditer(code_text):
        args, _ = split_call_args(code_text, m.end() - 1)
        if len(args) >= 3:
            s_arg = args[2]
            fm = FLOAT_LITERAL_RE.match(s_arg)
            if fm:
                val = float(fm.group(1))
                if val < MIN_TEXT_SIZE:
                    line_no = code_text.count("\n", 0, m.start()) + 1
                    snippet = raw_lines[line_no - 1].strip() if line_no - 1 < len(raw_lines) else ""
                    violations.append(
                        Violation(
                            line_no,
                            "micro-text-size",
                            f"`canvas.text*` font size `{val}` is below the 12.0px minimum floor",
                            snippet,
                        )
                    )

    violations.sort(key=lambda v: (v.line_no, v.rule_id))
    return violations


def scan_file(path: pathlib.Path) -> list[Violation]:
    rel_posix = path.relative_to(ROOT).as_posix()
    text = path.read_text(encoding="utf-8", errors="ignore")
    return scan_text(rel_posix, text)


def run_self_tests() -> int:
    # 1. Rule 1 positive & negative: deprecated `widgets::badge*` / `measure_badge` / rainbow helpers.
    sample_r1_bad = """
fn draw(canvas: &mut Canvas) {
    widgets::badge(canvas, rect, "v1", palette.primary_soft, palette.primary);
    let _w = measure_badge(canvas, "Tag");
    let _c = category_accent(palette, 2);
    let _o = origin_badge_colors(palette, origin);
    let _o2 = origin_badge_colors_soft(palette, origin);
}
"""
    hits = scan_text("apps/showcase/src/pages/home.rs", sample_r1_bad)
    assert len(hits) == 5 and all(h.rule_id == "deprecated-badge-or-rainbow" for h in hits), (
        f"Rule 1 bad sample failed: {hits}"
    )

    sample_r1_good = """
use unbound_widgets::badge::{BadgeDesc, ChipDesc, emit_chip};
// widgets::badge and category_accent are removed
fn draw() {
    let _s = "widgets::badge(canvas, rect)";
    let _ = BadgeDesc::subtle_rect(rect, "Live");
}
"""
    hits = scan_text("apps/showcase/src/pages/home.rs", sample_r1_good)
    assert len(hits) == 0, f"Rule 1 good sample failed: {hits}"

    # 2. Rule 2 positive & negative: `canvas.rect` non-standard radius (single-line & multi-line).
    sample_r2_bad = """
fn draw(ctx: &mut DemoCtx) {
    ctx.canvas.rect(card, 6.0, palette.card_bg, palette.card_border, 1.0, 0.0);
    ctx.canvas.rect(
        panel,
        12.0,
        palette.card_bg,
        palette.card_border,
        1.0,
        0.0,
    );
    ctx.canvas.rect_faded(row, 10.0, palette.primary, 0.1);
}
"""
    hits = scan_text("apps/showcase/src/pages/design.rs", sample_r2_bad)
    assert len(hits) == 3 and all(h.rule_id == "non-standard-rect-radius" for h in hits), (
        f"Rule 2 bad sample failed: {hits}"
    )

    sample_r2_good = """
fn draw(ctx: &mut DemoCtx) {
    ctx.canvas.rect(line, 0.0, palette.border, 0, 0.0, 0.0);
    ctx.canvas.rect(ind, 2.0, palette.primary, 0, 0.0, 0.0);
    ctx.canvas.rect(track, 3.0, palette.control_track, 0, 0.0, 0.0);
    ctx.canvas.rect(btn, 4.0, palette.surface, palette.border, 1.0, 0.0);
    ctx.canvas.rect(card, 8.0, palette.card_bg, palette.card_border, 1.0, 0.0);
    let _doc = r#"ctx.canvas.rect(chip, 10.0, 0, 0, 0.0, 0.0);"#;
    scene.rect(40.0, 410.0, 360.0, 150.0, 16.0, 0);
}
"""
    hits = scan_text("apps/showcase/src/pages/design.rs", sample_r2_good)
    assert len(hits) == 0, f"Rule 2 good sample failed: {hits}"

    # 3. Rule 3 positive & negative: `canvas.text*` font size < 12.0.
    sample_r3_bad = """
fn draw(ctx: &mut DemoCtx) {
    ctx.canvas.text("tiny", rect, 11.5, palette.text, AlignX::Start, AlignY::Center);
    ctx.canvas.text_wrapped("micro", rect, 10.0, palette.text_muted);
    ctx.canvas.text_elided("small", rect, 9.0, palette.text, AlignX::Start, AlignY::Center);
    ctx.canvas.text_wrapped_clamped("clamped", rect, 11.0, palette.text, 2);
}
"""
    hits = scan_text("apps/showcase/src/pages/i18n.rs", sample_r3_bad)
    assert len(hits) == 4 and all(h.rule_id == "micro-text-size" for h in hits), (
        f"Rule 3 bad sample failed: {hits}"
    )

    sample_r3_good = """
fn draw(ctx: &mut DemoCtx) {
    ctx.canvas.text("caption", rect, 12.0, palette.text_muted, AlignX::Start, AlignY::Center);
    ctx.canvas.text_wrapped("body", rect, 14.0, palette.text);
    ctx.canvas.text_elided("title", rect, 16.0, palette.text, AlignX::Start, AlignY::Center);
    ctx.canvas.text_wrapped_clamped("summary", rect, 12.5, palette.text, 3);
}
"""
    hits = scan_text("apps/showcase/src/pages/i18n.rs", sample_r3_good)
    assert len(hits) == 0, f"Rule 3 good sample failed: {hits}"

    # 4. Rule 4 positive & negative: scrollbar thumb using `palette.primary`.
    sample_r4_bad = """
fn draw_scroll(ctx: &mut DemoCtx) {
    ctx.canvas.rect(track, 3.0, palette.control_track, 0, 0.0, 0.0);
    let thumb_y = track.origin.y + 10.0;
    ctx.canvas.rect(
        Rect::new(track.origin.x, thumb_y, 6.0, thumb_h),
        3.0,
        palette.primary,
        0,
        0.0,
        0.0,
    );
    let thumb_fill = if pressed { palette.primary } else { palette.text_muted };
}
"""
    hits = scan_text("apps/showcase/src/pages/collections.rs", sample_r4_bad)
    assert len(hits) == 2 and all(h.rule_id == "primary-scrollbar-thumb" for h in hits), (
        f"Rule 4 bad sample failed: {hits}"
    )

    sample_r4_good = """
fn draw_scroll(ctx: &mut DemoCtx) {
    ctx.canvas.rect(track, 3.0, palette.control_track, 0, 0.0, 0.0);
    let thumb_y = track.origin.y + 10.0;
    ctx.canvas.rect(
        Rect::new(track.origin.x, thumb_y, 6.0, thumb_h),
        3.0,
        unbound_theme::Token::SCROLLBAR_THUMB.raw(),
        0,
        0.0,
        0.0,
    );
    ctx.canvas.rect(indicator, 2.0, palette.primary, 0, 0.0, 0.0);
}
"""
    hits = scan_text("apps/showcase/src/pages/collections.rs", sample_r4_good)
    assert len(hits) == 0, f"Rule 4 good sample failed: {hits}"

    # 5. Rule 5 zero-exemption: `ButtonDesc::pill_filter` is blocked everywhere including demo stages.
    sample_r5_bad = """
fn draw_filters() {
    let _b = ButtonDesc::pill_filter("All", true);
}
"""
    hits = scan_text("apps/showcase/src/pages/components/mod.rs", sample_r5_bad)
    assert len(hits) == 1 and hits[0].rule_id == "pill-filter-outside-demo", (
        f"Rule 5 bad sample failed: {hits}"
    )

    sample_r5_stage_bad = """
fn draw_stage(id: WidgetCatalogId) {
    match id {
        WidgetCatalogId::Chip => {
            let _demo = ButtonDesc::pill_filter("Demo", true);
        }
        _ => {}
    }
}
"""
    hits = scan_text("apps/showcase/src/pages/components/basic_input.rs", sample_r5_stage_bad)
    assert len(hits) == 1 and hits[0].rule_id == "pill-filter-outside-demo", (
        f"Rule 5 demo stage must also block removed pill_filter: {hits}"
    )

    # 6. Structural exclusions: `#[cfg(test)]` and parity files.
    sample_test_block = """
#[cfg(test)]
mod tests {
    fn allow_legacy_in_tests() {
        widgets::badge(canvas, rect, "test");
        ctx.canvas.rect(r, 14.0, palette.primary, 0, 0.0, 0.0);
        ctx.canvas.text("x", r, 9.0, palette.text, AlignX::Start, AlignY::Center);
    }
}
"""
    assert len(scan_text("apps/showcase/src/pages/home.rs", sample_test_block)) == 0
    assert len(scan_text("apps/showcase/src/parity.rs", sample_r2_bad)) == 0
    assert len(scan_text("apps/showcase/src/parity_fixtures.rs", sample_r3_bad)) == 0
    assert len(scan_text("apps/showcase/src/png_diff.rs", sample_r1_bad)) == 0

    print("check_showcase_visual_hygiene self-tests: OK (6/6 suites, all 5 rules covered).")
    return 0


def main() -> int:
    if "--self-test" in sys.argv[1:]:
        return run_self_tests()

    if not SCAN_DIR.is_dir():
        print(
            f"ERROR: showcase visual hygiene scan dir is missing: {SCAN_DIR}",
            file=sys.stderr,
        )
        return 1

    missing_registered = sorted(
        rel
        for rel in (*EXCLUDED_FILES, *CONTROL_STAGE_WHITELIST_FILES)
        if not (ROOT / rel).is_file()
    )
    if missing_registered:
        for rel in missing_registered:
            print(
                f"ERROR: registered showcase visual hygiene file is missing: {rel}",
                file=sys.stderr,
            )
        return 1

    total_errors = 0
    checked_files = 0
    for rs_file in sorted(SCAN_DIR.rglob("*.rs")):
        checked_files += 1
        rel = rs_file.relative_to(ROOT).as_posix()
        for hit in scan_file(rs_file):
            print(
                f"ERROR: showcase visual hygiene violation [{hit.rule_id}] "
                f"at {rel}:{hit.line_no}: {hit.reason}\n"
                f"       {hit.snippet}"
            )
            total_errors += 1

    if total_errors > 0:
        print(f"\ncheck_showcase_visual_hygiene failed with {total_errors} violation(s).")
        return 1

    print(
        f"check_showcase_visual_hygiene: OK "
        f"({checked_files} Rust source files checked under apps/showcase/src, "
        f"0 exemptions, 0 violations)."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
