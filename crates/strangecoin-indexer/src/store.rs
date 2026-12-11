//! Indexer store: normalized rows in a separate RocksDB (ADR-0024 Amendment B).
//!
//! Every mutation goes through one atomic `write_batch` from [`crate::service`];
//! reads are point-gets or sorted prefix scans. The store never consults a
//! clock or RNG.

use crate::model::{
    ActivityRecord, BlockRecord, EventRecord, LifecycleRecord, SubgraphEntityRecord, TxRecord,
};
use crate::schema::*;
use std::path::Path;
use std::sync::Arc;
use strangecoin_api::{
    ActivityIndex, ActivityQuery, EventLogIndex, EventPage, EventQuery, IndexedLog,
};
use strangecoin_storage::{Cf, RocksDbEngine, StorageEngine, StorageError, WriteBatchOp};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum IndexerError {
    #[error("indexer storage: {0}")]
    Storage(#[from] StorageError),
    #[error("indexer record codec: {0}")]
    Codec(#[from] serde_json::Error),
    #[error("corrupt indexer row: {0}")]
    Corrupt(&'static str),
    #[error("indexer has no cursor; bootstrap from the chain first")]
    NoCursor,
    #[error(
        "indexer format version {found}, expected {expected}; regenerate the derived indexer DB"
    )]
    FormatVersion { found: u32, expected: u32 },
}

pub type Result<T> = std::result::Result<T, IndexerError>;

#[derive(Clone)]
pub struct IndexerStore {
    engine: Arc<dyn StorageEngine>,
}

impl std::fmt::Debug for IndexerStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("IndexerStore")
    }
}

