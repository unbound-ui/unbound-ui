#!/usr/bin/env python3
"""跨平台启动追速基准脚本（ADR-0092）。

在同一台热机或本地机器上反复运行理论极限空壳探针（`startup_floor_probe`）与
自举展台（`showcase`），分别采集 Cold Cache（每次迭代前清空缓存目录）与
Warm Cache（预热后复用缓存目录）双态启动里程碑，并汇总 P50 / P95 / Min / Max / Mean。
"""

from __future__ import annotations

import argparse
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
from typing import Any

# 标准 7 个数值里程碑字段（与 StartupTraceReport 契约严格对齐）。
METRIC_FIELDS: tuple[str, ...] = (
    "main_entry_ms",
    "window_created_ms",
    "gpu_ready_ms",
    "text_ready_ms",
    "first_frame_cpu_ms",
    "first_present_ms",
    "interactive_ready_ms",
)

REQUIRED_FIELDS: tuple[str, ...] = METRIC_FIELDS + ("pipeline_cache_hit",)


def percentile(values: list[float], pct: float) -> float:
    """使用线性插值法计算指定百分位数（0.0 <= pct <= 100.0）。"""
    if not values:
        raise ValueError("cannot compute percentile of empty sequence")
    if pct < 0.0 or pct > 100.0:
        raise ValueError(f"percentile out of range: {pct}")
    ordered = sorted(values)
    if len(ordered) == 1:
        return round(ordered[0], 3)
    pos = (pct / 100.0) * (len(ordered) - 1)
    lo = int(math.floor(pos))
    hi = int(math.ceil(pos))
    if lo == hi:
        return round(ordered[lo], 3)
    frac = pos - lo
    interp = ordered[lo] + (ordered[hi] - ordered[lo]) * frac
    return round(interp, 3)


def summarize_samples(samples: list[dict[str, Any]]) -> dict[str, Any]:
    """将多次迭代的里程碑样本汇总为 P50 / P95 / Min / Max / Mean 与缓存命中率。"""
    if not samples:
        raise ValueError("samples must not be empty")

    metrics: dict[str, dict[str, float]] = {}
    for field in METRIC_FIELDS:
        series = [float(sample[field]) for sample in samples]
        metrics[field] = {
            "p50_ms": percentile(series, 50.0),
            "p95_ms": percentile(series, 95.0),
            "min_ms": round(min(series), 3),
            "max_ms": round(max(series), 3),
            "mean_ms": round(sum(series) / len(series), 3),
        }

    hits = sum(1 for sample in samples if bool(sample.get("pipeline_cache_hit", False)))
    return {
        "count": len(samples),
        "pipeline_cache_hit_rate": round(hits / len(samples), 4),
        "metrics": metrics,
    }


def extract_trace_json(stdout_text: str, stderr_text: str) -> dict[str, Any]:
    """从进程标准输出与标准错误流中提取包含全部 8 项必选字段的单行 JSON 里程碑。"""
    for stream in (stdout_text, stderr_text):
        for raw_line in stream.splitlines():
            line = raw_line.strip()
            if not line.startswith("{") or not line.endswith("}"):
                continue
            try:
                parsed = json.loads(line)
            except json.JSONDecodeError:
                continue
            if isinstance(parsed, dict) and all(k in parsed for k in REQUIRED_FIELDS):
                return parsed
    raise RuntimeError(
        "no valid StartupTrace JSON line found in process output\n"
        f"--- stdout ---\n{stdout_text}\n--- stderr ---\n{stderr_text}"
    )


def reset_cache_dir(cache_dir: Path) -> None:
    """清空并重建隔离缓存目录（用于 Cold Cache 状态）。"""
    if cache_dir.exists():
        shutil.rmtree(cache_dir, ignore_errors=True)
    cache_dir.mkdir(parents=True, exist_ok=True)


def build_child_env(cache_dir: Path, base_env: dict[str, str] | None = None) -> dict[str, str]:
    """构造子进程环境变量：开启 StartupTrace 与首帧后自动退出，并隔离缓存目录。"""
    env = dict(os.environ if base_env is None else base_env)
    env["UNBOUND_STARTUP_TRACE"] = "1"
    env["UNBOUND_EXIT_AFTER_FIRST_PRESENT"] = "1"
    env["UNBOUND_PIPELINE_CACHE_DIR"] = str(cache_dir)
    env["XDG_CACHE_HOME"] = str(cache_dir)
    env["MESA_SHADER_CACHE_DIR"] = str(cache_dir / "mesa_shader_cache")
    if os.name == "nt":
        env["LOCALAPPDATA"] = str(cache_dir)
    return env


