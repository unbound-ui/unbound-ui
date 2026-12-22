#!/usr/bin/env python3
"""Static UI copy hygiene gate preventing internal engineering leaks in user-facing strings.

Scans showcase UI pages, built-in i18n/module descriptor files, and TOML locale catalogs:
- `apps/showcase/src/` (excluding reference parity/diff tooling and CLI entry `main.rs`)
- `crates/unbound-i18n/src/`
- `crates/unbound-settings/src/i18n.rs`
- `crates/unbound-settings/src/module.rs`
- `crates/unbound-settings-core/src/i18n.rs`
- `crates/unbound-settings-core/src/schema_i18n.rs`
- `crates/unbound-settings-core/src/maintenance.rs`
- `crates/unbound-welcome/src/i18n.rs`
- `crates/unbound-widgets/src/i18n.rs`
- `crates/unbound-app/src/i18n.rs`
- `crates/unbound-devtools/src/i18n.rs`
- `crates/unbound-updater-ui/src/i18n.rs`
- `crates/{unbound-settings,unbound-settings-core,unbound-welcome,unbound-widgets,unbound-devtools,unbound-updater-ui,unbound-app}/locales/**/*.toml`
  (includes `crates/unbound-widgets/locales/title_bar_actions_labels/**/*.toml`)

Structural exclusions:
- Comments (`//`, `/* */`, `#` in TOML) and `#[cfg(test)]` blocks.
- Logging, assertion, and panic macro lines (`tracing::*`, `log::*`, `info!`, `warn!`,
  `error!`, `debug!`, `trace!`, `println!`, `eprintln!`, `assert*!`, `panic!`, etc.).
- SVG path data strings.
- Inline exemption marker: `ui-copy-ok: <reason>`.
"""

from __future__ import annotations

from dataclasses import dataclass
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

SCAN_DIRS: tuple[str, ...] = (
    "apps/showcase/src",
    "crates/unbound-i18n/src",
)
SCAN_FILES: tuple[str, ...] = (
    "crates/unbound-settings/src/i18n.rs",
    "crates/unbound-settings/src/module.rs",
    "crates/unbound-settings-core/src/i18n.rs",
    "crates/unbound-settings-core/src/schema_i18n.rs",
    "crates/unbound-settings-core/src/maintenance.rs",
    "crates/unbound-welcome/src/i18n.rs",
    "crates/unbound-widgets/src/i18n.rs",
    "crates/unbound-app/src/i18n.rs",
    "crates/unbound-devtools/src/i18n.rs",
    "crates/unbound-updater-ui/src/i18n.rs",
)
LOCALE_DIRS: tuple[str, ...] = (
    "crates/unbound-settings/locales",
    "crates/unbound-settings-core/locales",
    "crates/unbound-welcome/locales",
    "crates/unbound-widgets/locales",
    "crates/unbound-widgets/locales/title_bar_actions_labels",
    "crates/unbound-devtools/locales",
    "crates/unbound-updater-ui/locales",
    "crates/unbound-app/locales",
)

EXCLUDED_FILES: frozenset[str] = frozenset(
    {
        "apps/showcase/src/main.rs",
        "apps/showcase/src/parity.rs",
        "apps/showcase/src/parity_fixtures.rs",
        "apps/showcase/src/png_diff.rs",
    }
)

EXEMPTION_MARKER = "ui-copy-ok:"
CFG_TEST_RE = re.compile(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]")

# Macro calls whose string arguments are diagnostics/tests rather than UI copy.
NON_UI_MACRO_LINE_RE = re.compile(
    r"\b(?:tracing::\w+|log::\w+|trace|debug|info|warn|error|println|eprintln|"
    r"print|eprint|dbg|assert|assert_eq|assert_ne|debug_assert|debug_assert_eq|"
    r"debug_assert_ne|panic|unreachable|unimplemented|todo|compile_error)!\s*\("
)

# Matches SVG path data like "M12 4L18 10Z" or "m0,0c1,2..."
SVG_PATH_RE = re.compile(r"^\s*[Mm]\s*-?\d+(?:\.\d+)?[\s,]+-?\d+")

