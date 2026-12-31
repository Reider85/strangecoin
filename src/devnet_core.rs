//! S4-core-P04: reusable local-devnet core (anvil analogue).
//!
//! Everything here is deterministic: the 10 pre-funded accounts come from a
//! hard-coded **DEVNET ONLY** mnemonic (regtest `chain_id = 3` only), and every
//! block is crafted with an injected `timestamp = height × fixed_delta`
//! instead of the wall clock. No P2P, no real PoW, no `OsRng` on this path.
//!
//! The SDK's `strangecoin_sdk::devnet_core` wrapper reuses these primitives
//! for `cargo strangecoin test` and the agent devnet (AI-P05).

use crate::error::StrangecoinError;
use crate::events::NodeEvent;
use crate::{Block, BlockchainFacade};

use strangecoin_core::consensus::CHAIN_ID_REGTEST;
use strangecoin_core::types::Transaction;
use strangecoin_wallet::{derive_secret_key, encode_address, DerivationPath, Language, Mnemonic};
use tracing::info;

/// AI-P08: the real EscrowVault WAT source has one home (the vm-wasm
/// example); the devnet deploy flag and the e2e suites include the same
/// module. No wasm32 toolchain is involved.
#[cfg(feature = "vm-wasm")]
#[allow(dead_code)]
#[path = "../crates/strangecoin-vm-wasm/examples/escrow_vault.rs"]
mod escrow_vault;

/// Regtest is the only chain a devnet may run on (invariant #10 + DEV-key
/// isolation KГ of S4-core-P04).
pub const DEVNET_CHAIN_ID: u32 = CHAIN_ID_REGTEST;
/// Standard deterministic test mnemonic — **DEVNET ONLY**, never for funds.
pub const DEVNET_ONLY_MNEMONIC: &str =
    "test test test test test test test test test test test junk";
/// Number of pre-funded accounts required by the S4-core-P04 KГ.
pub const DEVNET_PREFUND_ACCOUNTS: usize = 10;
/// Balance of each pre-funded account (raw units; genesis holds exactly 10×).
pub const DEVNET_PREFUND_AMOUNT: u64 = 1000;
/// Time-travel policy: block timestamp = height × delta seconds.
pub const DEVNET_TIMESTAMP_DELTA_SECS: u64 = 1;
/// Upper bound for one `sc_devnetMine` call (fail-closed DoS guard).
pub const DEVNET_MINE_MAX_BLOCKS: u64 = 10_000;

fn dev_mnemonic() -> Result<Mnemonic, StrangecoinError> {
    Mnemonic::from_phrase(DEVNET_ONLY_MNEMONIC, Language::English)
        .map_err(|err| StrangecoinError::ConfigError(format!("invalid DEV mnemonic: {err}")))
}

/// Secret key for DEV account `index` at `m/44'/1234'/{index}'/0/0`.
pub fn dev_account_secret(index: u32) -> Result<secp256k1::SecretKey, StrangecoinError> {
    let seed = dev_mnemonic()?.to_seed("");
    let path = DerivationPath::bip44(index, 0, 0)
        .map_err(|err| StrangecoinError::ConfigError(format!("invalid DEV path: {err}")))?;
    derive_secret_key(&seed, &path)
        .map_err(|err| StrangecoinError::ConfigError(format!("DEV derivation failed: {err}")))
}

/// Bech32 address (`rsc1…`) for DEV account `index`.
pub fn dev_account_address(index: u32) -> Result<String, StrangecoinError> {
    let secret = dev_account_secret(index)?;
    encode_address(&secret, DEVNET_CHAIN_ID)
        .map_err(|err| StrangecoinError::ConfigError(format!("DEV address failed: {err}")))
}

/// The 10 deterministic pre-funded addresses, in derivation order.
pub fn dev_account_addresses() -> Result<Vec<String>, StrangecoinError> {
    (0..DEVNET_PREFUND_ACCOUNTS as u32)
        .map(dev_account_address)
        .collect()
}

/// `timestamp = height × fixed_delta` — the documented regtest policy.
pub fn devnet_timestamp(height: u64) -> u64 {
    height.saturating_mul(DEVNET_TIMESTAMP_DELTA_SECS)
}

/// Fund the 10 DEV accounts on a fresh regtest chain, then persist.
pub fn prefund_devnet(facade: &BlockchainFacade) -> Result<(), StrangecoinError> {
    if facade.chain_id() != DEVNET_CHAIN_ID {
        return Err(StrangecoinError::ConfigError(
            "devnet pre-funding is regtest-only (chain_id 3)".into(),
        ));
    }
    facade.devnet_prefund(
        &dev_account_addresses()?,
        DEVNET_PREFUND_AMOUNT,
        devnet_timestamp(1),
    )?;
    facade.save_state();
    Ok(())
}

