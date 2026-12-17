#!/usr/bin/env python3
"""Static anti-regression gate for icon hover/interaction motion hygiene (#1918 / #1924 / #1966).

Guards `crates/unbound-widgets/src/`, `crates/unbound-app/src/`, and
`crates/unbound-anim/src/` against regressions in icon motion discipline:
1. No hardcoded millisecond/second `Duration::from_*` in icon motion code
   (must use `DurationToken` / `LoopCycleToken` / `EnterDelayToken` / `DwellToken` / `CooldownToken`).
2. M0 hard-locked widget modules (window controls, popup close buttons, static
   severity/status badges, hostless primitive icons) and M0 hard-locked types
   in mixed modules (`MenuItem`, `MenuItemRenderRow`, `ShellIconDesc`) must NEVER
   attach non-M0 `motion_slot` bindings or expose `icon_motion` / `.with_icon_motion`
   / `IconMotionOverride` / `IconMotionSpec` / `IconMotionProfile` fields or builders.
3. M4 (`IconMotionTier::M4` / `ActiveStateLoop` / `ActiveSpin`) must NEVER bind
   hover triggers (`HoverEnter` / `HoverDwell` / `HoverDwellLoop`).
4. Icon motion call sites must NEVER bypass explicit `MotionPolicy` injection via
   `MotionPolicy::default()` (ADR-0123).

Exemption policy:
- Test blocks (`#[cfg(test)]`) and comments/string literals are ignored.
- Audited exceptions may carry an inline `icon-motion-hygiene-ok` marker on the
  same line or the immediately preceding line.
"""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

SCAN_DIRS = [
    ROOT / "crates" / "unbound-widgets" / "src",
    ROOT / "crates" / "unbound-app" / "src",
    ROOT / "crates" / "unbound-anim" / "src",
]

# M0 hard-locked widget modules per frozen 67-widget inventory (grill-1917.md / #1966).
M0_LOCKED_FILES: tuple[str, ...] = (
    # R8: window controls & popup close buttons
    "crates/unbound-widgets/src/title_bar.rs",
    "crates/unbound-widgets/src/title_bar_widget.rs",
    "crates/unbound-widgets/src/app_window.rs",
    "crates/unbound-widgets/src/dock.rs",
    "crates/unbound-widgets/src/banner.rs",
    "crates/unbound-widgets/src/callout.rs",
    "crates/unbound-widgets/src/growl.rs",
    "crates/unbound-widgets/src/teaching_tip.rs",
    "crates/unbound-widgets/src/badge.rs",
    # R9: static status & severity notifications
    "crates/unbound-widgets/src/alert.rs",
    "crates/unbound-widgets/src/toast.rs",
    # R10: hostless primitive icons (no default host semantics)
    "crates/unbound-widgets/src/bitmap_icon.rs",
    "crates/unbound-widgets/src/font_icon.rs",
    "crates/unbound-widgets/src/image_icon.rs",
    "crates/unbound-widgets/src/path_icon.rs",
    "crates/unbound-widgets/src/symbol_icon.rs",
    "crates/unbound-widgets/src/transfer_stage.rs",
    # R2: pure menu-row leading icon flyout
    "crates/unbound-widgets/src/tab_actions_flyout.rs",
)

# M0 hard-locked struct/impl types residing in mixed modules that also define
# interactive controls (e.g. `shell.rs` defines both `ShellIconDesc` and `IconButtonDesc`).
M0_LOCKED_TYPES: dict[str, tuple[str, ...]] = {
    "crates/unbound-widgets/src/menu.rs": ("MenuItem", "MenuItemRenderRow"),
    "crates/unbound-widgets/src/shell.rs": ("ShellIconDesc",),
}

ESCAPE_MARKER = "icon-motion-hygiene-ok"

CFG_TEST_RE = re.compile(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]")

ICON_MOTION_CONTEXT_RE = re.compile(
    r"\b(?:IconMotionSpec|IconMotionBinding|IconMotionSlot|IconMotionTier|"
    r"IconMotionProfile|IconMotionOverride|SemanticIconMotion|LoopCycleToken|"
    r"IconSpringProfile|icon_motion_|with_motion_slot|with_icon_motion)\b"
)
HARDCODED_DURATION_RE = re.compile(
    r"\bDuration::from_(?:millis|secs_f32|secs_f64|micros)\s*\("
)

