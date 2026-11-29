//! BF-S3-P04: witness pre-state reconstruction cascade.
//!
//! Three paths must produce byte-identical canonical witness bytes for the
//! same height (fresh / windowed `state_history` rollback / replay), while
//! the fresh path must not re-execute the chain (deterministic work stats,
//! not wall-clock timing). A deep height outside the retention window falls
//! back to replay; archival mode keeps the windowed path.

mod common;

use common::*;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use strangecoin::storage::{Cf, KvPair, PruningConfig, StorageEngine, StorageError, WriteBatchOp};
use strangecoin::{BlockchainFacade, Transaction, WitnessBuildMode};
use strangecoin_core::serialize_state_witness;

const BLOCKS: usize = 300;
const RETENTION: u64 = 100;

/// In-memory engine (same shape as `tests/per_block_writes.rs`) — keeps the
/// 300-block fixture fast and makes prefix order deterministic.
struct MemoryEngine(Mutex<[BTreeMap<Vec<u8>, Vec<u8>>; 7]>);

impl MemoryEngine {
    fn new() -> Self {
        Self(Mutex::new(std::array::from_fn(|_| BTreeMap::new())))
    }
}

impl StorageEngine for MemoryEngine {
    fn get(&self, cf: Cf, key: &[u8]) -> Result<Option<Vec<u8>>, StorageError> {
        Ok(self.0.lock().expect("engine lock")[cf.ordinal()]
            .get(key)
            .cloned())
    }

    fn write_batch(&self, ops: Vec<WriteBatchOp>) -> Result<(), StorageError> {
        let mut cfs = self.0.lock().expect("engine lock");
        for op in ops {
            match op {
                WriteBatchOp::Put { cf, key, value } => {
                    cfs[cf.ordinal()].insert(key, value);
                }
                WriteBatchOp::Delete { cf, key } => {
                    cfs[cf.ordinal()].remove(&key);
                }
            }
        }
        Ok(())
    }

    fn iterate_prefix(&self, cf: Cf, prefix: &[u8]) -> Result<Vec<KvPair>, StorageError> {
        let cfs = self.0.lock().expect("engine lock");
        Ok(cfs[cf.ordinal()]
            .range(prefix.to_vec()..)
            .take_while(|(key, _)| key.starts_with(prefix))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect())
    }

    fn flush(&self) -> Result<(), StorageError> {
        Ok(())
    }
}

struct Fixture {
    _dir: TestDir,
    bc: BlockchainFacade,
    alice: String,
}

/// Genesis + grant + `BLOCKS` transfer blocks, each persisted so every
/// height has a `state_history` pre-apply snapshot. Sweeps are disabled:
/// the fixture deliberately keeps the full window.
fn fixture() -> Fixture {
    let dir = TestDir::new("witness_paths");
    let engine = Arc::new(MemoryEngine::new());
    let bc = create_test_blockchain_with_engine(dir.path(), engine);
    bc.set_pruning(PruningConfig {
        enabled: true,
        retention_blocks: RETENTION,
        sweep_every_blocks: 0,
        archival: false,
    });

    let (wallet, wallet_sk) = generate_keypair();
    assert!(bc
        .grant_initial_balance_to_first_wallet(&wallet)
        .expect("grant must be enabled"));
    bc.save_state();

    let (alice, _) = generate_keypair();
    for _ in 0..BLOCKS {
        let nonce = bc.get_nonce(&wallet);
        let mut tx = Transaction::transfer(&wallet, &alice, 1, nonce, bc.chain_id());
        sign_transaction(&mut tx, &wallet_sk);
        craft_block_with(&bc, vec![tx]);
        // `craft_block_with` commits in memory only — `state_history` rows
        // land in the CF on `save_state` (S3-P07 write path).
        bc.save_state();
    }
    assert_eq!(bc.chain_len(), BLOCKS + 2);
    Fixture {
        _dir: dir,
        bc,
        alice,
    }
}

fn witness_bytes(f: &Fixture, height: u64, mode: WitnessBuildMode) -> Vec<u8> {
    let (witness, _) =
        f.bc.build_witness_for_block_with_mode(height, mode)
            .expect("witness must build");
    serialize_state_witness(&witness)
}

