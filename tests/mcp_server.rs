//! AI-P02 (ADR-0029) — MCP server integration suite.
//!
//! Covers the prompt КГ tests (`mcp_stdio_get_block_round_trip`,
//! `mcp_http_sse_auth`, `mcp_response_signature`,
//! `mcp_cli_reference_compat`) plus the spec §9 extras
//! (`mcp_determinism_3_nodes`, `mcp_subscribe_events_sse`,
//! `mcp_resource_chain_tip`) and an always-on scripted `mcp-cli` lifecycle
//! round-trip that runs without network.
//!
//! Chain fixtures reuse the `tests/state_root.rs` adopt pattern: one source
//! node builds the chain (grant + crafted transfer), each "remote node"
//! adopts the identical candidate — same bytes, same state, three servers.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use strangecoin::blockchain::PaymasterPolicySnapshot;
use strangecoin::config::PaymasterConfig;
use strangecoin::events::NodeEvent;
use strangecoin::governance::STAGE5_SCIP_VERSIONS;
use strangecoin::storage::PaymasterQuota;
use strangecoin::BlockchainFacade;
use strangecoin_api::backend::AgentBackend;
use strangecoin_api::eth;
use strangecoin_core::types::BlockHeader;
use strangecoin_mcp::auth;
use strangecoin_mcp::axum;
use strangecoin_mcp::limits::McpLimits;
use strangecoin_mcp::{
    collect_frame, signing, CallOutcome, ContractInfo, McpBackend, McpError, McpEvent, McpServer,
    PaymasterInfoView, PaymasterQuoteView, RequestCtx, TransportKind, TxRecord, UserOpStatusView,
};
use strangecoin_net::protocol::{decrypt_frame, encrypt_frame};
use strangecoin_net::NodeKeypair;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tower::ServiceExt;

/// Fixed signing seed: all three cross-node servers share one identity, so
/// the whole response envelope (including the Ed25519 signature) is
/// byte-identical (RFC 8032 signatures are deterministic per key).
fn server_identity() -> NodeKeypair {
    NodeKeypair::from_seed([42u8; 32])
}

/// Fixed client seed for HTTP handshake tests.
fn client_identity() -> NodeKeypair {
    NodeKeypair::from_seed([43u8; 32])
}

fn server_for(bc: &BlockchainFacade) -> Arc<McpServer> {
    let backend: Arc<dyn McpBackend> = Arc::new(bc.clone());
    McpServer::new(backend, server_identity())
}

/// Build `[genesis, grant(alice 10000), transfer(alice→bob 500)]` on one
/// facade (state_root.rs `committed_chain` pattern).
fn seed_chain(tag: &str) -> (TestDir, BlockchainFacade, String, String) {
    let dir = TestDir::new(tag);
    let bc = create_test_blockchain(dir.path());
    let keypairs = generate_keypairs(2);
    let alice = keypairs[0].0.clone();
    let bob = keypairs[1].0.clone();
    assert!(
        bc.grant_initial_balance_to_first_wallet(&alice)
            .expect("grant must apply"),
        "grant block must be created"
    );

    let prefix = bc.chain_snapshot();
    let mut transfer = strangecoin::Transaction::transfer(
        &alice,
        &bob,
        500,
        1,
        strangecoin::consensus::CHAIN_ID_REGTEST,
    );
    sign_transaction(&mut transfer, &keypairs[0].1);
    let child = craft_child(&prefix, vec![coinbase_tx("miner", 0), transfer]);
    bc.add_block(child).expect("crafted child must apply");
    assert_eq!(bc.chain_len(), 3, "genesis + grant + transfer");
    (dir, bc, alice, bob)
}

/// N fresh facades, each adopting `chain` verbatim.
fn adopt_nodes(chain: &[strangecoin::Block], tag: &str) -> Vec<(TestDir, BlockchainFacade)> {
    (0..3)
        .map(|i| {
            let dir = TestDir::new(&format!("{tag}_{i}"));
            let bc = create_test_blockchain(dir.path());
            let adopted = bc
                .adopt_candidate(chain.to_vec(), None, Vec::new(), 0)
                .expect("identical chain must adopt");
            assert!(adopted, "node {i} must adopt the seeded chain");
            (dir, bc)
        })
        .collect()
}

// ------------------------------------------------------------- stdio client

struct Stdio {
    writer: tokio::io::WriteHalf<tokio::io::DuplexStream>,
    reader: tokio::io::Lines<BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>>,
    task: tokio::task::JoinHandle<Result<(), strangecoin_mcp::McpError>>,
}

impl Stdio {
    fn spawn(server: Arc<McpServer>) -> Self {
        let (server_end, client_end) = tokio::io::duplex(64 * 1024);
        let (srv_read, srv_write) = tokio::io::split(server_end);
        let task = tokio::spawn(strangecoin_mcp::stdio::serve_stdio(
            server, srv_read, srv_write,
        ));
        let (client_read, client_write) = tokio::io::split(client_end);
        Self {
            writer: client_write,
            reader: BufReader::new(client_read).lines(),
            task,
        }
    }

    async fn send(&mut self, request: Value) {
        let mut line = serde_json::to_vec(&request).expect("request serializes");
        line.push(b'\n');
        self.writer.write_all(&line).await.expect("write request");
        self.writer.flush().await.expect("flush request");
    }

    /// Send a request and return the raw response line (kept as text so the
    /// 3-node byte comparison sees the exact wire bytes).
    async fn call(&mut self, request: Value) -> String {
        self.send(request).await;
        loop {
            let line = self
                .reader
                .next_line()
                .await
                .expect("stdio read")
                .expect("server must not close on a live request");
            if !line.trim().is_empty() {
                return line;
            }
        }
    }

    async fn shutdown(self) {
        // Both halves must go: dropping only the writer leaves the reader
        // half of the same duplex alive and the server never sees EOF.
        let Stdio {
            writer,
            reader,
            task,
        } = self;
        drop(writer);
        drop(reader);
        let result = task.await.expect("serve task panics");
        assert!(result.is_ok(), "serve_stdio exits cleanly: {result:?}");
    }
}

// ------------------------------------------------------------- КГ #1: stdio

#[tokio::test]
async fn mcp_stdio_get_block_round_trip() {
    let (_source_dir, source, _alice, _bob) = seed_chain("mcp_stdio_rt");
    let chain = source.chain_snapshot();
    let nodes = adopt_nodes(&chain, "mcp_stdio_rt");

    let mut clients: Vec<Stdio> = nodes
        .iter()
        .map(|(_, bc)| Stdio::spawn(server_for(bc)))
        .collect();

    let initialize = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2024-11-05", "capabilities": {},
                    "clientInfo": {"name": "cross-node-test", "version": "0"}}
    });
    let mut init_lines = Vec::new();
    for client in clients.iter_mut() {
        init_lines.push(client.call(initialize.clone()).await);
    }
    assert_eq!(init_lines[0], init_lines[1], "initialize identical");
    assert_eq!(init_lines[1], init_lines[2], "initialize identical");

    for client in clients.iter_mut() {
        client
            .send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
    }

    let get_block = json!({
        "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": {"name": "get_block", "arguments": {"height": 1}}
    });
    let mut responses = Vec::new();
    for client in clients.iter_mut() {
        responses.push(client.call(get_block.clone()).await);
    }

    // КГ: byte-identical across N=3 nodes (#23).
    assert_eq!(responses[0], responses[1], "get_block(1) byte-identical");
    assert_eq!(responses[1], responses[2], "get_block(1) byte-identical");

    let parsed: Value = serde_json::from_str(&responses[0]).expect("response is JSON");
    signing::verify_envelope(&parsed).expect("response signature verifies");
    let text = parsed["result"]["content"][0]["text"]
        .as_str()
        .expect("tool text content");
    let block: Value = serde_json::from_str(text).expect("tool payload is JSON");
    assert_eq!(block["height"], 1, "grant block at height 1");
    assert_eq!(
        block["hash"].as_str().map(str::len),
        Some(64),
        "canonical hex hash"
    );

    for client in clients {
        client.shutdown().await;
    }
}

// ------------------------------------------------------------- КГ #2: auth

fn b64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn b64d(text: &str) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .expect("base64 body")
}

fn post_plain(
    uri: &str,
    body: &str,
    session: Option<&str>,
) -> axum::http::Request<axum::body::Body> {
    let mut builder = axum::http::Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "text/plain");
    if let Some(session) = session {
        builder = builder.header("X-Mcp-Session", session);
    }
    builder
        .body(axum::body::Body::from(body.to_string()))
        .expect("request")
}

/// JSON bodies (the handshake route extracts `Json<Value>` — axum rejects
/// any other content type with 415).
fn post_json(uri: &str, value: &Value) -> axum::http::Request<axum::body::Body> {
    axum::http::Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json")
        .body(axum::body::Body::from(value.to_string()))
        .expect("request")
}

fn get_uri(uri: &str) -> axum::http::Request<axum::body::Body> {
    axum::http::Request::builder()
        .method("GET")
        .uri(uri)
        .body(axum::body::Body::empty())
        .expect("request")
}

