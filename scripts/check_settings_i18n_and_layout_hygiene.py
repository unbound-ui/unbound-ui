#!/usr/bin/env python3
"""Static anti-regression gate for settings i18n and layout hygiene (Spec #2052 / #2055).

Guards production Rust sources against three high-risk regression classes:
1. Unlocalized natural-language string literals in `crates/unbound-settings/src/view/**/*.rs`
   (excluding `i18n.rs`, `schema_i18n.rs`, `tests.rs`, `#[cfg(test)]` blocks, and comments;
   built-in localized strings live in `crates/unbound-settings/locales/**/*.toml` and
   `crates/unbound-settings-core/locales/**/*.toml` via `unbound-i18n-codegen`)
   passed directly into UI text/card/button/badge/select/placeholder APIs.
2. Nesting `row_start(` directly inside a horizontal flex container (`.row()`, `row_start(`,
   `row_end(`, `row_between(`, `row_center(`) across `crates/` and `apps/`, which causes the
   inner `width: 100%; flex_shrink: 0` container to push trailing siblings out of bounds.
3. Calling deprecated `TextInputDesc::with_label(` in `crates/unbound-settings/src/**`
   (use `with_accessible_name(...)` for a11y labels or `with_value(...)` / `TextInputDesc::text(...)`
   for controlled text).

Exemption policy:
- `#[cfg(test)]` blocks, `tests/` directories, `tests.rs` files, and comments are ignored.
- Audited exceptions may carry an inline `settings-hygiene-ok` marker on the same line
  or the immediately preceding line.
"""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

SCAN_DIRS = [
    ROOT / "crates",
    ROOT / "apps",
]

SETTINGS_VIEW_DIR = ROOT / "crates" / "unbound-settings" / "src" / "view"
SETTINGS_SRC_DIR = ROOT / "crates" / "unbound-settings" / "src"

ESCAPE_MARKER = "settings-hygiene-ok"

CFG_TEST_RE = re.compile(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]")

# Rule 1: UI-facing calls in settings view layer and allowlisted domain data files
# that must receive localized strings. Never blindly scan generic widget descriptors
# under `crates/unbound-widgets/src/`.
RULE1_ALLOWLIST_FILES: frozenset[str] = frozenset(
    {
        "crates/unbound-settings-core/src/maintenance.rs",
        "crates/unbound-settings/src/reset.rs",
        "crates/unbound-settings/src/state.rs",
        "crates/unbound-settings/src/install_artifacts.rs",
    }
)
RULE1_ALLOWLIST_DIRS: tuple[str, ...] = (
    "crates/unbound-updater-ui/src/",
)

UI_TEXT_CALL_RE = re.compile(
    r"(?:"
    r"\.(?:card|card_with_reset|full_width_card|full_width_card_with_action|section|expander|sub_row|sub_card|with_placeholder|with_accessible_name|text_primary|text_secondary|text_muted|text_semibold|text_caption|checkbox|tooltip|info_bar|banner)\s*\("
    r"|\b(?:ButtonDesc::label|BadgeDesc::new|SelectDesc::new|StandardAlertDialog::new|AlertDialogAction::new|SwitchDesc::labeled|InfoBarDesc::new|BannerDesc::new|AlertDesc::new|TooltipDesc::new)\s*\("
    r")"
)

# Natural-language literal detector: at least one 3+ letter ASCII word (excluding pure
# technical tokens/protocols/units/acronyms/keys) or any CJK character.
STRING_LITERAL_RE = re.compile(r'"((?:\\.|[^"\\])*)"')
CJK_RE = re.compile(r"[\u4e00-\u9fff\u3040-\u30ff\uac00-\ud7af]")
ASCII_WORD_RE = re.compile(r"[A-Za-z]{3,}")

