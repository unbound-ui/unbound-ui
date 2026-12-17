#!/usr/bin/env python3
"""Static anti-regression gate for unified overlay architecture hygiene (ADR-0126 / #1999).

Guards `crates/unbound-widgets/src/`, `crates/unbound-app/src/`, `crates/unbound-ui/src/`,
`crates/unbound-devtools/src/`, `crates/unbound-settings/src/`, and `apps/showcase/src/`
against regressions in overlay architecture and Fluent 2 restraint rules:
1. Global guards across all scanned directories:
   - `legacy-z-base`: re-introduction of removed `FLOATING_ACRYLIC_Z_BASE`;
   - `magic-z-index`: magic integer `.z_index(<literal>)` bypassing `ZBand`;
   - `unofficial-portal-root`: `.portal_root()` outside official overlay host entries;
   - `handwritten-prim-shadow`: `PrimType::Shadow` construction outside `SurfaceChrome`;
   - `deprecated-popup`: new `PopupDesc` / `emit_popup*` calls;
   - `deprecated-pill-filter`: new `ButtonDesc::pill_filter` calls;
   - `text-close-button`: pure text close buttons (`"Close"` / CJK close / multiply sign)
     instead of `FluentIcon::Close`.
2. Core overlay modules (`CORE_OVERLAY_FILES`):
   - `overlay-token`: handwritten `Token::OVERLAY_BG` or `Token::SURFACE_RAISED`;
   - `standalone-backdrop`: standalone `BackdropRequest::new/acrylic(...)`.
3. Converged drawer module (`DRAWER_TOKEN_FILES`):
   - `overlay-token`: handwritten `Token::OVERLAY_BG` or `Token::SURFACE_RAISED`.

Exemption policy:
- Test blocks (`#[cfg(test)]`) and comments are ignored; string literals are stripped
  for code rules and inspected only by `text-close-button`.
- Audited one-off exceptions may carry an inline `overlay-hygiene-ok` marker on the
  same line or the immediately preceding line.
- Batch 2/3 historical backlog files from #1995/#1997 are tracked in `LEGACY_EXEMPTIONS`
  with an explicit issue reference and exact per-rule count ratchet so zero new
  violations can be introduced.
"""

from __future__ import annotations

from collections import defaultdict
from dataclasses import dataclass
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

# 覆盖核心控件、宿主、门面、DevTools、Settings 与 Showcase，封堵 #1995 盘点的目录盲区。
GLOBAL_SCAN_DIRS: tuple[pathlib.Path, ...] = (
    ROOT / "crates" / "unbound-widgets" / "src",
    ROOT / "crates" / "unbound-app" / "src",
    ROOT / "crates" / "unbound-ui" / "src",
    ROOT / "crates" / "unbound-devtools" / "src",
    ROOT / "crates" / "unbound-settings" / "src",
    ROOT / "apps" / "showcase" / "src",
)

# 第 1 批及 ADR-0126 已完成收敛的核心浮层模块（严禁为其登记材质/模糊豁免）。
CONVERGED_CORE_OVERLAY_FILES: tuple[str, ...] = (
    "crates/unbound-widgets/src/tooltip.rs",
    "crates/unbound-widgets/src/task_hud.rs",
    "crates/unbound-widgets/src/canvas_toolbar.rs",
    "crates/unbound-widgets/src/tab_actions_flyout.rs",
    "crates/unbound-widgets/src/workspace_spaces_flyout.rs",
    "crates/unbound-widgets/src/teaching_tip.rs",
    "crates/unbound-widgets/src/command_palette.rs",
    "crates/unbound-widgets/src/tour.rs",
    "crates/unbound-widgets/src/toast.rs",
    "crates/unbound-widgets/src/notice/render.rs",
    "crates/unbound-widgets/src/popover.rs",
    "crates/unbound-widgets/src/hover_card.rs",
    "crates/unbound-widgets/src/tab_hover_preview.rs",
    "crates/unbound-widgets/src/popconfirm.rs",
    "crates/unbound-widgets/src/scale_osd.rs",
    "crates/unbound-widgets/src/drag_hud.rs",
    "crates/unbound-widgets/src/docking_overlay.rs",
    "crates/unbound-app/src/floating_surface.rs",
    "crates/unbound-app/src/notice_host.rs",
)

# 第 2/3 批待整改的存量带浮层模块（纳入目标清单并以 LEGACY_EXEMPTIONS 棘轮锁死基线）。
BACKLOG_CORE_OVERLAY_FILES: tuple[str, ...] = (
    "crates/unbound-widgets/src/navigation_view.rs",
    "crates/unbound-widgets/src/vertical_tab_strip.rs",
    "crates/unbound-widgets/src/workspace_chrome.rs",
    "crates/unbound-widgets/src/autocomplete.rs",
    "crates/unbound-widgets/src/calendar_date_picker.rs",
    "crates/unbound-widgets/src/date_picker.rs",
    "crates/unbound-widgets/src/date_picker_wheel.rs",
    "crates/unbound-widgets/src/date_range_picker.rs",
    "crates/unbound-widgets/src/preset_number_input.rs",
    "crates/unbound-widgets/src/shortcut_bar.rs",
    "crates/unbound-widgets/src/toolbar.rs",
    "crates/unbound-widgets/src/performance_monitor/mod.rs",
    "crates/unbound-widgets/src/performance_monitor/status_bar_item.rs",
    "crates/unbound-widgets/src/annotated_scroll_bar.rs",
    "crates/unbound-widgets/src/media_transport_controls.rs",
    "crates/unbound-app/src/settings.rs",
    "crates/unbound-app/src/inspector.rs",
    "crates/unbound-devtools/src/exploded_hud.rs",
    "crates/unbound-devtools/src/widget_adapter.rs",
)

