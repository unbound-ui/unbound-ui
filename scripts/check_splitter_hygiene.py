#!/usr/bin/env python3
"""Static splitter-bar hygiene gate (Spec #2256 / #2261).

Enforces two zero-compile anti-regression invariants across `crates/` and `apps/`:
1. `unauthorized-resize-cursor`: production Rust code may reference
   `CursorKind::ResizeEastWest` or `CursorKind::ResizeNorthSouth` ONLY inside an
   exact, audited whitelist (official splitter primitives, table column resize,
   non-splitter scrub/guide controls, texture comparison wipe, and
   popup/window/input/platform cursor infrastructure). This blocks any new panel
   or example from handwriting raw resize splitters instead of using
   `SplitterBar` / `emit_splitter_bar`.
2. `legacy-handwritten-splitter`: zero residual or reintroduced legacy
   handwritten splitter constants/types/functions (`RESIZE_HANDLE_THICKNESS`,
   `SPLITTER_THICKNESS`, `FRAME_SPLITTER_THICKNESS`,
   `VRAM_RESIZE_HANDLE_THICKNESS`, `VRAM_SPLITTER_THICKNESS`,
   `VERTICAL_STRIP_RESIZE_HANDLE_WIDTH`, `MultiSplitGutterWidget`,
   `emit_resize_handle`) in production Rust code.

Exemption policy:
- Comments (`//`, nested `/* ... */`), strings, multiline strings, and Rust raw
  strings (`r"..."`, `r#"..."#`, etc.) are stripped before matching.
- Test-only paths (`/tests/`, `/benches/`, `/examples/`, `tests.rs`,
  `*_tests.rs`, `*_test.rs`) and `#[cfg(test)] mod ... { ... }` blocks are
  excluded.
- Neither rule accepts ad-hoc inline escape comments; legitimate non-splitter
  resize cursor owners must be reviewed and added to the explicit whitelist.
"""

from __future__ import annotations

from dataclasses import dataclass
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

# 全仓 Rust 源码扫描目录（覆盖核心框架、控件、DevTools 与示例应用）。
WORKSPACE_SCAN_DIRS: tuple[pathlib.Path, ...] = (
    ROOT / "crates",
    ROOT / "apps",
)

# 精确白名单：仅放行官方分割条原语、明确排除项与平台/输入层光标基础设施。
# 注：SplitPane 与 MultiSplit 已收口至 `emit_splitter_bar`，生产代码不再直接引用
# Resize 光标，故不列入白名单以防回潮。
ALLOWED_RESIZE_CURSOR_FILES: dict[str, str] = {
    # 1. 官方分割条原语与 WinUI 3 / WCT 8.2 Parity 契约原语
    "crates/unbound-widgets/src/splitter_bar.rs": "official SplitterBar / emit_splitter_bar primitive",
    "crates/unbound-widgets/src/property_sizer.rs": "WCT 8.2 Parity PropertySizer",
    "crates/unbound-widgets/src/content_sizer.rs": "WCT 8.2 Parity ContentSizer",
    # 2. 表格列宽调整组件（明确排除项）
    "crates/unbound-widgets/src/column_header_bar.rs": "table column resize handle",
    "crates/unbound-widgets/src/table.rs": "table column resize handle",
    "crates/unbound-widgets/src/dag_table.rs": "DAG table column resize handle",
    # 3. 非分栏数值/时间轴/标尺拖拽原语（非界面分割条）
    "crates/unbound-widgets/src/number_input.rs": "SpinButton numeric scrub cursor",
    "crates/unbound-widgets/src/timeline_track.rs": "Slider timeline playhead scrub cursor",
    "crates/unbound-widgets/src/ruler.rs": "canvas ruler guide drag bands",
    # 4. 图像对比卷帘（明确排除项）
    "crates/unbound-devtools/src/texture_inspector.rs": "texture compare wipe line",
    "crates/unbound-app/src/devtools_host.rs": "texture compare wipe active-drag cursor lock",
    # 5. 弹窗 8 向缩放、自动滚屏光标、输入路由与平台窗口光标映射
    "crates/unbound-app/src/resizable_popup.rs": "8-way resizable popup edges/corners (ADR-0118)",
    "crates/unbound-app/src/auto_scroll_cursor.rs": "middle-click auto-scroll directional cursor",
    "crates/unbound-app/src/control_plane/bridge.rs": "control-plane cursor serialization",
    "crates/unbound-app/src/lib.rs": "platform window cursor mapping",
    "crates/unbound-app/src/core_types.rs": "platform window cursor mapping",
    "crates/unbound-input/src/cursor.rs": "CursorKind enum definition and Handle mapping",
    "crates/unbound-input/src/hit.rs": "Handle::cursor mapping",
    "crates/unbound-input/src/router.rs": "input router cursor priority resolution",
    "apps/showcase/src/main.rs": "showcase platform window cursor mapping",
}