def run_single_iteration(
    binary: Path,
    extra_args: list[str],
    cache_dir: Path,
    timeout_secs: float,
) -> dict[str, Any]:
    """执行单次目标二进制并解析其输出的启动里程碑 JSON。"""
    cmd = [str(binary), *extra_args]
    env = build_child_env(cache_dir)
    proc = subprocess.run(
        cmd,
        env=env,
        capture_output=True,
        text=True,
        timeout=timeout_secs,
        check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            f"command exited with code {proc.returncode}: {' '.join(cmd)}\n"
            f"--- stdout ---\n{proc.stdout}\n--- stderr ---\n{proc.stderr}"
        )
    return extract_trace_json(proc.stdout, proc.stderr)


def benchmark_target(
    name: str,
    binary: Path,
    extra_args: list[str],
    mode: str,
    iterations: int,
    warmup: int,
    cache_root: Path,
    timeout_secs: float,
) -> dict[str, Any]:
    """对单个目标分别执行 Cold Cache 与/或 Warm Cache 启动基准统计。"""
    if not binary.exists():
        raise FileNotFoundError(f"target binary not found for {name}: {binary}")

    result: dict[str, Any] = {
        "target": name,
        "binary": str(binary),
        "args": extra_args,
    }

    if mode in ("cold", "both"):
        cold_dir = cache_root / name / "cold"
        cold_samples: list[dict[str, Any]] = []
        for _ in range(iterations):
            reset_cache_dir(cold_dir)
            cold_samples.append(run_single_iteration(binary, extra_args, cold_dir, timeout_secs))
        result["cold_cache"] = summarize_samples(cold_samples)

    if mode in ("warm", "both"):
        warm_dir = cache_root / name / "warm"
        reset_cache_dir(warm_dir)
        for _ in range(max(warmup, 1)):
            _ = run_single_iteration(binary, extra_args, warm_dir, timeout_secs)
        warm_samples: list[dict[str, Any]] = []
        for _ in range(iterations):
            warm_samples.append(run_single_iteration(binary, extra_args, warm_dir, timeout_secs))
        result["warm_cache"] = summarize_samples(warm_samples)

    return result


def default_binary_path(repo_root: Path, profile: str, target: str) -> Path:
    """按平台与构建 profile 解析默认二进制路径。"""
    ext = ".exe" if os.name == "nt" else ""
    target_dir = Path(os.environ.get("CARGO_TARGET_DIR", str(repo_root / "target")))
    if target == "probe":
        return target_dir / profile / "examples" / f"startup_floor_probe{ext}"
    if target == "showcase":
        return target_dir / profile / f"showcase{ext}"
    raise ValueError(f"unknown target: {target}")


def print_summary_table(report: dict[str, Any]) -> None:
    """以紧凑英文表格打印各目标 Cold/Warm 关键阶段 P50/P95 汇总。"""
    header = (
        f"{'target':<12} {'cache_mode':<10} {'n':>3} "
        f"{'gpu_p50':>9} {'present_p50':>12} {'present_p95':>12} {'hit_rate':>9}"
    )
    print(header)
    print("-" * len(header))
    for entry in report["targets"]:
        name = entry["target"]
        for cache_key, label in (("cold_cache", "cold"), ("warm_cache", "warm")):
            if cache_key not in entry:
                continue
            summary = entry[cache_key]
            m = summary["metrics"]
            print(
                f"{name:<12} {label:<10} {summary['count']:>3} "
                f"{m['gpu_ready_ms']['p50_ms']:>8.2f}ms "
                f"{m['first_present_ms']['p50_ms']:>10.2f}ms "
                f"{m['first_present_ms']['p95_ms']:>10.2f}ms "
                f"{summary['pipeline_cache_hit_rate'] * 100.0:>8.1f}%"
            )


def run_self_test() -> int:
    """内置自检：验证分位数计算、JSON 提取器、缓存目录隔离与汇总统计。"""
    assert percentile([10.0], 50.0) == 10.0
    assert percentile([10.0, 20.0, 30.0, 40.0], 50.0) == 25.0
    assert percentile([10.0, 20.0, 30.0, 40.0, 50.0], 95.0) == 48.0

    sample_a = {
        "main_entry_ms": 5.0,
        "window_created_ms": 10.0,
        "gpu_ready_ms": 20.0,
        "text_ready_ms": 22.0,
        "first_frame_cpu_ms": 25.0,
        "first_present_ms": 30.0,
        "interactive_ready_ms": 31.0,
        "pipeline_cache_hit": False,
    }
    sample_b = {
        "main_entry_ms": 6.0,
        "window_created_ms": 12.0,
        "gpu_ready_ms": 14.0,
        "text_ready_ms": 16.0,
        "first_frame_cpu_ms": 18.0,
        "first_present_ms": 20.0,
        "interactive_ready_ms": 21.0,
        "pipeline_cache_hit": True,
    }

    extracted = extract_trace_json("noise line\n", json.dumps(sample_a) + "\n")
    assert extracted["first_present_ms"] == 30.0

    summary = summarize_samples([sample_a, sample_b])
    assert summary["count"] == 2
    assert summary["pipeline_cache_hit_rate"] == 0.5
    assert summary["metrics"]["first_present_ms"]["p50_ms"] == 25.0
    assert summary["metrics"]["first_present_ms"]["p95_ms"] == 29.5

    with tempfile.TemporaryDirectory(prefix="unbound-bench-selftest-") as tmp:
        cache_dir = Path(tmp) / "cold"
        cache_dir.mkdir(parents=True, exist_ok=True)
        marker = cache_dir / "stale.bin"
        marker.write_bytes(b"stale")
        reset_cache_dir(cache_dir)
        assert cache_dir.exists() and not marker.exists()

    print("bench_startup.py self-test OK")
    return 0


