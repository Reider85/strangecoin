//! GraphQL query + subscription surface (S4-core-P07).
//!
//! Queries are pure functions of the index rows; every list is height-sorted
//! and page-capped. Subscriptions are fed by a bounded broadcast of the
//! already-applied index events — slow consumers are skipped, never blocking
//! the ingestion task (V-21 / V-44 pattern).

use crate::model::{ActivityIndex, ActivityQuery};
use crate::service::IndexerEvent;
use crate::store::IndexerStore;
use async_graphql::futures_util::StreamExt as FuturesStreamExt;
use async_graphql::{Context, EmptyMutation, Object, Schema, SimpleObject, Subscription};
use async_graphql_axum::{GraphQLRequest, GraphQLResponse, GraphQLSubscription};
use axum::{extract::State, routing::post, Router};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::time::{sleep, Duration};
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::Stream;

/// Data shared by every query/subscription resolver.
pub struct IndexerSchemaData {
    pub store: Arc<IndexerStore>,
    pub events: tokio::sync::broadcast::Sender<IndexerEvent>,
    pub max_page: usize,
}

pub type IndexerSchema = Schema<QueryRoot, EmptyMutation, SubscriptionRoot>;

pub fn schema(data: IndexerSchemaData) -> IndexerSchema {
    Schema::build(QueryRoot, EmptyMutation, SubscriptionRoot)
        .data(data)
        .finish()
}

#[derive(SimpleObject, Debug)]
pub struct BlockGql {
    pub height: u64,
    pub hash: String,
    pub previous_hash: String,
    pub timestamp: u64,
    pub tx_count: u32,
}

impl From<crate::model::BlockRecord> for BlockGql {
    fn from(row: crate::model::BlockRecord) -> Self {
        Self {
            height: row.height,
            hash: row.hash,
            previous_hash: row.previous_hash,
            timestamp: row.timestamp,
            tx_count: row.tx_count,
        }
    }
}

#[derive(SimpleObject, Debug)]
pub struct TxGql {
    pub height: u64,
    pub index: u32,
    pub txid: String,
    pub kind: String,
    pub from: String,
    pub to: String,
    pub value: u64,
    pub batch_entries: Option<u32>,
}

impl From<crate::model::TxRecord> for TxGql {
    fn from(row: crate::model::TxRecord) -> Self {
        Self {
            height: row.height,
            index: row.index,
            txid: row.txid,
            kind: row.kind,
            from: row.from,
            to: row.to,
            value: row.value,
            batch_entries: row.batch_entries,
        }
    }
}

#[derive(SimpleObject, Debug)]
pub struct EventGql {
    pub height: u64,
    pub tx_index: u32,
    pub log_index: u32,
    pub address: String,
    pub topic0: String,
    pub data_hex: String,
}

impl From<crate::model::EventRecord> for EventGql {
    fn from(row: crate::model::EventRecord) -> Self {
        Self {
            height: row.height,
            tx_index: row.tx_index,
            log_index: row.log_index,
            address: row.address,
            topic0: row.topic0,
            data_hex: row.data_hex,
        }
    }
}

/// Declarative subgraph row (BF-S4-P03): JSON data is an arbitrary mapping
/// result but height/seq/entity are chain-derived, deterministic fields.
#[derive(SimpleObject, Debug)]
pub struct SubgraphEntityGql {
    pub entity: String,
    pub height: u64,
    pub seq: u32,
    pub data: async_graphql::Json<serde_json::Value>,
}

impl From<crate::model::SubgraphEntityRecord> for SubgraphEntityGql {
    fn from(row: crate::model::SubgraphEntityRecord) -> Self {
        Self {
            entity: row.entity,
            height: row.height,
            seq: row.seq,
            data: async_graphql::Json(row.data),
        }
    }
}

#[derive(SimpleObject, Debug)]
pub struct ActivityGql {
    pub id: String,
    pub height: u64,
    pub seq: u32,
    pub kind: String,
    pub agent_id: String,
    pub counterparty: String,
    pub txid: Option<String>,
    pub escrow_txid: Option<String>,
    pub details: async_graphql::Json<serde_json::Value>,
}

