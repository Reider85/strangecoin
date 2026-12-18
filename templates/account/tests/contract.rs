#[test]
fn account_scaffold_is_complete() {
    assert!(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/contract.wat")).exists());
    let lib = include_str!("../src/lib.rs");
    assert!(lib.contains("ABI_JSON"));
    assert!(lib.contains("validateUserOp"));
}
