#!/usr/bin/env python3
"""Static anti-bypass gate for the multi-layer drag guard system (ADR-0140 / #2069).

Enforces four anti-regression invariants without requiring compilation:
1. `legacy-requires-hold-gate`: zero residual or reintroduced `requires_hold_gate`
   boolean bypass fields/references across `crates/` and `apps/`.
2. `duplicate-reorder-drag-session`: exactly one `struct ReorderDragSession`
   definition across `crates/` and `apps/`, residing in
   `crates/unbound-widgets/src/reorder/drag.rs`.
3. `drag-guard-clock-or-test-bypass`: zero `Instant::now()`, `SystemTime::now()`,
   `cfg!(test)`, or non-test-module `#[cfg(test)]` bypasses inside
   `crates/unbound-workspace/src/drag_guard.rs` production code.
4. `scattered-drag-threshold`: no handwritten drag threshold/dwell/hold numeric
   constants in `crates/unbound-widgets/src/` bypassing `DragGuardSession` /
   `DEFAULT_GUARD_*` (excluding explicitly audited non-payload exemptions).

Exemption policy:
- Comments and string literals are stripped before code pattern checks.
- Audited one-off exceptions for `scattered-drag-threshold` may carry an inline
  `drag-guard-hygiene-ok` marker on the same line or the immediately preceding line.
- Rules 1, 2, and 3 accept zero exemptions.
"""

from __future__ import annotations

from dataclasses import dataclass
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

# 全仓 Rust 源码扫描目录（覆盖核心框架、控件与示例应用）。
WORKSPACE_SCAN_DIRS: tuple[pathlib.Path, ...] = (
    ROOT / "crates",
    ROOT / "apps",
)

# 唯一合法的 `ReorderDragSession` 定义文件（ADR-0140 / #2068 收口后单源）。
OFFICIAL_REORDER_SESSION_FILE = "crates/unbound-widgets/src/reorder/drag.rs"

# 确定性单调时钟守卫核心实现文件（严禁读取实时墙钟或埋入测试旁路）。
DRAG_GUARD_CORE_FILE = "crates/unbound-workspace/src/drag_guard.rs"

# 控件层阈值常量扫描目录。
WIDGETS_SRC_DIR = ROOT / "crates" / "unbound-widgets" / "src"

ESCAPE_MARKER = "drag-guard-hygiene-ok"

# 经审计的非载荷拖拽常量白名单：仅限 WorkspaceTopology (ADR-0067) 与 DirectManipulation 滚动条。
EXEMPT_WIDGET_THRESHOLD_CONSTS: frozenset[tuple[str, str]] = frozenset(
    {
        ("crates/unbound-widgets/src/tabs.rs", "TAB_TEAR_OFF_THRESHOLD"),
        ("crates/unbound-widgets/src/scroll.rs", "AUTO_SCROLL_DRAG_THRESHOLD"),
    }
)

REQUIRES_HOLD_GATE_RE = re.compile(r"\brequires_hold_gate\b")
REORDER_SESSION_STRUCT_RE = re.compile(
    r"\b(?:pub(?:\s*\([^)]*\))?\s+)?struct\s+ReorderDragSession\b"
)
WALL_CLOCK_RE = re.compile(
    r"\b(?:(?:std::time::)?Instant|(?:std::time::)?SystemTime)\s*::\s*now\s*\("
)
CFG_TEST_ATTR_RE = re.compile(r"#\[\s*cfg\s*\([^]]*\btest\b[^]]*\)\s*\]")
CFG_TEST_MACRO_RE = re.compile(r"\bcfg!\s*\([^)]*\btest\b[^)]*\)")
MOD_TESTS_RE = re.compile(r"^\s*(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+[A-Za-z0-9_]*test[A-Za-z0-9_]*\b")

