//! BUG-S0-017 — legacy base64(pubkey) address migration on DB open.
//!
//! S4-res-P04: the LevelDB migration window is closed, so these fixtures are
//! written **directly into RocksDB** in the shape a v3 conversion produced
//! (flat JSON account values in `state`, a schema-v1 meta marker, and blocks
//! under BE height keys). The two open-path behaviours stay covered without
//! `rusty-leveldb`: the runtime `migrate_addresses_to_bech32` rewrite and the
//! one-shot v1 → v2 account-value upgrade (BF-S3-P02), both idempotent on
//! reopen.

mod common;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use common::TestDir;
use secp256k1::{PublicKey, Secp256k1, SecretKey};
use strangecoin::config::StorageConfig;
use strangecoin::storage::{
    block_by_height_key, encode_schema_version, meta_key, Cf, RocksDbEngine, StorageEngine,
    WriteBatchOp, META_SCHEMA_VERSION, META_TIP_HASH, META_TIP_HEIGHT,
};
use strangecoin::test_support::random_port;
use strangecoin::{address, consensus, AccountState, Block, BlockchainFacade, Transaction};

const MAGIC_ACCOUNT: &str = "initial_wallet_address";

fn legacy_address(sk: &SecretKey) -> String {
    let secp = Secp256k1::new();
    BASE64.encode(PublicKey::from_secret_key(&secp, sk).serialize())
}

fn expected_bech32(sk: &SecretKey) -> String {
    let secp = Secp256k1::new();
    address::encode_address(
        &PublicKey::from_secret_key(&secp, sk),
        consensus::CHAIN_ID_REGTEST,
    )
    .expect("bech32 encode")
}

fn keypair() -> (String, String) {
    let sk = SecretKey::new(&mut secp256k1::rand::rngs::OsRng);
    (legacy_address(&sk), expected_bech32(&sk))
}

