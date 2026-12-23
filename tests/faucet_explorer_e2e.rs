//! S4-ui-P03: faucet -> explorer end-to-end evidence on a real devnet chain.
//!
//! One `BlockchainFacade` is shared by the JSON-RPC, explorer REST and faucet
//! listeners (three loopback ports), so no second process fights for the
//! RocksDB lock. A signed `POST /fund` is looked up through the explorer's
//! `GET /api/v1/txs/{txid}`; a fresh faucet tx is pending (`height: null`),
//! which is reported honestly rather than claimed as confirmed.

#![cfg(all(feature = "faucet", feature = "explorer"))]

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use strangecoin::devnet_core::{dev_account_address, dev_account_addresses, DEVNET_ONLY_MNEMONIC};
use strangecoin::faucet::{
    router, Captcha, FaucetConfig, FaucetLimiter, FaucetState, HotWallet, Ledger,
};
use strangecoin::test_support::{random_port, TestDir};
use strangecoin::BlockchainFacade;
use strangecoin_api::explorer::{ExplorerConfig, ExplorerServer};
use strangecoin_api::{ChainBackend, JsonRpcServer, RpcServerConfig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

async fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> (u16, Value) {
    let mut stream = timeout(
        Duration::from_secs(5),
        TcpStream::connect(("127.0.0.1", port)),
    )
    .await
    .expect("connect timeout")
    .expect("listener");
    let body = body.unwrap_or("");
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    timeout(Duration::from_secs(5), stream.read_to_end(&mut raw))
        .await
        .expect("response timeout")
        .expect("read response");
    let split = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("http header terminator");
    let head = String::from_utf8_lossy(&raw[..split]);
    let status: u16 = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|value| value.parse().ok())
        .expect("http status");
    let result = serde_json::from_slice(&raw[split + 4..]).unwrap_or(Value::Null);
    (status, result)
}