/// Client side of the two-POST Noise-XX handshake (spec §4.2).
async fn http_handshake(
    router: &axum::Router,
    kind: &str,
) -> (String, strangecoin_net::NoiseTransport) {
    let mut initiator = auth::initiator(&client_identity()).expect("initiator builds");
    let msg1 = initiator.first_message().expect("msg1");

    let req = json!({"round": 1, "kind": kind, "message": b64(&msg1)});
    let resp = router
        .clone()
        .oneshot(post_json("/mcp/handshake", &req))
        .await
        .expect("handshake round 1 reaches the server");
    assert_eq!(
        resp.status(),
        axum::http::StatusCode::OK,
        "round 1 accepted"
    );
    let body = to_bytes(resp).await;
    let round2: Value = serde_json::from_slice(&body).expect("round 1 response JSON");
    let handshake_id = round2["handshake_id"]
        .as_str()
        .expect("handshake_id")
        .to_string();
    let msg3 = initiator
        .accept(&b64d(round2["message"].as_str().expect("msg2")))
        .expect("msg3 builds");

    let req = json!({"round": 3, "handshake_id": handshake_id, "message": b64(&msg3)});
    let resp = router
        .clone()
        .oneshot(post_json("/mcp/handshake", &req))
        .await
        .expect("handshake round 3 reaches the server");
    assert_eq!(
        resp.status(),
        axum::http::StatusCode::OK,
        "round 3 accepted"
    );
    let body = to_bytes(resp).await;
    let done: Value = serde_json::from_slice(&body).expect("round 3 response JSON");
    let session = done["session"].as_str().expect("session id").to_string();
    // V-43 binding: advertised signer is the server identity, node_id =
    // blake3(signer) matches the Noise-authenticated peer id.
    let signer = done["signer"].as_str().expect("signer");
    assert_eq!(signer, hex::encode(server_identity().public_key()));
    let (transport, peer) = initiator.finish().expect("handshake promotes");
    assert_eq!(
        hex::encode(peer.as_bytes()),
        done["node_id"].as_str().expect("node_id")
    );
    (session, transport)
}

async fn to_bytes(resp: axum::http::Response<axum::body::Body>) -> Vec<u8> {
    resp.into_body()
        .collect()
        .await
        .expect("body collects")
        .to_bytes()
        .to_vec()
}

#[tokio::test]
async fn mcp_http_sse_auth() {
    let (_dir, bc, alice, _bob) = seed_chain("mcp_http_auth");
    let router = strangecoin_mcp::http_sse::router(server_for(&bc), server_identity());
    let expected_nonce = bc.get_nonce(&alice);

    // Unauthenticated POST /mcp → 401 (reject before touching chain state).
    let resp = router
        .clone()
        .oneshot(post_plain("/mcp", "AAAA", None))
        .await
        .expect("request reaches the server");
    assert_eq!(
        resp.status(),
        axum::http::StatusCode::UNAUTHORIZED,
        "no session → 401"
    );

    // Unauthenticated SSE → 401.
    let resp = router
        .clone()
        .oneshot(get_uri("/mcp/events"))
        .await
        .expect("request");
    assert_eq!(
        resp.status(),
        axum::http::StatusCode::UNAUTHORIZED,
        "no session → 401"
    );

    // Unknown session → 401.
    let resp = router
        .clone()
        .oneshot(post_plain("/mcp", "AAAA", Some("deadbeef")))
        .await
        .expect("request");
    assert_eq!(
        resp.status(),
        axum::http::StatusCode::UNAUTHORIZED,
        "unknown session"
    );

    // Noise-XX handshake → authorized, encrypted, signed round-trip.
    let (session, mut transport) = http_handshake(&router, "rpc").await;
    let request = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "get_nonce", "arguments": {"address": alice}}
    });
    let mut frame = Vec::new();
    encrypt_frame(
        &mut transport,
        &serde_json::to_vec(&request).unwrap(),
        &mut frame,
    )
    .expect("seal request");
    let resp = router
        .clone()
        .oneshot(post_plain("/mcp", &b64(&frame), Some(&session)))
        .await
        .expect("request");
    assert_eq!(
        resp.status(),
        axum::http::StatusCode::OK,
        "authenticated call passes"
    );
    let body = to_bytes(resp).await;
    let plaintext = decrypt_frame(
        &mut transport,
        &b64d(std::str::from_utf8(&body).expect("b64 body")),
    )
    .expect("response decrypts");
    let response: Value = serde_json::from_slice(&plaintext).expect("response JSON");
    signing::verify_envelope(&response).expect("signed response verifies");
    let payload: Value = serde_json::from_str(
        response["result"]["content"][0]["text"]
            .as_str()
            .expect("tool text content"),
    )
    .expect("tool payload JSON");
    assert_eq!(
        payload["nonce"], expected_nonce,
        "nonce read through the same facade"
    );

    // Kind mismatch: an SSE session must not serve POST /mcp.
    let (sse_session, _sse_transport) = http_handshake(&router, "sse").await;
    let resp = router
        .clone()
        .oneshot(post_plain("/mcp", "AAAA", Some(&sse_session)))
        .await
        .expect("request");
    assert_eq!(
        resp.status(),
        axum::http::StatusCode::BAD_REQUEST,
        "kind mismatch → 400"
    );
}

// ------------------------------------------------- spec §9: SSE subscription

#[tokio::test]
async fn mcp_subscribe_events_sse() {
    let (_dir, bc, _alice, _bob) = seed_chain("mcp_sse");
    let tip = bc.tip().expect("seeded chain has a tip");
    let router = strangecoin_mcp::http_sse::router(server_for(&bc), server_identity());
    let (session, mut transport) = http_handshake(&router, "sse").await;

    let resp = router
        .clone()
        .oneshot(get_uri(&format!("/mcp/events?session={session}")))
        .await
        .expect("events request");
    assert_eq!(
        resp.status(),
        axum::http::StatusCode::OK,
        "authenticated SSE opens"
    );
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    assert!(
        content_type.starts_with("text/event-stream"),
        "SSE content type, got {content_type}"
    );

    // The subscription registered inside the handler (EventBus::subscribe is
    // synchronous); the bridge pumps within one 50 ms poll interval.
    bc.event_bus().publish(NodeEvent::BlockApplied {
        height: tip.index,
        hash: tip.hash.clone(),
    });

    let mut body = resp.into_body();
    let mut buffer = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let data = loop {
        let frame = tokio::time::timeout_at(deadline, body.frame())
            .await
            .expect("SSE data frame within 5s")
            .expect("body stays open")
            .expect("frame decodes");
        let chunk = frame.into_data().expect("data frame");
        buffer.push_str(&String::from_utf8_lossy(&chunk));
        if let Some(start) = buffer.find("data: ") {
            let rest = &buffer[start + "data: ".len()..];
            if let Some(end) = rest.find('\n') {
                break rest[..end].trim_end_matches('\r').to_string();
            }
        }
    };

    let plaintext = decrypt_frame(&mut transport, &b64d(&data)).expect("event decrypts");
    let notification: Value = serde_json::from_slice(&plaintext).expect("notification JSON");
    assert_eq!(
        notification["method"].as_str(),
        Some("notifications/strangecoin/event")
    );
    let params = &notification["params"];
    let event = &params["event"];
    assert_eq!(event["event_type"].as_str(), Some("BlockApplied"));
    assert_eq!(event["height"], tip.index);
    signing::verify(
        params["signer"].as_str().expect("event signer"),
        event,
        params["signature"].as_str().expect("event signature"),
    )
    .expect("per-event signature verifies (V-43)");
}

// ------------------------------------------------------------- КГ #3: signing

#[tokio::test]
async fn mcp_response_signature() {
    let (_dir, bc, alice, _bob) = seed_chain("mcp_sig");
    let server = server_for(&bc);
    let ctx = RequestCtx::new(TransportKind::Stdio);

    let response = server
        .handle(
            json!({
                "jsonrpc": "2.0", "id": 7, "method": "tools/call",
                "params": {"name": "get_balance", "arguments": {"address": alice}}
            }),
            &ctx,
        )
        .expect("tools/call responds");

    // Every response carries signature + signer (V-43).
    assert_eq!(
        response["signer"].as_str(),
        Some(hex::encode(server.signer().public_key()).as_str()),
        "signer is the node identity"
    );
    assert!(
        response["signature"].as_str().unwrap().len() == 128,
        "128 hex chars"
    );
    signing::verify_envelope(&response).expect("valid signature verifies");

    // Tampered payload → verification fails.
    let mut tampered = response.clone();
    tampered["result"]["content"][0]["text"] = json!("\"1\"");
    assert!(
        signing::verify_envelope(&tampered).is_err(),
        "tampered result rejected"
    );

    // Unsigned → rejected.
    let mut unsigned = response.clone();
    unsigned.as_object_mut().unwrap().remove("signature");
    assert!(
        signing::verify_envelope(&unsigned).is_err(),
        "unsigned rejected"
    );

    // Wrong key → rejected.
    let mut wrong_key = response.clone();
    wrong_key["signer"] = json!(hex::encode(NodeKeypair::from_seed([9u8; 32]).public_key()));
    assert!(
        signing::verify_envelope(&wrong_key).is_err(),
        "wrong key rejected"
    );
}

// ------------------------------------------------------- spec §9: determinism

