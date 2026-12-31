//! AI-P06: live `agent_*` RPC tests.
//!
//! In-process cases run with default features. The full
//! session → batch → block → indexer → getActivity flow needs the opt-in
//! `indexer` feature (a real `IndexerStore` + EventBus bridge), so it is
//! gated separately — same pattern as `tests/indexer.rs`.

#![cfg(feature = "rpc")]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use secp256k1::{Message, PublicKey, Secp256k1, SecretKey};
use serde_json::{json, Value};
use strangecoin::test_support::{create_test_blockchain, TestDir};
use strangecoin_api::methods::MethodRegistry;
use strangecoin_api::session::SessionMetadata;
use strangecoin_api::{
    ActivityIndex, AgentBackend, AgentError, AgentSession, AgentSessionManager, AgentSessionStore,
    ApiContext, BatchStore, ChallengeSink, ChallengeStore, HeightNow, ServerConfig, SignerMode,
    UnavailableIndex,
};
use strangecoin_core::economics::fee_market::TRANSFER_GAS_COST;
use strangecoin_core::types::AgentId;

fn engine_facade(dir: &TestDir) -> strangecoin::BlockchainFacade {
    create_test_blockchain(dir.path())
}

fn height_cell(initial: u64) -> (HeightNow, Arc<AtomicU64>) {
    let cell = Arc::new(AtomicU64::new(initial));
    let clock = Arc::clone(&cell);
    (Arc::new(move || clock.load(Ordering::Relaxed)), cell)
}

#[allow(clippy::too_many_arguments)]
fn live_context(
    facade: &strangecoin::BlockchainFacade,
    clock: HeightNow,
    signer: SignerMode,
    subkey_seed: Option<[u8; 32]>,
    batch_executor: String,
    escrow_vault: String,
    activity: Arc<dyn ActivityIndex>,
) -> (Arc<ApiContext>, ServerConfig) {
    let engine = facade.storage_engine();
    let auth = Arc::new(strangecoin_api::auth::AuthMiddleware::new());
    let challenges = Arc::new(ChallengeStore::new_height(
        100,
        Arc::clone(&clock),
        Arc::new(strangecoin::storage::MetaChallengeSink::new(Arc::clone(
            &engine,
        ))) as Arc<dyn ChallengeSink>,
    ));
    let sessions = Arc::new(AgentSessionManager::new_height_based(
        Arc::new(strangecoin::storage::MetaSessionStore::new(Arc::clone(
            &engine,
        ))) as Arc<dyn AgentSessionStore>,
        auth.auth().clone(),
        100,
        10,
        Arc::clone(&clock),
    ));
    let config = Arc::new(ServerConfig {
        listen_addr: "127.0.0.1:9002".parse().unwrap(),
        session_timeout: 100,
        max_sessions_per_agent: 10,
        enable_cors: false,
        enable_rate_limit: false,
        rate_limit_per_minute: 600,
        challenge_ttl_sec: 100,
        subkey_seed,
        batch_executor,
        escrow_vault,
        batch_gas_limit: 200_000,
        activity_scan_blocks: 1_000,
    });
    let backend = Arc::new(facade.clone()) as Arc<dyn AgentBackend>;
    let context = Arc::new(ApiContext::new_live(
        sessions,
        auth,
        challenges,
        backend,
        Arc::clone(&config),
        activity,
        clock,
        Arc::new(strangecoin::storage::MetaBatchStore::new(engine)) as Arc<dyn BatchStore>,
        signer,
        Arc::new(strangecoin_api::UnavailableRelay),
    ));
    (context, (*config).clone())
}

fn bootstrap_session() -> AgentSession {
    AgentSession::new_at_height(
        "bootstrap".into(),
        AgentId([0u8; 33]),
        vec![],
        0,
        0,
        SessionMetadata::default(),
    )
}

fn agent_keys(seed: u8) -> (SecretKey, [u8; 33]) {
    let secret = SecretKey::from_slice(&[seed; 32]).expect("valid secret");
    let secp = Secp256k1::new();
    let pubkey = PublicKey::from_secret_key(&secp, &secret).serialize();
    (secret, pubkey)
}

