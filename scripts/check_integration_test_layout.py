#!/usr/bin/env python3
"""Static gate preventing fragmented top-level integration test binaries.

Any crate or app that consolidates integration tests under
`tests/integration/main.rs` or sharded `tests/integration_*/main.rs`
(and `crates/unbound-app` unconditionally) must not add standalone `tests/*.rs`
files at the `tests/` root, because each top-level file compiles and links a
separate test binary and severely degrades CI and cold-build latency.
"""

from __future__ import annotations

import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

# Crates that must always use consolidated integration test layout
REQUIRED_CONSOLIDATED_TEST_DIRS = (
    pathlib.Path("crates/unbound-app/tests"),
)

# Standalone top-level test binaries explicitly allowlisted
ALLOWED_TOP_LEVEL_TESTS = {
    pathlib.Path("crates/unbound-text/tests/text_render_baseline.rs"),
    pathlib.Path("crates/unbound-gpu/tests/vulkan_probe.rs"),
}

MAX_SHARDS_PER_CRATE = 6


def find_integration_entries(tests_dir: pathlib.Path) -> list[pathlib.Path]:
    """Return all consolidated integration entry files under `tests_dir`."""
    entries: list[pathlib.Path] = []
    single = tests_dir / "integration" / "main.rs"
    if single.is_file():
        entries.append(single)
    for shard_main in sorted(tests_dir.glob("integration_*/main.rs")):
        if shard_main.is_file():
            entries.append(shard_main)
    return entries


def collect_target_test_dirs() -> list[pathlib.Path]:
    """Collect all `tests/` directories subject to the consolidated layout gate."""
    targets: set[pathlib.Path] = set()
    for rel_dir in REQUIRED_CONSOLIDATED_TEST_DIRS:
        targets.add(ROOT / rel_dir)

    for base_name in ("crates", "apps"):
        base = ROOT / base_name
        if not base.exists():
            continue
        for entry in sorted(base.iterdir()):
            tests_dir = entry / "tests"
            if find_integration_entries(tests_dir):
                targets.add(tests_dir)

    return sorted(targets)


def main() -> int:
    violations: list[str] = []
    target_dirs = collect_target_test_dirs()

    for tests_dir in target_dirs:
        rel_dir = tests_dir.relative_to(ROOT)
        entries = find_integration_entries(tests_dir)
        if not entries:
            violations.append(
                f"ERROR: missing consolidated integration test entry under {rel_dir} "
                f"(expected `integration/main.rs` or `integration_*/main.rs`)."
            )
            continue

        if len(entries) > MAX_SHARDS_PER_CRATE:
            violations.append(
                f"ERROR: too many integration test shards under {rel_dir}: "
                f"{len(entries)} > {MAX_SHARDS_PER_CRATE}."
            )

        for rs_file in sorted(tests_dir.glob("*.rs")):
            rel_file = rs_file.relative_to(ROOT)
            if rel_file in ALLOWED_TOP_LEVEL_TESTS:
                continue
            violations.append(
                f"ERROR: standalone top-level integration test file is forbidden: {rel_file}\n"
                f"       Move it into one of {[str(e.parent.relative_to(ROOT)) for e in entries]} "
                f"and register `mod {rs_file.stem};` in its `main.rs`."
            )

    if violations:
        for msg in violations:
            print(msg)
        print(
            f"\ncheck_integration_test_layout failed with {len(violations)} violation(s)."
        )
        return 1

    print(
        f"check_integration_test_layout: OK "
        f"({len(target_dirs)} consolidated test suites checked, 0 violations)."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
