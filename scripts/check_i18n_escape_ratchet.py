#!/usr/bin/env python3
"""Zero-compile ratchet guard against i18n escapes and locale-sniffing anti-patterns.

Guards non-test Rust files under `crates/` against three regression classes:
1. Ratchet for `//! lang-allow:` / `// lang-ok:` / `/* lang-ok:` markers:
   Unlisted files default to limit 0; pre-existing files are locked at their
   current low-water baseline and may only decrease over time.
2. Translation-character sniffing in production code (e.g. `.contains('镜')` /
   `.contains('鏡')` or any CJK char/string literal passed to `.contains(...)`
   to guess the active locale).
3. Hardcoded bilingual branches in production code (`if zh {` / `else if zh {`).

Test files (`tests/`, `benches/`, `examples/`, `tests.rs`, `*_tests.rs`, `*_test.rs`)
and `#[cfg(test)]` blocks are ignored. Comments are stripped before checking rules 2 and 3.
"""

from __future__ import annotations

import argparse
import re
import sys
import tempfile
from pathlib import Path

LANG_ESCAPE_RE = re.compile(r"(?://!|//|/\*)\s*(?:lang-allow|lang-ok):")
CFG_TEST_RE = re.compile(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]")
MIRROR_SNIFF_RE = re.compile(r"\.contains\s*\(\s*(?:'[\u4e00-\u9fff]'|\"[^\"]*[\u4e00-\u9fff][^\"]*\")\s*\)")
IF_ZH_RE = re.compile(r"\b(?:else\s+)?if\s+zh\b")

# Low-water ratchet baseline for pre-existing non-test files under `crates/`
# (may only decrease over time; total: 53 files, 53 markers).
RATCHET_LIMITS: dict[str, int] = {
    "crates/unbound-app/src/backdrop/controller.rs": 1,
    "crates/unbound-app/src/clipboard_screenshot.rs": 1,
    "crates/unbound-app/src/context/assets.rs": 1,
    "crates/unbound-app/src/context/focus.rs": 1,
    "crates/unbound-app/src/context/form.rs": 1,
    "crates/unbound-app/src/context/mod.rs": 1,
    "crates/unbound-app/src/context/motion.rs": 1,
    "crates/unbound-app/src/context/overlay.rs": 1,
    "crates/unbound-app/src/context/scroll.rs": 1,
    "crates/unbound-app/src/context/window.rs": 1,
    "crates/unbound-app/src/core_types.rs": 1,
    "crates/unbound-app/src/date_time.rs": 1,
    "crates/unbound-app/src/floating_host.rs": 1,
    "crates/unbound-app/src/form.rs": 1,
    "crates/unbound-app/src/i18n.rs": 1,
    "crates/unbound-app/src/key_scope.rs": 1,
    "crates/unbound-app/src/lib.rs": 1,
    "crates/unbound-app/src/prelude.rs": 1,
    "crates/unbound-app/src/runtime/devtools.rs": 1,
    "crates/unbound-app/src/runtime/focus.rs": 1,
    "crates/unbound-app/src/runtime/helpers.rs": 1,
    "crates/unbound-app/src/runtime/input.rs": 1,
    "crates/unbound-app/src/runtime/mod.rs": 1,
    "crates/unbound-app/src/runtime/overlay.rs": 1,
    "crates/unbound-app/src/runtime/scroll.rs": 1,
    "crates/unbound-app/src/runtime/window.rs": 1,
    "crates/unbound-app/src/settings.rs": 1,
    "crates/unbound-app/src/settings_archetypes.rs": 1,
    "crates/unbound-app/src/tray.rs": 1,
    "crates/unbound-app/src/view_builder/assets.rs": 1,
    "crates/unbound-app/src/view_builder/focus.rs": 1,
    "crates/unbound-app/src/view_builder/form.rs": 1,
    "crates/unbound-app/src/view_builder/key_scope.rs": 1,
    "crates/unbound-app/src/view_builder/mod.rs": 1,
    "crates/unbound-app/src/view_builder/motion.rs": 1,
    "crates/unbound-app/src/view_builder/overlay.rs": 1,
    "crates/unbound-app/src/view_builder/scroll.rs": 1,
    "crates/unbound-app/src/view_builder/tooltip.rs": 1,
    "crates/unbound-app/src/view_builder/widgets.rs": 1,
    "crates/unbound-app/src/win32_dcomp_bridge.rs": 1,
    "crates/unbound-devtools/src/i18n.rs": 1,
    "crates/unbound-i18n-codegen/src/lib.rs": 1,
    "crates/unbound-i18n/src/locale.rs": 1,
    "crates/unbound-i18n/src/localized_text.rs": 1,
    "crates/unbound-platform/src/system_date_time.rs": 1,
    "crates/unbound-settings-core/src/pinyin.rs": 1,
    "crates/unbound-settings-core/src/schema.rs": 1,
    "crates/unbound-settings/src/i18n.rs": 1,
    "crates/unbound-settings/src/module.rs": 1,
    "crates/unbound-text/src/pinyin.rs": 1,
    "crates/unbound-text/src/pinyin_data.rs": 1,
    "crates/unbound-theme/src/date_time_format.rs": 1,
    "crates/unbound-widgets/src/inventory.rs": 1,
}

