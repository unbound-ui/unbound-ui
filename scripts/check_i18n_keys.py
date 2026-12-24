#!/usr/bin/env python3
"""Static i18n catalog and source-code guard for unbound-ui and downstream apps.

Checks two classes of regressions without requiring compilation:
1. TOML catalog integrity across all `locales/` directories under `crates/`:
   - Missing required locales (7 built-in locales by default)
   - Duplicate keys across shard files
   - Missing / extra keys relative to the base locale (`en-US`)
   - Empty or whitespace-only values
   - Invalid `{placeholder}` syntax and cross-locale placeholder drift
   - Plural table contract (`.other` required, allowed subkeys, placeholder parity)
   - Raw dot-key leak inside translation values (e.g. `toast.clipboard.copy_badge`)
2. Production Rust source hygiene:
   - Raw dot-key literals leaked directly into Toast / Dialog / Banner / Notice calls
     (e.g. `toast.clipboard.copy_badge · toast.clipboard.copy_detail`)
   - Weak string-key lookups (`.t("...")`, `.t_args("...", ...)`, `.t_plural("...", ...)`)
     referencing unknown keys missing from discovered catalogs and static registrations

Supports `--self-test` for built-in regression verification and `--report-unused`
to list catalog keys not referenced by any Rust source identifier.
"""

from __future__ import annotations

import argparse
import re
import sys
import tempfile
import tomllib
from pathlib import Path

DEFAULT_REQUIRED_LOCALES: tuple[str, ...] = (
    "en-US",
    "zh-CN",
    "zh-TW",
    "ja-JP",
    "ko-KR",
    "de-DE",
    "fr-FR",
)
BASE_LOCALE = "en-US"
ALLOWED_PLURAL_SUBKEYS = frozenset(("zero", "one", "other"))
CLDR_PLURAL_CANDIDATES = frozenset(("zero", "one", "two", "few", "many", "other"))

COMMON_FILE_EXTENSIONS = frozenset((
    "rs", "toml", "json", "yaml", "yml", "md", "txt", "png", "jpg", "jpeg", "gif",
    "webp", "svg", "ico", "bmp", "mp3", "mp4", "wav", "ogg", "flac", "zip", "tar",
    "gz", "7z", "exe", "dll", "so", "dylib", "log", "cfg", "ini", "env", "lock",
    "css", "html", "htm", "js", "ts", "py", "sh", "pdf", "csv",
))
COMMON_DOMAIN_TLDS = frozenset((
    "com", "org", "net", "io", "dev", "cn", "edu", "gov", "app", "gg", "ai", "co", "me", "uk",
))
KNOWN_I18N_PREFIXES = frozenset((
    "toast", "dialog", "menu", "btn", "button", "label", "title", "error", "err",
    "warn", "warning", "msg", "message", "hint", "tooltip", "nav", "settings",
    "status", "action", "panel", "tab", "modal", "alert", "confirm", "clipboard",
    "i18n", "common", "app", "window", "sidebar", "toolbar", "footer", "header",
    "empty", "loading", "search", "filter", "sort", "view", "edit", "file", "help",
    "about", "update", "updater", "welcome", "tray", "shortcut",
))

SEGMENT_RE = re.compile(r"^[a-z][a-z0-9_-]*$")
PLACEHOLDER_IDENT_RE = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")
CFG_TEST_RE = re.compile(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]")
WEAK_LOOKUP_RE = re.compile(
    r"\b(?:i18n|bundle|view|ctx)\s*(?:\(\s*\))?\s*\.\s*(?:t|t_args|t_plural)\s*\(\s*\"([^\"]+)\""
)
REGISTER_KEY_RE = re.compile(r"\(\s*\"([^\"]+)\"\s*,")
UI_NOTICE_CALL_RE = re.compile(
    r"(?:Toast::[a-z_]+|show_toast|push_toast|toast_(?:info|success|warning|error)|"
    r"AlertDialog::[a-z_]+|Notification::[a-z_]+|NoticeBanner::[a-z_]+)\s*\([^;\n]*"
)
STRING_LITERAL_RE = re.compile(r"\"((?:[^\"\\]|\\.)*)\"")


