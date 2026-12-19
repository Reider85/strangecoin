//! Normalized index records (S4-core-P07).
//!
//! These are derived/API-layer values, not consensus objects: serde JSON with
//! struct field order gives byte-identical encodings for identical inputs.
//! Every row carries a chain-derived height and never a wall-clock timestamp.

use serde::{Deserialize, Serialize};
use strangecoin_core::types::Transaction;

pub use strangecoin_api::{ActivityIndex, ActivityQuery, ActivityRecord, UnavailableIndex};

/// Authoritative projection of the node's AI-P08 `LifecycleRecord`
/// (ADR-0024 Amendment C). Derived data: ids are strings, heights are
/// chain-derived, no wall clock or key material crosses into the index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LifecycleRecord {
    pub agent_a: String,
    pub agent_b: String,
    pub task_hash: String,
    /// `Negotiated` / `Tasked` / `Settled` / `Revoked` / `Timeout`.
    pub state: String,
    pub escrow_txid: Option<String>,
    /// 8-byte escrow id as lowercase hex, when the deposit is known.
    pub id_bytes: Option<String>,
    pub deadline_block: u64,
    pub created_height: u64,
    pub updated_height: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockRecord {
    pub height: u64,
    pub hash: String,
    pub previous_hash: String,
    /// Block header timestamp — chain data, not system time.
    pub timestamp: u64,
    pub tx_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TxRecord {
    pub height: u64,
    pub index: u32,
    pub txid: String,
    /// `transfer` / `create` / `call` / `coinbase`.
    pub kind: String,
    pub from: String,
    pub to: String,
    pub value: u64,
    /// `Some(n)` for a recognized `execute(...)` batch (one signature, n calls).
    pub batch_entries: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventRecord {
    pub height: u64,
    pub tx_index: u32,
    pub log_index: u32,
    pub address: String,
    pub topic0: String,
    pub data_hex: String,
    /// Full topic array as `0x`-prefixed hex (BF-S4-P01). Older rows decode
    /// with an empty array and are represented by `topic0` alone.
    #[serde(default)]
    pub topics: Vec<String>,
    /// Transaction hash as `0x`-prefixed hex (BF-S4-P01).
    #[serde(default)]
    pub txid: String,
}

/// One row produced by a declarative subgraph mapping (BF-S4-P03). Derived
/// API-layer JSON, never consensus state; `seq` disambiguates rows sharing a
/// height and keeps the (height, seq) ordering deterministic.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubgraphEntityRecord {
    pub entity: String,
    pub height: u64,
    pub seq: u32,
    pub data: serde_json::Value,
}

impl TxRecord {
    /// Derive a row from a canonical transaction. `txid` uses the core
    /// canonical hash, so the row is stable across nodes.
    pub fn from_transaction(height: u64, index: u32, tx: &Transaction) -> Self {
        let id = strangecoin_core::serialize::txid(tx);
        let (kind, from, to, value) = match tx {
            Transaction::Transfer(t) => {
                let kind = if t.is_coinbase {
                    "coinbase"
                } else {
                    "transfer"
                };
                (kind, t.from.clone(), t.to.clone(), t.amount)
            }
            Transaction::Create(c) => ("create", c.from.clone(), String::new(), c.endowment),
            Transaction::Call(c) => ("call", c.from.clone(), c.to.clone(), c.value),
            // S5-core-P04: sealed/reveal rows carry their kind; sender and
            // payee are opaque (sealed carrier) or execution-derived (reveal).
            Transaction::Sealed(_) => ("sealed", String::new(), String::new(), 0),
            Transaction::Reveal(_) => ("reveal", String::new(), String::new(), 0),
            // S5-core-P07: the deposit target is the validator address; the
            // amount is moved into the synthetic stake account on-chain.
            Transaction::ValidatorDeposit(d) => (
                "validator_deposit",
                d.from.clone(),
                d.validator.clone(),
                d.amount,
            ),
        };
        TxRecord {
            height,
            index,
            txid: hex::encode(id),
            kind: kind.to_string(),
            from,
            to,
            value,
            batch_entries: None,
        }
    }
}