async fn wait_tcp(port: u16, label: &str) {
    for _ in 0..200 {
        if TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("{label} did not listen on 127.0.0.1:{port}");
}

fn distinct_ports() -> (u16, u16, u16) {
    let first = random_port();
    let mut second = random_port();
    while second == first {
        second = random_port();
    }
    let mut third = random_port();
    while third == first || third == second {
        third = random_port();
    }
    (first, second, third)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn funded_txid_is_visible_in_the_explorer() {
    let dir = TestDir::new("faucet_explorer_e2e");
    let (rpc_port, ws_port, explorer_port) = distinct_ports();
    let faucet_port = loop {
        let port = random_port();
        if port != rpc_port && port != ws_port && port != explorer_port {
            break port;
        }
    };

    let chain_dir = dir.path().join("chain");
    let state_dir = dir.path().join("state");
    let limiter_dir = dir.path().join("limiter");
    std::fs::create_dir_all(&state_dir).unwrap();

    let facade: Arc<BlockchainFacade> = Arc::new(BlockchainFacade::open_local(&chain_dir, 3));
    facade.set_allow_grant_blocks(true);
    facade.set_allow_zero_state_root(true);
    facade.set_devnet_enabled(true).unwrap();

    let config = FaucetConfig {
        state_path: state_dir.clone(),
        amount_per_request: 1,
        min_balance: 1,
        chain_id: 3,
        ..Default::default()
    };
    let (wallet, keystore) = HotWallet::init(&config, "testpass", DEVNET_ONLY_MNEMONIC).unwrap();
    let hot_address = wallet.address().unwrap();

    let mut addresses = dev_account_addresses().unwrap();
    if !addresses.contains(&hot_address) {
        addresses.push(hot_address);
    }
    facade.devnet_prefund(&addresses, 1000, 1).unwrap();

    let config = FaucetConfig {
        keystore_path: keystore,
        listen_addr: format!("127.0.0.1:{faucet_port}"),
        rpc_http: format!("127.0.0.1:{rpc_port}"),
        ..config
    };
    let limiter = Arc::new(FaucetLimiter::open(&limiter_dir, Arc::new(|| 0), 1, 1).unwrap());
    let faucet_state = Arc::new(FaucetState::new(
        config,
        Ledger::rpc(
            format!("127.0.0.1:{rpc_port}")
                .parse::<SocketAddr>()
                .unwrap(),
        ),
        wallet,
        limiter,
        Captcha::Disabled,
    ));

    let backend: Arc<dyn ChainBackend> = facade.clone() as Arc<dyn ChainBackend>;
    let shutdown = Arc::new(AtomicBool::new(false));

    let rpc = JsonRpcServer::new(
        RpcServerConfig {
            http_addr: format!("127.0.0.1:{rpc_port}").parse().unwrap(),
            ws_addr: format!("127.0.0.1:{ws_port}").parse().unwrap(),
            ..Default::default()
        },
        Arc::clone(&backend),
    );
    let rpc_shutdown = Arc::clone(&shutdown);
    let rpc_task = tokio::spawn(async move {
        let _ = rpc.serve(rpc_shutdown).await;
    });

    let explorer = ExplorerServer::new(
        ExplorerConfig {
            listen_addr: format!("127.0.0.1:{explorer_port}").parse().unwrap(),
            allowed_origins: vec!["http://127.0.0.1:3000".into()],
            ..Default::default()
        },
        Arc::clone(&backend),
    );
    let explorer_shutdown = Arc::clone(&shutdown);
    let explorer_task = tokio::spawn(async move {
        let _ = explorer.serve(explorer_shutdown).await;
    });

    let faucet_router = router(Arc::clone(&faucet_state));
    let faucet_listener = tokio::net::TcpListener::bind(("127.0.0.1", faucet_port))
        .await
        .unwrap();
    let faucet_task = tokio::spawn(async move {
        let _ = axum::serve(faucet_listener, faucet_router).await;
    });

    wait_tcp(rpc_port, "rpc").await;
    wait_tcp(explorer_port, "explorer").await;
    wait_tcp(faucet_port, "faucet").await;

    let (status, body) = http(faucet_port, "GET", "/status", None).await;
    assert_eq!(status, 200);
    assert_eq!(body["chain_id"], 3);
    assert_eq!(body["captcha_required"], false);
    assert_eq!(body["funds_available"], true);
    assert_eq!(body["fee_sponsorship"]["sponsored"], true);
    assert_eq!(body["fee_sponsorship"]["fees_paid_by"], "faucet_hot_wallet");

    let (status, fees_body) = http(explorer_port, "GET", "/api/v1/fees", None).await;
    assert_eq!(status, 200);
    assert!(fees_body["presets"].is_object());
    assert!(fees_body["active"].is_boolean());

    let recipient = dev_account_address(1).unwrap();
    let payload = json!({ "address": recipient, "captcha_token": "" }).to_string();
    let (status, body) = http(faucet_port, "POST", "/fund", Some(&payload)).await;
    assert_eq!(status, 200, "fund failed: {body}");
    let txid = body["txid"].as_str().expect("txid").to_string();
    assert!(txid.starts_with("0x"));

    let (status, explorer_body) =
        http(explorer_port, "GET", &format!("/api/v1/txs/{txid}"), None).await;
    assert_eq!(status, 200, "txid not visible in explorer: {explorer_body}");
    assert_eq!(explorer_body["txid"], json!(txid));
    assert_eq!(explorer_body["height"], Value::Null);
    assert!(explorer_body["receipt_available"] == false);
    assert_eq!(explorer_body["fee_breakdown"]["available"], false);
    assert_eq!(explorer_body["value"], json!(1));

    let (status, second) = http(faucet_port, "POST", "/fund", Some(&payload)).await;
    assert_eq!(status, 429);
    assert_eq!(second["error"], "rate_limited");

    shutdown.store(true, Ordering::SeqCst);
    faucet_task.abort();
    rpc_task.abort();
    explorer_task.abort();
}
