#!/usr/bin/env python3
"""Static anti-regression gate for unified overlay architecture hygiene (ADR-0126).

Guards `crates/` against regressions in converged runtime overlay widgets and
primitives:
1. Global guard across `crates/unbound-widgets/src/`, `crates/unbound-app/src/`,
   and `crates/unbound-ui/src/`:
   - Re-introduction of the removed legacy non-Portal Z-order constant
     `FLOATING_ACRYLIC_Z_BASE`.
2. Core converged runtime overlay modules (`CORE_OVERLAY_FILES`):
   - Handwritten `Token::OVERLAY_BG` (must render via `SurfaceChrome::overlay`);
   - Handwritten `Token::SURFACE_RAISED` (must render via `SurfaceChrome::overlay`
     or `Token::CONTROL_FILL` for inner controls);
   - Standalone `BackdropRequest::new(` or `BackdropRequest::acrylic(` bypassing
     `SurfaceChrome::overlay`.
3. Converged drawer module (`DRAWER_TOKEN_FILES`):
   - Handwritten `Token::OVERLAY_BG` or `Token::SURFACE_RAISED` (drawer panel
     surface must stay on `SurfaceChrome::overlay`).

Exemption policy:
- Test blocks (`#[cfg(test)]`) and comments/string literals are ignored.
- Audited exceptions may carry an inline `overlay-hygiene-ok` marker on the
  same line or the immediately preceding line.
"""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

GLOBAL_SCAN_DIRS = [
    ROOT / "crates" / "unbound-widgets" / "src",
    ROOT / "crates" / "unbound-app" / "src",
    ROOT / "crates" / "unbound-ui" / "src",
]

# Core runtime overlay widget & primitive modules converged to `SurfaceChrome::overlay`
# under ADR-0126 (#1733 / #1734 / #1735).
CORE_OVERLAY_FILES: tuple[str, ...] = (
    "crates/unbound-widgets/src/tooltip.rs",
    "crates/unbound-widgets/src/task_hud.rs",
    "crates/unbound-widgets/src/canvas_toolbar.rs",
    "crates/unbound-widgets/src/tab_actions_flyout.rs",
    "crates/unbound-widgets/src/workspace_spaces_flyout.rs",
    "crates/unbound-widgets/src/teaching_tip.rs",
    "crates/unbound-widgets/src/command_palette.rs",
    "crates/unbound-widgets/src/tour.rs",
    "crates/unbound-widgets/src/toast.rs",
    "crates/unbound-widgets/src/notice/render.rs",
    "crates/unbound-widgets/src/popover.rs",
    "crates/unbound-widgets/src/hover_card.rs",
    "crates/unbound-widgets/src/tab_hover_preview.rs",
    "crates/unbound-widgets/src/popconfirm.rs",
    "crates/unbound-widgets/src/scale_osd.rs",
    "crates/unbound-widgets/src/drag_hud.rs",
    "crates/unbound-widgets/src/docking_overlay.rs",
    "crates/unbound-app/src/floating_surface.rs",
    "crates/unbound-app/src/notice_host.rs",
)

# Drawer panel surface converged to `SurfaceChrome::overlay` (modal viewport scrim
# blur remains managed at modal/drawer backdrop layer).
DRAWER_TOKEN_FILES: tuple[str, ...] = (
    "crates/unbound-widgets/src/drawer.rs",
)

ESCAPE_MARKER = "overlay-hygiene-ok"

CFG_TEST_RE = re.compile(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]")
LEGACY_Z_BASE_RE = re.compile(r"\bFLOATING_ACRYLIC_Z_BASE\b")

CORE_OVERLAY_TOKEN_PATTERNS: tuple[tuple[re.Pattern[str], str], ...] = (
    (
        re.compile(r"\bToken::OVERLAY_BG\b"),
        "handwritten `Token::OVERLAY_BG` in converged overlay module (use `SurfaceChrome::overlay`)",
    ),
    (
        re.compile(r"\bToken::SURFACE_RAISED\b"),
        "handwritten `Token::SURFACE_RAISED` in converged overlay module (use `SurfaceChrome::overlay`)",
    ),
)

