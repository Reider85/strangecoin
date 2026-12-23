//! S4-ui-P02: two-agent ACP session against the real settlement handler and
//! the real indexer/GraphQL schema. Every row asserted here is produced by
//! `AcpHandler` (handler-verified) and projected through the same EventBus →
//! indexer path the node uses — no fixtures, no stubs.
//!
//! `STRANGECOIN_AGENT_CONSOLE_FIXTURE=<path>` exports the recorded GraphQL
//! responses for the web console's TS component tests (CI/devnet equivalent
//! uses regtest with the deterministic DEV-style accounts).

#![cfg(all(
    feature = "indexer",
    feature = "net",
    feature = "vm-wasm",
    feature = "rpc"
))]

mod common;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use serde_json::{json, Value};
use strangecoin::acp::lifecycle_notifier::NotifyingLifecycleStore;
use strangecoin::indexer_bridge::{
    indexer_service, open_indexer_store, spawn_event_bridge, EventBusAcpSink,
};
use strangecoin::test_support::TestDir;
use strangecoin::BlockchainFacade;
use strangecoin_core::address::encode_address;
use strangecoin_core::consensus::CHAIN_ID_REGTEST;
use strangecoin_core::escrow::{self, EscrowDepositParams};
use strangecoin_core::serialize::txid;
use strangecoin_core::types::Transaction;
use strangecoin_indexer::graphql::{schema, IndexerSchema, IndexerSchemaData};
use strangecoin_net::discovery::addr_gossip::AddrEntry;
use strangecoin_net::{
    AcpEnvelope, AcpFeeQuote, AcpHandler, AcpHandlerConfig, AcpMessage, AcpNegotiate, AcpQuote,
    AcpRevoke, AcpSettle, AcpTask, AgentId, BlockchainView, MemoryNonceStore, NodeKeypair,
    PeerManager, PeerManagerConfig,
};

const ACTIVITIES_QUERY: &str =
    "{ agentActivity(limit: 100) { id height seq kind agentId counterparty txid escrowTxid details } }";
const LIFECYCLES_QUERY: &str =
    "{ escrowLifecycle(limit: 100) { agentA agentB taskHash state escrowTxid idBytes deadlineBlock createdHeight updatedHeight } }";
/// BF-S4-P06: batch rows are derived from mined Call calldata, not ACP frames.
const BATCH_EXECUTOR: &str = "sc1batch";

fn agents() -> (
    (String, secp256k1::SecretKey),
    (String, secp256k1::SecretKey),
) {
    let pair = |byte| {
        let secret = secp256k1::SecretKey::from_slice(&[byte; 32]).unwrap();
        let public = secp256k1::PublicKey::from_secret_key(&secp256k1::Secp256k1::new(), &secret);
        (encode_address(&public, CHAIN_ID_REGTEST).unwrap(), secret)
    };
    (pair(0xA1), pair(0xB2))
}

fn net_id(secret: &secp256k1::SecretKey) -> AgentId {
    let public = secp256k1::PublicKey::from_secret_key(&secp256k1::Secp256k1::new(), secret);
    AgentId(public.serialize())
}

fn sign_escrow(bytes: &[u8; 8], secret: &secp256k1::SecretKey) -> [u8; 64] {
    let digest = escrow::escrow_signature_message(bytes);
    secp256k1::Secp256k1::new()
        .sign_ecdsa(&secp256k1::Message::from_digest(digest), secret)
        .serialize_compact()
}

fn wire(message: AcpMessage, secret: &secp256k1::SecretKey) -> Vec<u8> {
    AcpEnvelope::sign(message, net_id(secret), secret)
        .expect("envelope signs")
        .encode_wire()
}

fn negotiate(
    nonce: u64,
    a: AgentId,
    b: AgentId,
    quote: Option<AcpQuote>,
    spec: Value,
) -> AcpMessage {
    AcpMessage::Negotiate(AcpNegotiate {
        agent_id_a: a,
        agent_id_b: b,
        agent_nonce: nonce,
        task_spec: spec,
        quote,
    })
}

struct Env {
    _dir: TestDir,
    facade: BlockchainFacade,
    vault: String,
    addr_a: String,
    secret_a: secp256k1::SecretKey,
    addr_b: String,
    secret_b: secp256k1::SecretKey,
    handler: Arc<AcpHandler>,
    bus: Arc<strangecoin::events::EventBus>,
    schema: IndexerSchema,
}

