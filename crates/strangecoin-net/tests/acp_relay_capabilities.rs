//! BF-S5-012 (ADR-0034 Amendment A): relay-forward vs relay-recipient
//! capabilities over real Noise P2P sessions.
//!
//! A node with `[acp] relay_enabled = false` advertises only
//! `Capability::AcpRelayRecipient` and must receive final-hop relay frames
//! without being able to forward; only `Capability::AcpRelay` peers forward.

#![cfg(feature = "acp")]

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use strangecoin_core::types::{AccountState, Block, BlockHeader, ChainSnapshot, Transaction};
use strangecoin_net::protocol::hello::{Capability, STAGE2_CAPABILITIES};
use strangecoin_net::sync_engine::{self, EventSink};
use strangecoin_net::{
    encode_relay, run_connection, AcpActivity, AcpActivitySink, AcpEnvelope, AcpHandler,
    AcpHandlerConfig, AcpKind, AcpMessage, AcpNegotiate, AgentId, BlockchainView,
    ConnectionContext, GossipState, MemoryNonceStore, NoopEscrowVault, PeerManager,
    PeerManagerConfig, RateLimiter, ReconciliationState,
};

const CHAIN_ID: u32 = 3;

#[derive(Default)]
struct TestView;

impl BlockchainView for TestView {
    fn tip_hash(&self) -> String {
        String::new()
    }
    fn chain_len(&self) -> usize {
        0
    }
    fn adopt_candidate(
        &self,
        _candidate_chain: Vec<Block>,
        _candidate_balances: Option<HashMap<String, AccountState>>,
        _candidate_mempool_txs: Vec<Transaction>,
        _candidate_difficulty: u32,
    ) -> Result<bool, String> {
        Ok(false)
    }
    fn apply_tx(&self, _transaction: Transaction) -> Result<(), String> {
        Ok(())
    }
    fn add_block(&self, _block: Block) -> Result<(), String> {
        Ok(())
    }
    fn chain_contains_tx(&self, _tx: &Transaction) -> bool {
        false
    }
    fn mempool_contains(&self, _txid: &[u8; 32]) -> bool {
        false
    }
    fn mempool_tx(&self, _txid: &[u8; 32]) -> Option<Transaction> {
        None
    }
    fn mempool_txs(&self) -> Vec<Transaction> {
        Vec::new()
    }
    fn block_by_hash(&self, _block_hash: &str) -> Option<Block> {
        None
    }
    fn save_state(&self) {}
    fn chain_contains_block(&self, _block_hash: &str) -> bool {
        false
    }
    fn snapshot_wire(&self) -> ChainSnapshot {
        ChainSnapshot {
            chain: Vec::new(),
            balances: HashMap::new(),
            difficulty: 0,
            mempool_txs: Vec::new(),
            total_work: strangecoin_core::consensus::U256::default(),
        }
    }
    fn headers_from_height(&self, _from_height: u64, _max: usize) -> Vec<BlockHeader> {
        Vec::new()
    }
    fn blocks_by_hashes(&self, _hashes: &[[u8; 32]], _max: usize) -> Vec<Block> {
        Vec::new()
    }
}

struct NoopEventSink;

impl EventSink for NoopEventSink {
    fn block_applied(&self, _height: u64, _hash: String) {}
    fn block_reorged(&self, _old_tip: String, _new_tip: String) {}
    fn tx_accepted(&self, _txid: String) {}
    fn tx_rejected(&self, _txid: String, _reason: String) {}
    fn state_persisted(&self, _height: u64) {}
}

#[derive(Clone, Default)]
struct CaptureActivity(Arc<Mutex<Vec<AcpActivity>>>);

impl CaptureActivity {
    fn has_negotiate(&self, nonce: u64) -> bool {
        self.0
            .lock()
            .unwrap()
            .iter()
            .any(|a| a.kind == AcpKind::Negotiate && a.nonce == nonce)
    }