CORE_OVERLAY_FILES: tuple[str, ...] = (
    *CONVERGED_CORE_OVERLAY_FILES,
    *BACKLOG_CORE_OVERLAY_FILES,
)

# 抽屉面板底板已收敛至 `SurfaceChrome::overlay`（模态遮罩模糊仍由抽屉遮罩层统一托管）。
DRAWER_TOKEN_FILES: tuple[str, ...] = (
    "crates/unbound-widgets/src/drawer.rs",
)

# 官方允许挂载 `.portal_root()` 的浮层宿主入口模块。
OFFICIAL_PORTAL_ROOT_FILES: tuple[str, ...] = (
    "crates/unbound-app/src/dialogs.rs",
    "crates/unbound-app/src/floating_surface.rs",
    "crates/unbound-app/src/flyout.rs",
    "crates/unbound-app/src/lib.rs",
)

# 官方允许构造解析阴影原语的 `SurfaceChrome` 所在模块。
SURFACE_CHROME_FILES: tuple[str, ...] = (
    "crates/unbound-widgets/src/surface_chrome.rs",
)

# 已弃用 `PopupDesc` / `emit_popup*` 的定义与兼容重导出模块（仅允许保留定义，禁止新增调用）。
DEPRECATED_POPUP_DEF_FILES: tuple[str, ...] = (
    "crates/unbound-widgets/src/popup.rs",
    "crates/unbound-widgets/src/lib.rs",
)

ESCAPE_MARKER = "overlay-hygiene-ok"

CFG_TEST_RE = re.compile(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]")
LEGACY_Z_BASE_RE = re.compile(r"\bFLOATING_ACRYLIC_Z_BASE\b")
MAGIC_Z_INDEX_RE = re.compile(
    r"\.z_index\s*\(\s*-?(?:0[xX][0-9a-fA-F_]+|\d[\d_]*)(?:i32|u16|i16|usize)?\s*\)"
)
PORTAL_ROOT_RE = re.compile(r"\.portal_root\s*\(")
PRIM_SHADOW_RE = re.compile(r"\bPrimType::Shadow\b")
PRIM_SHADOW_MATCH_ARM_RE = re.compile(r"\bPrimType::Shadow\b[^\n]*=>")
DEPRECATED_POPUP_RE = re.compile(r"\b(?:PopupDesc|emit_popup(?:_[A-Za-z0-9_]+)?)\b")
DEPRECATED_PILL_FILTER_RE = re.compile(r"\bpill_filter\b")
PILL_FILTER_DEF_RE = re.compile(r"\bfn\s+pill_filter\b")
# 拦截按钮/动作构造器中直接使用纯文本关闭标签（含英文 "Close"、中文关闭与乘号），支持跨行参数调用。
TEXT_CLOSE_BUTTON_RE = re.compile(
    r"(?:"
    r"\b(?:[A-Za-z0-9_]*Button(?:Desc|Widget)?|ModalAction)\s*::\s*[A-Za-z0-9_]+\s*\("
    r"|\.\s*(?:close_button|button|action_button)\s*\("
    r")"
    r"(?:[^;{}()]|\([^;{}()]*\))*?"
    r'"(?:Close|\u5173\u95ed|\u00d7)"'
)
ISSUE_REF_RE = re.compile(r"#\d+")

CORE_OVERLAY_TOKEN_PATTERNS: tuple[tuple[re.Pattern[str], str], ...] = (
    (
        re.compile(r"\bToken::OVERLAY_BG\b"),
        "handwritten `Token::OVERLAY_BG` in guarded overlay module (use `SurfaceChrome::overlay`)",
    ),
    (
        re.compile(r"\bToken::SURFACE_RAISED\b"),
        "handwritten `Token::SURFACE_RAISED` in guarded overlay module (use `SurfaceChrome::overlay`)",
    ),
)

STANDALONE_BACKDROP_PATTERNS: tuple[tuple[re.Pattern[str], str], ...] = (
    (
        re.compile(r"\bBackdropRequest::(?:new|acrylic)\s*\("),
        "standalone `BackdropRequest::new/acrylic(...)` bypassing `SurfaceChrome::overlay`",
    ),
)


@dataclass(frozen=True)
class LegacyExemption:
    max_count: int
    issue_ref: str
    rationale: str


@dataclass(frozen=True)
class Violation:
    line_no: int
    rule_id: str
    reason: str
    snippet: str