fn sign_challenge(secret: &SecretKey, challenge: [u8; 32]) -> String {
    let secp = Secp256k1::new();
    let message = Message::from_digest(challenge);
    let signature = secp.sign_ecdsa_recoverable(&message, secret);
    let (recovery, compact) = signature.serialize_compact();
    let mut encoded = compact.to_vec();
    encoded.push(recovery.to_i32() as u8);
    hex::encode(encoded)
}

async fn open_session(context: &Arc<ApiContext>, secret: &SecretKey, pubkey: [u8; 33]) -> String {
    let mut methods = MethodRegistry::new();
    methods.register_all_live(context);
    let session = bootstrap_session();
    let challenge = methods
        .execute_method(
            "agent_getSession",
            &session,
            Some(json!({ "agent_pubkey": hex::encode(pubkey) })),
        )
        .await
        .expect("challenge issuance");
    let challenge_id = challenge["challenge_id"]
        .as_str()
        .expect("challenge_id")
        .to_owned();
    let challenge_bytes: [u8; 32] =
        hex::decode(challenge["challenge"].as_str().expect("challenge bytes"))
            .expect("hex challenge")
            .as_slice()
            .try_into()
            .expect("32-byte challenge");
    let opened = methods
        .execute_method(
            "agent_getSession",
            &session,
            Some(json!({
                "agent_pubkey": hex::encode(pubkey),
                "challenge_id": challenge_id,
                "challenge_signature": sign_challenge(secret, challenge_bytes)
            })),
        )
        .await
        .expect("session open with a real secp256k1 signature");
    opened["session_id"]
        .as_str()
        .expect("session_id")
        .to_owned()
}

fn transfer_entry(to: &str, amount: u64, nonce: u64) -> Value {
    json!({
        "sender": "ignored-by-server",
        "receiver": to,
        "to": to,
        "amount": amount,
        "value": amount,
        "nonce": nonce,
        "chain_id": 3,
        "fee": 0,
        "signature": []
    })
}

#[tokio::test]
async fn session_ttl_is_height_based_and_persisted() {
    let dir = TestDir::new("agent_ttl");
    let facade = engine_facade(&dir);
    let (clock, cell) = height_cell(10);
    let (context, _) = live_context(
        &facade,
        clock,
        SignerMode::None,
        None,
        String::new(),
        String::new(),
        Arc::new(UnavailableIndex),
    );
    let (secret, pubkey) = agent_keys(0x11);
    let session_id = open_session(&context, &secret, pubkey).await;
    assert!(context
        .session_manager
        .get_session(&session_id)
        .await
        .is_ok());

    // Substituting the height expires the session — no wall clock involved.
    cell.store(110, Ordering::Relaxed);
    let expired = context.session_manager.get_session(&session_id).await;
    assert!(matches!(expired, Err(AgentError::SessionExpired(_))));

    // The record is durably in the `meta` CF (not just the in-memory map).
    let key = strangecoin_storage::schema::meta_key(&format!("agent/session/{session_id}"));
    let raw = facade
        .storage_engine()
        .get(strangecoin_storage::Cf::Meta, &key)
        .expect("meta cf read")
        .expect("session persisted");
    assert!(raw.first() == Some(&1), "canonical session record version");
}