# 匹配控件层中疑似手写拖拽门槛/停留/武装阈值的数值常量声明。
WIDGET_DRAG_THRESHOLD_CONST_RE = re.compile(
    r"\bconst\s+(?P<name>[A-Z0-9_]*(?:"
    r"DRAG[A-Z0-9_]*(?:THRESHOLD|START|HOLD|DWELL|INTENT|DELAY|DISTANCE)"
    r"|(?:THRESHOLD|START|HOLD|DWELL|INTENT|DELAY)[A-Z0-9_]*DRAG"
    r"|HOLD_GATE[A-Z0-9_]*"
    r")[A-Z0-9_]*)\s*:\s*(?:f32|f64|u64|u32|usize|i32|i64)\s*=\s*(?P<rhs>[^;]+)"
)
NUMERIC_LITERAL_RE = re.compile(
    r"^\s*-?(?:0[xX][0-9a-fA-F_]+|\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d+)?)(?:f32|f64|u64|u32|usize|i32|i64)?\s*$"
)
GUARD_CONST_REF_RE = re.compile(r"\b(?:DEFAULT_GUARD_|MIN_GUARD_)")


@dataclass(frozen=True)
class Violation:
    rel_path: str
    line_no: int
    rule_id: str
    reason: str
    snippet: str


def has_escape_marker(lines: list[str], idx: int) -> bool:
    if ESCAPE_MARKER in lines[idx]:
        return True
    if idx > 0 and ESCAPE_MARKER in lines[idx - 1]:
        return True
    return False


def strip_comments_and_strings(line: str, block_comment_depth: int) -> tuple[str, int]:
    """Strip `//`, nested `/* ... */` comments, and string/char literals."""
    out: list[str] = []
    i = 0
    n = len(line)
    in_string = False
    while i < n:
        ch = line[i]
        nxt = line[i + 1] if i + 1 < n else ""
        if block_comment_depth > 0:
            if ch == "/" and nxt == "*":
                block_comment_depth += 1
                i += 2
            elif ch == "*" and nxt == "/":
                block_comment_depth -= 1
                i += 2
            else:
                i += 1
            continue
        if in_string:
            if ch == "\\" and i + 1 < n:
                i += 2
            elif ch == '"':
                in_string = False
                i += 1
            else:
                i += 1
            continue
        if ch == "/" and nxt == "/":
            break
        if ch == "/" and nxt == "*":
            block_comment_depth += 1
            i += 2
            continue
        if ch == '"':
            in_string = True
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
    return "".join(out), block_comment_depth


def split_code_lines(text: str) -> list[str]:
    """Return comment- and string-stripped lines preserving 1-to-1 line indexing."""
    stripped: list[str] = []
    block_depth = 0
    for raw in text.splitlines():
        code, block_depth = strip_comments_and_strings(raw, block_depth)
        stripped.append(code)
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
                # 非 `mod tests` 的 `#[cfg(test)]` 修饰项，取消 pending。
                pending_cfg_test = False

        brace_depth += code.count("{") - code.count("}")

    return in_test


def check_requires_hold_gate(rel_path: str, text: str) -> list[Violation]:
    raw_lines = text.splitlines()
    code_lines = split_code_lines(text)
    violations: list[Violation] = []
    for idx, code in enumerate(code_lines):
        if REQUIRES_HOLD_GATE_RE.search(code):
            violations.append(
                Violation(
                    rel_path=rel_path,
                    line_no=idx + 1,
                    rule_id="legacy-requires-hold-gate",
                    reason=(
                        "reintroduced removed `requires_hold_gate` boolean bypass "
                        "(use required `safety: DropSafetyClass` instead)"
                    ),
                    snippet=raw_lines[idx].strip(),
                )
            )
    return violations