def is_test_path(rel_posix: str, filename: str) -> bool:
    """判断路径是否属于测试、示例或基准代码。"""
    parts = Path(rel_posix).parts
    return (
        "tests" in parts
        or "benches" in parts
        or "examples" in parts
        or filename in ("tests.rs", "test.rs")
        or filename.endswith("_tests.rs")
        or filename.endswith("_test.rs")
    )


def strip_comments_keep_strings(line: str, block_depth: int) -> tuple[str, int]:
    """剥离单行与嵌套块注释，同时保留字符串字面量完整。"""
    out: list[str] = []
    i = 0
    n = len(line)
    in_string = False
    while i < n:
        ch = line[i]
        nxt = line[i + 1] if i + 1 < n else ""
        if block_depth > 0:
            if ch == "/" and nxt == "*":
                block_depth += 1
                i += 2
            elif ch == "*" and nxt == "/":
                block_depth -= 1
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
            block_depth += 1
            i += 2
            continue
        if ch == '"':
            in_string = True
            out.append(ch)
            i += 1
            continue
        out.append(ch)
        i += 1
    return "".join(out), block_depth


def compute_cfg_test_lines(lines: list[str]) -> set[int]:
    """计算属于 `#[cfg(test)]` 块的 0-based 行号集合。"""
    ignored: set[int] = set()
    pending = False
    in_block = False
    depth = 0
    block_comment_depth = 0
    for idx, raw in enumerate(lines):
        code, block_comment_depth = strip_comments_keep_strings(raw, block_comment_depth)
        if in_block:
            ignored.add(idx)
            depth += code.count("{") - code.count("}")
            if depth <= 0:
                in_block = False
                depth = 0
            continue
        if CFG_TEST_RE.search(code):
            ignored.add(idx)
            if "{" in code:
                depth = code.count("{") - code.count("}")
                if depth > 0:
                    in_block = True
            else:
                pending = True
            continue
        if pending:
            s = code.strip()
            ignored.add(idx)
            if not s or s.startswith("#["):
                continue
            if "{" in code:
                depth = code.count("{") - code.count("}")
                pending = False
                if depth > 0:
                    in_block = True
            elif s.endswith(";"):
                pending = False
    return ignored


def looks_like_raw_i18n_key(token: str) -> bool:
    """判断单个词元是否疑似未翻译的原始点分 i18n 键名。"""
    trimmed = token.strip()
    if not trimmed or any(c.isspace() for c in trimmed) or "." not in trimmed:
        return False
    segs = trimmed.split(".")
    if len(segs) < 2:
        return False
    for seg in segs:
        if not SEGMENT_RE.match(seg):
            return False
    if segs[-1] in COMMON_FILE_EXTENSIONS or segs[-1] in COMMON_DOMAIN_TLDS:
        return False
    if len(segs) >= 3:
        return True
    return any("_" in seg for seg in segs) or segs[0] in KNOWN_I18N_PREFIXES


def find_raw_i18n_key_token(text: str) -> str | None:
    """在复合展示文本中探测首个疑似裸露的原始点分 i18n 键名。"""
    for raw in re.split(r"[\s\u00b7|/,;()\[\]<>]+", text.strip()):
        tok = raw.strip(":\"'`")
        if looks_like_raw_i18n_key(tok):
            return tok
    return None


def parse_placeholders(raw: str) -> tuple[set[str] | None, str | None]:
    """解析模板中的 `{name}` 占位符集合（支持 `{{`/`}}` 转义），语法非法时返回错误信息。"""
    placeholders: set[str] = set()
    i = 0
    n = len(raw)
    while i < n:
        ch = raw[i]
        if ch == "{":
            if i + 1 < n and raw[i + 1] == "{":
                i += 2
                continue
            end = raw.find("}", i + 1)
            if end == -1:
                return None, f"unclosed '{{' in template {raw!r}"
            name = raw[i + 1 : end]
            if "{" in name:
                return None, f"unexpected '{{' inside placeholder in template {raw!r}"
            if not name:
                return None, f"empty placeholder '{{}}' in template {raw!r}"
            if not PLACEHOLDER_IDENT_RE.match(name):
                return None, f"invalid placeholder name '{{{name}}}' in template {raw!r}"
            placeholders.add(name)
            i = end + 1
        elif ch == "}":
            if i + 1 < n and raw[i + 1] == "}":
                i += 2
                continue
            return None, f"unmatched '}}' in template {raw!r}"
        else:
            i += 1
    return placeholders, None


