//! AI-P09: `agent_acpSend` relay parity — the exact signed wire frame is
//! accepted through the direct handler, the live `agent_*` method (:9002
//! surface) and the `eth_*`/`sc_*` listener (:8545), with identical on-chain
//! settlement. Replay, tamper, size caps and missing sessions fail closed.

#![cfg(all(feature = "net", feature = "vm-wasm", feature = "rpc"))]

mod common;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use common::*;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use strangecoin::blockchain::acp_relay::{NodeAcpRelay, NodeAcpSessionGate};
use strangecoin::test_support::TestDir;
use strangecoin::BlockchainFacade;
use strangecoin_api::axum::body::Body;
use strangecoin_api::axum::extract::ConnectInfo;
use strangecoin_api::axum::http::{Request, StatusCode};
use strangecoin_api::methods::MethodRegistry;
use strangecoin_api::session::{InMemorySessionStore, SessionMetadata, SessionPermission};
use strangecoin_api::{
    AgentBackend, AgentSessionManager, AgentSessionStore, ApiContext, ChainBackend, HeightNow,
    InMemoryChallengeSink, JsonRpcServer, RpcServerConfig, SessionToken, UnavailableIndex,
};
use strangecoin_core::address::encode_address;
use strangecoin_core::consensus::CHAIN_ID_REGTEST;
use strangecoin_core::escrow::{self, EscrowDepositParams};
use strangecoin_core::serialize::txid;
use strangecoin_core::types::{AgentId, Transaction};
use strangecoin_net::discovery::addr_gossip::AddrEntry;
use strangecoin_net::{
    AcpEnvelope, AcpHandler, AcpHandlerConfig, AcpKind, AcpMessage, AcpNegotiate, AcpSettle,
    AcpTask, AgentId as NetAgentId, BlockchainView, LifecycleKey, MemoryNonceStore, NodeKeypair,
    PeerManager, PeerManagerConfig,
};
use tower::ServiceExt;

fn agents() -> (
    (String, secp256k1::SecretKey),
    (String, secp256k1::SecretKey),
) {
    let pair = |byte| {
        let sk = secp256k1::SecretKey::from_slice(&[byte; 32]).unwrap();
        let pk = secp256k1::PublicKey::from_secret_key(&secp256k1::Secp256k1::new(), &sk);
        (encode_address(&pk, CHAIN_ID_REGTEST).unwrap(), sk)
    };
    (pair(0xA1), pair(0xB2))
}

fn net_id(sk: &secp256k1::SecretKey) -> NetAgentId {
    let pk = secp256k1::PublicKey::from_secret_key(&secp256k1::Secp256k1::new(), sk);
    NetAgentId(pk.serialize())
}

fn sign_escrow(bytes: &[u8; 8], sk: &secp256k1::SecretKey) -> [u8; 64] {
    use secp256k1::Message;
    let digest = escrow::escrow_signature_message(bytes);
    secp256k1::Secp256k1::new()
        .sign_ecdsa(&Message::from_digest(digest), sk)
        .serialize_compact()
}

fn wire(message: AcpMessage, sk: &secp256k1::SecretKey) -> Vec<u8> {
    AcpEnvelope::sign(message, net_id(sk), sk)
        .expect("sign")
        .encode_wire()
}

struct Env {
    _dir: TestDir,
    bc: BlockchainFacade,
    vault: String,
    addr_a: String,
    sk_a: secp256k1::SecretKey,
    addr_b: String,
    sk_b: secp256k1::SecretKey,
    handler: Arc<AcpHandler>,
}

