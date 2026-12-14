//! S4-core-P07 end-to-end: EventBus-driven indexing, idempotent reindex,
//! reorg rollback, real ACP/batch activity through `agent_getActivity`,
//! deterministic GraphQL snapshot.
#![cfg(feature = "indexer")]

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use strangecoin::blockchain::BlockchainFacade;
use strangecoin::indexer_bridge::{indexer_service, spawn_event_bridge, EventBusAcpSink};
use strangecoin::test_support::{
    craft_block_at, create_test_blockchain, test_peer_manager, TestDir,
};
use strangecoin_api::auth::AuthMiddleware;
use strangecoin_api::methods::MethodRegistry;
use strangecoin_api::session::{InMemorySessionStore, SessionMetadata, SessionPermission};
use strangecoin_api::{
    ActivityIndex, ActivityQuery, AgentSession, AgentSessionManager, UnavailableIndex,
};
use strangecoin_core::types::{AgentId, CallTx, Transaction};
use strangecoin_core::vm::{Log, Receipt, TxStatus};
use strangecoin_indexer::subgraph::SubgraphMappingFile;
use strangecoin_indexer::{
    graphql, IndexerActivityClient, IndexerChainView, IndexerOptions, IndexerService, IndexerStore,
};
use strangecoin_net::{
    AcpActivitySink, AcpEnvelope, AcpHandler, AcpHandlerConfig, AcpKind, AcpMessage, AcpNegotiate,
    MemoryNonceStore, NodeId, NoopEscrowVault,
};
#[derive(Clone)]
struct SwitchView {
    current: Arc<Mutex<Arc<BlockchainFacade>>>,
}

impl SwitchView {
    fn new(facade: Arc<BlockchainFacade>) -> Self {
        Self {
            current: Arc::new(Mutex::new(facade)),
        }
    }

    fn switch(&self, facade: Arc<BlockchainFacade>) {
        *self.current.lock().unwrap() = facade;
    }
}

impl IndexerChainView for SwitchView {
    fn tip_height(&self) -> Option<u64> {
        self.current.lock().unwrap().tip().map(|b| b.index)
    }

    fn block_at(&self, height: u64) -> Option<strangecoin_core::types::Block> {
        self.current
            .lock()
            .unwrap()
            .chain_snapshot()
            .into_iter()
            .find(|block| block.index == height)
    }

    fn block_by_hash(&self, hash: &str) -> Option<strangecoin_core::types::Block> {
        self.current.lock().unwrap().block_by_hash(hash)
    }

    fn tip_receipts(&self) -> Vec<strangecoin_core::vm::Receipt> {
        self.current.lock().unwrap().tip_receipts()
    }
}

fn test_options() -> IndexerOptions {
    IndexerOptions {
        batch_executor: String::new(),
        faucet_addresses: Vec::new(),
        max_page: 10,
        subgraph_mappings: Vec::new(),
    }
}

