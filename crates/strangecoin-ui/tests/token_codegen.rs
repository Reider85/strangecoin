//! S4-ui-P04: deterministic snapshot of both generated token artifacts.

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest
        .parent()
        .and_then(Path::parent)
        .expect("crate lives in <root>/crates/<name>")
        .to_path_buf()
}

#[test]
fn generated_token_artifacts_are_stable() {
    let root = root();
    let rust = std::fs::read_to_string(root.join("crates/strangecoin-ui/src/tokens_generated.rs"))
        .expect("generated egui tokens");
    let css = std::fs::read_to_string(root.join("tools/web-kit/tokens.css"))
        .expect("generated web tokens");
    assert_eq!(
        strangecoin_ui::tokens_generated::SCHEMA_VERSION,
        2,
        "token schema version must match tokens.toml"
    );
    assert!(rust.contains("SEMANTIC_LIGHT"));
    assert!(rust.contains("SEMANTIC_DARK"));
    assert!(css.contains("--sc-font-mono:"));
    insta::assert_snapshot!(format!(
        "=== tokens_generated.rs ===\n{rust}\n=== tokens.css ===\n{css}"
    ));
}