impl Env {
    fn new() -> Self {
        let dir = TestDir::new("agent_acp_relay");
        let bc = create_test_blockchain(dir.path());
        bc.set_allow_grant_blocks(true);
        bc.set_allow_zero_state_root(true);
        let ((addr_a, sk_a), (addr_b, sk_b)) = agents();
        bc.grant_initial_balance_to_first_wallet(&addr_a).unwrap();
        let vault = strangecoin::devnet_core::deploy_escrow_vault(&bc).unwrap();
        let peer = NodeKeypair::from_seed([0xA1; 32]).node_id();
        let pm = Arc::new(PeerManager::new(
            PeerManagerConfig::default(),
            NodeKeypair::from_seed([0xEE; 32]),
        ));
        pm.learn_addrs(vec![AddrEntry {
            node_id: peer,
            addr: "10.99.0.2:8081".parse().unwrap(),
        }]);
        let settlement = Arc::new(strangecoin::acp::RealEscrowVault::new(
            Arc::new(bc.clone()),
            vault.clone(),
            CHAIN_ID_REGTEST,
            [0xAB; 32],
        ));
        let handler = Arc::new(
            AcpHandler::new(
                Arc::new(bc.clone()) as Arc<dyn BlockchainView>,
                Arc::new(MemoryNonceStore::new()),
                settlement.clone(),
                pm,
                AcpHandlerConfig {
                    network_id: CHAIN_ID_REGTEST,
                    escrow_contract: Some(vault.clone()),
                },
            )
            .with_lifecycle(
                Arc::new(MemoryLifecycleStore::new()),
                settlement as Arc<dyn strangecoin_net::AcpTimeoutRefund>,
            ),
        );
        Self {
            _dir: dir,
            bc,
            vault,
            addr_a,
            sk_a,
            addr_b,
            sk_b,
            handler,
        }
    }

    fn deposit(&self, amount: u64, deadline: u64) -> [u8; 32] {
        let calldata = escrow::encode_deposit(&EscrowDepositParams {
            agent_a: &self.addr_a,
            agent_b: &self.addr_b,
            pk_a: net_id(&self.sk_a).0,
            pk_b: net_id(&self.sk_b).0,
            amount,
            deadline_block: deadline,
        })
        .unwrap();
        let nonce = self.bc.get_nonce(&self.addr_a) + 1;
        let mut tx = Transaction::call(
            &self.addr_a,
            &self.vault,
            calldata,
            amount,
            300_000,
            nonce,
            CHAIN_ID_REGTEST,
        );
        sign_transaction(&mut tx, &self.sk_a);
        let txid = txid(&tx);
        self.bc.apply_tx(tx).unwrap();
        mine_current(&self.bc);
        txid
    }

    fn id_bytes(&self, deposit: &[u8; 32]) -> [u8; 8] {
        match self.bc.get_tx(deposit).expect("deposit mined") {
            Transaction::Call(call) => escrow::escrow_id_bytes(&call.data),
            other => panic!("deposit must be a Call: {other:?}"),
        }
    }

    fn messages(&self, base: u64, deposit: [u8; 32], deadline: u64, ids: &[u8; 8]) -> Vec<Vec<u8>> {
        let a = net_id(&self.sk_a);
        let b = net_id(&self.sk_b);
        let spec = json!({"description": format!("relay parity {base}")});
        vec![
            wire(
                AcpMessage::Negotiate(AcpNegotiate {
                    agent_id_a: a,
                    agent_id_b: b,
                    agent_nonce: base + 1,
                    task_spec: spec.clone(),
                    quote: None,
                }),
                &self.sk_a,
            ),
            wire(
                AcpMessage::Task(AcpTask {
                    agent_id_a: a,
                    agent_id_b: b,
                    agent_nonce: base + 2,
                    task_spec: spec.clone(),
                    escrow_txid: deposit,
                    deadline_block: deadline,
                }),
                &self.sk_a,
            ),
            wire(
                AcpMessage::Settle(AcpSettle {
                    agent_id_a: a,
                    agent_id_b: b,
                    agent_nonce: base + 3,
                    escrow_txid: deposit,
                    settle_signature_a: sign_escrow(ids, &self.sk_a),
                    settle_signature_b: sign_escrow(ids, &self.sk_b),
                }),
                &self.sk_a,
            ),
        ]
    }
}

struct MemoryLifecycleStore(std::sync::Mutex<Vec<strangecoin_net::LifecycleRecord>>);

impl MemoryLifecycleStore {
    fn new() -> Self {
        Self(std::sync::Mutex::new(Vec::new()))
    }
}

