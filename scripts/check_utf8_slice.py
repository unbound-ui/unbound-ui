#!/usr/bin/env python3
"""Static anti-regression gate for UTF-8 safe string slicing (#1929).

Guards the workspace against UTF-8 byte-boundary slicing panics and lint erosion:
1. Root `Cargo.toml` must keep `string_slice = "deny"` enabled under
   `[workspace.lints.clippy]`.
2. Across `crates/`, `apps/`, and `tools/` Rust sources:
   - Forbids bare `#[allow(...clippy::string_slice...)]` or
     `#![allow(...clippy::string_slice...)]` (audited hot paths must use
     `#[expect(clippy::string_slice, reason = "...")]`).
   - Forbids `#[expect(clippy::string_slice)]` without an explicit `reason = "..."`.
   - Forbids direct indexing on known `&str`/`String` expressions such as
     `.as_str()[`, `.trim()[`, `.trim_start()[`, `.trim_end()[`,
     `.to_lowercase()[`, `.to_uppercase()[`, `.to_string()[`, `.to_owned()[`.
   - Forbids unchecked `str::split_at(` / `str::split_at_mut(` and
     `.as_str().split_at(` / `.as_str().split_at_mut(`.

Exemption policy:
- Comments (`//`, nested `/* ... */`) and string/char literals are stripped before
  matching high-risk expressions.
- Audited exceptions may carry an inline `utf8-slice-ok` marker on the same line
  or the immediately preceding line.
"""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

SCAN_DIRS = (
    ROOT / "crates",
    ROOT / "apps",
    ROOT / "tools",
)

ESCAPE_MARKER = "utf8-slice-ok"

ALLOW_STRING_SLICE_RE = re.compile(
    r"#!?\s*\[\s*allow\s*\([^]]*\bclippy::string_slice\b[^]]*\)\s*\]",
    re.DOTALL,
)

EXPECT_STRING_SLICE_RE = re.compile(
    r"#!?\s*\[\s*expect\s*\(([^]]*\bclippy::string_slice\b[^]]*)\)\s*\]",
    re.DOTALL,
)

REASON_RE = re.compile(r'\breason\s*=\s*"[^"]+"')

HIGH_RISK_LINE_PATTERNS: tuple[tuple[re.Pattern[str], str], ...] = (
    (
        re.compile(
            r"\.(?:as_str|trim|trim_start|trim_end|to_lowercase|to_uppercase|to_string|to_owned)\s*\(\s*\)\s*\["
        ),
        "direct byte-index slicing on `&str`/`String` expression (use `unbound_text` UTF-8 primitives or `str::get`)",
    ),
    (
        re.compile(r"\bstr::split_at(?:_mut)?\s*\("),
        "unchecked `str::split_at` call (use `str::split_at_checked` or `unbound_text::truncate_utf8_bytes`)",
    ),
    (
        re.compile(r"\.as_str\s*\(\s*\)\s*\.split_at(?:_mut)?\s*\("),
        "unchecked `.as_str().split_at` call (use `str::split_at_checked` or `unbound_text::truncate_utf8_bytes`)",
    ),
)


def has_escape_marker(lines: list[str], idx: int) -> bool:
    if ESCAPE_MARKER in lines[idx]:
        return True
    if idx > 0 and ESCAPE_MARKER in lines[idx - 1]:
        return True
    return False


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


def mask_comments_and_strings(text: str) -> str:
    """Strip comments and mask string literal bodies while preserving newlines and emptiness."""
    out: list[str] = []
    i = 0
    n = len(text)
    block_depth = 0
    in_string = False
    string_has_content = False
    in_line_comment = False
    while i < n:
        ch = text[i]
        nxt = text[i + 1] if i + 1 < n else ""
        if in_line_comment:
            if ch == "\n":
                in_line_comment = False
                out.append("\n")
            i += 1
            continue
        if block_depth > 0:
            if ch == "/" and nxt == "*":
                block_depth += 1
                i += 2
            elif ch == "*" and nxt == "/":
                block_depth -= 1
                i += 2
            else:
                if ch == "\n":
                    out.append("\n")
                i += 1
            continue
        if in_string:
            if ch == "\\" and i + 1 < n:
                string_has_content = True
                if text[i + 1] == "\n":
                    out.append("\n")
                i += 2
                continue
            if ch == '"':
                if string_has_content:
                    out.append("x")
                out.append('"')
                in_string = False
                string_has_content = False
            else:
                if ch == "\n":
                    out.append("\n")
                else:
                    string_has_content = True
            i += 1
            continue
        if ch == "/" and nxt == "/":
            in_line_comment = True
            i += 2
            continue
        if ch == "/" and nxt == "*":
            block_depth += 1
            i += 2
            continue
        if ch == '"':
            in_string = True
            string_has_content = False
            out.append('"')
            i += 1
            continue
        out.append(ch)
        i += 1
    return "".join(out)


def check_workspace_cargo_toml(text: str) -> list[tuple[int, str, str]]:
    """Verify root Cargo.toml enforces `[workspace.lints.clippy] string_slice = "deny"`."""
    in_clippy_lints = False
    for line in text.splitlines():
        stripped = line.split("#", 1)[0].strip()
        if not stripped:
            continue
        if stripped.startswith("["):
            in_clippy_lints = stripped == "[workspace.lints.clippy]"
            continue
        if in_clippy_lints and re.match(r'^string_slice\s*=\s*"deny"\s*$', stripped):
            return []
    return [
        (
            1,
            'root `Cargo.toml` is missing `string_slice = "deny"` under `[workspace.lints.clippy]`',
            "[workspace.lints.clippy]",
        )
    ]