# 第 2/3 批存量历史欠账临时豁免表（严格计数棘轮：只减不增，第 1 批已完成治理项零豁免）。
# 键为 `(相对路径, 规则 ID)`，每条均显式绑定 #1995/#1997 跟踪工单。
LEGACY_EXEMPTIONS: dict[tuple[str, str], LegacyExemption] = {
    # --- 第 2 批：unbound-widgets 存量浮层材质与模糊旁路 (#1995 / #1997) ---
    ("crates/unbound-widgets/src/navigation_view.rs", "overlay-token"): LegacyExemption(
        4, "#1995/#1997", "Batch 2: NavigationView overflow/flyout handwritten Token::OVERLAY_BG"
    ),
    ("crates/unbound-widgets/src/navigation_view.rs", "standalone-backdrop"): LegacyExemption(
        4, "#1995/#1997", "Batch 2: NavigationView overflow/flyout standalone BackdropRequest::new"
    ),
    ("crates/unbound-widgets/src/vertical_tab_strip.rs", "overlay-token"): LegacyExemption(
        2, "#1995/#1997", "Batch 2: VerticalTabStrip flyout handwritten overlay surface token"
    ),
    ("crates/unbound-widgets/src/vertical_tab_strip.rs", "standalone-backdrop"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: VerticalTabStrip flyout standalone BackdropRequest::new"
    ),
    ("crates/unbound-widgets/src/workspace_chrome.rs", "overlay-token"): LegacyExemption(
        2, "#1995/#1997", "Batch 2: WorkspaceColorGroupEditor handwritten overlay surface token"
    ),
    ("crates/unbound-widgets/src/workspace_chrome.rs", "standalone-backdrop"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: WorkspaceColorGroupEditor standalone BackdropRequest::new"
    ),
    ("crates/unbound-widgets/src/autocomplete.rs", "overlay-token"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: AutoSuggestBox dropdown handwritten Token::OVERLAY_BG"
    ),
    ("crates/unbound-widgets/src/calendar_date_picker.rs", "overlay-token"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: CalendarDatePicker popup handwritten Token::OVERLAY_BG"
    ),
    ("crates/unbound-widgets/src/date_picker_wheel.rs", "overlay-token"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: DatePickerWheel popup handwritten Token::OVERLAY_BG"
    ),
    ("crates/unbound-widgets/src/date_range_picker.rs", "overlay-token"): LegacyExemption(
        3, "#1995/#1997", "Batch 2: DateRangePicker popup handwritten overlay surface tokens"
    ),
    ("crates/unbound-widgets/src/preset_number_input.rs", "overlay-token"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: PresetNumberInput menu handwritten Token::OVERLAY_BG"
    ),
    ("crates/unbound-widgets/src/shortcut_bar.rs", "overlay-token"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: ShortcutBar overflow drawer handwritten Token::OVERLAY_BG"
    ),
    ("crates/unbound-widgets/src/toolbar.rs", "overlay-token"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: Toolbar overflow menu handwritten Token::OVERLAY_BG"
    ),
    ("crates/unbound-widgets/src/performance_monitor/mod.rs", "overlay-token"): LegacyExemption(
        5, "#1995/#1997", "Batch 2: PerformanceMonitor floating panel handwritten Token::SURFACE_RAISED"
    ),
    ("crates/unbound-widgets/src/performance_monitor/mod.rs", "standalone-backdrop"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: PerformanceMonitor standalone BackdropRequest::acrylic"
    ),
    (
        "crates/unbound-widgets/src/performance_monitor/status_bar_item.rs",
        "standalone-backdrop",
    ): LegacyExemption(
        1, "#1995/#1997", "Batch 2: PerfStatusBarItem standalone BackdropRequest::acrylic"
    ),
    ("crates/unbound-widgets/src/annotated_scroll_bar.rs", "overlay-token"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: AnnotatedScrollBar hover preview handwritten Token::OVERLAY_BG"
    ),
    ("crates/unbound-widgets/src/media_transport_controls.rs", "overlay-token"): LegacyExemption(
        2, "#1995/#1997", "Batch 2: MediaTransportControls preview/bar handwritten Token::OVERLAY_BG"
    ),
    # --- 第 2 批：unbound-app 存量宿主浮层逃逸 (#1995 / #1997) ---
    ("crates/unbound-app/src/settings.rs", "overlay-token"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: Settings overflow menu handwritten Token::SURFACE_RAISED"
    ),
    ("crates/unbound-app/src/settings.rs", "unofficial-portal-root"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: Settings overflow menu naked .portal_root() outside OverlayManager"
    ),
    ("crates/unbound-app/src/inspector.rs", "overlay-token"): LegacyExemption(
        2, "#1995/#1997", "Batch 2: App Inspector panel handwritten Token::SURFACE_RAISED"
    ),
    ("crates/unbound-app/src/dialogs.rs", "magic-z-index"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: Modal resize handle magic .z_index(800) pending ZBand migration"
    ),
    ("crates/unbound-app/src/notice_host.rs", "text-close-button"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: Notice history drawer text Close button pending FluentIcon::Close"
    ),
    # --- 第 2 批：非 SurfaceChrome 手写 PrimType::Shadow (#1995 / #1997) ---
    ("crates/unbound-widgets/src/button.rs", "handwritten-prim-shadow"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: Legacy button shadow primitive pending SurfaceChrome convergence"
    ),
    ("crates/unbound-widgets/src/calendar_date_picker.rs", "handwritten-prim-shadow"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: CalendarDatePicker handwritten PrimType::Shadow"
    ),
    ("crates/unbound-widgets/src/date_picker.rs", "handwritten-prim-shadow"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: DatePicker handwritten PrimType::Shadow"
    ),
    ("crates/unbound-widgets/src/date_picker_wheel.rs", "handwritten-prim-shadow"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: DatePickerWheel handwritten PrimType::Shadow"
    ),
    ("crates/unbound-widgets/src/date_range_picker.rs", "handwritten-prim-shadow"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: DateRangePicker handwritten PrimType::Shadow"
    ),
    ("crates/unbound-widgets/src/minimap.rs", "handwritten-prim-shadow"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: Minimap floating shadow pending SurfaceChrome convergence"
    ),
    ("crates/unbound-widgets/src/overlay.rs", "handwritten-prim-shadow"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: Legacy acrylic_surface_primitives handwritten PrimType::Shadow"
    ),
    ("crates/unbound-widgets/src/pixel_inspector.rs", "handwritten-prim-shadow"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: PixelInspector loupe shadow pending SurfaceChrome convergence"
    ),
    ("crates/unbound-widgets/src/shortcut_bar.rs", "handwritten-prim-shadow"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: ShortcutBar overflow drawer handwritten PrimType::Shadow"
    ),
    ("crates/unbound-widgets/src/slot_fixture.rs", "handwritten-prim-shadow"): LegacyExemption(
        2, "#1995/#1997", "Batch 2: Slot fixture legacy shadow primitives"
    ),
    ("crates/unbound-app/src/layout_pending/surfaces.rs", "handwritten-prim-shadow"): LegacyExemption(
        1, "#1995/#1997", "Batch 2: Layout pending surface shadow primitive"
    ),
    # --- 第 2 批：已弃用 PopupDesc 存量调用 (#1995 / #1997) ---
    ("crates/unbound-widgets/src/catalog.rs", "deprecated-popup"): LegacyExemption(
        2, "#1995/#1997", "Batch 2: Catalog parity entry calling deprecated PopupDesc/emit_popup_with_shaper"
    ),
    # --- 第 3 批：DevTools 与 Showcase 存量清零 (#1995 / #1997) ---
    ("crates/unbound-devtools/src/exploded_hud.rs", "overlay-token"): LegacyExemption(
        4, "#1995/#1997", "Batch 3: Exploded HUD & wild popup menus handwritten Token::SURFACE_RAISED"
    ),
    ("crates/unbound-devtools/src/widget_adapter.rs", "overlay-token"): LegacyExemption(
        2, "#1995/#1997", "Batch 3: DevToolsWidgetAdapter forced Solid Token::OVERLAY_BG override"
    ),
    ("apps/showcase/src/canvas.rs", "handwritten-prim-shadow"): LegacyExemption(
        1, "#1995/#1997", "Batch 3: Showcase custom Canvas handwritten PrimType::Shadow"
    ),
    ("apps/showcase/src/pages/components/dialogs_and_overlays.rs", "deprecated-popup"): LegacyExemption(
        4, "#1995/#1997", "Batch 3: Showcase dialogs page importing/calling deprecated PopupDesc"
    ),
    ("apps/showcase/src/parity.rs", "deprecated-popup"): LegacyExemption(
        2, "#1995/#1997", "Batch 3: Showcase parity harness calling deprecated PopupDesc"
    ),
}


