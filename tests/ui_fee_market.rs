#![cfg(feature = "explorer")]

//! S5-ui-P01: deterministic fee presets parity with `eth_feeHistory` /
//! `eth_gasPrice`, and honest burn/tip decomposition on the explorer REST
//! surface (ADR-0036 Amendment F, ADR-0024 Amendment F, ADR-0039 §4).

use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use serde_json::Value;
use strangecoin_api::backend::{ConfirmedTx, MockChainBackend};
use strangecoin_api::eth;
use strangecoin_api::explorer::{ExplorerConfig, ExplorerServer};
use strangecoin_core::economics::fee_market::{
    decompose_fee, effective_gas_price, tx_gas_limit, FEE_HISTORY_BLOCKS,
    FEE_MARKET_CONSENSUS_VERSION,
};
use strangecoin_core::serialize::txid;
use strangecoin_core::types::{Block, Transaction};
use strangecoin_core::vm::{Receipt, TxStatus, BLOCK_GAS_LIMIT};
use tower::ServiceExt;

const BASE_FEE: u64 = 512;

fn block(height: u64, consensus_version: u32, priority: u64) -> Block {
    let mut tx = Transaction::transfer("sc1alice", "sc1bob", 100, height, 1337);
    if let Transaction::Transfer(transfer) = &mut tx {
        transfer.max_fee_per_gas = BASE_FEE + priority;
        transfer.max_priority_fee_per_gas = priority;
    }
    Block {
        scip_signals: 0,
        base_fee_per_gas: BASE_FEE,
        index: height,
        timestamp: 100 + height,
        transactions: vec![tx],
        previous_hash: "00".repeat(32),
        hash: format!("{:064x}", height),
        nonce: 7,
        target: "ff".repeat(32),
        consensus_version,
        state_root: [0x11; 32],
        tx_root: [0x22; 32],
        receipts_root: [0x33; 32],
    }
}

fn backend(tip: u64, consensus_version: u32) -> MockChainBackend {
    let mut backend = MockChainBackend::default();
    for height in 0..=tip {
        let priority = 2 + (height % 5) * 2;
        let b = block(height, consensus_version, priority);
        let tx = b.transactions[0].clone();
        backend.confirmed.push(ConfirmedTx {
            tx,
            height,
            index: 0,
        });
        backend.chain.push(b);
    }
    let tip_block = backend.chain.last().expect("tip block");
    backend.receipts = tip_block
        .transactions
        .iter()
        .map(|tx| Receipt {
            txid: txid(tx),
            gas_used: tx_gas_limit(tx),
            logs: Vec::new(),
            status: TxStatus::Success,
            block_height: tip,
            tx_index: 0,
            value_transfers: Vec::new(),
        })
        .collect();
    backend
}

fn server(backend: MockChainBackend) -> ExplorerServer {
    ExplorerServer::new(
        ExplorerConfig {
            listen_addr: "127.0.0.1:0".parse().expect("literal"),
            ..ExplorerConfig::default()
        },
        Arc::new(backend),
    )
}

async fn get(server: &ExplorerServer, path: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .uri(path)
        .extension(ConnectInfo(
            "127.0.0.1:4242"
                .parse::<std::net::SocketAddr>()
                .expect("literal"),
        ))
        .body(Body::empty())
        .expect("request");
    let response = server.router().oneshot(request).await.expect("response");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("body");
    (status, serde_json::from_slice(&bytes).expect("json"))
}

fn hex_u64(value: &Value) -> u64 {
    let raw = value.as_str().expect("hex quantity");
    u64::from_str_radix(raw.strip_prefix("0x").unwrap_or(raw), 16).expect("u64")
}

