//! Pure key codec for the indexer's separate database (ADR-0024 Amendment B).
//!
//! The indexer reuses the seven storage CFs but namespaces every record with
//! a local tag. Heights/u32 counters are fixed-width big-endian, so
//! lexicographic iteration == numeric order (V-21 determinism). No wall clock,
//! no RNG, no I/O here.

use strangecoin_storage::schema::SCHEMA_VERSION;

/// Indexer-local key tags. Distinct from `strangecoin_storage::schema::KeyPrefix`
/// because the indexer owns a separate database — `SCHEMA_VERSION` of the node
/// database is intentionally untouched.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexPrefix {
    Cursor = 0x00,
    Block = 0x01,
    BlockHash = 0x02,
    TxByHeight = 0x03,
    TxById = 0x04,
    Event = 0x05,
    ActivityByHeight = 0x06,
    ActivityByAgent = 0x07,
    /// Primary subgraph row: `[0x08][entity][NUL][height BE][seq BE]`.
    SubgraphEntity = 0x08,
    /// Reorg sweep index for subgraph rows:
    /// `[0x0B][height BE][entity][NUL][seq BE]` → primary key (BF-S4-P03).
    SubgraphEntityByHeight = 0x0B,
    /// S4-ui-P02 / ADR-0024 C: authoritative AI-P08 lifecycle record.
    EscrowLifecycle = 0x09,
    /// Reverse index: escrow txid → task hash.
    EscrowByTxid = 0x0A,
}

impl IndexPrefix {
    pub const fn byte(self) -> u8 {
        self as u8
    }
}

/// Schema marker stored in the indexer's own meta CF.
/// v2 adds the ACP payload-in-details projection and the escrow lifecycle
/// namespaces (ADR-0024 Amendment C); v1 indexer DBs are regenerated.
/// v3 adds full topics + txid to event rows (BF-S4-P01) so the explorer can
/// serve historical logs without fabricating them; v1/v2 DBs are regenerated.
/// v4 (BF-S4-P03) adds the height-first subgraph sweep index — no rows were
/// ever written under `SubgraphEntity`, so regeneration loses no user data.
pub const INDEXER_FORMAT_VERSION: u32 = 4;

pub fn cursor_key() -> Vec<u8> {
    vec![IndexPrefix::Cursor.byte()]
}

pub fn format_version_key() -> Vec<u8> {
    b"indexer.format_version".to_vec()
}

pub fn encode_u32_be(value: u32) -> [u8; 4] {
    value.to_be_bytes()
}

pub fn decode_u32_be(bytes: &[u8]) -> Option<u32> {
    bytes.try_into().ok().map(u32::from_be_bytes)
}

pub fn block_key(height: u64) -> Vec<u8> {
    let mut key = Vec::with_capacity(9);
    key.push(IndexPrefix::Block.byte());
    key.extend_from_slice(&height.to_be_bytes());
    key
}

pub fn block_hash_key(hash: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(1 + hash.len());
    key.push(IndexPrefix::BlockHash.byte());
    key.extend_from_slice(hash.as_bytes());
    key
}

pub fn tx_height_prefix(height: u64) -> Vec<u8> {
    let mut key = Vec::with_capacity(9);
    key.push(IndexPrefix::TxByHeight.byte());
    key.extend_from_slice(&height.to_be_bytes());
    key
}

pub fn tx_key(height: u64, index: u32) -> Vec<u8> {
    let mut key = tx_height_prefix(height);
    key.extend_from_slice(&encode_u32_be(index));
    key
}

pub fn tx_id_key(txid: &[u8; 32]) -> Vec<u8> {
    let mut key = Vec::with_capacity(33);
    key.push(IndexPrefix::TxById.byte());
    key.extend_from_slice(txid);
    key
}

pub fn event_height_prefix(height: u64) -> Vec<u8> {
    let mut key = Vec::with_capacity(9);
    key.push(IndexPrefix::Event.byte());
    key.extend_from_slice(&height.to_be_bytes());
    key
}

pub fn event_key(height: u64, tx_index: u32, log_index: u32) -> Vec<u8> {
    let mut key = event_height_prefix(height);
    key.extend_from_slice(&encode_u32_be(tx_index));
    key.extend_from_slice(&encode_u32_be(log_index));
    key
}

pub fn activity_height_prefix(height: u64) -> Vec<u8> {
    let mut key = Vec::with_capacity(9);
    key.push(IndexPrefix::ActivityByHeight.byte());
    key.extend_from_slice(&height.to_be_bytes());
    key
}

pub fn activity_key(height: u64, seq: u32) -> Vec<u8> {
    let mut key = activity_height_prefix(height);
    key.extend_from_slice(&encode_u32_be(seq));
    key
}

pub fn activity_agent_prefix(agent_id: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(1 + agent_id.len());
    key.push(IndexPrefix::ActivityByAgent.byte());
    key.extend_from_slice(agent_id.as_bytes());
    key.push(0);
    key
}

pub fn activity_agent_key(agent_id: &str, height: u64, seq: u32) -> Vec<u8> {
    let mut key = activity_agent_prefix(agent_id);
    key.extend_from_slice(&height.to_be_bytes());
    key.extend_from_slice(&encode_u32_be(seq));
    key
}