def has_escape_marker(lines: list[str], idx: int) -> bool:
    if ESCAPE_MARKER in lines[idx]:
        return True
    if idx > 0 and ESCAPE_MARKER in lines[idx - 1]:
        return True
    return False


def strip_comments_and_strings(
    line: str, block_comment_depth: int, keep_strings: bool = False
) -> tuple[str, int]:
    """Strip `//` and nested `/* ... */` comments, and optionally string/char literals."""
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
                if keep_strings:
                    out.append(ch)
                    out.append(nxt)
                i += 2
            elif ch == '"':
                if keep_strings:
                    out.append(ch)
                in_string = False
                i += 1
            else:
                if keep_strings:
                    out.append(ch)
                i += 1
            continue
        if ch == "/" and nxt == "/":
            break
        if ch == "/" and nxt == "*":
            block_comment_depth += 1
            i += 2
            continue
        if ch == '"':
            if keep_strings:
                out.append(ch)
            in_string = True
            i += 1
            continue
        if ch == "'" and i + 2 < n:
            if line[i + 1] == "\\" and i + 3 < n and line[i + 3] == "'":
                if keep_strings:
                    out.append(line[i : i + 4])
                i += 4
                continue
            if line[i + 2] == "'":
                if keep_strings:
                    out.append(line[i : i + 3])
                i += 3
                continue
        out.append(ch)
        i += 1
    return "".join(out), block_comment_depth


