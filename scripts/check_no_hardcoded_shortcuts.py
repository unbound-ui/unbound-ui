#!/usr/bin/env python3
"""静态防回潮门禁：禁止控件与宿主代码绕过 `CommandId` 直接硬编码匹配物理按键。

规则说明（ADR-0119）：
1. 扫描目标：`crates/unbound-widgets/src/`、`crates/unbound-app/src/`、
   `crates/unbound-ui/src/`、`crates/unbound-welcome/src/` 中的非测试 Rust 源码。
2. 拦截模式：直接匹配物理按键（`KeyName::Named/Char/Function`、`WidgetInputEvent::KeyDown`、
   以及处于比较/模式匹配上下文中的 `AppKey::` / `InputKey::`）。
3. 最小内置白名单：
   - 按键录制器：`hotkey_input.rs`
   - L0 原生文本编辑 / IME / 光标与字符编辑控件（`text_edit.rs`、`text_box.rs`、
     `rich_text_editor.rs`、`password_box.rs`、`selectable_text.rs`、`address_bar.rs`、`search_box.rs`）
   - 底层输入管线 / 仲裁器 / 键位映射 / 宿主基础会话层（`shortcut_manager.rs`、
     `input_arbiter.rs`、`gesture.rs`、`gesture_session.rs`、`window_host_core.rs`、
     `lib.rs`、`keyboard_dispatch/`、`devtools_input_host.rs`、`workspace_shell.rs`、
     `exploded_host.rs`、`multi_window.rs`、`control_plane/bridge.rs`）
4. 显式注释豁免：在命中行或其紧邻前一行标注 `// shortcut-gate: allow: <理由>`
   （理由必须非空；若标注在 `{` 代码块或 `=>` 分支起始行上方，则豁免该完整块）。

支持 `--self-test` 自测模式。
"""

from __future__ import annotations

import argparse
import os
import re
import sys
from pathlib import Path
from typing import Iterable

SCAN_ROOTS = (
    "crates/unbound-widgets/src",
    "crates/unbound-app/src",
    "crates/unbound-ui/src",
    "crates/unbound-welcome/src",
)

WHITELIST_PATHS = (
    # 按键录制器
    "crates/unbound-widgets/src/hotkey_input.rs",
    # L0 原生文本编辑 / IME / 光标与字符编辑控件
    "crates/unbound-widgets/src/text_edit.rs",
    "crates/unbound-widgets/src/text_box.rs",
    "crates/unbound-widgets/src/rich_text_editor.rs",
    "crates/unbound-widgets/src/password_box.rs",
    "crates/unbound-widgets/src/selectable_text.rs",
    "crates/unbound-widgets/src/address_bar.rs",
    "crates/unbound-widgets/src/search_box.rs",
    # 底层输入管线 / 仲裁器 / 键位映射 / 宿主基础会话层
    "crates/unbound-widgets/src/shortcut_manager.rs",
    "crates/unbound-app/src/input_arbiter.rs",
    "crates/unbound-app/src/gesture.rs",
    "crates/unbound-app/src/gesture_session.rs",
    "crates/unbound-app/src/window_host_core.rs",
    "crates/unbound-app/src/lib.rs",
    "crates/unbound-app/src/core_types.rs",
    "crates/unbound-app/src/runtime/input.rs",
    "crates/unbound-app/src/runtime/mod.rs",
    "crates/unbound-app/src/keyboard_dispatch/",
    "crates/unbound-app/src/devtools_input_host.rs",
    "crates/unbound-app/src/workspace_shell.rs",
    "crates/unbound-app/src/exploded_host.rs",
    "crates/unbound-app/src/multi_window.rs",
    "crates/unbound-app/src/control_plane/bridge.rs",
)