M0_FORBIDDEN_API_PATTERNS: tuple[tuple[re.Pattern[str], str], ...] = (
    (
        re.compile(
            r"\bpub\s+[a-zA-Z0-9_]+\s*:\s*(?:Option<\s*)?"
            r"(?:IconMotionOverride|IconMotionSpec|IconMotionTier|IconMotionSlot|IconMotionProfile)\b"
        ),
        "M0 hard-locked module/type must not expose icon motion config fields in Desc API",
    ),
    (
        re.compile(r"\bpub\s+icon_motion\s*:"),
        "M0 hard-locked module/type must not expose `icon_motion` override field",
    ),
    (
        re.compile(r"\bfn\s+with_icon_motion\s*\("),
        "M0 hard-locked module/type must not expose `.with_icon_motion(...)` builder",
    ),
    (
        re.compile(r"\.with_icon_motion\s*\("),
        "M0 hard-locked module/type must not attach `.with_icon_motion(...)`",
    ),
)

M0_FORBIDDEN_PATTERNS: tuple[tuple[re.Pattern[str], str], ...] = (
    (
        re.compile(r"\.with_motion_slot\s*\("),
        "M0 hard-locked module must not attach `.with_motion_slot(...)`",
    ),
    (
        re.compile(
            r"\b(?:IconMotionBinding::new|icon_motion_action|icon_motion_m1_dense|"
            r"icon_motion_state_morph|icon_motion_active_loop)\s*\("
        ),
        "M0 hard-locked module must not construct non-M0 icon motion bindings",
    ),
    *M0_FORBIDDEN_API_PATTERNS,
)

M4_MARKER_RE = re.compile(
    r"\b(?:IconMotionTier::M4|AmbientLoopKind::ActiveStateLoop|SemanticIconMotion::ActiveSpin)\b"
)
HOVER_TRIGGER_RE = re.compile(
    r"\b(?:OneShotTrigger::HoverEnter|OneShotTrigger::HoverDwell|AmbientLoopKind::HoverDwellLoop)\b"
)
IMPLICIT_MOTION_POLICY_RE = re.compile(r"\bMotionPolicy::default\s*\(")


def has_escape_marker(lines: list[str], idx: int) -> bool:
    if ESCAPE_MARKER in lines[idx]:
        return True
    if idx > 0 and ESCAPE_MARKER in lines[idx - 1]:
        return True
    return False


def strip_comments_and_strings(line: str, block_comment_depth: int) -> tuple[str, int]:
    """Strip `//` and nested `/* ... */` comments plus string literals."""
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
                continue
            if ch == '"':
                in_string = False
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
        out.append(ch)
        i += 1
    return "".join(out), block_comment_depth


def prod_lines(text: str) -> list[tuple[int, str, str]]:
    """Return `(1-based line_no, raw_line, sanitized_code)` before `#[cfg(test)]`."""
    raw_lines = text.splitlines()
    result: list[tuple[int, str, str]] = []
    block_depth = 0
    for idx, raw in enumerate(raw_lines):
        if CFG_TEST_RE.search(raw):
            break
        clean, block_depth = strip_comments_and_strings(raw, block_depth)
        result.append((idx + 1, raw, clean))
    return result


def build_locked_type_header_re(type_names: tuple[str, ...]) -> re.Pattern[str]:
    joined = "|".join(re.escape(name) for name in type_names)
    return re.compile(
        rf"\b(?:pub(?:\s*\([^)]*\))?\s+struct\s+(?:{joined})\b|"
        rf"impl(?:<[^>]*>)?\s+(?:[A-Za-z0-9_:]+\s+for\s+)?(?:{joined})\b)"
    )


