use crossbeam_channel::{unbounded, Receiver, RecvTimeoutError, Sender, TrySendError};
use std::sync::Mutex;
use std::time::Duration;
use tracing::debug;

/// Poll cadence of the crossbeam -> tokio bridge in [`EventBus::subscribe_async`].
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Причина [`NodeEvent::TxRejected`] для tx, вытесненных RBF-заменой.
pub const REASON_REPLACED: &str = "Replaced";

/// BF-S4-P04: состояние синхронизации для observation-слоя метрик.
/// Значения детерминированы: коды фиксированы, без wall clock и RNG.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncStatus {
    Idle,
    Bootstrapping,
    Synced,
    Stale,
}

impl SyncStatus {
    pub fn as_code(self) -> i64 {
        match self {
            SyncStatus::Idle => 0,
            SyncStatus::Bootstrapping => 1,
            SyncStatus::Synced => 2,
            SyncStatus::Stale => 3,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            SyncStatus::Idle => "idle",
            SyncStatus::Bootstrapping => "bootstrapping",
            SyncStatus::Synced => "synced",
            SyncStatus::Stale => "stale",
        }
    }
}

#[derive(Clone, Debug)]
pub enum NodeEvent {
    BlockApplied {
        height: u64,
        hash: String,
    },
    BlockReorged {
        old_tip: String,
        new_tip: String,
    },
    TxAccepted {
        txid: String,
    },
    TxRejected {
        txid: String,
        reason: String,
    },
    MiningStarted,
    MiningFinished,
    PeerScoreChanged {
        peer: String,
        score: i64,
    },
    StatePersisted {
        height: u64,
    },
    /// S5-core-P02 (SCIP-4 / ADR-0038): tail emission switched on at this
    /// height. Published once from the block-application path; height-derived,
    /// no wall clock or RNG.
    TailEmissionActivated {
        activation_height: u64,
    },
    /// BF-S4-P04: one completed sync round. `remote_height: None` means no
    /// peer advertised a better branch. All fields are height-derived.
    SyncProgress {
        local_height: u64,
        remote_height: Option<u64>,
        status: SyncStatus,
    },
    /// S4-core-P07: accepted ACP message exported by the net observer to the
    /// indexer. All fields are chain/message-derived — no wall clock.
    #[cfg(feature = "indexer")]
    AcpActivity {
        kind: String,
        sender: String,
        counterparty: String,
        nonce: u64,
        escrow_txid: Option<String>,
        height: u64,
        /// Decoded canonical-JSON envelope (S4-ui-P02 / ADR-0024 C).
        /// `None` only when the emitting build predates the payload seam.
        payload: Option<serde_json::Value>,
    },
    /// S5-mcp-P02: real UserOp state transition observed at the node's
    /// admission / bundle / receipt call sites. Consumed by MCP
    /// `subscribe_events` (ADR-0029 amendment 16). All fields are
    /// chain/call-derived: no wall clock and no RNG. States: `submitted`,
    /// `pooled`, `bundled`, `included`, `rejected`.
    UserOpLifecycle {
        hash_hex: String,
        state: String,
        /// Deterministic height of the tip at emit time (0 before genesis).
        height: u64,
        sender: Option<String>,
        nonce: Option<u64>,
        reason: Option<String>,
    },
    /// S4-ui-P02: authoritative AI-P08 lifecycle projection, emitted after
    /// every successful `AcpLifecycleStore::put` (including timeout sweeps).
    #[cfg(feature = "indexer")]
    AcpLifecycle {
        agent_a: String,
        agent_b: String,
        task_hash: String,
        state: String,
        escrow_txid: Option<String>,
        id_bytes: Option<String>,
        deadline_block: u64,
        created_height: u64,
        updated_height: u64,
    },
}

pub struct EventBus {
    subscribers: Mutex<Vec<Sender<NodeEvent>>>,
}

impl EventBus {
    pub fn new() -> Self {
        EventBus {
            subscribers: Mutex::new(Vec::new()),
        }
    }

    pub fn subscribe(&self) -> Receiver<NodeEvent> {
        let (tx, rx) = unbounded();
        let mut subs = self.subscribers.lock().expect("EventBus lock poisoned");
        subs.push(tx);
        rx
    }

