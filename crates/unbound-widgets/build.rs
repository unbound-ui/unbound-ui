use std::fs;
use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/lib.rs");
    println!("cargo:rerun-if-changed=src/catalog.rs");

    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let src_dir = Path::new(&manifest_dir).join("src");

    let lib_rs = fs::read_to_string(src_dir.join("lib.rs")).expect("failed to read src/lib.rs");
    let catalog_rs =
        fs::read_to_string(src_dir.join("catalog.rs")).expect("failed to read src/catalog.rs");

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
        "tab_reorder_motion",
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

    let catalog_macro_start = lib_rs
        .find("define_widget_catalog!")
        .expect("define_widget_catalog! not found");
    let catalog_macro_body = lib_rs
        .get(catalog_macro_start..)
        .expect("define_widget_catalog! boundary");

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

        if ALLOWED_BARE_MODS.contains(&mod_name) || mod_name.ends_with("_tests") {
            continue;
        }

        if !catalog_macro_body.contains(mod_name) {
            panic!(
                "Compile error: module `{mod_name}` in `src/{file_name}` is not declared in `define_widget_catalog!` in src/lib.rs"
            );
        }

        let expected_pub_use = format!("pub use {}::", mod_name);
        if !lib_rs.contains(&expected_pub_use) {
            panic!(
                "Compile error: module `{mod_name}` in `src/{file_name}` is missing top-level re-export in src/lib.rs (expected `{expected_pub_use}`)"
            );
        }

        const DEPRECATED_CATALOG_EXEMPT_MODS: &[&str] = &["popup"];
        if DEPRECATED_CATALOG_EXEMPT_MODS.contains(&mod_name) {
            continue;
        }

        let content = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));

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

    generate_i18n_catalogs(Path::new(&manifest_dir));
}

fn generate_i18n_catalogs(manifest_dir: &Path) {
    use unbound_i18n_codegen::{CatalogConfig, LocaleType};

    let locales_root = manifest_dir.join("locales");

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