def scan_text(rel_path: str, text: str) -> list[tuple[int, str, str]]:
    """Scan a single Rust source file and return `(line_no, message, snippet)` list."""
    entries = prod_lines(text)
    raw_lines = text.splitlines()
    violations: list[tuple[int, str, str]] = []
    norm_path = rel_path.replace("\\", "/")
    is_m0_locked = norm_path in M0_LOCKED_FILES
    locked_types = M0_LOCKED_TYPES.get(norm_path, ())
    locked_type_re = build_locked_type_header_re(locked_types) if locked_types else None
    is_anim_core = norm_path.endswith("crates/unbound-anim/src/icon_motion.rs")

    in_locked_type_block = False
    pending_locked_type_brace = False
    locked_type_brace_depth = 0

    for i, (line_no, raw, clean) in enumerate(entries):
        if not clean.strip():
            continue

        # Track M0 locked struct/impl scopes even if a line carries an escape marker.
        if locked_type_re is not None:
            opens = clean.count("{")
            closes = clean.count("}")
            if not in_locked_type_block and not pending_locked_type_brace:
                if locked_type_re.search(clean):
                    if opens > closes:
                        in_locked_type_block = True
                        locked_type_brace_depth = opens - closes
                    elif opens == 0 and ";" not in clean:
                        pending_locked_type_brace = True
            elif pending_locked_type_brace:
                if opens > 0:
                    in_locked_type_block = True
                    pending_locked_type_brace = False
                    locked_type_brace_depth = opens - closes
                    if locked_type_brace_depth <= 0:
                        in_locked_type_block = False
                        locked_type_brace_depth = 0
                elif ";" in clean:
                    pending_locked_type_brace = False
            elif in_locked_type_block:
                locked_type_brace_depth += opens - closes

        if has_escape_marker(raw_lines, line_no - 1):
            if in_locked_type_block and locked_type_brace_depth <= 0:
                in_locked_type_block = False
                locked_type_brace_depth = 0
            continue

        # Rule 1: No hardcoded Duration::from_* in icon motion context
        # (exempts unbound-anim/src/icon_motion.rs token-to-Duration impl itself).
        if not is_anim_core and HARDCODED_DURATION_RE.search(clean):
            window = "\n".join(c for _, _, c in entries[max(0, i - 6) : min(len(entries), i + 4)])
            if ICON_MOTION_CONTEXT_RE.search(window):
                violations.append(
                    (
                        line_no,
                        "hardcoded `Duration::from_*` in icon motion context (use `DurationToken` / `LoopCycleToken` / intent tokens)",
                        raw.strip(),
                    )
                )

        # Rule 2A: M0 hard-locked modules must not bind non-M0 motion or expose config fields/builders.
        if is_m0_locked:
            for pattern, reason in M0_FORBIDDEN_PATTERNS:
                if pattern.search(clean):
                    violations.append((line_no, reason, raw.strip()))

        # Rule 2B: M0 hard-locked types inside mixed modules (e.g. MenuItem, ShellIconDesc)
        # must never expose `icon_motion` / `.with_icon_motion` or attach `.with_motion_slot`.
        if in_locked_type_block:
            for pattern, reason in M0_FORBIDDEN_PATTERNS:
                if pattern.search(clean):
                    violations.append((line_no, reason, raw.strip()))

        if in_locked_type_block and locked_type_brace_depth <= 0:
            in_locked_type_block = False
            locked_type_brace_depth = 0

        # Rule 3: M4 ActiveStateLoop must never bind hover triggers.
        if not is_anim_core and M4_MARKER_RE.search(clean):
            window = "\n".join(c for _, _, c in entries[max(0, i - 3) : min(len(entries), i + 7)])
            if HOVER_TRIGGER_RE.search(window):
                violations.append(
                    (
                        line_no,
                        "M4 active-state loop must never bind hover triggers (`HoverEnter`/`HoverDwell`/`HoverDwellLoop`)",
                        raw.strip(),
                    )
                )

        # Rule 4: No implicit `MotionPolicy::default()` in icon motion paths.
        if IMPLICIT_MOTION_POLICY_RE.search(clean):
            window = "\n".join(c for _, _, c in entries[max(0, i - 6) : min(len(entries), i + 4)])
            if ICON_MOTION_CONTEXT_RE.search(window):
                violations.append(
                    (
                        line_no,
                        "implicit `MotionPolicy::default()` bypassing explicit MotionPolicy injection (ADR-0123)",
                        raw.strip(),
                    )
                )

    return violations


