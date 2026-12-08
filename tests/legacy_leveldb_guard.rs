//! S4-res-P04 — the LevelDB migration window is closed but the node's
//! fail-closed check on an unconverted legacy directory remains. The old
//! coverage lived in a `legacy-migrate`-gated test that seeded a real LevelDB;
//! this replacement needs only `std::fs`, so no dying dependency is required.

mod common;

use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};

use common::*;
use strangecoin::config::StorageConfig;
use strangecoin::consensus::CHAIN_ID_REGTEST;
use strangecoin::test_support::blockchain_db_path_for_port;
use strangecoin::BlockchainFacade;

fn panic_text(payload: Box<dyn Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else if let Some(message) = payload.downcast_ref::<&'static str>() {
        (*message).to_string()
    } else {
        String::new()
    }
}

#[test]
fn legacy_leveldb_directory_is_refused_with_v3_tooling_hint() {
    let port = random_port();
    let legacy = blockchain_db_path_for_port(port);
    let _ = std::fs::remove_dir_all(&legacy);
    std::fs::create_dir_all(&legacy).expect("seed the legacy port directory");

    let dir = TestDir::new("legacy_leveldb_guard");
    let rocks = dir.path().join("rocksdb");
    let attempt = catch_unwind(AssertUnwindSafe(|| {
        let _ = BlockchainFacade::new(
            port,
            CHAIN_ID_REGTEST,
            StorageConfig {
                path: rocks.clone(),
                ..Default::default()
            },
        );
    }));

    let message = panic_text(attempt.expect_err("an unconverted legacy directory must abort open"));
    assert!(
        message.contains("v3.0.x tooling"),
        "the error must point at v3 conversion tooling, got: {message}"
    );
    assert!(
        !message.contains("migrate-leveldb"),
        "the removed example must not be recommended, got: {message}"
    );
    assert!(
        !rocks.exists(),
        "fail-closed: RocksDB must not be opened over unconverted data"
    );
    assert!(
        legacy.exists(),
        "fail-closed: the legacy directory must be left untouched"
    );

    let _ = std::fs::remove_dir_all(&legacy);
}

#[test]
fn absent_legacy_directory_allows_a_fresh_open() {
    let port = random_port();
    let legacy = blockchain_db_path_for_port(port);
    let _ = std::fs::remove_dir_all(&legacy);

    let dir = TestDir::new("legacy_leveldb_absent");
    let rocks = dir.path().join("rocksdb");
    let facade = BlockchainFacade::new(
        port,
        CHAIN_ID_REGTEST,
        StorageConfig {
            path: rocks.clone(),
            ..Default::default()
        },
    );
    assert_eq!(facade.chain_len(), 1, "fresh open installs genesis");
    drop(facade);
    assert!(rocks.exists());
}