impl From<crate::model::ActivityRecord> for ActivityGql {
    fn from(row: crate::model::ActivityRecord) -> Self {
        Self {
            id: row.id,
            height: row.height,
            seq: row.seq,
            kind: row.kind,
            agent_id: row.agent_id,
            counterparty: row.counterparty,
            txid: row.txid,
            escrow_txid: row.escrow_txid,
            details: async_graphql::Json(row.details),
        }
    }
}

#[derive(SimpleObject, Debug)]
pub struct EscrowLifecycleGql {
    pub agent_a: String,
    pub agent_b: String,
    pub task_hash: String,
    /// `Negotiated` / `Tasked` / `Settled` / `Revoked` / `Timeout`.
    pub state: String,
    pub escrow_txid: Option<String>,
    pub id_bytes: Option<String>,
    pub deadline_block: u64,
    pub created_height: u64,
    pub updated_height: u64,
}

impl From<crate::model::LifecycleRecord> for EscrowLifecycleGql {
    fn from(row: crate::model::LifecycleRecord) -> Self {
        Self {
            agent_a: row.agent_a,
            agent_b: row.agent_b,
            task_hash: row.task_hash,
            state: row.state,
            escrow_txid: row.escrow_txid,
            id_bytes: row.id_bytes,
            deadline_block: row.deadline_block,
            created_height: row.created_height,
            updated_height: row.updated_height,
        }
    }
}

fn cap(limit: Option<u32>, max: usize) -> usize {
    limit.unwrap_or(max as u32).clamp(1, max as u32) as usize
}

fn gql_err(err: impl std::fmt::Display) -> async_graphql::Error {
    async_graphql::Error::new(err.to_string())
}

pub struct QueryRoot;

#[Object]
impl QueryRoot {
    async fn blocks(
        &self,
        ctx: &Context<'_>,
        from_height: Option<u64>,
        to_height: Option<u64>,
        limit: Option<u32>,
    ) -> async_graphql::Result<Vec<BlockGql>> {
        let data = ctx.data_unchecked::<IndexerSchemaData>();
        let mut rows = data.store.blocks_all().map_err(gql_err)?;
        rows.retain(|row| {
            from_height.is_none_or(|h| row.height >= h) && to_height.is_none_or(|h| row.height <= h)
        });
        rows.sort_by_key(|row| std::cmp::Reverse(row.height));
        rows.truncate(cap(limit, data.max_page));
        Ok(rows.into_iter().map(BlockGql::from).collect())
    }

    async fn txs(
        &self,
        ctx: &Context<'_>,
        from_height: Option<u64>,
        to_height: Option<u64>,
        limit: Option<u32>,
    ) -> async_graphql::Result<Vec<TxGql>> {
        let data = ctx.data_unchecked::<IndexerSchemaData>();
        let mut rows = data.store.txs_all().map_err(gql_err)?;
        rows.retain(|row| {
            from_height.is_none_or(|h| row.height >= h) && to_height.is_none_or(|h| row.height <= h)
        });
        rows.sort_by_key(|row| std::cmp::Reverse((row.height, row.index)));
        rows.truncate(cap(limit, data.max_page));
        Ok(rows
            .into_iter()
            .map(<TxGql as From<crate::model::TxRecord>>::from)
            .collect())
    }

    async fn events(
        &self,
        ctx: &Context<'_>,
        from_height: Option<u64>,
        to_height: Option<u64>,
        limit: Option<u32>,
    ) -> async_graphql::Result<Vec<EventGql>> {
        let data = ctx.data_unchecked::<IndexerSchemaData>();
        let mut rows = data.store.events_all().map_err(gql_err)?;
        rows.retain(|row| {
            from_height.is_none_or(|h| row.height >= h) && to_height.is_none_or(|h| row.height <= h)
        });
        rows.sort_by(|a, b| {
            (b.height, b.tx_index, b.log_index).cmp(&(a.height, a.tx_index, a.log_index))
        });
        rows.truncate(cap(limit, data.max_page));
        Ok(rows.into_iter().map(EventGql::from).collect())
    }

