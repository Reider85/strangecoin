//! S4-core-P04 end-to-end acceptance tests (КГ 1–4).
//!
//! Drives the real node binary in `devnet start` mode over JSON-RPC — not an
//! in-process mock — using the same subprocess/tempdir/port pattern as
//! `tests/sdk_e2e.rs`. `tests/two_clients.rs` is deliberately untouched.

mod common;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serde_json::json;
use strangecoin::consensus::{CHAIN_ID_REGTEST, CHAIN_ID_TESTNET};
use strangecoin::devnet_core::{
    dev_account_addresses, dev_account_secret, mine_instant, prefund_devnet, DEVNET_CHAIN_ID,
    DEVNET_PREFUND_AMOUNT,
};
use strangecoin::storage::export_snapshot;
use strangecoin_api::backend::{BackendError, ChainBackend};
use strangecoin_sdk::InMemorySigner;
use strangecoin_sdk::RpcClient;
use strangecoin_wallet::Signer;

struct DevnetGuard(Child);

impl Drop for DevnetGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_for_port(port: u16, label: &str) {
    for _ in 0..200 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("devnet {label} listener on {port} never became ready");
}

fn wait_for_rpc(port: u16) {
    wait_for_port(port, "RPC");
}

fn spawn_devnet(args: &[String], http_port: u16, ws_port: u16) -> (DevnetGuard, RpcClient) {
    let child = Command::new(env!("CARGO_BIN_EXE_strangecoin"))
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("devnet process must start");
    wait_for_rpc(http_port);
    let client = RpcClient::new(
        SocketAddr::from(([127, 0, 0, 1], http_port)),
        SocketAddr::from(([127, 0, 0, 1], ws_port)),
    );
    (DevnetGuard(child), client)
}

fn start_args(data_dir: &Path, http_port: u16, ws_port: u16, extra: &[String]) -> Vec<String> {
    let mut args = vec![
        "start".to_string(),
        "--data-dir".to_string(),
        data_dir.display().to_string(),
        "--rpc-port".to_string(),
        http_port.to_string(),
        "--ws-port".to_string(),
        ws_port.to_string(),
    ];
    args.extend_from_slice(extra);
    let mut full = vec!["devnet".to_string()];
    full.extend(args);
    full
}

fn ports() -> (u16, u16) {
    let http = common::random_port();
    let mut ws = common::random_port();
    while ws == http {
        ws = common::random_port();
    }
    (http, ws)
}

#[tokio::test]
async fn devnet_start_prefunds_ten_accounts_over_rpc() {
    let dir = common::TestDir::new("devnet_prefund");
    let data = dir.path().join("chain");
    let (http, ws) = ports();
    let (_guard, client) = spawn_devnet(&start_args(&data, http, ws, &[]), http, ws);

    assert_eq!(client.chain_id().await.unwrap(), CHAIN_ID_REGTEST as u64);
    let tip = client.sc_get_tip().await.unwrap().unwrap();
    assert_eq!(tip["height"], json!("0x1"));
    for address in dev_account_addresses().unwrap() {
        assert_eq!(
            client.get_balance(&address, "latest").await.unwrap(),
            DEVNET_PREFUND_AMOUNT,
            "pre-funded balance for {address}"
        );
    }
    assert_eq!(client.block_number().await.unwrap(), 1);
}

/// BF-S4-P06 / ADR-0036 Amendment C: the opt-in explorer listener is served
/// from the same facade as RPC, so the browser harness has a live backend.
#[cfg(feature = "explorer")]
#[tokio::test]
async fn devnet_explorer_listener_serves_health_from_same_facade() {
    use std::io::{Read, Write};

    let dir = common::TestDir::new("devnet_explorer");
    let (http, ws) = ports();
    let mut explorer = common::random_port();
    while explorer == http || explorer == ws {
        explorer = common::random_port();
    }
    let extra = vec!["--explorer-port".to_string(), explorer.to_string()];
    let (_guard, _client) = spawn_devnet(
        &start_args(&dir.path().join("chain"), http, ws, &extra),
        http,
        ws,
    );
    wait_for_port(explorer, "explorer");

    let mut stream = std::net::TcpStream::connect(("127.0.0.1", explorer)).unwrap();
    write!(
        stream,
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.contains("\"status\":\"healthy\""), "{response}");
    assert!(response.contains("\"chain_id\":3"), "{response}");
    assert!(response.contains("\"tip\":1"), "{response}");
}

