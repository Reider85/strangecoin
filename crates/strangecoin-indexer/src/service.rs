//! EventBus-driven ingestion, reorg rollback and idempotent reindex
//! (S4-core-P07). The indexer consumes an injected channel of `IndexerEvent`s —
//! the node bridges `NodeEvent` onto it — so this crate has no dependency on
//! the monolith or the network crate.
//!
//! Determinism: all ordering is by height / sequence, no wall clock, no RNG.
//! Reorg handling reuses the S3-P09 Phase A (delete) → Phase B (put) ordering
//! in one atomic batch.

use crate::chain::IndexerChainView;
use crate::model::*;
use crate::schema::*;
use crate::store::{IndexerError, IndexerStore, Result};
use crate::subgraph::SubgraphMappingFile;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use strangecoin_core::types::Transaction;
use strangecoin_storage::WriteBatchOp;
use tokio::sync::{broadcast, mpsc};
use tracing::{error, info, warn};

/// Node-originated events the indexer reacts to. Only chain-derived fields.
#[derive(Debug, Clone, PartialEq)]
pub enum IndexerEvent {
    BlockApplied {
        height: u64,
        hash: String,
    },
    BlockReorged {
        old_tip: String,
        new_tip: String,
    },
    AcpActivity(AcpActivity),
    /// S4-ui-P02: authoritative AI-P08 lifecycle state after a successful
    /// `AcpLifecycleStore::put` (including the height-driven timeout sweep).
    Lifecycle(LifecycleRecord),
    /// Broadcast-only form of a fully indexed activity row. GraphQL activity
    /// subscriptions emit this so live frames carry the same shape as queries.
    ActivityApplied(ActivityRecord),
}

/// An accepted ACP message exported by the net observer adapter.
#[derive(Debug, Clone, PartialEq)]
pub struct AcpActivity {
    /// `negotiate` / `task` / `settle` / `revoke` (lowercase wire kind).
    pub kind: String,
    pub sender: String,
    pub counterparty: String,
    pub nonce: u64,
    pub escrow_txid: Option<String>,
    /// Tip height at acceptance time (chain-derived, never wall clock).
    pub height: u64,
    /// Handler-verified canonical-JSON envelope; merged into `details` by the
    /// indexer (S4-ui-P02, ADR-0024 Amendment C). `None` only for legacy sinks.
    pub payload: Option<serde_json::Value>,
}

#[derive(Debug, Clone)]
pub struct IndexerOptions {
    /// Deployed BatchExecutor address; empty disables batch recognition.
    pub batch_executor: String,
    /// Hot-wallet addresses whose outgoing transfers are faucet fundings.
    pub faucet_addresses: Vec<String>,
    pub max_page: usize,
    /// Validated declarative mappings, in deterministic load order. Empty
    /// means the subgraph pipeline is off (BF-S4-P03).
    pub subgraph_mappings: Vec<SubgraphMappingFile>,
}

impl Default for IndexerOptions {
    fn default() -> Self {
        Self {
            batch_executor: String::new(),
            faucet_addresses: Vec::new(),
            max_page: 100,
            subgraph_mappings: Vec::new(),
        }
    }
}

pub struct IndexerService<V: IndexerChainView> {
    store: Arc<IndexerStore>,
    view: Arc<V>,
    events: mpsc::Receiver<IndexerEvent>,
    broadcaster: broadcast::Sender<IndexerEvent>,
    options: IndexerOptions,
    shutdown: Arc<AtomicBool>,
}

impl<V: IndexerChainView> IndexerService<V> {
    pub fn new(
        store: Arc<IndexerStore>,
        view: Arc<V>,
        events: mpsc::Receiver<IndexerEvent>,
        options: IndexerOptions,
        shutdown: Arc<AtomicBool>,
    ) -> Self {
        let (broadcaster, _) = broadcast::channel(256);
        Self {
            store,
            view,
            events,
            broadcaster,
            options,
            shutdown,
        }
    }

    /// Live event feed for GraphQL subscriptions (bounded; slow consumers
    /// get `Lagged` and are skipped — consensus is never blocked).
    pub fn subscribe(&self) -> broadcast::Receiver<IndexerEvent> {
        self.broadcaster.subscribe()
    }

    /// Sender handle for the GraphQL resolver context (each subscriber calls
    /// `subscribe()` on it, so no receiver is shared between connections).
    pub fn broadcast_sender(&self) -> broadcast::Sender<IndexerEvent> {
        self.broadcaster.clone()
    }