#[test]
fn mcp_determinism_3_nodes() {
    let (_source_dir, source, alice, _bob) = seed_chain("mcp_det");
    let chain = source.chain_snapshot();
    let nodes = adopt_nodes(&chain, "mcp_det");
    let ctx = RequestCtx::new(TransportKind::Stdio);

    let requests = vec![
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
               "params":{"name":"get_block","arguments":{"height":2}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call",
               "params":{"name":"get_balance","arguments":{"address":alice}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call",
               "params":{"name":"estimate_fee","arguments":{"tx":{"type":"transfer"}}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"resources/read",
               "params":{"uri":"chain://tip"}}),
    ];

    for request in requests {
        let mut encoded: Vec<Vec<u8>> = Vec::new();
        for (_, bc) in &nodes {
            let server = server_for(bc);
            let response = server.handle(request.clone(), &ctx).expect("responds");
            encoded.push(serde_json::to_vec(&response).expect("response encodes"));
        }
        assert_eq!(
            encoded[0], encoded[1],
            "node outputs byte-identical: {request}"
        );
        assert_eq!(
            encoded[1], encoded[2],
            "node outputs byte-identical: {request}"
        );
    }

    // State really is identical: alice was granted 10000 and spent 500.
    let server = server_for(&nodes[0].1);
    let balance = server
        .handle(
            json!({"jsonrpc":"2.0","id":9,"method":"tools/call",
                   "params":{"name":"get_balance","arguments":{"address":alice}}}),
            &ctx,
        )
        .unwrap();
    let text = balance["result"]["content"][0]["text"].as_str().unwrap();
    let value: Value = serde_json::from_str(text).unwrap();
    assert_eq!(value["confirmed"], "9500");
    assert_eq!(value["pending"], "9500");
}

// ---------------------------------------------------- spec §9: resource: tip

#[test]
fn mcp_resource_chain_tip() {
    let (_dir, bc, _alice, _bob) = seed_chain("mcp_tip");
    let tip = bc.tip().expect("seeded chain has a tip");
    let server = server_for(&bc);
    let ctx = RequestCtx::new(TransportKind::Stdio);

    let response = server
        .handle(
            json!({"jsonrpc":"2.0","id":1,"method":"resources/read",
                   "params":{"uri":"chain://tip"}}),
            &ctx,
        )
        .expect("resources/read responds");
    signing::verify_envelope(&response).expect("signed");
    let contents = &response["result"]["contents"][0];
    assert_eq!(contents["uri"].as_str(), Some("chain://tip"));
    assert_eq!(contents["mimeType"].as_str(), Some("application/json"));
    let header: Value =
        serde_json::from_str(contents["text"].as_str().expect("text")).expect("header JSON");
    assert_eq!(header["height"], tip.index);
    assert_eq!(header["hash"].as_str(), Some(tip.hash.as_str()));
}

// ------------------------------------------------- spec §9: mcp-cli sequence

#[tokio::test]
async fn mcp_lifecycle_mcp_cli_sequence() {
    let (_dir, bc, _alice, _bob) = seed_chain("mcp_lifecycle");
    let mut client = Stdio::spawn(server_for(&bc));

    // initialize → negotiated pinned version + capabilities.
    let init = client
        .call(json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2024-11-05", "capabilities": {},
                        "clientInfo": {"name": "mcp-cli", "version": "0"}}
        }))
        .await;
    let init: Value = serde_json::from_str(&init).unwrap();
    signing::verify_envelope(&init).expect("initialize is signed");
    assert_eq!(init["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(init["result"]["serverInfo"]["name"], "strangecoin-mcp");
    assert!(init["result"]["capabilities"]["tools"].is_object());

    // initialized notification → no reply; the next line must be the
    // tools/list response (proves notifications are answer-free).
    client
        .send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
        .await;
    let tools = client
        .call(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}))
        .await;
    let tools: Value = serde_json::from_str(&tools).unwrap();
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .map(|t| t["name"].as_str().expect("tool name"))
        .collect();
    assert_eq!(
        names,
        vec![
            "get_block",
            "get_balance",
            "get_nonce",
            "submit_tx",
            "call_contract",
            "estimate_fee",
            "subscribe_events",
            "fee_history",
            "get_userop_status",
            "paymaster_quote",
            "submit_userop",
        ],
        "11 tools in spec order"
    );

    let resources = client
        .call(json!({"jsonrpc": "2.0", "id": 3, "method": "resources/list"}))
        .await;
    let resources: Value = serde_json::from_str(&resources).unwrap();
    let uris: Vec<&str> = resources["result"]["resources"]
        .as_array()
        .expect("resources array")
        .iter()
        .map(|r| r["uri"].as_str().expect("uri"))
        .collect();
    assert_eq!(
        uris,
        vec![
            "chain://tip",
            "chain://block/{height_or_hash}",
            "chain://tx/{txid}",
            "chain://contract/{address}",
            "chain://fees",
            "chain://userop/{hash}",
            "chain://paymaster/{address}",
        ],
        "7 resources in spec order"
    );

    let read = client
        .call(
            json!({"jsonrpc": "2.0", "id": 4, "method": "resources/read",
                      "params": {"uri": "chain://tip"}}),
        )
        .await;
    let read: Value = serde_json::from_str(&read).unwrap();
    signing::verify_envelope(&read).expect("resource read is signed");
    assert!(read["result"]["contents"][0]["text"].as_str().is_some());

    // shutdown → ack, then the serve loop exits (EOF not required).
    let bye = client
        .call(json!({"jsonrpc": "2.0", "id": 5, "method": "shutdown"}))
        .await;
    let bye: Value = serde_json::from_str(&bye).unwrap();
    assert!(bye.get("result").is_some());
    client.shutdown().await;
}

// -------------------------------------------------- КГ #4: reference mcp-cli

/// Tool names from the generated catalog — single source of truth shared with
/// the SDK bindings (`crates/strangecoin-sdk/tests/mcp_catalog_sync.rs`).
fn catalog_tool_names() -> Vec<String> {
    let catalog: Value =
        serde_json::from_str(include_str!("../sdk/catalog/catalog.json")).expect("catalog json");
    catalog["tools"]
        .as_array()
        .expect("catalog tools array")
        .iter()
        .map(|tool| tool["name"].as_str().expect("tool name").to_string())
        .collect()
}

/// Round-trip through the real reference client (`uvx mcp-cli`, PyPI
/// `mcp-cli` — documented setup in `docs/spec/mcp_server.md` §9).
///
/// Env-gated on `STRANGECOIN_MCP_CLI_TEST=1`: the first run downloads the
/// package from PyPI, so the test would be network-dependent/flaky in CI.
/// Everything the client exercises is always covered by
/// [`mcp_lifecycle_mcp_cli_sequence`] above; this test adds the real
/// third-party client on top.
#[tokio::test]
async fn mcp_cli_reference_compat() {
    if std::env::var("STRANGECOIN_MCP_CLI_TEST").as_deref() != Ok("1") {
        eprintln!(
            "mcp_cli_reference_compat skipped: set STRANGECOIN_MCP_CLI_TEST=1 to run it \
             (needs `uvx` on PATH + network for the first `uvx mcp-cli` download; setup in \
             docs/spec/mcp_server.md §9)"
        );
        return;
    }

    let (dir, bc, _alice, _bob) = seed_chain("mcp_cli_ref");
    // The node binary opens the chain exclusively — release the lock first.
    drop(bc);

    let exe = env!("CARGO_BIN_EXE_strangecoin");
    let data_dir = dir.path().to_str().expect("utf-8 temp path");
    let config_path = dir.path().join("server_config.json");
    let config = json!({
        "mcpServers": {
            "strangecoin": {
                "command": exe,
                "args": ["--mcp-stdio", "--mcp-data-dir", data_dir],
                "env": {}
            }
        }
    });
    std::fs::write(
        &config_path,
        serde_json::to_vec_pretty(&config).expect("config"),
    )
    .expect("write server_config.json");

    // mcp-cli discovers `server_config.json` in its CWD (documented
    // config-discovery rule — the explicit `--config-file` flag is not
    // honored before the subcommand in the published releases).
    let output = std::process::Command::new("uvx")
        .args(["mcp-cli", "tools", "--server", "strangecoin"])
        .current_dir(dir.path())
        .output()
        .expect("uvx mcp-cli must be runnable (setup: docs/spec/mcp_server.md §9)");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "mcp-cli exited non-zero\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // BF-S5-009: assert the full catalogued tool set (11 tools at v5.0),
    // not just the 7 pre-Stage-5 names.
    for tool in catalog_tool_names() {
        assert!(
            stdout.contains(&tool),
            "mcp-cli listing misses `{tool}`\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
    }
}

// ------------------------------------------------ AI-P07: hardening КГ

fn server_with_limits(bc: &BlockchainFacade, limits: McpLimits) -> Arc<McpServer> {
    let backend: Arc<dyn McpBackend> = Arc::new(bc.clone());
    McpServer::with_limits(backend, server_identity(), limits).expect("limits validate")
}

#[tokio::test]
async fn mcp_pagination_determinism() {
    let (_dir, source, _alice, _bob) = seed_chain("mcp_pagination");
    let chain = source.chain_snapshot();
    let nodes = adopt_nodes(&chain, "mcp_pagination");
    let mut results: Vec<(Value, Value)> = Vec::new();
    for (_, bc) in &nodes {
        let server = server_for(bc);
        let ctx = RequestCtx::new(TransportKind::Stdio);
        let first = server
            .handle(
                json!({"jsonrpc":"2.0","id":1,"method":"resources/read",
                       "params":{"uri":"chain://block/2","cursor":0,"limit":1}}),
                &ctx,
            )
            .expect("paginated resource read");
        signing::verify_envelope(&first).expect("signed envelope");
        let cursor = first["result"]["nextCursor"]
            .as_u64()
            .expect("more transactions remain");
        let second = server
            .handle(
                json!({"jsonrpc":"2.0","id":2,"method":"resources/read",
                       "params":{"uri":"chain://block/2","cursor":cursor,"limit":1}}),
                &ctx,
            )
            .expect("continuation read");
        signing::verify_envelope(&second).expect("signed envelope");
        let page: Value = serde_json::from_str(
            first["result"]["contents"][0]["text"]
                .as_str()
                .expect("resource text"),
        )
        .expect("page JSON");
        assert_eq!(page["totalItems"], 2, "block 2 carries two transactions");
        assert_eq!(page["txs"].as_array().map(Vec::len), Some(1));
        results.push((first, second));
    }
    for (first, second) in &results[1..] {
        assert_eq!(
            serde_json::to_vec(&results[0].0).unwrap(),
            serde_json::to_vec(first).unwrap(),
            "first page byte-identical across nodes"
        );
        assert_eq!(
            serde_json::to_vec(&results[0].1).unwrap(),
            serde_json::to_vec(second).unwrap(),
            "second page byte-identical across nodes"
        );
    }
}

#[tokio::test]
async fn mcp_write_tool_auth_fail_closed() {
    let (_dir, bc, _alice, _bob) = seed_chain("mcp_write_auth");
    let server = server_for(&bc);
    let ctx = RequestCtx::new(TransportKind::Stdio);
    for arguments in [json!({}), json!({"session_token": "forged"})] {
        let response = server
            .handle(
                json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                       "params":{"name":"submit_tx","arguments":arguments}}),
                &ctx,
            )
            .expect("typed error envelope");
        signing::verify_envelope(&response).expect("auth error is signed");
        assert_eq!(response["error"]["code"], -32002, "typed Rejected error");
        assert!(
            response["error"]["message"]
                .as_str()
                .unwrap()
                .contains("session_token")
                || response["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("authorizer"),
            "reason names the missing authorization"
        );
    }

    // HTTP+SSE: transport auth succeeds, but the write tool still fails
    // closed at the tool layer — the "every transport" КГ is literal.
    let router = strangecoin_mcp::http_sse::router(Arc::clone(&server), server_identity());
    let (session, mut transport) = http_handshake(&router, "rpc").await;
    let request = json!({"jsonrpc":"2.0","id":2,"method":"tools/call",
        "params":{"name":"submit_tx","arguments":{}}});
    let mut frame = Vec::new();
    encrypt_frame(
        &mut transport,
        &serde_json::to_vec(&request).expect("request encodes"),
        &mut frame,
    )
    .expect("seal request");
    let resp = router
        .clone()
        .oneshot(post_plain("/mcp", &b64(&frame), Some(&session)))
        .await
        .expect("authenticated write request");
    let body = to_bytes(resp).await;
    let plaintext = decrypt_frame(
        &mut transport,
        &b64d(std::str::from_utf8(&body).expect("b64 body")),
    )
    .expect("response decrypts");
    let response: Value = serde_json::from_slice(&plaintext).expect("response JSON");
    signing::verify_envelope(&response).expect("HTTP auth error is signed");
    assert_eq!(
        response["error"]["code"], -32002,
        "HTTP+SSE write tool is fail-closed without a session token"
    );
}

