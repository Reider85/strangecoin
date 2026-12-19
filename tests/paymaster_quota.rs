//! S5-core-P06: node-side paymaster quota + config floor tests (ADR-0032).
//!
//! Every height is injected — no wall clock, no RNG. Counters are 8-byte BE
//! values in `Cf::Meta` under `paymaster/quota/<agent>/<window>`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use strangecoin::config::{Config, PaymasterConfig};
use strangecoin::storage::paymaster_quota::PaymasterQuota;
use strangecoin_core::aa::{quota_window, PAYMASTER_DEPOSIT_FLOOR};
use strangecoin_storage::{Cf, KvPair, StorageEngine, StorageError, WriteBatchOp};

/// Minimal in-memory `Cf::Meta` engine. Only Meta get/put/scan are exercised
/// by the quota store; the full engine matrix lives in `strangecoin-storage`.
#[derive(Default)]
struct MetaEngine(Arc<Mutex<BTreeMap<Vec<u8>, Vec<u8>>>>);

impl StorageEngine for MetaEngine {
    fn get(&self, cf: Cf, key: &[u8]) -> Result<Option<Vec<u8>>, StorageError> {
        if cf != Cf::Meta {
            return Ok(None);
        }
        Ok(self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(key)
            .cloned())
    }

    fn write_batch(&self, ops: Vec<WriteBatchOp>) -> Result<(), StorageError> {
        let mut map = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for op in ops {
            match op {
                WriteBatchOp::Put {
                    cf: Cf::Meta,
                    key,
                    value,
                } => {
                    map.insert(key, value);
                }
                WriteBatchOp::Delete { cf: Cf::Meta, key } => {
                    map.remove(&key);
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn iterate_prefix(&self, cf: Cf, prefix: &[u8]) -> Result<Vec<KvPair>, StorageError> {
        if cf != Cf::Meta {
            return Ok(Vec::new());
        }
        Ok(self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .filter(|(key, _)| key.starts_with(prefix))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect())
    }

    fn flush(&self) -> Result<(), StorageError> {
        Ok(())
    }
}

fn quota(engine: &Arc<MetaEngine>) -> PaymasterQuota {
    let boxed: Arc<dyn StorageEngine> = engine.clone();
    PaymasterQuota::new(boxed)
}

#[test]
fn quota_exhaustion_resets_on_next_height_window() {
    let engine = Arc::new(MetaEngine::default());
    let quota = quota(&engine);

    for expected in 1..=3u64 {
        assert_eq!(
            quota.try_consume("sc1agent", 100, 2016, 3).unwrap(),
            expected
        );
    }
    let err = quota
        .try_consume("sc1agent", 100, 2016, 3)
        .expect_err("third slot exhausted the window");
    assert!(err.contains("quota exhausted"), "{err}");

    // Same height, different agent: independent counters.
    assert_eq!(quota.try_consume("sc1other", 100, 2016, 3).unwrap(), 1);

    // A new window (height 2016 / 2016 = 1) resets the same agent.
    assert_eq!(quota_window(2016, 2016), 1);
    assert_eq!(quota.try_consume("sc1agent", 2016, 2016, 3).unwrap(), 1);
    assert_eq!(quota.used("sc1agent", 100, 2016).unwrap(), 3);
    assert_eq!(quota.used("sc1agent", 2016, 2016).unwrap(), 1);

    // Zero limit denies everything, fail-closed.
    assert!(quota
        .try_consume("sc1agent", 9999, 2016, 0)
        .unwrap_err()
        .contains("quota exhausted"));
}

#[test]
fn counters_are_big_endian_and_keys_are_window_scoped() {
    let engine = Arc::new(MetaEngine::default());
    let quota = quota(&engine);

    assert_eq!(
        PaymasterQuota::key("sc1agent", 0),
        b"paymaster/quota/sc1agent/0".to_vec()
    );
    assert_eq!(
        PaymasterQuota::key("sc1agent", 2),
        b"paymaster/quota/sc1agent/2".to_vec()
    );
    assert_eq!(quota_window(4032, 2016), 2);

    assert_eq!(quota.try_consume("sc1agent", 5, 2016, 10).unwrap(), 1);
    assert_eq!(quota.try_consume("sc1agent", 6, 2016, 10).unwrap(), 2);

    let map = engine
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let raw = map
        .get(b"paymaster/quota/sc1agent/0".as_slice())
        .cloned()
        .expect("counter persisted in meta cf");
    assert_eq!(raw, 2u64.to_be_bytes().to_vec());
    assert_eq!(map.len(), 1, "both heights fall in window 0");
}

#[test]
fn corrupt_counter_is_rejected_fail_closed() {
    let engine = Arc::new(MetaEngine::default());
    engine
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(b"paymaster/quota/sc1agent/0".to_vec(), vec![1, 2, 3]);
    let quota = quota(&engine);
    let err = quota
        .try_consume("sc1agent", 7, 2016, 10)
        .expect_err("malformed counter must fail closed");
    assert!(err.contains("8-byte BE"), "{err}");
}

#[test]
fn counters_are_deterministic_without_wall_clock() {
    let run = |heights: &[u64]| {
        let engine = Arc::new(MetaEngine::default());
        let quota = quota(&engine);
        for &height in heights.iter() {
            assert_eq!(quota.try_consume("sc1agent", height, 4, 10).unwrap(), 1);
        }
        let guard = engine
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.clone()
    };
    // Each height opens a fresh window (`window_blocks = 4`), so every
    // consumption returns 1 and the persisted map is byte-identical.
    let heights = [0, 4, 8, 12, 16, 20];
    assert_eq!(run(&heights), run(&heights));
}

#[test]
fn deposit_floor_and_enabled_budgets_validate_fail_closed() {
    let cfg = Config::default();
    assert_eq!(cfg.paymaster.deposit_floor, PAYMASTER_DEPOSIT_FLOOR);
    assert!(cfg.paymaster.deposit_floor >= PAYMASTER_DEPOSIT_FLOOR);
    cfg.validate().expect("default config is valid");

    let mut below_floor = Config::default();
    below_floor.paymaster.deposit_floor = PAYMASTER_DEPOSIT_FLOOR - 1;
    let err = below_floor
        .validate()
        .expect_err("floor below consensus floor fails closed");
    assert!(
        err.to_string().contains("paymaster.deposit_floor"),
        "{err:?}"
    );

    for bad in [
        PaymasterConfig {
            quota_window_blocks: 0,
            ..PaymasterConfig::default()
        },
        PaymasterConfig {
            per_agent_quota: 0,
            ..PaymasterConfig::default()
        },
        PaymasterConfig {
            max_gas_per_op: 0,
            ..PaymasterConfig::default()
        },
    ] {
        let mut bad = bad;
        bad.enabled = true;
        let cfg = Config {
            paymaster: bad,
            ..Config::default()
        };
        let err = cfg
            .validate()
            .expect_err("enabled requires nonzero budgets");
        assert!(err.to_string().contains("[paymaster] enabled"), "{err:?}");
    }
}
