#!/usr/bin/env python3
"""Zero-compile ratchet guard against new bare `#[allow(clippy::...)]` attributes.

Default limit for any unlisted non-test `.rs` file under `crates/` is 0.
Existing files are ratcheted at their current baseline so no new bare
`#[allow(clippy::...)]` can be introduced; prefer refactoring or
`#[expect(clippy::..., reason = "...")]`.
"""

from __future__ import annotations

import argparse
import re
import sys
import tempfile
from pathlib import Path

BARE_CLIPPY_ALLOW_RE = re.compile(r"^\s*#!?\[\s*allow\s*\([^)]*clippy::")
CFG_TEST_RE = re.compile(r"^\s*#\[cfg\(test\)\]")

# Ratchet baseline for pre-existing non-test files (may only decrease over time).
RATCHET_LIMITS: dict[str, int] = {
    "crates/unbound-app/src/control_plane/mod.rs": 1,
    "crates/unbound-app/src/devtools_host.rs": 1,
    "crates/unbound-app/src/view_builder/mod.rs": 2,
    "crates/unbound-app/src/workspace_shell.rs": 3,
    "crates/unbound-asset/src/video.rs": 1,
    "crates/unbound-backdrop/src/wallpaper.rs": 1,
    "crates/unbound-devtools/src/console_emit.rs": 6,
    "crates/unbound-devtools/src/exploded_hud.rs": 1,
    "crates/unbound-gpu/src/curve.rs": 2,
    "crates/unbound-gpu/src/data.rs": 2,
    "crates/unbound-gpu/src/device.rs": 1,
    "crates/unbound-gpu/src/frame.rs": 1,
    "crates/unbound-gpu/src/tile_atlas.rs": 3,
    "crates/unbound-gpu/src/video.rs": 5,
    "crates/unbound-platform/src/custom_cursor.rs": 1,
    "crates/unbound-platform/src/global_input.rs": 1,
    "crates/unbound-platform/src/linux_backend.rs": 1,
    "crates/unbound-platform/src/win32_window.rs": 1,
    "crates/unbound-settings/src/view/builtin_pages/updates.rs": 1,
    "crates/unbound-text/src/atlas.rs": 1,
    "crates/unbound-text/src/glyph.rs": 2,
    "crates/unbound-vector/src/svg_path.rs": 1,
    "crates/unbound-widgets/src/address_bar.rs": 3,
    "crates/unbound-widgets/src/alert.rs": 3,
    "crates/unbound-widgets/src/button.rs": 2,
    "crates/unbound-widgets/src/catalog.rs": 4,
    "crates/unbound-widgets/src/date_picker.rs": 3,
    "crates/unbound-widgets/src/draw_list.rs": 3,
    "crates/unbound-widgets/src/ergonomics.rs": 1,
    "crates/unbound-widgets/src/icon_renderer.rs": 1,
    "crates/unbound-widgets/src/media_transport_controls.rs": 1,
    "crates/unbound-widgets/src/minimap.rs": 1,
    "crates/unbound-widgets/src/navigation_view.rs": 2,
    "crates/unbound-widgets/src/performance_monitor/mod.rs": 3,
    "crates/unbound-widgets/src/primitive.rs": 10,
    "crates/unbound-widgets/src/radial_gauge.rs": 1,
    "crates/unbound-widgets/src/scroll.rs": 3,
    "crates/unbound-widgets/src/selectable_text.rs": 1,
    "crates/unbound-widgets/src/settings_preview_card.rs": 5,
    "crates/unbound-widgets/src/shell.rs": 1,
    "crates/unbound-widgets/src/tab_actions_flyout.rs": 1,
    "crates/unbound-widgets/src/tabs.rs": 1,
    "crates/unbound-widgets/src/vertical_tab_strip.rs": 2,
    "crates/unbound-widgets/src/workspace_chrome.rs": 1,
    "crates/unbound-workspace/src/history.rs": 1,
    "crates/unbound-workspace/src/spaces.rs": 3,
}


