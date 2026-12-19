//! `PaymasterQuota` — height-window per-agent sponsor quota (S5-core-P06,
//! ADR-0032 §4, V-48/V-64).
//!
//! The counter lives in `Cf::Meta` under `paymaster/quota/<agent>/<window>`
//! as an 8-byte big-endian `u64`. The window index is the pure
//! `strangecoin_core::aa::quota_window(height, window_blocks)` function —
//! never wall clock, never RNG. A quota miss is a typed `Err`, never a
//! fabricated allowance.
//!
//! `StorageEngine` has no compare-and-swap, so a process-local `Mutex<()>`
//! guards the read-check-write sequence (the `FaucetLimiter` precedent in
//! `src/faucet/rate_limit.rs`). RocksDB is exclusive per process, so this
//! covers every in-process caller.

use crate::storage::{meta_key, Cf, StorageEngine};
use std::sync::{Arc, Mutex};
use strangecoin_core::aa::quota_window;

/// Storage-backed, height-keyed quota counters for sponsored operations.
pub struct PaymasterQuota {
    engine: Arc<dyn StorageEngine>,
    lock: Mutex<()>,
}

impl PaymasterQuota {
    /// Wrap an existing storage engine (a `Storage::engine()` clone in
    /// production; an in-memory engine in tests).
    pub fn new(engine: Arc<dyn StorageEngine>) -> Self {
        Self {
            engine,
            lock: Mutex::new(()),
        }
    }

    /// Convenience constructor from the monolith storage handle.
    pub fn from_storage(storage: &crate::storage::Storage) -> Self {
        Self::new(storage.engine().clone())
    }

    /// `meta` CF key of one `(agent, window)` counter (ADR-0032 §4).
    pub fn key(agent: &str, window: u64) -> Vec<u8> {
        meta_key(&format!("paymaster/quota/{agent}/{window}"))
    }

    /// Decode one counter, fail-closed on a non-8-byte value.
    fn read_counter(&self, key: &[u8]) -> Result<u64, String> {
        match self.engine.get(Cf::Meta, key) {
            Ok(None) => Ok(0),
            Ok(Some(bytes)) if bytes.len() == 8 => {
                let array: [u8; 8] = bytes.as_slice().try_into().expect("length checked above");
                Ok(u64::from_be_bytes(array))
            }
            Ok(Some(_)) => Err("paymaster quota counter is not an 8-byte BE u64".into()),
            Err(err) => Err(format!("paymaster quota meta cf read: {err}")),
        }
    }

    /// Current counter of `(agent, window)` without consuming a slot.
    pub fn used(&self, agent: &str, height: u64, window_blocks: u64) -> Result<u64, String> {
        let window = quota_window(height, window_blocks);
        self.read_counter(&Self::key(agent, window))
    }

    /// Atomically spend one quota slot for `agent` at `height`.
    ///
    /// Returns the counter value after consumption; `Err` when the window
    /// is already exhausted or storage failed. `limit == 0` denies all.
    pub fn try_consume(
        &self,
        agent: &str,
        height: u64,
        window_blocks: u64,
        limit: u64,
    ) -> Result<u64, String> {
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let window = quota_window(height, window_blocks);
        let key = Self::key(agent, window);
        let used = self.read_counter(&key)?;
        if used >= limit {
            return Err(format!(
                "paymaster quota exhausted for {agent} in window {window}: {used}/{limit}"
            ));
        }
        let next = used + 1;
        self.engine
            .put(Cf::Meta, &key, &next.to_be_bytes())
            .map_err(|err| format!("paymaster quota meta cf write: {err}"))?;
        Ok(next)
    }
}
