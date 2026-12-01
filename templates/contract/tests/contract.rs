#[test]
fn template_scaffold_is_complete() {
    let root = env!("CARGO_MANIFEST_DIR");
    assert!(std::path::Path::new(root).join("contract.wat").exists());
    assert!(std::fs::read_to_string(std::path::Path::new(root).join("src/lib.rs"))
        .unwrap()
        .contains("ABI_JSON"));
}
