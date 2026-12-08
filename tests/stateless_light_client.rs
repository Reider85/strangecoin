//! S3-P11: stateless light-client e2e — node B verifies a block **without
//! holding the full state**: it receives only `(parent_state_root, block,
//! witness bytes)` and runs `verify_block_stateless`.
//!
//! DoD row 2 (`prompt-stage3.md`): «Stateless validation работает (light
//! client верифицирует block без полного state)».
//!
//! S3-P11 deviations (FBP, fixed in the commit): witness-over-SMT — the
//! Verkle replacement is consensus-breaking and SCIP-gated (ADR-0006);
//! no `strangecoin-net` wire integration — carrying witnesses over gossip
//! is Stage 4+ residual, the wire form here is the in-process codec.
//!
//! S4-res-P02 extends this file with the network path: a full node serves the
//! canonical v1 witness over a Noise session (`GET_WITNESS`/`WITNESS`) and the
//! light peer verifies it statelessly without holding any state.

mod common;

use common::*;
use std::net::SocketAddr;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use strangecoin::consensus::CHAIN_ID_REGTEST;
use strangecoin::witness_wire::NodeWitnessSource;
use strangecoin_core::state::witness::{
    deserialize_state_witness, serialize_state_witness, serialize_state_witness_v2,
    verify_block_stateless, witness_format_version,
};
use strangecoin_core::CoreError;
use strangecoin_net::peer::scoring::WitnessViolation;
use strangecoin_net::protocol::hello::Capability;
use strangecoin_net::sync_engine::EventSink;
use strangecoin_net::witness::client::{fetch_witness, fetch_witness_v2};
use strangecoin_net::witness::WitnessSource;
use strangecoin_net::{
    run_connection, ConnectionContext, GossipState, NodeKeypair, PeerManager, PeerManagerConfig,
    RateLimiter, ReconciliationState,
};
use tokio::net::TcpListener;

/// Node A: grant block + two transfer blocks — a chain whose tip state
/// contains accounts that exist only from height ≥ 1.
fn mined_chain(tag: &str) -> (strangecoin::BlockchainFacade, TestDir, String, String) {
    let dir = TestDir::new(tag);
    let bc = create_test_blockchain(dir.path());
    let (wallet, wallet_sk) = generate_keypair();
    bc.grant_initial_balance_to_first_wallet(&wallet)
        .expect("grant must be enabled in tests");
    let (alice, _) = generate_keypair();
    create_and_mine_tx(&bc, &wallet, &alice, 7, &wallet_sk);
    create_and_mine_tx(&bc, &wallet, &alice, 3, &wallet_sk);
    (bc, dir, wallet, alice)
}

/// The last block carrying a real (non-coinbase) transfer, its parent's
/// `state_root` (the pre-state root a light client anchors at) and the
/// block itself.
fn pick_transfer_block(chain: &[strangecoin::Block]) -> (usize, strangecoin::Block, [u8; 32]) {
    let height = chain
        .iter()
        .rposition(|b| b.transactions.iter().any(|tx| !tx.is_coinbase()))
        .expect("chain must contain a transfer block");
    assert!(height > 0, "transfer block must have a parent");
    let block = chain[height].clone();
    let parent_root = chain[height - 1].state_root;
    (height, block, parent_root)
}

