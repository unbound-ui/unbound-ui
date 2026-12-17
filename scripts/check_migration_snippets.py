#!/usr/bin/env python3
"""Zero-compile Rust snippet symbol/method gate for `docs/migrations/*.md`.

Scans fenced ```rust``` code blocks in migration ledgers (ignoring `// Before`
sections so historical removed-API examples do not produce false positives) and
verifies that every `Type::method(...)` associated function call targeting a
workspace `pub` type resolves to an actual `pub fn` on that type in
`crates/*/src/**/*.rs`.
"""

from __future__ import annotations

import argparse
import re
import sys
import tempfile
from pathlib import Path

RUST_BLOCK_RE = re.compile(r"```rust\s*\n(.*?)```", re.DOTALL)
TYPE_DECL_RE = re.compile(r"\bpub\s+(?:struct|enum|trait|type)\s+([A-Z][A-Za-z0-9_]*)\b")
IMPL_HEADER_RE = re.compile(
    r"\bimpl(?:<[^>]*>)?\s+(?:[A-Za-z0-9_:<>]+\s+for\s+)?"
    r"(?:[a-z0-9_]+::)*([A-Z][A-Za-z0-9_]*)(?:<[^>]*>)?\s*(?:where[^{]*)?\{",
    re.DOTALL,
)
PUB_FN_RE = re.compile(
    r"\bpub(?:\s*\([^)]*\))?\s+(?:async\s+)?(?:const\s+)?(?:unsafe\s+)?fn\s+([a-z][a-z0-9_]*)\b"
)
ASSOC_CALL_RE = re.compile(
    r"\b([A-Z][A-Za-z0-9_]*)::([a-z][a-z0-9_]*)\s*(?:::<[^>]*>)?\s*\("
)
BEFORE_MARKER_RE = re.compile(r"^//\s*Before\b", re.IGNORECASE)
AFTER_MARKER_RE = re.compile(r"^//\s*After\b", re.IGNORECASE)

STD_TYPES_IGNORE: frozenset[str] = frozenset(
    {
        "Arc",
        "BTreeMap",
        "Box",
        "BufReader",
        "Cell",
        "Command",
        "Cow",
        "Default",
        "Duration",
        "File",
        "From",
        "HashMap",
        "HashSet",
        "Instant",
        "Into",
        "Mutex",
        "OnceLock",
        "Option",
        "Path",
        "PathBuf",
        "Pin",
        "Rc",
        "RefCell",
        "Result",
        "RwLock",
        "String",
        "SystemTime",
        "Vec",
    }
)
TRAIT_METHODS_ALLOW: frozenset[str] = frozenset(
    {
        "clone",
        "default",
        "from",
        "into",
        "try_from",
        "try_into",
    }
)


def _strip_comments_and_strings(text: str) -> str:
    """Fast comment/string stripper for brace-balanced `impl` scanning."""
    out: list[str] = []
    i = 0
    n = len(text)
    block_depth = 0
    in_string = False
    raw_hashes: int | None = None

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
                    out.append("\n")
                i += 1
            continue

        if raw_hashes is not None:
            if ch == '"':
                end_idx = i + 1 + raw_hashes
                if end_idx <= n and text[i + 1 : end_idx] == "#" * raw_hashes:
                    raw_hashes = None
                    i = end_idx
                    continue
            if ch == "\n":
                out.append("\n")
            i += 1
            continue

        if in_string:
            if ch == "\\" and i + 1 < n:
                if text[i + 1] == "\n":
                    out.append("\n")
                i += 2
            elif ch == '"':
                in_string = False
                i += 1
            else:
                if ch == "\n":
                    out.append("\n")
                i += 1
            continue

        if ch == "/" and nxt == "/":
            nl = text.find("\n", i)
            if nl == -1:
                break
            out.append("\n")
            i = nl + 1
            continue
        if ch == "/" and nxt == "*":
            block_depth += 1
            i += 2
            continue
        if ch == "r" and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            j = i + 1
            hashes = 0
            while j < n and text[j] == "#":
                hashes += 1
                j += 1
            if j < n and text[j] == '"':
                raw_hashes = hashes
                i = j + 1
                continue
        if ch == '"':
            in_string = True
            i += 1
            continue

        out.append(ch)
        i += 1
    return "".join(out)


