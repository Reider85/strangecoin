//! Normalized index records (S4-core-P07).
//!
//! These are derived/API-layer values, not consensus objects: serde JSON with
//! struct field order gives byte-identical encodings for identical inputs.
//! Every row carries a chain-derived height and never a wall-clock timestamp.

use serde::{Deserialize, Serialize};
use strangecoin_core::types::Transaction;

pub use strangecoin_api::{ActivityIndex, ActivityQuery, ActivityRecord, UnavailableIndex};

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
