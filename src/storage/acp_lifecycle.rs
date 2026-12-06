//! Persistent ACP lifecycle state (AI-P08, ADR-0030 Amendment A) over the
//! `meta` CF. The `meta` CF has no tag-byte sub-space (`schema::meta_key` is
//! identity), so string prefixes are the namespace: `acp/lifecycle/` for
//! records and `acp/lifecycle/bytx/` for the escrow-txid reverse index.
//!
//! One versioned strict binary record (164 B, big-endian heights) per task;
//! record + index are written in a single atomic `WriteBatch`. Restart needs
//! no bulk load: every read falls through to the engine (the same
//! durability-first pattern as `MetaNonceStore`).

use crate::storage::{meta_key, Cf, StorageEngine, WriteBatchOp};
use strangecoin_net::{
    AcpLifecycleStore, AgentId, LifecycleKey, LifecycleRecord, LifecycleState, LIFECYCLE_VERSION,
};

const RECORD_PREFIX: &str = "acp/lifecycle/";
const TXID_PREFIX: &str = "acp/lifecycle/bytx/";
const RECORD_LEN: usize = 164;

/// Storage-backed implementation of the net crate's lifecycle seam.
pub struct MetaLifecycleStore {
    engine: std::sync::Arc<dyn StorageEngine>,
}

impl MetaLifecycleStore {
    pub fn new(engine: std::sync::Arc<dyn StorageEngine>) -> Self {
        Self { engine }
    }

    fn record_key(key: &LifecycleKey) -> Vec<u8> {
        meta_key(&format!(
            "{RECORD_PREFIX}{}:{}:{}",
            hex::encode(key.agent_id_a.0),
            hex::encode(key.agent_id_b.0),
            hex::encode(key.task_hash)
        ))
    }

    fn txid_key(txid: &[u8; 32]) -> Vec<u8> {
        meta_key(&format!("{TXID_PREFIX}{}", hex::encode(txid)))
    }

    fn encode(record: &LifecycleRecord) -> Vec<u8> {
        let mut out = Vec::with_capacity(RECORD_LEN);
        out.push(LIFECYCLE_VERSION);
        out.extend_from_slice(&record.key.agent_id_a.0);
        out.extend_from_slice(&record.key.agent_id_b.0);
        out.extend_from_slice(&record.key.task_hash);
        out.push(record.state.as_tag());
        out.extend_from_slice(&record.escrow_txid.unwrap_or([0u8; 32]));
        out.extend_from_slice(&record.id_bytes.unwrap_or([0u8; 8]));
        out.extend_from_slice(&record.deadline_block.to_be_bytes());
        out.extend_from_slice(&record.created_height.to_be_bytes());
        out.extend_from_slice(&record.updated_height.to_be_bytes());
        debug_assert_eq!(
            out.len(),
            RECORD_LEN,
            "lifecycle codec layout must stay in sync"
        );
        out
    }

    fn decode(bytes: &[u8]) -> Result<LifecycleRecord, String> {
        if bytes.len() != RECORD_LEN {
            return Err(format!(
                "lifecycle record must be {RECORD_LEN} bytes, got {}",
                bytes.len()
            ));
        }
        if bytes[0] != LIFECYCLE_VERSION {
            return Err(format!("unsupported lifecycle version {}", bytes[0]));
        }
        let agent_id_a = AgentId(
            bytes[1..34]
                .try_into()
                .map_err(|_| "agent A decode".to_string())?,
        );
        let agent_id_b = AgentId(
            bytes[34..67]
                .try_into()
                .map_err(|_| "agent B decode".to_string())?,
        );
        let task_hash: [u8; 32] = bytes[67..99]
            .try_into()
            .map_err(|_| "task hash decode".to_string())?;
        let state = LifecycleState::from_tag(bytes[99])
            .ok_or_else(|| format!("unknown lifecycle state tag {}", bytes[99]))?;
        let escrow_txid: [u8; 32] = bytes[100..132]
            .try_into()
            .map_err(|_| "escrow txid decode".to_string())?;
        let id_bytes: [u8; 8] = bytes[132..140]
            .try_into()
            .map_err(|_| "escrow id decode".to_string())?;
        let read_u64 = |offset: usize| -> u64 {
            u64::from_be_bytes(
                bytes[offset..offset + 8]
                    .try_into()
                    .expect("fixed record length"),
            )
        };
        Ok(LifecycleRecord {
            key: LifecycleKey::new(agent_id_a, agent_id_b, task_hash),
            state,
            escrow_txid: (escrow_txid != [0u8; 32]).then_some(escrow_txid),
            id_bytes: (id_bytes != [0u8; 8]).then_some(id_bytes),
            deadline_block: read_u64(140),
            created_height: read_u64(148),
            updated_height: read_u64(156),
        })
    }

    fn get_record(&self, key: &LifecycleKey) -> Result<Option<LifecycleRecord>, String> {
        let Some(bytes) = self
            .engine
            .get(Cf::Meta, &Self::record_key(key))
            .map_err(|err| format!("meta cf read: {err}"))?
        else {
            return Ok(None);
        };
        Self::decode(&bytes).map(Some)
    }
}

impl AcpLifecycleStore for MetaLifecycleStore {
    fn get(&self, key: &LifecycleKey) -> Result<Option<LifecycleRecord>, String> {
        self.get_record(key)
    }

