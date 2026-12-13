//! WebSocket `eth_subscribe`/`eth_unsubscribe` (S4-core-P01).
//!
//! Event source is the node EventBus ([`crate::backend::ChainBackend::
//! subscribe_events`]), never polling. Notifications are derived only from
//! chain data (heights, hashes, logs) and subscription ids are a per-connection
//! counter — deterministic, no RNG, no wall clock.

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, State};
use axum::response::{IntoResponse, Response};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use tokio::sync::mpsc;
use tracing::warn;

use crate::backend::ChainEvent;
use crate::error::RpcError;
use crate::eth::{data, quantity};
use crate::server::{rpc_error, RpcState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubscriptionKind {
    NewHeads,
    Logs,
    PendingTransactions,
    ScipActivations,
    /// S5-core-P02 (ADR-0038): SCIP-4 tail-emission activation notifications.
    TailEmissionActivations,
}

impl SubscriptionKind {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "newHeads" => Some(SubscriptionKind::NewHeads),
            "logs" => Some(SubscriptionKind::Logs),
            "pendingTransactions" => Some(SubscriptionKind::PendingTransactions),
            "scipActivations" => Some(SubscriptionKind::ScipActivations),
            "tailEmissionActivations" => Some(SubscriptionKind::TailEmissionActivations),
            _ => None,
        }
    }
}

/// Handle an HTTP upgrade to a subscription socket.
pub async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<RpcState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Response {
    let permit = match state.connections.clone().try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => return axum::http::StatusCode::TOO_MANY_REQUESTS.into_response(),
    };
    ws.on_upgrade(move |socket| handle_socket(socket, state, peer.ip().to_string(), permit))
}

async fn handle_socket(
    mut socket: WebSocket,
    state: RpcState,
    peer_ip: String,
    _permit: tokio::sync::OwnedSemaphorePermit,
) {
    let (out_tx, mut out_rx) = mpsc::channel::<String>(64);
    let mut events = state.backend.subscribe_events();
    let mut subscriptions: HashMap<String, SubscriptionKind> = HashMap::new();
    let mut next_id = 0u64;

    loop {
        tokio::select! {
            incoming = socket.recv() => {
                let Some(message) = incoming else { break };
                match message {
                    Ok(Message::Text(text)) => {
                        let response = handle_request(&state, &peer_ip, &text, &mut subscriptions, &mut next_id);
                        if out_tx.try_send(response).is_err() {
                            break;
                        }
                    }
                    Ok(Message::Ping(payload)) => {
                        if socket.send(Message::Pong(payload)).await.is_err() { break; }
                    }
                    Ok(Message::Close(_)) => break,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            Some(event) = events.recv() => {
                for (id, kind) in &subscriptions {
                    if let Some(result) = notification(kind, &event) {
                        let message = json!({
                            "jsonrpc": "2.0",
                            "method": "eth_subscription",
                            "params": { "subscription": id, "result": result },
                        }).to_string();
                        // Bounded outbound queue: a slow consumer drops
                        // notifications instead of blocking consensus (#23,
                        // fold-deltas pattern). No fabricated data is sent.
                        if out_tx.try_send(message).is_err() {
                            warn!(target: "rpc", "WS subscription queue full — dropping notification");
                        }
                    }
                }
            }
            Some(text) = out_rx.recv() => {
                if socket.send(Message::Text(text.into())).await.is_err() { break; }
            }
            else => break,
        }
    }
}

fn handle_request(
    state: &RpcState,
    peer_ip: &str,
    text: &str,
    subscriptions: &mut HashMap<String, SubscriptionKind>,
    next_id: &mut u64,
) -> String {
    let value: Value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(err) => {
            return rpc_error(
                Value::Null,
                RpcError::InvalidParams(format!("malformed JSON: {err}")),
            )
            .to_string()
        }
    };
    let Some(object) = value.as_object() else {
        return rpc_error(
            Value::Null,
            RpcError::InvalidParams("request must be an object".into()),
        )
        .to_string();
    };
    let id = object.get("id").cloned().unwrap_or(Value::Null);
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return rpc_error(
            id,
            RpcError::InvalidParams("jsonrpc must be \"2.0\"".into()),
        )
        .to_string();
    }
    let method = object.get("method").and_then(Value::as_str).unwrap_or("");
    let params = object
        .get("params")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    if !state.consume_ws(peer_ip) {
        return rpc_error(id, RpcError::RateLimited).to_string();
    }

    match method {
        "eth_subscribe" => {
            let Some(name) = params.first().and_then(Value::as_str) else {
                return rpc_error(
                    id,
                    RpcError::InvalidParams("missing subscription type".into()),
                )
                .to_string();
            };
            let Some(kind) = SubscriptionKind::parse(name) else {
                return rpc_error(
                    id,
                    RpcError::InvalidParams(format!("unknown subscription `{name}`")),
                )
                .to_string();
            };
            *next_id = next_id.saturating_add(1);
            let subscription_id = quantity(*next_id);
            subscriptions.insert(subscription_id.clone(), kind);
            json!({ "jsonrpc": "2.0", "id": id, "result": subscription_id }).to_string()
        }
        "eth_unsubscribe" => {
            let Some(subscription_id) = params.first().and_then(Value::as_str) else {
                return rpc_error(
                    id,
                    RpcError::InvalidParams("missing subscription id".into()),
                )
                .to_string();
            };
            let existed = subscriptions.remove(subscription_id).is_some();
            json!({ "jsonrpc": "2.0", "id": id, "result": existed }).to_string()
        }
        other => rpc_error(id, RpcError::MethodNotFound(other.to_string())).to_string(),
    }
}