    pub fn store(&self) -> Arc<IndexerStore> {
        Arc::clone(&self.store)
    }

    /// Consume the event stream until the producer closes it or shutdown is
    /// signalled. Bootstrap is explicit — EventBus has no replay.
    pub async fn run(mut self) {
        while !self.shutdown.load(Ordering::Relaxed) {
            let Some(event) = self.events.recv().await else {
                break;
            };
            let applied = match self.apply(&event) {
                Ok(rows) => rows,
                Err(err) => {
                    error!(target: "indexer", %err, ?event, "index event rejected");
                    continue;
                }
            };
            let _ = self.broadcaster.send(event);
            for row in applied {
                let _ = self.broadcaster.send(IndexerEvent::ActivityApplied(row));
            }
        }
        info!(target: "indexer", "indexer event loop stopped");
    }

    fn apply(&self, event: &IndexerEvent) -> Result<Vec<ActivityRecord>> {
        match event {
            IndexerEvent::BlockApplied { height, hash } => self.index_block(*height, hash),
            IndexerEvent::BlockReorged { old_tip, new_tip } => {
                self.reorg(old_tip, new_tip)?;
                Ok(Vec::new())
            }
            IndexerEvent::AcpActivity(activity) => Ok(vec![self.index_acp_activity(activity)?]),
            IndexerEvent::Lifecycle(record) => {
                self.index_lifecycle(record)?;
                Ok(Vec::new())
            }
            // Broadcast-only; the row has already been persisted by the
            // originating event. Never re-apply or duplicate it.
            IndexerEvent::ActivityApplied(_) => Ok(Vec::new()),
        }
    }

    /// First run: replay the canonical chain into the index. One atomic batch
    /// per height keeps memory bounded and makes a crash resumable via cursor.
    pub fn bootstrap(&self) -> Result<()> {
        let tip = self.view.tip_height().unwrap_or(0);
        let start = match self.store.cursor() {
            Ok((height, _)) => height.saturating_add(1),
            Err(IndexerError::NoCursor) => 0,
            Err(err) => return Err(err),
        };
        for height in start..=tip {
            let Some(block) = self.view.block_at(height) else {
                warn!(target: "indexer", height, "bootstrap block missing; stopping");
                break;
            };
            let _ = self.index_block(height, &block.hash)?;
        }
        Ok(())
    }

    fn index_block(&self, height: u64, hash: &str) -> Result<Vec<ActivityRecord>> {
        let mut ops = Vec::new();
        let activities = self.collect_block_ops(height, hash, &mut ops)?;
        self.store.write_batch(ops)?;
        Ok(activities)
    }

