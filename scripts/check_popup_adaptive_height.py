#!/usr/bin/env python3
"""Static anti-regression gate for adaptive popup & modal height (ADR-0106).

Guards `crates/unbound-widgets/src/` and `crates/unbound-app/src/` against:
1. Unregistered `*MAX_*HEIGHT*` constants (empirical pixel height caps on popups,
   dropdowns, menus, flyouts, or dialogs, including infixed names like
   `MAX_POPUP_HEIGHT` or `MAX_DIALOG_HEIGHT`);
2. Public re-export or re-introduction of legacy non-adaptive positioning
   primitives (`place_anchored_popup` / `place_anchored_popup_detailed`);
3. Re-introduction of bare popup height-cap escape hatches (`with_max_popup_height`,
   public `max_popup_height` fields, or `DEFAULT_ALERT_DIALOG_MAX_HEIGHT`).

Exemption policy:
- Known non-popup constants are explicitly whitelisted in `ALLOWED_MAX_HEIGHT_CONSTS`
  with a short rationale.
- Audited intrinsic-geometry exceptions may carry an inline `popup-height-cap-ok`
  marker on the same line or the immediately preceding line.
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

ESCAPE_MARKER = "popup-height-cap-ok"

# Explicitly audited non-popup `*MAX_*HEIGHT*` constants: (repo-relative path, const name)
ALLOWED_MAX_HEIGHT_CONSTS: dict[tuple[str, str], str] = {
    (
        "crates/unbound-widgets/src/badge.rs",
        "BADGE_MAX_HEIGHT",
    ): "Inline status badge indicator height cap (16dp), not a popup or modal.",
    (
        "crates/unbound-widgets/src/task_hud.rs",
        "MAX_EXPANDED_HEIGHT",
    ): "Corner TaskHud expanded card height budget (324dp), managed by TaskHudPlacement.",
    (
        "crates/unbound-widgets/src/toast.rs",
        "TOAST_COLLAPSED_MAX_HEIGHT",
    ): "Toast collapsed content-measured height cap (168dp, 4 body lines); expansion is viewport-derived.",
    (
        "crates/unbound-widgets/src/toast.rs",
        "TOAST_EXPANDED_MAX_HEIGHT",
    ): "Toast expanded height cap (280dp) further clamped to 40% of viewport height.",
}

MAX_HEIGHT_CONST_RE = re.compile(
    r"\b(?:pub(?:\([^)]*\))?\s+)?const\s+([A-Z0-9_]*MAX_(?:[A-Z0-9_]*_)?HEIGHT[A-Z0-9_]*)\b"
)
PUB_ANCHORED_FN_RE = re.compile(
    r"\bpub\s+(?:async\s+|unsafe\s+|const\s+)?fn\s+(place_anchored_popup(?:_detailed)?)\b"
)
PUB_USE_START_RE = re.compile(r"^\s*pub\s+use\b")
ANCHORED_IDENT_RE = re.compile(r"\b(place_anchored_popup(?:_detailed)?)\b")
CFG_TEST_RE = re.compile(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]")
BARE_CAP_PATTERNS: tuple[tuple[re.Pattern[str], str], ...] = (
    (
        re.compile(r"\bpub\s+fn\s+(?:with_)?max_popup_height\b"),
        "bare popup max-height setter backdoor (`[with_]max_popup_height`)",
    ),
    (
        re.compile(r"\bpub\s+max_popup_height\s*:"),
        "public `max_popup_height` field backdoor",
    ),
    (
        re.compile(r"\.with_max_popup_height\s*\("),
        "call to removed `.with_max_popup_height(...)` backdoor",
    ),
    (
        re.compile(r"\bDEFAULT_ALERT_DIALOG_MAX_HEIGHT\b"),
        "removed empirical `DEFAULT_ALERT_DIALOG_MAX_HEIGHT` constant",
    ),
)


def has_escape_marker(lines: list[str], idx: int) -> bool:
    if ESCAPE_MARKER in lines[idx]:
        return True
    if idx > 0 and ESCAPE_MARKER in lines[idx - 1]:
        return True
    return False


def strip_comments_and_strings(line: str, block_comment_depth: int) -> tuple[str, int]:
    """Strip `//` and nested `/* ... */` comments plus string/char literals for safe brace counting."""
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
            # Skip char literal like `'{'` or `'\''` without eating lifetimes like `'a`.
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

    pending_cfg_test = False
    cfg_test_brace_depth: int | None = None
    block_comment_depth = 0
    in_pub_use = False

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

        # Track multi-line `pub use ...;` statements to catch re-exports of
        # `place_anchored_popup` / `place_anchored_popup_detailed`.
        if PUB_USE_START_RE.search(code):
            in_pub_use = True
        if in_pub_use:
            match = ANCHORED_IDENT_RE.search(code)
            if match:
                violations.append(
                    (
                        idx + 1,
                        f"forbidden public re-export of legacy `{match.group(1)}`",
                        stripped,
                    )
                )
            if ";" in code:
                in_pub_use = False

        # Rule 1: Legacy non-adaptive positioning primitive must not be public.
        fn_match = PUB_ANCHORED_FN_RE.search(code)
        if fn_match:
            violations.append(
                (
                    idx + 1,
                    f"forbidden public definition of legacy `{fn_match.group(1)}`",
                    stripped,
                )
            )

        if has_escape_marker(lines, idx):
            continue

        # Rule 2: Unregistered `*MAX_*HEIGHT*` constants.
        const_match = MAX_HEIGHT_CONST_RE.search(code)
        if const_match:
            const_name = const_match.group(1)
            if (rel_posix, const_name) not in ALLOWED_MAX_HEIGHT_CONSTS:
                violations.append(
                    (
                        idx + 1,
                        f"unregistered `*MAX_*HEIGHT*` constant `{const_name}`",
                        stripped,
                    )
                )

        # Rule 3: Bare popup height-cap escape hatches.
        for pattern, reason in BARE_CAP_PATTERNS:
            if pattern.search(code):
                violations.append((idx + 1, reason, stripped))

    return violations


def scan_file(path: pathlib.Path) -> list[tuple[int, str, str]]:
    rel_posix = path.relative_to(ROOT).as_posix()
    text = path.read_text(encoding="utf-8", errors="ignore")
    return scan_text(rel_posix, text)


def run_self_tests() -> int:
    # 1. Production code following a mid-file `#[cfg(test)]` block MUST still be scanned.
    sample_mid_cfg_test = """