# Copy hygiene rules applied to extracted string literals.
RULES: tuple[tuple[str, re.Pattern[str], str], ...] = (
    (
        "internal-id",
        re.compile(r"\b(?:ADR|RFC)-\d+\b|\b(?:Issue|Spec|PR)\s*#\d+\b"),
        "internal tracking/decision ID must not appear in user-facing UI copy",
    ),
    (
        "milestone-tag",
        re.compile(r"\bM[0-4]\s*(?:[-–—~]\s*M[0-4]|Silent|Subtle|Standard|Semantic|Active)\b"),
        "internal milestone/tier code must not appear in user-facing UI copy",
    ),
    (
        "engineering-jargon-zh",
        re.compile(
            r"契约红线|覆盖率门禁|性能门禁|效能門禁|效能門檻|日志落盘|数据面|"
            r"交互假人|防扫过压测|局部脏区|交互验收|兜底渲染|加载门禁|门禁|落盘"
        ),
        "internal engineering jargon (Chinese) must not appear in user-facing UI copy",
    ),
    (
        "engineering-jargon-en",
        re.compile(
            r"\b(?:redline contract|contract guard|never emit mock widgets|"
            r"dogfood(?:ed|ing)?|performance gate|coverage gate|WidgetCatalogId|"
            r"F12 GPU Damage|anti-sweep stress test|Planned Roadmap Placeholder)\b",
            re.IGNORECASE,
        ),
        "internal engineering jargon (English) must not appear in user-facing UI copy",
    ),
    (
        "dev-placeholder",
        re.compile(r"\b(?:TODO|FIXME|XXX|HACK)\b"),
        "development placeholder marker must not appear in user-facing UI copy",
    ),
)


@dataclass(frozen=True)
class Violation:
    line_no: int
    rule_id: str
    match_text: str
    reason: str
    snippet: str


@dataclass(frozen=True)
class StringLiteral:
    line_no: int
    content: str
    is_raw: bool


def mask_cfg_test_lines(text: str) -> set[int]:
    """Return 1-based line numbers belonging to `#[cfg(test)]` blocks."""
    lines = text.splitlines()
    masked: set[int] = set()
    pending_cfg_test = False
    brace_depth: int | None = None

    for idx, line in enumerate(lines):
        line_no = idx + 1
        stripped = line.strip()
        if brace_depth is not None:
            brace_depth += line.count("{") - line.count("}")
            if brace_depth <= 0:
                brace_depth = None
            masked.add(line_no)
            continue

        if pending_cfg_test:
            masked.add(line_no)
            if not stripped or stripped.startswith("#["):
                continue
            if "{" in line:
                net = line.count("{") - line.count("}")
                pending_cfg_test = False
                if net > 0:
                    brace_depth = net
            elif ";" in line:
                pending_cfg_test = False
            continue

        m = CFG_TEST_RE.search(line)
        if m:
            masked.add(line_no)
            remainder = line[m.end() :]
            if "{" in remainder:
                net = remainder.count("{") - remainder.count("}")
                if net > 0:
                    brace_depth = net
            elif ";" in remainder:
                pass
            else:
                pending_cfg_test = True

    return masked


def extract_string_literals(text: str) -> list[StringLiteral]:
    """Extract Rust normal and raw string literals while skipping comments and char literals."""
    literals: list[StringLiteral] = []
    i = 0
    n = len(text)
    line_no = 1
    block_depth = 0

    while i < n:
        ch = text[i]
        nxt = text[i + 1] if i + 1 < n else ""

        if block_depth > 0:
            if ch == "/" and nxt == "*":
                block_depth += 1
                i += 2
            elif ch == "*" and nxt == "/":
                block_depth -= 1
                i += 2
            else:
                if ch == "\n":
                    line_no += 1
                i += 1
            continue

        if ch == "/" and nxt == "/":
            while i < n and text[i] != "\n":
                i += 1
            continue

        if ch == "/" and nxt == "*":
            block_depth = 1
            i += 2
            continue

        # Raw string literal: r"..." or r#"..."# (skip br"..." byte strings)
        if ch == "r" and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            j = i + 1
            while j < n and text[j] == "#":
                j += 1
            if j < n and text[j] == '"':
                hashes = j - (i + 1)
                closing = '"' + ("#" * hashes)
                start_line = line_no
                i = j + 1
                buf: list[str] = []
                while i < n:
                    if text.startswith(closing, i):
                        i += len(closing)
                        break
                    c = text[i]
                    if c == "\n":
                        line_no += 1
                    buf.append(c)
                    i += 1
                literals.append(StringLiteral(start_line, "".join(buf), True))
                continue

        # Normal string literal "..."
        if ch == '"':
            start_line = line_no
            i += 1
            buf = []
            while i < n:
                c = text[i]
                if c == "\\" and i + 1 < n:
                    nxt_c = text[i + 1]
                    if nxt_c == "\n":
                        line_no += 1
                    buf.append(c)
                    buf.append(nxt_c)
                    i += 2
                elif c == '"':
                    i += 1
                    break
                else:
                    if c == "\n":
                        line_no += 1
                    buf.append(c)
                    i += 1
            literals.append(StringLiteral(start_line, "".join(buf), False))
            continue

        # Char literal
        if ch == "'":
            if i + 2 < n and text[i + 1] == "\\":
                k = i + 2
                while k < n and k < i + 8 and text[k] != "'" and text[k] != "\n":
                    k += 1
                if k < n and text[k] == "'":
                    i = k + 1
                    continue
            elif i + 2 < n and text[i + 2] == "'" and text[i + 1] != "\n":
                i += 3
                continue

        if ch == "\n":
            line_no += 1
        i += 1

    return literals


