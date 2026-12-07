mod common;

use common::*;
use std::net::SocketAddr;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use strangecoin::config::{Config, StorageConfig, SyncConfig};
use strangecoin::consensus::CHAIN_ID_REGTEST;
use strangecoin::storage::{build_snapshot_bytes, import_snapshot_bytes, Cf};
use strangecoin::BlockchainFacade;
use strangecoin_core::{decode_account, encode_account};
use strangecoin_net::protocol::hello::Capability;
use strangecoin_net::snapshot::client::fetch_snapshot;
use strangecoin_net::snapshot::SnapshotSource;
use strangecoin_net::sync_engine::EventSink;
use strangecoin_net::{
    run_connection, BucketSpec, ConnectionContext, GossipState, NodeId, NodeKeypair, PeerManager,
    PeerManagerConfig, RateLimiter, ReconciliationState,
};
use strangecoin_storage::RocksDbEngine;
use tokio::net::TcpListener;

struct WireSource {
    bytes: Option<Vec<u8>>,
    network_id: u32,
}

impl SnapshotSource for WireSource {
    fn snapshot_bytes(&self, network_id: u32) -> Option<Vec<u8>> {
        if network_id != self.network_id {
            return None;
        }
        self.bytes.clone()
    }
}

struct Sink;

impl EventSink for Sink {
    fn block_applied(&self, _height: u64, _hash: String) {}
    fn block_reorged(&self, _old_tip: String, _new_tip: String) {}
    fn tx_accepted(&self, _txid: String) {}
    fn tx_rejected(&self, _txid: String, _reason: String) {}
    fn state_persisted(&self, _height: u64) {}
}

fn mined_chain(tag: &str, target_len: usize) -> (BlockchainFacade, TestDir) {
    let dir = TestDir::new(tag);
    let bc = create_test_blockchain(dir.path());
    let (wallet, wallet_sk) = generate_keypair();
    bc.grant_initial_balance_to_first_wallet(&wallet)
        .expect("grant must be enabled in tests");
    let (alice, _) = generate_keypair();
    while bc.chain_len() < target_len {
        create_and_mine_tx(&bc, &wallet, &alice, 7, &wallet_sk);
    }
    (bc, dir)
}

fn mined_chain_many_accounts(tag: &str, target_len: usize) -> (BlockchainFacade, TestDir) {
    let dir = TestDir::new(tag);
    let bc = create_test_blockchain(dir.path());
    let (wallet, wallet_sk) = generate_keypair();
    bc.grant_initial_balance_to_first_wallet(&wallet)
        .expect("grant must be enabled in tests");
    while bc.chain_len() < target_len {
        let (recipient, _) = generate_keypair();
        create_and_mine_tx(&bc, &wallet, &recipient, 7, &wallet_sk);
    }
    (bc, dir)
}

