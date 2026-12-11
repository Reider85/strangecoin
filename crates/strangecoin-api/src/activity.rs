//! Agent activity data source (S4-core-P07).
//!
//! AI-P04's `agent_getActivity` returned a hardcoded fixture. The seam below
//! replaces that fixture with a typed indexer client contract: the indexer
//! crate implements [`ActivityIndex`] over its own RocksDB, and the method
//! returns a typed `Indexer unavailable` error instead of fabricating data.
//!
//! Determinism (V-21): responses are pure functions of the stored index rows,
//! ordered by `(height desc, id asc)`; no wall clock and no RNG.

use serde::{Deserialize, Serialize};

/// One normalized agent-activity row (ACP message, batch, faucet funding).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActivityRecord {
    /// Stable id: `blake3(kind|agent_id|height|seq)` hex.
    pub id: String,
    /// Canonical block height the row was committed at.
    pub height: u64,
    /// Per-height insertion sequence (deterministic).
    pub seq: u32,
    /// `acp_negotiate` / `acp_task` / `acp_settle` / `acp_revoke` /
    /// `batch` / `faucet` / `transfer`.
    pub kind: String,
    /// Authenticated agent id (hex compressed pubkey) or empty for transfers.
    pub agent_id: String,
    /// Counterparty agent id (hex) or empty.
    pub counterparty: String,
    /// On-chain transaction id, if the activity has one.
    pub txid: Option<String>,
    /// Escrow deposit txid from ACP TASK/SETTLE/REVOKE, if any.
    pub escrow_txid: Option<String>,
    /// Kind-specific payload (already canonical JSON, no wall-clock fields).
    pub details: serde_json::Value,
}

/// Deterministic filter for [`ActivityIndex::activities`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActivityQuery {
    pub agent_id: Option<String>,
    pub counterparty: Option<String>,
    /// S4-ui-P02: exact activity kind filter (`acp_task`, `batch`, …).
    pub kind: Option<String>,
    pub from_height: Option<u64>,
    pub to_height: Option<u64>,
    pub limit: usize,
}

/// Read-only data source for `agent_getActivity`.
pub trait ActivityIndex: Send + Sync {
    /// Return matching rows, ordered `(height desc, id asc)`, capped at
    /// `query.limit`. `Err` is a typed unavailability error — never a stub.
    fn activities(&self, query: &ActivityQuery) -> Result<Vec<ActivityRecord>, String>;

    /// Number of matching rows, ignoring `query.limit` (BF-S4-P07). The
    /// default counts a wide query so every existing source stays honest;
    /// index-backed sources override it with a direct filtered count.
    fn count(&self, query: &ActivityQuery) -> Result<usize, String> {
        let mut wide = query.clone();
        wide.limit = usize::MAX;
        Ok(self.activities(&wide)?.len())
    }
}

/// Default source when no indexer is wired: fail closed with a typed error.
/// This replaces the AI-P04 hardcoded fixture (honesty rule).
#[derive(Debug, Clone, Copy, Default)]
pub struct UnavailableIndex;

impl ActivityIndex for UnavailableIndex {
    fn activities(&self, _query: &ActivityQuery) -> Result<Vec<ActivityRecord>, String> {
        Err(
            "agent activity indexer unavailable: enable [indexer] and wire an \
             ActivityIndex source (AI-P06)"
                .to_string(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_index_is_honest() {
        let err = UnavailableIndex
            .activities(&ActivityQuery::default())
            .expect_err("no indexer must never produce fabricated rows");
        assert!(err.contains("indexer unavailable"));
    }
}
