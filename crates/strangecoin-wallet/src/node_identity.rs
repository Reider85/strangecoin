//! Long-term Ed25519 node identity (S4-res-P04, from `src/wallet.rs`).
//!
//! Internal node-to-node auth only (S2-P09, ARCHITECT §3.8), never an EOA key:
//! transaction signing stays secp256k1 (ADR-0001) and the two key kinds live in
//! segregated keystore directories. The module is gated by the `node-identity`
//! feature so HD/EOA-only consumers (SDK, CLI) do not pull in `strangecoin-net`.

use std::fs;
use std::path::{Path, PathBuf};
use tracing::info;

use crate::error::{Result, WalletError};

pub use strangecoin_net::noise::NodeKeypair;

fn identity_err(message: impl Into<String>) -> WalletError {
    WalletError::Keystore(message.into())
}

/// Where the node identity file lives: `<data_dir>/keystore/node/node_key.json`.
pub fn node_key_path(data_dir: &Path) -> PathBuf {
    data_dir.join("keystore").join("node").join("node_key.json")
}

/// Load the node's long-term Ed25519 identity, creating it on first start.
///
/// Unlike the wallet keystore this file is *not* password-gated: the node must
/// restore its P2P identity unattended at startup. It stays inside the keystore
/// tree (secrets policy — never `config.toml`) and inherits the data directory's
/// ACLs (0600 set explicitly on unix).
///
/// `OsRng` here is the one spot the Stage 2 determinism checklist (#2) allows
/// it: one-time keypair generation during node setup, offline, before any
/// network activity. Everything derived afterwards — Noise ephemeral keys in
/// particular — is deterministic from this seed (checklist #3, S2-P09).
pub fn load_or_create_node_keypair(data_dir: &Path) -> Result<NodeKeypair> {
    use secp256k1::rand::{rngs::OsRng, RngCore};

    let path = node_key_path(data_dir);
    let seed: [u8; 32] = if path.exists() {
        let raw = fs::read_to_string(&path)
            .map_err(|e| identity_err(format!("Error reading node key: {e}")))?;
        let value: serde_json::Value = serde_json::from_str(&raw)
            .map_err(|e| identity_err(format!("Error parsing node key: {e}")))?;
        let hex_seed = value
            .get("seed")
            .and_then(|v| v.as_str())
            .ok_or_else(|| identity_err("node key file is missing `seed`"))?;
        let bytes = hex::decode(hex_seed)
            .map_err(|e| identity_err(format!("Error decoding node key: {e}")))?;
        <[u8; 32]>::try_from(bytes.as_slice())
            .map_err(|_| identity_err("node key seed must be exactly 32 bytes"))?
    } else {
        let mut seed = [0u8; 32];
        OsRng.fill_bytes(&mut seed);
        let dir = path
            .parent()
            .expect("node key path always has a parent directory");
        fs::create_dir_all(dir)
            .map_err(|e| identity_err(format!("Failed to create node keystore dir: {e}")))?;
        let file = serde_json::json!({ "version": "1.0", "seed": hex::encode(seed) });
        let json = serde_json::to_string_pretty(&file)
            .map_err(|e| identity_err(format!("Node key serialization: {e}")))?;
        fs::write(&path, json).map_err(|e| identity_err(format!("Error writing node key: {e}")))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
        info!(
            path = %path.display(),
            "Node Ed25519 identity created (keystore/node)"
        );
        seed
    };

    NodeKeypair::from_keystore(&seed)
        .map_err(|e| identity_err(format!("Node keypair build failed: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_keypair_keystore_roundtrip() {
        let dir = tempfile::tempdir().expect("tempdir");

        let first =
            load_or_create_node_keypair(dir.path()).expect("first load creates the identity");
        assert!(
            node_key_path(dir.path()).exists(),
            "identity persisted under keystore/node/"
        );

        let second =
            load_or_create_node_keypair(dir.path()).expect("second load reads the identity");
        assert_eq!(
            first.node_id(),
            second.node_id(),
            "reload must reproduce the same node_id"
        );
    }
}