/// Minimal block that deserializes. The hash must be the canonical one:
/// serialization excludes it and the per-block load re-derives it
/// (BUG-S1-007), so a fixture must be self-consistent for the tip check.
fn stub_block(index: u64, transactions: Vec<Transaction>) -> Block {
    let mut block = Block {
        scip_signals: 0,
        base_fee_per_gas: 0,
        index,
        timestamp: index,
        transactions,
        previous_hash: "0".repeat(64),
        hash: String::new(),
        nonce: 0,
        target: "ff".repeat(32),
        consensus_version: 1,
        state_root: [0u8; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
    };
    block.hash = hex::encode(strangecoin_core::serialize::block_hash(&block));
    block
}

/// Write the fixture in the post-conversion RocksDB shape: v1 JSON account
/// values plus the v1 schema marker so the open-path upgrade rewrites them.
fn seed_rocks(path: &std::path::Path, balances: &[(&str, u64)], chain: Option<&[Block]>) {
    let engine = RocksDbEngine::open(path).expect("fixture RocksDB open");
    let mut ops = Vec::new();
    for (address, balance) in balances {
        let account = AccountState::eoa(*balance, 0);
        ops.push(WriteBatchOp::Put {
            cf: Cf::State,
            key: address.as_bytes().to_vec(),
            value: serde_json::to_vec(&account).expect("legacy account JSON"),
        });
    }
    if let Some(chain) = chain {
        for block in chain {
            ops.push(WriteBatchOp::Put {
                cf: Cf::Blocks,
                key: block_by_height_key(block.index),
                value: strangecoin_core::serialize::serialize_block(block),
            });
        }
        let tip = chain.last().expect("non-empty fixture chain");
        ops.push(WriteBatchOp::Put {
            cf: Cf::Meta,
            key: meta_key(META_TIP_HEIGHT),
            value: tip.index.to_be_bytes().to_vec(),
        });
        ops.push(WriteBatchOp::Put {
            cf: Cf::Meta,
            key: meta_key(META_TIP_HASH),
            value: hex::decode(&tip.hash).expect("canonical tip hash"),
        });
    }
    ops.push(WriteBatchOp::Put {
        cf: Cf::Meta,
        key: meta_key(META_SCHEMA_VERSION),
        value: encode_schema_version(1).to_vec(),
    });
    engine.write_batch(ops).expect("fixture batch");
    engine.flush().expect("fixture flush");
}

fn open(path: &std::path::Path, port: u16) -> BlockchainFacade {
    BlockchainFacade::new(
        port,
        consensus::CHAIN_ID_REGTEST,
        StorageConfig {
            path: path.to_path_buf(),
            ..Default::default()
        },
    )
}

fn assert_no_legacy_keys(facade: &BlockchainFacade) {
    for key in facade.account_keys() {
        assert!(
            key == MAGIC_ACCOUNT || address::decode_address(&key).is_ok(),
            "account key {key} must be bech32 or a known magic string"
        );
    }
}

#[test]
fn legacy_base64_balances_migrate_to_bech32_on_open() {
    let dir = TestDir::new("address_migration_balances");
    let rocks = dir.path().join("rocks");
    let port = random_port();

    let (legacy_a, bech32_a) = keypair();
    let (legacy_b, bech32_b) = keypair();
    seed_rocks(
        &rocks,
        &[
            (&legacy_a, 10_000),
            (&legacy_b, 5_000),
            (MAGIC_ACCOUNT, 123),
        ],
        None,
    );

    let facade = open(&rocks, port);
    assert_no_legacy_keys(&facade);
    let keys = facade.account_keys();
    assert!(!keys.iter().any(|k| k == &legacy_a));
    assert!(!keys.iter().any(|k| k == &legacy_b));
    assert!(keys.iter().any(|k| k == &bech32_a));
    assert!(keys.iter().any(|k| k == &bech32_b));
    assert_eq!(facade.get_balance(&bech32_a), 10_000);
    assert_eq!(facade.get_balance(&bech32_b), 5_000);
    assert_eq!(facade.get_balance(MAGIC_ACCOUNT), 123);
    assert_eq!(facade.total_supply(), 15_123);
    drop(facade); // release the exclusive RocksDB lock before the raw probe

    // The one-shot v1 → v2 rewrite ran in the same open (BF-S3-P02).
    let engine = RocksDbEngine::open(&rocks).expect("reopen raw engine");
    let version = engine
        .get(Cf::Meta, &meta_key(META_SCHEMA_VERSION))
        .expect("schema version read")
        .expect("schema version present");
    assert_eq!(
        version,
        encode_schema_version(strangecoin::storage::SCHEMA_VERSION),
        "open must flip the schema version to 2"
    );
    for (key, value) in engine
        .iterate_prefix(Cf::State, b"")
        .expect("state iteration")
    {
        assert_ne!(
            value.first(),
            Some(&b'{'),
            "account {} must be canonical binary after the rewrite",
            String::from_utf8_lossy(&key)
        );
    }
    drop(engine);

    // Reopen: idempotent — no second rewrite, balances stay put.
    let reopened = open(&rocks, port);
    assert_no_legacy_keys(&reopened);
    assert_eq!(reopened.account_keys().len(), keys.len());
    assert_eq!(reopened.get_balance(&bech32_a), 10_000);
    assert_eq!(reopened.get_balance(&bech32_b), 5_000);
    assert_eq!(reopened.total_supply(), 15_123);
}

#[test]
fn legacy_base64_addresses_in_chain_reset_and_migrate() {
    let dir = TestDir::new("address_migration_chain");
    let rocks = dir.path().join("rocks");
    let port = random_port();

    let (legacy_a, bech32_a) = keypair();
    let (legacy_b, bech32_b) = keypair();

    let genesis = stub_block(
        0,
        vec![Transaction::coinbase(
            "genesis",
            "regtest_initial_holder",
            0,
            consensus::CHAIN_ID_REGTEST,
        )],
    );
    let legacy_block = stub_block(
        1,
        vec![Transaction::transfer(
            &legacy_a,
            &legacy_b,
            100,
            1,
            consensus::CHAIN_ID_REGTEST,
        )],
    );
    seed_rocks(
        &rocks,
        &[(&legacy_a, 10_000), (&legacy_b, 5_000)],
        Some(&[genesis, legacy_block]),
    );

    let facade = open(&rocks, port);
    assert_no_legacy_keys(&facade);
    assert_eq!(facade.get_balance(&bech32_a), 10_000);
    assert_eq!(facade.get_balance(&bech32_b), 5_000);
    assert_eq!(facade.total_supply(), 15_000);

    assert_eq!(
        facade.chain_snapshot().len(),
        1,
        "legacy chain must be reset to fresh genesis"
    );
    for block in facade.chain_snapshot() {
        for tx in &block.transactions {
            for field in [tx.sender(), tx.receiver().unwrap_or("")] {
                assert!(
                    matches!(
                        field,
                        "genesis"
                            | "coinbase"
                            | "initial_wallet_address"
                            | "regtest_initial_holder"
                            | "recipient"
                    ) || address::decode_address(field).is_ok(),
                    "no base64 pubkey may remain in chain fields, got {field}"
                );
            }
        }
    }
    drop(facade);

    let reopened = open(&rocks, port);
    assert_eq!(reopened.chain_len(), 1, "reopen must not reset again");
    assert_eq!(reopened.get_balance(&bech32_a), 10_000);
    assert_eq!(reopened.get_balance(&bech32_b), 5_000);
    assert_eq!(reopened.total_supply(), 15_000);
    assert_no_legacy_keys(&reopened);
}
