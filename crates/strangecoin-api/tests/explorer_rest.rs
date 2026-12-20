#![cfg(feature = "explorer")]

//! S4-core-P05: REST determinism, O(1) search, rate limit, read-only refusal.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode};
use serde_json::Value;
use strangecoin_api::backend::{ChainBackend, ChainEvent, ConfirmedTx, MockChainBackend};
use strangecoin_api::event_index::{EventLogIndex, EventPage, EventQuery, IndexedLog};
use strangecoin_api::explorer::{ExplorerConfig, ExplorerServer, ExplorerState};
use strangecoin_core::state::witness::StateWitness;
use strangecoin_core::types::{AccountState, Block, Transaction, ValidatorDepositTx};
use strangecoin_core::vm::{ExecutionResult, Receipt};
use tokio::sync::mpsc;
use tower::ServiceExt;

fn block(height: u64) -> Block {
    Block {
        scip_signals: 0,
        base_fee_per_gas: 0,
        index: height,
        timestamp: 100 + height,
        transactions: Vec::new(),
        previous_hash: "00".repeat(32),
        hash: format!("{:064x}", height),
        nonce: 7,
        target: "ff".repeat(32),
        consensus_version: 1,
        state_root: [0x11; 32],
        tx_root: [0x22; 32],
        receipts_root: [0x33; 32],
    }
}

const TIP: u64 = 50;

fn fixture() -> MockChainBackend {
    let mut backend = MockChainBackend::default();
    for height in 1..=TIP {
        let tx = Transaction::transfer("sc1alice", "sc1bob", 100, height, 1337);
        let mut unit = block(height);
        unit.transactions = vec![tx.clone()];
        backend.confirmed.push(ConfirmedTx {
            tx,
            height,
            index: 0,
        });
        backend.chain.push(unit);
    }
    backend
        .accounts
        .insert("sc1alice".into(), AccountState::eoa(1_000, 50));
    backend
        .accounts
        .insert("sc1bob".into(), AccountState::eoa(5_000, 0));
    backend
}

fn server() -> ExplorerServer {
    let config = ExplorerConfig {
        requests_per_minute: 600,
        max_limit: 20,
        scan_blocks: 50,
        ..ExplorerConfig::default()
    };
    ExplorerServer::new(config, Arc::new(fixture()))
}

async fn call(
    server: &ExplorerServer,
    method: Method,
    uri: &str,
) -> (StatusCode, String, String, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::empty())
        .expect("request");
    request.extensions_mut().insert(ConnectInfo(
        "127.0.0.1:1234".parse::<SocketAddr>().expect("loopback"),
    ));
    let response = server.router().oneshot(request).await.expect("router");
    let status = response.status();
    let cache = response
        .headers()
        .get("cache-control")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let text = String::from_utf8(bytes.to_vec()).expect("utf8");
    let json = serde_json::from_str(&text).unwrap_or(Value::Null);
    (status, text, cache, json)
}

/// Counts point-get calls so the search test proves a bounded number of
/// backend reads (the real facade resolves each via S3-P09 O(1) indices).
struct CountingBackend {
    inner: MockChainBackend,
    height_reads: AtomicUsize,
    hash_reads: AtomicUsize,
    tx_reads: AtomicUsize,
}

impl ChainBackend for CountingBackend {
    fn chain_id(&self) -> u32 {
        self.inner.chain_id()
    }
    fn tip_height(&self) -> Option<u64> {
        self.inner.tip_height()
    }
    fn block_by_height(&self, height: u64) -> Option<Block> {
        self.height_reads.fetch_add(1, Ordering::Relaxed);
        self.inner.block_by_height(height)
    }
    fn block_by_hash(&self, hash_hex: &str) -> Option<Block> {
        self.hash_reads.fetch_add(1, Ordering::Relaxed);
        self.inner.block_by_hash(hash_hex)
    }
    fn get_balance(&self, address: &str) -> u64 {
        self.inner.get_balance(address)
    }
    fn get_nonce(&self, address: &str) -> u64 {
        self.inner.get_nonce(address)
    }
    fn get_account(&self, address: &str) -> Option<AccountState> {
        self.inner.get_account(address)
    }
    fn get_code(&self, address: &str) -> Option<Vec<u8>> {
        self.inner.get_code(address)
    }
    fn get_storage_at(&self, address: &str, slot: &[u8; 32]) -> Option<[u8; 32]> {
        self.inner.get_storage_at(address, slot)
    }
    fn confirmed_tx(&self, txid: &[u8; 32]) -> Option<ConfirmedTx> {
        self.tx_reads.fetch_add(1, Ordering::Relaxed);
        self.inner.confirmed_tx(txid)
    }
    fn pending_tx(&self, txid: &[u8; 32]) -> Option<Transaction> {
        self.inner.pending_tx(txid)
    }
    fn tip_receipt(&self, txid: &[u8; 32]) -> Option<Receipt> {
        self.inner.tip_receipt(txid)
    }
    fn tip_receipts(&self) -> Vec<Receipt> {
        self.inner.tip_receipts()
    }
    fn mempool_entries(&self) -> Vec<Transaction> {
        self.inner.mempool_entries()
    }
    fn submit_tx(
        &self,
        tx: Transaction,
    ) -> Result<[u8; 32], strangecoin_api::backend::BackendError> {
        self.inner.submit_tx(tx)
    }
    fn call(
        &self,
        address: &str,
        calldata: Vec<u8>,
        gas_limit: u64,
    ) -> Result<ExecutionResult, strangecoin_api::backend::BackendError> {
        self.inner.call(address, calldata, gas_limit)
    }
    fn witness(&self, height: u64) -> Result<StateWitness, strangecoin_api::backend::BackendError> {
        self.inner.witness(height)
    }
    fn subscribe_events(&self) -> mpsc::Receiver<ChainEvent> {
        self.inner.subscribe_events()
    }
    fn gas_price(&self) -> u64 {
        self.inner.gas_price()
    }
}

