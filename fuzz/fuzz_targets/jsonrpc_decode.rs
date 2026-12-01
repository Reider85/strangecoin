//! S4-core-P01 — JSON-RPC 2.0 decoder fuzz target.
//!
//! Contract: arbitrary input either fails deserialization (typed error) or
//! dispatches to a deterministic, byte-identical result on two independent
//! backend states. A panic is a crash; a typed JSON-RPC error is a pass.

#![no_main]

use libfuzzer_sys::fuzz_target;
use strangecoin_api::backend::{ChainBackend, MockChainBackend};
use strangecoin_api::error::RpcError;
use strangecoin_api::server::JsonRpcRequest;

fn dispatch_one(request: &JsonRpcRequest, backend: &dyn ChainBackend) -> String {
    let result = if request.method.starts_with("eth_") {
        strangecoin_api::eth::dispatch(&request.method, request.params.as_ref(), backend)
    } else if request.method.starts_with("sc_") {
        strangecoin_api::sc::dispatch(&request.method, request.params.as_ref(), backend)
    } else {
        Err(RpcError::MethodNotFound(request.method.clone()))
    };
    match result {
        Ok(value) => value.to_string(),
        Err(error) => format!("{}:{}", error.code(), error),
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(request) = serde_json::from_slice::<JsonRpcRequest>(data) else {
        return;
    };
    if request.jsonrpc != "2.0" {
        return;
    }
    let left = MockChainBackend::default();
    let right = MockChainBackend::default();
    assert_eq!(
        dispatch_one(&request, &left),
        dispatch_one(&request, &right),
        "read outputs must be byte-identical across independent states"
    );
});