#[test]
fn fresh_windowed_and_replay_witnesses_are_byte_identical() {
    let f = fixture();
    let tip = (f.bc.chain_len() - 1) as u64;
    let chain = f.bc.chain_snapshot();
    assert!(chain[(tip - 1) as usize]
        .transactions
        .iter()
        .any(|tx| !tx.is_coinbase()));
    assert!(f.bc.has_account(&f.alice), "fixture: receiver exists");

    // All three paths for the SAME height (the tip) — canonical codec makes
    // byte equality a meaningful determinism assertion.
    let (fresh, fresh_stats) =
        f.bc.build_witness_for_block_with_mode(tip, WitnessBuildMode::Fresh)
            .expect("fresh witness");
    let (windowed, windowed_stats) =
        f.bc.build_witness_for_block_with_mode(tip, WitnessBuildMode::Windowed)
            .expect("windowed witness");
    let (replay, replay_stats) =
        f.bc.build_witness_for_block_with_mode(tip, WitnessBuildMode::Replay)
            .expect("replay witness");
    assert_eq!(fresh, windowed);
    assert_eq!(fresh, replay);
    assert_eq!(
        serialize_state_witness(&fresh),
        serialize_state_witness(&replay),
        "all paths must encode to the same bytes"
    );

    // Micro-assert: the state_history paths never re-execute blocks.
    assert_eq!(fresh_stats.replayed_blocks, 0);
    assert_eq!(windowed_stats.replayed_blocks, 0);
    assert_eq!(fresh_stats.history_heights, 1);
    assert!(fresh_stats.history_rows > 0);
    assert_eq!(replay_stats.replayed_blocks, tip as usize);
    assert_eq!(replay_stats.history_heights, 0);

    // Inside the window at an older height: windowed unwinds exactly
    // `tip - height + 1` heights and still matches the replay reference.
    let older = tip - 30;
    let (windowed_old, old_stats) =
        f.bc.build_witness_for_block_with_mode(older, WitnessBuildMode::Windowed)
            .expect("older windowed witness");
    let (replay_old, _) =
        f.bc.build_witness_for_block_with_mode(older, WitnessBuildMode::Replay)
            .expect("older replay witness");
    assert_eq!(windowed_old, replay_old);
    assert_eq!(old_stats.replayed_blocks, 0);
    assert_eq!(old_stats.history_heights, 31);
}

#[test]
fn deep_history_uses_replay_fallback_and_archival_uses_history() {
    let f = fixture();
    let tip = (f.bc.chain_len() - 1) as u64;
    let deep = tip - RETENTION - 2;
    assert!(deep <= tip - RETENTION, "fixture: height outside window");

    // Full node: outside the retention window the automatic cascade falls
    // back to replay (strict boundary — cutoff rows are already pruned).
    let (auto, auto_stats) =
        f.bc.build_witness_for_block_with_mode(deep, WitnessBuildMode::Auto)
            .expect("deep witness");
    let replay = witness_bytes(&f, deep, WitnessBuildMode::Replay);
    assert_eq!(serialize_state_witness(&auto), replay);
    assert_eq!(auto_stats.replayed_blocks, deep as usize);

    // Archival node keeps all rows: the same deep height takes the windowed
    // path and produces the same witness without re-executing the chain.
    f.bc.set_pruning(PruningConfig {
        archival: true,
        ..f.bc.pruning()
    });
    let (archival, archival_stats) =
        f.bc.build_witness_for_block_with_mode(deep, WitnessBuildMode::Auto)
            .expect("archival deep witness");
    assert_eq!(serialize_state_witness(&archival), replay);
    assert_eq!(archival_stats.replayed_blocks, 0);
    assert_eq!(archival_stats.history_heights, (tip - deep + 1) as usize);

    // Sanity: the reconstructed witness actually verifies against the
    // parent root through the existing light-client API.
    f.bc.verify_incoming_block_with_witness(&f.bc.chain_snapshot()[deep as usize], &archival)
        .expect("archival witness must verify against parent root");
}