impl Env {
    fn new() -> Self {
        let dir = TestDir::new("agent_console_e2e");
        let facade = create_test_blockchain(dir.path());
        facade.set_allow_grant_blocks(true);
        facade.set_allow_zero_state_root(true);
        let ((addr_a, secret_a), (addr_b, secret_b)) = agents();
        facade
            .grant_initial_balance_to_first_wallet(&addr_a)
            .unwrap();
        let vault = strangecoin::devnet_core::deploy_escrow_vault(&facade).unwrap();

        let bus = Arc::new(strangecoin::events::EventBus::new());
        let peer = NodeKeypair::from_seed([0xA1; 32]).node_id();
        let peers = Arc::new(PeerManager::new(
            PeerManagerConfig::default(),
            NodeKeypair::from_seed([0xEE; 32]),
        ));
        peers.learn_addrs(vec![AddrEntry {
            node_id: peer,
            addr: "10.99.0.2:8081".parse().unwrap(),
        }]);
        let settlement = Arc::new(strangecoin::acp::RealEscrowVault::new(
            Arc::new(facade.clone()),
            vault.clone(),
            CHAIN_ID_REGTEST,
            [0xAB; 32],
        ));
        let lifecycle = Arc::new(NotifyingLifecycleStore::new(
            Arc::new(strangecoin::storage::MetaLifecycleStore::new(
                facade.storage_engine(),
            )),
            Arc::clone(&bus),
        ));
        let handler = Arc::new(
            AcpHandler::new(
                Arc::new(facade.clone()) as Arc<dyn BlockchainView>,
                Arc::new(MemoryNonceStore::new()),
                settlement.clone(),
                peers,
                AcpHandlerConfig {
                    network_id: CHAIN_ID_REGTEST,
                    escrow_contract: Some(vault.clone()),
                },
            )
            .with_activity_sink(Arc::new(EventBusAcpSink::new(Arc::clone(&bus))))
            .with_lifecycle(
                lifecycle,
                settlement as Arc<dyn strangecoin_net::AcpTimeoutRefund>,
            ),
        );

        // The indexer consumes the same EventBus channel as a full node.
        let shutdown = Arc::new(AtomicBool::new(false));
        let events = spawn_event_bridge(Arc::clone(&bus), Arc::clone(&shutdown));
        let indexer_dir = dir.path().join("indexer");
        let store = open_indexer_store(&indexer_dir).expect("indexer db");
        let service = indexer_service(
            Arc::clone(&store),
            Arc::new(facade.clone()),
            events,
            strangecoin_indexer::IndexerOptions {
                batch_executor: BATCH_EXECUTOR.into(),
                faucet_addresses: Vec::new(),
                max_page: 100,
                subgraph_mappings: Vec::new(),
            },
            Arc::clone(&shutdown),
        );
        service.bootstrap().expect("indexer bootstrap");
        let broadcaster = service.broadcast_sender();
        tokio::spawn(async move { service.run().await });
        let schema = schema(IndexerSchemaData {
            store,
            events: broadcaster,
            max_page: 100,
        });

        Self {
            _dir: dir,
            facade,
            vault,
            addr_a,
            secret_a,
            addr_b,
            secret_b,
            handler,
            bus: Arc::clone(&bus),
            schema,
        }
    }

    fn deposit(&self, amount: u64, deadline: u64) -> [u8; 32] {
        let calldata = escrow::encode_deposit(&EscrowDepositParams {
            agent_a: &self.addr_a,
            agent_b: &self.addr_b,
            pk_a: net_id(&self.secret_a).0,
            pk_b: net_id(&self.secret_b).0,
            amount,
            deadline_block: deadline,
        })
        .unwrap();
        let nonce = self.facade.get_nonce(&self.addr_a) + 1;
        let mut tx = Transaction::call(
            &self.addr_a,
            &self.vault,
            calldata,
            amount,
            300_000,
            nonce,
            CHAIN_ID_REGTEST,
        );
        sign_transaction(&mut tx, &self.secret_a);
        let id = txid(&tx);
        self.facade.apply_tx(tx).unwrap();
        mine_current(&self.facade);
        id
    }