#[tokio::test]
async fn fee_presets_match_eth_fee_history_and_gas_price() {
    let tip = 20;
    let backend = backend(tip, FEE_MARKET_CONSENSUS_VERSION);
    let history = eth::fee_history(&backend, FEE_HISTORY_BLOCKS as u64, &[25, 50, 75]);
    let expected_base: Vec<u64> = history["baseFeePerGas"]
        .as_array()
        .expect("array")
        .iter()
        .map(hex_u64)
        .collect();
    let expected_reward: Vec<Vec<u64>> = history["reward"]
        .as_array()
        .expect("array")
        .iter()
        .map(|row| row.as_array().expect("array").iter().map(hex_u64).collect())
        .collect();
    let last_tips = expected_reward.last().expect("reward row");
    let server = server(backend);

    let (first_status, first) = get(&server, "/api/v1/fees").await;
    let (second_status, second) = get(&server, "/api/v1/fees").await;
    assert_eq!(first_status, StatusCode::OK);
    assert_eq!(second_status, StatusCode::OK);
    assert_eq!(first, second, "fee view must be deterministic");
    assert_eq!(first["active"], true);
    assert_eq!(first["window_blocks"], expected_base.len());
    assert_eq!(first["oldest_block"], 5);
    assert_eq!(first["base_fee_per_gas"], serde_json::json!(expected_base));
    assert_eq!(first["reward"], serde_json::json!(expected_reward));
    assert_eq!(first["presets"]["base_fee_per_gas"], BASE_FEE);
    assert_eq!(first["presets"]["low"], BASE_FEE + last_tips[0]);
    assert_eq!(first["presets"]["standard"], BASE_FEE + last_tips[1]);
    assert_eq!(first["presets"]["high"], BASE_FEE + last_tips[2]);
    assert_eq!(
        first["presets"]["standard"],
        eth::gas_price(server.state().backend.as_ref()),
        "standard preset must equal eth_gasPrice"
    );
    assert_eq!(
        first["presets"]["standard"].as_u64().expect("standard") - BASE_FEE,
        eth::suggested_tip(server.state().backend.as_ref()),
        "standard tip percentile must equal suggested_tip"
    );
}

#[tokio::test]
async fn burn_tip_decomposition_matches_invariant_20() {
    let tip = 4;
    let mock = backend(tip, FEE_MARKET_CONSENSUS_VERSION);
    let server = server(mock);
    let (_, fees) = get(&server, "/api/v1/fees").await;
    let burned = fees["reward_split"]["burned"].as_u64().expect("burned");
    let miner = fees["reward_split"]["miner"].as_u64().expect("miner");
    assert_eq!(fees["burn_total"], burned);
    assert!(burned > 0 && miner > 0);

    let (_, blocks) = get(&server, "/api/v1/blocks?limit=1").await;
    let block = &blocks["items"][0];
    assert_eq!(block["gas_limit"], BLOCK_GAS_LIMIT);
    assert_eq!(block["gas_target"], BLOCK_GAS_LIMIT / 2);
    assert_eq!(block["base_fee_per_gas"], BASE_FEE);
    assert_eq!(block["gas_used"], 21_000);
    assert_eq!(block["gas_source"], "receipts");

    let direct = backend(tip, FEE_MARKET_CONSENSUS_VERSION);
    let tx = &direct.chain[tip as usize].transactions[0];
    let (status, detail) = get(&server, &format!("/api/v1/txs/0x{}", hex::encode(txid(tx)))).await;
    assert_eq!(status, StatusCode::OK);
    let breakdown = &detail["fee_breakdown"];
    assert_eq!(breakdown["available"], true);
    assert_eq!(breakdown["gas_used"], 21_000);
    assert_eq!(breakdown["base_fee_per_gas"], BASE_FEE);
    let effective = effective_gas_price(tx, BASE_FEE);
    assert_eq!(breakdown["effective_gas_price"], effective);
    let total = effective * 21_000;
    let (b, m) = decompose_fee(total, BASE_FEE, 21_000);
    assert_eq!(breakdown["burned_fee"], b);
    assert_eq!(breakdown["miner_tip"], m);
    assert_eq!(b + m, total, "invariant #20: burned + miner == total fees");
}

#[tokio::test]
async fn pre_activation_fee_view_is_honestly_inactive() {
    let backend = backend(3, 1);
    let server = server(backend);
    let (status, fees) = get(&server, "/api/v1/fees").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fees["active"], false);
    assert_eq!(
        fees["presets"],
        serde_json::json!({
            "low": 0, "standard": 0, "high": 0, "base_fee_per_gas": 0
        })
    );
    assert_eq!(fees["burn_total"], 0);
    assert_eq!(
        fees["reward_split"],
        serde_json::json!({ "burned": 0, "miner": 0 })
    );
    assert_eq!(
        fees["reward"],
        serde_json::json!([[0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0]])
    );
}