#[tokio::test]
async fn keyless_node_fails_closed_and_stubs_stay_typed() {
    let dir = TestDir::new("agent_keyless");
    let facade = engine_facade(&dir);
    let (clock, _) = height_cell(1);
    let (context, _) = live_context(
        &facade,
        clock,
        SignerMode::None,
        None,
        "sc1batchtarget".into(),
        String::new(),
        Arc::new(UnavailableIndex),
    );
    let (secret, pubkey) = agent_keys(0x22);
    let session_id = open_session(&context, &secret, pubkey).await;
    let session = context
        .session_manager
        .get_session(&session_id)
        .await
        .unwrap();

    let mut methods = MethodRegistry::new();
    methods.register_all_live(&context);
    let batch = methods
        .execute_method(
            "agent_signAndSubmitBatch",
            &session,
            Some(json!({ "transactions": [transfer_entry("sc1target", 1, 1)] })),
        )
        .await;
    let err = batch.expect_err("node without keys must not fabricate a batch");
    assert_eq!(err.json_rpc_code(), -32040);
    assert!(err.to_string().contains("no agent signing key"));
    assert!(facade.mempool_transactions().is_empty());

    // ADR-0032: an unwired paymaster fails closed with a typed error, never
    // -32601 and never a fabricated sponsorship.
    for method in ["agent_sponsorTx", "agent_sponsorTransaction"] {
        let err = methods
            .execute_method(method, &session, Some(json!({})))
            .await
            .expect_err("sponsorship must fail closed without a paymaster");
        assert_eq!(err.json_rpc_code(), -32021);
        assert!(err.to_string().contains("paymaster backend is not wired"));
    }

    let err = methods
        .execute_method("agent_getActivity", &session, Some(json!({})))
        .await
        .expect_err("no indexer must fail closed");
    assert_eq!(err.json_rpc_code(), -32017);

    let cost = methods
        .execute_method(
            "agent_estimateTaskCost",
            &session,
            Some(json!({ "task_spec": { "type": "transfer", "amount": 5 } })),
        )
        .await
        .expect("transfer estimate uses consensus gas");
    assert_eq!(cost["gas_units"], TRANSFER_GAS_COST);
    assert_eq!(cost["fee_quote"]["gas_units"], TRANSFER_GAS_COST);
    assert_eq!(cost["base_fee_per_gas"], 0);
    assert_eq!(cost["fee_market_active"], false);
    assert_eq!(cost["escrow_cost_mode"], "2x_empty_call_proxy");
}

#[tokio::test]
async fn pending_balance_comes_from_the_node_mempool() {
    let dir = TestDir::new("agent_pending");
    let facade = engine_facade(&dir);
    let (clock, _) = height_cell(1);
    let (context, _) = live_context(
        &facade,
        clock,
        SignerMode::None,
        None,
        String::new(),
        String::new(),
        Arc::new(UnavailableIndex),
    );

    let (address, secret) = strangecoin::test_support::generate_keypair();
    facade
        .grant_initial_balance_to_first_wallet(&address)
        .expect("funded mempool sender");
    let confirmed = facade.get_balance(&address);
    let mut tx = strangecoin::Transaction::transfer(
        &address,
        "recipient",
        50,
        facade.next_nonce(&address),
        facade.chain_id(),
    );
    strangecoin::test_support::sign_transaction(&mut tx, &secret);
    facade
        .apply_tx(tx)
        .expect("pending transfer enters the mempool");
    assert_eq!(facade.mempool_transactions().len(), 1);

    let reader = AgentSession::new_at_height(
        "balance-reader".into(),
        AgentId([0u8; 33]),
        vec![strangecoin_api::session::SessionPermission::ReadAccount],
        0,
        0,
        SessionMetadata::default(),
    );
    let mut methods = MethodRegistry::new();
    methods.register_all_live(&context);
    let result = methods
        .execute_method(
            "agent_getBalance",
            &reader,
            Some(json!({ "address": address })),
        )
        .await
        .expect("live balance with a mempool view");
    let pending: u64 = result["pending"]
        .as_str()
        .expect("real pending value")
        .parse()
        .expect("decimal atomic units");
    assert_eq!(result["pending_available"], true);
    assert!(pending < confirmed, "mempool send lowers pending balance");
    assert!(result["pending_note"].is_null());
}

#[test]
fn agent_methods_contain_no_hardcoded_fixtures() {
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("crates/strangecoin-api/src/methods.rs"),
    )
    .expect("methods.rs exists");
    // Test modules are allowed to contain fixture data; the production path
    // is not.
    let source = source
        .split("#[cfg(test)]")
        .next()
        .expect("production section");
    for literal in [
        "act_001",
        "act_002",
        "2024-01-01",
        "0x1234567890abcdef",
        "spon_001",
        "\"nonce\": 42",
        "\"balance\": \"1000000000\"",
    ] {
        assert!(
            !source.contains(literal),
            "hardcoded agent fixture: {literal}"
        );
    }
}