impl strangecoin_net::AcpLifecycleStore for MemoryLifecycleStore {
    fn get(&self, key: &LifecycleKey) -> Result<Option<strangecoin_net::LifecycleRecord>, String> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .iter()
            .find(|record| &record.key == key)
            .cloned())
    }
    fn get_by_txid(
        &self,
        txid: &[u8; 32],
    ) -> Result<Option<strangecoin_net::LifecycleRecord>, String> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .iter()
            .find(|record| record.escrow_txid == Some(*txid))
            .cloned())
    }
    fn put(&self, record: &strangecoin_net::LifecycleRecord) -> Result<(), String> {
        let mut guard = self.0.lock().unwrap();
        guard.retain(|existing| existing.key != record.key);
        guard.push(record.clone());
        Ok(())
    }
    fn timed_out_candidates(
        &self,
        height: u64,
    ) -> Result<Vec<strangecoin_net::LifecycleRecord>, String> {
        let guard = self.0.lock().unwrap();
        let mut due: Vec<_> = guard
            .iter()
            .filter(|record| {
                record.state == strangecoin_net::LifecycleState::Tasked
                    && record.deadline_block < height
            })
            .cloned()
            .collect();
        due.sort_by(|left, right| {
            left.key
                .cmp(&right.key)
                .then(left.escrow_txid.cmp(&right.escrow_txid))
        });
        Ok(due)
    }
}