    fn id_bytes(&self, deposit: &[u8; 32]) -> [u8; 8] {
        match self.facade.get_tx(deposit).expect("deposit mined") {
            Transaction::Call(call) => escrow::escrow_id_bytes(&call.data),
            other => panic!("deposit must be a Call: {other:?}"),
        }
    }

    /// Two real one-signature batch calls mined after the ACP flows: the
    /// indexer decodes their calldata into `kind=batch` activity rows.
    fn mine_batches(&self) {
        for data in [vec![1u8, 2], vec![3u8, 4]] {
            let batch_data =
                strangecoin_core::batch::encode_execute(&[strangecoin_core::batch::BatchEntry {
                    to: "sc1target".into(),
                    value: 0,
                    data,
                }])
                .unwrap();
            // These blocks are above the grant-block height, so the call must
            // carry a real signature and the current account nonce.
            let nonce = self.facade.get_nonce(&self.addr_a) + 1;
            let mut call = Transaction::call(
                &self.addr_a,
                BATCH_EXECUTOR,
                batch_data,
                0,
                100_000,
                nonce,
                CHAIN_ID_REGTEST,
            );
            sign_transaction(&mut call, &self.secret_a);
            craft_block_at(&self.facade, vec![call], 10_000 + nonce);
            // craft_block_at commits directly to the facade; publish the same
            // BlockApplied edge the node uses so the live indexer sees it.
            let tip = self.facade.chain_info().expect("crafted chain tip");
            self.bus
                .publish(strangecoin::events::NodeEvent::BlockApplied {
                    height: tip.tip_height,
                    hash: tip.tip_hash,
                });
        }
    }
}

fn wire_peer() -> strangecoin_net::NodeId {
    NodeKeypair::from_seed([0xA1; 32]).node_id()
}

async fn query(schema: &IndexerSchema, text: &str) -> Value {
    let response = schema.execute(text).await;
    assert!(
        response.errors.is_empty(),
        "GraphQL errors: {:?}",
        response.errors
    );
    serde_json::to_value(&response.data).expect("GraphQL data is JSON")
}

