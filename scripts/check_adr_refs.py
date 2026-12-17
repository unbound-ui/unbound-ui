#!/usr/bin/env python3
"""Zero-compile ADR reference guard for skills and GLOSSARY.md.

Scans `.agents/skills/**/SKILL.md` and `GLOSSARY.md` for `ADR-XXXX` references
and verifies that a matching `docs/adr/XXXX-*.md` document exists.
"""

from __future__ import annotations

import argparse
import re
import sys
import tempfile
from pathlib import Path

ADR_REF_RE = re.compile(r"\bADR-(\d{4})\b")
ADR_FILE_RE = re.compile(r"^(\d{4})-.+\.md$")


def collect_existing_adrs(root: Path) -> set[str]:
    adr_dir = root / "docs" / "adr"
    if not adr_dir.is_dir():
        return set()
    nums: set[str] = set()
    for entry in adr_dir.iterdir():
        if entry.is_file():
            m = ADR_FILE_RE.match(entry.name)
            if m:
                nums.add(m.group(1))
    return nums


def collect_target_files(root: Path) -> list[Path]:
    targets: list[Path] = []
    skills_dir = root / ".agents" / "skills"
    if skills_dir.is_dir():
        targets.extend(sorted(skills_dir.rglob("SKILL.md")))
    glossary = root / "GLOSSARY.md"
    if glossary.is_file():
        targets.append(glossary)
    return targets


def scan_repo(root: Path) -> tuple[int, int, list[str]]:
    existing_adrs = collect_existing_adrs(root)
    targets = collect_target_files(root)
    total_refs = 0
    violations: list[str] = []

    for path in targets:
        rel = path.relative_to(root).as_posix()
        text = path.read_text(encoding="utf-8")
        for lineno, line in enumerate(text.splitlines(), 1):
            for match in ADR_REF_RE.finditer(line):
                total_refs += 1
                num = match.group(1)
                if num not in existing_adrs:
                    violations.append(
                        f"{rel}:{lineno}: ADR-{num} -> missing docs/adr/{num}-*.md"
                    )

    return len(targets), total_refs, violations


def run_self_test() -> int:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / "docs" / "adr").mkdir(parents=True)
        (root / "docs" / "adr" / "0138-declarative-settings.md").write_text(
            "# ADR-0138\n", encoding="utf-8"
        )
        skill_dir = root / ".agents" / "skills" / "sample-skill"
        skill_dir.mkdir(parents=True)
        (skill_dir / "SKILL.md").write_text(
            "Valid ref ADR-0138 and missing ref ADR-9999.\n", encoding="utf-8"
        )
        (root / "GLOSSARY.md").write_text(
            "Glossary links ADR-0138 and broken ADR-0000.\n", encoding="utf-8"
        )

        files, refs, violations = scan_repo(root)
        assert files == 2, f"expected 2 files, got {files}"
        assert refs == 4, f"expected 4 refs, got {refs}"
        assert len(violations) == 2, f"expected 2 violations, got {violations}"
        assert any("ADR-9999" in v and "SKILL.md:1:" in v for v in violations), violations
        assert any("ADR-0000" in v and "GLOSSARY.md:1:" in v for v in violations), violations

    print("check_adr_refs self-test passed (2/2 cases).")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Verify ADR-XXXX references in .agents/skills/**/SKILL.md and GLOSSARY.md."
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

    files, refs, violations = scan_repo(args.root)
    if violations:
        print(
            f"ADR reference check failed ({len(violations)} missing across {files} files):",
            file=sys.stderr,
        )
        for v in violations:
            print(f"  - {v}", file=sys.stderr)
        return 1

    print(f"ADR reference check passed ({files} files, {refs} ADR references, 0 missing).")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