def scan_text(rel_posix: str, text: str) -> list[Violation]:
    lines = text.splitlines()
    violations: list[Violation] = []

    is_core_overlay = rel_posix in CORE_OVERLAY_FILES
    is_drawer_token = rel_posix in DRAWER_TOKEN_FILES
    is_official_portal = rel_posix in OFFICIAL_PORTAL_ROOT_FILES
    is_surface_chrome = rel_posix in SURFACE_CHROME_FILES
    is_popup_def = rel_posix in DEPRECATED_POPUP_DEF_FILES

    pending_cfg_test = False
    cfg_test_brace_depth: int | None = None
    block_comment_depth = 0
    block_comment_depth_raw = 0
    clean_lines_with_strings: list[str] = [""] * len(lines)

    for idx, line in enumerate(lines):
        stripped = line.strip()
        code, block_comment_depth = strip_comments_and_strings(
            line, block_comment_depth, keep_strings=False
        )
        code_with_strings, block_comment_depth_raw = strip_comments_and_strings(
            line, block_comment_depth_raw, keep_strings=True
        )
        code_stripped = code.strip()

        if cfg_test_brace_depth is not None:
            cfg_test_brace_depth += code.count("{") - code.count("}")
            if cfg_test_brace_depth <= 0:
                cfg_test_brace_depth = None
            continue

        if pending_cfg_test:
            if not code_stripped or code_stripped.startswith("#["):
                continue
            if "{" in code:
                net = code.count("{") - code.count("}")
                pending_cfg_test = False
                if net > 0:
                    cfg_test_brace_depth = net
                continue
            if ";" in code:
                pending_cfg_test = False
                continue
            continue

        cfg_match = CFG_TEST_RE.search(code)
        if cfg_match:
            remainder = code[cfg_match.end() :]
            if "{" in remainder:
                net = remainder.count("{") - remainder.count("}")
                if net > 0:
                    cfg_test_brace_depth = net
            elif ";" in remainder:
                pass
            else:
                pending_cfg_test = True
            continue

        if not code_stripped and not code_with_strings.strip():
            continue

        if has_escape_marker(lines, idx):
            continue

        clean_lines_with_strings[idx] = code_with_strings
        if not code_stripped:
            continue

        # 规则 1（全局）：严禁重新引入已移除的旧版非 Portal Z 序常量。
        if LEGACY_Z_BASE_RE.search(code):
            violations.append(
                Violation(
                    idx + 1,
                    "legacy-z-base",
                    "re-introduction of removed legacy `FLOATING_ACRYLIC_Z_BASE` (use `FloatingSurface` / `ZBand::WindowOverlay`)",
                    stripped,
                )
            )

        # 规则 2（受控浮层模块）：拦截手写底板令牌与独立模糊请求。
        if is_core_overlay or is_drawer_token:
            for pattern, reason in CORE_OVERLAY_TOKEN_PATTERNS:
                if pattern.search(code):
                    violations.append(Violation(idx + 1, "overlay-token", reason, stripped))

        if is_core_overlay:
            for pattern, reason in STANDALONE_BACKDROP_PATTERNS:
                if pattern.search(code):
                    violations.append(Violation(idx + 1, "standalone-backdrop", reason, stripped))

        # 规则 3（全局）：禁止魔法整数 `.z_index(<literal>)`，必须走 `ZBand` 常量分区。
        if MAGIC_Z_INDEX_RE.search(code):
            violations.append(
                Violation(
                    idx + 1,
                    "magic-z-index",
                    "magic integer `.z_index(<literal>)` bypassing `ZBand` constants",
                    stripped,
                )
            )

        # 规则 4（全局）：禁止在官方浮层宿主入口之外新写 `.portal_root()`。
        if not is_official_portal and PORTAL_ROOT_RE.search(code):
            violations.append(
                Violation(
                    idx + 1,
                    "unofficial-portal-root",
                    "unofficial `.portal_root()` outside official overlay host entries (`OverlayManager`)",
                    stripped,
                )
            )

        # 规则 5（全局）：禁止在 `SurfaceChrome` 之外手写 `PrimType::Shadow` 构造（放行 match 分支匹配）。
        if (
            not is_surface_chrome
            and PRIM_SHADOW_RE.search(code)
            and not PRIM_SHADOW_MATCH_ARM_RE.search(code)
        ):
            violations.append(
                Violation(
                    idx + 1,
                    "handwritten-prim-shadow",
                    "handwritten `PrimType::Shadow` outside `SurfaceChrome` (use `SurfaceChrome` + `OverlayElevationTier`)",
                    stripped,
                )
            )

        # 规则 6（全局）：禁止新增已弃用 `PopupDesc` / `emit_popup*` 调用。
        if not is_popup_def and DEPRECATED_POPUP_RE.search(code):
            violations.append(
                Violation(
                    idx + 1,
                    "deprecated-popup",
                    "usage of deprecated `PopupDesc` / `emit_popup*` (migrate to `Flyout` / `Popover` / `MenuFlyout`)",
                    stripped,
                )
            )

        # 规则 7（全局）：禁止新增已弃用 `ButtonDesc::pill_filter` 调用（仅放行原函数定义行）。
        if DEPRECATED_PILL_FILTER_RE.search(code) and not (
            rel_posix == "crates/unbound-widgets/src/button.rs" and PILL_FILTER_DEF_RE.search(code)
        ):
            violations.append(
                Violation(
                    idx + 1,
                    "deprecated-pill-filter",
                    "usage of deprecated `ButtonDesc::pill_filter` (use standard 4dp radius toggle/segment controls)",
                    stripped,
                )
            )

    # 规则 8（全局）：禁止浮层/抽屉关闭按钮使用纯文本标签（须使用 `FluentIcon::Close`），支持跨行调用匹配。
    joined_with_strings = "\n".join(clean_lines_with_strings)
    for match in TEXT_CLOSE_BUTTON_RE.finditer(joined_with_strings):
        line_no = joined_with_strings.count("\n", 0, match.start()) + 1
        violations.append(
            Violation(
                line_no,
                "text-close-button",
                "pure text close button label in overlay/drawer control (use `FluentIcon::Close` 28px ghost icon button)",
                lines[line_no - 1].strip(),
            )
        )

    violations.sort(key=lambda v: (v.line_no, v.rule_id))
    return violations


