//! WebSocket subscriptions are EventBus-driven (no polling, no consensus blocking).

mod common;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use strangecoin::events::NodeEvent;
use strangecoin_api::backend::ChainBackend;
use strangecoin_api::{JsonRpcServer, RpcServerConfig};
use tokio_tungstenite::tungstenite::Message;

fn free_pair() -> (u16, u16) {
    let http = common::random_port();
    let mut ws = common::random_port();
    while ws == http {
        ws = common::random_port();
    }
    (http, ws)
}

async fn wait_for_ws(port: u16) {
    let address = format!("127.0.0.1:{port}");
    for _ in 0..100 {
        if tokio::net::TcpStream::connect(&address).await.is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("WS listener on {port} never became ready");
}

async fn next_json<S>(socket: &mut tokio_tungstenite::WebSocketStream<S>) -> Value
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let frame = tokio::time::timeout(Duration::from_secs(3), socket.next())
        .await
        .expect("notification within 3 s")
        .expect("socket open")
        .expect("websocket frame");
    let Message::Text(text) = frame else {
        panic!("unexpected frame: {frame:?}");
    };
    serde_json::from_str(&text).expect("valid JSON-RPC frame")
}

#[tokio::test]
async fn mining_event_reaches_a_new_heads_subscriber() {
    let dir = common::TestDir::new("rpc_subscribe");
    let chain = common::create_test_blockchain(dir.path());
    let (http_port, ws_port) = free_pair();
    let config = RpcServerConfig {
        http_addr: SocketAddr::from(([127, 0, 0, 1], http_port)),
        ws_addr: SocketAddr::from(([127, 0, 0, 1], ws_port)),
        ..Default::default()
    };
    let server = JsonRpcServer::new(config, Arc::new(chain.clone()) as Arc<dyn ChainBackend>);
    let shutdown = Arc::new(AtomicBool::new(false));
    let stop = Arc::clone(&shutdown);
    let task = tokio::spawn(async move { server.serve(stop).await });

    wait_for_ws(ws_port).await;
    let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{ws_port}/ws"))
        .await
        .expect("WS connect");

    socket
        .send(Message::Text(
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "eth_subscribe",
                "params": ["newHeads"]
            })
            .to_string()
            .into(),
        ))
        .await
        .expect("subscribe sent");
    let ack = next_json(&mut socket).await;
    assert_eq!(
        ack["result"], "0x1",
        "first subscription id is deterministic"
    );

    chain.event_bus().publish(NodeEvent::BlockApplied {
        height: 12,
        hash: "ab".repeat(32),
    });
    let notification = next_json(&mut socket).await;
    assert_eq!(notification["method"], "eth_subscription");
    assert_eq!(notification["params"]["subscription"], "0x1");
    assert_eq!(notification["params"]["result"]["number"], "0xc");
    assert_eq!(
        notification["params"]["result"]["hash"],
        format!("0x{}", "ab".repeat(32))
    );

    socket
        .send(Message::Text(
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "eth_unsubscribe",
                "params": ["0x1"]
            })
            .to_string()
            .into(),
        ))
        .await
        .expect("unsubscribe sent");
    let goodbye = next_json(&mut socket).await;
    assert_eq!(goodbye["result"], true);

    let _ = socket.close(None).await;
    shutdown.store(true, Ordering::Relaxed);
    tokio::time::sleep(Duration::from_millis(250)).await;
    task.abort();
}

#[tokio::test]
async fn pending_transactions_subscription_uses_tx_accepted_events() {
    let dir = common::TestDir::new("rpc_subscribe_pending");
    let chain = common::create_test_blockchain(dir.path());
    let (http_port, ws_port) = free_pair();
    let config = RpcServerConfig {
        http_addr: SocketAddr::from(([127, 0, 0, 1], http_port)),
        ws_addr: SocketAddr::from(([127, 0, 0, 1], ws_port)),
        ..Default::default()
    };
    let server = JsonRpcServer::new(config, Arc::new(chain.clone()) as Arc<dyn ChainBackend>);
    let shutdown = Arc::new(AtomicBool::new(false));
    let stop = Arc::clone(&shutdown);
    let task = tokio::spawn(async move { server.serve(stop).await });

    wait_for_ws(ws_port).await;
    let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{ws_port}/ws"))
        .await
        .expect("WS connect");
    socket
        .send(Message::Text(
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "eth_subscribe",
                "params": ["pendingTransactions"]
            })
            .to_string()
            .into(),
        ))
        .await
        .expect("subscribe sent");
    assert_eq!(next_json(&mut socket).await["result"], "0x1");

    let id = "cd".repeat(32);
    chain
        .event_bus()
        .publish(NodeEvent::TxAccepted { txid: id.clone() });
    let notification = next_json(&mut socket).await;
    assert_eq!(notification["params"]["result"], format!("0x{id}"));

    let _ = socket.close(None).await;
    shutdown.store(true, Ordering::Relaxed);
    tokio::time::sleep(Duration::from_millis(250)).await;
    task.abort();
}

#[tokio::test]
async fn tail_activation_subscription_receives_height_only_notification() {
    let dir = common::TestDir::new("rpc_subscribe_tail");
    let chain = common::create_test_blockchain(dir.path());
    let (http_port, ws_port) = free_pair();
    let config = RpcServerConfig {
        http_addr: SocketAddr::from(([127, 0, 0, 1], http_port)),
        ws_addr: SocketAddr::from(([127, 0, 0, 1], ws_port)),
        ..Default::default()
    };
    let server = JsonRpcServer::new(config, Arc::new(chain.clone()) as Arc<dyn ChainBackend>);
    let shutdown = Arc::new(AtomicBool::new(false));
    let stop = Arc::clone(&shutdown);
    let task = tokio::spawn(async move { server.serve(stop).await });

    wait_for_ws(ws_port).await;
    let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{ws_port}/ws"))
        .await
        .expect("WS connect");
    socket
        .send(Message::Text(
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "eth_subscribe",
                "params": ["tailEmissionActivations"]
            })
            .to_string()
            .into(),
        ))
        .await
        .expect("subscribe sent");
    assert_eq!(next_json(&mut socket).await["result"], "0x1");

    chain.event_bus().publish(NodeEvent::TailEmissionActivated {
        activation_height: 2020,
    });
    let notification = next_json(&mut socket).await;
    assert_eq!(notification["method"], "eth_subscription");
    assert_eq!(notification["params"]["subscription"], "0x1");
    assert_eq!(
        notification["params"]["result"]["activationHeight"],
        "0x7e4"
    );
    assert!(notification["params"]["result"].get("scipId").is_none());

    let _ = socket.close(None).await;
    shutdown.store(true, Ordering::Relaxed);
    tokio::time::sleep(Duration::from_millis(250)).await;
    task.abort();
}
