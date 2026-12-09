//! Read-only event-log index seam (BF-S4-P01).
//!
//! The explorer's `/api/v1/events` used to project `ChainBackend::tip_receipts()`
//! only — i.e. logs of the current tip block — while claiming
//! `historical_available: true` for any in-range request. The indexer crate
//! implements [`EventLogIndex`] over its own RocksDB; until it is wired the
//! typed [`UnavailableEventIndex`] fails closed instead of fabricating history.
//!
//! `strangecoin-api` cannot depend on `strangecoin-indexer` (the dependency
//! points the other way), so the contract lives here — the same pattern as
//! [`crate::ActivityIndex`].
//!
//! Determinism (V-21): rows are pure functions of stored index rows, sorted by
//! `(height, tx_index, log_index)`. No wall clock, no RNG.

/// Deterministic filter for [`EventLogIndex::events`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventQuery {
    pub from_height: Option<u64>,
    pub to_height: Option<u64>,
    /// Exact contract address filter (`log.address`).
    pub contract: Option<String>,
    /// Exact topic filter; a log matches when any of its topics equals this.
    pub topic: Option<[u8; 32]>,
    /// Cap on returned rows; `0` means no cap (the explorer paginates locally).
    pub limit: usize,
}

/// One normalized log row, ready to become an explorer `EventView`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedLog {
    pub height: u64,
    pub tx_index: u32,
    pub log_index: u32,
    pub address: String,
    /// Full topic array, `0x`-prefixed hex — not just `topic0`.
    pub topics: Vec<String>,
    /// `0x`-prefixed hex calldata.
    pub data: String,
    /// `0x`-prefixed transaction hash.
    pub tx_hash: String,
}

/// An indexed event page plus the source's honest coverage envelope.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventPage {
    /// Rows sorted by `(height, tx_index, log_index)`, capped at query.limit.
    pub logs: Vec<IndexedLog>,
    /// Oldest height with stored log rows; `None` means the index is empty.
    pub available_from: Option<u64>,
    /// Newest height the index has processed (its cursor).
    pub indexed_through: Option<u64>,
}

/// Read-only data source for explorer historical events.
pub trait EventLogIndex: Send + Sync {
    /// Return a page and its coverage. `Err` is a typed unavailability error —
    /// the caller degrades to tip-receipts, never fabricates history.
    fn events(&self, query: &EventQuery) -> Result<EventPage, String>;
}

/// Default source when no indexer is wired: fail closed with a typed error.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnavailableEventIndex;

impl EventLogIndex for UnavailableEventIndex {
    fn events(&self, _query: &EventQuery) -> Result<EventPage, String> {
        Err(
            "event log indexer unavailable: enable [indexer] and wire an \
             EventLogIndex source (BF-S4-P01)"
                .to_string(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_index_is_honest() {
        let err = UnavailableEventIndex
            .events(&EventQuery::default())
            .expect_err("no indexer must never produce fabricated rows");
        assert!(err.contains("indexer unavailable"));
    }
}