RESIZE_CURSOR_RE = re.compile(r"\bResize(?:EastWest|NorthSouth)\b")

# 已彻底清退的旧手写分割条私有常量、组件与发射器符号（零兼容层硬约束）。
LEGACY_SPLITTER_SYMBOL_RE = re.compile(
    r"\b(?:"
    r"RESIZE_HANDLE_THICKNESS"
    r"|SPLITTER_THICKNESS"
    r"|FRAME_SPLITTER_THICKNESS"
    r"|VRAM_RESIZE_HANDLE_THICKNESS"
    r"|VRAM_SPLITTER_THICKNESS"
    r"|VERTICAL_STRIP_RESIZE_HANDLE_WIDTH"
    r"|MultiSplitGutterWidget"
    r"|emit_resize_handle"
    r")\b"
)

CFG_TEST_ATTR_RE = re.compile(r"#\[\s*cfg\s*\([^]]*\btest\b[^]]*\)\s*\]")
MOD_TESTS_RE = re.compile(
    r"^\s*(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+[A-Za-z0-9_]*test[A-Za-z0-9_]*\b"
)


@dataclass(frozen=True)
class Violation:
    rel_path: str
    line_no: int
    rule_id: str
    reason: str
    snippet: str


@dataclass
class LexerState:
    block_comment_depth: int = 0
    in_string: bool = False
    raw_string_hashes: int | None = None


def is_test_only_path(rel_path: str) -> bool:
    name = pathlib.PurePosixPath(rel_path).name
    return (
        "/tests/" in rel_path
        or "/benches/" in rel_path
        or "/examples/" in rel_path
        or name == "tests.rs"
        or name.endswith("_tests.rs")
        or name.endswith("_test.rs")
    )


def _match_raw_string_start(line: str, i: int) -> tuple[int, int] | None:
    """Detect Rust raw string start (`r"..."`, `r#"..."#`, `br#"..."#`, `cr#"..."#`)."""
    n = len(line)
    if i > 0 and (line[i - 1].isalnum() or line[i - 1] == "_"):
        return None
    j = i
    if line[j] in ("b", "c") and j + 1 < n and line[j + 1] == "r":
        j += 2
    elif line[j] == "r":
        j += 1
    else:
        return None
    hashes = 0
    while j < n and line[j] == "#":
        hashes += 1
        j += 1
    if j < n and line[j] == '"':
        return hashes, j + 1
    return None


def strip_comments_and_strings(line: str, state: LexerState) -> str:
    """Strip `//`, nested `/* ... */` comments, multiline strings, raw strings, and char literals."""
    out: list[str] = []
    i = 0
    n = len(line)
    while i < n:
        ch = line[i]
        nxt = line[i + 1] if i + 1 < n else ""

        if state.block_comment_depth > 0:
            if ch == "/" and nxt == "*":
                state.block_comment_depth += 1
                i += 2
            elif ch == "*" and nxt == "/":
                state.block_comment_depth -= 1
                i += 2
            else:
                i += 1
            continue

        if state.raw_string_hashes is not None:
            if ch == '"':
                hashes = state.raw_string_hashes
                end_idx = i + 1 + hashes
                if end_idx <= n and line[i + 1 : end_idx] == "#" * hashes:
                    state.raw_string_hashes = None
                    i = end_idx
                    continue
            i += 1
            continue

        if state.in_string:
            if ch == "\\" and i + 1 < n:
                i += 2
            elif ch == '"':
                state.in_string = False
                i += 1
            else:
                i += 1
            continue

        if ch == "/" and nxt == "/":
            break
        if ch == "/" and nxt == "*":
            state.block_comment_depth += 1
            i += 2
            continue

        raw_match = _match_raw_string_start(line, i)
        if raw_match is not None:
            hashes, next_i = raw_match
            state.raw_string_hashes = hashes
            i = next_i
            continue

        if ch in ("b", "c") and nxt == '"' and (
            i == 0 or not (line[i - 1].isalnum() or line[i - 1] == "_")
        ):
            state.in_string = True
            i += 2
            continue

        if ch == '"':
            state.in_string = True
            i += 1
            continue

        if ch == "'" and i + 2 < n:
            if line[i + 1] == "\\" and i + 3 < n and line[i + 3] == "'":
                i += 4
                continue
            if line[i + 1] != "\\" and line[i + 2] == "'":
                i += 3
                continue

        out.append(ch)
        i += 1
    return "".join(out)