def check_reorder_session_definitions(
    files_text: dict[str, str],
) -> list[Violation]:
    violations: list[Violation] = []
    official_count = 0
    for rel_path, text in sorted(files_text.items()):
        raw_lines = text.splitlines()
        code_lines = split_code_lines(text)
        test_mask = compute_test_block_mask(code_lines)
        for idx, code in enumerate(code_lines):
            if test_mask[idx]:
                continue
            if REORDER_SESSION_STRUCT_RE.search(code):
                if rel_path == OFFICIAL_REORDER_SESSION_FILE:
                    official_count += 1
                    if official_count > 1:
                        violations.append(
                            Violation(
                                rel_path=rel_path,
                                line_no=idx + 1,
                                rule_id="duplicate-reorder-drag-session",
                                reason=(
                                    "multiple `struct ReorderDragSession` definitions "
                                    "inside the official reorder module"
                                ),
                                snippet=raw_lines[idx].strip(),
                            )
                        )
                else:
                    violations.append(
                        Violation(
                            rel_path=rel_path,
                            line_no=idx + 1,
                            rule_id="duplicate-reorder-drag-session",
                            reason=(
                                "duplicate `struct ReorderDragSession` outside "
                                f"`{OFFICIAL_REORDER_SESSION_FILE}`"
                            ),
                            snippet=raw_lines[idx].strip(),
                        )
                    )
    if official_count == 0 and OFFICIAL_REORDER_SESSION_FILE in files_text:
        violations.append(
            Violation(
                rel_path=OFFICIAL_REORDER_SESSION_FILE,
                line_no=1,
                rule_id="duplicate-reorder-drag-session",
                reason="expected canonical `struct ReorderDragSession` definition is missing",
                snippet="",
            )
        )
    return violations


def check_drag_guard_core_purity(rel_path: str, text: str) -> list[Violation]:
    """Ensure `drag_guard.rs` production code never reads wall clocks or adds test bypasses."""
    raw_lines = text.splitlines()
    code_lines = split_code_lines(text)
    violations: list[Violation] = []

    brace_depth = 0
    in_test_mod_depth: int | None = None

    for idx, code in enumerate(code_lines):
        if in_test_mod_depth is not None:
            brace_depth += code.count("{") - code.count("}")
            if brace_depth <= in_test_mod_depth:
                in_test_mod_depth = None
            continue

        for _ in WALL_CLOCK_RE.finditer(code):
            violations.append(
                Violation(
                    rel_path=rel_path,
                    line_no=idx + 1,
                    rule_id="drag-guard-clock-or-test-bypass",
                    reason=(
                        "wall-clock call (`Instant::now` / `SystemTime::now`) forbidden in "
                        "`DragGuardSession`; drive deterministically via explicit `now_ms: u64`"
                    ),
                    snippet=raw_lines[idx].strip(),
                )
            )

        if CFG_TEST_MACRO_RE.search(code):
            violations.append(
                Violation(
                    rel_path=rel_path,
                    line_no=idx + 1,
                    rule_id="drag-guard-clock-or-test-bypass",
                    reason=(
                        "`cfg!(test)` bypass forbidden in `DragGuardSession` production logic"
                    ),
                    snippet=raw_lines[idx].strip(),
                )
            )

        if CFG_TEST_ATTR_RE.search(code):
            # 仅允许顶层（brace_depth == 0）且紧跟 `mod *test*` 的单元测试模块。
            is_top_level_test_mod = False
            if brace_depth == 0:
                for lookahead in range(idx + 1, min(idx + 5, len(code_lines))):
                    next_stripped = code_lines[lookahead].strip()
                    if not next_stripped or next_stripped.startswith("#["):
                        continue
                    if MOD_TESTS_RE.match(next_stripped):
                        is_top_level_test_mod = True
                    break
            if is_top_level_test_mod:
                if "{" in code:
                    in_test_mod_depth = brace_depth
                else:
                    # 推迟到真正遇到 `mod tests {` 时再进入 test_mod。
                    for lookahead in range(idx + 1, min(idx + 5, len(code_lines))):
                        if "{" in code_lines[lookahead]:
                            # 标记将在后续循环处理。
                            break
                # 如果下一行就是 `mod tests {`，在下一行开始跳过。
            else:
                violations.append(
                    Violation(
                        rel_path=rel_path,
                        line_no=idx + 1,
                        rule_id="drag-guard-clock-or-test-bypass",
                        reason=(
                            "non-test-module `#[cfg(test)]` gate bypass forbidden in "
                            "`DragGuardSession` production logic"
                        ),
                        snippet=raw_lines[idx].strip(),
                    )
                )
        elif brace_depth == 0 and MOD_TESTS_RE.match(code.strip()) and idx > 0:
            # 检查前几行是否有顶层 `#[cfg(test)]`。
            for back in range(idx - 1, max(-1, idx - 5), -1):
                prev = code_lines[back].strip()
                if not prev:
                    continue
                if CFG_TEST_ATTR_RE.search(prev):
                    if "{" in code:
                        in_test_mod_depth = brace_depth
                    break
                if not prev.startswith("#["):
                    break

        brace_depth += code.count("{") - code.count("}")
        if in_test_mod_depth is not None and brace_depth <= in_test_mod_depth:
            in_test_mod_depth = None

    return violations