impl IndexerStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let store = Self::from_engine(Arc::new(RocksDbEngine::open(path)?));
        match store.format_version()? {
            Some(INDEXER_FORMAT_VERSION) => {}
            Some(found) => {
                return Err(IndexerError::FormatVersion {
                    found,
                    expected: INDEXER_FORMAT_VERSION,
                })
            }
            None => store.write_batch(vec![WriteBatchOp::Put {
                cf: Cf::Meta,
                key: format_version_key(),
                value: INDEXER_FORMAT_VERSION.to_be_bytes().to_vec(),
            }])?,
        }
        Ok(store)
    }

    pub fn from_engine(engine: Arc<dyn StorageEngine>) -> Self {
        Self { engine }
    }

    pub fn engine(&self) -> Arc<dyn StorageEngine> {
        Arc::clone(&self.engine)
    }

    pub fn write_batch(&self, ops: Vec<WriteBatchOp>) -> Result<()> {
        self.engine.write_batch(ops)?;
        self.engine.flush()?;
        Ok(())
    }

    pub fn flush(&self) -> Result<()> {
        Ok(self.engine.flush()?)
    }

    fn get<T: serde::de::DeserializeOwned>(&self, cf: Cf, key: &[u8]) -> Result<Option<T>> {
        match self.engine.get(cf, key)? {
            Some(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
            None => Ok(None),
        }
    }

    pub fn block(&self, height: u64) -> Result<Option<BlockRecord>> {
        self.get(Cf::Blocks, &block_key(height))
    }

    pub fn block_height_by_hash(&self, hash: &str) -> Result<Option<u64>> {
        match self.engine.get(Cf::Blocks, &block_hash_key(hash))? {
            Some(bytes) => value_as_u64(&bytes)
                .map(Some)
                .ok_or(IndexerError::Corrupt("block hash index")),
            None => Ok(None),
        }
    }

    pub fn tx(&self, height: u64, index: u32) -> Result<Option<TxRecord>> {
        self.get(Cf::Transactions, &tx_key(height, index))
    }

    pub fn tx_by_id(&self, txid_hex: &str) -> Result<Option<TxRecord>> {
        let bytes = hex::decode(txid_hex).map_err(|_| IndexerError::Corrupt("txid hex"))?;
        let array: [u8; 32] = bytes
            .try_into()
            .map_err(|_| IndexerError::Corrupt("txid length"))?;
        match self.engine.get(Cf::Transactions, &tx_id_key(&array))? {
            Some(loc) => {
                let height = value_as_u64(&loc[..8]).ok_or(IndexerError::Corrupt("tx id index"))?;
                let index = decode_u32_be(&loc[8..]).ok_or(IndexerError::Corrupt("tx id index"))?;
                self.tx(height, index)
            }
            None => Ok(None),
        }
    }

    pub fn events_at(&self, height: u64) -> Result<Vec<EventRecord>> {
        self.scan_values(Cf::Transactions, &event_height_prefix(height))
    }

    pub fn txs_at(&self, height: u64) -> Result<Vec<TxRecord>> {
        self.scan_values(Cf::Transactions, &tx_height_prefix(height))
    }

    pub fn activities_at(&self, height: u64) -> Result<Vec<ActivityRecord>> {
        self.scan_values(Cf::State, &activity_height_prefix(height))
    }

    pub fn blocks_all(&self) -> Result<Vec<BlockRecord>> {
        self.scan_values(Cf::Blocks, &[IndexPrefix::Block.byte()])
    }

    pub fn txs_all(&self) -> Result<Vec<TxRecord>> {
        self.scan_values(Cf::Transactions, &[IndexPrefix::TxByHeight.byte()])
    }

    pub fn events_all(&self) -> Result<Vec<EventRecord>> {
        self.scan_values(Cf::Transactions, &[IndexPrefix::Event.byte()])
    }

    /// Rows for one entity, in `(height, seq)` order (key order is numeric).
    pub fn subgraph_entities(&self, entity: &str) -> Result<Vec<SubgraphEntityRecord>> {
        self.scan_values(Cf::State, &subgraph_entity_prefix(entity))
    }

    /// All subgraph rows, sorted by entity then `(height, seq)`.
    pub fn subgraph_entities_all(&self) -> Result<Vec<SubgraphEntityRecord>> {
        self.scan_values(Cf::State, &[IndexPrefix::SubgraphEntity.byte()])
    }

    fn scan_values<T: serde::de::DeserializeOwned>(&self, cf: Cf, prefix: &[u8]) -> Result<Vec<T>> {
        self.engine
            .iterate_prefix(cf, prefix)?
            .into_iter()
            .map(|(_, value)| serde_json::from_slice(&value).map_err(IndexerError::Codec))
            .collect()
    }

    pub fn cursor(&self) -> Result<(u64, String)> {
        self.engine
            .get(Cf::Meta, &cursor_key())?
            .and_then(|v| decode_cursor(&v))
            .ok_or(IndexerError::NoCursor)
    }

    pub fn format_version(&self) -> Result<Option<u32>> {
        match self.engine.get(Cf::Meta, &format_version_key())? {
            Some(bytes) => decode_u32_be(&bytes)
                .ok_or(IndexerError::Corrupt("indexer.format_version"))
                .map(Some),
            None => Ok(None),
        }
    }

    /// Phase A of a reorg (S3-P09 pattern): delete every derived row belonging
    /// to `height`, including secondary indexes. Subgraph rows are found via
    /// the height-first `SubgraphEntityByHeight` key, whose value is the
    /// primary `SubgraphEntity` key (BF-S4-P03). One shared batch; the caller
    /// supplies Phase B puts afterwards.
    pub fn delete_height_ops(&self, height: u64, ops: &mut Vec<WriteBatchOp>) -> Result<()> {
        if let Some(old) = self.block(height)? {
            ops.push(WriteBatchOp::Delete {
                cf: Cf::Blocks,
                key: block_hash_key(&old.hash),
            });
        }
        for (cf, prefix) in [
            (Cf::Blocks, block_key(height)),
            (Cf::Transactions, tx_height_prefix(height)),
            (Cf::Transactions, event_height_prefix(height)),
            (Cf::State, activity_height_prefix(height)),
            (Cf::State, subgraph_height_prefix(height)),
        ] {
            for (key, value) in self.engine.iterate_prefix(cf, &prefix)? {
                ops.push(WriteBatchOp::Delete {
                    cf,
                    key: key.clone(),
                });
                // Secondary tx-id index: recover the txid from the row before
                // deleting it, so point lookups cannot leave a dangling entry.
                if cf == Cf::Transactions && prefix[0] == IndexPrefix::TxByHeight.byte() {
                    if let Ok(row) = serde_json::from_slice::<TxRecord>(&value) {
                        if let Ok(id) = hex::decode(&row.txid) {
                            if let Ok(hash) = <[u8; 32]>::try_from(id.as_slice()) {
                                ops.push(WriteBatchOp::Delete {
                                    cf: Cf::Transactions,
                                    key: tx_id_key(&hash),
                                });
                            }
                        }
                    }
                }
                // Activity rows carry an agent-id secondary index.
                if cf == Cf::State && prefix[0] == IndexPrefix::ActivityByHeight.byte() {
                    if let Ok(row) = serde_json::from_slice::<ActivityRecord>(&value) {
                        ops.push(WriteBatchOp::Delete {
                            cf: Cf::State,
                            key: activity_agent_key(&row.agent_id, row.height, row.seq),
                        });
                    }
                }
                // Subgraph sweep rows point at the entity-first primary key.
                if cf == Cf::State && prefix[0] == IndexPrefix::SubgraphEntityByHeight.byte() {
                    ops.push(WriteBatchOp::Delete {
                        cf: Cf::State,
                        key: value.clone(),
                    });
                }
            }
        }
        Ok(())
    }
}

/// Activity data source used by `agent_getActivity` (S4-core-P07).
#[derive(Clone)]
pub struct IndexerActivityClient {
    pub store: Arc<IndexerStore>,
}