def is_plural_leaf_dict(obj: dict[str, object]) -> bool:
    """判断字典是否为 CLDR 复数叶子表。"""
    return bool(obj) and all(
        k in CLDR_PLURAL_CANDIDATES and isinstance(v, str) for k, v in obj.items()
    )


def flatten_toml_table(
    table: dict[str, object],
    prefix: str,
    rel_file: str,
    entries: dict[str, object],
    violations: list[str],
) -> None:
    """递归展平 TOML 表，保留复数叶子表为 dict，普通文本展平为点分键。"""
    for k, v in table.items():
        full_key = f"{prefix}.{k}" if prefix else k
        if isinstance(v, str):
            if full_key in entries:
                violations.append(
                    f"{rel_file}: [duplicate_key] duplicate key '{full_key}' across shard files"
                )
            else:
                entries[full_key] = v
        elif isinstance(v, dict):
            if is_plural_leaf_dict(v):
                if full_key in entries:
                    violations.append(
                        f"{rel_file}: [duplicate_key] duplicate key '{full_key}' across shard files"
                    )
                else:
                    entries[full_key] = v
            elif not v:
                violations.append(f"{rel_file}: [empty_value] empty table '{full_key}'")
            else:
                flatten_toml_table(v, full_key, rel_file, entries, violations)
        else:
            violations.append(
                f"{rel_file}: [invalid_entry_type] key '{full_key}' has unsupported TOML type {type(v).__name__}"
            )


def discover_catalog_dirs(root: Path) -> list[Path]:
    """发现仓库内 `crates/` 下所有独立词典目录（兼容嵌套子词典目录布局）。"""
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return []
    found: list[Path] = []
    for ldir in sorted(crates_dir.rglob("locales")):
        if not ldir.is_dir():
            continue
        direct_has_locales = any(
            (ldir / f"{tag}.toml").is_file() or (ldir / tag).is_dir()
            for tag in DEFAULT_REQUIRED_LOCALES
        )
        if direct_has_locales:
            found.append(ldir)
            continue
        for sub in sorted(ldir.iterdir()):
            if not sub.is_dir():
                continue
            sub_has_locales = any(
                (sub / f"{tag}.toml").is_file() or (sub / tag).is_dir()
                for tag in DEFAULT_REQUIRED_LOCALES
            )
            if sub_has_locales:
                found.append(sub)
    return found


def load_locale_entries(
    cat_dir: Path,
    tag: str,
    root: Path,
    violations: list[str],
) -> dict[str, object] | None:
    """加载单个语种对应的单文件或分片目录词条。"""
    files: list[Path] = []
    single = cat_dir / f"{tag}.toml"
    if single.is_file():
        files.append(single)
    shard_dir = cat_dir / tag
    if shard_dir.is_dir():
        files.extend(sorted(shard_dir.glob("*.toml")))
    if not files:
        return None
    entries: dict[str, object] = {}
    for f in files:
        rel = f.relative_to(root).as_posix()
        try:
            data = tomllib.loads(f.read_text(encoding="utf-8"))
        except tomllib.TOMLDecodeError as exc:
            violations.append(f"{rel}: [parse_error] {exc}")
            continue
        flatten_toml_table(data, "", rel, entries, violations)
    return entries


