#!/usr/bin/env python3
"""Zero-compile facade public API re-export closure guard for `crates/unbound-ui`.

Verifies that every sub-crate type (`unbound_*::...`) appearing in a public
function signature across `crates/unbound-ui/src/**/*.rs` (excluding
`#[cfg(test)]`) is re-exported at the top-level `crates/unbound-ui/src/lib.rs`
facade so external consumers importing solely from `unbound_ui::*` never hit
un-nameable parameter or return types.
"""

from __future__ import annotations

import argparse
import re
import sys
import tempfile
from pathlib import Path

CFG_TEST_RE = re.compile(r"^\s*#\[cfg\(test\)\]", re.MULTILINE)
PUB_USE_RE = re.compile(r"pub\s+use\s+(.*?);", re.DOTALL)
LOCAL_PUB_TYPE_RE = re.compile(
    r"^\s*pub\s+(?:struct|enum|trait|type)\s+([A-Z][A-Za-z0-9_]*)", re.MULTILINE
)
SUBCRATE_USE_RE = re.compile(
    r"^\s*(?:pub\s+)?use\s+(unbound_[a-z0-9_]+)::(.*?);", re.MULTILINE | re.DOTALL
)
INLINE_PATH_RE = re.compile(
    r"\b(unbound_[a-z0-9_]+)::(?:[a-z0-9_]+::)*([A-Z][A-Za-z0-9_]*)\b"
)
PUB_FN_RE = re.compile(
    r"\bpub\s+(?:async\s+)?(?:const\s+)?(?:unsafe\s+)?fn\s+([a-zA-Z0-9_]+)\s*"
    r"(?:<[^>]*>)?\s*\((.*?)\)(?:\s*->\s*([^{;]+?))?(?:\s*where\s+[^{;]+?)?\s*[{;]",
    re.DOTALL,
)
PASCAL_IDENT_RE = re.compile(r"\b([A-Z][A-Za-z0-9_]*)\b")
ALIAS_RE = re.compile(r"\bas\s+([A-Za-z_][A-Za-z0-9_]*)")


CFG_TEST_INLINE_MOD_RE = re.compile(r"^\s*#\[cfg\(test\)\]\s*(?:pub\s+)?mod\s+[a-zA-Z0-9_]+\s*\{", re.MULTILINE)
CFG_TEST_DECL_RE = re.compile(r"^\s*#\[cfg\(test\)\]\s*(?:pub\s+)?mod\s+[a-zA-Z0-9_]+\s*;", re.MULTILINE)


def strip_cfg_test(text: str) -> str:
    text = CFG_TEST_DECL_RE.sub("", text)
    m = CFG_TEST_INLINE_MOD_RE.search(text)
    return text[: m.start()] if m else text


def strip_line_comments(text: str) -> str:
    return re.sub(r"//.*", "", text)


WILDCARD_CRATE_RE = re.compile(r"\b(unbound_[a-z0-9_]+)::\*")


def collect_exported_symbols(src_dir: Path) -> tuple[set[str], set[str]]:
    lib_rs = src_dir / "lib.rs"
    if not lib_rs.is_file():
        return set(), set()

    exported: set[str] = set()
    wildcard_crates: set[str] = set()

    for path in sorted(src_dir.rglob("*.rs")):
        text = strip_cfg_test(path.read_text(encoding="utf-8"))
        for m in PUB_USE_RE.finditer(text):
            body = strip_line_comments(m.group(1))
            for wc in WILDCARD_CRATE_RE.findall(body):
                wildcard_crates.add(wc)
            for alias in ALIAS_RE.findall(body):
                exported.add(alias)
            for ident in PASCAL_IDENT_RE.findall(body):
                exported.add(ident)
        for m in LOCAL_PUB_TYPE_RE.finditer(text):
            exported.add(m.group(1))

    return exported, wildcard_crates