TECHNICAL_WORDS: frozenset[str] = frozenset(
    {
        # Acronyms, protocols, units, technical formats, font/code tokens
        "api",
        "app",
        "arg",
        "args",
        "auto",
        "bin",
        "cfg",
        "cli",
        "cpu",
        "css",
        "csv",
        "dir",
        "dns",
        "dpi",
        "env",
        "exe",
        "fps",
        "ftp",
        "gbps",
        "gib",
        "gpu",
        "gui",
        "hex",
        "host",
        "html",
        "http",
        "https",
        "icon",
        "ipc",
        "ipv",
        "json",
        "kbps",
        "kib",
        "lan",
        "localhost",
        "log",
        "mbps",
        "mcp",
        "mib",
        "nav",
        "pac",
        "path",
        "pdf",
        "png",
        "port",
        "rgb",
        "rgba",
        "rpc",
        "sec",
        "sha",
        "socks",
        "sql",
        "ssh",
        "ssl",
        "stdio",
        "svg",
        "tcp",
        "tib",
        "tls",
        "tmp",
        "toml",
        "udp",
        "uri",
        "url",
        "utf",
        "var",
        "ver",
        "vram",
        "vsync",
        "wasm",
        "webp",
        "win",
        "wss",
        "xml",
        "yaml",
        "yml",
        # Format specifiers / technical placeholders
        "ctrl",
        "alt",
        "shift",
        "cmd",
        "meta",
        "esc",
        "tab",
        "enter",
        "space",
        "del",
        "ins",
        "home",
        "end",
        "pgup",
        "pgdn",
        # Technical debug / role / key prefixes
        "settings",
        "section",
        "card",
        "row",
        "col",
        "box",
        "btn",
        "idx",
        "key",
        "val",
        "fmt",
        "str",
        "num",
        "min",
        "max",
        "avg",
        "err",
        "warn",
        "info",
        "debug",
        "trace",
        # Known technical brand/mode names
        "fifo",
        "mailbox",
        "immediate",
        "vulkan",
        "dx12",
        "metal",
        "opengl",
        "fluent",
        "mica",
        "acrylic",
        "winui",
        "unbound",
        "github",
        "semver",
    }
)

# Rule 2: Horizontal container openers and nested `row_start(`.
HORIZONTAL_METHOD_OPEN_RE = re.compile(
    r"\.(?:row_start|row_end|row_between|row_center)\s*\([^;]*\|\s*([A-Za-z_][A-Za-z0-9_]*)\s*(?:,\s*[A-Za-z_][A-Za-z0-9_]*\s*)?\|\s*\{"
)
ROW_DESC_RE = re.compile(r"\.row\s*\(\s*\)")
CONTAINER_CLOSURE_RE = re.compile(
    r"\.container(?:_semantic)?\s*\([^;]*\|\s*([A-Za-z_][A-Za-z0-9_]*)\s*\|\s*\{"
)
ROW_START_CALL_RE = re.compile(r"\b([A-Za-z_][A-Za-z0-9_]*)\.row_start\s*\(")

# Rule 3: Deprecated `TextInputDesc::with_label(` in settings renderers.
TEXT_INPUT_DESC_RE = re.compile(r"\bTextInputDesc\b")
WITH_LABEL_CALL_RE = re.compile(r"\.with_label\s*\(|TextInputDesc::with_label\s*\(")


def has_escape_marker(lines: list[str], idx: int) -> bool:
    if ESCAPE_MARKER in lines[idx]:
        return True
    if idx > 0 and ESCAPE_MARKER in lines[idx - 1]:
        return True
    return False


def is_test_path(rel_posix: str) -> bool:
    parts = pathlib.PurePosixPath(rel_posix).parts
    if "tests" in parts or "benches" in parts or "examples" in parts:
        return True
    if parts and parts[-1] in ("tests.rs", "test.rs"):
        return True
    return False


def strip_comments_keep_strings(line: str, block_comment_depth: int) -> tuple[str, int]:
    """Strip `//` and nested `/* ... */` comments while preserving string literals."""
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
            out.append(ch)
            if ch == "\\" and i + 1 < n:
                out.append(line[i + 1])
                i += 2
                continue
            if ch == '"':
                in_string = False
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
            out.append(ch)
            i += 1
            continue
        out.append(ch)
        i += 1
    return "".join(out), block_comment_depth