async fn await_rows(schema: &IndexerSchema, text: &str, min: usize) -> Value {
    for _ in 0..100 {
        let data = query(schema, text).await;
        let count = data
            .as_object()
            .and_then(|obj| obj.values().next())
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        if count >= min {
            return data;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!(
        "indexer did not project {min} rows: {}",
        query(schema, text).await
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_agents_activity_and_timeout_are_real_console_rows() {
    let env = Env::new();
    let a = net_id(&env.secret_a);
    let b = net_id(&env.secret_b);
    let peer = wire_peer();
    let spec = json!({"description": "summarize document X"});
    let quote = AcpQuote {
        amount_sc: 50,
        deadline_blocks: 1000,
        fee_quote: Some(AcpFeeQuote {
            gas_units: 21_000,
            base_fee_per_gas: 512,
            suggested_tip_per_gas: 4,
            escrow_cost_sc: "10752000".to_string(),
            height: env.facade.tip().expect("tip").index,
            deadline_height: env.facade.tip().expect("tip").index + 64,
            sponsor_verdict: None,
        }),
    };

    env.handler
        .handle(
            &wire(negotiate(1, a, b, None, spec.clone()), &env.secret_a),
            peer,
        )
        .expect("negotiate request");
    env.handler
        .handle(
            &wire(
                negotiate(1, a, b, Some(quote.clone()), spec.clone()),
                &env.secret_b,
            ),
            peer,
        )
        .expect("quote response");

    let deposit = env.deposit(quote.amount_sc, 5000);
    env.handler
        .handle(
            &wire(
                AcpMessage::Task(AcpTask {
                    agent_id_a: a,
                    agent_id_b: b,
                    agent_nonce: 2,
                    task_spec: spec.clone(),
                    escrow_txid: deposit,
                    deadline_block: 5000,
                }),
                &env.secret_a,
            ),
            peer,
        )
        .expect("task accepted");
    let id_bytes = env.id_bytes(&deposit);
    env.handler
        .handle(
            &wire(
                AcpMessage::Settle(AcpSettle {
                    agent_id_a: a,
                    agent_id_b: b,
                    agent_nonce: 3,
                    escrow_txid: deposit,
                    settle_signature_a: sign_escrow(&id_bytes, &env.secret_a),
                    settle_signature_b: sign_escrow(&id_bytes, &env.secret_b),
                }),
                &env.secret_a,
            ),
            peer,
        )
        .expect("settle accepted");
    assert_eq!(env.facade.get_balance(&env.addr_b), quote.amount_sc);
    assert_eq!(env.facade.get_balance(&env.vault), 0);

    // Third task: mutual revoke — the fourth ACP wire kind the inspector
    // must decode, with a real refund on chain.
    let revoke_spec = json!({"description": "mutual cancel task"});
    env.handler
        .handle(
            &wire(negotiate(6, a, b, None, revoke_spec.clone()), &env.secret_a),
            peer,
        )
        .expect("third negotiate");
    // Different deadline from the first deposit: `escrow_id` is derived from
    // the full deposit calldata, so identical deposits would revert.
    let revoke_deposit = env.deposit(quote.amount_sc, 4999);
    env.handler
        .handle(
            &wire(
                AcpMessage::Task(AcpTask {
                    agent_id_a: a,
                    agent_id_b: b,
                    agent_nonce: 7,
                    task_spec: revoke_spec,
                    escrow_txid: revoke_deposit,
                    deadline_block: 4999,
                }),
                &env.secret_a,
            ),
            peer,
        )
        .expect("third task");
    let revoke_id_bytes = env.id_bytes(&revoke_deposit);
    env.handler
        .handle(
            &wire(
                AcpMessage::Revoke(AcpRevoke {
                    agent_id_a: a,
                    agent_id_b: b,
                    agent_nonce: 8,
                    escrow_txid: revoke_deposit,
                    revoke_signature_a: sign_escrow(&revoke_id_bytes, &env.secret_a),
                    revoke_signature_b: Some(sign_escrow(&revoke_id_bytes, &env.secret_b)),
                    deadline_passed: false,
                }),
                &env.secret_b,
            ),
            peer,
        )
        .expect("mutual revoke accepted");

    // Fourth task: deadline 9 → height-driven automatic refund_timeout.
    let timeout_spec = json!({"description": "deadline sweep task"});
    env.handler
        .handle(
            &wire(
                negotiate(9, a, b, None, timeout_spec.clone()),
                &env.secret_a,
            ),
            peer,
        )
        .expect("second negotiate");
    // The handler still remembers the pair's quote (50 SC); keep the second
    // deposit at or above it so #24 does not reject EscrowAmountMismatch.
    let timeout_deposit = env.deposit(quote.amount_sc, 9);
    env.handler
        .handle(
            &wire(
                AcpMessage::Task(AcpTask {
                    agent_id_a: a,
                    agent_id_b: b,
                    agent_nonce: 10,
                    task_spec: timeout_spec,
                    escrow_txid: timeout_deposit,
                    deadline_block: 9,
                }),
                &env.secret_a,
            ),
            peer,
        )
        .expect("second task");
    while env.facade.chain_len() < 10 {
        advance_height(&env.facade);
    }
    env.handler
        .sweep_timeouts_at(10, 10)
        .expect("timeout sweep");

    // BF-S4-P06: two real batch calls are mined after the ACP flows so the
    // console feed contains batch rows alongside the nine verified ACP rows.
    env.mine_batches();

    // Nine accepted messages → nine ACP rows; plus two batch rows.
    let activity_data = await_rows(&env.schema, ACTIVITIES_QUERY, 11).await;
    let activities = activity_data
        .get("agentActivity")
        .and_then(Value::as_array)
        .expect("activity rows");
    assert_eq!(activities.len(), 11);
    let acp_rows: Vec<&Value> = activities
        .iter()
        .filter(|row| {
            row.get("kind")
                .and_then(Value::as_str)
                .is_some_and(|kind| kind.starts_with("acp_"))
        })
        .collect();
    assert_eq!(acp_rows.len(), 9);
    assert!(acp_rows.iter().all(|row| {
        let details = row.get("details").expect("details");
        let kind = details
            .get("message")
            .and_then(|message| message.get("type"))
            .and_then(Value::as_str);
        matches!(
            kind,
            Some("ACP_NEGOTIATE" | "ACP_TASK" | "ACP_SETTLE" | "ACP_REVOKE")
        ) && details.get("sender_agent_id").is_some()
            && details.get("signature").is_some()
    }));
    assert!(activities
        .iter()
        .any(|row| row.get("escrowTxid").and_then(Value::as_str) == Some(&hex::encode(deposit))));
    assert!(
        activities.iter().any(|row| row
            .get("details")
            .and_then(|details| details.get("message"))
            .and_then(|message| message.get("quote"))
            .and_then(|quote| quote.get("fee_quote"))
            .is_some()),
        "the console inspector must receive the real ACP_NEGOTIATE fee_quote"
    );
    let wire_kinds: std::collections::BTreeSet<&str> = activities
        .iter()
        .filter_map(|row| {
            row.get("details")
                .and_then(|details| details.get("message"))
                .and_then(|message| message.get("type"))
                .and_then(Value::as_str)
        })
        .collect();
    assert_eq!(
        wire_kinds,
        ["ACP_NEGOTIATE", "ACP_TASK", "ACP_SETTLE", "ACP_REVOKE"]
            .into_iter()
            .collect(),
        "the inspector must see all four ACP kinds"
    );
    let batch_rows: Vec<&Value> = activities
        .iter()
        .filter(|row| row.get("kind").and_then(Value::as_str) == Some("batch"))
        .collect();
    assert_eq!(batch_rows.len(), 2, "both mined batches must be projected");
    assert!(batch_rows
        .iter()
        .all(|row| row.get("details").and_then(|d| d.get("entry_count")) == Some(&json!(1))));

    // The lifecycle projection includes both terminal states; TIMEOUT is
    // produced by the height sweep, which emits no ACP activity frame.
    let lifecycle_data = await_rows(&env.schema, LIFECYCLES_QUERY, 3).await;
    let lifecycles = lifecycle_data
        .get("escrowLifecycle")
        .and_then(Value::as_array)
        .expect("lifecycle rows");
    let states: Vec<&str> = lifecycles
        .iter()
        .filter_map(|row| row.get("state").and_then(Value::as_str))
        .collect();
    assert!(
        states.contains(&"Settled"),
        "real release state: {states:?}"
    );
    assert!(states.contains(&"Revoked"), "real revoke state: {states:?}");
    assert!(
        states.contains(&"Timeout"),
        "height-swept state: {states:?}"
    );

    if let Ok(path) = std::env::var("STRANGECOIN_AGENT_CONSOLE_FIXTURE") {
        // Deterministic auth vectors produced by the Rust server-side
        // primitives, so the browser's noble implementation is checked against
        // the exact same ECDSA + blake3 bytes.
        let vector_secret = secp256k1::SecretKey::from_slice(&[0x44; 32]).unwrap();
        let vector_pub =
            secp256k1::PublicKey::from_secret_key(&secp256k1::Secp256k1::new(), &vector_secret)
                .serialize();
        let challenge = [0x55u8; 32];
        let recoverable = secp256k1::Secp256k1::new()
            .sign_ecdsa_recoverable(&secp256k1::Message::from_digest(challenge), &vector_secret);
        let (recovery, compact) = recoverable.serialize_compact();
        let mut signature = compact.to_vec();
        signature.push(recovery.to_i32() as u8);
        let token = serde_json::to_string(&strangecoin_api::SessionToken::new(
            "agent_vector".into(),
            strangecoin_core::types::AgentId(vector_pub),
            std::time::UNIX_EPOCH + std::time::Duration::from_secs(4_102_444_800),
        ))
        .expect("session token vector");
        let fixture = json!({
            "activities": activities,
            "lifecycles": lifecycles,
            "deposit": hex::encode(deposit),
            "timeoutDeposit": hex::encode(timeout_deposit),
            "vectors": {
                "secret": hex::encode([0x44u8; 32]),
                "publicKey": hex::encode(vector_pub),
                "challenge": hex::encode(challenge),
                "challengeSignature": hex::encode(signature),
                "bearerToken": token,
            },
        });
        if let Some(parent) = std::path::Path::new(&path).parent() {
            std::fs::create_dir_all(parent).expect("fixture parent");
        }
        std::fs::write(&path, serde_json::to_string_pretty(&fixture).unwrap())
            .expect("write recorded console fixture");
    }
}
