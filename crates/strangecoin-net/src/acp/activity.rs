//! ACP activity observer seam (S4-core-P07).
//!
//! `AcpHandler` validation is pure and must not depend on the monolith's
//! `EventBus`. This trait lets a node-side adapter export accepted ACP
//! negotiations/tasks/settlements to the indexer. Only chain-derived fields
//! cross the boundary — never wall clock or RNG (V-21).

use crate::protocol::acp::{AcpKind, AgentId};

/// One accepted ACP message exported for indexing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpActivity {
    pub kind: AcpKind,
    pub sender: AgentId,
    pub counterparty: AgentId,
    pub nonce: u64,
    /// Escrow deposit txid for TASK/SETTLE/REVOKE.
    pub escrow_txid: Option<[u8; 32]>,
    /// Tip height at acceptance time (from `BlockchainView::chain_len`).
    pub height: u64,
    /// Decoded canonical JSON of the handler-verified envelope:
    /// `{ "message": {...}, "sender_agent_id": "...", "signature": "..." }`.
    /// `None` only for sinks that do not consume payloads; never filled with
    /// unverified/parsed-outside-the-handler data (S4-ui-P02, ADR-0024 C).
    pub payload: Option<serde_json::Value>,
}

/// Sink for accepted ACP activity. Implementations must be non-blocking from
/// the handler's perspective (the node adapter publishes to an unbounded
/// crossbeam bus, which never waits on subscribers).
pub trait AcpActivitySink: Send + Sync {
    fn on_accepted(&self, activity: &AcpActivity);
}

/// Default: no observer (existing behaviour, zero cost).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopAcpActivitySink;

impl AcpActivitySink for NoopAcpActivitySink {
    fn on_accepted(&self, _activity: &AcpActivity) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noop_sink_is_a_silent_default() {
        let sink = NoopAcpActivitySink;
        sink.on_accepted(&AcpActivity {
            kind: crate::protocol::acp::AcpKind::Task,
            sender: AgentId([0x11; 33]),
            counterparty: AgentId([0x22; 33]),
            nonce: 1,
            escrow_txid: None,
            height: 0,
            payload: None,
        });
    }
}