def is_test_path(rel_posix: str, filename: str) -> bool:
    return (
        "/tests/" in rel_posix
        or "/benches/" in rel_posix
        or "/examples/" in rel_posix
        or filename == "tests.rs"
        or filename.endswith("_tests.rs")
        or filename.endswith("_test.rs")
    )


def count_non_test_bare_allows(path: Path) -> list[tuple[int, str]]:
    hits: list[tuple[int, str]] = []
    in_cfg_test = False
    for lineno, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if CFG_TEST_RE.match(line):
            in_cfg_test = True
        if not in_cfg_test and BARE_CLIPPY_ALLOW_RE.match(line):
            hits.append((lineno, line.strip()))
    return hits


def scan_repo(
    root: Path,
    ratchet_limits: dict[str, int] | None = None,
) -> tuple[int, int, list[str]]:
    limits = RATCHET_LIMITS if ratchet_limits is None else ratchet_limits
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return 0, 0, []

    scanned = 0
    total_allows = 0
    violations: list[str] = []

    for path in sorted(crates_dir.rglob("*.rs")):
        rel = path.relative_to(root).as_posix()
        if is_test_path(rel, path.name):
            continue
        scanned += 1
        hits = count_non_test_bare_allows(path)
        count = len(hits)
        total_allows += count
        limit = limits.get(rel, 0)
        if count > limit:
            sample = ", ".join(f"L{ln}:{text}" for ln, text in hits[:3])
            violations.append(
                f"{rel}: found {count} bare #[allow(clippy::...)] (limit {limit}) [{sample}]"
            )

    return scanned, total_allows, violations


def run_self_test() -> int:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        src = root / "crates" / "demo" / "src"
        src.mkdir(parents=True)

        # 1. Unlisted file with #[expect(clippy::...)] + test-only #[allow] -> PASS
        (src / "clean.rs").write_text(
            '#[expect(clippy::too_many_arguments, reason = "ok")]\n'
            "fn f() {}\n\n"
            "#[cfg(test)]\n"
            "mod tests {\n"
            "    #[allow(clippy::too_many_arguments)]\n"
            "    fn t() {}\n"
            "}\n",
            encoding="utf-8",
        )
        # 2. Unlisted file with bare #[allow(clippy::...)] -> FAIL
        (src / "bad.rs").write_text(
            "#[allow(clippy::too_many_arguments)]\nfn g() {}\n",
            encoding="utf-8",
        )
        # 3. Ratcheted file within limit -> PASS
        (src / "ratchet_ok.rs").write_text(
            "#[allow(clippy::type_complexity)]\nfn h() {}\n",
            encoding="utf-8",
        )
        # 4. Ratcheted file exceeding limit -> FAIL
        (src / "ratchet_over.rs").write_text(
            "#[allow(clippy::type_complexity)]\nfn a() {}\n"
            "#[allow(clippy::too_many_arguments)]\nfn b() {}\n",
            encoding="utf-8",
        )

        custom_limits = {
            "crates/demo/src/ratchet_ok.rs": 1,
            "crates/demo/src/ratchet_over.rs": 1,
        }
        scanned, total, violations = scan_repo(root, ratchet_limits=custom_limits)
        assert scanned == 4, f"expected 4 scanned files, got {scanned}"
        assert total == 4, f"expected 4 allows, got {total}"
        assert len(violations) == 2, f"expected 2 violations, got {violations}"
        assert any("bad.rs" in v and "limit 0" in v for v in violations), violations
        assert any("ratchet_over.rs" in v and "limit 1" in v for v in violations), violations

    print("[bare-allow-ratchet] self-test passed (4 cases).")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Ratchet guard preventing new bare #[allow(clippy::...)] in non-test Rust files."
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
            f"[bare-allow-ratchet] FAILED ({len(violations)} file(s) exceeded limit). "
            'Use #[expect(clippy::..., reason = "...")] or refactor instead:',
            file=sys.stderr,
        )
        for v in violations:
            print(f"  - {v}", file=sys.stderr)
        return 1

    print(
        f"[bare-allow-ratchet] passed ({scanned} non-test Rust file(s), "
        f"{total} ratcheted bare clippy allow(s), 0 regressions)."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