#[tokio::test]
async fn mcp_resource_size_caps() {
    let (_dir, bc, _alice, _bob) = seed_chain("mcp_caps");
    let server = server_for(&bc);
    let ctx = RequestCtx::new(TransportKind::Stdio);
    let response = server
        .handle(
            json!({"jsonrpc":"2.0","id":1,"method":"resources/read",
                   "params":{"uri":"chain://block/2","limit":99999}}),
            &ctx,
        )
        .expect("over-page request produces an error");
    assert_eq!(response["error"]["code"], -32030, "typed TooLarge error");

    let tiny = server_with_limits(
        &bc,
        McpLimits {
            max_resource_bytes: 32,
            ..Default::default()
        },
    );
    let response = tiny
        .handle(
            json!({"jsonrpc":"2.0","id":2,"method":"resources/read",
                   "params":{"uri":"chain://tip"}}),
            &ctx,
        )
        .expect("oversized resource produces an error");
    assert_eq!(response["error"]["code"], -32030, "byte cap enforced");
}

#[tokio::test]
async fn mcp_eventsubscription_frame_bounded() {
    let (_dir, bc, _alice, _bob) = seed_chain("mcp_frame");
    let tip_height = bc.tip().expect("tip").index;
    let server = server_for(&bc);
    let router = strangecoin_mcp::http_sse::router(Arc::clone(&server), server_identity());
    let (session, mut transport) = http_handshake(&router, "sse").await;
    let resp = router
        .clone()
        .oneshot(get_uri(&format!("/mcp/events?session={session}")))
        .await
        .expect("SSE opens");
    assert_eq!(resp.status(), axum::http::StatusCode::OK);

    for offset in 1..=80u64 {
        bc.event_bus().publish(NodeEvent::BlockApplied {
            height: tip_height + offset,
            hash: format!("{:064x}", tip_height + offset),
        });
    }

    let mut body = resp.into_body();
    let mut buffer = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let data = loop {
        let frame = tokio::time::timeout_at(deadline, body.frame())
            .await
            .expect("first event frame within 5s")
            .expect("body stays open")
            .expect("frame decodes");
        let chunk = frame.into_data().expect("data frame");
        buffer.push_str(&String::from_utf8_lossy(&chunk));
        if let Some(start) = buffer.find("data: ") {
            if let Some(end) = buffer[start + "data: ".len()..].find('\n') {
                break buffer[start + "data: ".len()..start + "data: ".len() + end]
                    .trim_end_matches('\r')
                    .to_string();
            }
        }
    };
    let plaintext = decrypt_frame(&mut transport, &b64d(&data)).expect("event frame decrypts");
    let notification: Value = serde_json::from_slice(&plaintext).expect("notification JSON");
    let params = &notification["params"];
    let events = params["events"].as_array().expect("batched frame");
    assert!(!events.is_empty(), "frame carries events");
    assert!(events.len() <= 64, "frame is bounded to 64 events");
    assert!(
        params["event"].is_object(),
        "single-event compat field kept"
    );
    signing::verify(
        params["signer"].as_str().unwrap(),
        &params["event"],
        params["signature"].as_str().unwrap(),
    )
    .expect("compat signature verifies");
    signing::verify(
        params["signer"].as_str().unwrap(),
        &json!({ "events": params["events"].clone() }),
        params["frameSignature"].as_str().unwrap(),
    )
    .expect("frame signature verifies");

    let (rpc_session, mut rpc_transport) = http_handshake(&router, "rpc").await;
    let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
        "params":{"name":"subscribe_events",
                  "arguments":{"from_height":tip_height + 1,"limit":4}}});
    let mut frame = Vec::new();
    encrypt_frame(
        &mut rpc_transport,
        &serde_json::to_vec(&request).unwrap(),
        &mut frame,
    )
    .expect("seal request");
    let resp = router
        .clone()
        .oneshot(post_plain("/mcp", &b64(&frame), Some(&rpc_session)))
        .await
        .expect("history request");
    let body = to_bytes(resp).await;
    let plaintext = decrypt_frame(
        &mut rpc_transport,
        &b64d(std::str::from_utf8(&body).expect("b64 body")),
    )
    .expect("history response decrypts");
    let response: Value = serde_json::from_slice(&plaintext).expect("response JSON");
    let payload: Value = serde_json::from_str(
        response["result"]["content"][0]["text"]
            .as_str()
            .expect("tool text"),
    )
    .expect("tool payload");
    assert_eq!(payload["events"].as_array().map(Vec::len), Some(4));
    assert!(payload["nextCursor"].as_u64().is_some(), "history is paged");
}

// ----------------------------------------- AI-P07: added protocol coverage

/// A valid AI-P06 height-based session authorizes the write tool; the
/// malformed tx bytes then fail at decode, proving authorization ran first.
#[cfg(feature = "rpc")]
#[tokio::test]
async fn mcp_write_tool_real_session_authorization() {
    use strangecoin_api::auth::AgentAuth;
    use strangecoin_api::session::{SessionMetadata, SessionPermission};
    use strangecoin_api::{AgentSessionManager, AgentSessionStore, HeightNow};
    use strangecoin_core::types::AgentId;

    let (_dir, bc, _alice, _bob) = seed_chain("mcp_write_session");
    let facade = bc.clone();
    let height_now: HeightNow = Arc::new(move || facade.tip().map(|b| b.index).unwrap_or(0));
    let manager = Arc::new(AgentSessionManager::new_height_based(
        Arc::new(strangecoin::storage::MetaSessionStore::new(
            bc.storage_engine(),
        )) as Arc<dyn AgentSessionStore>,
        AgentAuth::new(),
        10,
        10,
        height_now,
    ));
    let session = manager
        .create_session_with_id(
            "mcp-it-session".to_string(),
            AgentId([7u8; 33]),
            vec![SessionPermission::SubmitTransaction],
            SessionMetadata::default(),
        )
        .await
        .expect("session persisted in the AI-P06 store");

    let server = server_for(&bc);
    server.set_authorizer(Arc::new(
        strangecoin::mcp_authorizer::McpSessionAuthorizer::from_manager(manager),
    ));
    let ctx = RequestCtx::new(TransportKind::Stdio);
    let response = server
        .handle(
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                   "params":{"name":"submit_tx","arguments":{
                       "session_token":session.session_id,
                       "signed_tx_bytes":"00"}}}),
            &ctx,
        )
        .expect("typed response");
    signing::verify_envelope(&response).expect("response signed");
    assert_ne!(
        response["error"]["code"], -32002,
        "a real AI-P06 session passes the write-tool authorizer"
    );
    assert_eq!(
        response["error"]["code"], -32602,
        "only the malformed tx bytes are rejected, after authorization"
    );
}

/// Synthetic 200-tx block: one page must stay far smaller than the whole
/// resource (КГ #2 "большой блок не уводит память" — bounded response).
struct LargeBlockBackend {
    block: strangecoin::Block,
}

impl McpBackend for LargeBlockBackend {
    fn tip_header(&self) -> Option<BlockHeader> {
        Some(self.block.header())
    }