def check_widget_drag_thresholds(rel_path: str, text: str) -> list[Violation]:
    """Intercept handwritten drag threshold/dwell/hold numeric constants in `unbound-widgets`."""
    raw_lines = text.splitlines()
    code_lines = split_code_lines(text)
    test_mask = compute_test_block_mask(code_lines)
    violations: list[Violation] = []

    for idx, code in enumerate(code_lines):
        if test_mask[idx]:
            continue
        match = WIDGET_DRAG_THRESHOLD_CONST_RE.search(code)
        if not match:
            continue
        const_name = match.group("name")
        rhs = match.group("rhs").strip()
        if (rel_path, const_name) in EXEMPT_WIDGET_THRESHOLD_CONSTS:
            continue
        if GUARD_CONST_REF_RE.search(rhs):
            continue
        if not NUMERIC_LITERAL_RE.match(rhs):
            continue
        if has_escape_marker(raw_lines, idx):
            continue
        violations.append(
            Violation(
                rel_path=rel_path,
                line_no=idx + 1,
                rule_id="scattered-drag-threshold",
                reason=(
                    f"handwritten drag threshold constant `{const_name}` in `unbound-widgets` "
                    "(derive from `DragGuardSession` / `DEFAULT_GUARD_*` instead)"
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


def run_workspace_check() -> list[Violation]:
    files_text = collect_workspace_rs_files()
    violations: list[Violation] = []

    for rel_path, text in sorted(files_text.items()):
        violations.extend(check_requires_hold_gate(rel_path, text))
        if rel_path.startswith("crates/unbound-widgets/src/"):
            violations.extend(check_widget_drag_thresholds(rel_path, text))

    violations.extend(check_reorder_session_definitions(files_text))

    if DRAG_GUARD_CORE_FILE in files_text:
        violations.extend(
            check_drag_guard_core_purity(
                DRAG_GUARD_CORE_FILE, files_text[DRAG_GUARD_CORE_FILE]
            )
        )
    else:
        violations.append(
            Violation(
                rel_path=DRAG_GUARD_CORE_FILE,
                line_no=1,
                rule_id="drag-guard-clock-or-test-bypass",
                reason="missing canonical `drag_guard.rs` implementation file",
                snippet="",
            )
        )

    return violations


def run_self_test() -> int:
    """Self-test covering positive and negative cases for all 4 anti-bypass rules."""
    # 1. requires_hold_gate：代码命中必拦截，注释/字符串忽略。
    assert check_requires_hold_gate(
        "crates/demo/src/lib.rs",
        "let r = DropResponse::Accept { requires_hold_gate: false };\n",
    ), "expected legacy requires_hold_gate to be flagged"
    assert not check_requires_hold_gate(
        "crates/demo/src/lib.rs",
        '// migrated from requires_hold_gate\nlet s = "requires_hold_gate";\n',
    ), "comments and string literals should not trigger legacy-requires-hold-gate"

    # 2. ReorderDragSession 重名：仅允许官方单源。
    dup_res = check_reorder_session_definitions(
        {
            OFFICIAL_REORDER_SESSION_FILE: "pub struct ReorderDragSession { a: u8 }\n",
            "crates/unbound-widgets/src/other.rs": "pub struct ReorderDragSession { b: u8 }\n",
        }
    )
    assert len(dup_res) == 1 and dup_res[0].rule_id == "duplicate-reorder-drag-session"
    ok_res = check_reorder_session_definitions(
        {
            OFFICIAL_REORDER_SESSION_FILE: "pub struct ReorderDragSession { a: u8 }\n",
            "crates/unbound-widgets/src/other.rs": "pub struct ReorderableCardDrag;\n",
        }
    )
    assert not ok_res, f"unexpected violation for canonical ReorderDragSession: {ok_res}"

    # 3. drag_guard.rs 时钟与 #[cfg(test)] 旁路：拦截生产代码中的 Instant::now / SystemTime::now / cfg(test)，放行顶层 mod tests。
    bad_clock = check_drag_guard_core_purity(
        DRAG_GUARD_CORE_FILE,
        "pub fn now() { let _ = Instant::now(); let _ = std::time::SystemTime::now(); }\n",
    )
    assert len(bad_clock) == 2
    bad_cfg_fn = check_drag_guard_core_purity(
        DRAG_GUARD_CORE_FILE,
        "impl DragGuardSession {\n    #[cfg(test)]\n    pub fn skip_guard(&mut self) {}\n}\n",
    )
    assert len(bad_cfg_fn) == 1
    bad_cfg_macro = check_drag_guard_core_purity(
        DRAG_GUARD_CORE_FILE,
        "pub fn min_ms() -> u64 { if cfg!(test) { 0 } else { 220 } }\n",
    )
    assert len(bad_cfg_macro) == 1
    good_core = check_drag_guard_core_purity(
        DRAG_GUARD_CORE_FILE,
        (
            "pub struct DragGuardSession;\n"
            "impl DragGuardSession { pub fn tick(&mut self, _now_ms: u64) {} }\n"
            "#[cfg(test)]\n"
            "mod tests {\n"
            "    #[test]\n"
            "    fn ok() { let _ = Instant::now(); }\n"
            "}\n"
        ),
    )
    assert not good_core, f"unexpected violation in valid drag_guard.rs: {good_core}"

    # 4. unbound-widgets 散落拖拽阈值常量：拦截手写数字，放行 DEFAULT_GUARD_*、白名单与显式豁免。
    bad_thresh = check_widget_drag_thresholds(
        "crates/unbound-widgets/src/custom_list.rs",
        "const CUSTOM_DRAG_THRESHOLD_DP: f32 = 5.0;\n",
    )
    assert len(bad_thresh) == 1 and bad_thresh[0].rule_id == "scattered-drag-threshold"
    good_guard_ref = check_widget_drag_thresholds(
        "crates/unbound-widgets/src/reorder/drag.rs",
        "pub const REORDER_DRAG_THRESHOLD_DP: f32 = DEFAULT_GUARD_REORDER_DRAG_START_DP as f32;\n",
    )
    assert not good_guard_ref
    good_exempt = check_widget_drag_thresholds(
        "crates/unbound-widgets/src/tabs.rs",
        "pub const TAB_TEAR_OFF_THRESHOLD: f32 = 36.0;\n",
    )
    assert not good_exempt
    good_marker = check_widget_drag_thresholds(
        "crates/unbound-widgets/src/custom_list.rs",
        "// drag-guard-hygiene-ok: audited non-payload direct manipulation\nconst CUSTOM_DRAG_THRESHOLD_DP: f32 = 5.0;\n",
    )
    assert not good_marker

    print("PASS: check_drag_guard_hygiene.py --self-test (all 4 rules verified)")
    return 0


def main(argv: list[str]) -> int:
    if "--self-test" in argv:
        return run_self_test()

    violations = run_workspace_check()
    if violations:
        print(
            f"FAIL: check_drag_guard_hygiene.py found {len(violations)} violation(s):",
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
        "PASS: check_drag_guard_hygiene.py "
        "(zero requires_hold_gate, single ReorderDragSession, deterministic DragGuardSession, clean widget thresholds)"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