/// Positive path: A builds the witness, B (fresh temp dir, genesis-only
/// state — it never held the touched accounts) decodes the wire bytes and
/// verifies the block against the parent root alone.
#[test]
fn light_client_verifies_block_without_full_state() {
    let (a, _dir_a, _wallet, alice) = mined_chain("stateless_light_a");
    let chain = a.chain_snapshot();
    let (height, block, parent_root) = pick_transfer_block(&chain);

    // Control: A holds the touched account, B must not.
    assert!(a.has_account(&alice), "node A holds the touched account");
    let dir_b = TestDir::new("stateless_light_b");
    let b = create_test_blockchain(dir_b.path());
    assert!(
        !b.has_account(&alice),
        "node B must not hold the touched account"
    );

    // A → wire → B: canonical codec round-trip in between.
    let witness = a
        .build_witness_for_block(height as u64)
        .expect("witness must build");
    let wire = serialize_state_witness(&witness);
    let decoded = deserialize_state_witness(&wire).expect("wire decode must succeed");
    assert_eq!(decoded, witness, "wire round-trip must be lossless");

    // Light verification: parent root + block + witness, no state needed.
    verify_block_stateless(&parent_root, &block, CHAIN_ID_REGTEST, &decoded)
        .expect("light client must verify the block");

    // Node-side API on A (the parent lives in A's chain).
    a.verify_incoming_block_with_witness(&block, &decoded)
        .expect("facade stateless verify must succeed");

    // B cannot use the facade path — it lacks the parent block — which is
    // exactly why the light path anchors at a verified parent root.
    assert!(b
        .verify_incoming_block_with_witness(&block, &decoded)
        .is_err());
}

/// Negative: one flipped byte inside a proof hash — the structure still
/// decodes, but the Merkle proof no longer anchors at the parent root.
#[test]
fn corrupted_witness_proof_byte_is_rejected() {
    let (a, _dir_a, _wallet, _alice) = mined_chain("stateless_corrupt");
    let chain = a.chain_snapshot();
    let (height, block, parent_root) = pick_transfer_block(&chain);

    let witness = a
        .build_witness_for_block(height as u64)
        .expect("witness must build");
    let mut wire = serialize_state_witness(&witness);
    // The encoding ends with the last proof hash of the last (sorted)
    // address: flipping it corrupts proof content, not framing.
    let last = wire.len() - 1;
    wire[last] ^= 0xff;
    let decoded = deserialize_state_witness(&wire).expect("structure remains valid");

    let result = verify_block_stateless(&parent_root, &block, CHAIN_ID_REGTEST, &decoded);
    assert!(
        matches!(result, Err(CoreError::WitnessVerificationFailed)),
        "corrupt proof must fail with WitnessVerificationFailed, got {:?}",
        result
    );
    assert!(a
        .verify_incoming_block_with_witness(&block, &decoded)
        .is_err());
}

/// Negative: a witness stripped of a touched address must be rejected
/// before the partial apply could default the account to (0, 0).
#[test]
fn witness_missing_touched_address_is_rejected() {
    let (a, _dir_a, _wallet, alice) = mined_chain("stateless_stripped");
    let chain = a.chain_snapshot();
    let (height, block, parent_root) = pick_transfer_block(&chain);

    let mut witness = a
        .build_witness_for_block(height as u64)
        .expect("witness must build");
    assert!(
        witness.proofs.contains_key(&alice),
        "fixture: alice must be a touched address"
    );
    witness.proofs.remove(&alice);

    let decoded = deserialize_state_witness(&serialize_state_witness(&witness))
        .expect("stripped witness still decodes");
    let result = verify_block_stateless(&parent_root, &block, CHAIN_ID_REGTEST, &decoded);
    assert!(
        matches!(result, Err(CoreError::WitnessVerificationFailed)),
        "missing touched address must fail with WitnessVerificationFailed, got {:?}",
        result
    );
}