def split_code_lines(text: str) -> list[str]:
    """Return comment- and string-stripped lines preserving 1-to-1 line indexing."""
    stripped: list[str] = []
    state = LexerState()
    for raw in text.splitlines():
        stripped.append(strip_comments_and_strings(raw, state))
    return stripped


def compute_test_block_mask(code_lines: list[str]) -> list[bool]:
    """Mark lines inside `#[cfg(test)] mod ... { ... }` blocks as test-only."""
    in_test = [False] * len(code_lines)
    pending_cfg_test = False
    brace_depth = 0
    active_test_depth: int | None = None

    for idx, code in enumerate(code_lines):
        if active_test_depth is not None:
            in_test[idx] = True
            brace_depth += code.count("{") - code.count("}")
            if brace_depth <= active_test_depth:
                active_test_depth = None
            continue

        if CFG_TEST_ATTR_RE.search(code):
            pending_cfg_test = True

        if pending_cfg_test:
            stripped = code.strip()
            if MOD_TESTS_RE.match(stripped):
                in_test[idx] = True
                if "{" in code:
                    active_test_depth = brace_depth
                    brace_depth += code.count("{") - code.count("}")
                    if brace_depth <= active_test_depth:
                        active_test_depth = None
                pending_cfg_test = False
                continue
            if stripped and not stripped.startswith("#["):
                # 非 `mod *test*` 的 `#[cfg(test)]` 修饰项，取消 pending。
                pending_cfg_test = False

        brace_depth += code.count("{") - code.count("}")

    return in_test


def check_file(rel_path: str, text: str) -> list[Violation]:
    """Check a single Rust source file for unauthorized resize cursors and legacy splitters."""
    if is_test_only_path(rel_path):
        return []

    raw_lines = text.splitlines()
    code_lines = split_code_lines(text)
    test_mask = compute_test_block_mask(code_lines)
    is_whitelisted = rel_path in ALLOWED_RESIZE_CURSOR_FILES
    violations: list[Violation] = []

    for idx, code in enumerate(code_lines):
        if test_mask[idx]:
            continue

        legacy_match = LEGACY_SPLITTER_SYMBOL_RE.search(code)
        if legacy_match:
            sym = legacy_match.group(0)
            violations.append(
                Violation(
                    rel_path=rel_path,
                    line_no=idx + 1,
                    rule_id="legacy-handwritten-splitter",
                    reason=(
                        f"reintroduced removed handwritten splitter symbol `{sym}`; "
                        "use `SplitterBar`, `emit_splitter_bar`, and `SPLIT_HANDLE` instead"
                    ),
                    snippet=raw_lines[idx].strip(),
                )
            )

        if not is_whitelisted:
            cursor_match = RESIZE_CURSOR_RE.search(code)
            if cursor_match:
                sym = cursor_match.group(0)
                violations.append(
                    Violation(
                        rel_path=rel_path,
                        line_no=idx + 1,
                        rule_id="unauthorized-resize-cursor",
                        reason=(
                            f"non-whitelisted production reference to `{sym}`; "
                            "pane/panel splitters must reuse `SplitterBar` or `emit_splitter_bar` "
                            "(or `splitter_cursor`)"
                        ),
                        snippet=raw_lines[idx].strip(),
                    )
                )

    return violations


def collect_workspace_rs_files() -> dict[str, str]:
    files_text: dict[str, str] = {}
    for scan_dir in WORKSPACE_SCAN_DIRS:
        if not scan_dir.exists():
            continue
        for path in sorted(scan_dir.rglob("*.rs")):
            rel_path = path.relative_to(ROOT).as_posix()
            files_text[rel_path] = path.read_text(encoding="utf-8")
    return files_text