def scan_facade(root: Path) -> tuple[int, int, list[str]]:
    src_dir = root / "crates" / "unbound-ui" / "src"
    if not src_dir.is_dir():
        return 0, 0, []

    exported, wildcard_crates = collect_exported_symbols(src_dir)
    scanned_files = 0
    scanned_fns = 0
    missing: dict[tuple[str, str], list[str]] = {}

    for path in sorted(src_dir.rglob("*.rs")):
        if path.name == "lib.rs":
            continue
        scanned_files += 1
        rel = path.relative_to(src_dir).as_posix()
        text = strip_cfg_test(path.read_text(encoding="utf-8"))

        imported: dict[str, str] = {}
        for m in SUBCRATE_USE_RE.finditer(text):
            crate = m.group(1)
            body = strip_line_comments(m.group(2))
            for ident in PASCAL_IDENT_RE.findall(body):
                imported[ident] = crate

        for fn_m in PUB_FN_RE.finditer(text):
            scanned_fns += 1
            fn_name = fn_m.group(1)
            sig = fn_m.group(2) + " " + (fn_m.group(3) or "")
            for cm in INLINE_PATH_RE.finditer(sig):
                crate, ty = cm.group(1), cm.group(2)
                if crate not in wildcard_crates and ty not in exported:
                    missing.setdefault((crate, ty), []).append(f"{rel}:{fn_name}")
            for ident in PASCAL_IDENT_RE.findall(sig):
                if (
                    ident in imported
                    and imported[ident] not in wildcard_crates
                    and ident not in exported
                ):
                    missing.setdefault((imported[ident], ident), []).append(
                        f"{rel}:{fn_name}"
                    )

    violations = [
        f"{crate}::{ty} (referenced by {', '.join(sites[:3])})"
        for (crate, ty), sites in sorted(missing.items())
    ]
    return scanned_files, scanned_fns, violations


def run_self_test() -> int:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        src = root / "crates" / "unbound-ui" / "src"
        src.mkdir(parents=True)

        (src / "lib.rs").write_text(
            "pub mod app;\n"
            "pub mod widgets { pub use unbound_widgets::*; }\n"
            "pub use unbound_math::Color;\n",
            encoding="utf-8",
        )
        (src / "app.rs").write_text(
            "use unbound_math::Color;\n"
            "use unbound_widgets::WidgetToken;\n"
            "use unbound_icons::MissingIconType;\n\n"
            "pub fn ok_fn(_c: Color, _w: WidgetToken) {}\n"
            "pub fn bad_imported(_i: MissingIconType) {}\n"
            "pub fn bad_inline(_x: unbound_layout::MissingLayoutType) {}\n\n"
            "#[cfg(test)]\n"
            "mod tests {\n"
            "    pub fn ignored_in_test(_x: unbound_gpu::TestOnlyType) {}\n"
            "}\n",
            encoding="utf-8",
        )

        files, fns, violations = scan_facade(root)
        assert files == 1, f"expected 1 file, got {files}"
        assert fns == 3, f"expected 3 pub fns, got {fns}"
        assert len(violations) == 2, f"expected 2 violations, got {violations}"
        assert any("unbound_icons::MissingIconType" in v for v in violations), violations
        assert any("unbound_layout::MissingLayoutType" in v for v in violations), violations

    print("[facade-reexports] self-test passed (2 cases).")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Verify all sub-crate types in unbound-ui pub fn signatures are re-exported."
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

    files, fns, violations = scan_facade(args.root)
    if violations:
        print(
            f"[facade-reexports] FAILED ({len(violations)} un-re-exported sub-crate type(s) "
            f"across {files} facade file(s), {fns} pub fn(s)). "
            "Re-export them from crates/unbound-ui/src/lib.rs:",
            file=sys.stderr,
        )
        for v in violations:
            print(f"  - {v}", file=sys.stderr)
        return 1

    print(
        f"[facade-reexports] passed ({files} facade file(s), {fns} pub fn(s), 0 missing re-exports)."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
