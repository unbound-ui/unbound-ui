#!/usr/bin/env python3
"""Static drift-prevention check for `.agents/skills/ui-design/references/L3-unbound-ui/`.

Validates:
1. `SKILL.md` stays within the 80-line lightweight router budget.
2. Required reference docs (including `references/visual-restraint-and-badges.md`)
   exist and every `references/*.md` file is routed from `SKILL.md`.
3. All local relative Markdown links and `<unbound-ui-root>/...` references
   resolve to existing files in this repository.
4. Every PascalCase control name referenced in `references/control-selection.md`
   and `references/visual-restraint-and-badges.md` exists in
   `WidgetCatalogId::winui3_name` inside `crates/unbound-widgets/src/canonical.rs`.
"""

from __future__ import annotations

import pathlib
import re
import sys

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
SKILL_DIR = REPO_ROOT / ".agents" / "skills" / "ui-design" / "references" / "L3-unbound-ui"
SKILL_MD = SKILL_DIR / "unbound-ui-design-guide.md"
REFERENCES_DIR = SKILL_DIR / "references"
CONTROL_SELECTION_MD = REFERENCES_DIR / "control-selection.md"
VISUAL_RESTRAINT_MD = REFERENCES_DIR / "visual-restraint-and-badges.md"
SETTINGS_PATTERNS_MD = (
    REPO_ROOT
    / ".agents"
    / "skills"
    / "ui-design"
    / "references"
    / "L2-scenarios"
    / "references"
    / "component-patterns.md"
)
CANONICAL_RS = REPO_ROOT / "crates" / "unbound-widgets" / "src" / "canonical.rs"

MAX_SKILL_LINES = 80

REQUIRED_REFERENCES = (
    CONTROL_SELECTION_MD,
    VISUAL_RESTRAINT_MD,
)

CONTROL_CHECK_DOCS = (
    CONTROL_SELECTION_MD,
    VISUAL_RESTRAINT_MD,
)

# Non-control PascalCase terms legitimately appearing in backticks inside reference docs
NON_CONTROL_TERMS = {
    "Accent",
    "Acrylic",
    "BadgeDesc",
    "Balanced",
    "Compact",
    "Ctrl",
    "Ctrl+K",
    "Ctrl+P",
    "Excel",
    "Fluent",
    "Mica",
    "OverflowStrategy",
    "PerfStatusBarItemDesc",
    "Ribbon",
    "ScrollPersistence",
    "ShieldDesc",
    "Solid",
    "Spacious",
    "WinUI",
}


def extract_canonical_controls(canonical_path: pathlib.Path) -> set[str]:
    text = canonical_path.read_text(encoding="utf-8")
    m_impl = re.search(r"impl WidgetCatalogId \{", text)
    if not m_impl:
        raise RuntimeError(f"Could not locate `impl WidgetCatalogId` in {canonical_path}")
    impl_tail = text[m_impl.start() :]
    m_fn = re.search(
        r"pub const fn winui3_name\(self\).*?match self \{(.*?)\n\s*\}",
        impl_tail,
        re.S,
    )
    if not m_fn:
        raise RuntimeError(f"Could not locate `winui3_name` match block in {canonical_path}")
    names = set(re.findall(r'Self::\w+\s*=>\s*"([^"]+)"', m_fn.group(1)))
    if not names:
        raise RuntimeError(f"Extracted 0 control names from {canonical_path}")
    return names


def check_skill_line_limit(errors: list[str]) -> None:
    if not SKILL_MD.is_file():
        errors.append(f"Missing skill router file: {SKILL_MD.relative_to(REPO_ROOT)}")
        return
    lines = SKILL_MD.read_text(encoding="utf-8").splitlines()
    if len(lines) > MAX_SKILL_LINES:
        errors.append(
            f"{SKILL_MD.relative_to(REPO_ROOT)} has {len(lines)} lines, "
            f"exceeding the {MAX_SKILL_LINES}-line lightweight router budget."
        )