def evaluate_file_violations(
    rel_posix: str,
    hits: list[Violation],
    exemptions: dict[tuple[str, str], LegacyExemption] = LEGACY_EXEMPTIONS,
) -> tuple[list[Violation], int]:
    """Apply legacy count-ratchet exemptions and return (effective_errors, exempted_count)."""
    by_rule: dict[str, list[Violation]] = defaultdict(list)
    for hit in hits:
        by_rule[hit.rule_id].append(hit)

    errors: list[Violation] = []
    exempted = 0
    for rule_id, rule_hits in by_rule.items():
        exemption = exemptions.get((rel_posix, rule_id))
        if exemption is None:
            errors.extend(rule_hits)
            continue
        if len(rule_hits) <= exemption.max_count:
            exempted += len(rule_hits)
            continue
        # 超出历史棘轮上限：报错并列出全部命中行，严禁任何新增违规。
        for hit in rule_hits:
            errors.append(
                Violation(
                    hit.line_no,
                    hit.rule_id,
                    (
                        f"{hit.reason} [exceeded legacy ratchet cap "
                        f"{len(rule_hits)} > {exemption.max_count} tracked by {exemption.issue_ref}]"
                    ),
                    hit.snippet,
                )
            )
    errors.sort(key=lambda v: (v.line_no, v.rule_id))
    return errors, exempted


def scan_file(path: pathlib.Path) -> list[Violation]:
    rel_posix = path.relative_to(ROOT).as_posix()
    text = path.read_text(encoding="utf-8", errors="ignore")
    return scan_text(rel_posix, text)


