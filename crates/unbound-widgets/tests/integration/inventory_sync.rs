//! 校验 `docs/winui3-control-inventory.md` 与编译期元数据完全同步。

use std::path::PathBuf;

#[test]
fn winui3_control_inventory_doc_matches_generated_metadata() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let doc_path = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .join("docs/winui3-control-inventory.md");

    let existing = std::fs::read_to_string(&doc_path)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", doc_path.display()))
        .replace("\r\n", "\n");
    let generated = unbound_widgets::inventory::render_winui3_inventory_markdown();

    assert!(
        existing == generated,
        "{} is out of sync with WidgetCatalogId/ControlRoadmap; run `just gen-inventory`",
        doc_path.display()
    );
}