/// Task-hash-keyed lifecycle projection (fixed 64-hex task hash, so the
/// lexicographic order is the task-hash order — V-21).
pub fn escrow_lifecycle_key(task_hash: &str) -> Vec<u8> {
    let mut key = vec![IndexPrefix::EscrowLifecycle.byte()];
    key.extend_from_slice(task_hash.as_bytes());
    key
}

pub fn escrow_lifecycle_prefix() -> Vec<u8> {
    vec![IndexPrefix::EscrowLifecycle.byte()]
}

pub fn escrow_by_txid_key(escrow_txid: &str) -> Vec<u8> {
    let mut key = vec![IndexPrefix::EscrowByTxid.byte()];
    key.extend_from_slice(escrow_txid.as_bytes());
    key
}

pub fn subgraph_entity_prefix(entity: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(1 + entity.len());
    key.push(IndexPrefix::SubgraphEntity.byte());
    key.extend_from_slice(entity.as_bytes());
    key.push(0);
    key
}

pub fn subgraph_entity_key(entity: &str, height: u64, seq: u32) -> Vec<u8> {
    let mut key = subgraph_entity_prefix(entity);
    key.extend_from_slice(&height.to_be_bytes());
    key.extend_from_slice(&encode_u32_be(seq));
    key
}

pub fn subgraph_height_prefix(height: u64) -> Vec<u8> {
    let mut key = Vec::with_capacity(9);
    key.push(IndexPrefix::SubgraphEntityByHeight.byte());
    key.extend_from_slice(&height.to_be_bytes());
    key
}

/// Secondary key used by the reorg sweep. The value is the primary
/// `subgraph_entity_key`, so Phase A can delete both halves of the row.
pub fn subgraph_height_key(entity: &str, height: u64, seq: u32) -> Vec<u8> {
    let mut key = subgraph_height_prefix(height);
    key.extend_from_slice(entity.as_bytes());
    key.push(0);
    key.extend_from_slice(&encode_u32_be(seq));
    key
}

pub fn value_as_u64(bytes: &[u8]) -> Option<u64> {
    bytes.try_into().ok().map(u64::from_be_bytes)
}

pub fn decode_height_from_tagged(key: &[u8]) -> Option<u64> {
    if key.len() < 9 {
        return None;
    }
    value_as_u64(&key[1..9])
}

/// Cursor value: height (8 BE) ‖ hash bytes (UTF-8).
pub fn encode_cursor(height: u64, hash: &str) -> Vec<u8> {
    let mut value = Vec::with_capacity(8 + hash.len());
    value.extend_from_slice(&height.to_be_bytes());
    value.extend_from_slice(hash.as_bytes());
    value
}

pub fn decode_cursor(value: &[u8]) -> Option<(u64, String)> {
    if value.len() < 9 {
        return None;
    }
    let height = value_as_u64(&value[..8])?;
    let hash = std::str::from_utf8(&value[8..]).ok()?;
    Some((height, hash.to_string()))
}

/// Node DB `SCHEMA_VERSION` is unchanged; expose it here for the spec/tests so
/// the separation is explicit.
pub const NODE_SCHEMA_VERSION: u32 = SCHEMA_VERSION;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_tagged_and_height_order_matches_numeric() {
        assert_eq!(IndexPrefix::Block.byte(), 0x01);
        assert!(block_key(1) < block_key(2));
        assert!(tx_key(3, 1) < tx_key(3, 2));
        assert!(tx_key(3, 9) < tx_key(4, 0));
        assert!(event_key(2, 0, 1) < event_key(2, 1, 0));
        assert_eq!(decode_height_from_tagged(&block_key(42)), Some(42));
        assert_eq!(decode_u32_be(&encode_u32_be(7)), Some(7));
    }

    #[test]
    fn cursor_round_trip() {
        let cursor = encode_cursor(12, "abc123");
        assert_eq!(decode_cursor(&cursor), Some((12, "abc123".into())));
        assert_eq!(decode_cursor(&[0u8; 4]), None);
    }

    #[test]
    fn subgraph_keys_order_by_height_and_sweep_prefix_matches() {
        let primary = subgraph_entity_key("Transfer", 7, 3);
        assert!(primary.starts_with(&subgraph_entity_prefix("Transfer")));
        assert!(subgraph_entity_key("Transfer", 7, 3) < subgraph_entity_key("Transfer", 8, 0));
        let sweep = subgraph_height_key("Transfer", 7, 3);
        let prefix = subgraph_height_prefix(7);
        assert!(sweep.starts_with(&prefix));
        assert!(!subgraph_height_key("Transfer", 8, 0).starts_with(&prefix));
        assert!(subgraph_height_key("A", 7, 0) < subgraph_height_key("B", 7, 0));
        assert_eq!(decode_height_from_tagged(&sweep), Some(7));
    }

    #[test]
    fn agent_index_groups_all_heights_under_prefix() {
        let a = activity_agent_key("agent-a", 1, 0);
        let b = activity_agent_key("agent-a", 2, 7);
        let prefix = activity_agent_prefix("agent-a");
        assert!(a.starts_with(&prefix));
        assert!(b.starts_with(&prefix));
        assert!(!activity_agent_key("agent-b", 1, 0).starts_with(&prefix));
        assert!(a < b);
    }
}