/// BF-S3-P03 (variant B, fail-closed): a real WASM deploy block gets a
/// witness (proof building needs only the pre-state), but the light path must
/// reject it with a typed error pointing at a full node — never an `Ok`.
#[cfg(feature = "vm-wasm")]
#[test]
fn contract_deploy_block_is_typed_rejected_by_light_client() {
    use common::vm_helpers::wat;
    use strangecoin::Transaction;

    let dir = TestDir::new("stateless_contract_deploy");
    let bc = create_test_blockchain(dir.path());
    let (alice, alice_sk) = generate_keypair();
    bc.grant_initial_balance_to_first_wallet(&alice)
        .expect("grant must be enabled in tests");

    let init_code = wat(
        &[(0, &[0x11u8; 32]), (32, b"val!")],
        r#"
        (import "sc" "storage_write" (func $w (param i32 i32 i32) (result i32)))
        (func (export "constructor") (param i32 i32) (result i32)
          (drop (call $w (i32.const 0) (i32.const 32) (i32.const 4)))
          (i32.const 0))
        (func (export "main") (result i32) (i32.const 1))"#,
    )
    .into_bytes();

    let mut create = Transaction::create_with(
        &alice,
        init_code,
        vec![],
        vec![],
        100,
        200_000,
        bc.get_nonce(&alice) + 1,
        CHAIN_ID_REGTEST,
    );
    sign_transaction(&mut create, &alice_sk);
    bc.apply_tx(create).expect("deploy accepted");
    mine_current(&bc);

    let chain = bc.chain_snapshot();
    assert!(chain.len() >= 2, "grant + deploy must be chained");
    let height = chain.len() - 1;
    let block = chain[height].clone();
    assert!(
        block
            .transactions
            .iter()
            .any(|tx| matches!(tx, Transaction::Create(_))),
        "fixture: tip must be the deploy block"
    );
    let parent_root = chain[height - 1].state_root;

    let witness = bc
        .build_witness_for_block(height as u64)
        .expect("witness must build for a contract block too");
    let decoded = deserialize_state_witness(&serialize_state_witness(&witness))
        .expect("wire round-trip must be lossless");

    let result = verify_block_stateless(&parent_root, &block, CHAIN_ID_REGTEST, &decoded);
    assert!(
        matches!(result, Err(CoreError::ContractBlockUnsupported)),
        "contract block must be typed-rejected, got {:?}",
        result
    );

    let facade_result = bc.verify_incoming_block_with_witness(&block, &decoded);
    let message = facade_result
        .expect_err("facade must reject the contract block too")
        .to_string();
    assert!(
        message.contains("full-node"),
        "light client must be told to use a full node, got {:?}",
        message
    );

    // The type guard runs before witness inspection: tampering cannot flip
    // the verdict to WitnessVerificationFailed (nor to Ok).
    let mut tampered = decoded;
    tampered.proofs.clear();
    let result = verify_block_stateless(&parent_root, &block, CHAIN_ID_REGTEST, &tampered);
    assert!(
        matches!(result, Err(CoreError::ContractBlockUnsupported)),
        "contract rejection must take precedence, got {:?}",
        result
    );
}

// ------------------------------------------------- S4-res-P02: wire witness

struct WireSink;

impl EventSink for WireSink {
    fn block_applied(&self, _height: u64, _hash: String) {}
    fn block_reorged(&self, _old_tip: String, _new_tip: String) {}
    fn tx_accepted(&self, _txid: String) {}
    fn tx_rejected(&self, _txid: String, _reason: String) {}
    fn state_persisted(&self, _height: u64) {}
}

/// A source that returns a real witness with one proof byte flipped: the
/// framing and canonical v1 codec still decode, but stateless verification
/// must fail (the fail-closed path on the receiving peer).
struct ForgedSource {
    bytes: Vec<u8>,
}

impl WitnessSource for ForgedSource {
    fn witness_bytes(&self, _block_hash: &[u8; 32]) -> Option<Vec<u8>> {
        let mut bytes = self.bytes.clone();
        let last = bytes.last_mut()?;
        *last ^= 0x01;
        Some(bytes)
    }
}

/// S4-res-P03: the v2-only counterpart — flipping a trailing byte of a v2
/// body keeps the envelope valid but breaks canonical decode/verification.
struct ForgedV2Source {
    bytes: Vec<u8>,
}

impl WitnessSource for ForgedV2Source {
    fn witness_bytes(&self, _block_hash: &[u8; 32]) -> Option<Vec<u8>> {
        None
    }