def audit_catalog(
    cat_dir: Path,
    root: Path,
    required_locales: tuple[str, ...],
) -> tuple[dict[str, object], list[str]]:
    """对单个词典目录执行全套 8 条静态一致性审计。"""
    rel_cat = cat_dir.relative_to(root).as_posix()
    violations: list[str] = []
    loaded: dict[str, dict[str, object]] = {}

    for tag in required_locales:
        entries = load_locale_entries(cat_dir, tag, root, violations)
        if entries is None:
            violations.append(f"{rel_cat}: [missing_locale] required locale '{tag}' is missing")
        else:
            loaded[tag] = entries

    base = loaded.get(BASE_LOCALE)
    if base is None:
        return {}, violations

    # 校验基准语种条目本身（非空、占位符语法、复数内部对齐、原始键防泄漏）。
    base_placeholders: dict[str, set[str]] = {}
    base_plural_ph: dict[str, dict[str, set[str]]] = {}

    for key, val in base.items():
        if isinstance(val, str):
            if not val.strip():
                violations.append(f"{rel_cat}/{BASE_LOCALE}: [empty_value] key '{key}' is blank")
            leaked = find_raw_i18n_key_token(val)
            if leaked or ("." in key and val.strip() == key):
                tok = leaked or val.strip()
                violations.append(
                    f"{rel_cat}/{BASE_LOCALE}: [raw_key_leak] key '{key}' contains raw dot-key '{tok}'"
                )
            phs, err = parse_placeholders(val)
            if err:
                violations.append(f"{rel_cat}/{BASE_LOCALE}: [invalid_placeholder] key '{key}': {err}")
            elif phs is not None:
                base_placeholders[key] = phs
        elif isinstance(val, dict):
            sub_phs: dict[str, set[str]] = {}
            if "other" not in val:
                violations.append(
                    f"{rel_cat}/{BASE_LOCALE}: [plural_missing_other] key '{key}' missing '.other'"
                )
            for sk, sv in val.items():
                if sk not in ALLOWED_PLURAL_SUBKEYS:
                    violations.append(
                        f"{rel_cat}/{BASE_LOCALE}: [plural_unknown_subkey] key '{key}.{sk}'"
                    )
                if not isinstance(sv, str) or not sv.strip():
                    violations.append(
                        f"{rel_cat}/{BASE_LOCALE}: [empty_value] key '{key}.{sk}' is blank"
                    )
                    continue
                leaked = find_raw_i18n_key_token(sv)
                if leaked:
                    violations.append(
                        f"{rel_cat}/{BASE_LOCALE}: [raw_key_leak] key '{key}.{sk}' contains raw dot-key '{leaked}'"
                    )
                phs, err = parse_placeholders(sv)
                if err:
                    violations.append(
                        f"{rel_cat}/{BASE_LOCALE}: [invalid_placeholder] key '{key}.{sk}': {err}"
                    )
                elif phs is not None:
                    sub_phs[sk] = phs
            other_ph = sub_phs.get("other")
            if other_ph is not None:
                for sk, sph in sub_phs.items():
                    if sk == "other" or sk not in ALLOWED_PLURAL_SUBKEYS:
                        continue
                    if sk == "zero":
                        if sph != other_ph and sph != (other_ph - {"count"}):
                            violations.append(
                                f"{rel_cat}/{BASE_LOCALE}: [plural_placeholder_mismatch] key '{key}.zero' {sorted(sph)} != {sorted(other_ph)}"
                            )
                    elif sph != other_ph:
                        violations.append(
                            f"{rel_cat}/{BASE_LOCALE}: [plural_placeholder_mismatch] key '{key}.{sk}' {sorted(sph)} != {sorted(other_ph)}"
                        )
            base_plural_ph[key] = sub_phs

    # 校验其他语种相对基准语种的键集与占位符一致性。
    for tag, entries in loaded.items():
        if tag == BASE_LOCALE:
            continue
        for key in sorted(base.keys() - entries.keys()):
            violations.append(
                f"{rel_cat}/{tag}: [missing_key] missing key '{key}' required by '{BASE_LOCALE}'"
            )
        for key in sorted(entries.keys() - base.keys()):
            violations.append(
                f"{rel_cat}/{tag}: [extra_key] extra key '{key}' not present in '{BASE_LOCALE}'"
            )
        for key, base_val in base.items():
            if key not in entries:
                continue
            loc_val = entries[key]
            if isinstance(base_val, str) and isinstance(loc_val, str):
                if not loc_val.strip():
                    violations.append(f"{rel_cat}/{tag}: [empty_value] key '{key}' is blank")
                leaked = find_raw_i18n_key_token(loc_val)
                if leaked or ("." in key and loc_val.strip() == key):
                    tok = leaked or loc_val.strip()
                    violations.append(
                        f"{rel_cat}/{tag}: [raw_key_leak] key '{key}' contains raw dot-key '{tok}'"
                    )
                phs, err = parse_placeholders(loc_val)
                if err:
                    violations.append(f"{rel_cat}/{tag}: [invalid_placeholder] key '{key}': {err}")
                elif phs is not None and key in base_placeholders and phs != base_placeholders[key]:
                    violations.append(
                        f"{rel_cat}/{tag}: [placeholder_mismatch] key '{key}' {sorted(phs)} != {BASE_LOCALE} {sorted(base_placeholders[key])}"
                    )
            elif isinstance(base_val, dict) and isinstance(loc_val, dict):
                if "other" not in loc_val:
                    violations.append(
                        f"{rel_cat}/{tag}: [plural_missing_other] key '{key}' missing '.other'"
                    )
                base_sub = base_plural_ph.get(key, {})
                base_other = base_sub.get("other")
                for sk, sv in loc_val.items():
                    if sk not in ALLOWED_PLURAL_SUBKEYS:
                        violations.append(f"{rel_cat}/{tag}: [plural_unknown_subkey] key '{key}.{sk}'")
                        continue
                    if not isinstance(sv, str) or not sv.strip():
                        violations.append(f"{rel_cat}/{tag}: [empty_value] key '{key}.{sk}' is blank")
                        continue
                    leaked = find_raw_i18n_key_token(sv)
                    if leaked:
                        violations.append(
                            f"{rel_cat}/{tag}: [raw_key_leak] key '{key}.{sk}' contains raw dot-key '{leaked}'"
                        )
                    phs, err = parse_placeholders(sv)
                    if err:
                        violations.append(
                            f"{rel_cat}/{tag}: [invalid_placeholder] key '{key}.{sk}': {err}"
                        )
                        continue
                    if phs is None:
                        continue
                    if sk in base_sub:
                        if phs != base_sub[sk]:
                            violations.append(
                                f"{rel_cat}/{tag}: [plural_placeholder_mismatch] key '{key}.{sk}' {sorted(phs)} != {BASE_LOCALE} {sorted(base_sub[sk])}"
                            )
                    elif sk == "zero" and base_other is not None:
                        if phs != base_other and phs != (base_other - {"count"}):
                            violations.append(
                                f"{rel_cat}/{tag}: [plural_placeholder_mismatch] key '{key}.zero' {sorted(phs)} != {BASE_LOCALE} {sorted(base_other)}"
                            )
                    elif base_other is not None and phs != base_other:
                        violations.append(
                            f"{rel_cat}/{tag}: [plural_placeholder_mismatch] key '{key}.{sk}' {sorted(phs)} != {BASE_LOCALE} {sorted(base_other)}"
                        )
            else:
                violations.append(
                    f"{rel_cat}/{tag}: [plural_kind_mismatch] key '{key}' type differs from '{BASE_LOCALE}'"
                )

    return base, violations


