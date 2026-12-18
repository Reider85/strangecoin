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

/// ADR-0041: `--account` flavor (UserOperation / EntryPoint account).
const ACCOUNT_FILES: &[(&str, &str)] = &[
    (
        "Cargo.toml",
        include_str!("../../../templates/account/Cargo.toml"),
    ),
    (
        "rust-toolchain.toml",
        include_str!("../../../templates/account/rust-toolchain.toml"),
    ),
    (
        "src/lib.rs",
        include_str!("../../../templates/account/src/lib.rs"),
    ),
    (
        "contract.wat",
        include_str!("../../../templates/account/contract.wat"),
    ),
    (
        "tests/contract.rs",
        include_str!("../../../templates/account/tests/contract.rs"),
    ),
    (
        "README.md",
        include_str!("../../../templates/account/README.md"),
    ),
];

pub fn scaffold_account(name: &str, destination: &Path) -> Result<std::path::PathBuf, String> {
    scaffold_from(name, destination, ACCOUNT_FILES)
}

pub fn scaffold(name: &str, destination: &Path) -> Result<std::path::PathBuf, String> {
    scaffold_from(name, destination, FILES)
}

fn scaffold_from(
    name: &str,
    destination: &Path,
    files: &[(&str, &str)],
) -> Result<std::path::PathBuf, String> {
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
    for (relative, content) in files {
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