def scan_text(rel_posix: str, text: str) -> list[Violation]:
    if rel_posix in EXCLUDED_FILES:
        return []

    raw_lines = text.splitlines()
    test_lines = mask_cfg_test_lines(text)
    violations: list[Violation] = []

    for lit in extract_string_literals(text):
        line_no = lit.line_no
        if line_no in test_lines:
            continue
        raw_line = raw_lines[line_no - 1] if 0 <= line_no - 1 < len(raw_lines) else ""
        if EXEMPTION_MARKER in raw_line:
            continue
        if NON_UI_MACRO_LINE_RE.search(raw_line):
            continue
        # Skip multi-line macro invocation checks when a recent line opens a log/assert macro.
        prev_window = raw_lines[max(0, line_no - 3) : line_no - 1]
        if any(NON_UI_MACRO_LINE_RE.search(prev) for prev in prev_window):
            continue
        if not lit.content.strip():
            continue
        if SVG_PATH_RE.match(lit.content):
            continue
        # Skip Rust code-sample raw strings shown in showcase source snippets.
        if lit.is_raw and ("\n" in lit.content or "::" in lit.content):
            continue

        snippet = raw_line.strip()
        for rule_id, pattern, reason in RULES:
            m = pattern.search(lit.content)
            if m:
                violations.append(
                    Violation(
                        line_no=line_no,
                        rule_id=rule_id,
                        match_text=m.group(0),
                        reason=reason,
                        snippet=snippet,
                    )
                )

    violations.sort(key=lambda v: (v.line_no, v.rule_id))
    return violations


def scan_toml_text(rel_posix: str, text: str) -> list[Violation]:
    """Scan string values in TOML locale catalogs, skipping `#` comments and exempt lines."""
    if rel_posix in EXCLUDED_FILES:
        return []

    violations: list[Violation] = []
    for line_no, raw_line in enumerate(text.splitlines(), start=1):
        stripped = raw_line.strip()
        if not stripped or stripped.startswith("#") or stripped.startswith("["):
            continue
        if EXEMPTION_MARKER in raw_line:
            continue
        # Only inspect the value side after the first `=`.
        eq_idx = raw_line.find("=")
        if eq_idx == -1:
            continue
        value_part = raw_line[eq_idx + 1 :]
        # Strip trailing unquoted `# comment` conservatively by reading quoted literals.
        for m in re.finditer(r'"((?:\\.|[^"\\])*)"|\'([^\']*)\'', value_part):
            content = m.group(1) if m.group(1) is not None else (m.group(2) or "")
            if not content.strip() or SVG_PATH_RE.match(content):
                continue
            for rule_id, pattern, reason in RULES:
                hit = pattern.search(content)
                if hit:
                    violations.append(
                        Violation(
                            line_no=line_no,
                            rule_id=rule_id,
                            match_text=hit.group(0),
                            reason=reason,
                            snippet=stripped,
                        )
                    )

    violations.sort(key=lambda v: (v.line_no, v.rule_id))
    return violations


def scan_file(path: pathlib.Path) -> list[Violation]:
    rel_posix = path.relative_to(ROOT).as_posix()
    text = path.read_text(encoding="utf-8", errors="ignore")
    if path.suffix == ".toml":
        return scan_toml_text(rel_posix, text)
    return scan_text(rel_posix, text)