fn activity_matches(row: &ActivityRecord, query: &ActivityQuery) -> bool {
    query
        .agent_id
        .as_ref()
        .is_none_or(|id| id == &row.agent_id || id == &row.counterparty)
        && query
            .counterparty
            .as_ref()
            .is_none_or(|id| id == &row.counterparty || id == &row.agent_id)
        && query.kind.as_ref().is_none_or(|kind| kind == &row.kind)
        && query.from_height.is_none_or(|h| row.height >= h)
        && query.to_height.is_none_or(|h| row.height <= h)
}

impl ActivityIndex for IndexerActivityClient {
    fn activities(
        &self,
        query: &ActivityQuery,
    ) -> std::result::Result<Vec<ActivityRecord>, String> {
        let mut rows: Vec<ActivityRecord> = self
            .store
            .activities_all()
            .map_err(|err| format!("indexer read failed: {err}"))?;
        rows.retain(|row| activity_matches(row, query));
        rows.sort_by(|a, b| b.height.cmp(&a.height).then_with(|| a.id.cmp(&b.id)));
        let limit = if query.limit == 0 { 50 } else { query.limit };
        rows.truncate(limit);
        Ok(rows)
    }

    fn count(&self, query: &ActivityQuery) -> std::result::Result<usize, String> {
        Ok(self
            .store
            .activities_all()
            .map_err(|err| format!("indexer read failed: {err}"))?
            .iter()
            .filter(|row| activity_matches(row, query))
            .count())
    }
}

/// Event-log data source used by explorer `/api/v1/events` (BF-S4-P01).
///
/// Reads the index rows written while each block was adopted; the coverage
/// envelope is derived from the oldest row and the indexer cursor, so the
/// explorer can state exactly how far back its history goes. No clock/RNG.
#[derive(Clone)]
pub struct IndexerEventClient {
    pub store: Arc<IndexerStore>,
}

impl EventLogIndex for IndexerEventClient {
    fn events(&self, query: &EventQuery) -> std::result::Result<EventPage, String> {
        let mut rows: Vec<EventRecord> = self
            .store
            .events_all()
            .map_err(|err| format!("indexer event read failed: {err}"))?;
        let available_from = rows.first().map(|row| row.height);
        let indexed_through = self.store.cursor().ok().map(|(height, _)| height);
        let wanted_topic = query.topic.map(|topic| format!("0x{}", hex::encode(topic)));
        rows.retain(|row| {
            query.from_height.is_none_or(|h| row.height >= h)
                && query.to_height.is_none_or(|h| row.height <= h)
                && query
                    .contract
                    .as_ref()
                    .is_none_or(|address| address == &row.address)
                && wanted_topic.as_ref().is_none_or(|topic| {
                    row.topics.iter().any(|t| t == topic) || format!("0x{}", row.topic0) == *topic
                })
        });
        rows.sort_by(|a, b| {
            a.height
                .cmp(&b.height)
                .then_with(|| a.tx_index.cmp(&b.tx_index))
                .then_with(|| a.log_index.cmp(&b.log_index))
        });
        if query.limit > 0 {
            rows.truncate(query.limit);
        }
        let logs = rows
            .into_iter()
            .map(|row| {
                let topics = if row.topics.is_empty() {
                    vec![format!("0x{}", row.topic0)]
                } else {
                    row.topics
                };
                IndexedLog {
                    height: row.height,
                    tx_index: row.tx_index,
                    log_index: row.log_index,
                    address: row.address,
                    topics,
                    data: format!("0x{}", row.data_hex),
                    tx_hash: row.txid,
                }
            })
            .collect();
        Ok(EventPage {
            logs,
            available_from,
            indexed_through,
        })
    }
}

impl IndexerStore {
    pub fn activities_all(&self) -> Result<Vec<ActivityRecord>> {
        self.scan_values(Cf::State, &[IndexPrefix::ActivityByHeight.byte()])
    }

    /// All projected AI-P08 lifecycle records, sorted by task hash (V-21).
    pub fn lifecycles_all(&self) -> Result<Vec<LifecycleRecord>> {
        self.scan_values(Cf::State, &escrow_lifecycle_prefix())
    }

    /// O(1) reverse lookup: escrow txid → task record.
    pub fn lifecycle_by_txid(&self, escrow_txid: &str) -> Result<Option<LifecycleRecord>> {
        let task_hash = match self
            .engine
            .get(Cf::State, &escrow_by_txid_key(escrow_txid))?
        {
            Some(bytes) => String::from_utf8(bytes)
                .map_err(|_| IndexerError::Corrupt("escrow by-txid index"))?,
            None => return Ok(None),
        };
        self.get(Cf::State, &escrow_lifecycle_key(&task_hash))
    }
}