STANDALONE_BACKDROP_PATTERNS: tuple[tuple[re.Pattern[str], str], ...] = (
    (
        re.compile(r"\bBackdropRequest::(?:new|acrylic)\s*\("),
        "standalone `BackdropRequest::new/acrylic(...)` bypassing `SurfaceChrome::overlay`",
    ),
)


def has_escape_marker(lines: list[str], idx: int) -> bool:
    if ESCAPE_MARKER in lines[idx]:
        return True
    if idx > 0 and ESCAPE_MARKER in lines[idx - 1]:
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


def scan_text(rel_posix: str, text: str) -> list[tuple[int, str, str]]:
    lines = text.splitlines()
    violations: list[tuple[int, str, str]] = []

    is_core_overlay = rel_posix in CORE_OVERLAY_FILES
    is_drawer_token = rel_posix in DRAWER_TOKEN_FILES

    pending_cfg_test = False
    cfg_test_brace_depth: int | None = None
    block_comment_depth = 0

    for idx, line in enumerate(lines):
        stripped = line.strip()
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

        if not code_stripped:
            continue

        if has_escape_marker(lines, idx):
            continue

        # Rule 1 (global): Legacy non-Portal Z-order constant must never return.
        if LEGACY_Z_BASE_RE.search(code):
            violations.append(
                (
                    idx + 1,
                    "re-introduction of removed legacy `FLOATING_ACRYLIC_Z_BASE` (use `FloatingSurface` / `ZBand::WindowOverlay`)",
                    stripped,
                )
            )

        # Rule 2: Converged core runtime overlay widgets & primitives.
        if is_core_overlay or is_drawer_token:
            for pattern, reason in CORE_OVERLAY_TOKEN_PATTERNS:
                if pattern.search(code):
                    violations.append((idx + 1, reason, stripped))

        if is_core_overlay:
            for pattern, reason in STANDALONE_BACKDROP_PATTERNS:
                if pattern.search(code):
                    violations.append((idx + 1, reason, stripped))

    return violations


def scan_file(path: pathlib.Path) -> list[tuple[int, str, str]]:
    rel_posix = path.relative_to(ROOT).as_posix()
    text = path.read_text(encoding="utf-8", errors="ignore")
    return scan_text(rel_posix, text)


