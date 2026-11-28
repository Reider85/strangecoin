//! BF-S3-P02: an existing schema-v1 database (flat-JSON account values)
//! must be rewritten on open to canonical binary values, atomically with
//! the `meta.schema_version` flip to 2, and stay idempotent on reopens.

mod common;

use common::*;
use strangecoin::storage::{
    decode_schema_version, meta_key, state_history_key, Cf, RocksDbEngine, StorageEngine,
    WriteBatchOp, META_SCHEMA_VERSION, SCHEMA_VERSION,
};
use strangecoin_core::{decode_account, encode_account, Account};

#[test]
fn v1_json_account_values_are_rewritten_on_open() {
    let dir = TestDir::new("account_codec_v1_upgrade");
    let expected: Vec<(String, Account)>;
    {
        let bc = create_test_blockchain(dir.path());
        let (wallet, wallet_sk) = generate_keypair();
        bc.grant_initial_balance_to_first_wallet(&wallet)
            .expect("grant must be enabled in tests");
        let (alice, _) = generate_keypair();
        create_and_mine_tx(&bc, &wallet, &alice, 7, &wallet_sk); // persist accounts
        expected = bc
            .storage_engine()
            .iterate_prefix(Cf::State, b"")
            .expect("state iterate")
            .into_iter()
            .map(|(key, value)| {
                (
                    String::from_utf8(key).expect("utf-8 address"),
                    decode_account(&value).expect("binary account"),
                )
            })
            .collect();
        assert!(!expected.is_empty(), "grant must seed an account");
    }

    // Downgrade the database to the historical flat-JSON value format.
    {
        let engine = RocksDbEngine::open(dir.path()).expect("raw open");
        let mut ops: Vec<WriteBatchOp> = expected
            .iter()
            .map(|(address, account)| WriteBatchOp::Put {
                cf: Cf::State,
                key: address.as_bytes().to_vec(),
                value: serde_json::to_vec(account).expect("legacy json"),
            })
            .collect();
        ops.push(WriteBatchOp::Put {
            cf: Cf::Meta,
            key: meta_key(META_SCHEMA_VERSION),
            value: 1u32.to_be_bytes().to_vec(),
        });
        // state_history also holds account values (S3-P07).
        ops.push(WriteBatchOp::Put {
            cf: Cf::StateHistory,
            key: state_history_key(0, &expected[0].0),
            value: serde_json::to_vec(&expected[0].1).expect("legacy json"),
        });
        engine.write_batch(ops).expect("downgrade batch");
        engine.flush().expect("flush");
    }

    {
        let bc = create_test_blockchain(dir.path());
        let engine = bc.storage_engine();
        let version = engine
            .get(Cf::Meta, &meta_key(META_SCHEMA_VERSION))
            .expect("meta read")
            .expect("schema version");
        assert_eq!(decode_schema_version(&version), Some(SCHEMA_VERSION));

        for (address, account) in &expected {
            let raw = engine
                .get(Cf::State, address.as_bytes())
                .expect("state read")
                .expect("account present");
            assert_eq!(raw, encode_account(account), "binary value for {address}");
            assert_eq!(decode_account(&raw).expect("binary account"), *account);
        }
        let history = engine
            .get(Cf::StateHistory, &state_history_key(0, &expected[0].0))
            .expect("history read")
            .expect("history account");
        assert_eq!(history, encode_account(&expected[0].1));
    }

    // Reopen: the rewrite is a no-op and the version stays 2.
    {
        let bc = create_test_blockchain(dir.path());
        let version = bc
            .storage_engine()
            .get(Cf::Meta, &meta_key(META_SCHEMA_VERSION))
            .expect("meta read")
            .expect("schema version");
        assert_eq!(decode_schema_version(&version), Some(SCHEMA_VERSION));
    }
}