def strip_comments_and_strings(line: str, block_comment_depth: int) -> tuple[str, int]:
    """Strip comments and string literal bodies for safe structural scanning."""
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
                continue
            if ch == '"':
                in_string = False
                out.append('"')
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
            out.append('"')
            i += 1
            continue
        out.append(ch)
        i += 1
    return "".join(out), block_comment_depth


def compute_cfg_test_lines(lines: list[str]) -> set[int]:
    """Return 0-based line indices inside `#[cfg(test)]` items/modules."""
    ignored: set[int] = set()
    block_depth = 0
    pending_cfg_test = False
    in_cfg_test_block = False
    brace_depth = 0

    for idx, raw in enumerate(lines):
        code, block_depth = strip_comments_and_strings(raw, block_depth)
        if in_cfg_test_block:
            ignored.add(idx)
            brace_depth += code.count("{") - code.count("}")
            if brace_depth <= 0:
                in_cfg_test_block = False
                brace_depth = 0
            continue

        if CFG_TEST_RE.search(code):
            pending_cfg_test = True
            ignored.add(idx)
            if "{" in code:
                in_cfg_test_block = True
                brace_depth = code.count("{") - code.count("}")
                pending_cfg_test = False
                if brace_depth <= 0:
                    in_cfg_test_block = False
                    brace_depth = 0
            continue

        if pending_cfg_test:
            stripped = code.strip()
            ignored.add(idx)
            if not stripped or stripped.startswith("#["):
                continue
            if "{" in stripped:
                in_cfg_test_block = True
                brace_depth = stripped.count("{") - stripped.count("}")
                pending_cfg_test = False
                if brace_depth <= 0:
                    in_cfg_test_block = False
                    brace_depth = 0
            elif stripped.endswith(";"):
                pending_cfg_test = False

    return ignored


def is_natural_language_literal(text: str) -> bool:
    """Return True if `text` looks like user-facing natural-language copy."""
    stripped = text.strip()
    if not stripped:
        return False
    # Ignore pure format templates like "{}" / "{} / {}" / "{}: {}/s" / "{:.1}%"
    cleaned = re.sub(r"\{[^}]*\}", " ", stripped)
    if CJK_RE.search(cleaned):
        return True
    # Ignore URLs, paths, hex colors, and snake_case/dot-separated technical keys
    if stripped.startswith(("http://", "https://", "ws://", "wss://", "/", "./", "#")):
        return False
    if re.fullmatch(r"[a-z0-9_.\-/:+%#{}]+", stripped) and (
        "_" in stripped or "." in stripped or "/" in stripped
    ):
        return False
    words = ASCII_WORD_RE.findall(cleaned)
    if not words:
        return False
    for word in words:
        if word.lower() not in TECHNICAL_WORDS:
            return True
    return False


def scan_settings_i18n_literals(rel_posix: str, lines: list[str], cfg_test_lines: set[int]) -> list[str]:
    """Rule 1: Reject unlocalized natural-language literals in settings view UI calls."""
    violations: list[str] = []
    block_depth = 0
    in_ui_call = False
    paren_depth = 0

    for idx, raw in enumerate(lines):
        code_with_str, block_depth = strip_comments_keep_strings(raw, block_depth)
        if idx in cfg_test_lines or has_escape_marker(lines, idx):
            if in_ui_call:
                paren_depth += code_with_str.count("(") - code_with_str.count(")")
                if paren_depth <= 0:
                    in_ui_call = False
                    paren_depth = 0
            continue

        # Track whether we are inside a UI text-bearing call argument list (stopping before closure `{`).
        if not in_ui_call:
            m = UI_TEXT_CALL_RE.search(code_with_str)
            if m:
                tail = code_with_str[m.start() :]
                in_ui_call = True
                paren_depth = 0
                segment = tail
            else:
                continue
        else:
            segment = code_with_str

        # If a closure body opens on this line, only scan arguments before `{` and exit `in_ui_call`.
        closure_brace_idx = segment.find("{")
        exited_at_closure = False
        if closure_brace_idx != -1:
            # Avoid stopping on `{}` inside a string literal (e.g. format!("...")).
            in_str = False
            real_brace = -1
            i = 0
            while i < len(segment):
                ch = segment[i]
                if in_str:
                    if ch == "\\":
                        i += 2
                        continue
                    if ch == '"':
                        in_str = False
                else:
                    if ch == '"':
                        in_str = True
                    elif ch == "{":
                        real_brace = i
                        break
                i += 1
            if real_brace != -1:
                segment = segment[:real_brace]
                exited_at_closure = True

        for lit_match in STRING_LITERAL_RE.finditer(segment):
            lit = lit_match.group(1)
            if is_natural_language_literal(lit):
                violations.append(
                    f"{rel_posix}:{idx + 1}: [settings-i18n] unlocalized natural-language literal "
                    f'"{lit}" inside settings view UI call (move to locales/*.toml / SettingsStrings)'
                )

        if exited_at_closure:
            in_ui_call = False
            paren_depth = 0
        else:
            paren_depth += segment.count("(") - segment.count(")")
            if paren_depth <= 0:
                in_ui_call = False
                paren_depth = 0

    return violations


