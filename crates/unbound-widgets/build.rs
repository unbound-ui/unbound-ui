//! `unbound-widgets` 的构建期 AST 与符号覆盖校验器。
//!
//! 强制执行四项编译期门禁检查：
//! 1. `lib.rs` 中禁止裸 `pub mod`（业务组件必须在 `define_widget_catalog!` 中统一声明）。
//! 2. 每个 `pub struct *Desc` 都必须在 `catalog::emit_widget` 中覆盖。
//! 3. 每个 `pub fn emit_*` 都必须在 `catalog::emit_widget` 中调用。
//! 4. 每个业务组件模块都必须通过 `pub use <mod>::` 在 `lib.rs` 中重导出。

use std::fs;
use std::path::Path;

fn main() {
    // 仅注册文件级 rerun-if-changed，避免目录级指令在 Cargo content 指纹模式下回退检查目录 mtime。
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/lib.rs");
    println!("cargo:rerun-if-changed=src/catalog.rs");

    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let src_dir = Path::new(&manifest_dir).join("src");

    let lib_rs = fs::read_to_string(src_dir.join("lib.rs")).expect("failed to read src/lib.rs");
    let catalog_rs =
        fs::read_to_string(src_dir.join("catalog.rs")).expect("failed to read src/catalog.rs");

    // 规则 1：`lib.rs` 中除基础设施与组合层模块外禁止裸 `pub mod`。
    // `title_bar` 仅提供默认标题栏描述符与保留节点 ID，场景由 `unbound-app` 的
    // `ViewBuilder` 组合既有容器/徽章/按钮生成，没有独立的 `emit_*`，因此按基础设施
    // 模块处理，不纳入 `define_widget_catalog!` 展示目录。
    // `shell` 是应用外壳与展厅的组合层组件集合（品牌徽标、导航项、分组标题、图标按钮、
    // 特性卡片与首屏横幅），由 `unbound-app` 的 `ViewBuilder` 与 `apps/showcase` 直接
    // 组合使用；它不是单一控件，若纳入目录会为每个组合件各生成一个 `WidgetCatalogId`，
    // 与 `WidgetCatalogId::COUNT` 的控件词汇表契约冲突，故按组合层处理。
    const ALLOWED_BARE_MODS: &[&str] = &[
        "avoidance",
        "canonical",
        "catalog",
        "column_header_bar",
        "control_behavior",
        "dag_table",
        "diff",
        "dock_shell",
        "docking_overlay",
        "drag_hud",
        "draw_list",
        "ergonomics",
        "floating_panel_frame",
        "guidance",
        "i18n",
        "icon_renderer",
        "inline_badge_strip",
        "input_dropdown",
        "inventory",
        "layer_contract",
        "layout_transition",
        "marquee",
        "notice",
        "path_picker",
        "primitive",
        "procedural_grid",
        "progress_telemetry",
        "recent_asset_card",
        "reorder",
        "scene_collector",
        "search_box",
        "selection_indicator",
        "shell",
        "shell_chrome_tabs",
        "shortcut_hint_popover",
        "slot_fixture",
        "snapshot",
        "soft_wrap",
        "splitter_bar",
        "status_bar",
        "style_patch",
        "surface_chrome",
        "surface_fill",
        "tab_actions_flyout",
        "tab_hover_preview",
        "tab_strip_actions",
        "tiling",
        "tree_search_filter",
        "title_bar",
        "title_bar_actions",
        "update_banner",
        "update_status_badge",
        "vertical_tab_strip",
        "workspace_chrome",
        "workspace_spaces_flyout",
    ];

    for line in lib_rs.lines() {
        let trimmed = line.trim();
        if let Some(stripped) = trimmed.strip_prefix("pub mod ") {
            if let Some(mod_name) = stripped.strip_suffix(';') {
                let mod_name = mod_name.trim();
                if !ALLOWED_BARE_MODS.contains(&mod_name) {
                    panic!(
                        "Compile error: module `{mod_name}` must be declared inside `define_widget_catalog!` macro in src/lib.rs"
                    );
                }
            }
        }
    }

    // 提取 `define_widget_catalog!` 内部声明的模块
    let catalog_macro_start = lib_rs
        .find("define_widget_catalog!")
        .expect("define_widget_catalog! not found");
    let catalog_macro_body = lib_rs
        .get(catalog_macro_start..)
        .expect("define_widget_catalog! boundary");

    // 扫描 `src/*.rs` 下的所有文件并排序，保证 rerun-if-changed 输出顺序确定。
    let entries = fs::read_dir(&src_dir).expect("failed to read src dir");
    let mut rs_files = Vec::new();
    for entry in entries {
        let entry = entry.expect("failed to read dir entry");
        let path = entry.path();
        if !path.is_file() || path.extension().and_then(|s| s.to_str()) != Some("rs") {
            continue;
        }
        rs_files.push(path);
    }
    rs_files.sort();

    for path in rs_files {
        let file_name = path.file_name().unwrap().to_str().unwrap();
        if file_name != "lib.rs" && file_name != "catalog.rs" {
            println!("cargo:rerun-if-changed=src/{file_name}");
        }
        if file_name == "lib.rs" {
            continue;
        }

        let mod_name = path.file_stem().unwrap().to_str().unwrap();

        // 基础设施与组合层模块（与规则 1 同一白名单）及纯单元测试模块（`*_tests.rs`）
        // 没有独立的展示目录条目，跳过“目录声明 / 重导出 / 发射覆盖”三项检查。
        if ALLOWED_BARE_MODS.contains(&mod_name) || mod_name.ends_with("_tests") {
            continue;
        }

        // 检查模块是否在 `define_widget_catalog!` 中声明
        if !catalog_macro_body.contains(mod_name) {
            panic!(
                "Compile error: module `{mod_name}` in `src/{file_name}` is not declared in `define_widget_catalog!` in src/lib.rs"
            );
        }

        // 规则 4：模块必须在 `lib.rs` 中重导出
        let expected_pub_use = format!("pub use {}::", mod_name);
        if !lib_rs.contains(&expected_pub_use) {
            panic!(
                "Compile error: module `{mod_name}` in `src/{file_name}` is missing top-level re-export in src/lib.rs (expected `{expected_pub_use}`)"
            );
        }

        // 已弃用历史展台模块：`WidgetCatalogId` 变体已在 `catalog.rs` 迁移至官方
        // `SurfaceChrome::overlay` / `LayerTier` 通道，不再调用旧描述符与旧发射函数，
        // 仅保留模块声明与顶层重导出维持兼容。
        const DEPRECATED_CATALOG_EXEMPT_MODS: &[&str] = &["popup"];
        if DEPRECATED_CATALOG_EXEMPT_MODS.contains(&mod_name) {
            continue;
        }

        let content = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));

        // 规则 2：每个 `pub struct *Desc` 都必须在 `catalog.rs` 中出现
        for line in content.lines() {
            let trimmed = line.trim();
            if let Some(stripped) = trimmed.strip_prefix("pub struct ") {
                let rest = stripped.trim();
                let ident: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                if ident.ends_with("Desc") && !catalog_rs.contains(&ident) {
                    panic!(
                        "Compile error: widget descriptor `{ident}` in `src/{file_name}` is not covered by `catalog::emit_widget` and Showcase!"
                    );
                }
            }
        }

        // 规则 3：每个 `pub fn emit_*` 都必须在 `catalog.rs` 中调用
        for line in content.lines() {
            let trimmed = line.trim();
            if let Some(stripped) = trimmed.strip_prefix("pub fn emit_") {
                let rest = stripped.trim();
                let suffix: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                let ident = format!("emit_{suffix}");
                if !ident.ends_with("_with_defaults")
                    && !ident.ends_with("_with_shaper_and_defaults")
                    && !catalog_rs.contains(&ident)
                {
                    panic!(
                        "Compile error: emitter function `{ident}` in `src/{file_name}` is never called in `catalog::emit_widget`!"
                    );
                }
            }
        }
    }

    // 编译期校验并生成 7 语种组件标签词典至 OUT_DIR（全部 7 条 Error 级硬拦截）。
    generate_i18n_catalogs(Path::new(&manifest_dir));
}