    fn len(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

impl AcpActivitySink for CaptureActivity {
    fn on_accepted(&self, activity: &AcpActivity) {
        self.0.lock().unwrap().push(activity.clone());
    }
}

struct Node {
    pm: Arc<PeerManager>,
    view: Arc<dyn BlockchainView>,
    rate_limiter: Arc<RateLimiter>,
    shutdown: Arc<AtomicBool>,
    inbox_shutdown: Arc<AtomicBool>,
    activity: CaptureActivity,
    handler: Arc<AcpHandler>,
}

impl Node {
    fn new(seed: u8, local_capabilities: u32) -> Self {
        let identity = strangecoin_net::NodeKeypair::from_seed([seed; 32]);
        let pm = Arc::new(PeerManager::new(
            PeerManagerConfig {
                local_capabilities,
                ..PeerManagerConfig::default()
            },
            identity,
        ));
        let view: Arc<dyn BlockchainView> = Arc::new(TestView);
        let activity = CaptureActivity::default();
        let handler = Arc::new(
            AcpHandler::new(
                Arc::clone(&view),
                Arc::new(MemoryNonceStore::new()),
                Arc::new(NoopEscrowVault),
                Arc::clone(&pm),
                AcpHandlerConfig {
                    network_id: CHAIN_ID,
                    escrow_contract: None,
                },
            )
            .with_activity_sink(Arc::new(activity.clone())),
        );
        let rate_limiter = Arc::new(RateLimiter::default());
        let shutdown = Arc::new(AtomicBool::new(false));
        let inbox_shutdown = Arc::new(AtomicBool::new(false));
        Self {
            pm,
            view,
            rate_limiter,
            shutdown,
            inbox_shutdown,
            activity,
            handler,
        }
    }

    /// Fresh per-connection loop context; `AcpHandler` and `PeerManager` are
    /// shared across all sessions of one node (dedup + activity sink).
    fn context(&self) -> ConnectionContext {
        let (sync_tx, _sync_rx) = tokio::sync::mpsc::unbounded_channel();
        ConnectionContext {
            peer_manager: Arc::clone(&self.pm),
            blockchain: Arc::clone(&self.view),
            inbox: sync_engine::spawn(
                Arc::clone(&self.view),
                Arc::new(NoopEventSink),
                sync_tx,
                Arc::clone(&self.inbox_shutdown),
                Arc::clone(&self.rate_limiter),
            ),
            gossip: Arc::new(Mutex::new(GossipState::new())),
            rate_limiter: Arc::clone(&self.rate_limiter),
            reconciliation: Arc::new(Mutex::new(ReconciliationState::with_defaults())),
            shutdown: Arc::clone(&self.shutdown),
            acp: Some(Arc::clone(&self.handler)),
            #[cfg(feature = "snapshot")]
            snapshot_source: None,
            #[cfg(feature = "witness")]
            witness_source: None,
        }
    }

    fn stop(&self) {
        self.shutdown.store(true, Ordering::Relaxed);
        self.inbox_shutdown.store(true, Ordering::Relaxed);
    }
}

/// Connect `client` (initiator) to `server` (listener) and drive both
/// connection loops — the same production path as `dispatch_frame`.
async fn connect(client: &Node, server: &Node) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    let server_pm = Arc::clone(&server.pm);
    let server_ctx = server.context();
    tokio::spawn(async move {
        let (stream, peer_addr) = listener.accept().await.expect("accept");
        let conn = server_pm
            .accept_inbound(stream, peer_addr)
            .await
            .expect("accept_inbound");
        run_connection(conn, server_ctx).await;
    });

    client
        .pm
        .connect_to_peer(addr, None)
        .await
        .expect("connect_to_peer");
    let server_id = client
        .pm
        .connected_peers()
        .first()
        .copied()
        .expect("client sees server");
    let conn = client.pm.connection(&server_id).expect("connection");
    let client_ctx = client.context();
    tokio::spawn(run_connection(conn, client_ctx));
}

fn signed_negotiate(nonce: u64) -> Vec<u8> {
    let sk = secp256k1::SecretKey::from_slice(&[0xA1; 32]).expect("fixed seed");
    let pk = secp256k1::PublicKey::from_secret_key(&secp256k1::Secp256k1::new(), &sk);
    let sender = AgentId(pk.serialize());
    let peer = AgentId([0xB2; 33]);
    AcpEnvelope::sign(
        AcpMessage::Negotiate(AcpNegotiate {
            agent_id_a: sender,
            agent_id_b: peer,
            agent_nonce: nonce,
            task_spec: json!({"description": "BF-S5-012 recipient semantics"}),
            quote: None,
        }),
        sender,
        &sk,
    )
    .expect("fixed seed signs")
    .encode_wire()
}

async fn wait_until(mut cond: impl FnMut() -> bool) -> bool {
    for _ in 0..100 {
        if cond() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

const FORWARDER_CAPS: u32 =
    STAGE2_CAPABILITIES | Capability::AcpRelay.bit() | Capability::AcpRelayRecipient.bit();
const RECIPIENT_CAPS: u32 = STAGE2_CAPABILITIES | Capability::AcpRelayRecipient.bit();
const PLAIN_CAPS: u32 = STAGE2_CAPABILITIES;

#[tokio::test]
async fn final_hop_is_delivered_to_recipient_without_relay_enabled() {
    let origin = Node::new(0x01, RECIPIENT_CAPS);
    let relay = Node::new(0x02, FORWARDER_CAPS);
    let recipient = Node::new(0x03, RECIPIENT_CAPS);
    assert_eq!(
        recipient.pm.local_capabilities() & Capability::AcpRelay.bit(),
        0
    );

    connect(&origin, &relay).await;
    connect(&recipient, &relay).await;

    let payload = encode_relay(&signed_negotiate(11), &[], 1).expect("relay frame fits");
    let relay_id = origin.pm.connected_peers()[0];
    origin.pm.send_to_peer(&relay_id, &payload).expect("send");

    assert!(
        wait_until(|| recipient.activity.has_negotiate(11)).await,
        "recipient without AcpRelay must receive the final-hop frame"
    );
    assert_eq!(recipient.activity.len(), 1);

    origin.stop();
    relay.stop();
    recipient.stop();
}

#[tokio::test]
async fn recipient_only_node_does_not_forward_and_plain_peer_is_skipped() {
    let origin = Node::new(0x11, RECIPIENT_CAPS);
    let recipient = Node::new(0x12, RECIPIENT_CAPS);
    let downstream = Node::new(0x13, FORWARDER_CAPS);
    let plain = Node::new(0x14, PLAIN_CAPS);

    // Non-final frame arriving directly at a recipient-only node is dropped.
    connect(&origin, &recipient).await;
    connect(&downstream, &recipient).await;
    let non_final = encode_relay(&signed_negotiate(21), &[], 1).expect("relay frame fits");
    let recipient_id = origin.pm.connected_peers()[0];
    origin
        .pm
        .send_to_peer(&recipient_id, &non_final)
        .expect("send");
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(
        recipient.activity.len(),
        0,
        "hop_limit > 0 must not be handled"
    );
    assert_eq!(
        downstream.activity.len(),
        0,
        "recipient-only must not forward"
    );

    // A forwarder delivers the final hop to the recipient-only peer, not to
    // a connected peer that negotiated neither capability bit.
    connect(&plain, &downstream).await;
    let sender = Node::new(0x15, RECIPIENT_CAPS);
    connect(&sender, &downstream).await;
    let final_hop = encode_relay(&signed_negotiate(22), &[], 1).expect("relay frame fits");
    let downstream_id = sender.pm.connected_peers()[0];
    sender
        .pm
        .send_to_peer(&downstream_id, &final_hop)
        .expect("send");

    assert!(
        wait_until(|| recipient.activity.has_negotiate(22)).await,
        "forwarder must select recipient-only peer for the final hop"
    );
    assert_eq!(plain.activity.len(), 0, "unnegotiated peer must be skipped");

    for node in [&origin, &recipient, &downstream, &plain, &sender] {
        node.stop();
    }
}