def scan_nested_row_start(rel_posix: str, lines: list[str], cfg_test_lines: set[int]) -> list[str]:
    """Rule 2: Reject `row_start(` nested directly inside horizontal flex containers."""
    violations: list[str] = []
    block_depth = 0
    brace_depth = 0
    # Stack of active horizontal containers: (param_name, open_brace_depth)
    horiz_stack: list[tuple[str, int]] = []
    # Track recent `.row()` descriptor variable definitions within the same function/scope.
    recent_row_desc_vars: set[str] = set()
    recent_row_desc_line = -999

    for idx, raw in enumerate(lines):
        code, block_depth = strip_comments_and_strings(raw, block_depth)
        if idx in cfg_test_lines:
            brace_depth += code.count("{") - code.count("}")
            while horiz_stack and brace_depth < horiz_stack[-1][1]:
                horiz_stack.pop()
            continue

        # Detect `let [mut] foo = ... .row() ...` or inline `.row()` in container call.
        if ROW_DESC_RE.search(code):
            recent_row_desc_line = idx
            var_m = re.search(r"\blet\s+(?:mut\s+)?([A-Za-z_][A-Za-z0-9_]*)\b", code)
            if var_m:
                recent_row_desc_vars.add(var_m.group(1))

        # Check for nested `<param>.row_start(` BEFORE pushing new container on the same line.
        if horiz_stack and not has_escape_marker(lines, idx):
            active_params = {param for param, _ in horiz_stack}
            for call_m in ROW_START_CALL_RE.finditer(code):
                caller = call_m.group(1)
                if caller in active_params:
                    violations.append(
                        f"{rel_posix}:{idx + 1}: [layout-row-start] nested `{caller}.row_start(...)` "
                        f"inside horizontal container (use `{caller}.row_start_grow(...)` or `{caller}.row_center(...)`)"
                    )

        # Update brace depth and detect horizontal container closure openings.
        prev_depth = brace_depth
        brace_depth += code.count("{") - code.count("}")

        m_horiz = HORIZONTAL_METHOD_OPEN_RE.search(code)
        if m_horiz and brace_depth > prev_depth:
            horiz_stack.append((m_horiz.group(1), brace_depth))
        else:
            m_cont = CONTAINER_CLOSURE_RE.search(code)
            if m_cont and brace_depth > prev_depth:
                # Check if this `.container(...)` uses a `.row()` descriptor.
                uses_row_desc = ROW_DESC_RE.search(code) is not None or (
                    idx - recent_row_desc_line <= 12
                    and any(
                        re.search(rf"\b{re.escape(v)}\b", code)
                        for v in recent_row_desc_vars
                    )
                )
                if uses_row_desc:
                    horiz_stack.append((m_cont.group(1), brace_depth))

        while horiz_stack and brace_depth < horiz_stack[-1][1]:
            horiz_stack.pop()

        # Reset tracked row descriptor vars when leaving top-level function blocks.
        if brace_depth <= 0:
            recent_row_desc_vars.clear()
            recent_row_desc_line = -999

    return violations


