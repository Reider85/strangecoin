//! `eth_*` read surface: golden responses, determinism, real-tip wiring.

mod common;

use common::rpc_helpers::{assert_code, mock_server, post, request, result};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::sync::Arc;
use strangecoin_api::axum::body::Body;
use strangecoin_api::axum::extract::ConnectInfo;
use strangecoin_api::axum::http::Request;
use strangecoin_api::backend::{ConfirmedTx, MockChainBackend};
use strangecoin_api::{ChainBackend, JsonRpcServer};
use strangecoin_core::types::{AccountState, Block, Transaction};
use strangecoin_core::vm::{Log, Receipt, TxStatus};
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

fn fixture() -> MockChainBackend {
    let mut backend = MockChainBackend::default();
    let tx = Transaction::transfer("sc1alice", "sc1bob", 100, 1, 1337);
    let id = strangecoin_core::serialize::txid(&tx);
    let mut unit = block(1);
    unit.transactions = vec![tx.clone()];
    backend.chain = vec![unit];
    backend
        .accounts
        .insert("sc1alice".into(), AccountState::eoa(1_000, 7));
    backend.confirmed = vec![ConfirmedTx {
        tx,
        height: 1,
        index: 0,
    }];
    backend.receipts = vec![Receipt {
        txid: id,
        gas_used: 21_000,
        logs: vec![Log {
            address: "sc1bob".into(),
            topics: vec![[0xab; 32]],
            data: vec![1, 2, 3],
        }],
        status: TxStatus::Success,
        block_height: 1,
        tx_index: 0,
        value_transfers: Vec::new(),
    }];
    backend
}

#[tokio::test]
async fn chain_id_and_block_number_are_hex_quantities() {
    let server = mock_server(fixture());
    assert_eq!(
        result(&post(&server, request(1, "eth_chainId", json!([]))).await),
        "0x539"
    );
    assert_eq!(
        result(&post(&server, request(2, "eth_blockNumber", json!([]))).await),
        "0x1"
    );
    assert_eq!(
        result(&post(&server, request(3, "eth_gasPrice", json!([]))).await),
        "0x0"
    );
}

#[tokio::test]
async fn balance_nonce_and_code_are_chain_derived() {
    let server = mock_server(fixture());
    assert_eq!(
        result(
            &post(
                &server,
                request(1, "eth_getBalance", json!(["sc1alice", "latest"]))
            )
            .await
        ),
        "0x3e8"
    );
    assert_eq!(
        result(
            &post(
                &server,
                request(2, "eth_getTransactionCount", json!(["sc1alice", "latest"]))
            )
            .await
        ),
        "0x7"
    );
    assert_eq!(
        result(&post(&server, request(3, "eth_getCode", json!(["sc1alice"]))).await),
        "0x"
    );
}

#[tokio::test]
async fn block_and_transaction_lookups_use_canonical_hashes() {
    let server = mock_server(fixture());
    let by_number = post(
        &server,
        request(1, "eth_getBlockByNumber", json!(["latest", false])),
    )
    .await;
    assert_eq!(result(&by_number)["number"], "0x1");
    assert_eq!(result(&by_number)["hash"], format!("0x{:064x}", 1));
    assert_eq!(result(&by_number)["timestamp"], "0x65");
    assert_eq!(
        result(&by_number)["transactions"].as_array().unwrap().len(),
        1
    );

    let by_hash = post(
        &server,
        request(
            2,
            "eth_getBlockByHash",
            json!([format!("0x{:064x}", 1), true]),
        ),
    )
    .await;
    assert_eq!(result(&by_hash)["transactions"][0]["from"], "sc1alice");

    let txid = strangecoin_core::serialize::txid(&Transaction::transfer(
        "sc1alice", "sc1bob", 100, 1, 1337,
    ));
    let tx = post(
        &server,
        request(
            3,
            "eth_getTransactionByHash",
            json!([format!("0x{}", hex::encode(txid))]),
        ),
    )
    .await;
    assert_eq!(result(&tx)["blockNumber"], "0x1");
    assert_eq!(result(&tx)["value"], "0x64");

    let unknown = post(
        &server,
        request(4, "eth_getTransactionByHash", json!(["0x00"])),
    )
    .await;
    assert_code(&unknown, -32602);
}