#[cfg(test)]
mod test_helpers {
    const IGNORED_MAX_HEIGHT: f32 = 300.0;
    fn helper() {
        let _brace = "{";
    }
}

const LEAKED_AFTER_TESTS_MAX_HEIGHT: f32 = 360.0;
"""
    hits = scan_text("crates/unbound-widgets/src/sample.rs", sample_mid_cfg_test)
    assert len(hits) == 1 and "LEAKED_AFTER_TESTS_MAX_HEIGHT" in hits[0][1], (
        f"Expected 1 violation after mid-file #[cfg(test)], got {hits}"
    )

    # 2. Single-line `#[cfg(test)] use ...;` must not swallow following production code.
    sample_cfg_test_use = """
#[cfg(test)]
use std::collections::HashMap;

pub const MENU_MAX_POPUP_HEIGHT: f32 = 320.0;
"""
    hits = scan_text("crates/unbound-widgets/src/sample.rs", sample_cfg_test_use)
    assert len(hits) == 1 and "MENU_MAX_POPUP_HEIGHT" in hits[0][1], (
        f"Expected 1 violation for infixed MAX_POPUP_HEIGHT after cfg(test) use, got {hits}"
    )

    # 3. Infixed `MAX_*_HEIGHT` variants (e.g. MAX_POPUP_HEIGHT, MAX_VISIBLE_HEIGHT, MAX_DIALOG_HEIGHT).
    sample_infixed = """
const SEARCH_BOX_DEFAULT_MAX_POPUP_HEIGHT: f32 = 320.0;
pub(crate) const DIALOG_MAX_VISIBLE_HEIGHT: f32 = 480.0;
const EXEMPT_MAX_POPUP_HEIGHT: f32 = 16.0; // popup-height-cap-ok
"""
    hits = scan_text("crates/unbound-widgets/src/sample.rs", sample_infixed)
    names = [h[1] for h in hits]
    assert len(hits) == 2, f"Expected 2 infixed violations, got {hits}"
    assert any("SEARCH_BOX_DEFAULT_MAX_POPUP_HEIGHT" in n for n in names)
    assert any("DIALOG_MAX_VISIBLE_HEIGHT" in n for n in names)

    print("check_popup_adaptive_height self-tests: OK (3/3 passed).")
    return 0


def main() -> int:
    if "--self-test" in sys.argv[1:]:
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
                    f"ERROR: adaptive popup height gate violation at {rel}:{line_no}: {reason}\n"
                    f"       {snippet}\n"
                    f"       Use `place_adaptive_popup` / `FlyoutExtent::Auto` / viewport safe-area clamping\n"
                    f"       (ADR-0106), or register an audited exception in scripts/check_popup_adaptive_height.py."
                )
                total += 1

    if total > 0:
        print(f"\ncheck_popup_adaptive_height failed with {total} violation(s).")
        return 1

    print(
        f"check_popup_adaptive_height: OK "
        f"({checked_files} Rust source files checked, 0 violations)."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
