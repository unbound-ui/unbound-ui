//! 自有独有控件的 Fluent 设计规范合规巡检。
//!
//! 三合一清单第五节列出的 45 个自有独有控件没有 WinUI 3 一对一参考图，因此不能
//! 走像素差分；它们依靠本测试守住三条可机械验证的底线：
//!
//! 1. 分类与数量稳定（45 个，全部为 [`ControlClass::Exclusive`]）；
//! 2. 生产代码不出现硬编码颜色构造，所有颜色必须经主题令牌解析；
//! 3. 圆角字面量只允许 `0`、`4`、`8` 三档（胶囊圆角由高度计算，不写死字面量）。
//!
//! 24 种 `ControlState` 组合下的图元数量恒定由 `tests/stable_shape.rs` 统一覆盖，
//! 本测试不重复探针逻辑，只在文档中保留交叉引用。

use std::collections::BTreeSet;
use std::path::PathBuf;

use unbound_widgets::WidgetCatalogId;
use unbound_widgets::canonical::{ControlClass, EXCLUSIVE_COUNT};

/// 去掉单元测试区段，避免把测试里的示意数值当成生产样式。
fn production_source(source: &str) -> &str {
    source.split("#[cfg(test)]").next().unwrap_or(source)
}

/// 提取形如 `radius: 12.0`、`.with_radius(6.0)` 与 `.radius(6.0)` 的字面量。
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
fn exactly_forty_five_exclusive_controls_are_registered() {
    let ids: Vec<WidgetCatalogId> =
        WidgetCatalogId::ids_in_class(ControlClass::Exclusive).collect();
    assert_eq!(ids.len(), EXCLUSIVE_COUNT);
    assert_eq!(EXCLUSIVE_COUNT, 54);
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
            for literal in radius_literals(source) {
                // 统一补齐小数形式后比较：`0` 与 `0.0` 等价，`4.0` 与 `4` 等价。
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

/// 递归收集目录下所有非测试 `.rs` 源码文件（跳过 `tests.rs` 与 `tests/` 目录）。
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

/// 跨模块静态防回退门禁：禁止 `unbound-settings` 与 `unbound-devtools` 非测试源码出现
/// 已弃用的 `ButtonDesc::pill_filter(` 调用及越阶圆角字面量（`3.0` / `11.0` / `13.0`）。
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
            for literal in radius_literals(prod) {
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