    fn witness_v2_bytes(&self, _block_hash: &[u8; 32]) -> Option<Vec<u8>> {
        let mut bytes = self.bytes.clone();
        let last = bytes.last_mut()?;
        *last ^= 0x01;
        Some(bytes)
    }
}

async fn spawn_witness_server(
    facade: Arc<strangecoin::BlockchainFacade>,
    capabilities: u32,
    source: Arc<dyn WitnessSource>,
) -> (SocketAddr, Arc<PeerManager>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local addr");
    let identity = NodeKeypair::from_seed([0xA1; 32]);
    let peer_manager = Arc::new(PeerManager::new(
        PeerManagerConfig {
            network_id: CHAIN_ID_REGTEST,
            local_capabilities: capabilities,
            network_json_path: None,
            ..PeerManagerConfig::default()
        },
        identity,
    ));
    let server_pm = Arc::clone(&peer_manager);
    tokio::spawn(async move {
        // First session: the client's long-lived `connect_to_peer` (which
        // registers the peer so scoring has a record). The rest are the
        // short-lived GET_WITNESS sessions opened by `fetch_witness`.
        for _ in 0..3 {
            let (stream, peer_addr) = listener.accept().await.expect("accept");
            let conn = match server_pm.accept_inbound(stream, peer_addr).await {
                Ok(conn) => conn,
                Err(err) => {
                    eprintln!("witness server accept failed: {err}");
                    continue;
                }
            };
            let view: Arc<dyn strangecoin_net::BlockchainView> = facade.clone();
            let (sync_tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            let ctx = ConnectionContext {
                peer_manager: Arc::clone(&server_pm),
                blockchain: view.clone(),
                inbox: strangecoin_net::sync_engine::spawn(
                    view,
                    Arc::new(WireSink),
                    sync_tx,
                    Arc::new(AtomicBool::new(false)),
                    Arc::new(RateLimiter::default()),
                ),
                gossip: Arc::new(Mutex::new(GossipState::new())),
                rate_limiter: Arc::new(RateLimiter::default()),
                reconciliation: Arc::new(Mutex::new(ReconciliationState::with_defaults())),
                shutdown: Arc::new(AtomicBool::new(false)),
                acp: None,
                snapshot_source: None,
                witness_source: Some(source.clone()),
            };
            tokio::spawn(run_connection(conn, ctx));
        }
    });
    (addr, peer_manager)
}

fn witness_client() -> Arc<PeerManager> {
    Arc::new(PeerManager::new(
        PeerManagerConfig {
            network_id: CHAIN_ID_REGTEST,
            local_capabilities: Capability::Noise.bit() | Capability::Witness.bit(),
            network_json_path: None,
            ..PeerManagerConfig::default()
        },
        NodeKeypair::from_seed([0xB2; 32]),
    ))
}

fn witness_capabilities() -> u32 {
    Capability::Noise.bit() | Capability::Witness.bit()
}

#[tokio::test(flavor = "multi_thread")]
async fn witness_travels_over_wire_and_light_peer_verifies_statelessly() {
    let (a, _dir, _wallet, alice) = mined_chain("stateless_wire_ok");
    let chain = a.chain_snapshot();
    let (height, block, parent_root) = pick_transfer_block(&chain);
    assert!(
        a.has_account(&alice),
        "fixture: full node holds touched account"
    );

    let hash: [u8; 32] = hex::decode(&block.hash)
        .expect("hash hex")
        .try_into()
        .expect("hash len");
    let facade = Arc::new(a);
    let source: Arc<dyn WitnessSource> = Arc::new(NodeWitnessSource::new(facade.clone(), 1));
    let (addr, server_pm) = spawn_witness_server(facade, witness_capabilities(), source).await;
    let client_pm = witness_client();
    let peer_id = client_pm
        .connect_to_peer(addr, None)
        .await
        .expect("connect witness server");
    // Free the server-side slot (keyed by the *client's* node id on accept):
    // `fetch_witness` opens its own short-lived session with that identity.
    // The client's peer record for the server stays, so scoring can land.
    server_pm.disconnect_peer(&NodeKeypair::from_seed([0xB2; 32]).node_id());
    let shutdown = Arc::new(AtomicBool::new(false));
    let fetched = fetch_witness(
        addr,
        CHAIN_ID_REGTEST,
        CHAIN_ID_REGTEST,
        &NodeKeypair::from_seed([0xB2; 32]),
        hash,
        &block,
        &parent_root,
        &RateLimiter::default(),
        &client_pm,
        peer_id,
        &shutdown,
    )
    .await
    .expect("witness must arrive over the wire and verify");
    assert!(
        fetched.proofs.contains_key(&alice),
        "wire witness must cover the touched address"
    );
    // The client never opened the full node's state database.
    assert!(height > 0, "fixture: transfer block has a parent");
    client_pm.disconnect_peer(&peer_id);
}

#[tokio::test(flavor = "multi_thread")]
async fn forged_wire_witness_is_rejected_and_scores_the_peer() {
    let (a, _dir, _wallet, _alice) = mined_chain("stateless_wire_forged");
    let chain = a.chain_snapshot();
    let (height, block, parent_root) = pick_transfer_block(&chain);
    let hash: [u8; 32] = hex::decode(&block.hash)
        .expect("hash hex")
        .try_into()
        .expect("hash len");
    let good = a
        .build_witness_for_block(height as u64)
        .expect("witness must build");
    let source: Arc<dyn WitnessSource> = Arc::new(ForgedSource {
        bytes: serialize_state_witness(&good),
    });
    let (addr, server_pm) = spawn_witness_server(Arc::new(a), witness_capabilities(), source).await;
    let client_pm = witness_client();
    let peer_id = client_pm
        .connect_to_peer(addr, None)
        .await
        .expect("connect witness server");
    // Free the server-side slot (keyed by the *client's* node id on accept):
    // `fetch_witness` opens its own short-lived session with that identity.
    // The client's peer record for the server stays, so scoring can land.
    server_pm.disconnect_peer(&NodeKeypair::from_seed([0xB2; 32]).node_id());
    let shutdown = Arc::new(AtomicBool::new(false));
    let err = fetch_witness(
        addr,
        CHAIN_ID_REGTEST,
        CHAIN_ID_REGTEST,
        &NodeKeypair::from_seed([0xB2; 32]),
        hash,
        &block,
        &parent_root,
        &RateLimiter::default(),
        &client_pm,
        peer_id,
        &shutdown,
    )
    .await
    .expect_err("forged witness must be rejected");
    assert!(
        err.to_string().contains("verification failed"),
        "expected fail-closed verification error, got {err}"
    );
    let record = client_pm
        .all_peers_sorted()
        .into_iter()
        .find(|record| record.node_id == peer_id)
        .expect("peer record");
    assert_eq!(
        record.violation_count,
        WitnessViolation::Forged.units(),
        "forged witness must feed the ADR-0022 scoring ladder"
    );
    client_pm.disconnect_peer(&peer_id);
}

#[tokio::test(flavor = "multi_thread")]
async fn peer_without_witness_capability_is_gated_out() {
    let (a, _dir, _wallet, _alice) = mined_chain("stateless_wire_capability");
    let chain = a.chain_snapshot();
    let (_height, block, parent_root) = pick_transfer_block(&chain);
    let hash: [u8; 32] = hex::decode(&block.hash)
        .expect("hash hex")
        .try_into()
        .expect("hash len");
    let source: Arc<dyn WitnessSource> = Arc::new(NodeWitnessSource::new(Arc::new(a.clone()), 0));
    let (addr, server_pm) =
        spawn_witness_server(Arc::new(a), Capability::Noise.bit(), source).await;
    let client_pm = witness_client();
    let peer_id = client_pm
        .connect_to_peer(addr, None)
        .await
        .expect("connect witness server");
    // Free the server-side slot (keyed by the *client's* node id on accept):
    // `fetch_witness` opens its own short-lived session with that identity.
    // The client's peer record for the server stays, so scoring can land.
    server_pm.disconnect_peer(&NodeKeypair::from_seed([0xB2; 32]).node_id());
    let shutdown = Arc::new(AtomicBool::new(false));
    let err = fetch_witness(
        addr,
        CHAIN_ID_REGTEST,
        CHAIN_ID_REGTEST,
        &NodeKeypair::from_seed([0xB2; 32]),
        hash,
        &block,
        &parent_root,
        &RateLimiter::default(),
        &client_pm,
        peer_id,
        &shutdown,
    )
    .await
    .expect_err("non-capable peer must be gated out");
    assert!(
        err.to_string().contains("WITNESS capability"),
        "expected capability error, got {err}"
    );
    client_pm.disconnect_peer(&peer_id);
}

#[tokio::test(flavor = "multi_thread")]
async fn cached_and_fresh_wire_witnesses_are_byte_identical() {
    let (a, _dir, _wallet, _alice) = mined_chain("stateless_wire_cache");
    let chain = a.chain_snapshot();
    let (height, block, parent_root) = pick_transfer_block(&chain);
    let hash: [u8; 32] = hex::decode(&block.hash)
        .expect("hash hex")
        .try_into()
        .expect("hash len");
    let fresh = serialize_state_witness(
        &a.build_witness_for_block(height as u64)
            .expect("witness must build"),
    );
    let facade = Arc::new(a);
    let source: Arc<dyn WitnessSource> = Arc::new(NodeWitnessSource::new(facade.clone(), 1));
    let (addr, server_pm) = spawn_witness_server(facade, witness_capabilities(), source).await;
    let client_pm = witness_client();
    let peer_id = client_pm
        .connect_to_peer(addr, None)
        .await
        .expect("connect witness server");
    // Free the server-side slot (keyed by the *client's* node id on accept):
    // `fetch_witness` opens its own short-lived session with that identity.
    // The client's peer record for the server stays, so scoring can land.
    server_pm.disconnect_peer(&NodeKeypair::from_seed([0xB2; 32]).node_id());
    let shutdown = Arc::new(AtomicBool::new(false));
    for _ in 0..2 {
        let fetched = fetch_witness(
            addr,
            CHAIN_ID_REGTEST,
            CHAIN_ID_REGTEST,
            &NodeKeypair::from_seed([0xB2; 32]),
            hash,
            &block,
            &parent_root,
            &RateLimiter::default(),
            &client_pm,
            peer_id,
            &shutdown,
        )
        .await
        .expect("cached witness must still verify");
        assert_eq!(serialize_state_witness(&fetched), fresh);
    }
    client_pm.disconnect_peer(&peer_id);
}

// ------------------------------------------------- S4-res-P03: witness v2 wire

#[cfg(feature = "vm-wasm")]
fn witness_v2_capabilities() -> u32 {
    Capability::Noise.bit() | Capability::Witness.bit() | Capability::WitnessV2.bit()
}

#[cfg(feature = "vm-wasm")]
fn witness_v2_client() -> Arc<PeerManager> {
    Arc::new(PeerManager::new(
        PeerManagerConfig {
            network_id: CHAIN_ID_REGTEST,
            local_capabilities: witness_v2_capabilities(),
            network_json_path: None,
            ..PeerManagerConfig::default()
        },
        NodeKeypair::from_seed([0xB2; 32]),
    ))
}

#[cfg(feature = "vm-wasm")]
fn deployed_contract_fixture(tag: &str) -> (strangecoin::BlockchainFacade, TestDir, usize) {
    use common::vm_helpers::wat;
    use strangecoin::Transaction;

    let dir = TestDir::new(tag);
    let bc = create_test_blockchain(dir.path());
    let (alice, alice_sk) = generate_keypair();
    bc.grant_initial_balance_to_first_wallet(&alice)
        .expect("grant must be enabled in tests");
    let init_code = wat(
        &[(0, &[0x11u8; 32]), (32, b"val!")],
        r#"
        (import "sc" "storage_write" (func $w (param i32 i32 i32) (result i32)))
        (func (export "constructor") (param i32 i32) (result i32)
          (drop (call $w (i32.const 0) (i32.const 32) (i32.const 4)))
          (i32.const 0))
        (func (export "main") (result i32) (i32.const 1))"#,
    )
    .into_bytes();
    let mut create = Transaction::create_with(
        &alice,
        init_code,
        Vec::new(),
        Vec::new(),
        100,
        200_000,
        bc.get_nonce(&alice) + 1,
        CHAIN_ID_REGTEST,
    );
    sign_transaction(&mut create, &alice_sk);
    bc.apply_tx(create).expect("deploy accepted");
    mine_current(&bc);
    let chain = bc.chain_snapshot();
    let height = chain.len() - 1;
    assert!(
        chain[height]
            .transactions
            .iter()
            .any(|tx| matches!(tx, Transaction::Create(_))),
        "fixture: tip must be the deploy block"
    );
    (bc, dir, height)
}

#[cfg(feature = "vm-wasm")]
#[tokio::test(flavor = "multi_thread")]
async fn contract_block_is_verified_statelessly_over_wire_v2() {
    use strangecoin_vm_wasm::WasmiExecutor;

    let (bc, _dir, height) = deployed_contract_fixture("stateless_wire_v2_contract");
    let chain = bc.chain_snapshot();
    let block = chain[height].clone();
    let parent_root = chain[height - 1].state_root;
    let hash: [u8; 32] = hex::decode(&block.hash)
        .expect("hash hex")
        .try_into()
        .expect("hash len");

    let facade = Arc::new(bc);
    let source: Arc<dyn WitnessSource> = Arc::new(NodeWitnessSource::new(facade.clone(), 1));
    let (addr, server_pm) = spawn_witness_server(facade, witness_v2_capabilities(), source).await;
    let client_pm = witness_v2_client();
    let peer_id = client_pm
        .connect_to_peer(addr, None)
        .await
        .expect("connect witness v2 server");
    server_pm.disconnect_peer(&NodeKeypair::from_seed([0xB2; 32]).node_id());

    let shutdown = Arc::new(AtomicBool::new(false));
    let fetched = fetch_witness_v2(
        addr,
        CHAIN_ID_REGTEST,
        CHAIN_ID_REGTEST,
        &NodeKeypair::from_seed([0xB2; 32]),
        hash,
        &block,
        &parent_root,
        &RateLimiter::default(),
        &client_pm,
        peer_id,
        &shutdown,
        &mut WasmiExecutor::new(),
    )
    .await
    .expect("v2 witness must verify the deploy block statelessly");
    assert_eq!(
        witness_format_version(&serialize_state_witness_v2(&fetched)),
        Some(2)
    );
    assert!(
        !fetched.proofs.is_empty(),
        "fixture: deploy witness must carry account proofs"
    );
    client_pm.disconnect_peer(&peer_id);
}

#[cfg(feature = "vm-wasm")]
#[tokio::test(flavor = "multi_thread")]
async fn v1_only_peer_is_negotiated_out_of_witness_v2() {
    use strangecoin_vm_wasm::WasmiExecutor;

    let (a, _dir, _wallet, _alice) = mined_chain("stateless_wire_v2_negotiation");
    let chain = a.chain_snapshot();
    let (_height, block, parent_root) = pick_transfer_block(&chain);
    let hash: [u8; 32] = hex::decode(&block.hash)
        .expect("hash hex")
        .try_into()
        .expect("hash len");
    let facade = Arc::new(a);
    let source: Arc<dyn WitnessSource> = Arc::new(NodeWitnessSource::new(facade.clone(), 1));
    let (addr, server_pm) = spawn_witness_server(facade, witness_capabilities(), source).await;
    let client_pm = witness_v2_client();
    let peer_id = client_pm
        .connect_to_peer(addr, None)
        .await
        .expect("connect v1-only witness server");
    server_pm.disconnect_peer(&NodeKeypair::from_seed([0xB2; 32]).node_id());

    let err = fetch_witness_v2(
        addr,
        CHAIN_ID_REGTEST,
        CHAIN_ID_REGTEST,
        &NodeKeypair::from_seed([0xB2; 32]),
        hash,
        &block,
        &parent_root,
        &RateLimiter::default(),
        &client_pm,
        peer_id,
        &Arc::new(AtomicBool::new(false)),
        &mut WasmiExecutor::new(),
    )
    .await
    .expect_err("v1-only peer must be negotiated out");
    assert!(
        err.to_string().contains("WITNESS_V2 capability"),
        "expected honest capability error, got {err}"
    );
    let record = client_pm
        .all_peers_sorted()
        .into_iter()
        .find(|record| record.node_id == peer_id)
        .expect("peer record");
    assert_eq!(
        record.violation_count, 0,
        "capability mismatch must not score the peer"
    );
    client_pm.disconnect_peer(&peer_id);
}

#[cfg(feature = "vm-wasm")]
#[tokio::test(flavor = "multi_thread")]
async fn forged_wire_witness_v2_is_rejected_and_scores_the_peer() {
    use strangecoin_vm_wasm::WasmiExecutor;

    let (a, _dir, _wallet, _alice) = mined_chain("stateless_wire_v2_forged");
    let chain = a.chain_snapshot();
    let (_height, block, parent_root) = pick_transfer_block(&chain);
    let hash: [u8; 32] = hex::decode(&block.hash)
        .expect("hash hex")
        .try_into()
        .expect("hash len");
    let facade = Arc::new(a);
    let good = NodeWitnessSource::new(facade.clone(), 1)
        .witness_v2_bytes(&hash)
        .expect("full node must serve a v2 witness");
    let source: Arc<dyn WitnessSource> = Arc::new(ForgedV2Source { bytes: good });
    let (addr, server_pm) = spawn_witness_server(facade, witness_v2_capabilities(), source).await;
    let client_pm = witness_v2_client();
    let peer_id = client_pm
        .connect_to_peer(addr, None)
        .await
        .expect("connect witness v2 server");
    server_pm.disconnect_peer(&NodeKeypair::from_seed([0xB2; 32]).node_id());

    let err = fetch_witness_v2(
        addr,
        CHAIN_ID_REGTEST,
        CHAIN_ID_REGTEST,
        &NodeKeypair::from_seed([0xB2; 32]),
        hash,
        &block,
        &parent_root,
        &RateLimiter::default(),
        &client_pm,
        peer_id,
        &Arc::new(AtomicBool::new(false)),
        &mut WasmiExecutor::new(),
    )
    .await
    .expect_err("forged v2 witness must be rejected");
    let message = err.to_string();
    assert!(
        message.contains("witness v2 decode failed") || message.contains("verification failed"),
        "expected fail-closed v2 rejection, got {message}"
    );
    let expected_units = if message.contains("decode failed") {
        WitnessViolation::Malformed.units()
    } else {
        WitnessViolation::Forged.units()
    };
    let record = client_pm
        .all_peers_sorted()
        .into_iter()
        .find(|record| record.node_id == peer_id)
        .expect("peer record");
    assert_eq!(
        record.violation_count, expected_units,
        "forged v2 witness must feed the scoring ladder"
    );
    client_pm.disconnect_peer(&peer_id);
}