def run_self_test() -> int:
    cases: list[tuple[str, str, str, int]] = [
        (
            "bad_hardcoded_ms",
            "crates/unbound-widgets/src/button.rs",
            """
            fn bad() {
                let _s = IconMotionSpec::OneShot { duration: DurationToken::Quick };
                let _d = Duration::from_millis(120);
            }
            """,
            1,
        ),
        (
            "bad_m0_locked_binding",
            "crates/unbound-widgets/src/alert.rs",
            """
            fn bad(cmd: IconDrawCommand) -> IconDrawCommand {
                cmd.with_motion_slot(binding)
            }
            """,
            1,
        ),
        (
            "bad_m0_locked_api_field",
            "crates/unbound-widgets/src/toast.rs",
            """
            pub struct ToastDesc {
                pub icon_motion: IconMotionOverride,
            }
            """,
            2,
        ),
        (
            "bad_m0_locked_title_bar_builder",
            "crates/unbound-widgets/src/title_bar.rs",
            """
            impl TitleBarDesc {
                pub const fn with_icon_motion(mut self, m: IconMotionOverride) -> Self {
                    self
                }
            }
            """,
            1,
        ),
        (
            "bad_m0_locked_menu_item_field",
            "crates/unbound-widgets/src/menu.rs",
            """
            pub struct MenuItem {
                pub icon_motion: IconMotionOverride,
            }
            """,
            2,
        ),
        (
            "bad_m0_locked_menu_item_builder",
            "crates/unbound-widgets/src/menu.rs",
            """
            impl MenuItem {
                pub fn with_icon_motion(mut self, mode: IconMotionOverride) -> Self {
                    self
                }
            }
            """,
            1,
        ),
        (
            "bad_m0_locked_shell_icon_desc_field",
            "crates/unbound-widgets/src/shell.rs",
            """
            pub struct ShellIconDesc {
                pub icon_motion: IconMotionOverride,
            }
            """,
            2,
        ),
        (
            "good_shell_icon_button_desc_allowed",
            "crates/unbound-widgets/src/shell.rs",
            """
            pub struct ShellIconDesc {
                pub icon: FluentIcon,
            }
            pub struct IconButtonDesc {
                pub icon_motion: IconMotionOverride,
            }
            impl IconButtonDesc {
                pub const fn with_icon_motion(mut self, mode: IconMotionOverride) -> Self {
                    self.icon_motion = mode;
                    self
                }
            }
            """,
            0,
        ),
        (
            "bad_m4_hover_trigger",
            "crates/unbound-widgets/src/spinner.rs",
            """
            fn bad() {
                let slot = IconMotionSlot::new(IconMotionTier::M4);
                let trig = OneShotTrigger::HoverEnter;
            }
            """,
            1,
        ),
        (
            "bad_implicit_motion_policy",
            "crates/unbound-app/src/icon_motion_host.rs",
            """
            fn bad() {
                let _b = IconMotionBinding::new(0, slot, spec);
                let _p = MotionPolicy::default();
            }
            """,
            1,
        ),
        (
            "good_token_and_m2",
            "crates/unbound-widgets/src/button.rs",
            """
            fn good() {
                let _b = icon_motion_action(0, &src, None, EnterDelayToken::None, false, false, IconMotionOverride::Default);
            }
            """,
            0,
        ),
        (
            "good_m0_locked_silent",
            "crates/unbound-widgets/src/alert.rs",
            """
            fn good() {
                push_widget_icon_command(&desc.icon, rect, 16.0, Token::TEXT_PRIMARY, false, 1, &mut icons);
            }
            """,
            0,
        ),
        (
            "good_test_block_ignored",
            "crates/unbound-widgets/src/alert.rs",
            """
            #[cfg(test)]
            mod tests {
                fn test_only() {
                    let _ = cmd.with_motion_slot(binding);
                }
            }
            """,
            0,
        ),
    ]

    failed = 0
    for name, rel_path, sample, expected_count in cases:
        hits = scan_text(rel_path, sample)
        if len(hits) != expected_count:
            print(
                f"SELF-TEST FAIL [{name}]: expected {expected_count} violation(s), got {len(hits)}: {hits}"
            )
            failed += 1
    if failed:
        print(f"check_icon_motion_hygiene --self-test FAILED ({failed} case(s)).")
        return 1
    print(f"check_icon_motion_hygiene --self-test: OK ({len(cases)} cases passed).")
    return 0


def main(argv: list[str]) -> int:
    if "--self-test" in argv:
        return run_self_test()

    total = 0
    for base in SCAN_DIRS:
        if not base.exists():
            continue
        for rs_file in sorted(base.rglob("*.rs")):
            rel = str(rs_file.relative_to(ROOT)).replace("\\", "/")
            text = rs_file.read_text(encoding="utf-8", errors="ignore")
            for line_no, reason, snippet in scan_text(rel, text):
                print(f"ERROR: icon motion hygiene violation at {rel}:{line_no}: {reason}\n       {snippet}")
                total += 1

    if total > 0:
        print(f"\ncheck_icon_motion_hygiene failed with {total} violation(s).")
        return 1
    print("check_icon_motion_hygiene: OK (0 icon motion hygiene violations).")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
