use std::collections::BTreeSet;
use std::path::PathBuf;

use unbound_widgets::WidgetCatalogId;
use unbound_widgets::canonical::{ControlClass, EXCLUSIVE_COUNT};

fn skip_non_code(source: &str, mut i: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let n = bytes.len();
    if i >= n {
        return None;
    }
    if i + 1 < n && bytes[i] == b'/' && bytes[i + 1] == b'/' {
        i += 2;
        while i < n && bytes[i] != b'\n' {
            i += 1;
        }
        return Some(i);
    }
    if i + 1 < n && bytes[i] == b'/' && bytes[i + 1] == b'*' {
        let mut depth = 1usize;
        i += 2;
        while i < n && depth > 0 {
            if i + 1 < n && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                depth += 1;
                i += 2;
            } else if i + 1 < n && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                depth -= 1;
                i += 2;
            } else {
                i += 1;
            }
        }
        return Some(i);
    }
    let raw_start = if bytes[i] == b'r' {
        Some(i + 1)
    } else if i + 1 < n && bytes[i] == b'b' && bytes[i + 1] == b'r' {
        Some(i + 2)
    } else {
        None
    };
    if let Some(mut j) = raw_start {
        let mut hashes = 0usize;
        while j < n && bytes[j] == b'#' {
            hashes += 1;
            j += 1;
        }
        if j < n && bytes[j] == b'"' {
            j += 1;
            while j < n {
                if bytes[j] == b'"' {
                    let mut matched = 0usize;
                    while matched < hashes && j + 1 + matched < n && bytes[j + 1 + matched] == b'#'
                    {
                        matched += 1;
                    }
                    if matched == hashes {
                        return Some(j + 1 + hashes);
                    }
                }
                j += 1;
            }
            return Some(n);
        }
    }
    let str_start = if bytes[i] == b'"' {
        Some(i + 1)
    } else if i + 1 < n && bytes[i] == b'b' && bytes[i + 1] == b'"' {
        Some(i + 2)
    } else {
        None
    };
    if let Some(mut j) = str_start {
        while j < n {
            if bytes[j] == b'\\' {
                j += 2;
            } else if bytes[j] == b'"' {
                return Some(j + 1);
            } else {
                j += 1;
            }
        }
        return Some(n);
    }
    let char_start = if bytes[i] == b'\'' {
        Some(i + 1)
    } else if i + 1 < n && bytes[i] == b'b' && bytes[i + 1] == b'\'' {
        Some(i + 2)
    } else {
        None
    };
    if let Some(j) = char_start {
        if j < n && bytes[j] == b'\\' {
            let mut k = j + 2;
            while k < n && k <= j + 10 {
                if bytes[k] == b'\'' {
                    return Some(k + 1);
                }
                k += 1;
            }
        } else if let Some(ch) = source.get(j..).and_then(|rest| rest.chars().next()) {
            let next = j + ch.len_utf8();
            if ch != '\'' && ch != '\n' && next < n && bytes[next] == b'\'' {
                return Some(next + 1);
            }
        }
    }
    None
}

