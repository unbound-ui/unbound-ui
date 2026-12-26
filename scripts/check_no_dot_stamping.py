#!/usr/bin/env python3
"""Static gate banning dot-stamping and polyline-arc approximation in widgets/app.

Widgets and app templates must emit analytic GPU primitives (`primitive::arc_stroke`,
`primitive::quad_bezier_stroke`, `primitive::cubic_bezier_stroke`,
`primitive::polyline_stroke`, `primitive::dashed_line_stroke`, or single-segment
`primitive::curve_stroke`) instead of stamping `surface(...)` dots or chaining
`curve_stroke(...)` straight chords inside trigonometric/parametric loops.
"""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SCAN_DIRS = [
    ROOT / "crates" / "unbound-widgets" / "src",
    ROOT / "crates" / "unbound-app" / "src",
]

LOOP_RE = re.compile(r"\bfor\b.*\bin\b.*0\.\.")
CURVE_MATH_MARKERS = (
    ".cos()",
    ".sin()",
    "sin_cos",
    ".sample(",
    "segment_rect",
    "step as f32",
    "bezier",
    "CURVE_DOTS",
    "RING_SEGMENTS",
)
ESCAPE_MARKER = "dot-stamp-ok"
AUDITED_LOOP_EXEMPTIONS: dict[str, tuple[str, ...]] = {
    # 径向直线刻度而非圆弧折线逼近
    "crates/unbound-widgets/src/radial_gauge.rs": ("for index in 0..INNER_TICKS",),
}


def extract_loop_body(lines: list[str], start_idx: int) -> str:
    body_lines: list[str] = []
    depth = 0
    seen_open = False
    for line in lines[start_idx : min(len(lines), start_idx + 40)]:
        body_lines.append(line)
        opens = line.count("{")
        closes = line.count("}")
        if opens > 0:
            seen_open = True
        depth += opens - closes
        if seen_open and depth <= 0:
            break
    return "\n".join(body_lines)


def scan_file(path: pathlib.Path) -> list[tuple[int, str]]:
    rel_posix = path.relative_to(ROOT).as_posix()
    audited_snippets = AUDITED_LOOP_EXEMPTIONS.get(rel_posix, ())
    text = path.read_text(encoding="utf-8", errors="ignore")
    lines = text.splitlines()
    violations: list[tuple[int, str]] = []
    in_tests = False
    for idx, line in enumerate(lines):
        stripped = line.strip()
        if stripped.startswith("#[cfg(test)]"):
            in_tests = True
        if in_tests:
            continue
        if not LOOP_RE.search(line):
            continue
        if any(snippet in stripped for snippet in audited_snippets):
            continue
        body = extract_loop_body(lines, idx)
        if ESCAPE_MARKER in body:
            continue
        if "surface(" not in body and "curve_stroke(" not in body:
            continue
        if any(marker in body for marker in CURVE_MATH_MARKERS):
            violations.append((idx + 1, stripped))
    return violations


def main() -> int:
    total = 0
    for base in SCAN_DIRS:
        if not base.exists():
            continue
        for rs_file in sorted(base.rglob("*.rs")):
            hits = scan_file(rs_file)
            for line_no, snippet in hits:
                rel = rs_file.relative_to(ROOT)
                print(
                    f"ERROR: dot-stamping anti-pattern detected at {rel}:{line_no}: {snippet}\n"
                    f"       Use primitive::arc_stroke / curve_stroke / quad_bezier_stroke / "
                    f"cubic_bezier_stroke / polyline_stroke / dashed_line_stroke instead."
                )
                total += 1
    if total > 0:
        print(f"\ncheck_no_dot_stamping failed with {total} violation(s).")
        return 1
    print("check_no_dot_stamping: OK (0 dot-stamping violations).")
    return 0


if __name__ == "__main__":
    sys.exit(main())
