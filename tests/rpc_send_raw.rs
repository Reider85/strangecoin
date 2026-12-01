//! `eth_sendRawTransaction` fail-closed validation and mempool relay.

mod common;

use common::rpc_helpers::{assert_code, mock_server, post, request, result};
use serde_json::json;
use std::sync::Arc;
use strangecoin_api::backend::{ChainBackend, MockChainBackend};
use strangecoin_api::{JsonRpcServer, MAX_RAW_TX_BYTES};
use strangecoin_core::serialize::{serialize_transaction_signed, txid};

#[tokio::test]
async fn valid_signed_bytes_are_relayed_to_the_mempool() {
    let backend = MockChainBackend::default();
    let tx = strangecoin::Transaction::transfer("sc1alice", "sc1bob", 100, 1, 1337);
    let raw = serialize_transaction_signed(&tx);
    let server = mock_server(backend);
    let response = post(
        &server,
        request(
            1,
            "eth_sendRawTransaction",
            json!([format!("0x{}", hex::encode(&raw))]),
        ),
    )
    .await;
    assert_eq!(
        result(&response).as_str(),
        Some(format!("0x{}", hex::encode(txid(&tx))).as_str())
    );
}

#[tokio::test]
async fn malformed_and_oversized_payloads_are_typed_errors() {
    let server = mock_server(MockChainBackend::default());
    let bad_hex = post(
        &server,
        request(1, "eth_sendRawTransaction", json!(["0xzz"])),
    )
    .await;
    assert_code(&bad_hex, -32602);

    let truncated = post(
        &server,
        request(2, "eth_sendRawTransaction", json!(["0x00"])),
    )
    .await;
    assert_code(&truncated, -32041);

    let oversized = format!("0x{}", "ab".repeat(MAX_RAW_TX_BYTES + 1));
    let huge = post(
        &server,
        request(3, "eth_sendRawTransaction", json!([oversized])),
    )
    .await;
    assert_code(&huge, -32041);
}

#[tokio::test]
async fn node_signing_is_honestly_unsupported() {
    let server = mock_server(MockChainBackend::default());
    let response = post(
        &server,
        request(
            1,
            "eth_sendTransaction",
            json!([{"from": "sc1alice", "to": "sc1bob"}]),
        ),
    )
    .await;
    assert_code(&response, -32040);
    let message = response["error"]["message"].as_str().unwrap();
    assert!(message.contains("eth_sendRawTransaction"));
}

#[tokio::test]
async fn real_facade_validates_nonce_chain_id_and_replay() {
    let dir = common::TestDir::new("rpc_send_raw");
    let chain = common::create_test_blockchain(dir.path());
    let keypairs = common::generate_keypairs(2);
    let alice = keypairs[0].0.clone();
    let bob = keypairs[1].0.clone();
    chain
        .grant_initial_balance_to_first_wallet(&alice)
        .expect("grant must apply");

    let mut tx = strangecoin::Transaction::transfer(
        &alice,
        &bob,
        100,
        1,
        strangecoin::consensus::CHAIN_ID_REGTEST,
    );
    common::sign_transaction(&mut tx, &keypairs[0].1);
    let raw = format!("0x{}", hex::encode(serialize_transaction_signed(&tx)));
    let server = JsonRpcServer::new(
        Default::default(),
        Arc::new(chain.clone()) as Arc<dyn ChainBackend>,
    );

    let accepted = post(
        &server,
        request(1, "eth_sendRawTransaction", json!([raw.clone()])),
    )
    .await;
    assert_eq!(
        result(&accepted).as_str(),
        Some(format!("0x{}", hex::encode(txid(&tx))).as_str())
    );
    assert!(chain.mempool_contains(&txid(&tx)));

    // Replay of an already-pending tx is rejected by the same mempool rules.
    let replay = post(&server, request(2, "eth_sendRawTransaction", json!([raw]))).await;
    assert_code(&replay, -32042);

    let mut foreign = strangecoin::Transaction::transfer(&alice, &bob, 1, 1, 1);
    common::sign_transaction(&mut foreign, &keypairs[0].1);
    let foreign_hex = format!("0x{}", hex::encode(serialize_transaction_signed(&foreign)));
    let wrong_chain = post(
        &server,
        request(3, "eth_sendRawTransaction", json!([foreign_hex])),
    )
    .await;
    assert_code(&wrong_chain, -32042);
}