#[tokio::test]
#[cfg(all(feature = "indexer", feature = "net", feature = "vm-wasm"))]
async fn e2e_session_batch_block_indexer_activity() {
    use std::net::{SocketAddr, TcpStream};
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, SystemTime};

    use strangecoin::indexer_bridge;
    use strangecoin::test_support::craft_block_at;
    use strangecoin_api::{derive_session_subkey, subkey_address, AgentApiServer, SessionToken};
    use strangecoin_sdk::rpc::RpcClient;

    let dir = TestDir::new("agent_rpc");
    let indexer_dir = dir.path().join("indexer");
    let facade = Arc::new(engine_facade(&dir));
    facade.set_allow_grant_blocks(true);

    let target = subkey_address(&derive_session_subkey(&[0x43u8; 32], "batch-target"), 3)
        .expect("batch executor address");
    let (clock, cell) = height_cell(facade.tip().map(|b| b.index).unwrap_or(1));
    let shutdown = Arc::new(AtomicBool::new(false));

    let events =
        indexer_bridge::spawn_event_bridge(Arc::clone(&facade.event_bus()), Arc::clone(&shutdown));
    let store = indexer_bridge::open_indexer_store(&indexer_dir).expect("indexer db");
    let options = strangecoin_indexer::IndexerOptions {
        batch_executor: target.clone(),
        faucet_addresses: Vec::new(),
        max_page: 100,
        subgraph_mappings: Vec::new(),
    };
    let service = indexer_bridge::indexer_service(
        Arc::clone(&store),
        Arc::clone(&facade),
        events,
        options,
        Arc::clone(&shutdown),
    );
    service.bootstrap().expect("indexer bootstrap");
    let service_shutdown = Arc::clone(&shutdown);
    tokio::spawn(async move {
        service.run().await;
        drop(service_shutdown)
    });
    let activity: Arc<dyn ActivityIndex> = Arc::new(strangecoin_indexer::IndexerActivityClient {
        store: Arc::clone(&store),
    });

    let (context, mut server_config) = live_context(
        &facade,
        clock,
        SignerMode::NodeSeed,
        Some([0x42u8; 32]),
        target.clone(),
        String::new(),
        activity,
    );
    let port = strangecoin::test_support::random_port();
    let listen_addr = SocketAddr::from(([127, 0, 0, 1], port));
    server_config.listen_addr = listen_addr;
    let server = AgentApiServer::new_live(server_config, context.clone())
        .await
        .expect("live server");
    let server_shutdown = Arc::clone(&shutdown);
    tokio::spawn(async move {
        let _ = server.serve_with_shutdown(server_shutdown).await;
    });
    for _ in 0..200 {
        if TcpStream::connect(listen_addr).is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let client = RpcClient::new(listen_addr, listen_addr);
    let (secret, pubkey) = agent_keys(0x44);
    let challenge: Value = client
        .call(
            "agent_getSession",
            json!([{ "agent_pubkey": hex::encode(pubkey) }]),
        )
        .await
        .expect("challenge over real HTTP");
    let challenge_bytes: [u8; 32] =
        hex::decode(challenge["challenge"].as_str().expect("challenge bytes"))
            .expect("hex challenge")
            .as_slice()
            .try_into()
            .expect("32-byte challenge");

    // The live session id is derived from (pubkey, challenge, height), so
    // its batch subkey address is knowable before the session opens. Fund
    // it while the chain is still genesis-only (devnet prefund gate).
    let mut hasher = blake3::Hasher::new();
    hasher.update(&pubkey);
    hasher.update(&challenge_bytes);
    hasher.update(&cell.load(Ordering::Relaxed).to_be_bytes());
    let expected_session_id = format!("agent_{}", hasher.finalize().to_hex());
    let subkey_addr = subkey_address(
        &derive_session_subkey(&[0x42u8; 32], &expected_session_id),
        3,
    )
    .expect("funded session subkey address");
    facade
        .devnet_prefund(std::slice::from_ref(&subkey_addr), 5_000, 2)
        .expect("prefund deterministic agent subkey");
    facade.save_state();

    let opened: Value = client
        .call(
            "agent_getSession",
            json!([{
                "agent_pubkey": hex::encode(pubkey),
                "challenge_id": challenge["challenge_id"],
                "challenge_signature": sign_challenge(&secret, challenge_bytes)
            }]),
        )
        .await
        .expect("session open over real HTTP");
    let session_id = opened["session_id"]
        .as_str()
        .expect("session_id")
        .to_owned();
    assert_eq!(
        session_id, expected_session_id,
        "session id is deterministic"
    );
    let token = serde_json::to_string(&SessionToken::new(
        session_id.clone(),
        AgentId(pubkey),
        SystemTime::now() + Duration::from_secs(3_600),
    ))
    .expect("serialize session token");

    let batch: Value = client
        .call_with_bearer(
            "agent_signAndSubmitBatch",
            json!([{ "transactions": [transfer_entry(&target, 1, 1)] }]),
            Some(&token),
        )
        .await
        .expect("signed batch submitted");
    assert_eq!(batch["status"], "queued");
    assert_eq!(batch["total_count"], 1);
    let batch_id = batch["batch_id"].as_str().expect("batch id").to_owned();
    let outer_txid = batch["outer_txid"].as_str().expect("outer txid").to_owned();
    assert_eq!(outer_txid.len(), 64);

    // BF-S4-P07: pending is backed by the node's mempool, not a literal "0".
    let balance: Value = client
        .call_with_bearer(
            "agent_getBalance",
            json!([{ "address": subkey_addr }]),
            Some(&token),
        )
        .await
        .expect("balance over live node");
    assert_eq!(balance["pending_available"], true);
    assert!(balance["pending"].as_str().is_some());
    assert!(balance["pending_note"].is_null());

    let status: Value = client
        .call_with_bearer(
            "agent_getBatchStatus",
            json!([{ "batch_id": batch_id }]),
            Some(&token),
        )
        .await
        .expect("batch status");
    assert_eq!(status["status"], "queued");

    // Mine the queued outer tx into a real block; the indexer ingests it via
    // the EventBus bridge (no fixture rows).
    let outer = facade
        .mempool_transactions()
        .into_iter()
        .find(|tx| hex::encode(strangecoin_core::serialize::txid(tx)) == outer_txid)
        .expect("outer batch tx is in the mempool");
    craft_block_at(&facade, vec![outer], 400);
    let tip = facade.tip().expect("crafted block is the tip");
    facade
        .event_bus()
        .publish(strangecoin::events::NodeEvent::BlockApplied {
            height: tip.index,
            hash: tip.hash.clone(),
        });
    cell.store(tip.index, Ordering::Relaxed);

    let mut activity_rows = Vec::new();
    for _ in 0..200 {
        let result: Value = client
            .call_with_bearer(
                "agent_getActivity",
                json!([{ "agent_id": subkey_addr }]),
                Some(&token),
            )
            .await
            .expect("activity over live indexer");
        activity_rows = result["activities"].as_array().cloned().unwrap_or_default();
        let total = result["total_count"].as_u64().expect("real index count");
        assert_eq!(
            result["has_more"],
            total > activity_rows.len() as u64,
            "pagination flags must agree with the index count"
        );
        if activity_rows.iter().any(|row| row["kind"] == "batch") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let batch_row = activity_rows
        .iter()
        .find(|row| row["kind"] == "batch")
        .expect("indexer recorded the on-chain batch tx");
    assert_eq!(batch_row["agent_id"], subkey_addr);
    assert_eq!(batch_row["details"]["entry_count"], 1);

    shutdown.store(true, Ordering::Relaxed);
}
