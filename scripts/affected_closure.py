#!/usr/bin/env python3
"""Compute the reverse-dependency crate closure for changed workspace files.

Parses root `Cargo.toml` workspace members and each member's `Cargo.toml`
dependencies, maps changed files relative to `--base` (default: `origin/main`)
to their owning crates, computes the transitive reverse-dependency closure, and
prints or runs:
- `cargo nextest run --no-tests=fail --lib --tests -p <crate>...`
- `cargo check -p showcase --bin showcase` (when `showcase` is in the closure)
"""

from __future__ import annotations

import argparse
from collections import deque
import pathlib
import subprocess
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent

# 仅聚合第三方依赖特性的 hakari 占位 crate，不含业务单测。
SKIP_NEXTEST_CRATES: frozenset[str] = frozenset({"unbound-workspace-hack"})
# 独立二进制展示应用，改走 `cargo check -p showcase --bin showcase` 守卫。
SHOWCASE_CRATE = "showcase"
# 集成测试需要预先产物 cdylib 的 crate。
APP_GUEST_CRATE = "app-guest"


def run_git(args: list[str]) -> list[str]:
    """Run a git command in the repository root and return non-empty lines."""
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
    """Return `base` if it resolves to a valid local Git commit, else `None`."""
    proc = subprocess.run(
        ["git", "rev-parse", "--verify", "--quiet", f"{base}^{{commit}}"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    return base if proc.returncode == 0 else None


def load_workspace_graph() -> tuple[dict[str, pathlib.Path], dict[str, set[str]]]:
    """Parse workspace `Cargo.toml` and member manifests into a reverse-dep graph."""
    root_manifest = ROOT / "Cargo.toml"
    with root_manifest.open("rb") as fh:
        root_cfg = tomllib.load(fh)

    member_globs: list[str] = root_cfg.get("workspace", {}).get("members", [])
    member_dirs: list[pathlib.Path] = []
    for pattern in member_globs:
        if any(ch in pattern for ch in "*?["):
            member_dirs.extend(sorted(p for p in ROOT.glob(pattern) if p.is_dir()))
        else:
            candidate = ROOT / pattern
            if candidate.is_dir():
                member_dirs.append(candidate)

    pkg_dirs: dict[str, pathlib.Path] = {}
    raw_manifests: dict[str, dict] = {}
    for mdir in member_dirs:
        manifest_path = mdir / "Cargo.toml"
        if not manifest_path.is_file():
            continue
        with manifest_path.open("rb") as fh:
            data = tomllib.load(fh)
        pkg_name = data.get("package", {}).get("name")
        if isinstance(pkg_name, str) and pkg_name:
            pkg_dirs[pkg_name] = mdir.relative_to(ROOT)
            raw_manifests[pkg_name] = data

    workspace_pkgs = set(pkg_dirs.keys())
    reverse_deps: dict[str, set[str]] = {pkg: set() for pkg in workspace_pkgs}

    def collect_dep_names(table: object) -> set[str]:
        found: set[str] = set()
        if not isinstance(table, dict):
            return found
        for dep_key, dep_val in table.items():
            actual_name = dep_key
            if isinstance(dep_val, dict) and isinstance(dep_val.get("package"), str):
                actual_name = dep_val["package"]
            if actual_name in workspace_pkgs:
                found.add(actual_name)
        return found

    for pkg_name, data in raw_manifests.items():
        deps: set[str] = set()
        for section in ("dependencies", "dev-dependencies", "build-dependencies"):
            deps.update(collect_dep_names(data.get(section)))
        target_tbl = data.get("target")
        if isinstance(target_tbl, dict):
            for target_cfg in target_tbl.values():
                if isinstance(target_cfg, dict):
                    for section in (
                        "dependencies",
                        "dev-dependencies",
                        "build-dependencies",
                    ):
                        deps.update(collect_dep_names(target_cfg.get(section)))
        deps.discard(pkg_name)
        for dep in deps:
            reverse_deps[dep].add(pkg_name)

    return pkg_dirs, reverse_deps


def collect_changed_files(base: str) -> list[str]:
    """Collect deduplicated repo-relative changed file paths relative to `base`."""
    changed: set[str] = set()
    resolved = resolve_base_ref(base)
    if resolved is not None:
        changed.update(
            run_git(
                ["diff", "--name-only", "--diff-filter=ACMRD", f"{resolved}...HEAD"]
            )
        )
    else:
        print(
            f"affected_closure: warning: base ref '{base}' not found; "
            "falling back to working-tree and index changes only.",
            file=sys.stderr,
        )

    changed.update(run_git(["diff", "--name-only", "--diff-filter=ACMRD"]))
    changed.update(run_git(["diff", "--cached", "--name-only", "--diff-filter=ACMRD"]))
    changed.update(run_git(["ls-files", "--others", "--exclude-standard"]))
    return sorted(changed)


def map_files_to_crates(
    changed_files: list[str], pkg_dirs: dict[str, pathlib.Path]
) -> set[str]:
    """Map repo-relative file paths to owning workspace crates via longest prefix."""
    ordered = sorted(
        ((pkg, rel.as_posix().rstrip("/")) for pkg, rel in pkg_dirs.items()),
        key=lambda item: len(item[1]),
        reverse=True,
    )
    direct: set[str] = set()
    for rel_path in changed_files:
        norm = rel_path.replace("\\", "/").lstrip("./")
        for pkg, prefix in ordered:
            if norm == prefix or norm.startswith(prefix + "/"):
                direct.add(pkg)
                break
    return direct


def compute_closure(
    direct_crates: set[str], reverse_deps: dict[str, set[str]]
) -> list[str]:
    """Compute sorted transitive reverse-dependency closure from `direct_crates`."""
    visited: set[str] = set(direct_crates)
    queue: deque[str] = deque(sorted(direct_crates))
    while queue:
        cur = queue.popleft()
        for dependent in sorted(reverse_deps.get(cur, set())):
            if dependent not in visited:
                visited.add(dependent)
                queue.append(dependent)
    return sorted(visited)


def build_commands(closure: list[str], use_bque: bool) -> list[list[str]]:
    """Construct exact cargo commands for the computed reverse-dependency closure."""
    prefix = ["bque", "run", "--"] if use_bque else []
    commands: list[list[str]] = []

    if APP_GUEST_CRATE in closure:
        commands.append([*prefix, "cargo", "build", "-p", APP_GUEST_CRATE])

    test_crates = [
        pkg
        for pkg in closure
        if pkg not in SKIP_NEXTEST_CRATES and pkg != SHOWCASE_CRATE
    ]
    if test_crates:
        cmd = [
            *prefix,
            "cargo",
            "nextest",
            "run",
            "--no-tests=fail",
            "--lib",
            "--tests",
        ]
        for pkg in test_crates:
            cmd.extend(["-p", pkg])
        commands.append(cmd)

    if SHOWCASE_CRATE in closure:
        commands.append(
            [*prefix, "cargo", "check", "-p", SHOWCASE_CRATE, "--bin", SHOWCASE_CRATE]
        )

    return commands


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description=(
            "Compute reverse-dependency crate closure from git diff and run "
            "targeted cargo nextest + showcase compile guard."
        )
    )
    parser.add_argument(
        "--base",
        default="origin/main",
        help="Git base ref for diff calculation (default: origin/main).",
    )
    parser.add_argument(
        "--crates",
        nargs="+",
        help="Explicitly specify seed crate(s) instead of reading git diff.",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Print affected crates and commands without executing them.",
    )
    parser.add_argument(
        "--bque",
        action="store_true",
        help="Wrap cargo commands with `bque run --` (for Windows hosts).",
    )
    args = parser.parse_args(argv)

    pkg_dirs, reverse_deps = load_workspace_graph()

    if args.crates:
        unknown = [c for c in args.crates if c not in pkg_dirs]
        if unknown:
            print(
                f"affected_closure: unknown workspace crate(s): {', '.join(unknown)}",
                file=sys.stderr,
            )
            return 2
        direct = set(args.crates)
    else:
        changed_files = collect_changed_files(args.base)
        direct = map_files_to_crates(changed_files, pkg_dirs)

    if not direct:
        print(f"affected_closure: no workspace crates changed relative to {args.base}.")
        return 0

    closure = compute_closure(direct, reverse_deps)
    commands = build_commands(closure, use_bque=args.bque)

    print(f"direct crates ({len(direct)}): {', '.join(sorted(direct))}")
    print(f"affected closure ({len(closure)}): {', '.join(closure)}")
    for cmd in commands:
        print(f"cmd: {' '.join(cmd)}")

    if args.dry_run:
        return 0

    for cmd in commands:
        proc = subprocess.run(cmd, cwd=ROOT, check=False)
        if proc.returncode != 0:
            return proc.returncode
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