def to_ident(key: str) -> str:
    """与 `unbound-i18n-codegen::to_ident` 保持一致的键名标识符映射。"""
    out: list[str] = []
    for idx, ch in enumerate(key):
        if ch.isascii() and (ch.isalnum() or ch == "_"):
            if idx == 0 and ch.isdigit():
                out.append("_")
            out.append(ch)
        else:
            out.append("_")
    return "".join(out)


def audit_rust_sources(
    root: Path,
    known_catalog_keys: set[str],
) -> tuple[int, list[str]]:
    """扫描 `crates/` 非测试 Rust 源码，拦截弱类型死键查表与 UI 通知中裸露 dot-key。"""
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return 0, []

    scanned = 0
    violations: list[str] = []

    # 先收集生产代码中通过 register_locale / register_bilingual 显式注册过的静态键，避免误报。
    registered_keys: set[str] = set(known_catalog_keys)
    prod_files: list[tuple[str, list[str], set[int]]] = []

    for path in sorted(crates_dir.rglob("*.rs")):
        rel = path.relative_to(root).as_posix()
        if is_test_path(rel, path.name):
            continue
        scanned += 1
        lines = path.read_text(encoding="utf-8").splitlines()
        cfg_test = compute_cfg_test_lines(lines)
        prod_files.append((rel, lines, cfg_test))

        block_depth = 0
        in_register = False
        for idx, raw in enumerate(lines):
            code, block_depth = strip_comments_keep_strings(raw, block_depth)
            if idx in cfg_test:
                continue
            if "register_locale" in code or "register_bilingual" in code:
                in_register = True
            if in_register:
                for m in REGISTER_KEY_RE.finditer(code):
                    registered_keys.add(m.group(1))
                if ";" in code:
                    in_register = False

    for rel, lines, cfg_test in prod_files:
        block_depth = 0
        for idx, raw in enumerate(lines):
            code, block_depth = strip_comments_keep_strings(raw, block_depth)
            if idx in cfg_test:
                continue
            # 1. 检测面向用户的 Toast / Dialog / Notification 调用中直接传入原始 dot-key 字面量。
            for call_m in UI_NOTICE_CALL_RE.finditer(code):
                snippet = call_m.group(0)
                for lit_m in STRING_LITERAL_RE.finditer(snippet):
                    literal_val = lit_m.group(1)
                    leaked = find_raw_i18n_key_token(literal_val)
                    if leaked:
                        violations.append(
                            f"{rel}:{idx + 1}: [raw_dot_key_in_ui] raw i18n key '{leaked}' "
                            f"passed directly to UI notice/dialog call (use typed codegen strings)"
                        )
            # 2. 检测弱类型字符串查表 `.t("...")` 中的死键。
            for lookup_m in WEAK_LOOKUP_RE.finditer(code):
                key = lookup_m.group(1)
                if key not in registered_keys:
                    violations.append(
                        f"{rel}:{idx + 1}: [weak_lookup_dead_key] weak lookup for unregistered "
                        f"key '{key}' (migrate to unbound-i18n-codegen typed fields)"
                    )

    return scanned, violations