    /// Build (but do not commit) every write for one block. Deleting the old
    /// rows first makes reindexing the same height idempotent.
    #[allow(clippy::too_many_arguments)]
    fn collect_block_ops(
        &self,
        height: u64,
        hash: &str,
        ops: &mut Vec<WriteBatchOp>,
    ) -> Result<Vec<ActivityRecord>> {
        let block = self.view.block_at(height).ok_or(IndexerError::Corrupt(
            "indexed height missing from chain view",
        ))?;
        if block.hash != hash || block.index != height {
            return Err(IndexerError::Corrupt("block hash/height mismatch"));
        }
        let mut activities = Vec::new();
        self.store.delete_height_ops(height, ops)?;
        ops.push(WriteBatchOp::Put {
            cf: strangecoin_storage::Cf::Blocks,
            key: block_key(height),
            value: serde_json::to_vec(&BlockRecord {
                height,
                hash: hash.to_string(),
                previous_hash: block.previous_hash.clone(),
                timestamp: block.timestamp,
                tx_count: block.transactions.len() as u32,
            })?,
        });
        ops.push(WriteBatchOp::Put {
            cf: strangecoin_storage::Cf::Blocks,
            key: block_hash_key(hash),
            value: height.to_be_bytes().to_vec(),
        });

        let mut seq = 0u32;
        let mut subgraph_seq = 0u32;
        for (index, tx) in block.transactions.iter().enumerate() {
            let mut row = TxRecord::from_transaction(height, index as u32, tx);
            let mut activity: Option<(String, String, String, serde_json::Value)> = None;
            if let Transaction::Call(call) = tx {
                if !self.options.batch_executor.is_empty() && call.to == self.options.batch_executor
                {
                    if let Ok(entries) = strangecoin_core::batch::decode_execute(&call.data) {
                        row.batch_entries = Some(entries.len() as u32);
                        activity = Some((
                            "batch".to_string(),
                            call.from.clone(),
                            String::new(),
                            serde_json::json!({
                                "txid": row.txid.clone(),
                                "entry_count": entries.len(),
                                "total_value": strangecoin_core::batch::total_value(&entries),
                            }),
                        ));
                    }
                }
            }
            if self.options.faucet_addresses.contains(&row.from) {
                activity = Some((
                    "faucet".to_string(),
                    row.to.clone(),
                    String::new(),
                    serde_json::json!({ "txid": row.txid.clone(), "amount": row.value }),
                ));
            }
            ops.push(WriteBatchOp::Put {
                cf: strangecoin_storage::Cf::Transactions,
                key: tx_key(height, index as u32),
                value: serde_json::to_vec(&row)?,
            });
            if let Ok(id) = hex::decode(&row.txid) {
                if let Ok(array) = <[u8; 32]>::try_from(id.as_slice()) {
                    let mut loc = height.to_be_bytes().to_vec();
                    loc.extend_from_slice(&encode_u32_be(index as u32));
                    ops.push(WriteBatchOp::Put {
                        cf: strangecoin_storage::Cf::Transactions,
                        key: tx_id_key(&array),
                        value: loc,
                    });
                }
            }
            if let Some((kind, agent, counterparty, details)) = activity {
                activities.push(self.activity_ops(
                    height,
                    &mut seq,
                    &kind,
                    &agent,
                    &counterparty,
                    None,
                    None,
                    details,
                    ops,
                )?);
            }
        }

        // Receipts are tip-only in the node schema (no receipts CF). Rows are
        // honest about that: historical events require an archive/index rebuild.
        let is_tip = self.view.tip_height() == Some(height);
        if is_tip {
            for receipt in self.view.tip_receipts() {
                if receipt.block_height != height {
                    continue;
                }
                for (log_index, log) in receipt.logs.iter().enumerate() {
                    ops.push(WriteBatchOp::Put {
                        cf: strangecoin_storage::Cf::Transactions,
                        key: event_key(height, receipt.tx_index, log_index as u32),
                        value: serde_json::to_vec(&EventRecord {
                            height,
                            tx_index: receipt.tx_index,
                            log_index: log_index as u32,
                            address: log.address.clone(),
                            topic0: log.topics.first().map(hex::encode).unwrap_or_default(),
                            data_hex: hex::encode(&log.data),
                            topics: log
                                .topics
                                .iter()
                                .map(|topic| format!("0x{}", hex::encode(topic)))
                                .collect(),
                            txid: format!("0x{}", hex::encode(receipt.txid)),
                        })?,
                    });

                    // BF-S4-P03: declarative mapping of this log, if any.
                    // `transform` only reads the log and sorted mapping
                    // fields — no clock/RNG/arbitrary code (V-21).
                    let topic0 = log.topics.first().map(hex::encode).unwrap_or_default();
                    let mapped = self.options.subgraph_mappings.iter().find_map(|mapping| {
                        mapping.transform(&log.address, &topic0, &log.topics, &log.data)
                    });
                    if let Some((entity, data)) = mapped {
                        let row = SubgraphEntityRecord {
                            entity: entity.clone(),
                            height,
                            seq: subgraph_seq,
                            data,
                        };
                        let primary = subgraph_entity_key(&entity, height, subgraph_seq);
                        ops.push(WriteBatchOp::Put {
                            cf: strangecoin_storage::Cf::State,
                            key: primary.clone(),
                            value: serde_json::to_vec(&row)?,
                        });
                        ops.push(WriteBatchOp::Put {
                            cf: strangecoin_storage::Cf::State,
                            key: subgraph_height_key(&entity, height, subgraph_seq),
                            value: primary,
                        });
                        subgraph_seq = subgraph_seq.saturating_add(1);
                    }
                }
            }
        }

        ops.push(WriteBatchOp::Put {
            cf: strangecoin_storage::Cf::Meta,
            key: cursor_key(),
            value: encode_cursor(height, hash),
        });
        Ok(activities)
    }