    fn block_by_height(&self, height: u64) -> Option<strangecoin::Block> {
        (height == self.block.index).then(|| self.block.clone())
    }

    fn block_by_hash(&self, hash_hex: &str) -> Option<strangecoin::Block> {
        (hash_hex == self.block.hash).then(|| self.block.clone())
    }

    fn get_balance(&self, _address: &str) -> u64 {
        0
    }

    fn get_nonce(&self, _address: &str) -> u64 {
        0
    }

    fn pending_balance(&self, _address: &str) -> u64 {
        0
    }

    fn submit_tx(&self, _tx: strangecoin::Transaction) -> Result<[u8; 32], McpError> {
        Err(McpError::Rejected("mock backend rejects txs".into()))
    }

    fn call_contract(
        &self,
        _address: &str,
        _calldata: Vec<u8>,
        _gas_limit: u64,
    ) -> Result<CallOutcome, McpError> {
        Err(McpError::NotFound("mock has no contracts".into()))
    }

    fn get_tx_with_receipt(&self, _txid_hex: &str) -> Result<TxRecord, McpError> {
        Err(McpError::NotFound("mock has no txs".into()))
    }

    fn contract_info(&self, _address: &str) -> Result<ContractInfo, McpError> {
        Err(McpError::NotFound("mock has no contracts".into()))
    }

    fn subscribe_events(&self) -> tokio::sync::mpsc::Receiver<McpEvent> {
        let (tx, rx) = tokio::sync::mpsc::channel(1);
        drop(tx);
        rx
    }

    fn user_op_status(&self, hash_hex: &str) -> Result<UserOpStatusView, McpError> {
        Err(McpError::NotFound(format!("mock userop: {hash_hex}")))
    }
    fn paymaster_info(&self) -> Result<PaymasterInfoView, McpError> {
        Err(McpError::Unsupported("mock has no paymaster".into()))
    }
    fn paymaster_quote(
        &self,
        _: &str,
        _: &strangecoin_core::UserOperation,
    ) -> Result<PaymasterQuoteView, McpError> {
        Err(McpError::Unsupported("mock has no paymaster".into()))
    }
    fn submit_user_op(&self, _: strangecoin_core::UserOperation) -> Result<[u8; 32], McpError> {
        Err(McpError::Rejected("mock".into()))
    }
}