fn generate_i18n_catalogs(manifest_dir: &Path) {
    use unbound_i18n_codegen::{CatalogConfig, LocaleType};

    let locales_root = manifest_dir.join("locales");

    // 静态 Copy + const fn 模式（无占位符）。
    for (struct_name, dir_name, out_file) in [
        (
            "BuiltinWidgetLabels",
            "builtin_widget_labels",
            "i18n_builtin_widget_labels.rs",
        ),
        (
            "WindowCaptionCatalog",
            "window_caption_labels",
            "i18n_window_caption_labels.rs",
        ),
        (
            "ReorderMenuCatalog",
            "reorder_menu_labels",
            "i18n_reorder_menu_labels.rs",
        ),
        (
            "ShortcutManagerCatalog",
            "shortcut_manager_labels",
            "i18n_shortcut_manager_labels.rs",
        ),
        (
            "UpdateBannerCatalog",
            "update_banner_labels",
            "i18n_update_banner_labels.rs",
        ),
        (
            "SchemaInheritanceCatalog",
            "schema_inheritance_labels",
            "i18n_schema_inheritance_labels.rs",
        ),
        (
            "PerfStatusCatalog",
            "perf_status_labels",
            "i18n_perf_status_labels.rs",
        ),
        (
            "TitleBarActionsCatalog",
            "title_bar_actions_labels",
            "i18n_title_bar_actions_labels.rs",
        ),
        (
            "ProgressTelemetryCatalog",
            "progress_telemetry_labels",
            "i18n_progress_telemetry_labels.rs",
        ),
        (
            "TabActionsFlyoutCatalog",
            "tab_actions_flyout_labels",
            "i18n_tab_actions_flyout_labels.rs",
        ),
    ] {
        CatalogConfig::new(struct_name, locales_root.join(dir_name))
            .locale_type(LocaleType::Builtin)
            .generate_to_out_dir(out_file);
    }

    // Cow 覆写模式（含占位符，生成原始模板字段与强类型 fmt_<field> 方法）。
    for (struct_name, dir_name, out_file) in [
        (
            "PathPickerCatalog",
            "path_picker_labels",
            "i18n_path_picker_labels.rs",
        ),
        (
            "DragHudCatalog",
            "drag_hud_labels",
            "i18n_drag_hud_labels.rs",
        ),
        (
            "PanelStackCatalog",
            "panel_stack_labels",
            "i18n_panel_stack_labels.rs",
        ),
    ] {
        CatalogConfig::new(struct_name, locales_root.join(dir_name))
            .locale_type(LocaleType::Builtin)
            .cow_override(true)
            .generate_to_out_dir(out_file);
    }
}