    /// `subgraphEntities` (BF-S4-P03): rows from declarative mappings only.
    /// `entity` is the mapping's target entity name; `first` is page-capped
    /// like every other list. No arbitrary JSON filter is accepted.
    async fn subgraph_entities(
        &self,
        ctx: &Context<'_>,
        entity: Option<String>,
        from_height: Option<u64>,
        to_height: Option<u64>,
        first: Option<u32>,
    ) -> async_graphql::Result<Vec<SubgraphEntityGql>> {
        let data = ctx.data_unchecked::<IndexerSchemaData>();
        let mut rows = data.store.subgraph_entities_all().map_err(gql_err)?;
        rows.retain(|row| {
            entity.as_ref().is_none_or(|entity| entity == &row.entity)
                && from_height.is_none_or(|h| row.height >= h)
                && to_height.is_none_or(|h| row.height <= h)
        });
        rows.sort_by(|a, b| {
            b.height
                .cmp(&a.height)
                .then_with(|| a.entity.cmp(&b.entity))
                .then_with(|| b.seq.cmp(&a.seq))
        });
        rows.truncate(cap(first, data.max_page));
        Ok(rows.into_iter().map(SubgraphEntityGql::from).collect())
    }

    #[allow(clippy::too_many_arguments)]
    async fn agent_activity(
        &self,
        ctx: &Context<'_>,
        agent_id: Option<String>,
        counterparty: Option<String>,
        kind: Option<String>,
        from_height: Option<u64>,
        to_height: Option<u64>,
        limit: Option<u32>,
    ) -> async_graphql::Result<Vec<ActivityGql>> {
        let data = ctx.data_unchecked::<IndexerSchemaData>();
        let client = crate::store::IndexerActivityClient {
            store: Arc::clone(&data.store),
        };
        let query = ActivityQuery {
            agent_id,
            counterparty,
            kind,
            from_height,
            to_height,
            limit: cap(limit, data.max_page),
        };
        let rows = client.activities(&query).map_err(gql_err)?;
        Ok(rows.into_iter().map(ActivityGql::from).collect())
    }

    /// S4-ui-P02 (ADR-0024 Amendment C): authoritative AI-P08 lifecycle
    /// states projected from `NodeEvent::AcpLifecycle`, including `Timeout`
    /// produced by the height-driven sweep.
    #[allow(clippy::too_many_arguments)]
    async fn escrow_lifecycle(
        &self,
        ctx: &Context<'_>,
        agent_a: Option<String>,
        agent_b: Option<String>,
        escrow_txid: Option<String>,
        state: Option<String>,
        from_height: Option<u64>,
        to_height: Option<u64>,
        limit: Option<u32>,
    ) -> async_graphql::Result<Vec<EscrowLifecycleGql>> {
        let data = ctx.data_unchecked::<IndexerSchemaData>();
        let mut rows = data.store.lifecycles_all().map_err(gql_err)?;
        rows.retain(|row| {
            agent_a
                .as_ref()
                .is_none_or(|id| id == &row.agent_a || id == &row.agent_b)
                && agent_b
                    .as_ref()
                    .is_none_or(|id| id == &row.agent_b || id == &row.agent_a)
                && escrow_txid
                    .as_ref()
                    .is_none_or(|txid| row.escrow_txid.as_ref() == Some(txid))
                && state.as_ref().is_none_or(|state| state == &row.state)
                && from_height.is_none_or(|h| row.updated_height >= h)
                && to_height.is_none_or(|h| row.updated_height <= h)
        });
        rows.sort_by(|a, b| {
            b.updated_height
                .cmp(&a.updated_height)
                .then_with(|| a.task_hash.cmp(&b.task_hash))
        });
        rows.truncate(cap(limit, data.max_page));
        Ok(rows.into_iter().map(EscrowLifecycleGql::from).collect())
    }
}

#[derive(SimpleObject, Debug)]
pub struct NewHeadGql {
    pub height: u64,
    pub hash: String,
}

/// Live activity frames carry the same full row as `agentActivity` queries;
/// older clients that asked for `{height kind}` keep working.
pub type ActivityEventGql = ActivityGql;

pub struct SubscriptionRoot;

#[Subscription]
impl SubscriptionRoot {
    async fn new_heads(&self, ctx: &Context<'_>) -> impl Stream<Item = NewHeadGql> {
        let data = ctx.data_unchecked::<IndexerSchemaData>();
        FuturesStreamExt::filter_map(
            BroadcastStream::new(data.events.subscribe()),
            |item| async move {
                match item.ok()? {
                    IndexerEvent::BlockApplied { height, hash } => {
                        Some(NewHeadGql { height, hash })
                    }
                    _ => None,
                }
            },
        )
    }

