//! S4-core-P04 end-to-end acceptance tests (КГ 1–4).
//!
//! Drives the real node binary in `devnet start` mode over JSON-RPC — not an
//! in-process mock — using the same subprocess/tempdir/port pattern as
//! `tests/sdk_e2e.rs`. `tests/two_clients.rs` is deliberately untouched.
//!
//! BF-S5-013 adds a live active-fee-market e2e: the literal
//! `sc devnet scip activate 3 --at h` CLI override on a real devnet RocksDB,
//! transfer-loaded blocks and explorer REST `/api/v1/fees` parity with
//! `eth_gasPrice`.

mod common;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use strangecoin::consensus::{CHAIN_ID_REGTEST, CHAIN_ID_TESTNET};
use strangecoin::devnet_core::{
    dev_account_addresses, dev_account_secret, devnet_timestamp, mine_instant, prefund_devnet,
    DEVNET_CHAIN_ID, DEVNET_PREFUND_AMOUNT,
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
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("devnet {label} listener on {port} never became ready");
}

fn wait_for_rpc(port: u16) {
    wait_for_port(port, "RPC");
}

#[cfg(feature = "explorer")]
fn http_get_json(port: u16, path: &str) -> Value {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("explorer listener");
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let split = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("http header terminator");
    let head = String::from_utf8_lossy(&raw[..split]);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    serde_json::from_slice(&raw[split + 4..]).expect("explorer JSON")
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

/// BF-S5-013 (S5-ui-P01 e2e gap): active EIP-1559 fee market end-to-end on a
/// real devnet database, driven through the literal
/// `sc devnet scip activate 3 --at h` CLI override and checked against the
/// explorer REST `/api/v1/fees` + JSON-RPC `eth_gasPrice`.
///
/// Honest FBP: `sc_devnetMine` (`mine_instant`) crafts empty blocks (only the
/// encrypted mempool is drained), and the 10 000-SC regtest genesis cannot pay
/// even one 21 000-gas EIP-1559 transfer (base fee floor 1). This test seeds
/// the same regtest chain-id marker as `devnet start`, runs the real CLI
/// activation, grants the deterministic DEV sender a devnet-only test balance
/// in `Cf::State`, and crafts the transfer-loaded blocks with
/// `test_support::craft_block_at` — no production mining, genesis or consensus
/// behavior changes.
#[cfg(feature = "explorer")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn devnet_active_fee_market_explorer_parity_with_eth_gas_price() {
    use strangecoin::storage::{
        meta_key, state_key, Cf, RocksDbEngine, StorageEngine, META_CHAIN_ID,
    };
    use strangecoin_api::explorer::{ExplorerConfig, ExplorerServer};
    use strangecoin_api::{JsonRpcServer, RpcServerConfig};
    use strangecoin_core::types::{Account, EoaAccount};

    let dir = common::TestDir::new("devnet_active_fee_market");
    let data = dir.path().join("chain");
    let (http, ws) = ports();
    let mut explorer = common::random_port();
    while explorer == http || explorer == ws {
        explorer = common::random_port();
    }
    let addresses = dev_account_addresses().unwrap();
    let sender = &addresses[0];
    let recipient = &addresses[1];

    // Standalone CLI override requires the regtest chain-id marker that
    // `devnet start` writes into `Cf::Meta` (fail-closed on mainnet/testnet).
    {
        let engine = RocksDbEngine::open(&data).expect("devnet RocksDB must open");
        engine
            .put(
                Cf::Meta,
                &meta_key(META_CHAIN_ID),
                &DEVNET_CHAIN_ID.to_be_bytes(),
            )
            .expect("regtest chain-id marker");
    }

    let output = Command::new(env!("CARGO_BIN_EXE_strangecoin"))
        .args([
            "devnet",
            "scip",
            "activate",
            "3",
            "--at",
            "2",
            "--data-dir",
            &data.display().to_string(),
        ])
        .output()
        .expect("sc devnet scip activate must run");
    assert!(
        output.status.success(),
        "SCIP-3 activation failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // Bootstrap the standard devnet prefund at height 1 (below activation).
    {
        let facade = strangecoin::BlockchainFacade::open_local(&data, DEVNET_CHAIN_ID);
        facade.set_allow_grant_blocks(true);
        facade.set_allow_zero_state_root(true);
        facade.set_devnet_enabled(true).unwrap();
        assert!(
            facade
                .scip_registry()
                .activations
                .iter()
                .any(|record| record.scip_id == 3 && record.activation_height == 2),
            "CLI SCIP-3 override must be restored on facade open"
        );
        facade
            .devnet_prefund(&addresses, DEVNET_PREFUND_AMOUNT, devnet_timestamp(1))
            .unwrap();
        facade.save_state();
        assert_eq!(facade.tip().unwrap().index, 1);
    }

    // Devnet-only fixture funding so real fee-bearing transfers are affordable.
    {
        let engine = RocksDbEngine::open(&data).expect("devnet RocksDB must reopen");
        let funded = Account::Eoa(EoaAccount {
            balance: 1_000_000_000,
            nonce: 0,
        });
        engine
            .put(
                Cf::State,
                &state_key(sender),
                &strangecoin_core::serialize::encode_account(&funded),
            )
            .expect("devnet fixture balance");
    }

    let facade = Arc::new(strangecoin::BlockchainFacade::open_local(
        &data,
        DEVNET_CHAIN_ID,
    ));
    facade.set_devnet_enabled(true).unwrap();
    assert_eq!(facade.get_balance(sender), 1_000_000_000);

    // Craft transfer-loaded blocks with real priority tips at injected
    // timestamps (heights 2..=5 are >= the CLI activation height).
    let secret = dev_account_secret(0).unwrap();
    let mut nonce = facade.get_nonce(sender);
    for height in 2..=5u64 {
        let mut txs = Vec::new();
        for _ in 0..3 {
            let mut tx =
                strangecoin::Transaction::transfer(sender, recipient, 1, nonce, DEVNET_CHAIN_ID);
            if let strangecoin::Transaction::Transfer(ref mut inner) = tx {
                inner.max_fee_per_gas = 10_000;
                inner.max_priority_fee_per_gas = 7;
            }
            strangecoin::test_support::sign_transaction(&mut tx, &secret);
            txs.push(tx);
            nonce += 1;
        }
        strangecoin::test_support::craft_block_at(&facade, txs, devnet_timestamp(height));
    }
    assert_eq!(facade.tip().unwrap().index, 5);

    // Share the active chain between real JSON-RPC and explorer REST listeners.
    let backend: Arc<dyn strangecoin_api::backend::ChainBackend> =
        Arc::clone(&facade) as Arc<dyn strangecoin_api::backend::ChainBackend>;
    let shutdown = Arc::new(AtomicBool::new(false));

    let rpc = JsonRpcServer::new(
        RpcServerConfig {
            http_addr: SocketAddr::from(([127, 0, 0, 1], http)),
            ws_addr: SocketAddr::from(([127, 0, 0, 1], ws)),
            ..Default::default()
        },
        Arc::clone(&backend),
    );
    let rpc_stop = Arc::clone(&shutdown);
    let rpc_task = tokio::spawn(async move {
        let _ = rpc.serve(rpc_stop).await;
    });

    let explorer_server = ExplorerServer::new(
        ExplorerConfig {
            listen_addr: SocketAddr::from(([127, 0, 0, 1], explorer)),
            ..Default::default()
        },
        Arc::clone(&backend),
    );
    let explorer_stop = Arc::clone(&shutdown);
    let explorer_task = tokio::spawn(async move {
        let _ = explorer_server.serve(explorer_stop).await;
    });

    wait_for_port(http, "RPC");
    wait_for_port(explorer, "explorer");

    let fees = http_get_json(explorer, "/api/v1/fees");
    assert_eq!(fees["active"], json!(true), "{fees}");
    assert!(fees["burn_total"].as_u64().unwrap_or(0) > 0, "{fees}");
    assert_eq!(fees["reward_split"]["burned"], fees["burn_total"], "{fees}");
    assert!(
        fees["reward_split"]["miner"].as_u64().unwrap_or(0) > 0,
        "{fees}"
    );
    assert!(
        fees["presets"]["base_fee_per_gas"].as_u64().unwrap_or(0) > 0,
        "{fees}"
    );
    let standard = fees["presets"]["standard"].as_u64().unwrap_or(0);
    assert!(standard > 0, "{fees}");
    assert!(
        fees["presets"]["low"].as_u64().unwrap() <= standard,
        "{fees}"
    );
    assert!(
        standard <= fees["presets"]["high"].as_u64().unwrap(),
        "{fees}"
    );
    let window = fees["base_fee_per_gas"].as_array().expect("array").len();
    assert_eq!(fees["window_blocks"], json!(window), "{fees}");
    assert_eq!(
        fees["gas_used_ratio"].as_array().expect("array").len(),
        window,
        "{fees}"
    );

    let client = RpcClient::new(
        SocketAddr::from(([127, 0, 0, 1], http)),
        SocketAddr::from(([127, 0, 0, 1], ws)),
    );
    assert_eq!(client.block_number().await.unwrap(), 5);
    assert_eq!(
        standard,
        client.gas_price().await.unwrap(),
        "explorer presets.standard must match eth_gasPrice: {fees}"
    );

    shutdown.store(true, Ordering::SeqCst);
    rpc_task.abort();
    explorer_task.abort();
}