def index_workspace_types(root: Path) -> tuple[set[str], dict[str, set[str]]]:
    pub_types: set[str] = set()
    type_methods: dict[str, set[str]] = {}
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return pub_types, type_methods

    for path in sorted(crates_dir.glob("*/src/**/*.rs")):
        cleaned = _strip_comments_and_strings(path.read_text(encoding="utf-8"))
        for m in TYPE_DECL_RE.finditer(cleaned):
            pub_types.add(m.group(1))
        for m in IMPL_HEADER_RE.finditer(cleaned):
            ty = m.group(1)
            start = m.end()
            depth = 1
            i = start
            n = len(cleaned)
            while i < n and depth > 0:
                if cleaned[i] == "{":
                    depth += 1
                elif cleaned[i] == "}":
                    depth -= 1
                i += 1
            body = cleaned[start:i]
            methods = type_methods.setdefault(ty, set())
            for fm in PUB_FN_RE.finditer(body):
                methods.add(fm.group(1))

    return pub_types, type_methods


def extract_after_code(block: str) -> str:
    """Keep standalone and `// After` lines; skip `// Before` historical lines."""
    in_before = False
    kept: list[str] = []
    for line in block.splitlines():
        s = line.strip()
        if BEFORE_MARKER_RE.match(s):
            in_before = True
            kept.append("")
            continue
        if AFTER_MARKER_RE.match(s):
            in_before = False
            kept.append("")
            continue
        kept.append("" if in_before else line)
    return "\n".join(kept)


def scan_migrations(root: Path) -> tuple[int, int, list[str]]:
    mig_dir = root / "docs" / "migrations"
    if not mig_dir.is_dir():
        return 0, 0, []

    pub_types, type_methods = index_workspace_types(root)
    files_scanned = 0
    calls_checked = 0
    violations: list[str] = []

    for path in sorted(mig_dir.glob("*.md")):
        files_scanned += 1
        rel = path.relative_to(root).as_posix()
        text = path.read_text(encoding="utf-8")
        for bm in RUST_BLOCK_RE.finditer(text):
            block_start_line = text.count("\n", 0, bm.start()) + 2
            after_code = extract_after_code(bm.group(1))
            cleaned = _strip_comments_and_strings(after_code)
            for cm in ASSOC_CALL_RE.finditer(cleaned):
                ty, method = cm.group(1), cm.group(2)
                if ty in STD_TYPES_IGNORE or ty not in pub_types:
                    continue
                calls_checked += 1
                if method in TRAIT_METHODS_ALLOW:
                    continue
                if method not in type_methods.get(ty, set()):
                    rel_line = cleaned.count("\n", 0, cm.start())
                    line_no = block_start_line + rel_line
                    violations.append(
                        f"{rel}:{line_no}: `{ty}::{method}(...)` has no matching `pub fn {method}` on `{ty}`"
                    )

    return files_scanned, calls_checked, violations


def run_self_test() -> int:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        src = root / "crates" / "demo" / "src"
        src.mkdir(parents=True)
        (src / "lib.rs").write_text(
            "pub struct DragGuardSession;\n"
            "impl DragGuardSession {\n"
            "    pub fn with_config() -> Self { Self }\n"
            "}\n",
            encoding="utf-8",
        )
        mig = root / "docs" / "migrations"
        mig.mkdir(parents=True)
        (mig / "2026-12-17-demo.md").write_text(
            "```rust\n"
            "// Before\n"
            "let _ = DragGuardSession::removed_old_ctor();\n"
            "\n"
            "// After\n"
            "let _ = DragGuardSession::with_config();\n"
            "let _ = DragGuardSession::new();\n"
            "```\n",
            encoding="utf-8",
        )

        files, calls, violations = scan_migrations(root)
        assert files == 1, f"expected 1 file, got {files}"
        assert calls == 2, f"expected 2 After calls checked, got {calls}"
        assert len(violations) == 1, f"expected 1 violation, got {violations}"
        assert "DragGuardSession::new" in violations[0], violations

    print("[migration-snippets] self-test passed (2 cases).")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Verify Type::method() calls in docs/migrations/*.md Rust snippets."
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

    files, calls, violations = scan_migrations(args.root)
    if violations:
        print(
            f"[migration-snippets] FAILED ({len(violations)} drifted symbol(s) across "
            f"{files} migration file(s), {calls} checked call(s)):",
            file=sys.stderr,
        )
        for v in violations:
            print(f"  - {v}", file=sys.stderr)
        return 1

    print(
        f"[migration-snippets] passed ({files} migration file(s), "
        f"{calls} Type::method() call(s), 0 drifts)."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