    /// Async bridge for tokio consumers (ADR-0007).
    ///
    /// Producers stay synchronous (mining, P2P threads) and keep publishing into
    /// crossbeam; this pumps those events into a `tokio::sync::mpsc` channel so
    /// `async` subsystems can `recv().await` without blocking a runtime worker.
    ///
    /// The pump is a blocking task, not an async task: `crossbeam`'s
    /// `recv_timeout` cannot be cancelled by the runtime, so running it inside
    /// `tokio::spawn` would block the worker thread for the whole poll interval
    /// and starve every other task on that worker (including the consumer that
    /// is waiting for the event). `spawn_blocking` keeps the blocking wait off
    /// the runtime workers entirely.
    ///
    /// Subscribers inherit up to one interval of latency. That is fine for the
    /// intended consumer (S1-P18 SyncEngine) but latency-sensitive subscribers
    /// should keep using [`EventBus::subscribe`].
    pub fn subscribe_async(&self, capacity: usize) -> tokio::sync::mpsc::Receiver<NodeEvent> {
        let crossbeam_rx = self.subscribe();
        let (tx, rx) = tokio::sync::mpsc::channel(capacity);
        tokio::task::spawn_blocking(move || loop {
            match crossbeam_rx.recv_timeout(POLL_INTERVAL) {
                Ok(event) => {
                    if tx.blocking_send(event).is_err() {
                        debug!("Async EventBus subscriber dropped, stopping bridge");
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    debug!("EventBus publisher dropped, stopping bridge");
                    break;
                }
            }
        });
        rx
    }

    pub fn publish(&self, event: NodeEvent) {
        let mut subs = self.subscribers.lock().expect("EventBus lock poisoned");
        subs.retain(|tx| {
            if let Err(TrySendError::Disconnected(_)) = tx.try_send(event.clone()) {
                debug!("Removing disconnected EventBus subscriber");
                false
            } else {
                true
            }
        });
    }

    pub fn subscriber_count(&self) -> usize {
        self.subscribers
            .lock()
            .expect("EventBus lock poisoned")
            .len()
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

/// S2-P06 (cycle break): the SyncEngine lives in `strangecoin-net` and
/// publishes through `EventSink`; this bridges those calls onto the node's
/// concrete `NodeEvent` stream.
#[cfg(feature = "net")]
impl strangecoin_net::sync_engine::EventSink for EventBus {
    fn block_applied(&self, height: u64, hash: String) {
        self.publish(NodeEvent::BlockApplied { height, hash });
    }

    fn block_reorged(&self, old_tip: String, new_tip: String) {
        self.publish(NodeEvent::BlockReorged { old_tip, new_tip });
    }

    fn tx_accepted(&self, txid: String) {
        self.publish(NodeEvent::TxAccepted { txid });
    }

    fn tx_rejected(&self, txid: String, reason: String) {
        self.publish(NodeEvent::TxRejected { txid, reason });
    }

    fn state_persisted(&self, height: u64) {
        self.publish(NodeEvent::StatePersisted { height });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn three_subscribers_receive_all_events() {
        let bus = EventBus::new();
        let rx1 = bus.subscribe();
        let rx2 = bus.subscribe();
        let rx3 = bus.subscribe();

        bus.publish(NodeEvent::MiningStarted);
        bus.publish(NodeEvent::BlockApplied {
            height: 1,
            hash: "abc".into(),
        });

        for rx in [&rx1, &rx2, &rx3] {
            let e1 = rx.recv_timeout(Duration::from_millis(100)).unwrap();
            let e2 = rx.recv_timeout(Duration::from_millis(100)).unwrap();
            assert!(matches!(e1, NodeEvent::MiningStarted));
            assert!(matches!(e2, NodeEvent::BlockApplied { height: 1, .. }));
        }
    }

    #[test]
    fn slow_subscriber_does_not_block_publish() {
        let bus = EventBus::new();
        let _rx = bus.subscribe();

        let slow_bus = EventBus::new();
        let _slow_rx = slow_bus.subscribe();
        drop(_slow_rx);

        for i in 0..100 {
            slow_bus.publish(NodeEvent::BlockApplied {
                height: i,
                hash: "x".into(),
            });
        }
    }

    #[test]
    fn reorg_generates_block_reorged() {
        let bus = EventBus::new();
        let rx = bus.subscribe();

        bus.publish(NodeEvent::BlockReorged {
            old_tip: "aaa".into(),
            new_tip: "bbb".into(),
        });

        let event = rx.recv_timeout(Duration::from_millis(100)).unwrap();
        match event {
            NodeEvent::BlockReorged { old_tip, new_tip } => {
                assert_eq!(old_tip, "aaa");
                assert_eq!(new_tip, "bbb");
            }
            _ => panic!("Expected BlockReorged"),
        }
    }

    #[test]
    fn disconnected_subscriber_is_removed() {
        let bus = EventBus::new();
        let _rx = bus.subscribe();
        assert_eq!(bus.subscriber_count(), 1);

        drop(_rx);
        bus.publish(NodeEvent::MiningStarted);
        assert_eq!(bus.subscriber_count(), 0);
    }

    #[tokio::test]
    async fn async_bridge_delivers_events() {
        let bus = EventBus::new();
        let mut rx = bus.subscribe_async(8);

        bus.publish(NodeEvent::BlockApplied {
            height: 7,
            hash: "deadbeef".into(),
        });
        bus.publish(NodeEvent::MiningFinished);

        let first = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("bridge timed out")
            .expect("bridge closed early");
        assert!(matches!(first, NodeEvent::BlockApplied { height: 7, .. }));

        let second = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("bridge timed out")
            .expect("bridge closed early");
        assert!(matches!(second, NodeEvent::MiningFinished));
    }

    #[tokio::test]
    async fn async_bridge_does_not_block_publish() {
        let bus = EventBus::new();
        // Subscriber that never reads: the bounded async channel fills up, but
        // publish() must still return promptly.
        let _rx = bus.subscribe_async(1);

        for i in 0..100u64 {
            bus.publish(NodeEvent::BlockApplied {
                height: i,
                hash: "x".into(),
            });
        }
    }
}