def scan_text_input_with_label(rel_posix: str, lines: list[str], cfg_test_lines: set[int]) -> list[str]:
    """Rule 3: Reject deprecated `TextInputDesc::with_label(` in settings renderers."""
    violations: list[str] = []
    block_depth = 0
    in_text_input_expr = False
    expr_window = 0

    for idx, raw in enumerate(lines):
        code, block_depth = strip_comments_and_strings(raw, block_depth)
        if idx in cfg_test_lines or has_escape_marker(lines, idx):
            if ";" in code:
                in_text_input_expr = False
                expr_window = 0
            continue

        if TEXT_INPUT_DESC_RE.search(code):
            in_text_input_expr = True
            expr_window = 8

        if in_text_input_expr and WITH_LABEL_CALL_RE.search(code):
            violations.append(
                f"{rel_posix}:{idx + 1}: [text-input-label] deprecated `TextInputDesc::with_label(...)` "
                f"in settings renderer (use `with_accessible_name(...)` or `with_value(...)`)"
            )

        if ";" in code:
            in_text_input_expr = False
            expr_window = 0
        elif in_text_input_expr:
            expr_window -= 1
            if expr_window <= 0:
                in_text_input_expr = False

    return violations


def scan_file(path: pathlib.Path, rel_posix: str) -> list[str]:
    text = path.read_text(encoding="utf-8")
    lines = text.splitlines()
    cfg_test_lines = compute_cfg_test_lines(lines)
    violations: list[str] = []

    # Rule 1: settings view files + allowlisted domain data files (excluding i18n.rs / schema_i18n.rs)
    is_rule1_target = (
        (
            rel_posix.startswith("crates/unbound-settings/src/view/")
            and not rel_posix.endswith(("i18n.rs", "schema_i18n.rs"))
        )
        or rel_posix in RULE1_ALLOWLIST_FILES
        or any(
            rel_posix.startswith(prefix) and not rel_posix.endswith(("i18n.rs", "schema_i18n.rs"))
            for prefix in RULE1_ALLOWLIST_DIRS
        )
    )
    if is_rule1_target:
        violations.extend(scan_settings_i18n_literals(rel_posix, lines, cfg_test_lines))

    # Rule 2: horizontal container nested row_start across crates/ and apps/
    violations.extend(scan_nested_row_start(rel_posix, lines, cfg_test_lines))

    # Rule 3: TextInputDesc::with_label in crates/unbound-settings/src/
    if rel_posix.startswith("crates/unbound-settings/src/"):
        violations.extend(scan_text_input_with_label(rel_posix, lines, cfg_test_lines))

    return violations