def report_unused_keys(root: Path, catalog_keys_by_dir: dict[str, set[str]]) -> None:
    """输出词典中未在 `crates/` 任何 Rust 源码中出现过对应标识符的潜在死键清单。"""
    tokens: set[str] = set()
    crates_dir = root / "crates"
    if crates_dir.is_dir():
        for path in crates_dir.rglob("*.rs"):
            tokens.update(
                re.findall(r"\b[A-Za-z_][A-Za-z0-9_]*\b", path.read_text(encoding="utf-8", errors="ignore"))
            )
    total_unused = 0
    for rel_cat, keys in sorted(catalog_keys_by_dir.items()):
        unused = sorted(
            k for k in keys if to_ident(k) not in tokens and f"fmt_{to_ident(k)}" not in tokens
        )
        if unused:
            total_unused += len(unused)
            print(f"[i18n-keys-unused] {rel_cat}: {len(unused)} unreferenced key(s): {', '.join(unused[:12])}")
    print(f"[i18n-keys-unused] total unreferenced catalog keys: {total_unused}")


def scan_repo(
    root: Path,
    required_locales: tuple[str, ...] = DEFAULT_REQUIRED_LOCALES,
    *,
    report_unused: bool = False,
) -> tuple[int, int, list[str]]:
    """执行全仓词典完整性与生产源码静态审计。"""
    catalog_dirs = discover_catalog_dirs(root)
    violations: list[str] = []
    known_keys: set[str] = set()
    catalog_keys_by_dir: dict[str, set[str]] = {}

    for cat_dir in catalog_dirs:
        base_entries, cat_violations = audit_catalog(cat_dir, root, required_locales)
        violations.extend(cat_violations)
        known_keys.update(base_entries.keys())
        catalog_keys_by_dir[cat_dir.relative_to(root).as_posix()] = set(base_entries.keys())

    scanned_rs, src_violations = audit_rust_sources(root, known_keys)
    violations.extend(src_violations)

    if report_unused:
        report_unused_keys(root, catalog_keys_by_dir)

    return len(catalog_dirs), scanned_rs, violations