def run_workspace_check() -> tuple[list[Violation], int]:
    files_text = collect_workspace_rs_files()
    violations: list[Violation] = []
    for rel_path, text in sorted(files_text.items()):
        violations.extend(check_file(rel_path, text))
    return violations, len(files_text)


def run_self_test() -> int:
    """Self-test covering positive/negative cases for resize cursor whitelist and legacy symbols."""
    # 1. 非白名单生产文件直接使用 ResizeEastWest / ResizeNorthSouth 必须拦截。
    bad_prod = (
        "fn emit_custom_divider() {\n"
        "    let _ = HitRegion::new(k, 0, 1, r).with_cursor(CursorKind::ResizeEastWest);\n"
        "    let _ = HitRegion::new(k, 0, 1, r).with_cursor(CursorKind::ResizeNorthSouth);\n"
        "}\n"
    )
    res = check_file("crates/unbound-app/src/custom_panel.rs", bad_prod)
    assert len(res) == 2 and all(v.rule_id == "unauthorized-resize-cursor" for v in res), res

    # 2. 注释、普通字符串、多行字符串、原始字符串与 #[cfg(test)] mod tests 必须放行。
    ignored = (
        "// CursorKind::ResizeEastWest in comment\n"
        "/* nested /* CursorKind::ResizeNorthSouth */ comment */\n"
        'let s = "CursorKind::ResizeEastWest";\n'
        'let raw = r#"CursorKind::ResizeNorthSouth"#;\n'
        "#[cfg(test)]\n"
        "mod tests {\n"
        "    fn ok() { let _ = CursorKind::ResizeEastWest; }\n"
        "}\n"
    )
    assert not check_file("crates/unbound-app/src/custom_panel.rs", ignored)

    # 3. 测试目录与 *_tests.rs 文件自动跳过。
    assert not check_file(
        "crates/unbound-app/tests/integration/custom.rs",
        "let _ = CursorKind::ResizeEastWest;\n",
    )
    assert not check_file(
        "crates/unbound-widgets/src/foo_tests.rs",
        "let _ = CursorKind::ResizeNorthSouth;\n",
    )

    # 4. 白名单官方原语文件放行 Resize 光标。
    assert not check_file(
        "crates/unbound-widgets/src/splitter_bar.rs",
        "pub fn c() -> CursorKind { CursorKind::ResizeEastWest }\n",
    )

    # 5. 已清退旧手写分割条常量/组件/函数在任何生产文件（含白名单）均拦截。
    legacy_code = (
        "const RESIZE_HANDLE_THICKNESS: f32 = 6.0;\n"
        "const SPLITTER_THICKNESS: f32 = 4.0;\n"
        "const FRAME_SPLITTER_THICKNESS: f32 = 5.0;\n"
        "const VRAM_RESIZE_HANDLE_THICKNESS: f32 = 6.0;\n"
        "const VRAM_SPLITTER_THICKNESS: f32 = 5.0;\n"
        "pub const VERTICAL_STRIP_RESIZE_HANDLE_WIDTH: f32 = 6.0;\n"
        "struct MultiSplitGutterWidget;\n"
        "fn emit_resize_handle() {}\n"
    )
    legacy_res = check_file("crates/unbound-widgets/src/splitter_bar.rs", legacy_code)
    assert len(legacy_res) == 8 and all(
        v.rule_id == "legacy-handwritten-splitter" for v in legacy_res
    ), legacy_res

    print("PASS: check_splitter_hygiene.py --self-test (all rules + lexer verified)")
    return 0


def main(argv: list[str]) -> int:
    if "--self-test" in argv:
        return run_self_test()

    violations, scanned_files = run_workspace_check()
    if violations:
        print(
            f"FAIL: check_splitter_hygiene.py found {len(violations)} violation(s):",
            file=sys.stderr,
        )
        for v in violations:
            print(
                f"  - {v.rel_path}:{v.line_no} [{v.rule_id}] {v.reason}",
                file=sys.stderr,
            )
            if v.snippet:
                print(f"      {v.snippet}", file=sys.stderr)
        return 1

    print(
        f"PASS: check_splitter_hygiene.py "
        f"({scanned_files} Rust file(s) scanned, {len(ALLOWED_RESIZE_CURSOR_FILES)} whitelisted, "
        f"0 unauthorized resize cursors, 0 legacy handwritten splitters)"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