# Pre-existing non-sniffing `.contains(<cjk>)` allowlist (currently empty).
SNIFF_EXEMPT_FILES: frozenset[str] = frozenset()


def is_test_path(rel_posix: str, filename: str) -> bool:
    parts = Path(rel_posix).parts
    return (
        "tests" in parts
        or "benches" in parts
        or "examples" in parts
        or filename in ("tests.rs", "test.rs")
        or filename.endswith("_tests.rs")
        or filename.endswith("_test.rs")
    )


def strip_comments_keep_strings(line: str, block_depth: int) -> tuple[str, int]:
    """Strip `//` and nested `/* ... */` comments while preserving string/char literals."""
    out: list[str] = []
    i = 0
    n = len(line)
    in_string = False
    while i < n:
        ch = line[i]
        nxt = line[i + 1] if i + 1 < n else ""
        if block_depth > 0:
            if ch == "/" and nxt == "*":
                block_depth += 1
                i += 2
            elif ch == "*" and nxt == "/":
                block_depth -= 1
                i += 2
            else:
                i += 1
            continue
        if in_string:
            out.append(ch)
            if ch == "\\" and i + 1 < n:
                out.append(line[i + 1])
                i += 2
                continue
            if ch == '"':
                in_string = False
            i += 1
            continue
        if ch == "/" and nxt == "/":
            break
        if ch == "/" and nxt == "*":
            block_depth += 1
            i += 2
            continue
        if ch == '"':
            in_string = True
            out.append(ch)
            i += 1
            continue
        out.append(ch)
        i += 1
    return "".join(out), block_depth


def compute_cfg_test_lines(lines: list[str]) -> set[int]:
    """Return 0-based line indices belonging to `#[cfg(test)]` items/modules."""
    ignored: set[int] = set()
    pending = False
    in_block = False
    depth = 0
    block_comment_depth = 0
    for idx, raw in enumerate(lines):
        code, block_comment_depth = strip_comments_keep_strings(raw, block_comment_depth)
        if in_block:
            ignored.add(idx)
            depth += code.count("{") - code.count("}")
            if depth <= 0:
                in_block = False
                depth = 0
            continue
        if CFG_TEST_RE.search(code):
            ignored.add(idx)
            if "{" in code:
                depth = code.count("{") - code.count("}")
                if depth > 0:
                    in_block = True
            else:
                pending = True
            continue
        if pending:
            s = code.strip()
            ignored.add(idx)
            if not s or s.startswith("#["):
                continue
            if "{" in code:
                depth = code.count("{") - code.count("}")
                pending = False
                if depth > 0:
                    in_block = True
            elif s.endswith(";"):
                pending = False
    return ignored


def scan_file_lines(
    rel_posix: str,
    lines: list[str],
    limit: int,
    *,
    allow_sniff: bool = False,
) -> tuple[int, list[str]]:
    cfg_test_lines = compute_cfg_test_lines(lines)
    escapes: list[tuple[int, str]] = []
    violations: list[str] = []
    block_depth = 0

    for idx, raw in enumerate(lines):
        code, block_depth = strip_comments_keep_strings(raw, block_depth)
        if idx in cfg_test_lines:
            continue
        if LANG_ESCAPE_RE.search(raw):
            escapes.append((idx + 1, raw.strip()))
        if not allow_sniff:
            for m_sniff in MIRROR_SNIFF_RE.finditer(code):
                violations.append(
                    f"{rel_posix}:{idx + 1}: [locale-sniff] translation-character sniffing "
                    f"`{m_sniff.group(0)}` in production code (use Locale / SettingsStrings instead)"
                )
        if IF_ZH_RE.search(code):
            violations.append(
                f"{rel_posix}:{idx + 1}: [bilingual-branch] hardcoded `if zh` branch "
                f"in production code (migrate to 7-locale TOML via unbound-i18n-codegen)"
            )

    count = len(escapes)
    if count > limit:
        sample = ", ".join(f"L{ln}:{text}" for ln, text in escapes[:3])
        violations.append(
            f"{rel_posix}: [lang-escape-ratchet] found {count} lang-allow/lang-ok marker(s) "
            f"(limit {limit}) [{sample}]"
        )
    return count, violations