#[tokio::test]
async fn devnet_mine_100_is_deterministic_and_height_based() {
    let dir_a = common::TestDir::new("devnet_mine_a");
    let dir_b = common::TestDir::new("devnet_mine_b");
    let (http_a, ws_a) = ports();
    let (http_b, ws_b) = ports();
    let (_guard_a, client_a) = spawn_devnet(
        &start_args(&dir_a.path().join("a"), http_a, ws_a, &[]),
        http_a,
        ws_a,
    );
    let (_guard_b, client_b) = spawn_devnet(
        &start_args(&dir_b.path().join("b"), http_b, ws_b, &[]),
        http_b,
        ws_b,
    );

    let mined_a = client_a.sc_devnet_mine(100).await.unwrap();
    let mined_b = client_b.sc_devnet_mine(100).await.unwrap();
    assert_eq!(
        mined_a, mined_b,
        "two fresh devnets must mine identical blocks"
    );
    assert_eq!(mined_a["count"], json!(100));
    assert_eq!(client_a.block_number().await.unwrap(), 101);

    // timestamp policy: height × fixed_delta (delta = 1s).
    let block = client_a
        .get_block_by_number("0x2", false)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(block["number"], json!("0x2"));
    assert_eq!(block["timestamp"], json!("0x2"));

    // The literal CLI form from the КГ must reach the running node.
    let output = Command::new(env!("CARGO_BIN_EXE_strangecoin"))
        .args(["devnet", "mine", "2", "--rpc-port", &http_a.to_string()])
        .output()
        .expect("sc devnet mine must run");
    assert!(output.status.success(), "devnet mine CLI failed");
    let mined: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("devnet mine prints JSON");
    assert_eq!(mined["count"], json!(2));
    assert_eq!(client_a.block_number().await.unwrap(), 103);
}

#[tokio::test]
async fn devnet_fork_from_snapshot_restores_state_root() {
    let source = common::TestDir::new("devnet_fork_source");
    let snapshot_path: PathBuf = source.path().join("devnet.scsnap");
    let expected_root = {
        let facade = common::create_test_blockchain(source.path());
        facade
            .set_devnet_enabled(true)
            .expect("regtest facade must accept devnet mode");
        prefund_devnet(&facade).unwrap();
        let blocks = mine_instant(&facade, 3).unwrap();
        let header = export_snapshot(
            facade.storage_engine().as_ref(),
            &snapshot_path,
            DEVNET_CHAIN_ID,
        )
        .unwrap();
        assert_eq!(header.height, blocks.last().unwrap().index);
        header.state_root
    };

    let target = common::TestDir::new("devnet_fork_target");
    let (http, ws) = ports();
    let extra = vec![
        "--fork-from-snapshot".to_string(),
        snapshot_path.display().to_string(),
    ];
    let (_guard, client) = spawn_devnet(
        &start_args(&target.path().join("forked"), http, ws, &extra),
        http,
        ws,
    );
    let tip = client.sc_get_tip().await.unwrap().unwrap();
    assert_eq!(tip["height"], json!("0x4"));
    assert_eq!(
        tip["stateRoot"].as_str().unwrap().trim_start_matches("0x"),
        hex::encode(expected_root)
    );
    for address in dev_account_addresses().unwrap() {
        assert_eq!(client.get_balance(&address, "latest").await.unwrap(), 1000);
    }
}

#[tokio::test]
async fn dev_mnemonic_keys_are_isolated_to_regtest() {
    let addresses = dev_account_addresses().unwrap();
    let signer = InMemorySigner::new(dev_account_secret(0).unwrap(), DEVNET_CHAIN_ID).unwrap();
    let mut tx = strangecoin_core::Transaction::transfer(
        &addresses[0],
        &addresses[1],
        1,
        1,
        DEVNET_CHAIN_ID,
    );
    signer
        .sign_transaction(&mut tx, "m/44'/1234'/0'/0/0")
        .unwrap();

    let dir = common::TestDir::new("devnet_isolation");
    let testnet = common::create_test_blockchain_for_network(dir.path(), CHAIN_ID_TESTNET);
    assert!(
        testnet.set_devnet_enabled(true).is_err(),
        "devnet mode must refuse chain_id 2"
    );
    let error = ChainBackend::submit_tx(&testnet, tx).unwrap_err();
    assert!(
        matches!(error, BackendError::Rejected(_)),
        "testnet node must reject a chain_id=3 DEV transaction: {error}"
    );
}