    fn get_by_txid(&self, txid: &[u8; 32]) -> Result<Option<LifecycleRecord>, String> {
        let Some(key_bytes) = self
            .engine
            .get(Cf::Meta, &Self::txid_key(txid))
            .map_err(|err| format!("meta cf read: {err}"))?
        else {
            return Ok(None);
        };
        let Some(bytes) = self
            .engine
            .get(Cf::Meta, &key_bytes)
            .map_err(|err| format!("meta cf read: {err}"))?
        else {
            return Ok(None);
        };
        Self::decode(&bytes).map(Some)
    }

    fn put(&self, record: &LifecycleRecord) -> Result<(), String> {
        let key = Self::record_key(&record.key);
        let previous = self
            .engine
            .get(Cf::Meta, &key)
            .map_err(|err| format!("meta cf read: {err}"))?
            .as_deref()
            .and_then(|bytes| Self::decode(bytes).ok());
        let mut ops = Vec::with_capacity(3);
        if let Some(old) = previous {
            if let Some(old_txid) = old.escrow_txid {
                if old_txid != record.escrow_txid.unwrap_or([0u8; 32]) {
                    ops.push(WriteBatchOp::Delete {
                        cf: Cf::Meta,
                        key: Self::txid_key(&old_txid),
                    });
                }
            }
        }
        ops.push(WriteBatchOp::Put {
            cf: Cf::Meta,
            key: key.clone(),
            value: Self::encode(record),
        });
        if let Some(txid) = record.escrow_txid {
            ops.push(WriteBatchOp::Put {
                cf: Cf::Meta,
                key: Self::txid_key(&txid),
                value: key,
            });
        }
        self.engine
            .write_batch(ops)
            .map_err(|err| format!("meta cf lifecycle write: {err}"))
    }

    fn timed_out_candidates(&self, height: u64) -> Result<Vec<LifecycleRecord>, String> {
        let rows = self
            .engine
            .iterate_prefix(Cf::Meta, RECORD_PREFIX.as_bytes())
            .map_err(|err| format!("meta cf sweep: {err}"))?;
        let mut out = Vec::new();
        for row in rows {
            if row.0.starts_with(TXID_PREFIX.as_bytes()) {
                continue;
            }
            let record = Self::decode(&row.1)?;
            if record.state == LifecycleState::Tasked && height > record.deadline_block {
                out.push(record);
            }
        }
        out.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct MemoryEngine(Mutex<BTreeMap<Vec<u8>, Vec<u8>>>);

    impl StorageEngine for MemoryEngine {
        fn get(
            &self,
            cf: Cf,
            key: &[u8],
        ) -> Result<Option<Vec<u8>>, strangecoin_storage::StorageError> {
            if cf != Cf::Meta {
                return Ok(None);
            }
            Ok(self.0.lock().unwrap().get(key).cloned())
        }

        fn write_batch(
            &self,
            ops: Vec<WriteBatchOp>,
        ) -> Result<(), strangecoin_storage::StorageError> {
            let mut db = self.0.lock().unwrap();
            for op in ops {
                match op {
                    WriteBatchOp::Put {
                        cf: Cf::Meta,
                        key,
                        value,
                    } => {
                        db.insert(key, value);
                    }
                    WriteBatchOp::Delete { cf: Cf::Meta, key } => {
                        db.remove(&key);
                    }
                    _ => {}
                }
            }
            Ok(())
        }

        fn iterate_prefix(
            &self,
            cf: Cf,
            prefix: &[u8],
        ) -> Result<Vec<strangecoin_storage::KvPair>, strangecoin_storage::StorageError> {
            if cf != Cf::Meta {
                return Ok(Vec::new());
            }
            Ok(self
                .0
                .lock()
                .unwrap()
                .iter()
                .filter(|(key, _)| key.starts_with(prefix))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect())
        }

        fn flush(&self) -> Result<(), strangecoin_storage::StorageError> {
            Ok(())
        }
    }

    fn record(state: LifecycleState, txid: [u8; 32], deadline: u64) -> LifecycleRecord {
        LifecycleRecord {
            key: LifecycleKey::new(AgentId([1; 33]), AgentId([2; 33]), [3; 32]),
            state,
            escrow_txid: Some(txid),
            id_bytes: Some([4; 8]),
            deadline_block: deadline,
            created_height: 5,
            updated_height: 9,
        }
    }

    #[test]
    fn put_get_by_txid_and_restart_roundtrip() {
        let engine: std::sync::Arc<dyn StorageEngine> =
            std::sync::Arc::new(MemoryEngine::default());
        let store = MetaLifecycleStore::new(engine.clone());
        let r = record(LifecycleState::Tasked, [7; 32], 100);
        store.put(&r).unwrap();
        assert_eq!(store.get(&r.key).unwrap(), Some(r.clone()));
        assert_eq!(store.get_by_txid(&[7; 32]).unwrap(), Some(r.clone()));
        let restarted = MetaLifecycleStore::new(engine);
        assert_eq!(restarted.get(&r.key).unwrap(), Some(r));
    }

    #[test]
    fn sweep_is_height_only_and_excludes_index_and_terminal_states() {
        let engine: std::sync::Arc<dyn StorageEngine> =
            std::sync::Arc::new(MemoryEngine::default());
        let store = MetaLifecycleStore::new(engine);
        let tasked = record(LifecycleState::Tasked, [7; 32], 100);
        let mut settled = record(LifecycleState::Settled, [8; 32], 10);
        settled.key = LifecycleKey::new(AgentId([1; 33]), AgentId([2; 33]), [9; 32]);
        store.put(&tasked).unwrap();
        store.put(&settled).unwrap();
        assert!(store.timed_out_candidates(100).unwrap().is_empty());
        assert_eq!(store.timed_out_candidates(101).unwrap(), vec![tasked]);
    }
}