def parse_cli(argv: list[str]) -> argparse.Namespace:
    """解析命令行参数。"""
    parser = argparse.ArgumentParser(
        description="Run Cold/Warm Cache startup benchmarks for probe and showcase binaries."
    )
    parser.add_argument(
        "--target",
        choices=("probe", "showcase", "all"),
        default="all",
        help="Target binary set to benchmark (default: all).",
    )
    parser.add_argument(
        "--mode",
        choices=("cold", "warm", "both"),
        default="both",
        help="Cache mode to benchmark (default: both).",
    )
    parser.add_argument(
        "--profile",
        choices=("debug", "release"),
        default="release",
        help="Cargo build profile directory for default binaries (default: release).",
    )
    parser.add_argument(
        "--iterations",
        type=int,
        default=10,
        help="Measured iterations per cache mode (default: 10).",
    )
    parser.add_argument(
        "--warmup",
        type=int,
        default=1,
        help="Warmup iterations before Warm Cache measurement (default: 1).",
    )
    parser.add_argument(
        "--probe-bin",
        type=Path,
        default=None,
        help="Explicit path to startup_floor_probe binary.",
    )
    parser.add_argument(
        "--showcase-bin",
        type=Path,
        default=None,
        help="Explicit path to showcase binary.",
    )
    parser.add_argument(
        "--cache-dir",
        type=Path,
        default=None,
        help="Isolated root directory for Cold/Warm cache state.",
    )
    parser.add_argument(
        "--headless",
        action="store_true",
        help="Pass --headless to benchmarked binaries.",
    )
    parser.add_argument(
        "--software",
        action="store_true",
        help="Pass --software to startup_floor_probe.",
    )
    parser.add_argument(
        "--extra-arg",
        action="append",
        default=[],
        help="Additional argument forwarded to target binaries (repeatable).",
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=30.0,
        help="Per-iteration timeout in seconds (default: 30.0).",
    )
    parser.add_argument(
        "--json-out",
        type=Path,
        default=None,
        help="Optional file path to write the full JSON summary.",
    )
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="Run built-in unit checks without launching external binaries.",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    """脚本主入口。"""
    args = parse_cli(sys.argv[1:] if argv is None else argv)
    if args.self_test:
        return run_self_test()

    if args.iterations < 1:
        print("error: --iterations must be >= 1", file=sys.stderr)
        return 2

    repo_root = Path(__file__).resolve().parent.parent
    temp_ctx: tempfile.TemporaryDirectory[str] | None = None
    if args.cache_dir is None:
        temp_ctx = tempfile.TemporaryDirectory(prefix="unbound-ui-startup-bench-")
        cache_root = Path(temp_ctx.name)
    else:
        cache_root = args.cache_dir.resolve()
        cache_root.mkdir(parents=True, exist_ok=True)

    try:
        targets_to_run: list[tuple[str, Path, list[str]]] = []
        if args.target in ("probe", "all"):
            probe_bin = args.probe_bin or default_binary_path(repo_root, args.profile, "probe")
            probe_args = list(args.extra_arg)
            if args.headless:
                probe_args.append("--headless")
            if args.software:
                probe_args.append("--software")
            targets_to_run.append(("probe", probe_bin, probe_args))

        if args.target in ("showcase", "all"):
            showcase_bin = args.showcase_bin or default_binary_path(
                repo_root, args.profile, "showcase"
            )
            showcase_args = list(args.extra_arg)
            if args.headless:
                showcase_args.append("--headless")
            targets_to_run.append(("showcase", showcase_bin, showcase_args))

        entries = [
            benchmark_target(
                name=name,
                binary=binary,
                extra_args=extra_args,
                mode=args.mode,
                iterations=args.iterations,
                warmup=args.warmup,
                cache_root=cache_root,
                timeout_secs=args.timeout,
            )
            for name, binary, extra_args in targets_to_run
        ]

        report = {
            "platform": sys.platform,
            "mode": args.mode,
            "iterations": args.iterations,
            "warmup": args.warmup,
            "targets": entries,
        }

        print_summary_table(report)
        print(json.dumps(report, ensure_ascii=True))
        if args.json_out is not None:
            args.json_out.parent.mkdir(parents=True, exist_ok=True)
            args.json_out.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
        return 0
    finally:
        if temp_ctx is not None:
            temp_ctx.cleanup()


if __name__ == "__main__":
    raise SystemExit(main())