def scan_text(text: str) -> list[tuple[int, str, str]]:
    """Scan Rust source text and return `(line_no, reason, snippet)` violations."""
    violations: list[tuple[int, str, str]] = []
    lines = text.splitlines()

    # 1. Attribute-level checks (support multi-line attributes while ignoring comments).
    code_with_strings = mask_comments_and_strings(text)
    for match in ALLOW_STRING_SLICE_RE.finditer(code_with_strings):
        line_no = code_with_strings.count("\n", 0, match.start()) + 1
        if has_escape_marker(lines, line_no - 1):
            continue
        snippet = lines[line_no - 1].strip() if line_no - 1 < len(lines) else match.group(0)
        violations.append(
            (
                line_no,
                'bare `#[allow(clippy::string_slice)]` is forbidden (use `#[expect(clippy::string_slice, reason = "...")]`)',
                snippet,
            )
        )

    for match in EXPECT_STRING_SLICE_RE.finditer(code_with_strings):
        inner = match.group(1)
        if REASON_RE.search(inner):
            continue
        line_no = code_with_strings.count("\n", 0, match.start()) + 1
        if has_escape_marker(lines, line_no - 1):
            continue
        snippet = lines[line_no - 1].strip() if line_no - 1 < len(lines) else match.group(0)
        violations.append(
            (
                line_no,
                '`#[expect(clippy::string_slice)]` must include an explicit `reason = "..."`',
                snippet,
            )
        )

    # 2. Line-level checks for guaranteed `&str`/`String` unsafe slice/split_at patterns.
    block_depth = 0
    for idx, raw_line in enumerate(lines):
        code, block_depth = strip_comments_and_strings(raw_line, block_depth)
        if not code.strip():
            continue
        if has_escape_marker(lines, idx):
            continue
        for pattern, reason in HIGH_RISK_LINE_PATTERNS:
            if pattern.search(code):
                violations.append((idx + 1, reason, raw_line.strip()))

    return violations


def scan_file(path: pathlib.Path) -> list[tuple[int, str, str]]:
    text = path.read_text(encoding="utf-8", errors="replace")
    return scan_text(text)


def run_self_tests() -> int:
    """Run built-in unit self-tests covering positive catches and negative exemptions."""
    # 1. Workspace Cargo.toml check.
    good_cargo = """
[workspace.lints.clippy]
string_slice = "deny"
"""
    bad_cargo = """
[workspace.lints.clippy]
string_slice = "warn"
"""
    assert check_workspace_cargo_toml(good_cargo) == [], "good Cargo.toml should pass"
    assert len(check_workspace_cargo_toml(bad_cargo)) == 1, "weakened Cargo.toml must fail"

    # 2. Positive catches: bare allow, reason-less expect, direct &str slicing, unchecked str::split_at.
    bad_rs = """
#[allow(clippy::string_slice)]
fn bad_allow(s: &str) -> &str { s }

#[expect(clippy::string_slice)]
fn bad_expect(s: &str) -> &str { s }

fn bad_calls(s: &str) {
    let _ = &s.to_lowercase()[..3];
    let _ = &s.trim()[..4];
    let _ = &s.as_str()[1..];
    let _ = str::split_at(s, 4);
    let _ = s.as_str().split_at_mut(2);
}
"""
    hits = scan_text(bad_rs)
    assert len(hits) == 7, f"Expected 7 violations, got {len(hits)}: {hits}"

    # 3. Negative checks: comments, string literals, valid expect with reason, byte slice split_at, escape hatch.
    good_rs = """
// #[allow(clippy::string_slice)]
/* #[expect(clippy::string_slice)]
   let _ = &s.to_lowercase()[..3];
   let _ = str::split_at(s, 4);
*/
#[expect(
    clippy::string_slice,
    reason = "indices come from char_indices() and verified UTF-8 char boundaries"
)]
fn audited_hot_path(s: &str) -> &str {
    let _doc = "str::split_at(s, 4) #[allow(clippy::string_slice)]";
    let _ = s.as_bytes().split_at(2);
    let _ = s.split_at_checked(2);
    let _ = &s.trim()[..1]; // utf8-slice-ok: audited self-test exemption
    s
}
"""
    clean_hits = scan_text(good_rs)
    assert clean_hits == [], f"Expected 0 violations on clean fixture, got {clean_hits}"

    print("check_utf8_slice self-tests: OK (3/3 passed).")
    return 0


def main() -> int:
    if "--self-test" in sys.argv[1:]:
        return run_self_tests()

    total = 0
    cargo_toml = ROOT / "Cargo.toml"
    cargo_hits = check_workspace_cargo_toml(cargo_toml.read_text(encoding="utf-8"))
    for line_no, reason, snippet in cargo_hits:
        print(
            f"ERROR: utf8 slice gate violation at Cargo.toml:{line_no}: {reason}\n"
            f"       {snippet}"
        )
        total += 1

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
                    f"ERROR: utf8 slice gate violation at {rel}:{line_no}: {reason}\n"
                    f"       {snippet}\n"
                    f"       Use `unbound_text` UTF-8 safe primitives or `#[expect(clippy::string_slice, reason = \"...\")]`."
                )
                total += 1

    if total > 0:
        print(f"\ncheck_utf8_slice failed with {total} violation(s).")
        return 1

    print(
        f"check_utf8_slice: OK "
        f"({checked_files} Rust source files checked, workspace `string_slice = \"deny\"` verified, 0 violations)."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
