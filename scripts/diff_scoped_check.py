#!/usr/bin/env python3
"""Diff-scoped formatting and clippy checks relative to a Git base ref.

Provides two subcommands:
- `fmt-diff`: runs `rustfmt --skip-children --check` (or `--fix`) only on `.rs`
  files changed or added relative to `--base` (default: `origin/main`).
- `clippy-changed`: runs `cargo clippy -p <crate>... --all-targets --all-features
  -- -D warnings` only for workspace packages owning changed files relative to
  `--base` (default: `origin/main`).
"""

from __future__ import annotations

import argparse
import pathlib
import re
import subprocess
import sys

# 仓库根目录
ROOT = pathlib.Path(__file__).resolve().parent.parent


def run_git(args: list[str]) -> list[str]:
    """Run a git command in the repository root and return non-empty output lines."""
    proc = subprocess.run(
        ["git", *args],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        return []
    return [line.strip() for line in proc.stdout.splitlines() if line.strip()]


def resolve_base_ref(base: str) -> str | None:
    """Verify whether the requested base Git ref exists locally."""
    proc = subprocess.run(
        ["git", "rev-parse", "--verify", "--quiet", f"{base}^{{commit}}"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode == 0:
        return base
    return None


def collect_changed_paths(base: str) -> list[pathlib.Path]:
    """Collect deduplicated existing file paths changed relative to `base`."""
    candidates: set[str] = set()
    resolved_base = resolve_base_ref(base)
    if resolved_base is not None:
        # 收集当前分支相对基准分支已提交的新增、复制、修改与重命名文件
        candidates.update(
            run_git(["diff", "--name-only", "--diff-filter=ACMR", f"{resolved_base}...HEAD"])
        )
    else:
        print(
            f"diff_scoped_check: warning: base ref '{base}' not found; "
            "falling back to working-tree and index changes only.",
            file=sys.stderr,
        )

    # 同步纳入暂存区、工作区未暂存改动与未跟踪的新文件
    candidates.update(run_git(["diff", "--name-only", "--diff-filter=ACMR"]))
    candidates.update(run_git(["diff", "--cached", "--name-only", "--diff-filter=ACMR"]))
    candidates.update(run_git(["ls-files", "--others", "--exclude-standard"]))

    existing: list[pathlib.Path] = []
    for rel in sorted(candidates):
        path = ROOT / rel
        if path.is_file():
            existing.append(path)
    return existing


def detect_workspace_edition() -> str:
    """Read `[workspace.package].edition` from the root `Cargo.toml`."""
    cargo_toml = ROOT / "Cargo.toml"
    if cargo_toml.is_file():
        text = cargo_toml.read_text(encoding="utf-8")
        match = re.search(r'(?m)^\s*edition\s*=\s*"(\d{4})"\s*$', text)
        if match:
            return match.group(1)
    return "2024"


def find_owning_package(path: pathlib.Path) -> str | None:
    """Walk upward from `path` to find the nearest Cargo package name."""
    cur = path.parent
    while True:
        manifest = cur / "Cargo.toml"
        if manifest.is_file():
            text = manifest.read_text(encoding="utf-8")
            # 仅匹配包含 [package] 段的 crate 清单，跳过根工作区清单
            pkg_section = re.search(r"(?ms)^\[package\]\s*(.*?)(?:^\[|\Z)", text)
            if pkg_section:
                name_match = re.search(
                    r'(?m)^\s*name\s*=\s*"([^"]+)"\s*$', pkg_section.group(1)
                )
                if name_match:
                    return name_match.group(1)
        if cur == ROOT or cur.parent == cur:
            return None
        cur = cur.parent


def cmd_fmt_diff(args: argparse.Namespace) -> int:
    """Check or format only changed `.rs` files using `rustfmt --skip-children`."""
    changed_rs = [p for p in collect_changed_paths(args.base) if p.suffix == ".rs"]
    if not changed_rs:
        print(f"fmt-diff: no changed .rs files relative to {args.base}.")
        return 0

    edition = args.edition or detect_workspace_edition()
    cmd = ["rustfmt", "--edition", edition, "--unstable-features", "--skip-children"]
    if not args.fix:
        cmd.append("--check")
    cmd.extend(str(p.relative_to(ROOT)) for p in changed_rs)

    if args.dry_run:
        print(" ".join(cmd))
        return 0

    print(f"fmt-diff: checking {len(changed_rs)} changed .rs file(s) (edition {edition})...")
    proc = subprocess.run(cmd, cwd=ROOT, check=False)
    return proc.returncode


def cmd_clippy_changed(args: argparse.Namespace) -> int:
    """Run `cargo clippy` only for workspace packages affected by changed files."""
    changed_paths = collect_changed_paths(args.base)
    packages: set[str] = set()
    for path in changed_paths:
        # 仅在涉及 Rust 源码、Cargo 清单或 build 脚本改动时触发对应包 clippy
        if path.suffix == ".rs" or path.name in ("Cargo.toml", "Cargo.lock"):
            pkg = find_owning_package(path)
            if pkg is not None:
                packages.add(pkg)

    sorted_packages = sorted(packages)
    if not sorted_packages:
        print(f"clippy-changed: no changed workspace crates relative to {args.base}.")
        return 0

    cargo_cmd: list[str] = ["cargo", "clippy"]
    for pkg in sorted_packages:
        cargo_cmd.extend(["-p", pkg])
    cargo_cmd.extend(["--all-targets", "--all-features"])
    if args.extra_args:
        cargo_cmd.extend(args.extra_args)
    cargo_cmd.extend(["--", "-D", "warnings"])

    cmd = ["bque", "run", "--", *cargo_cmd] if args.bque else cargo_cmd
    if args.dry_run:
        print(" ".join(cmd))
        return 0

    print(
        f"clippy-changed: running clippy for {len(sorted_packages)} package(s): "
        + ", ".join(sorted_packages)
    )
    proc = subprocess.run(cmd, cwd=ROOT, check=False)
    return proc.returncode


def parse_args(argv: list[str]) -> argparse.Namespace:
    """Parse CLI arguments for diff-scoped checks."""
    parser = argparse.ArgumentParser(
        description="Run diff-scoped rustfmt or clippy checks relative to a Git base ref."
    )
    sub = parser.add_subparsers(dest="command", required=True)

    fmt_parser = sub.add_parser(
        "fmt-diff",
        help="Run rustfmt --skip-children --check on changed .rs files.",
    )
    fmt_parser.add_argument(
        "--base",
        default="origin/main",
        help="Git base ref to diff against (default: origin/main).",
    )
    fmt_parser.add_argument(
        "--edition",
        default=None,
        help="Rust edition passed to rustfmt (defaults to workspace Cargo.toml).",
    )
    fmt_parser.add_argument(
        "--fix",
        action="store_true",
        help="Format changed .rs files in place instead of passing --check.",
    )
    fmt_parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Print the resolved rustfmt command without executing it.",
    )

    clippy_parser = sub.add_parser(
        "clippy-changed",
        help="Run cargo clippy only on workspace packages with changed files.",
    )
    clippy_parser.add_argument(
        "--base",
        default="origin/main",
        help="Git base ref to diff against (default: origin/main).",
    )
    clippy_parser.add_argument(
        "--bque",
        action="store_true",
        help="Wrap cargo clippy with `bque run --` (Windows queue integration).",
    )
    clippy_parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Print the resolved clippy command without executing it.",
    )
    clippy_parser.add_argument(
        "extra_args",
        nargs="*",
        help="Additional arguments forwarded to cargo clippy before `-- -D warnings`.",
    )

    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    if args.command == "fmt-diff":
        return cmd_fmt_diff(args)
    if args.command == "clippy-changed":
        return cmd_clippy_changed(args)
    return 2


if __name__ == "__main__":
    sys.exit(main())
