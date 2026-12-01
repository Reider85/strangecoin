//! In-process JSON-RPC test helpers (S4-core-P01).
//! Shared by several opt-in test binaries, so a given binary may use only a
//! subset — dead_code is expected here.
#![allow(dead_code)]

use std::net::SocketAddr;
use std::sync::Arc;

use http_body_util::BodyExt;
use serde_json::{json, Value};
use strangecoin_api::axum::body::Body;
use strangecoin_api::axum::extract::ConnectInfo;
use strangecoin_api::axum::http::Request;
use strangecoin_api::{JsonRpcServer, MockChainBackend};
use tower::ServiceExt;

/// POST one JSON-RPC request to the HTTP router without opening a socket.
pub async fn post(server: &JsonRpcServer, body: Value) -> Value {
    let request = Request::builder()
        .method("POST")
        .uri("/rpc")
        .header("content-type", "application/json")
        .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 42_424))))
        .body(Body::from(body.to_string()))
        .expect("request build");
    let response = server
        .http_router()
        .oneshot(request)
        .await
        .expect("router must respond");
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body collect")
        .to_bytes();
    serde_json::from_slice(&bytes).expect("response must be JSON")
}

/// Build a JSON-RPC 2.0 request object.
pub fn request(id: u64, method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

/// Server over a fresh deterministic mock backend.
pub fn mock_server(backend: MockChainBackend) -> JsonRpcServer {
    JsonRpcServer::new(Default::default(), Arc::new(backend))
}

/// Assert a typed JSON-RPC error code.
pub fn assert_code(response: &Value, code: i32) {
    assert_eq!(
        response
            .get("error")
            .and_then(|e| e.get("code"))
            .and_then(Value::as_i64),
        Some(code as i64),
        "unexpected response: {response}"
    );
}

/// Read a result from a response.
pub fn result(response: &Value) -> &Value {
    response
        .get("result")
        .unwrap_or_else(|| panic!("response must carry a result: {response}"))
}