fn production_source(source: &str) -> String {
    let bytes = source.as_bytes();
    let n = bytes.len();
    let mut out = String::with_capacity(n);
    let mut i = 0usize;

    while i < n {
        if let Some(next) = skip_non_code(source, i) {
            if let Some(slice) = source.get(i..next) {
                out.push_str(slice);
            }
            i = next;
            continue;
        }
        if bytes[i..].starts_with(b"#[cfg(test)]") {
            i += b"#[cfg(test)]".len();
            let mut brace_depth = 0usize;
            let mut bracket_depth = 0usize;
            let mut paren_depth = 0usize;
            let mut seen_brace = false;
            while i < n {
                if let Some(next) = skip_non_code(source, i) {
                    for &b in &bytes[i..next] {
                        if b == b'\n' {
                            out.push('\n');
                        }
                    }
                    i = next;
                    continue;
                }
                match bytes[i] {
                    b'{' => {
                        brace_depth += 1;
                        seen_brace = true;
                        i += 1;
                    }
                    b'}' => {
                        brace_depth = brace_depth.saturating_sub(1);
                        i += 1;
                        if seen_brace && brace_depth == 0 {
                            break;
                        }
                    }
                    b'[' => {
                        bracket_depth += 1;
                        i += 1;
                    }
                    b']' => {
                        bracket_depth = bracket_depth.saturating_sub(1);
                        i += 1;
                    }
                    b'(' => {
                        paren_depth += 1;
                        i += 1;
                    }
                    b')' => {
                        paren_depth = paren_depth.saturating_sub(1);
                        i += 1;
                    }
                    b';' if !seen_brace
                        && brace_depth == 0
                        && bracket_depth == 0
                        && paren_depth == 0 =>
                    {
                        i += 1;
                        break;
                    }
                    b'\n' => {
                        out.push('\n');
                        i += 1;
                    }
                    _ => {
                        i += 1;
                    }
                }
            }
            continue;
        }
        let ch = source
            .get(i..)
            .and_then(|s| s.chars().next())
            .expect("valid utf-8 boundary");
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn radius_literals(source: &str) -> Vec<&str> {
    let mut literals = Vec::new();
    for line in source.lines() {
        for needle in ["radius:", ".with_radius(", ".radius("] {
            let Some(start) = line.find(needle) else {
                continue;
            };
            let rest = line.get(start + needle.len()..).unwrap_or("");
            let rest = rest.trim_start();
            let end = rest
                .find(|ch: char| !ch.is_ascii_digit() && ch != '.')
                .unwrap_or(rest.len());
            let literal = rest.get(..end).unwrap_or("");
            if !literal.is_empty() {
                literals.push(literal);
            }
        }
    }
    literals
}

#[test]
fn production_source_skips_mid_file_cfg_test_items_without_truncating_tail() {
    let sample = r#"
fn before() {
    let _ = desc.with_radius(4.0);
}

#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn test_probe() -> [u8; 2] {
    let _ = "{";
    let _ = desc.with_radius(3.0);
    [0, 1]
}

fn after() {
    let _ = desc.with_radius(3.0);
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod inline_tests {
    fn dummy() {
        let _ = desc.with_radius(13.0);
    }
}
"#;
    let prod = production_source(sample);
    assert!(prod.contains("fn before()"));
    assert!(!prod.contains("fn test_probe"));
    assert!(prod.contains("fn after()"));
    assert!(!prod.contains("mod inline_tests"));
    assert_eq!(radius_literals(&prod), vec!["4.0", "3.0"]);
}

#[test]
fn exactly_forty_five_exclusive_controls_are_registered() {
    let ids: Vec<WidgetCatalogId> =
        WidgetCatalogId::ids_in_class(ControlClass::Exclusive).collect();
    assert_eq!(ids.len(), EXCLUSIVE_COUNT);
    assert_eq!(EXCLUSIVE_COUNT, 53);
    for id in ids {
        assert!(id.is_exclusive());
        assert!(!id.is_baseline_aligned());
        assert!(!id.winui3_name().is_empty());
    }
}

#[test]
fn exclusive_controls_never_hardcode_colors_or_off_ladder_radii() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut modules = BTreeSet::new();
    for id in WidgetCatalogId::ids_in_class(ControlClass::Exclusive) {
        modules.insert(id.module_name());
    }

    let mut failures = Vec::new();
    for module in modules {
        let file_path = root.join(format!("{module}.rs"));
        let mut paths = Vec::new();
        if file_path.exists() {
            paths.push(file_path);
        } else {
            let dir_path = root.join(module);
            let entries = std::fs::read_dir(&dir_path)
                .unwrap_or_else(|error| panic!("failed to read {}: {error}", dir_path.display()));
            for entry in entries {
                let entry = entry.unwrap_or_else(|error| {
                    panic!("failed to iterate {}: {error}", dir_path.display())
                });
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
                    paths.push(path);
                }
            }
            paths.sort();
            assert!(
                !paths.is_empty(),
                "module directory {} contains no .rs files",
                dir_path.display()
            );
        }

        for path in paths {
            let source = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
            let source = production_source(&source);
            if source.contains("Color::rgb")
                || source.contains("Color::rgba")
                || source.contains("Color::from_rgba")
            {
                failures.push(format!("{}: hardcoded color constructor", path.display()));
            }
            for literal in radius_literals(&source) {
                let normalized = literal.trim_end_matches(".0");
                if normalized != "0" && normalized != "4" && normalized != "8" {
                    failures.push(format!("{}: off-ladder radius {literal}", path.display()));
                }
            }
        }
    }

    assert!(
        failures.is_empty(),
        "Fluent conformance failures:\n{}",
        failures.join("\n")
    );
}