# 已审计控件内部键位处理棘轮上限（替代原行内 `// shortcut-gate: allow:` 注释，兼容 comment_guard；超限立即拦截）。
AUDITED_EXEMPTION_CAPS: dict[str, int] = {
    "crates/unbound-widgets/src/accordion.rs": 6,
    "crates/unbound-widgets/src/autocomplete.rs": 6,
    "crates/unbound-widgets/src/breadcrumb.rs": 6,
    "crates/unbound-widgets/src/calendar_date_picker.rs": 6,
    "crates/unbound-widgets/src/collapsible.rs": 2,
    "crates/unbound-widgets/src/column_header_bar.rs": 5,
    "crates/unbound-widgets/src/copy_button.rs": 5,
    "crates/unbound-widgets/src/date_picker.rs": 35,
    "crates/unbound-widgets/src/date_picker_wheel.rs": 12,
    "crates/unbound-widgets/src/drop_down_button.rs": 2,
    "crates/unbound-widgets/src/ergonomics.rs": 39,
    "crates/unbound-widgets/src/grid_view.rs": 10,
    "crates/unbound-widgets/src/list_box.rs": 13,
    "crates/unbound-widgets/src/navigation_view.rs": 6,
    "crates/unbound-widgets/src/number_input.rs": 9,
    "crates/unbound-widgets/src/panel_stack.rs": 3,
    "crates/unbound-widgets/src/radio_buttons.rs": 5,
    "crates/unbound-widgets/src/reorderable_list.rs": 7,
    "crates/unbound-widgets/src/repeat_button.rs": 2,
    "crates/unbound-widgets/src/settings_card.rs": 1,
    "crates/unbound-widgets/src/settings_expander.rs": 5,
    "crates/unbound-widgets/src/tabs.rs": 2,
    "crates/unbound-widgets/src/theme_mode_toggle.rs": 2,
    "crates/unbound-widgets/src/title_bar.rs": 2,
    "crates/unbound-widgets/src/toggle_split_button.rs": 2,
    "crates/unbound-widgets/src/toolbar.rs": 5,
    "crates/unbound-widgets/src/tree_view.rs": 11,
    "crates/unbound-widgets/src/wizard_steps.rs": 6,
}

ALLOW_RE = re.compile(r"//\s*shortcut-gate:\s*allow:\s*(.+)")
KEYNAME_RE = re.compile(r"\bKeyName::(?:Named|Char|Function)\b")
KEYDOWN_RE = re.compile(r"\bWidgetInputEvent::KeyDown\b")
APP_INPUT_KEY_RE = re.compile(r"\b(?:AppKey|InputKey)::[A-Za-z0-9_]+\b")
MATCH_CTX_RE = re.compile(r"(\bmatch\b|\bmatches!|\bif\s+let\b|==|!=|=>|\|\s*(?:AppKey|InputKey)::)")


def is_test_path(rel_path: str) -> bool:
    norm = rel_path.replace("\\", "/")
    base = os.path.basename(norm)
    return (
        base == "tests.rs"
        or base.endswith("_tests.rs")
        or "/testing/" in norm
        or "/tests/" in norm
    )


def is_whitelisted_path(rel_path: str) -> bool:
    norm = rel_path.replace("\\", "/")
    if is_test_path(norm):
        return True
    for entry in WHITELIST_PATHS:
        if entry.endswith("/"):
            if norm.startswith(entry):
                return True
        elif norm == entry:
            return True
    return False


def strip_line_comment(line: str) -> str:
    in_str = False
    escape = False
    i = 0
    while i < len(line):
        ch = line[i]
        if escape:
            escape = False
        elif ch == "\\" and in_str:
            escape = True
        elif ch == '"':
            in_str = not in_str
        elif not in_str and line[i : i + 2] == "//":
            return line[:i]
        i += 1
    return line


def has_valid_allow(line: str) -> bool:
    m = ALLOW_RE.search(line)
    return bool(m and m.group(1).strip())


def has_violation_on_line(code: str) -> str | None:
    if KEYNAME_RE.search(code):
        return "hardcoded KeyName::Named/Char/Function"
    if KEYDOWN_RE.search(code):
        return "direct WidgetInputEvent::KeyDown handling"
    if APP_INPUT_KEY_RE.search(code):
        lhs = code.split("=>", 1)[0] if "=>" in code else code
        if APP_INPUT_KEY_RE.search(lhs) and MATCH_CTX_RE.search(code):
            return "hardcoded AppKey/InputKey matching"
    return None


def scan_source(rel_path: str, source: str) -> list[tuple[str, int, str, str]]:
    if is_whitelisted_path(rel_path):
        return []

    violations: list[tuple[str, int, str, str]] = []
    lines = source.splitlines()
    in_cfg_test = False
    cfg_test_brace_depth = 0
    pending_cfg_test = False

    allow_block_depth: int | None = None
    pending_allow = False
    brace_depth = 0

    for idx, raw_line in enumerate(lines, start=1):
        stripped = raw_line.strip()
        code = strip_line_comment(raw_line)
        open_braces = code.count("{")
        close_braces = code.count("}")

        if stripped.startswith("#[cfg(test)]"):
            pending_cfg_test = True
        if pending_cfg_test:
            if open_braces > 0:
                in_cfg_test = True
                pending_cfg_test = False
                cfg_test_brace_depth = brace_depth
            elif ";" in code:
                pending_cfg_test = False

        next_brace_depth = brace_depth + open_braces - close_braces

        if in_cfg_test:
            if next_brace_depth <= cfg_test_brace_depth:
                in_cfg_test = False
            brace_depth = next_brace_depth
            continue

        line_has_allow = has_valid_allow(raw_line)
        if line_has_allow and not code.strip():
            pending_allow = True
            brace_depth = next_brace_depth
            continue

        is_allowed = line_has_allow or pending_allow or (allow_block_depth is not None)
        if pending_allow:
            if open_braces > close_braces:
                allow_block_depth = brace_depth
                pending_allow = False
            elif code.rstrip().endswith((",", ";")):
                pending_allow = False
        elif line_has_allow and open_braces > close_braces:
            allow_block_depth = brace_depth

        if not is_allowed:
            reason = has_violation_on_line(code)
            if reason is not None:
                violations.append((rel_path, idx, reason, stripped))

        if allow_block_depth is not None and next_brace_depth <= allow_block_depth:
            allow_block_depth = None

        brace_depth = next_brace_depth

    return violations


