#!/usr/bin/env python3
"""Static gate preventing fragmented top-level integration test binaries.

Any crate or app that consolidates integration tests under
`tests/integration/main.rs` (and `crates/unbound-app` unconditionally) must not
add standalone `tests/*.rs` files at the `tests/` root, because each top-level
file compiles and links a separate test binary and severely degrades CI and
cold-build latency.
"""

from __future__ import annotations

import pathlib
import sys

# 仓库根目录
ROOT = pathlib.Path(__file__).resolve().parent.parent

# 强制要求单二进制集成测试入口的 crate（即使缺失 integration/main.rs 也必须拦截）
REQUIRED_CONSOLIDATED_TEST_DIRS = (
    pathlib.Path("crates/unbound-app/tests"),
)

# 允许保留独立顶层测试二进制的白名单（例如 justfile 显式通过 --test 调用的独立基准测试）
ALLOWED_TOP_LEVEL_TESTS = {
    pathlib.Path("crates/unbound-text/tests/text_render_baseline.rs"),
    pathlib.Path("crates/unbound-gpu/tests/vulkan_probe.rs"),
}


def collect_target_test_dirs() -> list[pathlib.Path]:
    """Collect all `tests/` directories subject to the single-binary gate."""
    targets: set[pathlib.Path] = set()
    for rel_dir in REQUIRED_CONSOLIDATED_TEST_DIRS:
        targets.add(ROOT / rel_dir)

    # 自动覆盖工作区中所有已采用 tests/integration/main.rs 布局的 crate 与 app
    for base_name in ("crates", "apps"):
        base = ROOT / base_name
        if not base.exists():
            continue
        for entry in sorted(base.iterdir()):
            tests_dir = entry / "tests"
            if (tests_dir / "integration" / "main.rs").is_file():
                targets.add(tests_dir)

    return sorted(targets)


def main() -> int:
    violations: list[str] = []
    target_dirs = collect_target_test_dirs()

    for tests_dir in target_dirs:
        rel_dir = tests_dir.relative_to(ROOT)
        entry_file = tests_dir / "integration" / "main.rs"
        if not entry_file.is_file():
            violations.append(
                f"ERROR: missing unified integration test entry: {entry_file.relative_to(ROOT)}"
            )
            continue

        # 扫描 tests/ 根目录下的直接 *.rs 文件
        for rs_file in sorted(tests_dir.glob("*.rs")):
            rel_file = rs_file.relative_to(ROOT)
            if rel_file in ALLOWED_TOP_LEVEL_TESTS:
                continue
            violations.append(
                f"ERROR: standalone top-level integration test file is forbidden: {rel_file}\n"
                f"       Move it into {rel_dir / 'integration'}/ and register `mod {rs_file.stem};` "
                f"in {entry_file.relative_to(ROOT)}."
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