    #[allow(clippy::too_many_arguments)]
    fn activity_ops(
        &self,
        height: u64,
        seq: &mut u32,
        kind: &str,
        agent_id: &str,
        counterparty: &str,
        txid: Option<String>,
        escrow_txid: Option<String>,
        details: serde_json::Value,
        ops: &mut Vec<WriteBatchOp>,
    ) -> Result<ActivityRecord> {
        let seq_value = *seq;
        *seq = seq.saturating_add(1);
        let mut digest = blake3::Hasher::new();
        digest.update(kind.as_bytes());
        digest.update(b"|");
        digest.update(agent_id.as_bytes());
        digest.update(b"|");
        digest.update(counterparty.as_bytes());
        digest.update(b"|");
        digest.update(&height.to_be_bytes());
        digest.update(b"|");
        digest.update(&seq_value.to_be_bytes());
        let id = digest.finalize().to_hex().to_string();
        let row = ActivityRecord {
            id,
            height,
            seq: seq_value,
            kind: kind.to_string(),
            agent_id: agent_id.to_string(),
            counterparty: counterparty.to_string(),
            txid,
            escrow_txid,
            details,
        };
        let bytes = serde_json::to_vec(&row)?;
        ops.push(WriteBatchOp::Put {
            cf: strangecoin_storage::Cf::State,
            key: activity_key(height, seq_value),
            value: bytes.clone(),
        });
        ops.push(WriteBatchOp::Put {
            cf: strangecoin_storage::Cf::State,
            key: activity_agent_key(agent_id, height, seq_value),
            value: bytes,
        });
        Ok(row)
    }

    fn index_acp_activity(&self, activity: &AcpActivity) -> Result<ActivityRecord> {
        let mut ops = Vec::new();
        let mut seq = self.store.activities_at(activity.height)?.len() as u32;
        let mut details = serde_json::json!({ "nonce": activity.nonce });
        if let (Some(fields), Some(payload)) = (
            details.as_object_mut(),
            activity.payload.as_ref().and_then(|p| p.as_object()),
        ) {
            for (key, value) in payload {
                fields.insert(key.clone(), value.clone());
            }
        }
        let row = self.activity_ops(
            activity.height,
            &mut seq,
            &format!("acp_{}", activity.kind),
            &activity.sender,
            &activity.counterparty,
            None,
            activity.escrow_txid.clone(),
            details,
            &mut ops,
        )?;
        self.store.write_batch(ops)?;
        Ok(row)
    }

    /// One atomic batch: lifecycle record + escrow-txid reverse index.
    /// Mirrors the node's `MetaLifecycleStore::put` semantics (task-keyed,
    /// no reorg revert — ADR-0024 Amendment C).
    fn index_lifecycle(&self, record: &LifecycleRecord) -> Result<()> {
        let mut ops = vec![WriteBatchOp::Put {
            cf: strangecoin_storage::Cf::State,
            key: escrow_lifecycle_key(&record.task_hash),
            value: serde_json::to_vec(record)?,
        }];
        if let Some(escrow_txid) = &record.escrow_txid {
            ops.push(WriteBatchOp::Put {
                cf: strangecoin_storage::Cf::State,
                key: escrow_by_txid_key(escrow_txid),
                value: record.task_hash.as_bytes().to_vec(),
            });
        }
        self.store.write_batch(ops)
    }

    /// Roll back the superseded tail (Phase A) and rebuild the new one
    /// (Phase B) in one atomic batch — the S3-P09 reorg contract.
    fn reorg(&self, old_tip: &str, new_tip: &str) -> Result<()> {
        let old_height = self.store.block_height_by_hash(old_tip)?;
        let new_height = self
            .view
            .block_by_hash(new_tip)
            .map(|block| block.index)
            .or_else(|| self.store.block_height_by_hash(new_tip).ok().flatten())
            .or_else(|| self.view.tip_height())
            .unwrap_or(0);
        let view_tip = self.view.tip_height().unwrap_or(new_height);
        let old_height = old_height.unwrap_or(view_tip);

        let mut common = None;
        for height in (0..=old_height.min(new_height).min(view_tip)).rev() {
            let indexed = self.store.block(height)?;
            let canonical = self.view.block_at(height);
            if let (Some(indexed), Some(canonical)) = (indexed, canonical) {
                if indexed.hash == canonical.hash {
                    common = Some(height);
                    break;
                }
            }
        }
        let common = common.unwrap_or(0);
        let mut ops = Vec::new();
        for height in (common + 1..=old_height).rev() {
            self.store.delete_height_ops(height, &mut ops)?;
        }
        for height in common + 1..=new_height {
            let Some(block) = self.view.block_at(height) else {
                warn!(target: "indexer", height, "reorg tail missing; partial reindex");
                break;
            };
            self.collect_block_ops(height, &block.hash, &mut ops)?;
        }
        ops.push(WriteBatchOp::Put {
            cf: strangecoin_storage::Cf::Meta,
            key: cursor_key(),
            value: encode_cursor(new_height, new_tip),
        });
        self.store.write_batch(ops)
    }
}
