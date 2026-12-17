#!/usr/bin/env python3
"""Static anti-bypass gate for the multi-layer drag guard system (ADR-0140 / #2069).

Enforces five anti-regression invariants without requiring compilation:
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
5. `synthetic-drag-guard-clock`: zero production calls to `finish_pointer_up_at`
   or `evaluate_release` passing `min_intent_ms`, `MIN_GUARD_INTENT_MS`, or a
   hardcoded non-zero numeric literal as `now_ms`.

Exemption policy:
- Comments, multiline strings, and Rust raw strings (`r"..."`, `r#"..."#`, etc.)
  are stripped before code pattern checks.
- Audited one-off exceptions for `scattered-drag-threshold` may carry an inline
  `drag-guard-hygiene-ok` marker on the same line or the immediately preceding line.
- Rules 1, 2, 3, and 5 accept zero exemptions.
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
INT_LITERAL_RE = re.compile(
    r"^\s*(?P<val>0[xX][0-9a-fA-F_]+|0[oO][0-7_]+|0[bB][01_]+|\d[\d_]*)(?:_?(?:u64|u32|u128|usize|i64|i32|isize))?\s*$"
)
GUARD_CONST_REF_RE = re.compile(r"\b(?:DEFAULT_GUARD_|MIN_GUARD_)")
SYNTHETIC_CLOCK_IDENT_RE = re.compile(r"\b(?:min_intent_ms|MIN_GUARD_INTENT_MS)\b")
RELEASE_CALL_RE = re.compile(r"\.\s*(?P<method>finish_pointer_up_at|evaluate_release)\s*\(")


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


def has_escape_marker(lines: list[str], idx: int) -> bool:
    if ESCAPE_MARKER in lines[idx]:
        return True
    if idx > 0 and ESCAPE_MARKER in lines[idx - 1]:
        return True
    return False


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
    """If `line[i:]` starts a Rust raw string (`r"..."`, `r#"..."#`, `br#"..."#`, `cr#"..."#`),
    return `(hash_count, next_index_after_opening_quote)`.
    """
    n = len(line)
    # Must not be part of a longer identifier (e.g. `foo_r"`).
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
                # 非 `mod tests` 的 `#[cfg(test)]` 修饰项，取消 pending。
                pending_cfg_test = False

        brace_depth += code.count("{") - code.count("}")

    return in_test


def _extract_balanced_call_args(joined_code: str, open_paren_idx: int) -> list[str] | None:
    """Extract top-level comma-separated argument expressions starting at `(`."""
    depth = 0
    bracket_depth = 0
    brace_depth = 0
    args: list[str] = []
    cur: list[str] = []
    i = open_paren_idx
    n = len(joined_code)
    while i < n:
        ch = joined_code[i]
        if ch == "(":
            depth += 1
            if depth > 1:
                cur.append(ch)
        elif ch == ")":
            depth -= 1
            if depth == 0:
                tail = "".join(cur).strip()
                if tail or args:
                    args.append(tail)
                return args
            cur.append(ch)
        elif ch == "[":
            bracket_depth += 1
            cur.append(ch)
        elif ch == "]":
            bracket_depth = max(0, bracket_depth - 1)
            cur.append(ch)
        elif ch == "{":
            brace_depth += 1
            cur.append(ch)
        elif ch == "}":
            brace_depth = max(0, brace_depth - 1)
            cur.append(ch)
        elif ch == "," and depth == 1 and bracket_depth == 0 and brace_depth == 0:
            args.append("".join(cur).strip())
            cur = []
        else:
            if depth >= 1:
                cur.append(ch)
        i += 1
    return None


def _is_nonzero_int_literal(expr: str) -> bool:
    m = INT_LITERAL_RE.match(expr)
    if not m:
        return False
    raw = m.group("val").replace("_", "")
    try:
        return int(raw, 0) != 0
    except ValueError:
        return False


def check_synthetic_clock_bypass(rel_path: str, text: str) -> list[Violation]:
    """Forbid production code from passing `min_intent_ms`, `MIN_GUARD_INTENT_MS`,
    or a hardcoded non-zero numeric literal as `now_ms` to `finish_pointer_up_at`
    or `evaluate_release`.
    """
    if is_test_only_path(rel_path):
        return []
    raw_lines = text.splitlines()
    code_lines = split_code_lines(text)
    test_mask = compute_test_block_mask(code_lines)

    # Mask test lines with empty strings while keeping 1-to-1 line offsets.
    prod_lines = ["" if test_mask[i] else code_lines[i] for i in range(len(code_lines))]
    joined = "\n".join(prod_lines)

    violations: list[Violation] = []
    for match in RELEASE_CALL_RE.finditer(joined):
        method = match.group("method")
        open_paren_idx = match.end() - 1
        args = _extract_balanced_call_args(joined, open_paren_idx)
        if not args:
            continue
        # Remove empty trailing element from trailing comma.
        if args and args[-1] == "":
            args = args[:-1]
        now_arg_idx = 0 if method == "finish_pointer_up_at" else 3
        if len(args) <= now_arg_idx:
            continue
        now_expr = args[now_arg_idx].strip()
        if not now_expr:
            continue

        is_forbidden_ident = bool(SYNTHETIC_CLOCK_IDENT_RE.search(now_expr))
        is_forbidden_literal = _is_nonzero_int_literal(now_expr)
        if not (is_forbidden_ident or is_forbidden_literal):
            continue

        line_no = joined.count("\n", 0, match.start()) + 1
        snippet = raw_lines[line_no - 1].strip() if 0 < line_no <= len(raw_lines) else ""
        violations.append(
            Violation(
                rel_path=rel_path,
                line_no=line_no,
                rule_id="synthetic-drag-guard-clock",
                reason=(
                    f"production `{method}` passes synthetic `now_ms` (`{now_expr}`); "
                    "pass a real monotonic event timestamp instead of bypassing the 120ms intent gate"
                ),
                snippet=snippet,
            )
        )
    return violations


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
        violations.extend(check_synthetic_clock_bypass(rel_path, text))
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
    """Self-test covering positive and negative cases for all 5 anti-bypass rules and lexer."""
    # 0. Multiline string & raw string stripping.
    raw_and_multi = (
        'let a = "line1\nrequires_hold_gate\nline3";\n'
        'let b = r#"raw1\nrequires_hold_gate\n"not_end"\n"#;\n'
        'let c = r##"raw2\n"# still raw requires_hold_gate\n"##;\n'
        'let d = r"single raw requires_hold_gate";\n'
    )
    assert not check_requires_hold_gate(
        "crates/demo/src/lib.rs", raw_and_multi
    ), "multiline and raw strings must be stripped cleanly"
    assert check_requires_hold_gate(
        "crates/demo/src/lib.rs",
        'let c = r#"ok"#;\nlet bad = requires_hold_gate;\n',
    ), "code immediately following raw string must still be scanned"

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

    # 5. 生产代码合成时钟旁路：拦截 finish_pointer_up_at / evaluate_release 传入 min_intent_ms / MIN_GUARD_INTENT_MS / 非零硬编码数字。
    bad_synth_calls = (
        "fn on_up(session: &mut S, guard: &mut G, cfg: &C, start: u64) {\n"
        "    let _ = session.finish_pointer_up_at(120);\n"
        "    let _ = session.finish_pointer_up_at(start + cfg.min_intent_ms);\n"
        "    let _ = session.finish_pointer_up_at(MIN_GUARD_INTENT_MS);\n"
        "    let _ = guard.evaluate_release(\n"
        "        [10.0, 20.0],\n"
        "        Some(target),\n"
        "        &resp,\n"
        "        1_500u64,\n"
        "    );\n"
        "    let _ = guard.evaluate_release([0.0, 0.0], None, &resp, start + MIN_GUARD_INTENT_MS);\n"
        "}\n"
    )
    synth_res = check_synthetic_clock_bypass("crates/unbound-widgets/src/list.rs", bad_synth_calls)
    assert len(synth_res) == 5 and all(v.rule_id == "synthetic-drag-guard-clock" for v in synth_res), synth_res

    good_synth_calls = (
        "fn on_up(session: &mut S, guard: &mut G, now_ms: u64) {\n"
        "    let _ = session.finish_pointer_up_at(now_ms);\n"
        "    let _ = guard.evaluate_release([10.0, 20.0], Some(target), &resp, now_ms);\n"
        "}\n"
        "#[cfg(test)]\n"
        "mod tests {\n"
        "    fn ok(session: &mut S) { let _ = session.finish_pointer_up_at(120); }\n"
        "}\n"
    )
    assert not check_synthetic_clock_bypass("crates/unbound-widgets/src/list.rs", good_synth_calls)
    assert not check_synthetic_clock_bypass(
        "crates/unbound-widgets/src/reorder/tests.rs",
        "fn ok(session: &mut S) { let _ = session.finish_pointer_up_at(120); }\n",
    )

    print("PASS: check_drag_guard_hygiene.py --self-test (all 5 rules + lexer verified)")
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
        "(zero requires_hold_gate, single ReorderDragSession, deterministic DragGuardSession, "
        "clean widget thresholds, zero synthetic clock bypasses)"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