#[test]
fn mcp_large_block_page_is_bounded() {
    let transactions = (0..200u64)
        .map(|i| {
            strangecoin::Transaction::coinbase(
                "coinbase",
                &format!("rsc1-large-{i}"),
                i,
                strangecoin::consensus::CHAIN_ID_REGTEST,
            )
        })
        .collect();
    let block = strangecoin::Block {
        scip_signals: 0,
        base_fee_per_gas: 0,
        index: 1,
        timestamp: 1_700_000_000,
        transactions,
        previous_hash: "0".repeat(64),
        hash: "11".repeat(32),
        nonce: 0,
        target: "ff".repeat(32),
        consensus_version: 1,
        state_root: [0u8; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
    };
    let backend: Arc<dyn McpBackend> = Arc::new(LargeBlockBackend { block });
    let server = McpServer::new(backend, server_identity());
    let ctx = RequestCtx::new(TransportKind::Stdio);
    let full = server
        .handle(
            json!({"jsonrpc":"2.0","id":1,"method":"resources/read",
                   "params":{"uri":"chain://block/1"}}),
            &ctx,
        )
        .expect("whole block read");
    let page = server
        .handle(
            json!({"jsonrpc":"2.0","id":2,"method":"resources/read",
                   "params":{"uri":"chain://block/1","cursor":0,"limit":1}}),
            &ctx,
        )
        .expect("one-page read");
    signing::verify_envelope(&page).expect("page response signed");
    let full_text = full["result"]["contents"][0]["text"]
        .as_str()
        .expect("whole block text");
    let page_text = page["result"]["contents"][0]["text"]
        .as_str()
        .expect("page text");
    assert!(
        page_text.len() * 10 < full_text.len(),
        "one page must stay far below the whole block ({} vs {} bytes)",
        page_text.len(),
        full_text.len()
    );
    let payload: Value = serde_json::from_str(page_text).expect("page JSON");
    assert_eq!(payload["totalItems"], 200, "full count is reported");
    assert_eq!(payload["txs"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        page["result"]["nextCursor"], 1,
        "cursor points at the next tx"
    );
}

/// КГ #3: a real applied block yields one signed MCP frame. The mining
/// worker itself is exercised by the node suite; here the BlockApplied
/// event carries the height/hash of a block actually committed to the
/// facade (never fabricated), published on the same node EventBus.
#[tokio::test]
async fn mcp_applied_block_notification_is_one_bounded_frame() {
    let (_dir, bc, _alice, _bob) = seed_chain("mcp_applied_block");
    let server = server_for(&bc);
    let router = strangecoin_mcp::http_sse::router(Arc::clone(&server), server_identity());
    let (session, mut transport) = http_handshake(&router, "sse").await;
    let resp = router
        .clone()
        .oneshot(get_uri(&format!("/mcp/events?session={session}")))
        .await
        .expect("SSE opens");
    assert_eq!(resp.status(), axum::http::StatusCode::OK);

    strangecoin::test_support::advance_height(&bc);
    let tip = bc.tip().expect("applied child tip");
    bc.event_bus().publish(NodeEvent::BlockApplied {
        height: tip.index,
        hash: tip.hash.clone(),
    });

    let mut body = resp.into_body();
    let mut buffer = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let data = loop {
        let frame = tokio::time::timeout_at(deadline, body.frame())
            .await
            .expect("applied-block frame within 5s")
            .expect("body stays open")
            .expect("frame decodes");
        let chunk = frame.into_data().expect("data frame");
        buffer.push_str(&String::from_utf8_lossy(&chunk));
        if let Some(start) = buffer.find("data: ") {
            let rest = &buffer[start + "data: ".len()..];
            if let Some(end) = rest.find('\n') {
                break rest[..end].trim_end_matches('\r').to_string();
            }
        }
    };
    let plaintext = decrypt_frame(&mut transport, &b64d(&data)).expect("event decrypts");
    let notification: Value = serde_json::from_slice(&plaintext).expect("notification JSON");
    assert_eq!(
        notification["method"].as_str(),
        Some("notifications/strangecoin/event")
    );
    let params = &notification["params"];
    let events = params["events"].as_array().expect("batched frame");
    // S5-mcp-P02: one applied block folds into one bounded frame carrying
    // BlockApplied + its FeeDelta (no second frame).
    assert_eq!(events.len(), 2, "one block, two derived events, one frame");
    assert!(events.len() <= 64, "frame stays bounded");
    assert_eq!(events[0]["event_type"], "BlockApplied");
    assert_eq!(events[0]["height"], tip.index);
    assert_eq!(events[0]["hash"], tip.hash);
    assert_eq!(events[1]["event_type"], "FeeDelta");
    assert_eq!(events[1]["height"], tip.index);
    signing::verify(
        params["signer"].as_str().unwrap(),
        &params["event"],
        params["signature"].as_str().unwrap(),
    )
    .expect("per-event signature verifies");
    signing::verify(
        params["signer"].as_str().unwrap(),
        &json!({ "events": params["events"].clone() }),
        params["frameSignature"].as_str().unwrap(),
    )
    .expect("frame signature verifies");
}

// ------------------------------------------- S5-mcp-P01: economy toolset

fn direct_tool(server: &McpServer, id: u64, name: &str, args: Value) -> Value {
    let ctx = RequestCtx::new(TransportKind::Stdio);
    let response = server
        .handle(
            json!({"jsonrpc":"2.0","id":id,"method":"tools/call",
                   "params":{"name":name,"arguments":args}}),
            &ctx,
        )
        .expect("responds");
    signing::verify_envelope(&response).expect("signed envelope");
    response
}

fn direct_resource(server: &McpServer, id: u64, uri: &str) -> Value {
    let ctx = RequestCtx::new(TransportKind::Stdio);
    let response = server
        .handle(
            json!({"jsonrpc":"2.0","id":id,"method":"resources/read","params":{"uri":uri}}),
            &ctx,
        )
        .expect("responds");
    signing::verify_envelope(&response).expect("signed envelope");
    response
}

fn tool_output(response: &Value) -> Value {
    serde_json::from_str(
        response["result"]["content"][0]["text"]
            .as_str()
            .expect("canonical tool text"),
    )
    .expect("tool JSON")
}

fn resource_output(response: &Value) -> Value {
    serde_json::from_str(
        response["result"]["contents"][0]["text"]
            .as_str()
            .expect("canonical resource text"),
    )
    .expect("resource JSON")
}

fn sample_userop(sender: &str) -> String {
    let op = strangecoin_core::UserOperation {
        sender: sender.to_string(),
        nonce: 0,
        init_code: Vec::new(),
        call_data: vec![0xaa, 0xbb, 0xcc, 0xdd],
        gas_limits: strangecoin_core::UserGasLimits {
            validation: 10_000,
            execution: 100_000,
        },
        max_fee_per_gas: 1_000,
        max_priority_fee_per_gas: 10,
        paymaster_and_data: Vec::new(),
        signature: vec![0x11; 64],
    };
    hex::encode(strangecoin_core::encode_user_op(&op).expect("op encodes"))
}

fn fee_market_facade(prefix: &str) -> (TestDir, BlockchainFacade, String) {
    let dir = TestDir::new(prefix);
    let facade = create_test_blockchain(dir.path());
    let address = generate_keypairs(1)[0].0.clone();
    facade.set_devnet_enabled(true).expect("devnet gate");
    facade
        .force_scip_activation(3, facade.tip_height() + 1)
        .expect("SCIP-3 activation");
    craft_block_at_with_signals(&facade, vec![], 1, 0);
    craft_block_at_with_signals(&facade, vec![], 2, 0);
    (dir, facade, address)
}

#[test]
fn mcp_economy_tools_round_trip() {
    let (_dir, facade, address) = fee_market_facade("mcp_econ");
    let server = server_for(&facade);

    let quote = tool_output(&direct_tool(
        &server,
        1,
        "estimate_fee",
        json!({"to":address,
               "data":"0xaabbccdd","gas_limit":21000}),
    ));
    assert!(quote.get("base_fee").is_some(), "new output field");
    assert!(quote.get("suggested_tip").is_some(), "new output field");
    assert_eq!(
        quote["max_fee"],
        quote["base_fee"].as_u64().unwrap() + quote["suggested_tip"].as_u64().unwrap()
    );
    assert_eq!(
        quote["base_fee_per_gas"], quote["base_fee"],
        "legacy alias retained"
    );

    let history = tool_output(&direct_tool(
        &server,
        2,
        "fee_history",
        json!({"blocks":4,"limit":2,"percentiles":[50]}),
    ));
    assert_eq!(history["baseFeePerGas"].as_array().unwrap().len(), 2);
    assert_eq!(history["reward"].as_array().unwrap().len(), 2);
    assert!(history["nextCursor"].is_string(), "pagination hint");

    let second_page = tool_output(&direct_tool(
        &server,
        3,
        "fee_history",
        json!({"blocks":4,"limit":2,"percentiles":[50],
               "cursor":history["nextCursor"].as_str().unwrap()}),
    ));
    assert_ne!(
        second_page["oldestBlock"], history["oldestBlock"],
        "second page moves back through history"
    );

    let fees = direct_resource(&server, 4, "chain://fees");
    let fees_value = resource_output(&fees);
    assert_eq!(fees_value["max_fee_per_gas"], quote["max_fee"]);

    let unknown = direct_tool(
        &server,
        5,
        "get_userop_status",
        json!({"hash":"ab".repeat(32)}),
    );
    assert_eq!(
        unknown["result"]["isError"], true,
        "unknown UserOp is an honest isError result"
    );
    assert!(
        unknown["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("not found"),
        "message stays typed, never fabricated"
    );
}

#[test]
fn mcp_submit_userop_auth_fail_closed() {
    let (_dir, facade, address) = fee_market_facade("mcp_econ_auth");
    let server = server_for(&facade);
    let op = sample_userop(&address);
    for args in [
        json!({"user_op":op.clone()}),
        json!({"user_op":op.clone(),"session_token":"forged"}),
    ] {
        let response = direct_tool(&server, 1, "submit_userop", args);
        assert_eq!(
            response["error"]["code"], -32002,
            "fail-closed on stdio too"
        );
    }
}

#[test]
fn mcp_paymaster_quote_is_read_only_and_honest() {
    let (_dir, facade, _address) = fee_market_facade("mcp_econ_pm");
    let agent = "agent-1";
    facade.seed_paymaster_deposit("sc1paymaster", agent, 1_000_000, [2u8; 33]);
    facade.set_paymaster_policy(PaymasterPolicySnapshot {
        config: PaymasterConfig {
            enabled: true,
            contract: "sc1paymaster".into(),
            whitelist: vec![agent.into()],
            ..PaymasterConfig::default()
        },
        quota: Arc::new(PaymasterQuota::new(facade.storage_engine())),
    });
    let server = server_for(&facade);
    let op = sample_userop(agent);
    let args = json!({"agent":agent,"op":op});

    let first = tool_output(&direct_tool(&server, 1, "paymaster_quote", args.clone()));
    assert_eq!(first["verdict"], "ok");
    assert_eq!(first["deposit"], 1_000_000);
    assert_eq!(first["quota_used"], 0);
    let second = tool_output(&direct_tool(&server, 2, "paymaster_quote", args));
    assert_eq!(second, first, "a quote never consumes quota");

    let info = resource_output(&direct_resource(
        &server,
        3,
        "chain://paymaster/sc1paymaster",
    ));
    assert_eq!(info["enabled"], true);
    assert_eq!(info["contract"], "sc1paymaster");
    let foreign = direct_resource(&server, 4, "chain://paymaster/unconfigured");
    assert_eq!(
        foreign["error"]["code"], -32001,
        "unconfigured paymaster is honest"
    );
}

#[test]
fn mcp_economy_parity_with_eth_and_agent_fee_quote() {
    let (_dir, facade, address) = fee_market_facade("mcp_econ_parity");
    let server = server_for(&facade);
    let quote = tool_output(&direct_tool(
        &server,
        1,
        "estimate_fee",
        json!({"to":address,"data":"0xaabbccdd","gas_limit":21000}),
    ));
    let agent_fee = facade.current_fee().expect("fee market active");
    let agent_unit = agent_fee
        .base_fee_per_gas
        .saturating_add(agent_fee.suggested_tip_per_gas);
    assert_eq!(
        quote["max_fee"], agent_unit,
        "MCP == agent_estimateTaskCost unit price"
    );
    assert_eq!(
        quote["max_fee"],
        eth::gas_price(&facade),
        "MCP == eth_gasPrice"
    );

    let eth_history = eth::fee_history(&facade, 8, &[50]);
    let mcp_history = tool_output(&direct_tool(
        &server,
        2,
        "fee_history",
        json!({"blocks":8,"percentiles":[50]}),
    ));
    let parse_quantity = |value: &Value| -> u64 {
        let hex = value.as_str().unwrap().trim_start_matches("0x");
        u64::from_str_radix(hex, 16).unwrap()
    };
    let eth_bases: Vec<u64> = eth_history["baseFeePerGas"]
        .as_array()
        .unwrap()
        .iter()
        .map(parse_quantity)
        .collect();
    let mcp_bases: Vec<u64> = mcp_history["baseFeePerGas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_u64().unwrap())
        .collect();
    assert_eq!(
        mcp_bases, eth_bases,
        "MCP fee history == eth_feeHistory base fees"
    );
    assert_eq!(
        mcp_history["gasUsedRatio"], eth_history["gasUsedRatio"],
        "MCP fee history == eth_feeHistory gasUsedRatio"
    );
    let eth_rewards: Vec<Vec<u64>> = eth_history["reward"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row.as_array().unwrap().iter().map(parse_quantity).collect())
        .collect();
    let mcp_rewards: Vec<Vec<u64>> = mcp_history["reward"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            row.as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_u64().unwrap())
                .collect()
        })
        .collect();
    assert_eq!(
        mcp_rewards, eth_rewards,
        "MCP fee history == eth_feeHistory rewards"
    );
    assert_eq!(
        mcp_history["baseFeePerGas"].as_array().unwrap().len(),
        mcp_history["gasUsedRatio"].as_array().unwrap().len(),
        "fee history arrays stay parallel (BF-S5-003)"
    );
    assert_eq!(
        mcp_history["baseFeePerGas"].as_array().unwrap().len(),
        mcp_history["reward"].as_array().unwrap().len(),
        "fee history arrays stay parallel (BF-S5-003)"
    );
}

#[tokio::test]
async fn agent_estimate_task_cost_parity_with_mcp_estimate_fee() {
    use strangecoin_api::auth::AuthMiddleware;
    use strangecoin_api::methods::MethodRegistry;
    use strangecoin_api::session::{
        AgentSession, InMemorySessionStore, SessionMetadata, SessionPermission,
    };
    use strangecoin_api::{AgentSessionManager, ApiContext, HeightNow, ServerConfig};
    use strangecoin_core::economics::fee_market::TRANSFER_GAS_COST;
    use strangecoin_core::types::AgentId;

    let (_dir, facade, address) = fee_market_facade("agent_cost_parity");
    let server = server_for(&facade);
    let quote = tool_output(&direct_tool(
        &server,
        1,
        "estimate_fee",
        json!({"to":address,"data":"0xaabbccdd","gas_limit":21000}),
    ));
    let height = facade.tip_height();
    let auth = Arc::new(AuthMiddleware::new());
    let sessions = Arc::new(AgentSessionManager::new(
        Arc::new(InMemorySessionStore::new()),
        auth.auth().clone(),
        Duration::from_secs(100),
        10,
    ));
    let clock: HeightNow = Arc::new(move || height);
    let mut context = ApiContext::new(
        sessions,
        auth,
        Arc::new(facade.clone()) as Arc<dyn AgentBackend>,
        Arc::new(ServerConfig::test_default()),
    );
    context.height_now = clock;
    let context = Arc::new(context);
    let mut methods = MethodRegistry::new();
    methods.register_all_live(&context);
    let session = AgentSession::new_at_height(
        "parity".into(),
        AgentId([7u8; 33]),
        vec![SessionPermission::ReadAccount],
        0,
        0,
        SessionMetadata::default(),
    );
    let cost = methods
        .execute_method(
            "agent_estimateTaskCost",
            &session,
            Some(json!({
                "task_spec": { "type": "transfer", "amount": 5 },
                "from": address
            })),
        )
        .await
        .expect("fee-aware cost quote");
    assert_eq!(cost["base_fee_per_gas"], quote["base_fee_per_gas"]);
    assert_eq!(
        cost["suggested_tip_per_gas"],
        quote["suggested_tip_per_gas"]
    );
    assert_eq!(cost["base_fee"], quote["base_fee"]);
    assert_eq!(cost["suggested_tip"], quote["suggested_tip"]);
    assert_eq!(cost["fee_quote"]["height"], height);
    assert_eq!(cost["fee_quote"]["deadline_height"], height + 64);
    assert_eq!(cost["sponsor_quote"]["verdict"], "unavailable");
    // BF-S5-011: the escrow estimate is explicitly labelled as a 2× empty-call
    // proxy, never presented as a deposit+settle dry-run.
    assert_eq!(cost["escrow_cost_mode"], "2x_empty_call_proxy");

    // BF-S5-001: transfer consumes the consensus gas, so fee_sc is the real
    // cost (not zero) and matches MCP `estimate_fee` on both gas and price.
    let unit_price = quote["max_fee"].as_u64().expect("unit price");
    assert!(unit_price > 0, "fee market must be active in this fixture");
    assert_eq!(cost["gas_units"], TRANSFER_GAS_COST);
    assert_eq!(cost["gas_estimate"], TRANSFER_GAS_COST);
    assert_eq!(cost["fee_quote"]["gas_units"], TRANSFER_GAS_COST);
    assert_eq!(
        cost["fee_sc"],
        TRANSFER_GAS_COST.saturating_mul(unit_price).to_string(),
        "transfer fee_sc == TRANSFER_GAS_COST * unit_price"
    );
    let escrow = cost["escrow_cost"]
        .as_str()
        .unwrap()
        .parse::<u128>()
        .unwrap();
    let fee = cost["fee_sc"].as_str().unwrap().parse::<u128>().unwrap();
    assert_eq!(
        cost["total_sc"],
        (5u128 + fee + escrow).to_string(),
        "total_sc == amount + fee_sc + escrow_cost"
    );
}

// ---- S5-mcp-P02 (ADR-0029 amendment 16) ----

fn post_stream(
    uri: &str,
    session: &str,
    body: &str,
    accept_sse: bool,
    version: Option<&str>,
) -> axum::http::Request<axum::body::Body> {
    let mut builder = axum::http::Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "text/plain")
        .header("Mcp-Session-Id", session);
    if accept_sse {
        builder = builder.header("accept", "application/json, text/event-stream");
    }
    if let Some(version) = version {
        builder = builder.header("MCP-Protocol-Version", version);
    }
    builder
        .body(axum::body::Body::from(body.to_string()))
        .expect("stream request")
}

fn get_stream(uri: &str, session: &str) -> axum::http::Request<axum::body::Body> {
    axum::http::Request::builder()
        .method("GET")
        .uri(uri)
        .header("accept", "text/event-stream")
        .header("Mcp-Session-Id", session)
        .body(axum::body::Body::empty())
        .expect("stream GET request")
}

fn stream_router(bc: &BlockchainFacade) -> axum::Router {
    let state = strangecoin_mcp::http_sse::HttpState::new(server_for(bc), server_identity());
    strangecoin_mcp::http_sse::router_with_state_and_streamable(state, true)
}

async fn encrypted_request(
    transport: &mut strangecoin_net::NoiseTransport,
    request: Value,
) -> String {
    let bytes = serde_json::to_vec(&request).expect("request serializes");
    let mut frame = Vec::new();
    encrypt_frame(transport, &bytes, &mut frame).expect("request encrypts");
    b64(&frame)
}

async fn sse_frame(
    body: &mut axum::body::Body,
    deadline: tokio::time::Instant,
) -> (Option<String>, String) {
    loop {
        let frame = tokio::time::timeout_at(deadline, body.frame())
            .await
            .expect("SSE frame within deadline")
            .expect("body stays open")
            .expect("frame decodes");
        let chunk = frame.into_data().expect("data frame");
        let text = String::from_utf8_lossy(&chunk).to_string();
        if text.contains("data: ") {
            let id = text
                .lines()
                .find_map(|line| line.strip_prefix("id: "))
                .map(str::to_string);
            let data = text
                .lines()
                .find_map(|line| line.strip_prefix("data: "))
                .unwrap_or_default()
                .trim_end_matches('\r')
                .to_string();
            return (id, data);
        }
    }
}

#[tokio::test]
async fn mcp_streamable_http_round_trip_and_negotiation() {
    let (_dir, bc, _alice, _bob) = seed_chain("mcp_streamable_rt");
    let router = stream_router(&bc);

    // Unauthenticated streamable POST is rejected before chain state is read.
    let resp = router
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri("/mcp/stream")
                .body(axum::body::Body::from("AAAA"))
                .expect("request"),
        )
        .await
        .expect("request");
    assert_eq!(resp.status(), axum::http::StatusCode::UNAUTHORIZED);

    let (session, mut transport) = http_handshake(&router, "stream").await;
    // The legacy endpoints remain reachable in streamable mode.
    let (_rpc_session, _) = http_handshake(&router, "rpc").await;

    let request = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-03-26"}
    });
    let body = encrypted_request(&mut transport, request).await;
    let resp = router
        .clone()
        .oneshot(post_stream(
            "/mcp/stream",
            &session,
            &body,
            false,
            Some("2025-03-26"),
        ))
        .await
        .expect("stream request");
    assert_eq!(resp.status(), axum::http::StatusCode::OK);
    let raw = to_bytes(resp).await;
    let body_text = String::from_utf8_lossy(&raw);
    let plaintext = decrypt_frame(&mut transport, &b64d(&body_text)).expect("response decrypts");
    let response: Value = serde_json::from_slice(&plaintext).expect("response JSON");
    signing::verify_envelope(&response).expect("V-43 envelope on streamable HTTP");
    assert_eq!(response["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(
        response["signer"].as_str(),
        Some(hex::encode(server_identity().public_key()).as_str())
    );

    // V-46 (agent key theft): write tools stay session-gated on the new
    // transport too — a missing token is a signed -32002, never a quiet accept.
    let request = json!({
        "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": {"name": "submit_userop",
                   "arguments": {"user_op": sample_userop("agent-1")}}
    });
    let body = encrypted_request(&mut transport, request).await;
    let resp = router
        .clone()
        .oneshot(post_stream("/mcp/stream", &session, &body, false, None))
        .await
        .expect("write request");
    let raw = to_bytes(resp).await;
    let body_text = String::from_utf8_lossy(&raw);
    let plaintext = decrypt_frame(&mut transport, &b64d(&body_text)).expect("response decrypts");
    let response: Value = serde_json::from_slice(&plaintext).expect("response JSON");
    assert_eq!(response["error"]["code"], -32002);
    signing::verify_envelope(&response).expect("signed error envelope");

    // Unsupported version and wrong session kind are fail-closed.
    let resp = router
        .clone()
        .oneshot(post_stream(
            "/mcp/stream",
            &session,
            "AAAA",
            false,
            Some("1999-01-01"),
        ))
        .await
        .expect("request");
    assert_eq!(resp.status(), axum::http::StatusCode::BAD_REQUEST);
    let resp = router
        .clone()
        .oneshot(get_stream("/mcp/stream", &session))
        .await
        .expect("request");
    assert_eq!(resp.status(), axum::http::StatusCode::OK, "SSE opens");

    let resp = router
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .method("DELETE")
                .uri("/mcp/stream")
                .header("Mcp-Session-Id", &session)
                .body(axum::body::Body::empty())
                .expect("request"),
        )
        .await
        .expect("request");
    assert_eq!(resp.status(), axum::http::StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn mcp_streamable_subscription_is_resumable_and_bounded() {
    let (_dir, bc, _alice, _bob) = seed_chain("mcp_streamable_sub");
    let router = stream_router(&bc);
    let (session, mut transport) = http_handshake(&router, "stream").await;
    let tip = bc.tip().expect("tip");
    let request = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "subscribe_events",
                   "arguments": {"filter": {"event_types": ["BlockApplied", "FeeDelta"]}}}
    });
    let body = encrypted_request(&mut transport, request).await;
    let resp = router
        .clone()
        .oneshot(post_stream("/mcp/stream", &session, &body, true, None))
        .await
        .expect("subscribe");
    assert_eq!(resp.status(), axum::http::StatusCode::OK);
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    assert!(content_type.starts_with("text/event-stream"));
    let mut body = resp.into_body();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let (_, ack) = sse_frame(&mut body, deadline).await;
    let plaintext = decrypt_frame(&mut transport, &b64d(&ack)).expect("ack decrypts");
    let ack: Value = serde_json::from_slice(&plaintext).expect("ack JSON");
    assert_eq!(tool_output(&ack)["subscribed"], true);

    bc.event_bus().publish(NodeEvent::BlockApplied {
        height: tip.index,
        hash: tip.hash.clone(),
    });
    let (id, data) = sse_frame(&mut body, deadline).await;
    let id = id.expect("SSE event id");
    let plaintext = decrypt_frame(&mut transport, &b64d(&data)).expect("event decrypts");
    let notification: Value = serde_json::from_slice(&plaintext).expect("notification JSON");
    let params = &notification["params"];
    assert!(
        params["events"]
            .as_array()
            .is_some_and(|events| events.len() <= 64),
        "one bounded frame"
    );
    signing::verify(
        params["signer"].as_str().expect("signer"),
        &params["event"],
        params["signature"].as_str().expect("signature"),
    )
    .expect("V-43 signature on streamable notification");

    // Reconnect with Last-Event-ID: history replays from seq id + 1.
    let resp = router
        .clone()
        .oneshot(get_stream(
            &format!("/mcp/stream?last_event_id={id}"),
            &session,
        ))
        .await
        .expect("reconnect");
    let mut replay = resp.into_body();
    let (_, replay_data) = sse_frame(&mut replay, deadline).await;
    let plaintext = decrypt_frame(&mut transport, &b64d(&replay_data)).expect("replay decrypts");
    let replayed: Value = serde_json::from_slice(&plaintext).expect("replay JSON");
    assert!(
        ["BlockApplied", "FeeDelta", "TxConfirmed", "EventLog"].contains(
            &replayed["params"]["event"]["event_type"]
                .as_str()
                .unwrap_or_default()
        ),
        "resumable replay continues after the last delivered seq"
    );
    assert_eq!(replayed["params"]["event"]["height"], tip.index);
}