async fn spawn_server(
    facade: Arc<BlockchainFacade>,
    bytes: Option<Vec<u8>>,
    capabilities: u32,
    network_id: u32,
) -> (SocketAddr, Arc<PeerManager>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local addr");
    let identity = NodeKeypair::from_seed([0xA1; 32]);
    let peer_manager = Arc::new(PeerManager::new(
        PeerManagerConfig {
            network_id,
            local_capabilities: capabilities,
            network_json_path: None,
            ..PeerManagerConfig::default()
        },
        identity,
    ));
    let server_pm = Arc::clone(&peer_manager);
    tokio::spawn(async move {
        let (stream, peer_addr) = listener.accept().await.expect("accept");
        let conn = server_pm
            .accept_inbound(stream, peer_addr)
            .await
            .expect("noise accept");
        let view: Arc<dyn strangecoin_net::BlockchainView> = facade.clone();
        let (sync_tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let ctx = ConnectionContext {
            peer_manager: Arc::clone(&server_pm),
            blockchain: view.clone(),
            inbox: strangecoin_net::sync_engine::spawn(
                view,
                Arc::new(Sink),
                sync_tx,
                Arc::new(AtomicBool::new(false)),
                Arc::new(RateLimiter::default()),
            ),
            gossip: Arc::new(Mutex::new(GossipState::new())),
            rate_limiter: Arc::new(RateLimiter::default()),
            reconciliation: Arc::new(Mutex::new(ReconciliationState::with_defaults())),
            shutdown: Arc::new(AtomicBool::new(false)),
            acp: None,
            snapshot_source: Some(Arc::new(WireSource { bytes, network_id })),
            witness_source: None,
        };
        run_connection(conn, ctx).await;
    });
    (addr, peer_manager)
}

fn client_peer_manager() -> Arc<PeerManager> {
    Arc::new(PeerManager::new(
        PeerManagerConfig {
            network_id: CHAIN_ID_REGTEST,
            local_capabilities: Capability::Noise.bit() | Capability::Snapshot.bit(),
            network_json_path: None,
            ..PeerManagerConfig::default()
        },
        NodeKeypair::from_seed([0xB2; 32]),
    ))
}

fn recompute_trailer(bytes: &mut [u8]) {
    let n = bytes.len();
    let (rest, _) = bytes.split_at_mut(n - 32);
    let checksum = blake3::hash(rest);
    bytes[n - 32..].copy_from_slice(checksum.as_bytes());
}

async fn download(
    addr: SocketAddr,
    limiter: Arc<RateLimiter>,
    peer_manager: Arc<PeerManager>,
    reference_tip: u64,
) -> Result<strangecoin_net::snapshot::client::FetchedSnapshot, strangecoin_net::NetError> {
    fetch_snapshot(
        addr,
        CHAIN_ID_REGTEST,
        &NodeKeypair::from_seed([0xC3; 32]),
        0,
        reference_tip,
        1000,
        &limiter,
        &peer_manager,
        NodeId::from_public_bytes([0; 32]),
        &Arc::new(AtomicBool::new(false)),
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn new_node_syncs_snapshot_over_wire_without_full_replay() {
    let (facade_a, _dir_a) = mined_chain("wire_snap_a", 120);
    let height = facade_a.chain_len().saturating_sub(1) as u64;
    let tip_a = facade_a
        .chain_snapshot()
        .last()
        .expect("tip A")
        .hash
        .clone();
    let (_, bytes) = build_snapshot_bytes(facade_a.storage_engine().as_ref(), CHAIN_ID_REGTEST)
        .expect("build snapshot");
    let (addr, _pm) = spawn_server(
        Arc::new(facade_a),
        Some(bytes),
        Capability::Noise.bit() | Capability::Snapshot.bit(),
        CHAIN_ID_REGTEST,
    )
    .await;

    let fetched = download(
        addr,
        Arc::new(RateLimiter::default()),
        client_peer_manager(),
        height,
    )
    .await
    .expect("wire fetch");
    assert_eq!(fetched.header.height, height);

    let dir_b = TestDir::new("wire_snap_b");
    let engine = RocksDbEngine::open(dir_b.path()).expect("open fresh engine");
    let imported =
        import_snapshot_bytes(&engine, &fetched.bytes, CHAIN_ID_REGTEST).expect("wire import");
    drop(engine);
    assert_eq!(imported.height, height);

    let facade_b = create_test_blockchain(dir_b.path());
    let tip_b = facade_b.chain_snapshot().last().expect("tip").hash.clone();
    assert_eq!(tip_b, tip_a);
    assert!(
        facade_b.chain_len() <= 11 && facade_b.chain_len() >= 1,
        "snapshot bootstrap must not replay the full chain"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn forged_chunk_is_rejected_by_storage_commitment_verify() {
    let (facade_a, _dir_a) = mined_chain("wire_forged", 30);
    let (_, mut bytes) = build_snapshot_bytes(facade_a.storage_engine().as_ref(), CHAIN_ID_REGTEST)
        .expect("build snapshot");
    let needle = facade_a
        .storage_engine()
        .iterate_prefix(Cf::State, b"")
        .expect("iterate state")
        .into_iter()
        .find_map(|(_, value)| {
            decode_account(&value)
                .ok()
                .map(|account| encode_account(&account))
        })
        .expect("an account to mutate");
    let start = 117;
    let end = bytes.len() - 32;
    let idx = bytes[start..end]
        .windows(needle.len())
        .position(|w| w == needle)
        .expect("binary account in body");
    bytes[start + idx + 9] ^= 1;
    recompute_trailer(&mut bytes);
    let (addr, _pm) = spawn_server(
        Arc::new(facade_a),
        Some(bytes),
        Capability::Noise.bit() | Capability::Snapshot.bit(),
        CHAIN_ID_REGTEST,
    )
    .await;
    let fetched = download(
        addr,
        Arc::new(RateLimiter::default()),
        client_peer_manager(),
        30,
    )
    .await
    .expect("fetch (commitment-first sanity passes)");
    let dir = TestDir::new("wire_forged_b");
    let engine = RocksDbEngine::open(dir.path()).expect("open engine");
    let err = import_snapshot_bytes(&engine, &fetched.bytes, CHAIN_ID_REGTEST)
        .expect_err("forged snapshot must fail full verify");
    assert!(err.to_string().contains("state root"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_network_id_is_rejected_before_body_download() {
    let (facade_a, _dir_a) = mined_chain("wire_netid", 20);
    let (_, mut bytes) = build_snapshot_bytes(facade_a.storage_engine().as_ref(), CHAIN_ID_REGTEST)
        .expect("build snapshot");
    bytes[9..13].copy_from_slice(&1u32.to_be_bytes());
    recompute_trailer(&mut bytes);
    let (addr, _pm) = spawn_server(
        Arc::new(facade_a),
        Some(bytes),
        Capability::Noise.bit() | Capability::Snapshot.bit(),
        CHAIN_ID_REGTEST,
    )
    .await;
    let err = download(
        addr,
        Arc::new(RateLimiter::default()),
        client_peer_manager(),
        20,
    )
    .await
    .expect_err("network mismatch must be rejected");
    assert!(err.to_string().contains("network id"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn stale_snapshot_is_rejected() {
    let (facade_a, _dir_a) = mined_chain("wire_stale", 20);
    let (_, bytes) = build_snapshot_bytes(facade_a.storage_engine().as_ref(), CHAIN_ID_REGTEST)
        .expect("build snapshot");
    let (addr, _pm) = spawn_server(
        Arc::new(facade_a),
        Some(bytes),
        Capability::Noise.bit() | Capability::Snapshot.bit(),
        CHAIN_ID_REGTEST,
    )
    .await;
    let err = download(
        addr,
        Arc::new(RateLimiter::default()),
        client_peer_manager(),
        5000,
    )
    .await
    .expect_err("stale snapshot must be rejected");
    assert!(err.to_string().contains("stale"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn peer_without_snapshot_capability_is_gated_out() {
    let (facade_a, _dir_a) = mined_chain("wire_cap", 20);
    let (_, bytes) = build_snapshot_bytes(facade_a.storage_engine().as_ref(), CHAIN_ID_REGTEST)
        .expect("build snapshot");
    let (addr, _pm) = spawn_server(
        Arc::new(facade_a),
        Some(bytes),
        Capability::Noise.bit(),
        CHAIN_ID_REGTEST,
    )
    .await;
    let err = download(
        addr,
        Arc::new(RateLimiter::default()),
        client_peer_manager(),
        20,
    )
    .await
    .expect_err("capability gate must block the request");
    assert!(err.to_string().contains("SNAPSHOT"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn chunk_rate_limit_is_enforced() {
    let (facade_a, _dir_a) = mined_chain_many_accounts("wire_rate", 400);
    let (_, bytes) = build_snapshot_bytes(facade_a.storage_engine().as_ref(), CHAIN_ID_REGTEST)
        .expect("build snapshot");
    assert!(
        bytes.len() > 32 * 1024,
        "snapshot must span several chunks, got {} bytes",
        bytes.len()
    );
    let (addr, _pm) = spawn_server(
        Arc::new(facade_a),
        Some(bytes),
        Capability::Noise.bit() | Capability::Snapshot.bit(),
        CHAIN_ID_REGTEST,
    )
    .await;
    let tight = Arc::new(RateLimiter::new(strangecoin_net::RateLimitConfig {
        snapshot_chunk: BucketSpec::new(1, 0),
        ..strangecoin_net::RateLimitConfig::default()
    }));
    let err = download(addr, tight, client_peer_manager(), 400)
        .await
        .expect_err("chunk bucket must exhaust");
    assert!(err.to_string().contains("rate limit"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn withholding_degrades_to_full_replay() {
    let (facade_a, _dir_a) = mined_chain("wire_withhold", 20);
    let (addr, _pm) = spawn_server(
        Arc::new(facade_a),
        None,
        Capability::Noise.bit(),
        CHAIN_ID_REGTEST,
    )
    .await;
    let dir = TestDir::new("wire_withhold_b");
    let config = Config {
        sync: SyncConfig {
            enabled: true,
            snapshot_peers: vec![addr],
            max_age_blocks: 1000,
            ..SyncConfig::default()
        },
        storage: StorageConfig {
            path: dir.path().to_path_buf(),
            ..StorageConfig::default()
        },
        ..Config::default()
    };
    let limiter = Arc::new(RateLimiter::default());
    let peer_manager = client_peer_manager();
    let imported = strangecoin::snapshot_wire::try_bootstrap(
        &config,
        &peer_manager,
        &limiter,
        &NodeKeypair::from_seed([0xC3; 32]),
        &Arc::new(AtomicBool::new(false)),
    )
    .await;
    assert!(!imported, "no snapshot-capable peer → honest fallback");
}