async fn wait_for<F: Fn() -> bool>(predicate: F) {
    for _ in 0..200 {
        if predicate() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("indexer predicate never became true");
}

#[tokio::test(flavor = "multi_thread")]
async fn event_bus_indexing_is_idempotent_and_graphql_is_deterministic() {
    let dir = TestDir::new("indexer_events");
    let facade = Arc::new(create_test_blockchain(dir.path()));
    for timestamp in [100u64, 200] {
        craft_block_at(&facade, Vec::new(), timestamp);
    }
    let tip = facade.tip().unwrap();
    let bus = facade.event_bus();

    let store = Arc::new(IndexerStore::open(dir.path().join("index")).unwrap());
    let shutdown = Arc::new(AtomicBool::new(false));
    let events = spawn_event_bridge(bus.clone(), Arc::clone(&shutdown));
    let service = indexer_service(
        Arc::clone(&store),
        Arc::clone(&facade),
        events,
        test_options(),
        Arc::clone(&shutdown),
    );
    service.bootstrap().unwrap();
    tokio::spawn(service.run());

    assert_eq!(store.blocks_all().unwrap().len(), 3);
    assert_eq!(store.cursor().unwrap(), (2, tip.hash.clone()));
    let before = store.txs_all().unwrap().len();
    bus.publish(strangecoin::events::NodeEvent::BlockApplied {
        height: 2,
        hash: tip.hash.clone(),
    });
    wait_for(|| store.blocks_all().unwrap().len() == 3).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        store.txs_all().unwrap().len(),
        before,
        "reindex must be idempotent"
    );

    // A fresh sender (no in-flight events) keeps the query snapshot pure.
    let (sender, _) = tokio::sync::broadcast::channel(8);
    let schema = graphql::schema(graphql::IndexerSchemaData {
        store: Arc::clone(&store),
        events: sender,
        max_page: 10,
    });
    let response = schema
        .execute("{ blocks(fromHeight: 2) { height hash txCount } }")
        .await;
    let snapshot = serde_json::to_string(&response.data).unwrap();
    assert_eq!(
        snapshot,
        format!(
            r#"{{"blocks":[{{"height":2,"hash":"{}","txCount":1}}]}}"#,
            tip.hash
        ),
        "GraphQL snapshot drift"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reorg_rolls_back_superseded_tail_then_reindexes() {
    let dir = TestDir::new("indexer_reorg");
    let dir_a = dir.path().join("a");
    let dir_b = dir.path().join("b");
    let facade_a = Arc::new(create_test_blockchain(&dir_a));
    let facade_b = Arc::new(create_test_blockchain(&dir_b));
    for timestamp in [111u64, 200] {
        craft_block_at(&facade_a, Vec::new(), timestamp);
    }
    for timestamp in [222u64, 201, 301] {
        craft_block_at(&facade_b, Vec::new(), timestamp);
    }
    let a1 = facade_a.chain_snapshot()[1].clone();
    let a2 = facade_a.tip().unwrap();
    let b1 = facade_b.chain_snapshot()[1].clone();
    let b3 = facade_b.tip().unwrap();
    assert_ne!(a1.hash, b1.hash, "fork must differ at height 1");

    let view = SwitchView::new(Arc::clone(&facade_a));
    let store = Arc::new(IndexerStore::open(dir.path().join("index")).unwrap());
    let shutdown = Arc::new(AtomicBool::new(false));
    let events = spawn_event_bridge(facade_a.event_bus(), Arc::clone(&shutdown));
    let service = IndexerService::new(
        Arc::clone(&store),
        Arc::new(view.clone()),
        events,
        test_options(),
        Arc::clone(&shutdown),
    );
    service.bootstrap().unwrap();
    tokio::spawn(service.run());
    assert_eq!(store.block(1).unwrap().unwrap().hash, a1.hash);
    assert_eq!(store.cursor().unwrap(), (2, a2.hash.clone()));

    view.switch(Arc::clone(&facade_b));
    facade_a
        .event_bus()
        .publish(strangecoin::events::NodeEvent::BlockReorged {
            old_tip: a2.hash.clone(),
            new_tip: b3.hash.clone(),
        });
    wait_for(|| {
        store
            .block(1)
            .map(|b| b.unwrap().hash == b1.hash)
            .unwrap_or(false)
    })
    .await;
    wait_for(|| store.block(3).unwrap().is_some()).await;

    assert_eq!(store.block(1).unwrap().unwrap().hash, b1.hash);
    assert_eq!(store.block_height_by_hash(&a1.hash).unwrap(), None);
    assert_eq!(store.block_height_by_hash(&b1.hash).unwrap(), Some(1));
    assert_eq!(store.cursor().unwrap(), (3, b3.hash.clone()));
    assert!(store.blocks_all().unwrap().iter().all(|b| b.height <= 3));
}

#[tokio::test(flavor = "multi_thread")]
async fn two_agent_acp_activity_and_batch_are_real_index_rows() {
    let dir = TestDir::new("indexer_activity");
    let facade = Arc::new(create_test_blockchain(dir.path()));
    let peers = test_peer_manager();
    let sink: Arc<Mutex<Vec<strangecoin_net::AcpActivity>>> = Arc::new(Mutex::new(Vec::new()));
    struct Recording(Arc<Mutex<Vec<strangecoin_net::AcpActivity>>>);
    impl AcpActivitySink for Recording {
        fn on_accepted(&self, activity: &strangecoin_net::AcpActivity) {
            self.0.lock().unwrap().push(activity.clone());
        }
    }
    let recording = Arc::new(Recording(Arc::clone(&sink)));
    let handler = AcpHandler::new(
        facade.clone(),
        Arc::new(MemoryNonceStore::new()),
        Arc::new(NoopEscrowVault),
        Arc::clone(&peers),
        AcpHandlerConfig {
            network_id: 3,
            escrow_contract: None,
        },
    )
    .with_activity_sink(recording);

    let sk_a = secp256k1::SecretKey::from_slice(&[0x11; 32]).unwrap();
    let sk_b = secp256k1::SecretKey::from_slice(&[0x22; 32]).unwrap();
    let secp = secp256k1::Secp256k1::new();
    let id_a =
        strangecoin_net::AgentId(secp256k1::PublicKey::from_secret_key(&secp, &sk_a).serialize());
    let id_b =
        strangecoin_net::AgentId(secp256k1::PublicKey::from_secret_key(&secp, &sk_b).serialize());
    let peer = NodeId::from_public_bytes([0x77; 32]);
    let negotiate = |nonce, sender: &secp256k1::SecretKey| {
        AcpEnvelope::sign(
            AcpMessage::Negotiate(AcpNegotiate {
                agent_id_a: id_a,
                agent_id_b: id_b,
                agent_nonce: nonce,
                task_spec: serde_json::json!({"task": "index me"}),
                quote: None,
            }),
            strangecoin_net::AgentId(
                secp256k1::PublicKey::from_secret_key(&secp, sender).serialize(),
            ),
            sender,
        )
        .unwrap()
        .encode_wire()
    };
    handler.handle(&negotiate(1, &sk_a), peer).unwrap();
    handler.handle(&negotiate(1, &sk_b), peer).unwrap();
    assert_eq!(sink.lock().unwrap().len(), 2);
    assert!(sink
        .lock()
        .unwrap()
        .iter()
        .any(|a| a.kind == AcpKind::Negotiate && a.sender == id_a));

    let store = Arc::new(IndexerStore::open(dir.path().join("index")).unwrap());
    let shutdown = Arc::new(AtomicBool::new(false));
    let events = spawn_event_bridge(facade.event_bus(), Arc::clone(&shutdown));
    let service = indexer_service(
        Arc::clone(&store),
        Arc::clone(&facade),
        events,
        test_options(),
        Arc::clone(&shutdown),
    );
    service.bootstrap().unwrap();
    tokio::spawn(service.run());
    let sink_adapter = EventBusAcpSink::new(facade.event_bus());
    for activity in sink.lock().unwrap().iter() {
        sink_adapter.on_accepted(activity);
    }
    wait_for(|| store.activities_all().unwrap().len() >= 2).await;

    let client = IndexerActivityClient {
        store: Arc::clone(&store),
    };
    let rows = client
        .activities(&ActivityQuery {
            agent_id: Some(id_a.to_hex()),
            ..ActivityQuery::default()
        })
        .unwrap();
    // A is a party in both directions (sender in one, counterparty in the
    // other) — the activity feed intentionally returns both real rows.
    assert_eq!(rows.len(), 2, "negotiations must come from the index");
    assert!(rows.iter().all(|row| row.kind == "acp_negotiate"));
    assert!(rows
        .iter()
        .any(|row| row.agent_id == id_a.to_hex() && row.counterparty == id_b.to_hex()));
    assert!(rows
        .iter()
        .any(|row| row.agent_id == id_b.to_hex() && row.counterparty == id_a.to_hex()));

    // `agent_getActivity` itself must return the indexed rows, never a fixture.
    let auth = Arc::new(AuthMiddleware::new());
    let sessions = Arc::new(AgentSessionManager::new(
        Arc::new(InMemorySessionStore::new()),
        auth.auth().clone(),
        Duration::from_secs(300),
        10,
    ));
    let mut methods = MethodRegistry::new();
    methods
        .register_all_methods_with_activity(&sessions, &auth, Arc::new(client))
        .await
        .unwrap();
    let session = AgentSession::new(
        "session".into(),
        AgentId([0xAA; 33]),
        vec![SessionPermission::ReadActivity],
        Duration::from_secs(300),
        SessionMetadata::default(),
    );
    let response = methods
        .execute_method(
            "agent_getActivity",
            &session,
            Some(serde_json::json!({ "agent_id": id_a.to_hex() })),
        )
        .await
        .unwrap();
    assert_eq!(response["total_count"], 2);
    assert!(response["activities"]
        .as_array()
        .unwrap()
        .iter()
        .all(|row| row["kind"] == "acp_negotiate"));

    // No indexer → typed error, not fabricated rows (honesty rule).
    let mut no_index = MethodRegistry::new();
    no_index
        .register_all_methods(&sessions, &auth)
        .await
        .unwrap();
    assert!(no_index
        .execute_method("agent_getActivity", &session, None)
        .await
        .is_err());
    let _ = UnavailableIndex;

    // A real one-signature batch tx is recognized from its calldata.
    let batch_data =
        strangecoin_core::batch::encode_execute(&[strangecoin_core::batch::BatchEntry {
            to: "sc1target".into(),
            value: 0,
            data: vec![1, 2],
        }])
        .unwrap();
    let batch_call = Transaction::Call(CallTx {
        from: "sc1agent".into(),
        to: "sc1batch".into(),
        data: batch_data,
        value: 0,
        gas_limit: 100_000,
        max_fee_per_gas: 0,
        max_priority_fee_per_gas: 0,
        nonce: 0,
        chain_id: 3,
        signature: Vec::new(),
    });
    let batch_facade = Arc::new(create_test_blockchain(&dir.path().join("batch")));
    craft_block_at(&batch_facade, vec![batch_call], 400);
    let batch_store = Arc::new(IndexerStore::open(dir.path().join("batch_index")).unwrap());
    let bus = batch_facade.event_bus();
    let events = spawn_event_bridge(bus.clone(), Arc::new(AtomicBool::new(false)));
    let batch_service = indexer_service(
        Arc::clone(&batch_store),
        Arc::clone(&batch_facade),
        events,
        IndexerOptions {
            batch_executor: "sc1batch".into(),
            ..test_options()
        },
        Arc::new(AtomicBool::new(false)),
    );
    batch_service.bootstrap().unwrap();
    tokio::spawn(batch_service.run());
    let rows = batch_store.activities_all().unwrap();
    assert!(
        rows.iter()
            .any(|a| a.kind == "batch" && a.details["entry_count"] == 1),
        "one-signature batch must produce a real activity row: {rows:?}"
    );
}

/// BF-S4-P01: the explorer's read seam sees historical rows below tip with
/// full topics/txid and an honest coverage envelope; older format versions
/// fail closed so partially populated event rows are never served as complete.
#[tokio::test(flavor = "multi_thread")]
async fn event_log_index_serves_history_and_v2_format_is_rejected() {
    use strangecoin_api::{EventLogIndex, EventQuery};
    use strangecoin_indexer::model::EventRecord;
    use strangecoin_indexer::schema::{cursor_key, encode_cursor, event_key, format_version_key};
    use strangecoin_storage::{Cf, WriteBatchOp};

    let dir = TestDir::new("indexer_event_index");
    let store = Arc::new(IndexerStore::open(dir.path().join("index")).unwrap());
    let row = |height: u64, log_index: u32| EventRecord {
        height,
        tx_index: 0,
        log_index,
        address: "sc1contract".into(),
        topic0: "11".repeat(32),
        data_hex: "2a".into(),
        topics: vec![format!("0x{}", "11".repeat(32))],
        txid: format!("0x{}", "22".repeat(32)),
    };
    store
        .write_batch(vec![
            WriteBatchOp::Put {
                cf: Cf::Transactions,
                key: event_key(1, 0, 0),
                value: serde_json::to_vec(&row(1, 0)).unwrap(),
            },
            WriteBatchOp::Put {
                cf: Cf::Transactions,
                key: event_key(2, 0, 0),
                value: serde_json::to_vec(&row(2, 0)).unwrap(),
            },
            WriteBatchOp::Put {
                cf: Cf::Meta,
                key: cursor_key(),
                value: encode_cursor(3, "abc"),
            },
        ])
        .unwrap();

    let client = strangecoin_indexer::IndexerEventClient {
        store: Arc::clone(&store),
    };
    let page = client
        .events(&EventQuery {
            from_height: Some(1),
            to_height: Some(2),
            limit: 0,
            ..EventQuery::default()
        })
        .expect("indexed history must be readable");
    assert_eq!(page.logs.len(), 2);
    assert_eq!(page.logs[0].height, 1);
    assert_eq!(page.logs[1].height, 2);
    assert_eq!(page.available_from, Some(1));
    assert_eq!(page.indexed_through, Some(3));
    assert_eq!(page.logs[0].topics, vec![format!("0x{}", "11".repeat(32))]);
    assert_eq!(page.logs[0].tx_hash, format!("0x{}", "22".repeat(32)));

    let stale = dir.path().join("stale");
    std::fs::create_dir_all(&stale).unwrap();
    let stale_store = IndexerStore::open(&stale).unwrap();
    stale_store
        .write_batch(vec![WriteBatchOp::Put {
            cf: Cf::Meta,
            key: format_version_key(),
            value: 2u32.to_be_bytes().to_vec(),
        }])
        .unwrap();
    drop(stale_store);
    let err = IndexerStore::open(&stale).err().unwrap();
    assert!(err.to_string().contains("format version"), "{err}");
}

/// BF-S4-P03: a declarative mapping from TOML to persisted entities, with
/// idempotent reindex, reorg rollback through the height sweep index, and a
/// deterministic GraphQL snapshot. Receipts are injected through a mock view:
/// the indexer's seam is `IndexerChainView`, not the VM runtime.
#[derive(Clone)]
struct MappingView {
    current: Arc<Mutex<(Arc<BlockchainFacade>, Vec<Receipt>)>>,
}

impl MappingView {
    fn new(facade: Arc<BlockchainFacade>, receipts: Vec<Receipt>) -> Self {
        Self {
            current: Arc::new(Mutex::new((facade, receipts))),
        }
    }

    fn switch(&self, facade: Arc<BlockchainFacade>, receipts: Vec<Receipt>) {
        *self.current.lock().unwrap() = (facade, receipts);
    }
}

impl IndexerChainView for MappingView {
    fn tip_height(&self) -> Option<u64> {
        self.current
            .lock()
            .unwrap()
            .0
            .tip()
            .map(|block| block.index)
    }

    fn block_at(&self, height: u64) -> Option<strangecoin_core::types::Block> {
        self.current
            .lock()
            .unwrap()
            .0
            .chain_snapshot()
            .into_iter()
            .find(|block| block.index == height)
    }

    fn block_by_hash(&self, hash: &str) -> Option<strangecoin_core::types::Block> {
        self.current.lock().unwrap().0.block_by_hash(hash)
    }

    fn tip_receipts(&self) -> Vec<Receipt> {
        self.current.lock().unwrap().1.clone()
    }
}

fn mapped_receipts(data: &[u8]) -> Vec<Receipt> {
    [("sc1a", [0xaa; 32]), ("sc1b", [0xbb; 32])]
        .into_iter()
        .map(|(contract, topic)| Receipt {
            txid: [0x22; 32],
            gas_used: 0,
            logs: vec![Log {
                address: contract.into(),
                topics: vec![topic, [0x33; 32]],
                data: data.to_vec(),
            }],
            status: TxStatus::Success,
            block_height: 1,
            tx_index: 0,
            value_transfers: Vec::new(),
        })
        .collect()
}

fn mapping_toml() -> String {
    let a = "aa".repeat(32);
    let b = "bb".repeat(32);
    format!(
        r#"
[[rules]]
contract = "sc1a"
event = "{a}"
entity = "TransferA"

[rules.fields.amount]
op = "data"
offset = 0
len = 4

[rules.fields.kind]
op = "literal"
value = "a"

[rules.fields.sender]
op = "topic"
index = 1

[[rules]]
contract = "sc1b"
event = "{b}"
entity = "TransferB"

[rules.fields.amount]
op = "data"
offset = 0
len = 4
"#
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn subgraph_mappings_ingest_reindex_reorg_and_graphql_are_real() {
    let dir = TestDir::new("indexer_subgraphs");
    let facade_a = Arc::new(create_test_blockchain(&dir.path().join("a")));
    craft_block_at(&facade_a, Vec::new(), 111);
    let tip_a = facade_a.tip().unwrap();
    let view = MappingView::new(Arc::clone(&facade_a), mapped_receipts(&[1, 2, 3, 4, 5]));
    let store = Arc::new(IndexerStore::open(dir.path().join("index")).unwrap());
    let shutdown = Arc::new(AtomicBool::new(false));
    let events = spawn_event_bridge(facade_a.event_bus(), Arc::clone(&shutdown));
    let mut options = test_options();
    options.subgraph_mappings = vec![SubgraphMappingFile::parse(&mapping_toml()).unwrap()];
    let service = IndexerService::new(
        Arc::clone(&store),
        Arc::new(view.clone()),
        events,
        options,
        Arc::clone(&shutdown),
    );
    service.bootstrap().unwrap();
    tokio::spawn(service.run());

    let rows = store.subgraph_entities("TransferA").unwrap();
    assert_eq!(
        rows.len(),
        1,
        "mapping must produce one row per matched log"
    );
    assert_eq!(rows[0].data["amount"], "01020304");
    assert_eq!(rows[0].data["kind"], "a");
    assert_eq!(rows[0].data["sender"], format!("{}", "33".repeat(32)));
    assert_eq!(store.subgraph_entities_all().unwrap().len(), 2);

    facade_a
        .event_bus()
        .publish(strangecoin::events::NodeEvent::BlockApplied {
            height: 1,
            hash: tip_a.hash.clone(),
        });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        store.subgraph_entities_all().unwrap().len(),
        2,
        "reindex must be idempotent"
    );

    let (sender, _) = tokio::sync::broadcast::channel(8);
    let schema = graphql::schema(graphql::IndexerSchemaData {
        store: Arc::clone(&store),
        events: sender,
        max_page: 10,
    });
    let response = schema
        .execute("{ subgraphEntities(entity: \"TransferA\") { entity height seq data } }")
        .await;
    assert_eq!(
        serde_json::to_string(&response.data).unwrap(),
        format!(
            r#"{{"subgraphEntities":[{{"entity":"TransferA","height":1,"seq":0,"data":{{"amount":"01020304","kind":"a","sender":"{}"}}}}]}}"#,
            "33".repeat(32)
        ),
        "GraphQL subgraph snapshot drift"
    );

    let facade_b = Arc::new(create_test_blockchain(&dir.path().join("b")));
    craft_block_at(&facade_b, Vec::new(), 222);
    let tip_b = facade_b.tip().unwrap();
    assert_ne!(tip_a.hash, tip_b.hash, "fork must differ at height 1");
    view.switch(Arc::clone(&facade_b), mapped_receipts(&[9, 9, 9, 9]));
    facade_a
        .event_bus()
        .publish(strangecoin::events::NodeEvent::BlockReorged {
            old_tip: tip_a.hash.clone(),
            new_tip: tip_b.hash.clone(),
        });
    wait_for(|| {
        store
            .subgraph_entities("TransferA")
            .unwrap()
            .first()
            .map(|row| row.data["amount"] == "09090909")
            .unwrap_or(false)
    })
    .await;
    let rows = store.subgraph_entities_all().unwrap();
    assert_eq!(rows.len(), 2, "reorg must not leave stale subgraph rows");
    assert!(rows
        .iter()
        .all(|row| row.height == 1 && row.data["amount"] == "09090909"));
    assert_eq!(store.block_height_by_hash(&tip_b.hash).unwrap(), Some(1));
}