#[tokio::test]
async fn mcp_streamable_backpressure_sends_resub_hint() {
    let (_dir, bc, _alice, _bob) = seed_chain("mcp_streamable_bp");
    // Tiny frames force the bounded SSE channel to fill deterministically.
    let limits = McpLimits {
        event_frame_cap: 2,
        ..McpLimits::default()
    };
    let backend: Arc<dyn McpBackend> = Arc::new(bc.clone());
    let server = McpServer::with_limits(backend, server_identity(), limits).expect("limits");
    let state = strangecoin_mcp::http_sse::HttpState::new(server, server_identity());
    let router = strangecoin_mcp::http_sse::router_with_state_and_streamable(state, true);
    let (session, mut transport) = http_handshake(&router, "stream").await;
    let request = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "subscribe_events", "arguments": {}}
    });
    let body = encrypted_request(&mut transport, request).await;
    let resp = router
        .clone()
        .oneshot(post_stream("/mcp/stream", &session, &body, true, None))
        .await
        .expect("subscribe");
    assert_eq!(resp.status(), axum::http::StatusCode::OK);
    let mut body = resp.into_body();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let (_, ack) = sse_frame(&mut body, deadline).await;
    let _ = decrypt_frame(&mut transport, &b64d(&ack)).expect("ack decrypts");

    // More than the bounded frame cap and SSE channel capacity: the push task
    // must drop and emit a signed resubscribe hint instead of blocking.
    for height in 1..=400u64 {
        bc.event_bus().publish(NodeEvent::BlockApplied {
            height,
            hash: format!("{height:064x}"),
        });
    }
    // Let the bounded SSE channel fill before reading: a slow consumer must
    // receive a hint, not block the consensus/event path.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mut hinted = false;
    while tokio::time::Instant::now() < deadline {
        let (_, data) = sse_frame(&mut body, deadline).await;
        let plaintext = decrypt_frame(&mut transport, &b64d(&data)).expect("frame decrypts");
        let notification: Value = serde_json::from_slice(&plaintext).expect("JSON");

        if notification["method"] == "notifications/strangecoin/resubscribe" {
            assert!(notification["params"]["hint"]["fromHeight"].is_u64());
            signing::verify(
                notification["params"]["signer"].as_str().expect("signer"),
                &notification["params"]["hint"],
                notification["params"]["signature"]
                    .as_str()
                    .expect("signature"),
            )
            .expect("hint is signed");
            hinted = true;
            break;
        }
    }
    assert!(
        hinted,
        "backpressure emits a resubscribe hint, never blocks"
    );
}

