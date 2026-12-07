//! S4-ui-P02: event-notifying decorator over the node's persistent ACP
//! lifecycle store (ADR-0024 Amendment C).
//!
//! The net crate's lifecycle seam stays pure: this adapter lives in the node
//! and publishes one `NodeEvent::AcpLifecycle` after every successful `put`.
//! Because `AcpHandler::sweep_timeouts_at` also goes through `put`, the
//! height-driven `Timeout` transition reaches the indexer without any wall
//! clock or second code path. No keys, signatures or raw frames cross here.

use crate::events::{EventBus, NodeEvent};
use std::sync::Arc;
use strangecoin_net::{AcpLifecycleStore, LifecycleKey, LifecycleRecord};

pub struct NotifyingLifecycleStore {
    inner: Arc<dyn AcpLifecycleStore>,
    bus: Arc<EventBus>,
}

impl NotifyingLifecycleStore {
    pub fn new(inner: Arc<dyn AcpLifecycleStore>, bus: Arc<EventBus>) -> Self {
        Self { inner, bus }
    }
}

impl AcpLifecycleStore for NotifyingLifecycleStore {
    fn get(&self, key: &LifecycleKey) -> Result<Option<LifecycleRecord>, String> {
        self.inner.get(key)
    }

    fn get_by_txid(&self, txid: &[u8; 32]) -> Result<Option<LifecycleRecord>, String> {
        self.inner.get_by_txid(txid)
    }

    fn timed_out_candidates(&self, height: u64) -> Result<Vec<LifecycleRecord>, String> {
        self.inner.timed_out_candidates(height)
    }

    fn put(&self, record: &LifecycleRecord) -> Result<(), String> {
        self.inner.put(record)?;
        self.bus.publish(NodeEvent::AcpLifecycle {
            agent_a: hex::encode(record.key.agent_id_a.0),
            agent_b: hex::encode(record.key.agent_id_b.0),
            task_hash: hex::encode(record.key.task_hash),
            state: format!("{:?}", record.state),
            escrow_txid: record.escrow_txid.map(hex::encode),
            id_bytes: record.id_bytes.map(hex::encode),
            deadline_block: record.deadline_block,
            created_height: record.created_height,
            updated_height: record.updated_height,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use strangecoin_net::{AgentId, LifecycleState};

    struct MemoryStore(Mutex<Vec<LifecycleRecord>>);

    impl AcpLifecycleStore for MemoryStore {
        fn get(&self, key: &LifecycleKey) -> Result<Option<LifecycleRecord>, String> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .iter()
                .find(|row| &row.key == key)
                .cloned())
        }
        fn get_by_txid(&self, txid: &[u8; 32]) -> Result<Option<LifecycleRecord>, String> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .iter()
                .find(|row| row.escrow_txid == Some(*txid))
                .cloned())
        }
        fn timed_out_candidates(&self, _height: u64) -> Result<Vec<LifecycleRecord>, String> {
            Ok(Vec::new())
        }
        fn put(&self, record: &LifecycleRecord) -> Result<(), String> {
            self.0.lock().unwrap().push(record.clone());
            Ok(())
        }
    }

    #[test]
    fn put_publishes_one_deterministic_lifecycle_event() {
        let bus = Arc::new(EventBus::new());
        let rx = bus.subscribe();
        let store = NotifyingLifecycleStore::new(
            Arc::new(MemoryStore(Mutex::new(Vec::new()))),
            Arc::clone(&bus),
        );
        let record = LifecycleRecord {
            key: LifecycleKey::new(AgentId([0x11; 33]), AgentId([0x22; 33]), [0x33; 32]),
            state: LifecycleState::Timeout,
            escrow_txid: Some([0x44; 32]),
            id_bytes: Some([0x55; 8]),
            deadline_block: 9,
            created_height: 3,
            updated_height: 10,
        };
        store.put(&record).expect("put");
        let event = rx.try_recv().expect("one event");
        let NodeEvent::AcpLifecycle {
            state,
            updated_height,
            ..
        } = event
        else {
            panic!("expected lifecycle event");
        };
        assert_eq!(state, "Timeout");
        assert_eq!(updated_height, 10);
        assert!(rx.try_recv().is_err(), "exactly one event per put");
    }
}