def run_self_tests() -> int:
    # 1. 旧版 `FLOATING_ACRYLIC_Z_BASE` 在中段 `#[cfg(test)]` 之后仍必须被拦截。
    sample_legacy_z = """
#[cfg(test)]
mod tests {
    const IGNORED: i32 = FLOATING_ACRYLIC_Z_BASE;
}

pub const BAD_Z: i32 = FLOATING_ACRYLIC_Z_BASE + 1;
"""
    hits = scan_text("crates/unbound-app/src/some_module.rs", sample_legacy_z)
    assert len(hits) == 1 and hits[0].rule_id == "legacy-z-base", (
        f"Expected 1 legacy Z violation, got {hits}"
    )

    # 2. 受控核心浮层模块必须拒绝手写 `Token::OVERLAY_BG`、`Token::SURFACE_RAISED` 与独立 `BackdropRequest`。
    sample_bad_overlay = """
fn emit_bad_tooltip(rect: Rect, z: i32) {
    let _a = surface(rect, 8.0, Token::OVERLAY_BG, z);
    let _b = surface(rect, 8.0, Token::SURFACE_RAISED, z + 1);
    let _c = BackdropRequest::new(1, rect, 24.0);
    let _d = BackdropRequest::acrylic(1, rect, AcrylicPreset::Overlay);
}
"""
    hits = scan_text("crates/unbound-widgets/src/tooltip.rs", sample_bad_overlay)
    assert len(hits) == 4, f"Expected 4 core overlay violations, got {hits}"
    assert sum(h.rule_id == "overlay-token" for h in hits) == 2
    assert sum(h.rule_id == "standalone-backdrop" for h in hits) == 2

    # 3. 合规的 `SurfaceChrome::overlay`、注释、`#[cfg(test)]` 与行内 `overlay-hygiene-ok` 必须放行。
    sample_good_overlay = """
// SurfaceChrome::overlay replaces Token::OVERLAY_BG and standalone BackdropRequest::new(...)
fn emit_good_tooltip(rect: Rect, z: i32) {
    let _chrome = SurfaceChrome::overlay(rect, z);
    let _exempt = Token::OVERLAY_BG; // overlay-hygiene-ok
}

#[cfg(test)]
mod tests {
    fn verify_no_legacy_token() {
        let _ = Token::OVERLAY_BG;
        let _ = Token::SURFACE_RAISED;
        let _ = BackdropRequest::new(1, Rect::ZERO, 12.0);
    }
}
"""
    hits = scan_text("crates/unbound-widgets/src/tooltip.rs", sample_good_overlay)
    assert len(hits) == 0, f"Expected 0 violations on compliant sample, got {hits}"

    # 4. 非浮层模块合法使用 `Token::SURFACE_RAISED` 不得误报。
    sample_non_overlay = """
fn emit_card_header(rect: Rect, z: i32) {
    let _ = surface(rect, 4.0, Token::SURFACE_RAISED, z);
}
"""
    hits = scan_text("crates/unbound-widgets/src/containers.rs", sample_non_overlay)
    assert len(hits) == 0, f"Expected 0 violations on non-overlay module, got {hits}"

    # 5. 抽屉模块拒绝底板令牌回退，同时允许模态遮罩 `BackdropRequest`。
    sample_drawer = """
fn emit_drawer_bad(rect: Rect, z: i32) {
    let _ = surface(rect, 0.0, Token::SURFACE_RAISED, z);
    let _scrim = BackdropRequest::new(1, rect, 8.0);
}
"""
    hits = scan_text("crates/unbound-widgets/src/drawer.rs", sample_drawer)
    assert len(hits) == 1 and hits[0].rule_id == "overlay-token", (
        f"Expected 1 drawer token violation, got {hits}"
    )

    # 6. 新规则 `magic-z-index`：拦截魔法整数，放行 `ZBand` 表达式。
    sample_z_index = """
fn build_nodes() {
    let _bad1 = RawNodeDesc::container().z_index(800);
    let _bad2 = RawNodeDesc::container().z_index(1260i32);
    let _good = RawNodeDesc::container().z_index(i32::from(ZBand::POPUP_BASE));
}
"""
    hits = scan_text("apps/showcase/src/pages/sample.rs", sample_z_index)
    assert len(hits) == 2 and all(h.rule_id == "magic-z-index" for h in hits), (
        f"Expected 2 magic-z-index violations, got {hits}"
    )

    # 7. 新规则 `unofficial-portal-root`：非官方入口拦截，官方宿主入口放行。
    sample_portal = "let _ = RawNodeDesc::container().portal_root();\n"
    hits_bad = scan_text("crates/unbound-devtools/src/custom_panel.rs", sample_portal)
    assert len(hits_bad) == 1 and hits_bad[0].rule_id == "unofficial-portal-root", (
        f"Expected 1 unofficial-portal-root violation, got {hits_bad}"
    )
    hits_good = scan_text("crates/unbound-app/src/flyout.rs", sample_portal)
    assert len(hits_good) == 0, f"Official portal host must pass, got {hits_good}"

    # 8. 新规则 `handwritten-prim-shadow`：非 `SurfaceChrome` 构造拦截，match 分支与 `surface_chrome.rs` 放行。
    sample_shadow = """
fn draw(kind: PrimType) {
    match kind {
        PrimType::RoundedRect | PrimType::Shadow => {}
        _ => {}
    }
    let _bad = push_prim(PrimType::Shadow);
}
"""
    hits_bad = scan_text("crates/unbound-widgets/src/custom_overlay.rs", sample_shadow)
    assert len(hits_bad) == 1 and hits_bad[0].rule_id == "handwritten-prim-shadow", (
        f"Expected 1 handwritten-prim-shadow violation, got {hits_bad}"
    )
    hits_good = scan_text("crates/unbound-widgets/src/surface_chrome.rs", sample_shadow)
    assert len(hits_good) == 0, f"SurfaceChrome module must pass, got {hits_good}"

    # 9. 新规则 `deprecated-popup` 与 `deprecated-pill-filter`：新调用拦截，原定义文件放行。
    sample_deprecated = """
fn legacy_calls(rect: Rect) {
    let d = PopupDesc::new(rect, "Title", "Body");
    let _ = emit_popup(1, &d, ControlState::Normal);
    let _ = ButtonDesc::pill_filter("All", true);
}
"""
    hits = scan_text("apps/showcase/src/pages/sample.rs", sample_deprecated)
    assert sum(h.rule_id == "deprecated-popup" for h in hits) == 2, (
        f"Expected 2 deprecated-popup violations, got {hits}"
    )
    assert sum(h.rule_id == "deprecated-pill-filter" for h in hits) == 1, (
        f"Expected 1 deprecated-pill-filter violation, got {hits}"
    )
    sample_pill_def = "pub fn pill_filter(label: impl Into<String>, active: bool) -> Self {}\n"
    assert len(scan_text("crates/unbound-widgets/src/button.rs", sample_pill_def)) == 0
    sample_popup_def = "pub struct PopupDesc {}\npub fn emit_popup() {}\n"
    assert len(scan_text("crates/unbound-widgets/src/popup.rs", sample_popup_def)) == 0

    # 10. 新规则 `text-close-button`：拦截单行与跨行纯文本关闭按钮，放行 i18n 字段、注释与 `FluentIcon::Close`。
    sample_close_btn = (
        '// Do not write ButtonDesc::subtle("Close") in overlays\n'
        "fn build_header() {\n"
        '    let _bad1 = ButtonDesc::subtle("Close");\n'
        '    let _bad2 = NoticeHostDrawerButtonWidget::subtle("\u5173\u95ed");\n'
        '    let _bad3 = ButtonDesc::ghost("\u00d7");\n'
        "    let _bad4 = ButtonDesc::label(\n"
        '        "Close"\n'
        "    );\n"
        "    let _bad5 = ModalAction::secondary(\n"
        "        KEY,\n"
        '        "Close",\n'
        "    );\n"
        '    let _i18n = Strings { close: "Close", dismiss: "\u5173\u95ed" };\n'
        "    let _good_tuple = (ButtonDesc::icon_ghost(FluentIcon::Close), \"Close\");\n"
        "    let _good = ButtonDesc::icon_ghost(FluentIcon::Close);\n"
        "}\n"
    )
    hits = scan_text("crates/unbound-app/src/sample_drawer.rs", sample_close_btn)
    assert len(hits) == 5 and all(h.rule_id == "text-close-button" for h in hits), (
        f"Expected 5 text-close-button violations, got {hits}"
    )

    # 11. 存量豁免棘轮：未超限放行，超限立刻拦截，未豁免规则不受影响。
    fake_exemptions = {
        ("crates/unbound-widgets/src/legacy.rs", "overlay-token"): LegacyExemption(
            1, "#1995/#1997", "test ratchet"
        )
    }
    hit_one = [Violation(10, "overlay-token", "token", "Token::OVERLAY_BG")]
    errs, ex = evaluate_file_violations(
        "crates/unbound-widgets/src/legacy.rs", hit_one, fake_exemptions
    )
    assert len(errs) == 0 and ex == 1, f"Expected 0 errors / 1 exempted, got {errs}, {ex}"

    hit_two = [
        Violation(10, "overlay-token", "token", "Token::OVERLAY_BG"),
        Violation(20, "overlay-token", "token", "Token::SURFACE_RAISED"),
    ]
    errs, ex = evaluate_file_violations(
        "crates/unbound-widgets/src/legacy.rs", hit_two, fake_exemptions
    )
    assert len(errs) == 2 and ex == 0 and "ratchet cap" in errs[0].reason, (
        f"Expected ratchet failure on exceeded count, got {errs}, {ex}"
    )

    # 12. 校验第 1 批已完成收敛的核心浮层文件严禁存在材质/模糊豁免，且所有豁免均带 Issue 引用。
    converged_set = set(CONVERGED_CORE_OVERLAY_FILES) | set(DRAWER_TOKEN_FILES)
    for (rel, rule_id), entry in LEGACY_EXEMPTIONS.items():
        assert ISSUE_REF_RE.search(entry.issue_ref), (
            f"Legacy exemption {(rel, rule_id)} missing issue ref: {entry.issue_ref}"
        )
        assert entry.max_count > 0, f"Legacy exemption {(rel, rule_id)} must have max_count > 0"
        if rel in converged_set:
            assert rule_id not in ("overlay-token", "standalone-backdrop"), (
                f"Converged Batch 1 overlay file must not carry {rule_id} exemption: {rel}"
            )

    # 13. 校验扩展目录覆盖 DevTools、Settings 与 Showcase。
    scan_rel_dirs = {d.relative_to(ROOT).as_posix() for d in GLOBAL_SCAN_DIRS}
    for required_dir in (
        "crates/unbound-devtools/src",
        "crates/unbound-settings/src",
        "apps/showcase/src",
    ):
        assert required_dir in scan_rel_dirs, f"Missing required scan dir: {required_dir}"

    print("check_overlay_hygiene self-tests: OK (13/13 passed).")
    return 0