    async fn agent_activity(&self, ctx: &Context<'_>) -> impl Stream<Item = ActivityEventGql> {
        let data = ctx.data_unchecked::<IndexerSchemaData>();
        FuturesStreamExt::filter_map(
            BroadcastStream::new(data.events.subscribe()),
            |item| async move {
                match item.ok()? {
                    IndexerEvent::ActivityApplied(row) => Some(ActivityGql::from(row)),
                    _ => None,
                }
            },
        )
    }

    /// Authoritative lifecycle frames: emitted on every persisted transition,
    /// including the height-driven `Timeout` sweep (AI-P08).
    async fn escrow_lifecycle_updates(
        &self,
        ctx: &Context<'_>,
    ) -> impl Stream<Item = EscrowLifecycleGql> {
        let data = ctx.data_unchecked::<IndexerSchemaData>();
        FuturesStreamExt::filter_map(
            BroadcastStream::new(data.events.subscribe()),
            |item| async move {
                match item.ok()? {
                    IndexerEvent::Lifecycle(row) => Some(EscrowLifecycleGql::from(row)),
                    _ => None,
                }
            },
        )
    }
}

async fn graphql_handler(
    State(schema): State<IndexerSchema>,
    req: GraphQLRequest,
) -> GraphQLResponse {
    schema.execute(req.into_inner()).await.into()
}