#[tokio::test]
async fn pagination_is_deterministic_and_bounded() {
    let server = server();
    let first = call(&server, Method::GET, "/api/v1/blocks?limit=5").await;
    let second = call(&server, Method::GET, "/api/v1/blocks?limit=5").await;
    assert_eq!(first.0, StatusCode::OK);
    assert_eq!(
        first.1, second.1,
        "repeated requests must be byte-identical"
    );
    assert_eq!(first.3["items"].as_array().map(Vec::len), Some(5));
    assert_eq!(first.3["limit"], 5);
    assert!(first.3["next_cursor"].is_string());

    let page_two = call(&server, Method::GET, "/api/v1/blocks?cursor=45&limit=5").await;
    assert_ne!(first.1, page_two.1);
    assert_eq!(page_two.3["items"][0]["height"], 45);

    let over = call(&server, Method::GET, "/api/v1/blocks?cursor=999&limit=5").await;
    assert_eq!(over.0, StatusCode::BAD_REQUEST);
    let clamped = call(&server, Method::GET, "/api/v1/blocks?limit=1000").await;
    assert_eq!(clamped.3["limit"], 20, "per-node cap must clamp the client");
}

#[tokio::test]
async fn search_golden_vectors_and_point_lookups() {
    let backend = Arc::new(CountingBackend {
        inner: fixture(),
        height_reads: AtomicUsize::new(0),
        hash_reads: AtomicUsize::new(0),
        tx_reads: AtomicUsize::new(0),
    });
    let config = ExplorerConfig {
        scan_blocks: 50,
        ..ExplorerConfig::default()
    };
    let server = ExplorerServer::new(config, backend.clone());

    let expected_tx = Transaction::transfer("sc1alice", "sc1bob", 100, 7, 1337);
    let txid = format!(
        "0x{}",
        hex::encode(strangecoin_core::serialize::txid(&expected_tx))
    );
    let by_tx = call(&server, Method::GET, &format!("/api/v1/search?q={txid}")).await;
    assert_eq!(by_tx.3["hit"]["kind"], "tx");
    assert_eq!(by_tx.3["hit"]["url"], format!("/tx/{txid}"));
    assert_eq!(backend.height_reads.load(Ordering::Relaxed), 0);
    assert_eq!(backend.tx_reads.load(Ordering::Relaxed), 1);

    let hash7 = format!("0x{:064x}", 7);
    let by_hash = call(&server, Method::GET, &format!("/api/v1/search?q={hash7}")).await;
    assert_eq!(by_hash.3["hit"]["kind"], "block");
    assert_eq!(by_hash.3["hit"]["height"], 7);
    assert_eq!(backend.hash_reads.load(Ordering::Relaxed), 1);
    assert_eq!(backend.height_reads.load(Ordering::Relaxed), 0);

    let by_height = call(&server, Method::GET, "/api/v1/search?q=7").await;
    assert_eq!(by_height.3["hit"]["kind"], "block");
    assert_eq!(by_height.3["hit"]["height"], 7);
    assert_eq!(backend.height_reads.load(Ordering::Relaxed), 1);

    let by_address = call(&server, Method::GET, "/api/v1/search?q=sc1alice").await;
    assert_eq!(by_address.3["hit"]["kind"], "address");
    assert_eq!(by_address.3["hit"]["scan_truncated"].as_bool(), Some(true));

    let unknown = call(&server, Method::GET, "/api/v1/search?q=nonsense").await;
    assert_eq!(unknown.0, StatusCode::OK);
    assert!(unknown.3["hit"].is_null());
    let bad = call(&server, Method::GET, "/api/v1/search?q=").await;
    assert_eq!(bad.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn validator_deposit_projects_deterministically() {
    let deposit_tx = Transaction::ValidatorDeposit(ValidatorDepositTx {
        from: "sc1alice".into(),
        validator: "sc1validator".into(),
        amount: 1_000,
        max_fee_per_gas: 0,
        max_priority_fee_per_gas: 0,
        nonce: 1,
        chain_id: 1337,
        signature: Vec::new(),
    });
    let txid = format!(
        "0x{}",
        hex::encode(strangecoin_core::serialize::txid(&deposit_tx))
    );
    let mut backend = fixture();
    backend.confirmed.push(ConfirmedTx {
        tx: deposit_tx.clone(),
        height: 7,
        index: 1,
    });
    let block7 = backend
        .chain
        .iter_mut()
        .find(|block| block.index == 7)
        .expect("fixture block 7");
    block7.transactions.push(deposit_tx);
    let server = ExplorerServer::new(
        ExplorerConfig {
            max_limit: 20,
            scan_blocks: 50,
            ..ExplorerConfig::default()
        },
        Arc::new(backend),
    );

    let first = call(&server, Method::GET, &format!("/api/v1/txs/{txid}")).await;
    let second = call(&server, Method::GET, &format!("/api/v1/txs/{txid}")).await;
    assert_eq!(first.0, StatusCode::OK);
    assert_eq!(
        first.1, second.1,
        "repeated requests must be byte-identical"
    );
    assert_eq!(first.3["kind"], "validator_deposit");
    assert_eq!(first.3["height"], 7);
    assert_eq!(first.3["index"], 1);
    assert_eq!(first.3["from"], "sc1alice");
    assert_eq!(first.3["to"], "sc1validator");
    assert_eq!(first.3["value"], 1_000);
    assert_eq!(first.3["nonce"], 1);
    assert_eq!(first.3["input"], "0x");
    assert_eq!(first.3["gas_limit"], 0);

    let txs = call(&server, Method::GET, "/api/v1/blocks/7/txs").await;
    assert_eq!(txs.0, StatusCode::OK);
    let items = txs.3["items"].as_array().expect("tx items");
    assert_eq!(items.len(), 2);
    assert_eq!(items[1]["txid"], txid);
    assert_eq!(items[1]["kind"], "validator_deposit");
    assert_eq!(items[1]["to"], "sc1validator");
    assert_eq!(items[1]["value"], 1_000);
}

#[tokio::test]
async fn rate_limit_is_deterministic_with_injected_clock() {
    let config = ExplorerConfig {
        requests_per_minute: 60,
        ..ExplorerConfig::default()
    };
    let run = || async {
        let state = ExplorerState::with_clock(config.clone(), Arc::new(fixture()), || 1_000);
        let router = strangecoin_api::explorer::explorer_router(state);
        let mut statuses = Vec::new();
        for _ in 0..11 {
            let mut request = Request::builder()
                .uri("/health")
                .body(Body::empty())
                .expect("request");
            request.extensions_mut().insert(ConnectInfo(
                "127.0.0.1:1234".parse::<SocketAddr>().expect("loopback"),
            ));
            let response = router.clone().oneshot(request).await.expect("router");
            statuses.push(response.status());
        }
        statuses
    };
    let first = run().await;
    let second = run().await;
    assert_eq!(first, second);
    assert_eq!(
        first
            .iter()
            .filter(|status| **status == StatusCode::OK)
            .count(),
        10
    );
    assert_eq!(first[10], StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn write_methods_are_refused_and_cache_headers_are_honest() {
    let server = server();
    let post = call(&server, Method::POST, "/api/v1/blocks").await;
    assert_eq!(post.0, StatusCode::METHOD_NOT_ALLOWED);
    let post_txs = call(&server, Method::POST, "/api/v1/events").await;
    assert_eq!(post_txs.0, StatusCode::METHOD_NOT_ALLOWED);

    let expected_tx = Transaction::transfer("sc1alice", "sc1bob", 100, 7, 1337);
    let txid = format!(
        "0x{}",
        hex::encode(strangecoin_core::serialize::txid(&expected_tx))
    );
    let detail = call(&server, Method::GET, &format!("/api/v1/txs/{txid}")).await;
    assert_eq!(detail.0, StatusCode::OK);
    assert_eq!(detail.3["height"], 7);
    assert!(
        !detail.3["receipt_available"].as_bool().unwrap_or(true),
        "non-tip receipts are absent"
    );
    assert!(detail.2.contains("max-age"));

    let tip_tx = Transaction::transfer("sc1alice", "sc1bob", 100, TIP, 1337);
    let tip_txid = format!(
        "0x{}",
        hex::encode(strangecoin_core::serialize::txid(&tip_tx))
    );
    let tip_detail = call(&server, Method::GET, &format!("/api/v1/txs/{tip_txid}")).await;
    assert_eq!(tip_detail.3["height"], TIP);

    let events = call(
        &server,
        Method::GET,
        "/api/v1/events?from_block=1&to_block=1",
    )
    .await;
    assert_eq!(events.0, StatusCode::OK);
    assert_eq!(events.3["historical_available"].as_bool(), Some(false));
    assert!(events.2.contains("no-store"));

    let eoa = call(&server, Method::GET, "/api/v1/contracts/sc1alice").await;
    assert_eq!(eoa.0, StatusCode::OK);
    assert!(eoa.3["storage_root"].is_null());
    assert_eq!(eoa.3["abi_available"].as_bool(), Some(false));

    let missing = call(&server, Method::GET, "/api/v1/contracts/sc1unknown").await;
    assert_eq!(missing.0, StatusCode::NOT_FOUND);
}

/// Injected event index: one historical row below tip with an honest coverage
/// envelope. No clock/RNG, deterministic output (V-21).
#[derive(Clone)]
struct FixtureEventIndex;

impl EventLogIndex for FixtureEventIndex {
    fn events(&self, _query: &EventQuery) -> std::result::Result<EventPage, String> {
        Ok(EventPage {
            logs: vec![IndexedLog {
                height: 7,
                tx_index: 0,
                log_index: 0,
                address: "sc1contract".into(),
                topics: vec![format!("0x{}", "11".repeat(32))],
                data: "0x2a".into(),
                tx_hash: format!("0x{}", "22".repeat(32)),
            }],
            available_from: Some(5),
            indexed_through: Some(TIP),
        })
    }
}

#[tokio::test]
async fn events_with_live_index_serve_history_below_tip() {
    let server = ExplorerServer::new_with_events(
        ExplorerConfig {
            scan_blocks: 50,
            ..ExplorerConfig::default()
        },
        Arc::new(fixture()),
        Arc::new(FixtureEventIndex),
    );
    let response = call(
        &server,
        Method::GET,
        "/api/v1/events?from_block=5&to_block=10",
    )
    .await;
    assert_eq!(response.0, StatusCode::OK);
    assert_eq!(response.3["source"], "index");
    assert_eq!(response.3["historical_available"].as_bool(), Some(true));
    assert_eq!(response.3["truncated"].as_bool(), Some(false));
    assert_eq!(response.3["available_from"], 5);
    assert_eq!(response.3["items"][0]["block_number"], 7);
    assert_eq!(response.3["items"][0]["data"], "0x2a");
}

#[tokio::test]
async fn events_without_index_mark_incomplete_ranges_honestly() {
    let server = server();
    let response = call(
        &server,
        Method::GET,
        "/api/v1/events?from_block=1&to_block=1",
    )
    .await;
    assert_eq!(response.0, StatusCode::OK);
    assert_eq!(response.3["source"], "tip-only");
    assert_eq!(response.3["historical_available"].as_bool(), Some(false));
    assert_eq!(response.3["truncated"].as_bool(), Some(true));
    assert_eq!(response.3["available_from"], TIP);
}

#[tokio::test]
async fn call_proxy_uses_read_only_vm_and_refuses_writes() {
    let server = server();
    let ok = call(
        &server,
        Method::GET,
        "/api/v1/contracts/sc1alice/call?data=0x00",
    )
    .await;
    assert_eq!(ok.0, StatusCode::OK);
    assert_eq!(ok.3["return_data"], "0x");
    assert_eq!(ok.3["status"], "success");

    let post = call(
        &server,
        Method::POST,
        "/api/v1/contracts/sc1alice/call?data=0x00",
    )
    .await;
    assert_eq!(post.0, StatusCode::METHOD_NOT_ALLOWED);

    let oversized = format!("0x{}", "00".repeat(2_049));
    let bad = call(
        &server,
        Method::GET,
        &format!("/api/v1/contracts/sc1alice/call?data={oversized}"),
    )
    .await;
    assert_eq!(bad.0, StatusCode::BAD_REQUEST);

    let missing = call(&server, Method::GET, "/api/v1/contracts/sc1unknown/call").await;
    assert_eq!(missing.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn search_does_not_hit_an_unknown_bech32_address() {
    let server = server();
    let response = call(&server, Method::GET, "/api/v1/search?q=sc1nonexistent").await;
    assert_eq!(response.0, StatusCode::OK);
    assert!(
        response.3["hit"].is_null(),
        "bech32 prefix alone is not a search hit"
    );
}

#[tokio::test]
async fn contract_view_has_unified_verification_marker() {
    let server = server();
    let response = call(&server, Method::GET, "/api/v1/contracts/sc1alice").await;
    assert_eq!(response.0, StatusCode::OK);
    assert_eq!(response.3["verification"], "unavailable");
}