def run_self_test() -> int:
    """运行内置回归测试，覆盖 8 条词典规则与 UI 原始键泄漏场景。"""
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        loc = root / "crates" / "demo" / "locales"
        src = root / "crates" / "demo" / "src"
        loc.mkdir(parents=True)
        src.mkdir(parents=True)

        # 1. 合法 2 语种词典（含嵌套表与复数表）+ 干净源码 -> PASS
        (loc / "en-US.toml").write_text(
            '[toast.clipboard]\ncopy_badge = "Copied"\ncopy_detail = "Copied {count} chars"\n'
            '[toast.clipboard.items]\none = "{count} item"\nother = "{count} items"\n',
            encoding="utf-8",
        )
        (loc / "zh-CN.toml").write_text(
            '[toast.clipboard]\ncopy_badge = "Copied ZH"\ncopy_detail = "Copied {count} ZH"\n'
            '[toast.clipboard.items]\nother = "{count} items ZH"\n',
            encoding="utf-8",
        )
        (src / "clean.rs").write_text(
            'pub fn ok(view: &View) -> String {\n'
            '    let _ = show_toast("Copied to clipboard");\n'
            '    let _ = show_toast("Saved settings.json");\n'
            '    view.t("toast.clipboard.copy_badge")\n'
            '}\n',
            encoding="utf-8",
        )
        cats, rs_cnt, viols = scan_repo(root, required_locales=("en-US", "zh-CN"))
        assert cats == 1 and rs_cnt == 1 and not viols, f"expected clean pass, got {viols}"

        # 2. 注入缺键、占位符漂移、译文原始 dot-key 泄漏 -> FAIL
        (loc / "zh-CN.toml").write_text(
            '[toast.clipboard]\ncopy_badge = "toast.clipboard.copy_badge"\n'
            'copy_detail = "Copied {wrong_var}"\n',
            encoding="utf-8",
        )
        # 3. 注入 UI Toast 裸露 dot-key 与弱类型死键查表 -> FAIL
        (src / "bad.rs").write_text(
            'pub fn leak(ctx: &Ctx) -> String {\n'
            '    let _ = show_toast("toast.clipboard.copy_badge \u00b7 toast.clipboard.copy_detail");\n'
            '    ctx.t("toast.clipboard.nonexistent_key")\n'
            '}\n',
            encoding="utf-8",
        )
        _, _, viols = scan_repo(root, required_locales=("en-US", "zh-CN"))
        assert any("[raw_key_leak]" in v for v in viols), viols
        assert any("[placeholder_mismatch]" in v for v in viols), viols
        assert any("[missing_key]" in v for v in viols), viols
        assert any("[raw_dot_key_in_ui]" in v and "toast.clipboard.copy_badge" in v for v in viols), viols
        assert any("[weak_lookup_dead_key]" in v and "nonexistent_key" in v for v in viols), viols

    print("[i18n-keys] self-test passed (all rules & UI dot-key leak regression verified).")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Static guard for i18n TOML catalogs, weak dead-key lookups, and raw dot-key UI leaks."
    )
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parent.parent,
        help="Repository root directory (default: repo root)",
    )
    parser.add_argument(
        "--locales",
        type=str,
        default=",".join(DEFAULT_REQUIRED_LOCALES),
        help="Comma-separated required locale tags (default: 7 built-in locales)",
    )
    parser.add_argument(
        "--report-unused",
        action="store_true",
        help="Print a non-blocking report of catalog keys unreferenced in Rust sources.",
    )
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="Run built-in unit self-test and exit.",
    )
    args = parser.parse_args(argv)

    if args.self_test:
        return run_self_test()

    req = tuple(t.strip() for t in args.locales.split(",") if t.strip())
    cats, rs_cnt, violations = scan_repo(args.root, req, report_unused=args.report_unused)
    if violations:
        print(f"[i18n-keys] FAILED ({len(violations)} violation(s)):", file=sys.stderr)
        for v in violations:
            print(f"  - {v}", file=sys.stderr)
        return 1

    print(
        f"[i18n-keys] passed ({cats} catalog(s), {rs_cnt} non-test Rust file(s), 0 violations)."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