def main() -> int:
    if "--self-test" in sys.argv[1:]:
        return run_self_tests()

    # 校验所有扫描目录、受控目标路径与豁免文件均真实存在，防止重构改名导致静默漏扫。
    missing_dirs = [d.relative_to(ROOT).as_posix() for d in GLOBAL_SCAN_DIRS if not d.is_dir()]
    if missing_dirs:
        for rel in missing_dirs:
            print(f"ERROR: registered overlay hygiene scan dir is missing: {rel}", file=sys.stderr)
        return 1

    registered_files = (
        *CORE_OVERLAY_FILES,
        *DRAWER_TOKEN_FILES,
        *OFFICIAL_PORTAL_ROOT_FILES,
        *SURFACE_CHROME_FILES,
        *DEPRECATED_POPUP_DEF_FILES,
        *(rel for rel, _ in LEGACY_EXEMPTIONS),
    )
    missing_targets = sorted({rel for rel in registered_files if not (ROOT / rel).is_file()})
    if missing_targets:
        for rel in missing_targets:
            print(
                f"ERROR: registered overlay hygiene target is missing: {rel}",
                file=sys.stderr,
            )
        return 1

    total_errors = 0
    total_exempted = 0
    checked_files = 0
    for base in GLOBAL_SCAN_DIRS:
        for rs_file in sorted(base.rglob("*.rs")):
            checked_files += 1
            rel = rs_file.relative_to(ROOT).as_posix()
            raw_hits = scan_file(rs_file)
            errors, exempted = evaluate_file_violations(rel, raw_hits)
            total_exempted += exempted
            for hit in errors:
                print(
                    f"ERROR: overlay hygiene gate violation [{hit.rule_id}] at {rel}:{hit.line_no}: {hit.reason}\n"
                    f"       {hit.snippet}\n"
                    f"       Use `SurfaceChrome::overlay` / `FloatingSurface` / `ZBand` / `FluentIcon::Close`\n"
                    f"       (ADR-0126 / #1999), or annotate an audited exception with `// overlay-hygiene-ok`."
                )
                total_errors += 1

    if total_errors > 0:
        print(f"\ncheck_overlay_hygiene failed with {total_errors} violation(s).")
        return 1

    print(
        f"check_overlay_hygiene: OK "
        f"({checked_files} Rust source files checked across {len(GLOBAL_SCAN_DIRS)} dirs, "
        f"{len(CORE_OVERLAY_FILES) + len(DRAWER_TOKEN_FILES)} core overlay targets guarded, "
        f"{len(LEGACY_EXEMPTIONS)} legacy ratchet entries / {total_exempted} grandfathered hits, "
        f"0 new violations)."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