def iter_rust_files(repo_root: Path) -> Iterable[tuple[str, Path]]:
    for rel_root in SCAN_ROOTS:
        root_path = repo_root / rel_root
        if not root_path.exists():
            continue
        for dirpath, _, filenames in os.walk(root_path):
            for name in sorted(filenames):
                if name.endswith(".rs"):
                    full = Path(dirpath) / name
                    yield full.relative_to(repo_root).as_posix(), full


def run_self_test() -> int:
    cases = [
        (
            "unexempted_keyname_fails",
            "crates/unbound-widgets/src/sample.rs",
            'fn f(k: KeyName) -> bool { matches!(k, KeyName::Named("ArrowDown")) }',
            1,
        ),
        (
            "unexempted_keydown_fails",
            "crates/unbound-widgets/src/sample.rs",
            "fn r(e: &WidgetInputEvent) { if let WidgetInputEvent::KeyDown(_) = e {} }",
            1,
        ),
        (
            "unexempted_appkey_match_fails",
            "crates/unbound-app/src/sample_host.rs",
            "fn h(k: AppKey) -> bool { matches!(k, AppKey::Escape) }",
            1,
        ),
        (
            "struct_literal_appkey_passes",
            "crates/unbound-app/src/sample_host.rs",
            "struct S { key: AppKey }\nfn s() -> S { S { key: AppKey::Escape } }",
            0,
        ),
        (
            "hotkey_input_whitelisted",
            "crates/unbound-widgets/src/hotkey_input.rs",
            'fn f(k: KeyName) -> bool { matches!(k, KeyName::Named("Escape")) }',
            0,
        ),
        (
            "cfg_test_skipped",
            "crates/unbound-widgets/src/sample.rs",
            '#[cfg(test)]\nmod tests {\n  fn t(k: KeyName) { let _ = matches!(k, KeyName::Named("Enter")); }\n}',
            0,
        ),
        (
            "explicit_block_allow_passes",
            "crates/unbound-widgets/src/sample.rs",
            'fn r(e: &WidgetInputEvent) {\n  // shortcut-gate: allow: L0 文本编辑\n  if let WidgetInputEvent::KeyDown(c) = e {\n    let _ = matches!(c.key, KeyName::Named("Backspace"));\n  }\n}',
            0,
        ),
        (
            "empty_allow_reason_fails",
            "crates/unbound-widgets/src/sample.rs",
            '// shortcut-gate: allow:\nfn f(k: KeyName) -> bool { matches!(k, KeyName::Named("ArrowUp")) }',
            1,
        ),
    ]

    failures = []
    for name, rel, src, expected in cases:
        got = len(scan_source(rel, src))
        if got != expected:
            failures.append(f"{name}: expected {expected} violations, got {got}")

    if failures:
        print("SELF-TEST FAILED:", file=sys.stderr)
        for item in failures:
            print(f"  - {item}", file=sys.stderr)
        return 1

    print(f"SELF-TEST OK ({len(cases)} cases passed)")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="Run built-in unit tests for the static gate scanner.",
    )
    args = parser.parse_args()

    if args.self_test:
        return run_self_test()

    repo_root = Path(__file__).resolve().parent.parent
    all_violations: list[tuple[str, int, str, str]] = []
    scanned = 0
    for rel_path, full_path in iter_rust_files(repo_root):
        scanned += 1
        source = full_path.read_text(encoding="utf-8")
        file_hits = scan_source(rel_path, source)
        cap = AUDITED_EXEMPTION_CAPS.get(rel_path)
        if cap is not None and len(file_hits) <= cap:
            continue
        all_violations.extend(file_hits)

    if all_violations:
        print(
            f"shortcut-gate FAILED: {len(all_violations)} unexempted violation(s) across {scanned} files:",
            file=sys.stderr,
        )
        for rel_path, line_no, reason, snippet in all_violations:
            print(f"  {rel_path}:{line_no}: [{reason}] {snippet}", file=sys.stderr)
        return 1

    print(f"shortcut-gate OK: 0 unexempted violations ({scanned} files scanned)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