def run_self_test() -> int:
    """Verify positive and negative cases for all three hygiene rules."""
    # Rule 1: negative (unlocalized literal) vs positive (localized strings + technical format)
    r1_bad = [
        'page.card(1, icon, "Listen Port", strings.desc, |r, _| {});',
        'ui.button(2, ButtonDesc::label("Rotate token"));',
        'StandardAlertDialog::new("Confirm Reset", "Cannot undo");',
        'AlertDialogAction::new(10, "Confirm Reset");',
        'dialog.checkbox(true, "I understand this action");',
        'SwitchDesc::labeled("Enable telemetry", true);',
        'InfoBarDesc::new("Restart required");',
        'BannerDesc::new("Update ready");',
        'TooltipDesc::new("Copy diagnostics");',
    ]
    v1_bad = scan_settings_i18n_literals(
        "crates/unbound-settings/src/view/builtin_pages/demo.rs", r1_bad, set()
    )
    assert len(v1_bad) == 10, f"expected 10 Rule-1 violations, got {len(v1_bad)}: {v1_bad}"

    r1_ok = [
        "page.card(1, icon, strings.mcp_port_title, strings.mcp_port_desc, |r, _| {});",
        'ui.text_muted(2, format!("{} ms", val), 12.0, 400);',
        'ui.button(3, ButtonDesc::label("MCP"));',
        'ui.button(4, ButtonDesc::label("Debug only")); // settings-hygiene-ok',
        "StandardAlertDialog::new(strings.reset_title, strings.reset_body);",
        "AlertDialogAction::new(10, strings.confirm_label);",
        "dialog.checkbox(acked, strings.ack_label);",
        "SwitchDesc::labeled(strings.toggle_label, enabled);",
    ]
    v1_ok = scan_settings_i18n_literals(
        "crates/unbound-settings/src/view/builtin_pages/demo.rs", r1_ok, set()
    )
    assert not v1_ok, f"expected 0 Rule-1 violations, got {v1_ok}"

    # Rule 2: negative (row_start inside .row() and inside row_end) vs positive (row_start_grow)
    r2_bad = [
        "fn render(ui: &mut ViewBuilder<'_>) {",
        "    let bar_desc = RawNodeDesc::container().row().width(Dim::percent(100.0));",
        "    ui.container(1, bar_desc, |bar| {",
        "        bar.row_start(2, 8.0, |left| {});",
        "    });",
        "    ui.row_end(3, 8.0, |r| {",
        "        r.row_start(4, 4.0, |inner| {});",
        "    });",
        "}",
    ]
    v2_bad = scan_nested_row_start("crates/unbound-settings/src/view/demo.rs", r2_bad, set())
    assert len(v2_bad) == 2, f"expected 2 Rule-2 violations, got {v2_bad}"

    r2_ok = [
        "fn render(ui: &mut ViewBuilder<'_>) {",
        "    let bar_desc = RawNodeDesc::container().row().width(Dim::percent(100.0));",
        "    ui.container(1, bar_desc, |bar| {",
        "        bar.row_start_grow(2, 8.0, |left| {});",
        "        bar.row_center(3, 8.0, |right| {});",
        "    });",
        "    ui.col_stretch(4, 8.0, |col| {",
        "        col.row_start(5, 8.0, |row| {});",
        "    });",
        "}",
    ]
    v2_ok = scan_nested_row_start("crates/unbound-settings/src/view/demo.rs", r2_ok, set())
    assert not v2_ok, f"expected 0 Rule-2 violations, got {v2_ok}"

    # Rule 3: negative (TextInputDesc::with_label) vs positive (with_accessible_name / ProgressDesc::with_label)
    r3_bad = [
        "fn render(ui: &mut ViewBuilder<'_>) {",
        "    let desc = TextInputDesc::new(Rect::ZERO)",
        "        .with_label(title);",
        "    ui.text_input(1, desc);",
        "}",
    ]
    v3_bad = scan_text_input_with_label(
        "crates/unbound-settings/src/view/declarative.rs", r3_bad, set()
    )
    assert len(v3_bad) == 1, f"expected 1 Rule-3 violation, got {v3_bad}"

    r3_ok = [
        "fn render(ui: &mut ViewBuilder<'_>) {",
        "    let desc = TextInputDesc::new(Rect::ZERO)",
        "        .with_accessible_name(title);",
        "    let prog = ProgressDesc::new(Rect::ZERO).with_label(title);",
        "    ui.text_input(1, desc);",
        "}",
    ]
    v3_ok = scan_text_input_with_label(
        "crates/unbound-settings/src/view/declarative.rs", r3_ok, set()
    )
    assert not v3_ok, f"expected 0 Rule-3 violations, got {v3_ok}"

    print("check_settings_i18n_and_layout_hygiene.py: self-test passed (6/6 assertions).")
    return 0


def main(argv: list[str]) -> int:
    if "--self-test" in argv:
        return run_self_test()

    violations: list[str] = []
    scanned = 0
    for scan_dir in SCAN_DIRS:
        if not scan_dir.exists():
            continue
        for rs_file in sorted(scan_dir.rglob("*.rs")):
            rel_posix = rs_file.relative_to(ROOT).as_posix()
            if is_test_path(rel_posix):
                continue
            scanned += 1
            violations.extend(scan_file(rs_file, rel_posix))

    if violations:
        print(
            f"check_settings_i18n_and_layout_hygiene.py: FAILED with {len(violations)} violation(s):",
            file=sys.stderr,
        )
        for v in violations:
            print(f"  - {v}", file=sys.stderr)
        return 1

    print(
        f"check_settings_i18n_and_layout_hygiene.py: OK ({scanned} production Rust files scanned, 0 violations)."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