/// Opt-in HTTP query + WS subscription listener (loopback only).
pub async fn serve(
    schema: IndexerSchema,
    addr: SocketAddr,
    shutdown: Arc<AtomicBool>,
) -> std::io::Result<()> {
    let listener = TcpListener::bind(addr).await?;
    let app = Router::new()
        .route("/graphql", post(graphql_handler).with_state(schema.clone()))
        .route_service("/graphql/ws", GraphQLSubscription::new(schema));
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            while !shutdown.load(Ordering::Relaxed) {
                sleep(Duration::from_millis(100)).await;
            }
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ActivityRecord, BlockRecord, LifecycleRecord, SubgraphEntityRecord};
    use crate::schema::{
        activity_key, block_key, escrow_lifecycle_key, format_version_key, subgraph_entity_key,
        INDEXER_FORMAT_VERSION,
    };
    use crate::store::IndexerStore;
    use strangecoin_storage::{Cf, WriteBatchOp};

    #[tokio::test]
    async fn graphql_query_output_is_a_deterministic_snapshot() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = Arc::new(IndexerStore::open(dir.path()).expect("indexer db"));
        store
            .write_batch(vec![WriteBatchOp::Put {
                cf: Cf::Blocks,
                key: block_key(7),
                value: serde_json::to_vec(&BlockRecord {
                    height: 7,
                    hash: "abc".into(),
                    previous_hash: "def".into(),
                    timestamp: 42,
                    tx_count: 0,
                })
                .unwrap(),
            }])
            .unwrap();
        let (events, _) = tokio::sync::broadcast::channel(8);
        let schema = schema(IndexerSchemaData {
            store,
            events,
            max_page: 10,
        });
        let response = schema
            .execute("{ blocks(fromHeight: 7) { height hash } }")
            .await;
        let snapshot = serde_json::to_string(&response.data).unwrap();
        assert_eq!(
            snapshot, r#"{"blocks":[{"height":7,"hash":"abc"}]}"#,
            "GraphQL snapshot drift"
        );
    }

    #[tokio::test]
    async fn subgraph_entities_query_is_a_deterministic_snapshot() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = Arc::new(IndexerStore::open(dir.path()).expect("indexer db"));
        let row = SubgraphEntityRecord {
            entity: "Transfer".into(),
            height: 5,
            seq: 0,
            data: serde_json::json!({ "kind": "transfer", "value": 7 }),
        };
        store
            .write_batch(vec![WriteBatchOp::Put {
                cf: Cf::State,
                key: subgraph_entity_key("Transfer", 5, 0),
                value: serde_json::to_vec(&row).unwrap(),
            }])
            .unwrap();
        let schema = test_schema(Arc::clone(&store));
        let response = schema
            .execute(
                "{ subgraphEntities(entity: \"Transfer\", first: 5) { entity height seq data } }",
            )
            .await;
        assert_eq!(
            serde_json::to_string(&response.data).unwrap(),
            r#"{"subgraphEntities":[{"entity":"Transfer","height":5,"seq":0,"data":{"kind":"transfer","value":7}}]}"#,
            "GraphQL subgraph snapshot drift"
        );
        assert_eq!(store.subgraph_entities("Transfer").unwrap().len(), 1);
    }

    fn test_schema(store: Arc<IndexerStore>) -> IndexerSchema {
        let (events, _) = tokio::sync::broadcast::channel(8);
        schema(IndexerSchemaData {
            store,
            events,
            max_page: 10,
        })
    }

    #[tokio::test]
    async fn escrow_lifecycle_exposes_timeout_state_deterministically() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = Arc::new(IndexerStore::open(dir.path()).expect("indexer db"));
        let row = LifecycleRecord {
            agent_a: "aa".into(),
            agent_b: "bb".into(),
            task_hash: "cc".into(),
            state: "Timeout".into(),
            escrow_txid: Some("dd".into()),
            id_bytes: Some("ee".into()),
            deadline_block: 9,
            created_height: 3,
            updated_height: 10,
        };
        store
            .write_batch(vec![WriteBatchOp::Put {
                cf: Cf::State,
                key: escrow_lifecycle_key(&row.task_hash),
                value: serde_json::to_vec(&row).unwrap(),
            }])
            .unwrap();
        let schema = test_schema(store);
        let response = schema
            .execute("{ escrowLifecycle(state: \"Timeout\") { state updatedHeight deadlineBlock escrowTxid } }")
            .await;
        let snapshot = serde_json::to_string(&response.data).unwrap();
        assert_eq!(
            snapshot,
            r#"{"escrowLifecycle":[{"state":"Timeout","updatedHeight":10,"deadlineBlock":9,"escrowTxid":"dd"}]}"#,
            "lifecycle snapshot drift"
        );
    }

    #[tokio::test]
    async fn activity_kind_filter_exposes_verified_payload() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = Arc::new(IndexerStore::open(dir.path()).expect("indexer db"));
        let row = ActivityRecord {
            id: "row-1".into(),
            height: 5,
            seq: 0,
            kind: "acp_task".into(),
            agent_id: "aa".into(),
            counterparty: "bb".into(),
            txid: None,
            escrow_txid: Some("dd".into()),
            details: serde_json::json!({
                "nonce": 2,
                "message": { "type": "ACP_TASK", "agent_nonce": 2 },
                "sender_agent_id": "aa",
                "signature": "00ff"
            }),
        };
        store
            .write_batch(vec![WriteBatchOp::Put {
                cf: Cf::State,
                key: activity_key(row.height, row.seq),
                value: serde_json::to_vec(&row).unwrap(),
            }])
            .unwrap();
        let schema = test_schema(store);
        let response = schema
            .execute(
                "{ agentActivity(kind: \"acp_task\", limit: 5) { id kind escrowTxid details } }",
            )
            .await;
        let snapshot = serde_json::to_string(&response.data).unwrap();
        assert!(snapshot.contains("ACP_TASK"), "payload must reach GraphQL");
        assert!(snapshot.contains("\"escrowTxid\":\"dd\""), "escrow link");
        let missed = schema
            .execute("{ agentActivity(kind: \"batch\") { id } }")
            .await;
        assert_eq!(
            serde_json::to_string(&missed.data).unwrap(),
            r#"{"agentActivity":[]}"#
        );
    }

    #[test]
    fn format_version_one_is_rejected_with_regenerate_hint() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = IndexerStore::open(dir.path()).expect("fresh indexer db");
        assert_eq!(
            store.format_version().unwrap(),
            Some(INDEXER_FORMAT_VERSION)
        );
        store
            .engine()
            .write_batch(vec![WriteBatchOp::Put {
                cf: Cf::Meta,
                key: format_version_key(),
                value: 1u32.to_be_bytes().to_vec(),
            }])
            .unwrap();
        drop(store);
        let err = IndexerStore::open(dir.path()).expect_err("v1 must fail closed");
        assert!(
            err.to_string().contains("regenerate"),
            "actionable hint: {err}"
        );
    }
}