#[tokio::test]
async fn receipt_is_tip_only_and_logs_are_filtered() {
    let server = mock_server(fixture());
    let txid = strangecoin_core::serialize::txid(&Transaction::transfer(
        "sc1alice", "sc1bob", 100, 1, 1337,
    ));
    let hex_id = format!("0x{}", hex::encode(txid));
    let receipt = post(
        &server,
        request(1, "eth_getTransactionReceipt", json!([hex_id])),
    )
    .await;
    assert_eq!(result(&receipt)["status"], "0x1");
    assert_eq!(result(&receipt)["logs"][0]["address"], "sc1bob");

    let logs = post(
        &server,
        request(
            2,
            "eth_getLogs",
            json!([{
                "fromBlock": "latest", "toBlock": "latest", "address": "sc1bob"
            }]),
        ),
    )
    .await;
    assert_eq!(result(&logs).as_array().unwrap().len(), 1);
    let filtered = post(
        &server,
        request(
            3,
            "eth_getLogs",
            json!([{
                "fromBlock": "latest", "toBlock": "latest", "address": "sc1nobody"
            }]),
        ),
    )
    .await;
    assert!(result(&filtered).as_array().unwrap().is_empty());

    let mut backend = fixture();
    backend.receipts.clear();
    let server = mock_server(backend);
    let gone = post(
        &server,
        request(
            4,
            "eth_getTransactionReceipt",
            json!([format!("0x{}", hex::encode(txid))]),
        ),
    )
    .await;
    assert!(
        result(&gone).is_null(),
        "historical receipts are honestly null"
    );
}

#[tokio::test]
async fn eth_call_and_historical_requests_are_honest() {
    let server = mock_server(fixture());
    let call = post(
        &server,
        request(
            1,
            "eth_call",
            json!([{"to": "sc1alice", "data": "0x00"}, "latest"]),
        ),
    )
    .await;
    assert_eq!(result(&call), "0x");
    let historical = post(
        &server,
        request(2, "eth_call", json!([{"to": "sc1alice"}, "0x1"])),
    )
    .await;
    assert_code(&historical, -32044);
    let balance_history = post(
        &server,
        request(3, "eth_getBalance", json!(["sc1alice", "0x1"])),
    )
    .await;
    assert_code(&balance_history, -32044);
}

#[tokio::test]
async fn repeat_reads_are_byte_identical_and_errors_are_typed() {
    let server = mock_server(fixture());
    let body = request(1, "eth_getBlockByNumber", json!(["latest", true]));
    let first = post(&server, body.clone()).await.to_string();
    let second = post(&server, body).await.to_string();
    assert_eq!(first, second, "read outputs must be byte-identical");

    let unknown = post(&server, request(2, "eth_noSuchMethod", json!([]))).await;
    assert_code(&unknown, -32601);
    let malformed = post(
        &server,
        json!({"jsonrpc": "1.0", "id": 3, "method": "eth_chainId"}),
    )
    .await;
    assert_code(&malformed, -32602);
}

#[tokio::test]
async fn batch_requests_preserve_order_and_are_bounded() {
    let server = mock_server(fixture());
    let batch = json!([
        request(1, "eth_chainId", json!([])),
        request(2, "eth_blockNumber", json!([]))
    ]);
    let response = post(&server, batch).await;
    let values = response.as_array().unwrap();
    assert_eq!(values[0]["result"], "0x539");
    assert_eq!(values[1]["result"], "0x1");

    let too_many: Vec<Value> = (0..65)
        .map(|i| request(i, "eth_chainId", json!([])))
        .collect();
    let rejected = post(&server, Value::Array(too_many)).await;
    assert_code(&rejected, -32602);
}

#[tokio::test]
async fn live_facade_reports_the_real_tip() {
    let dir = common::TestDir::new("rpc_eth_read");
    let chain = common::create_test_blockchain(dir.path());
    let alice = common::generate_keypairs(1)[0].0.clone();
    chain
        .grant_initial_balance_to_first_wallet(&alice)
        .expect("grant");
    let tip = chain.chain_info().expect("tip").tip_height;

    let server = JsonRpcServer::new(
        Default::default(),
        Arc::new(chain.clone()) as Arc<dyn ChainBackend>,
    );
    // Use the real router (helper's ConnectInfo path is identical) so the
    // facade adapter is exercised end to end.
    let body = request(1, "eth_blockNumber", json!([])).to_string();
    let req = Request::builder()
        .method("POST")
        .uri("/rpc")
        .header("content-type", "application/json")
        .extension(ConnectInfo(std::net::SocketAddr::from(([127, 0, 0, 1], 1))))
        .body(Body::from(body))
        .unwrap();
    let bytes = server
        .http_router()
        .oneshot(req)
        .await
        .unwrap()
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes();
    let value: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(value["result"], format!("0x{tip:x}"));
}
