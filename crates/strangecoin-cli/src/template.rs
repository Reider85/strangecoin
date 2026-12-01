use std::fs;
use std::path::Path;

const FILES: &[(&str, &str)] = &[
    (
        "Cargo.toml",
        include_str!("../../../templates/contract/Cargo.toml"),
    ),
    (
        "rust-toolchain.toml",
        include_str!("../../../templates/contract/rust-toolchain.toml"),
    ),
    (
        "src/lib.rs",
        include_str!("../../../templates/contract/src/lib.rs"),
    ),
    (
        "contract.wat",
        include_str!("../../../templates/contract/contract.wat"),
    ),
    (
        "tests/contract.rs",
        include_str!("../../../templates/contract/tests/contract.rs"),
    ),
    (
        "README.md",
        include_str!("../../../templates/contract/README.md"),
    ),
];

pub fn scaffold(name: &str, destination: &Path) -> Result<std::path::PathBuf, String> {
    if name.is_empty()
        || !name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    {
        return Err(format!(
            "invalid contract name `{name}`: use ascii letters, digits or _"
        ));
    }
    let root = destination.join(name);
    for (relative, content) in FILES {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("cannot create {}: {err}", parent.display()))?;
        }
        fs::write(&path, content.replace("{{name}}", name))
            .map_err(|err| format!("cannot write {}: {err}", path.display()))?;
    }
    Ok(root)
}
