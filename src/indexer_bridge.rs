//! S4-core-P07 node-side adapter: maps the monolith's `NodeEvent` stream into
//! indexer events and exposes the facade as an `IndexerChainView`.
//!
//! Also implements the net crate's `AcpActivitySink`, publishing accepted ACP
//! messages onto the same EventBus. Everything here is an edge adapter: no
//! consensus logic, no wall clock, no RNG.

use crate::blockchain::BlockchainFacade;
use crate::events::{EventBus, NodeEvent};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use strangecoin_core::types::Block;
use strangecoin_core::vm::Receipt;
use strangecoin_indexer::{
    AcpActivity, IndexerChainView, IndexerEvent, IndexerOptions, IndexerService, IndexerStore,
    LifecycleRecord,
};
use strangecoin_net::AcpActivitySink;
use tokio::sync::mpsc;

/// Read-only chain view over the node facade (O(1) persisted block lookups).
pub struct FacadeChainView {
    facade: Arc<BlockchainFacade>,
}

impl FacadeChainView {
    pub fn new(facade: Arc<BlockchainFacade>) -> Self {
        Self { facade }
    }
}

impl IndexerChainView for FacadeChainView {
    fn tip_height(&self) -> Option<u64> {
        self.facade.tip().map(|block| block.index)
    }

    fn block_at(&self, height: u64) -> Option<Block> {
        // Read the in-memory canonical chain rather than the persisted CF:
        // crafted/regtest blocks may not be flushed yet, and the indexer is
        // a derived-data consumer (O(n) here is not a consensus hot path).
        self.facade
            .chain_snapshot()
            .into_iter()
            .find(|block| block.index == height)
    }

    fn block_by_hash(&self, hash: &str) -> Option<Block> {
        self.facade.block_by_hash(hash)
    }

    fn tip_receipts(&self) -> Vec<Receipt> {
        self.facade.tip_receipts()
    }
}

/// Publishes accepted ACP messages to the node's EventBus. Non-blocking:
/// `EventBus::publish` uses `try_send` on unbounded channels.
#[derive(Clone)]
pub struct EventBusAcpSink {
    bus: Arc<EventBus>,
}

impl EventBusAcpSink {
    pub fn new(bus: Arc<EventBus>) -> Self {
        Self { bus }
    }
}

impl AcpActivitySink for EventBusAcpSink {
    fn on_accepted(&self, activity: &strangecoin_net::AcpActivity) {
        let kind = match activity.kind {
            strangecoin_net::AcpKind::Negotiate => "negotiate",
            strangecoin_net::AcpKind::Task => "task",
            strangecoin_net::AcpKind::Settle => "settle",
            strangecoin_net::AcpKind::Revoke => "revoke",
        };
        self.bus.publish(NodeEvent::AcpActivity {
            kind: kind.to_string(),
            sender: activity.sender.to_hex(),
            counterparty: activity.counterparty.to_hex(),
            nonce: activity.nonce,
            escrow_txid: activity.escrow_txid.map(hex::encode),
            height: activity.height,
            payload: activity.payload.clone(),
        });
    }
}

/// Bridge task: EventBus → bounded indexer channel. Subscribed **before** the
/// indexer service is spawned so no early block event is lost.
pub fn spawn_event_bridge(
    bus: Arc<EventBus>,
    shutdown: Arc<AtomicBool>,
) -> mpsc::Receiver<IndexerEvent> {
    let (tx, rx) = mpsc::channel(256);
    let mut source = bus.subscribe_async(256);
    tokio::spawn(async move {
        while !shutdown.load(Ordering::Relaxed) {
            let Some(event) = source.recv().await else {
                break;
            };
            let mapped = match event {
                NodeEvent::BlockApplied { height, hash } => {
                    Some(IndexerEvent::BlockApplied { height, hash })
                }
                NodeEvent::BlockReorged { old_tip, new_tip } => {
                    Some(IndexerEvent::BlockReorged { old_tip, new_tip })
                }
                NodeEvent::AcpActivity {
                    kind,
                    sender,
                    counterparty,
                    nonce,
                    escrow_txid,
                    height,
                    payload,
                } => Some(IndexerEvent::AcpActivity(AcpActivity {
                    kind,
                    sender,
                    counterparty,
                    nonce,
                    escrow_txid,
                    height,
                    payload,
                })),
                NodeEvent::AcpLifecycle {
                    agent_a,
                    agent_b,
                    task_hash,
                    state,
                    escrow_txid,
                    id_bytes,
                    deadline_block,
                    created_height,
                    updated_height,
                } => Some(IndexerEvent::Lifecycle(LifecycleRecord {
                    agent_a,
                    agent_b,
                    task_hash,
                    state,
                    escrow_txid,
                    id_bytes,
                    deadline_block,
                    created_height,
                    updated_height,
                })),
                _ => None,
            };
            if let Some(mapped) = mapped {
                if tx.send(mapped).await.is_err() {
                    break;
                }
            }
        }
    });
    rx
}

/// Open the indexer's separate database and bootstrap it from the chain.
pub fn open_indexer_store(path: &Path) -> Result<Arc<IndexerStore>, String> {
    let store = IndexerStore::open(path).map_err(|err| format!("cannot open indexer db: {err}"))?;
    Ok(Arc::new(store))
}

pub fn indexer_service(
    store: Arc<IndexerStore>,
    facade: Arc<BlockchainFacade>,
    events: mpsc::Receiver<IndexerEvent>,
    options: IndexerOptions,
    shutdown: Arc<AtomicBool>,
) -> IndexerService<FacadeChainView> {
    IndexerService::new(
        store,
        Arc::new(FacadeChainView::new(facade)),
        events,
        options,
        shutdown,
    )
}