def check_required_references_and_routing(errors: list[str]) -> None:
    for ref_path in REQUIRED_REFERENCES:
        if not ref_path.is_file():
            errors.append(
                f"Missing required design-guide reference: {ref_path.relative_to(REPO_ROOT)}"
            )

    if not SKILL_MD.is_file() or not REFERENCES_DIR.is_dir():
        return

    skill_text = SKILL_MD.read_text(encoding="utf-8")
    routed_targets = {
        match.group(1).strip().split("#", 1)[0]
        for match in re.finditer(r"\[[^\]]+\]\(([^)]+)\)", skill_text)
    }

    for ref_path in sorted(REFERENCES_DIR.glob("*.md")):
        rel_from_skill = ref_path.relative_to(SKILL_DIR).as_posix()
        if rel_from_skill not in routed_targets:
            errors.append(
                f"{SKILL_MD.relative_to(REPO_ROOT)} does not route reference `{rel_from_skill}`."
            )


def check_links(errors: list[str]) -> None:
    md_files = sorted(SKILL_DIR.rglob("*.md"))
    if not md_files:
        errors.append(f"No Markdown files found under {SKILL_DIR.relative_to(REPO_ROOT)}")
        return
    if SETTINGS_PATTERNS_MD.is_file():
        md_files.append(SETTINGS_PATTERNS_MD)

    md_link_re = re.compile(r"\[[^\]]+\]\(([^)]+)\)")
    root_ref_re = re.compile(r"`<unbound-ui-root>/([^`]+)`")

    for md_file in md_files:
        rel_md = md_file.relative_to(REPO_ROOT)
        text = md_file.read_text(encoding="utf-8")

        for match in md_link_re.finditer(text):
            target = match.group(1).strip()
            if target.startswith(("http://", "https://", "#", "mailto:")):
                continue
            target_path = target.split("#", 1)[0]
            resolved = (md_file.parent / target_path).resolve()
            if not resolved.exists():
                errors.append(f"{rel_md}: broken relative link `{target}`")

        for match in root_ref_re.finditer(text):
            sub_path = match.group(1).strip()
            if sub_path == "..." or "..." in sub_path:
                continue
            resolved = (REPO_ROOT / sub_path).resolve()
            if not resolved.exists():
                errors.append(
                    f"{rel_md}: broken <unbound-ui-root> reference `{sub_path}`"
                )


def check_control_names(errors: list[str]) -> None:
    canonical_controls = extract_canonical_controls(CANONICAL_RS)
    # Match inline code spans like `ToggleSwitch` or `StepBar / MorphingWizard`
    code_span_re = re.compile(r"`([^`\n]+)`")
    pascal_re = re.compile(
        r"^[A-Z][A-Za-z0-9]*(?:\s*/\s*[A-Z][A-Za-z0-9]*)*(?:\s+[A-Z][A-Za-z0-9]*)*$"
    )

    for doc_path in CONTROL_CHECK_DOCS:
        if not doc_path.is_file():
            errors.append(
                f"Missing control-checked reference: {doc_path.relative_to(REPO_ROOT)}"
            )
            continue

        text = doc_path.read_text(encoding="utf-8")
        unknown: set[str] = set()
        matched_controls: set[str] = set()

        for match in code_span_re.finditer(text):
            token = match.group(1).strip()
            if not token or token in NON_CONTROL_TERMS:
                continue
            # Ignore file paths, Rust paths, or pixel/keyboard literals
            if any(ch in token for ch in (".", "\\", "<", ">", "::", "(")):
                continue
            if token in canonical_controls:
                matched_controls.add(token)
                continue
            if pascal_re.match(token):
                unknown.add(token)

        if unknown:
            sorted_unknown = ", ".join(sorted(unknown))
            errors.append(
                f"{doc_path.relative_to(REPO_ROOT)} references control name(s) "
                f"not found in canonical.rs: {sorted_unknown}"
            )

        if not matched_controls:
            errors.append(
                f"{doc_path.relative_to(REPO_ROOT)} did not reference any "
                f"recognized canonical.rs controls."
            )


def main() -> int:
    errors: list[str] = []
    check_skill_line_limit(errors)
    check_required_references_and_routing(errors)
    check_links(errors)
    check_control_names(errors)

    if errors:
        print("ui-design (L3-unbound-ui) sync check FAILED:", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    canonical_count = len(extract_canonical_controls(CANONICAL_RS))
    skill_lines = len(SKILL_MD.read_text(encoding="utf-8").splitlines())
    ref_count = len(list(REFERENCES_DIR.glob("*.md")))
    print(
        f"ui-design (L3-unbound-ui) sync check PASSED "
        f"(SKILL.md: {skill_lines}/{MAX_SKILL_LINES} lines; "
        f"references routed: {ref_count}; "
        f"canonical.rs controls indexed: {canonical_count})."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