/// Translate a chain event into the result payload of a subscription.
fn notification(kind: &SubscriptionKind, event: &ChainEvent) -> Option<Value> {
    match (kind, event) {
        (SubscriptionKind::NewHeads, ChainEvent::NewHead { height, hash }) => Some(json!({
            "number": quantity(*height),
            "hash": format!("0x{hash}"),
        })),
        (SubscriptionKind::Logs, ChainEvent::Logs { height, txid, logs }) => Some(Value::Array(
            logs.iter()
                .enumerate()
                .map(|(index, log)| {
                    json!({
                        "address": log.address,
                        "topics": log.topics.iter().map(|topic| data(topic)).collect::<Vec<_>>(),
                        "data": data(&log.data),
                        "blockNumber": quantity(*height),
                        "transactionHash": data(txid),
                        "logIndex": quantity(index as u64),
                        "removed": false,
                    })
                })
                .collect(),
        )),
        (SubscriptionKind::PendingTransactions, ChainEvent::PendingTransaction { txid }) => {
            Some(Value::String(data(txid)))
        }
        (
            SubscriptionKind::ScipActivations,
            ChainEvent::ScipActivated {
                scip_id,
                activation_height,
            },
        ) => Some(json!({
            "scipId": *scip_id,
            "activationHeight": quantity(*activation_height),
        })),
        (
            SubscriptionKind::TailEmissionActivations,
            ChainEvent::TailEmissionActivated { activation_height },
        ) => Some(json!({
            "activationHeight": quantity(*activation_height),
        })),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strangecoin_core::vm::Log;

    #[test]
    fn subscription_ids_are_sequential_and_unsubscribe_is_exact() {
        let state = RpcState::new(
            Default::default(),
            std::sync::Arc::new(crate::backend::MockChainBackend::default()),
        );
        let mut subs = HashMap::new();
        let mut id = 0;
        let first = handle_request(
            &state,
            "127.0.0.1",
            r#"{"jsonrpc":"2.0","id":1,"method":"eth_subscribe","params":["newHeads"]}"#,
            &mut subs,
            &mut id,
        );
        assert_eq!(first, r#"{"id":1,"jsonrpc":"2.0","result":"0x1"}"#);
        let second = handle_request(
            &state,
            "127.0.0.1",
            r#"{"jsonrpc":"2.0","id":2,"method":"eth_subscribe","params":["logs"]}"#,
            &mut subs,
            &mut id,
        );
        assert!(second.contains("\"0x2\""));
        let removed = handle_request(
            &state,
            "127.0.0.1",
            r#"{"jsonrpc":"2.0","id":3,"method":"eth_unsubscribe","params":["0x1"]}"#,
            &mut subs,
            &mut id,
        );
        assert_eq!(removed, r#"{"id":3,"jsonrpc":"2.0","result":true}"#);
        assert!(!subs.contains_key("0x1"));
    }

    #[test]
    fn notifications_only_match_their_kind() {
        let event = ChainEvent::NewHead {
            height: 7,
            hash: "abc".into(),
        };
        assert!(notification(&SubscriptionKind::NewHeads, &event).is_some());
        assert!(notification(&SubscriptionKind::Logs, &event).is_none());
        let log_event = ChainEvent::Logs {
            height: 7,
            txid: [1u8; 32],
            logs: vec![Log {
                address: "sc1test".into(),
                topics: Vec::new(),
                data: vec![1, 2, 3],
            }],
        };
        assert!(notification(&SubscriptionKind::Logs, &log_event).is_some());
        assert!(notification(&SubscriptionKind::NewHeads, &log_event).is_none());
    }

    #[test]
    fn tail_activation_notifications_are_kind_specific_and_height_only() {
        let event = ChainEvent::TailEmissionActivated {
            activation_height: 2020,
        };
        let payload = notification(&SubscriptionKind::TailEmissionActivations, &event)
            .expect("tail subscription must receive its event");
        assert_eq!(payload["activationHeight"], quantity(2020));
        assert!(payload.get("scipId").is_none());
        assert!(notification(&SubscriptionKind::ScipActivations, &event).is_none());
        assert_eq!(
            SubscriptionKind::parse("tailEmissionActivations"),
            Some(SubscriptionKind::TailEmissionActivations)
        );
    }
}
