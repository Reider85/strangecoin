//! Rate limit, connection budget and batch-size enforcement (S4-core-P01).

mod common;

use common::rpc_helpers::{assert_code, post, request, result};
use serde_json::json;
use std::sync::Arc;
use strangecoin_api::backend::MockChainBackend;
use strangecoin_api::{JsonRpcServer, RpcServerConfig};

#[tokio::test]
async fn per_ip_token_bucket_rejects_burst_beyond_capacity() {
    let config = RpcServerConfig {
        requests_per_minute: 6, // capacity 1, refill 1 token/second
        ..Default::default()
    };
    let server = JsonRpcServer::new(config, Arc::new(MockChainBackend::default()));
    let first = post(&server, request(1, "eth_chainId", json!([]))).await;
    assert_eq!(result(&first), "0x539");
    let second = post(&server, request(2, "eth_chainId", json!([]))).await;
    assert_code(&second, -32045);
}

#[tokio::test]
async fn max_connections_is_enforced_fail_closed() {
    let config = RpcServerConfig {
        max_connections: 1,
        ..Default::default()
    };
    let server = JsonRpcServer::new(config, Arc::new(MockChainBackend::default()));
    // Hold the only permit: a real second connection must be rejected.
    let _permit = server
        .state()
        .connections
        .clone()
        .try_acquire_owned()
        .expect("first permit available");
    let response = post(&server, request(1, "eth_chainId", json!([]))).await;
    assert_code(&response, -32046);
}

#[tokio::test]
async fn malformed_payload_never_panics() {
    let server = JsonRpcServer::new(Default::default(), Arc::new(MockChainBackend::default()));
    let no_params = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "eth_chainId"});
    let response = post(&server, no_params).await;
    assert_eq!(result(&response), "0x539"); // absent params are tolerated

    let not_json = server.http_router();
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    let req = strangecoin_api::axum::http::Request::builder()
        .method("POST")
        .uri("/rpc")
        .header("content-type", "application/json")
        .extension(strangecoin_api::axum::extract::ConnectInfo(
            std::net::SocketAddr::from(([127, 0, 0, 1], 77)),
        ))
        .body(strangecoin_api::axum::body::Body::from("not json"))
        .unwrap();
    let bytes = not_json
        .oneshot(req)
        .await
        .unwrap()
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes();
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_code(&value, -32602);
}