def scan_repo(
    root: Path,
    ratchet_limits: dict[str, int] | None = None,
) -> tuple[int, int, list[str]]:
    limits = RATCHET_LIMITS if ratchet_limits is None else ratchet_limits
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return 0, 0, []

    scanned = 0
    total_escapes = 0
    violations: list[str] = []

    for path in sorted(crates_dir.rglob("*.rs")):
        rel = path.relative_to(root).as_posix()
        if is_test_path(rel, path.name):
            continue
        scanned += 1
        lines = path.read_text(encoding="utf-8").splitlines()
        limit = limits.get(rel, 0)
        count, file_violations = scan_file_lines(
            rel,
            lines,
            limit,
            allow_sniff=rel in SNIFF_EXEMPT_FILES,
        )
        total_escapes += count
        violations.extend(file_violations)

    return scanned, total_escapes, violations


def run_self_test() -> int:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        src = root / "crates" / "demo" / "src"
        src.mkdir(parents=True)

        # 1. Clean file with test-only markers and comments -> PASS
        (src / "clean.rs").write_text(
            "// if zh comment is ignored\n"
            "pub fn label(locale: Locale) -> &'static str {\n"
            "    match locale {\n"
            '        Locale::EnUs => "Settings",\n'
            '        _ => "Other",\n'
            "    }\n"
            "}\n"
            "#[cfg(test)]\n"
            "mod tests {\n"
            "    // lang-ok: test sample\n"
            "    fn t() {\n"
            '        let zh = true; if zh { assert!("镜像".contains(\'镜\')); }\n'
            "    }\n"
            "}\n",
            encoding="utf-8",
        )
        # 2. Unlisted file with new lang-allow -> FAIL
        (src / "new_escape.rs").write_text(
            "//! lang-allow: unratcheted\npub fn f() {}\n",
            encoding="utf-8",
        )
        # 3. Ratcheted file within limit -> PASS
        (src / "ratchet_ok.rs").write_text(
            "//! lang-allow: legacy doc\npub fn g() {}\n",
            encoding="utf-8",
        )
        # 4. Ratcheted file exceeding limit -> FAIL
        (src / "ratchet_over.rs").write_text(
            "//! lang-allow: legacy doc\n"
            'pub const A: &str = "x"; // lang-ok: extra\n',
            encoding="utf-8",
        )
        # 5. Production translation-character sniffing -> FAIL
        (src / "sniff.rs").write_text(
            "pub fn is_zh(s: &str) -> bool { s.contains('镜') || s.contains('鏡') }\n",
            encoding="utf-8",
        )
        # 6. Production bilingual branch -> FAIL
        (src / "bilingual.rs").write_text(
            'pub fn msg(zh: bool) -> &\'static str { if zh { "是" } else { "yes" } }\n',
            encoding="utf-8",
        )

        custom_limits = {
            "crates/demo/src/ratchet_ok.rs": 1,
            "crates/demo/src/ratchet_over.rs": 1,
        }
        scanned, total, violations = scan_repo(root, ratchet_limits=custom_limits)
        assert scanned == 6, f"expected 6 scanned files, got {scanned}"
        assert total == 4, f"expected 4 escapes, got {total}"
        assert any("new_escape.rs" in v and "limit 0" in v for v in violations), violations
        assert any("ratchet_over.rs" in v and "limit 1" in v for v in violations), violations
        assert sum(1 for v in violations if "sniff.rs" in v and "[locale-sniff]" in v) == 2, violations
        assert any("bilingual.rs" in v and "[bilingual-branch]" in v for v in violations), violations
        assert not any("clean.rs" in v for v in violations), violations
        assert not any("ratchet_ok.rs" in v for v in violations), violations

    print("[i18n-escape-ratchet] self-test passed (6 cases).")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Ratchet guard for lang-allow/lang-ok markers, locale sniffing, and bilingual branches."
    )
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parent.parent,
        help="Repository root directory (default: repo root)",
    )
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="Run built-in unit self-test and exit.",
    )
    args = parser.parse_args(argv)

    if args.self_test:
        return run_self_test()

    scanned, total, violations = scan_repo(args.root)
    if violations:
        print(
            f"[i18n-escape-ratchet] FAILED ({len(violations)} violation(s)). "
            "Use unbound-i18n-codegen 7-locale TOML catalogs instead:",
            file=sys.stderr,
        )
        for v in violations:
            print(f"  - {v}", file=sys.stderr)
        return 1

    print(
        f"[i18n-escape-ratchet] passed ({scanned} non-test Rust file(s) under crates/, "
        f"{total} ratcheted lang-allow/lang-ok marker(s), 0 regressions)."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