def iter_target_files() -> list[pathlib.Path]:
    seen: set[pathlib.Path] = set()
    files: list[pathlib.Path] = []
    for d in SCAN_DIRS:
        base = ROOT / d
        if not base.is_dir():
            continue
        for p in sorted(base.rglob("*.rs")):
            if p not in seen:
                seen.add(p)
                files.append(p)
    for rel in SCAN_FILES:
        p = ROOT / rel
        if p.is_file() and p not in seen:
            seen.add(p)
            files.append(p)
    for d in LOCALE_DIRS:
        base = ROOT / d
        if not base.is_dir():
            continue
        for p in sorted(base.rglob("*.toml")):
            if p not in seen:
                seen.add(p)
                files.append(p)
    return sorted(files)


def run_self_tests() -> int:
    bad_samples = (
        ('let s = "Icon Motion (ADR-0134)";', "internal-id"),
        ('let s = "See Issue #123 for details";', "internal-id"),
        ('let s = "M0-M4 Restraint Matrix";', "milestone-tag"),
        ('let s = "性能门禁健康与目标档位";', "engineering-jargon-zh"),
        ('let s = "运行日志级别与日志落盘";', "engineering-jargon-zh"),
        ('let s = "契约红线：不伪造交互假人";', "engineering-jargon-zh"),
        ('let s = "Click to inspect redline contract.";', "engineering-jargon-en"),
        ('let s = "dogfooded by this app";', "engineering-jargon-en"),
        ('let s = "isolated from WidgetCatalogId coverage";', "engineering-jargon-en"),
        ('let s = "TODO: finish this label";', "dev-placeholder"),
    )
    for src, expected_rule in bad_samples:
        hits = scan_text("apps/showcase/src/pages/demo.rs", src)
        assert any(h.rule_id == expected_rule for h in hits), (
            f"Expected rule {expected_rule} for {src!r}, got {hits}"
        )

    good_sample = """
// ADR-0134 comment is ignored
fn demo() {
    let ok = "性能状态与目标档位";
    let ok2 = "Planned · Coming Soon";
    let svg = "M12 4L18 10Z";
    tracing::info!("ADR-0134 performance gate check");
    assert_eq!(ok, "TODO");
    let exempt = "ADR-0134"; // ui-copy-ok: intentional demo string
    let code = r#"// ADR-0134 snippet
let x = WidgetCatalogId::Button;"#;
    let _ = (ok, ok2, svg, exempt, code);
}

#[cfg(test)]
mod tests {
    fn t() {
        let _ = "ADR-0134 契约红线 dogfooded";
    }
}
"""
    hits = scan_text("apps/showcase/src/pages/demo.rs", good_sample)
    assert len(hits) == 0, f"Expected 0 hits for good sample, got {hits}"

    assert len(scan_text("apps/showcase/src/parity.rs", 'let s = "ADR-0134";')) == 0

    toml_bad = 'title = "Check ADR-0134"\n# ADR-0134 comment ignored\nok = "Settings"\n'
    toml_hits = scan_toml_text("crates/unbound-settings/locales/en-US.toml", toml_bad)
    assert len(toml_hits) == 1 and toml_hits[0].rule_id == "internal-id", f"Unexpected TOML hits: {toml_hits}"
    assert len(scan_toml_text("crates/unbound-settings/locales/en-US.toml", 'title = "ADR-0134" # ui-copy-ok: intentional')) == 0

    print("check_ui_copy_hygiene self-tests: OK (all rules and exclusions verified).")
    return 0


def main() -> int:
    if "--self-test" in sys.argv[1:]:
        return run_self_tests()

    target_files = iter_target_files()
    if not target_files:
        print("ERROR: no target files found for UI copy hygiene check.", file=sys.stderr)
        return 1

    total_errors = 0
    for src_file in target_files:
        rel = src_file.relative_to(ROOT).as_posix()
        for hit in scan_file(src_file):
            print(
                f"ERROR: UI copy hygiene violation [{hit.rule_id}] "
                f"at {rel}:{hit.line_no}: matched `{hit.match_text}` — {hit.reason}\n"
                f"       {hit.snippet}"
            )
            total_errors += 1

    if total_errors > 0:
        print(f"\ncheck_ui_copy_hygiene failed with {total_errors} violation(s).")
        return 1

    print(
        f"check_ui_copy_hygiene: OK "
        f"({len(target_files)} Rust/TOML files checked, 0 violations)."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