/// AI-P08: deploy the real `EscrowVault` on a fresh devnet with a crafted
/// block (`0`-based pre-state nonce — the mempool/`collect_block_codes`
/// off-by-one makes a 1-based `Create` miskey the code registry). The
/// deterministic DEV account 0 is the deployer; the derived address is
/// returned for `[acp] escrow_contract`. No genesis hash changes (FBP in
/// ADR-0030 Amendment A: the literal "genesis-option" is a start flag).
#[cfg(feature = "vm-wasm")]
pub fn deploy_escrow_vault(facade: &BlockchainFacade) -> Result<String, StrangecoinError> {
    use strangecoin_core::address::derive_contract_address;

    if facade.chain_id() != DEVNET_CHAIN_ID {
        return Err(StrangecoinError::ConfigError(
            "EscrowVault devnet deployment is regtest-only (chain_id 3)".into(),
        ));
    }
    let deployer = dev_account_address(0)?;
    let secret = dev_account_secret(0)?;
    let pre_nonce = facade.get_nonce(&deployer);
    let mut create = Transaction::create(
        &deployer,
        escrow_vault::escrow_vault_wat().into_bytes(),
        Vec::new(),
        0,
        pre_nonce,
        DEVNET_CHAIN_ID,
    );
    crate::test_support::sign_transaction(&mut create, &secret);
    crate::test_support::craft_block_with(facade, vec![create]);
    let vault = derive_contract_address(&deployer, pre_nonce, DEVNET_CHAIN_ID)
        .map_err(|err| StrangecoinError::ConfigError(format!("vault address: {err}")))?;
    if !facade
        .get_account(&vault)
        .is_some_and(|account| account.is_contract())
    {
        return Err(StrangecoinError::ConfigError(
            "EscrowVault code missing after deployment".into(),
        ));
    }
    facade.save_state();
    Ok(vault)
}

/// Bootstrap a devnet from an S3-P13 snapshot file (ADR-0026).
///
/// Honest naming: this is a *local* fork from a **regtest** snapshot — there
/// is no mainnet/testnet fork. `import` requires a fresh DB, verifies the
/// whole-file checksum, network id, state-root commitment and tip linkage,
/// then writes one atomic batch. Only after that is the facade allowed to
/// open the directory.
pub fn fork_from_snapshot(
    snapshot: &std::path::Path,
    data_dir: &std::path::Path,
) -> Result<crate::storage::SnapshotHeader, StrangecoinError> {
    if data_dir.exists() {
        let mut entries = std::fs::read_dir(data_dir)?;
        if entries.next().is_some() {
            return Err(StrangecoinError::ConfigError(format!(
                "fork requires a fresh data directory: {} is not empty",
                data_dir.display()
            )));
        }
    }
    std::fs::create_dir_all(data_dir)?;
    let (header, _) =
        crate::storage::verify_snapshot_file(snapshot, DEVNET_CHAIN_ID).map_err(|err| {
            StrangecoinError::ConfigError(format!(
                "snapshot commitment verification failed (regtest snapshot required): {err}"
            ))
        })?;
    let engine = crate::storage::RocksDbEngine::open(data_dir)?;
    let imported = crate::storage::import_snapshot(&engine, snapshot, DEVNET_CHAIN_ID)
        .map_err(|err| StrangecoinError::ConfigError(format!("snapshot import failed: {err}")))?;
    // BF-S5-013: same chain-id marker as `devnet start`, so the standalone
    // `sc devnet scip activate` override recognizes a forked regtest DB too.
    use crate::storage::StorageEngine;
    engine.put(
        crate::storage::Cf::Meta,
        &crate::storage::meta_key(crate::storage::META_CHAIN_ID),
        &crate::storage::codec::encode_u32(DEVNET_CHAIN_ID),
    )?;
    drop(engine);
    info!(height = imported.height, state_root = ?imported.state_root, "devnet forked from snapshot");
    Ok(header)
}

/// Instantly craft `blocks` empty blocks at injected heights/timestamps,
/// publish one `BlockApplied` event per block and persist once at the end.
/// Returns the new blocks in height order.
pub fn mine_instant(
    facade: &BlockchainFacade,
    blocks: u64,
) -> Result<Vec<Block>, StrangecoinError> {
    if blocks == 0 || blocks > DEVNET_MINE_MAX_BLOCKS {
        return Err(StrangecoinError::ConfigError(format!(
            "devnet mine count must be in 1..={DEVNET_MINE_MAX_BLOCKS}"
        )));
    }
    if !facade.devnet_enabled() {
        return Err(StrangecoinError::ConfigError(
            "instant mining requires devnet mode (chain_id 3 + devnet_enabled)".into(),
        ));
    }
    let mut mined = Vec::with_capacity(blocks as usize);
    for _ in 0..blocks {
        let height = facade.tip().map(|block| block.index + 1).unwrap_or(1);
        // S5-core-P04: devnet instant mining is the encrypted-mempool e2e
        // path — sealed carriers and released reveals ride the crafted block
        // (empty when the feature is off / pool is empty).
        let encrypted_txs = facade.encrypted_block_transactions(height);
        crate::test_support::craft_block_at(facade, encrypted_txs, devnet_timestamp(height));
        let block = facade
            .tip()
            .ok_or_else(|| StrangecoinError::InvalidBlock("crafted block has no tip".into()))?;
        facade.event_bus().publish(NodeEvent::BlockApplied {
            height: block.index,
            hash: block.hash.clone(),
        });
        mined.push(block);
    }
    facade.save_state();
    info!(count = mined.len(), tip = ?facade.tip().map(|b| b.index), "devnet instant mining complete");
    Ok(mined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_accounts_are_deterministic_distinct_and_regtest_scoped() {
        let first = dev_account_addresses().unwrap();
        let second = dev_account_addresses().unwrap();
        assert_eq!(first, second);
        assert_eq!(first.len(), DEVNET_PREFUND_ACCOUNTS);
        let unique: std::collections::BTreeSet<_> = first.iter().collect();
        assert_eq!(unique.len(), DEVNET_PREFUND_ACCOUNTS);
        assert!(first.iter().all(|address| address.starts_with("rsc1")));
    }

    #[test]
    fn timestamp_policy_is_height_based() {
        assert_eq!(devnet_timestamp(0), 0);
        assert_eq!(devnet_timestamp(1), 1);
        assert_eq!(devnet_timestamp(100), 100);
    }
}