def run_self_tests() -> int:
    # 1. Legacy `FLOATING_ACRYLIC_Z_BASE` must be intercepted anywhere in crates/,
    #    including production code appearing after a mid-file `#[cfg(test)]` block.
    sample_legacy_z = """
#[cfg(test)]
mod tests {
    const IGNORED: i32 = FLOATING_ACRYLIC_Z_BASE;
}

pub const BAD_Z: i32 = FLOATING_ACRYLIC_Z_BASE + 1;
"""
    hits = scan_text("crates/unbound-app/src/some_module.rs", sample_legacy_z)
    assert len(hits) == 1 and "FLOATING_ACRYLIC_Z_BASE" in hits[0][1], (
        f"Expected 1 legacy Z violation, got {hits}"
    )

    # 2. Core runtime overlay modules must reject handwritten `Token::OVERLAY_BG`,
    #    `Token::SURFACE_RAISED`, and standalone `BackdropRequest::new/acrylic`.
    sample_bad_overlay = """
fn emit_bad_tooltip(rect: Rect, z: i32) {
    let _a = surface(rect, 8.0, Token::OVERLAY_BG, z);
    let _b = surface(rect, 8.0, Token::SURFACE_RAISED, z + 1);
    let _c = BackdropRequest::new(1, rect, 24.0);
    let _d = BackdropRequest::acrylic(1, rect, AcrylicPreset::Overlay);
}
"""
    hits = scan_text("crates/unbound-widgets/src/tooltip.rs", sample_bad_overlay)
    assert len(hits) == 4, f"Expected 4 core overlay violations, got {hits}"
    reasons = [h[1] for h in hits]
    assert any("Token::OVERLAY_BG" in r for r in reasons)
    assert any("Token::SURFACE_RAISED" in r for r in reasons)
    assert sum("BackdropRequest" in r for r in reasons) == 2

    # 3. Compliant `SurfaceChrome::overlay`, comments, `#[cfg(test)]`, and explicit
    #    `overlay-hygiene-ok` escape hatches must pass with 0 violations.
    sample_good_overlay = """
// SurfaceChrome::overlay replaces Token::OVERLAY_BG and standalone BackdropRequest::new(...)
fn emit_good_tooltip(rect: Rect, z: i32) {
    let _chrome = SurfaceChrome::overlay(rect, z);
    let _exempt = Token::OVERLAY_BG; // overlay-hygiene-ok
}

#[cfg(test)]
mod tests {
    fn verify_no_legacy_token() {
        let _ = Token::OVERLAY_BG;
        let _ = Token::SURFACE_RAISED;
        let _ = BackdropRequest::new(1, Rect::ZERO, 12.0);
    }
}
"""
    hits = scan_text("crates/unbound-widgets/src/tooltip.rs", sample_good_overlay)
    assert len(hits) == 0, f"Expected 0 violations on compliant sample, got {hits}"

    # 4. Non-overlay modules legitimately using `Token::SURFACE_RAISED` must not false-positive.
    sample_non_overlay = """
fn emit_card_header(rect: Rect, z: i32) {
    let _ = surface(rect, 4.0, Token::SURFACE_RAISED, z);
}
"""
    hits = scan_text("crates/unbound-widgets/src/containers.rs", sample_non_overlay)
    assert len(hits) == 0, f"Expected 0 violations on non-overlay module, got {hits}"

    # 5. Drawer module must reject `Token::SURFACE_RAISED` / `Token::OVERLAY_BG` regressions
    #    while permitting its modal viewport scrim `BackdropRequest`.
    sample_drawer = """
fn emit_drawer_bad(rect: Rect, z: i32) {
    let _ = surface(rect, 0.0, Token::SURFACE_RAISED, z);
    let _scrim = BackdropRequest::new(1, rect, 8.0);
}
"""
    hits = scan_text("crates/unbound-widgets/src/drawer.rs", sample_drawer)
    assert len(hits) == 1 and "Token::SURFACE_RAISED" in hits[0][1], (
        f"Expected 1 drawer token violation, got {hits}"
    )

    print("check_overlay_hygiene self-tests: OK (5/5 passed).")
    return 0


def main() -> int:
    if "--self-test" in sys.argv[1:]:
        return run_self_tests()

    # Verify every registered core overlay path still exists to prevent silent drift.
    missing_targets = [
        rel for rel in (*CORE_OVERLAY_FILES, *DRAWER_TOKEN_FILES) if not (ROOT / rel).is_file()
    ]
    if missing_targets:
        for rel in missing_targets:
            print(
                f"ERROR: registered overlay hygiene target is missing: {rel}",
                file=sys.stderr,
            )
        return 1

    total = 0
    checked_files = 0
    for base in GLOBAL_SCAN_DIRS:
        if not base.exists():
            continue
        for rs_file in sorted(base.rglob("*.rs")):
            checked_files += 1
            hits = scan_file(rs_file)
            for line_no, reason, snippet in hits:
                rel = rs_file.relative_to(ROOT).as_posix()
                print(
                    f"ERROR: overlay hygiene gate violation at {rel}:{line_no}: {reason}\n"
                    f"       {snippet}\n"
                    f"       Use `SurfaceChrome::overlay` / `FloatingSurface` / `ZBand` (ADR-0126),\n"
                    f"       or annotate an audited exception with `// overlay-hygiene-ok`."
                )
                total += 1

    if total > 0:
        print(f"\ncheck_overlay_hygiene failed with {total} violation(s).")
        return 1

    print(
        f"check_overlay_hygiene: OK "
        f"({checked_files} Rust source files checked, "
        f"{len(CORE_OVERLAY_FILES) + len(DRAWER_TOKEN_FILES)} core overlay targets guarded, "
        f"0 violations)."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