async fn rpc_call(
    server: &JsonRpcServer,
    method: &str,
    params: Value,
    bearer: Option<&str>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method("POST")
        .uri("/rpc")
        .header("content-type", "application/json");
    if let Some(bearer) = bearer {
        builder = builder.header("authorization", format!("Bearer {bearer}"));
    }
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string();
    let mut request = builder.body(Body::from(body)).unwrap();
    request.extensions_mut().insert(ConnectInfo(
        "127.0.0.1:1234"
            .parse::<std::net::SocketAddr>()
            .expect("loopback"),
    ));
    let response = server.http_router().oneshot(request).await.expect("router");
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

#[tokio::test]
async fn direct_and_relay_paths_yield_identical_on_chain_settlement() {
    let env = Env::new();
    let direct_deposit = env.deposit(50, 9);
    let direct_ids = env.id_bytes(&direct_deposit);
    let direct_frames = env.messages(1, direct_deposit, 9, &direct_ids);
    let peer = NodeKeypair::from_seed([0xA1; 32]).node_id();

    let before = env.bc.get_balance(&env.addr_b);
    for frame in &direct_frames {
        let accepted = env.handler.handle(frame, peer).expect("direct ACP");
        assert!(matches!(
            accepted.kind,
            AcpKind::Negotiate | AcpKind::Task | AcpKind::Settle
        ));
    }
    assert_eq!(env.bc.get_balance(&env.addr_b), before + 50);

    let height = Arc::new(AtomicU64::new(10));
    let clock: HeightNow = {
        let cell = Arc::clone(&height);
        Arc::new(move || cell.load(Ordering::Relaxed))
    };
    let sessions = Arc::new(AgentSessionManager::new_height_based(
        Arc::new(InMemorySessionStore::new()) as Arc<dyn AgentSessionStore>,
        strangecoin_api::auth::AuthMiddleware::new().auth().clone(),
        100,
        10,
        Arc::clone(&clock),
    ));
    let session = sessions
        .create_session_with_id(
            "acp-relay-session".into(),
            AgentId(net_id(&env.sk_a).0),
            vec![SessionPermission::SubmitTransaction],
            SessionMetadata::default(),
        )
        .await
        .unwrap();
    let token = serde_json::to_string(&SessionToken::new(
        session.session_id.clone(),
        session.agent_id.clone(),
        std::time::SystemTime::now() + std::time::Duration::from_secs(86_400),
    ))
    .unwrap();

    let relay = Arc::new(NodeAcpRelay::new(Arc::clone(&env.handler)));
    let relay_clone = Arc::clone(&relay);
    let api_context = Arc::new(ApiContext::new_live(
        Arc::clone(&sessions),
        Arc::new(strangecoin_api::auth::AuthMiddleware::new()),
        Arc::new(strangecoin_api::ChallengeStore::new_height(
            100,
            Arc::clone(&clock),
            Arc::new(InMemoryChallengeSink::default()),
        )),
        Arc::new(env.bc.clone()) as Arc<dyn AgentBackend>,
        Arc::new(strangecoin_api::ServerConfig::test_default()),
        Arc::new(UnavailableIndex),
        clock,
        Arc::new(strangecoin_api::InMemoryBatchStore::default()),
        strangecoin_api::SignerMode::None,
        relay_clone,
    ));
    let mut methods = MethodRegistry::new();
    methods.register_all_live(&api_context);

    let relay_deposit = env.deposit(50, 20);
    let relay_ids = env.id_bytes(&relay_deposit);
    let relay_frames = env.messages(11, relay_deposit, 20, &relay_ids);
    let before_relay = env.bc.get_balance(&env.addr_b);
    for frame in &relay_frames {
        let result = methods
            .execute_method(
                "agent_acpSend",
                &session,
                Some(json!({"frame": hex::encode(frame)})),
            )
            .await
            .expect("agent_acpSend via :9002 method surface");
        assert_eq!(
            result.get("status").and_then(Value::as_str),
            Some("accepted")
        );
    }
    assert_eq!(env.bc.get_balance(&env.addr_b), before_relay + 50);

    let rpc_server = JsonRpcServer::new(
        RpcServerConfig::default(),
        Arc::new(env.bc.clone()) as Arc<dyn ChainBackend>,
    )
    .with_acp_relay(
        relay,
        Arc::new(NodeAcpSessionGate::new(Arc::clone(&sessions))),
    );
    let rpc_deposit = env.deposit(50, 30);
    let rpc_ids = env.id_bytes(&rpc_deposit);
    let rpc_frames = env.messages(21, rpc_deposit, 30, &rpc_ids);
    let before_rpc = env.bc.get_balance(&env.addr_b);
    for frame in &rpc_frames {
        let (status, response) = rpc_call(
            &rpc_server,
            "agent_acpSend",
            json!({"frame": hex::encode(frame)}),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            response
                .get("result")
                .and_then(|r| r.get("status"))
                .and_then(Value::as_str),
            Some("accepted"),
            "unexpected response: {response}"
        );
    }
    assert_eq!(env.bc.get_balance(&env.addr_b), before_rpc + 50);
}

#[tokio::test]
async fn relay_rejects_replay_tamper_oversize_and_missing_session() {
    let env = Env::new();
    let deposit = env.deposit(50, 9);
    let ids = env.id_bytes(&deposit);
    let frames = env.messages(1, deposit, 9, &ids);
    let peer = NodeKeypair::from_seed([0xA1; 32]).node_id();
    let handler = Arc::clone(&env.handler);
    handler.handle(&frames[0], peer).unwrap();

    let height: HeightNow = Arc::new(|| 10);
    let sessions = Arc::new(AgentSessionManager::new_height_based(
        Arc::new(InMemorySessionStore::new()) as Arc<dyn AgentSessionStore>,
        strangecoin_api::auth::AuthMiddleware::new().auth().clone(),
        100,
        10,
        Arc::clone(&height),
    ));
    let session = sessions
        .create_session_with_id(
            "relay-negative".into(),
            AgentId(net_id(&env.sk_a).0),
            vec![SessionPermission::SubmitTransaction],
            SessionMetadata::default(),
        )
        .await
        .unwrap();
    let token = serde_json::to_string(&SessionToken::new(
        session.session_id.clone(),
        session.agent_id.clone(),
        std::time::SystemTime::now() + std::time::Duration::from_secs(86_400),
    ))
    .unwrap();
    let relay = Arc::new(NodeAcpRelay::new(handler));
    let server = JsonRpcServer::new(
        RpcServerConfig::default(),
        Arc::new(env.bc.clone()) as Arc<dyn ChainBackend>,
    )
    .with_acp_relay(
        relay,
        Arc::new(NodeAcpSessionGate::new(Arc::clone(&sessions))),
    );

    let (_, replay) = rpc_call(
        &server,
        "agent_acpSend",
        json!({"frame": hex::encode(&frames[0])}),
        Some(&token),
    )
    .await;
    assert_eq!(replay["error"]["code"], -32050);

    let mut tampered = frames[1].clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0x01;
    let (_, bad) = rpc_call(
        &server,
        "agent_acpSend",
        json!({"frame": hex::encode(&tampered)}),
        Some(&token),
    )
    .await;
    assert!(bad.get("error").is_some());

    let oversized = vec![0u8; strangecoin_api::MAX_ACP_RELAY_BYTES + 1];
    let (_, too_large) = rpc_call(
        &server,
        "agent_acpSend",
        json!({"frame": hex::encode(&oversized)}),
        Some(&token),
    )
    .await;
    assert_eq!(too_large["error"]["code"], -32602);

    let (_, no_session) = rpc_call(
        &server,
        "agent_acpSend",
        json!({"frame": hex::encode(&frames[1])}),
        None,
    )
    .await;
    assert_eq!(no_session["error"]["code"], -32048);
}