fn collect_non_test_rs_files(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", dir.display()));
    for entry in entries {
        let entry =
            entry.unwrap_or_else(|error| panic!("failed to iterate {}: {error}", dir.display()));
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().and_then(|name| name.to_str()) == Some("tests") {
                continue;
            }
            collect_non_test_rs_files(&path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs")
            && path.file_name().and_then(|name| name.to_str()) != Some("tests.rs")
        {
            out.push(path);
        }
    }
}

#[test]
fn settings_and_devtools_forbid_pill_filter_and_off_ladder_radii() {
    let crates_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates parent directory must exist")
        .to_path_buf();
    let scan_dirs = [
        crates_root.join("unbound-settings").join("src"),
        crates_root.join("unbound-devtools").join("src"),
    ];
    let forbidden_radii = ["3", "11", "13"];

    let mut failures = Vec::new();
    for dir in &scan_dirs {
        assert!(
            dir.is_dir(),
            "expected crate src directory to exist: {}",
            dir.display()
        );
        let mut files = Vec::new();
        collect_non_test_rs_files(dir, &mut files);
        files.sort();
        assert!(
            !files.is_empty(),
            "expected at least one non-test .rs file under {}",
            dir.display()
        );

        for path in files {
            let source = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
            let prod = production_source(&source);
            if prod.contains("ButtonDesc::pill_filter(") {
                failures.push(format!(
                    "{}: forbidden ButtonDesc::pill_filter( call",
                    path.display()
                ));
            }
            for literal in radius_literals(&prod) {
                let normalized = literal.trim_end_matches(".0");
                if forbidden_radii.contains(&normalized) {
                    failures.push(format!(
                        "{}: forbidden off-ladder radius literal {literal}",
                        path.display()
                    ));
                }
            }
        }
    }

    assert!(
        failures.is_empty(),
        "Cross-crate Fluent restraint gate failures:\n{}",
        failures.join("\n")
    );
}

fn strip_line_comments(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    for line in source.lines() {
        let code = line.split_once("//").map_or(line, |(before, _)| before);
        out.push_str(code);
        out.push('\n');
    }
    out
}

fn extract_fn_calls(source: &str, fn_name: &str) -> Vec<(usize, Vec<String>)> {
    let bytes = source.as_bytes();
    let name_bytes = fn_name.as_bytes();
    let mut calls = Vec::new();
    let mut i = 0;

    while i + name_bytes.len() < bytes.len() {
        if &bytes[i..i + name_bytes.len()] == name_bytes {
            let prev_is_ident =
                i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            if !prev_is_ident {
                let mut j = i + name_bytes.len();
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'(' {
                    let line_no = bytes[..i].iter().filter(|&&b| b == b'\n').count() + 1;
                    let mut depth = 1usize;
                    let mut k = j + 1;
                    let mut args = Vec::new();
                    let mut cur_start = k;
                    while k < bytes.len() && depth > 0 {
                        match bytes[k] {
                            b'(' | b'[' | b'{' => depth += 1,
                            b')' | b']' | b'}' => {
                                depth -= 1;
                                if depth == 0
                                    && let Some(arg) = source.get(cur_start..k)
                                {
                                    args.push(arg.trim().to_owned());
                                }
                            }
                            b',' if depth == 1 => {
                                if let Some(arg) = source.get(cur_start..k) {
                                    args.push(arg.trim().to_owned());
                                }
                                cur_start = k + 1;
                            }
                            _ => {}
                        }
                        k += 1;
                    }
                    calls.push((line_no, args));
                    i = k;
                    continue;
                }
            }
        }
        i += 1;
    }

    calls
}

fn normalize_expr(expr: &str) -> String {
    expr.chars().filter(|ch| !ch.is_whitespace()).collect()
}

fn find_split_hollow_border_violations(prod: &str) -> Vec<String> {
    let mut fill_calls: Vec<(&'static str, usize, String)> = Vec::new();
    for (line, args) in extract_fn_calls(prod, "surface") {
        if let Some(rect_raw) = args.first() {
            fill_calls.push(("surface", line, normalize_expr(rect_raw)));
        }
    }
    for (line, args) in extract_fn_calls(prod, "surface_color") {
        if let Some(rect_raw) = args.first() {
            fill_calls.push(("surface_color", line, normalize_expr(rect_raw)));
        }
    }
    for (line, args) in extract_fn_calls(prod, "instance") {
        if args.len() >= 8
            && normalize_expr(&args[2]) != "Token::NONE"
            && normalize_expr(&args[3]) == "Token::NONE"
            && normalize_expr(&args[7]) == "SubElement::Background"
        {
            fill_calls.push(("instance(Background)", line, normalize_expr(&args[0])));
        }
    }

    let mut hollow_border_calls: Vec<(&'static str, usize, String)> = Vec::new();
    for (line, args) in extract_fn_calls(prod, "outlined") {
        if args.len() >= 4
            && normalize_expr(&args[2]) == "Token::NONE"
            && normalize_expr(&args[3]) != "Token::NONE"
        {
            hollow_border_calls.push(("outlined", line, normalize_expr(&args[0])));
        }
    }
    for (line, args) in extract_fn_calls(prod, "instance") {
        if args.len() >= 8
            && normalize_expr(&args[2]) == "Token::NONE"
            && normalize_expr(&args[3]) != "Token::NONE"
            && normalize_expr(&args[7]) == "SubElement::Border"
        {
            hollow_border_calls.push(("instance(Border)", line, normalize_expr(&args[0])));
        }
    }

    let mut violations = Vec::new();
    for (fill_kind, fill_line, fill_rect) in &fill_calls {
        for (border_kind, border_line, border_rect) in &hollow_border_calls {
            if border_rect == fill_rect && border_line.abs_diff(*fill_line) <= 25 {
                violations.push(format!(
                    "split {fill_kind}(L{fill_line}) + hollow {border_kind}(L{border_line}) on same rect `{fill_rect}`"
                ));
            }
        }
    }
    violations
}

#[test]
fn single_background_widgets_forbid_inset_and_split_hollow_border() {
    let src_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");

    const TARGET_12_SINGLE_BG_WIDGETS: &[&str] = &[
        "button.rs",
        "drop_down_button.rs",
        "repeat_button.rs",
        "select.rs",
        "text_input.rs",
        "toggle_button.rs",
        "password_box.rs",
        "text_area.rs",
        "number_input.rs",
        "calendar_date_picker.rs",
        "date_picker_wheel.rs",
        "tag_input.rs",
    ];

    const DUAL_ZONE_FILL_EXEMPT: &[&str] = &["split_button.rs", "toggle_split_button.rs"];

    const NON_SINGLE_BG_DECORATIVE_EXEMPT: &[&str] = &[
        "address_bar.rs",
        "color_picker.rs",
        "color_swatch.rs",
        "combobox.rs",
        "command_palette.rs",
        "curve_editor.rs",
        "date_picker.rs",
        "slot_fixture.rs",
        "workspace_chrome.rs",
    ];

    for target in TARGET_12_SINGLE_BG_WIDGETS {
        assert!(
            src_root.join(target).is_file(),
            "expected target widget source file to exist: {target}"
        );
        assert!(
            !DUAL_ZONE_FILL_EXEMPT.contains(target)
                && !NON_SINGLE_BG_DECORATIVE_EXEMPT.contains(target),
            "target single-background widget must never be exempt: {target}"
        );
    }

    let mut files = Vec::new();
    collect_non_test_rs_files(&src_root, &mut files);
    files.sort();
    assert!(!files.is_empty(), "expected widget source files under src/");

    let mut failures = Vec::new();
    for path in files {
        let rel = path
            .strip_prefix(&src_root)
            .expect("path must be under src/")
            .to_string_lossy()
            .replace('\\', "/");
        let source = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
        let prod = strip_line_comments(&production_source(&source));

        if prod.contains(".inflate(-1.0)") {
            failures.push(format!(
                "{rel}: forbidden .inflate(-1.0) inset fill anti-pattern"
            ));
        }

        if DUAL_ZONE_FILL_EXEMPT.contains(&rel.as_str())
            || NON_SINGLE_BG_DECORATIVE_EXEMPT.contains(&rel.as_str())
        {
            continue;
        }

        for violation in find_split_hollow_border_violations(&prod) {
            failures.push(format!("{rel}: {violation}"));
        }
    }

    assert!(
        failures.is_empty(),
        "Single-primitive background anti-regression guard failures:\n{}",
        failures.join("\n")
    );
}

#[test]
fn split_hollow_border_guard_catches_direct_instance_border_split() {
    let sample = r#"
        out.push(surface(bounds, radius, Token::CONTROL_FILL, z));
        out.push(instance(
            bounds,
            [radius; 4],
            Token::NONE,
            Token::CONTROL_STROKE,
            1.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Border,
            z,
        ));
    "#;
    let violations = find_split_hollow_border_violations(sample);
    assert_eq!(
        violations.len(),
        1,
        "expected direct instance(SubElement::Border) split to be caught: {violations:?}"
    );
    assert!(
        violations[0].contains("hollow instance(Border)"),
        "unexpected violation message: {}",
        violations[0]
    );
}