#[tokio::test]
async fn mcp_fee_delta_and_userop_subscription_events_are_height_ordered() {
    let (_dir, facade, _alice, _bob) = seed_chain("mcp_fee_delta_sub");
    let server = server_for(&facade);
    let mut rx = server.backend().subscribe_events();
    let tip = facade.tip().expect("tip");
    facade.event_bus().publish(NodeEvent::BlockApplied {
        height: tip.index,
        hash: tip.hash.clone(),
    });
    let batch = tokio::time::timeout(Duration::from_secs(5), collect_frame(&mut rx, 64))
        .await
        .expect("one bounded frame")
        .expect("events");
    assert!(batch.len() <= 64);
    let types: Vec<&str> = batch
        .iter()
        .map(|event| match event {
            McpEvent::BlockApplied { .. } => "BlockApplied",
            McpEvent::FeeDelta { .. } => "FeeDelta",
            McpEvent::TxConfirmed { .. } => "TxConfirmed",
            McpEvent::EventLog { .. } => "EventLog",
            McpEvent::UserOpLifecycle { .. } => "UserOpLifecycle",
            McpEvent::EscrowFeeContext { .. } => "EscrowFeeContext",
        })
        .collect();
    assert_eq!(types.first(), Some(&"BlockApplied"));
    let delta = batch
        .iter()
        .find(|event| matches!(event, McpEvent::FeeDelta { .. }))
        .expect("FeeDelta after the block");
    let McpEvent::FeeDelta {
        height,
        base_fee_after,
        ..
    } = delta
    else {
        unreachable!()
    };
    assert_eq!(*height, tip.index);
    assert_eq!(*base_fee_after, tip.base_fee_per_gas);

    // Submitted > pooled come from the real admission call site, height-keyed.
    let dir = TestDir::new("mcp_userop_lifecycle_sub");
    let facade = create_test_blockchain(dir.path());
    facade.set_devnet_enabled(true).expect("devnet gate");
    let base = facade.tip().map(|block| block.index + 1).unwrap_or(1);
    for (id, _) in STAGE5_SCIP_VERSIONS {
        facade
            .force_scip_activation(*id, base)
            .expect("regtest SCIP override");
    }
    facade.set_aa_mode(true);
    let server = server_for(&facade);
    let mut rx = server.backend().subscribe_events();
    let op = strangecoin_core::UserOperation {
        sender: "sc1aaaccount".to_string(),
        nonce: 1,
        init_code: Vec::new(),
        call_data: vec![1, 2, 3, 4],
        gas_limits: strangecoin_core::UserGasLimits {
            validation: 100,
            execution: 1_000,
        },
        max_fee_per_gas: 2_048,
        max_priority_fee_per_gas: 10,
        paymaster_and_data: Vec::new(),
        signature: vec![0; 64],
    };
    let id = hex::encode(op.hash());
    facade.submit_user_op(op).expect("AA-active pool");
    let mut states = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while states.len() < 2 {
        let event = tokio::time::timeout_at(deadline, rx.recv())
            .await
            .expect("userop events")
            .expect("channel open");
        if let McpEvent::UserOpLifecycle {
            hash,
            state,
            height,
            ..
        } = event
        {
            if hash == id {
                states.push((state, height));
            }
        }
    }
    assert_eq!(states[0].0, "submitted");
    assert_eq!(states[1].0, "pooled");
    assert_eq!(states[0].1, base);
    assert_eq!(states[1].1, base, "height-ordered, no wall clock");
}

#[tokio::test]
async fn mcp_userop_bundled_and_terminal_events_follow_the_committed_bundle() {
    let dir = TestDir::new("mcp_userop_bundle_sub");
    let facade = create_test_blockchain(dir.path());
    facade.set_devnet_enabled(true).expect("devnet gate");
    // Prefund before the SCIP override: the prefund block must follow the
    // pre-activation base-fee rule (account_abstraction.rs pattern).
    let key = strangecoin::devnet_core::dev_account_secret(0).expect("dev bundler key");
    let bundler_address = strangecoin::devnet_core::dev_account_address(0).expect("dev address");
    facade
        .devnet_prefund(std::slice::from_ref(&bundler_address), 10_000, 1)
        .expect("prefund bundler");
    facade.dev_set_tip_base_fee(1).expect("bounded base fee");
    let base = facade.tip().map(|block| block.index + 1).unwrap_or(1);
    for (id, _) in STAGE5_SCIP_VERSIONS {
        facade
            .force_scip_activation(*id, base)
            .expect("regtest SCIP override");
    }
    facade.set_aa_mode(true);
    facade.set_bundler_key(Some(key));

    let op = strangecoin_core::UserOperation {
        sender: "sc1aaaccount".to_string(),
        nonce: 3,
        init_code: Vec::new(),
        call_data: vec![1, 2, 3, 4],
        gas_limits: strangecoin_core::UserGasLimits {
            validation: 100,
            execution: 1_000,
        },
        max_fee_per_gas: 1,
        max_priority_fee_per_gas: 0,
        paymaster_and_data: Vec::new(),
        signature: vec![0; 64],
    };
    let id = hex::encode(op.hash());
    facade.submit_user_op(op.clone()).expect("AA-active pool");

    let bundler = bundler_address.clone();
    let base_fee = facade.tip().expect("tip").base_fee_per_gas;
    let plan = strangecoin::bundler::plan_bundle(
        vec![op],
        facade.chain_id(),
        facade.get_nonce(&bundler) + 1,
        base_fee,
        &key,
    )
    .expect("signed EntryPoint bundle");
    strangecoin::test_support::craft_block_at(&facade, vec![plan.transaction], 1);
    let tip = facade.tip().expect("committed bundle tip");

    let server = server_for(&facade);
    let mut rx = server.backend().subscribe_events();
    facade.event_bus().publish(NodeEvent::BlockApplied {
        height: tip.index,
        hash: tip.hash.clone(),
    });
    let batch = tokio::time::timeout(Duration::from_secs(5), collect_frame(&mut rx, 64))
        .await
        .expect("one bounded frame")
        .expect("events");
    let states: Vec<String> = batch
        .iter()
        .filter_map(|event| match event {
            McpEvent::UserOpLifecycle {
                hash,
                state,
                height,
                ..
            } if hash == &id && *height == tip.index => Some(state.clone()),
            _ => None,
        })
        .collect();
    assert!(
        states.first().is_some_and(|state| state == "bundled"),
        "bundled state comes from the committed EntryPoint bundle: {states:?}"
    );
    assert!(
        states
            .get(1)
            .is_some_and(|state| state == "included" || state == "rejected"),
        "terminal state is receipt-derived, never fabricated: {states:?}"
    );
    assert!(batch.len() <= 64, "one bounded frame after the block");
}
