//! S5-acp-P01: third-peer gossip relay parity (ADR-0034, V-65).
//!
//! The exact source-signed ACP wire frame is delivered through a relay node
//! (`encode_relay` → `validate_relay_frame` → forward → full `AcpHandler`)
//! and compared against the direct path with a real on-chain `EscrowVault`
//! settlement. Forged sources, replay, loops and hop abuse fail closed.

#![cfg(all(feature = "net", feature = "vm-wasm"))]

mod common;

use std::sync::Arc;

use common::*;
use serde_json::json;
use strangecoin::test_support::TestDir;
use strangecoin::BlockchainFacade;
use strangecoin_core::address::encode_address;
use strangecoin_core::consensus::CHAIN_ID_REGTEST;
use strangecoin_core::escrow::{self, EscrowDepositParams};
use strangecoin_core::serialize::txid;
use strangecoin_core::types::Transaction;
use strangecoin_net::protocol::acp_relay::{
    decode_relay, encode_relay, RelayDecodeError, MAX_ACP_RELAY_PATH, MSG_ACP_RELAY,
};
use strangecoin_net::{
    AcpEnvelope, AcpHandler, AcpHandlerConfig, AcpKind, AcpMessage, AcpNegotiate, AcpReject,
    AcpSettle, AcpTask, AgentId as NetAgentId, BlockchainView, MemoryNonceStore, NodeId,
    NodeKeypair, NoopEscrowVault, PeerManager, PeerManagerConfig,
};

fn agents() -> (
    (String, secp256k1::SecretKey),
    (String, secp256k1::SecretKey),
) {
    let pair = |byte| {
        let sk = secp256k1::SecretKey::from_slice(&[byte; 32]).unwrap();
        let pk = secp256k1::PublicKey::from_secret_key(&secp256k1::Secp256k1::new(), &sk);
        (encode_address(&pk, CHAIN_ID_REGTEST).unwrap(), sk)
    };
    (pair(0xA1), pair(0xB2))
}

fn net_id(sk: &secp256k1::SecretKey) -> NetAgentId {
    let pk = secp256k1::PublicKey::from_secret_key(&secp256k1::Secp256k1::new(), sk);
    NetAgentId(pk.serialize())
}

fn sign_escrow(bytes: &[u8; 8], sk: &secp256k1::SecretKey) -> [u8; 64] {
    use secp256k1::Message;
    let digest = escrow::escrow_signature_message(bytes);
    secp256k1::Secp256k1::new()
        .sign_ecdsa(&Message::from_digest(digest), sk)
        .serialize_compact()
}

fn wire(message: AcpMessage, sk: &secp256k1::SecretKey) -> Vec<u8> {
    AcpEnvelope::sign(message, net_id(sk), sk)
        .expect("fixed seed signs")
        .encode_wire()
}

struct Env {
    _dir: TestDir,
    bc: BlockchainFacade,
    vault: String,
    addr_a: String,
    sk_a: secp256k1::SecretKey,
    addr_b: String,
    sk_b: secp256k1::SecretKey,
    handler: Arc<AcpHandler>,
    relay_handler: Arc<AcpHandler>,
    source_node: NodeId,
    relay_node: NodeId,
}

impl Env {
    fn new() -> Self {
        let dir = TestDir::new("acp_relay");
        let bc = create_test_blockchain(dir.path());
        bc.set_allow_grant_blocks(true);
        bc.set_allow_zero_state_root(true);
        let ((addr_a, sk_a), (addr_b, sk_b)) = agents();
        bc.grant_initial_balance_to_first_wallet(&addr_a).unwrap();
        let vault = strangecoin::devnet_core::deploy_escrow_vault(&bc).unwrap();
        let source_node = NodeKeypair::from_seed([0xA1; 32]).node_id();
        let relay_node = NodeKeypair::from_seed([0xC3; 32]).node_id();
        let peer_manager = || {
            Arc::new(PeerManager::new(
                PeerManagerConfig::default(),
                NodeKeypair::from_seed([0xEE; 32]),
            ))
        };
        let settlement = Arc::new(strangecoin::acp::RealEscrowVault::new(
            Arc::new(bc.clone()),
            vault.clone(),
            CHAIN_ID_REGTEST,
            [0xAB; 32],
        ));
        let handler = Arc::new(AcpHandler::new(
            Arc::new(bc.clone()) as Arc<dyn BlockchainView>,
            Arc::new(MemoryNonceStore::new()),
            settlement,
            peer_manager(),
            AcpHandlerConfig {
                network_id: CHAIN_ID_REGTEST,
                escrow_contract: Some(vault.clone()),
            },
        ));
        let relay_handler = Arc::new(AcpHandler::new(
            Arc::new(bc.clone()) as Arc<dyn BlockchainView>,
            Arc::new(MemoryNonceStore::new()),
            Arc::new(NoopEscrowVault),
            peer_manager(),
            AcpHandlerConfig {
                network_id: CHAIN_ID_REGTEST,
                escrow_contract: Some(vault.clone()),
            },
        ));
        Self {
            _dir: dir,
            bc,
            vault,
            addr_a,
            sk_a,
            addr_b,
            sk_b,
            handler,
            relay_handler,
            source_node,
            relay_node,
        }
    }

    fn deposit(&self, amount: u64, deadline: u64) -> [u8; 32] {
        let calldata = escrow::encode_deposit(&EscrowDepositParams {
            agent_a: &self.addr_a,
            agent_b: &self.addr_b,
            pk_a: net_id(&self.sk_a).0,
            pk_b: net_id(&self.sk_b).0,
            amount,
            deadline_block: deadline,
        })
        .unwrap();
        let nonce = self.bc.get_nonce(&self.addr_a) + 1;
        let mut tx = Transaction::call(
            &self.addr_a,
            &self.vault,
            calldata,
            amount,
            300_000,
            nonce,
            CHAIN_ID_REGTEST,
        );
        sign_transaction(&mut tx, &self.sk_a);
        let txid = txid(&tx);
        self.bc.apply_tx(tx).unwrap();
        mine_current(&self.bc);
        txid
    }

    fn id_bytes(&self, deposit: &[u8; 32]) -> [u8; 8] {
        match self.bc.get_tx(deposit).expect("deposit mined") {
            Transaction::Call(call) => escrow::escrow_id_bytes(&call.data),
            other => panic!("deposit must be a Call: {other:?}"),
        }
    }

    fn messages(&self, base: u64, deposit: [u8; 32], deadline: u64, ids: &[u8; 8]) -> Vec<Vec<u8>> {
        let a = net_id(&self.sk_a);
        let b = net_id(&self.sk_b);
        let spec = json!({ "description": format!("gossip relay parity {base}") });
        vec![
            wire(
                AcpMessage::Negotiate(AcpNegotiate {
                    agent_id_a: a,
                    agent_id_b: b,
                    agent_nonce: base + 1,
                    task_spec: spec.clone(),
                    quote: None,
                }),
                &self.sk_a,
            ),
            wire(
                AcpMessage::Task(AcpTask {
                    agent_id_a: a,
                    agent_id_b: b,
                    agent_nonce: base + 2,
                    task_spec: spec,
                    escrow_txid: deposit,
                    deadline_block: deadline,
                }),
                &self.sk_a,
            ),
            wire(
                AcpMessage::Settle(AcpSettle {
                    agent_id_a: a,
                    agent_id_b: b,
                    agent_nonce: base + 3,
                    escrow_txid: deposit,
                    settle_signature_a: sign_escrow(ids, &self.sk_a),
                    settle_signature_b: sign_escrow(ids, &self.sk_b),
                }),
                &self.sk_a,
            ),
        ]
    }

    /// One relay hop: the source builds an unsigned-path frame with one hop
    /// left; the relay verifies the source signature and forwards with the
    /// origin in the path and hop 0; the final recipient runs the full pipeline.
    fn relay_one_hop(&self, inner: &[u8]) -> Result<AcpKind, AcpReject> {
        let outbound = encode_relay(inner, &[], 1).expect("relay frame fits");
        assert_eq!(outbound[0], MSG_ACP_RELAY);
        let parsed = decode_relay(&outbound).expect("canonical relay frame");
        assert_eq!(parsed.inner_frame, inner);
        self.relay_handler
            .validate_relay_frame(&parsed.inner_frame)?;
        let forwarded = encode_relay(inner, &[self.source_node], 0).expect("forward frame");
        let final_hop = decode_relay(&forwarded).expect("canonical forward frame");
        assert_eq!(final_hop.path, vec![self.source_node]);
        assert_eq!(final_hop.hop_limit, 0);
        self.handler
            .handle(&final_hop.inner_frame, self.relay_node)
            .map(|accepted| accepted.kind)
    }
}

#[test]
fn direct_and_gossip_relay_settlements_are_on_chain_identical() {
    let direct = Env::new();
    let deposit = direct.deposit(50, 9);
    let ids = direct.id_bytes(&deposit);
    let before = direct.bc.get_balance(&direct.addr_b);
    for frame in direct.messages(1, deposit, 9, &ids) {
        assert!(matches!(
            direct
                .handler
                .handle(&frame, direct.source_node)
                .unwrap()
                .kind,
            AcpKind::Negotiate | AcpKind::Task | AcpKind::Settle
        ));
    }
    assert_eq!(direct.bc.get_balance(&direct.addr_b), before + 50);

    let relayed = Env::new();
    let deposit = relayed.deposit(50, 9);
    let ids = relayed.id_bytes(&deposit);
    let before = relayed.bc.get_balance(&relayed.addr_b);
    for frame in relayed.messages(1, deposit, 9, &ids) {
        assert!(matches!(
            relayed.relay_one_hop(&frame).unwrap(),
            AcpKind::Negotiate | AcpKind::Task | AcpKind::Settle
        ));
    }
    assert_eq!(relayed.bc.get_balance(&relayed.addr_b), before + 50);
    assert_eq!(
        direct.bc.get_balance(&direct.addr_b),
        relayed.bc.get_balance(&relayed.addr_b)
    );
}

#[test]
fn forged_source_signature_and_replay_fail_closed_on_the_relay_path() {
    let env = Env::new();
    let deposit = env.deposit(50, 9);
    let ids = env.id_bytes(&deposit);
    let frames = env.messages(1, deposit, 9, &ids);

    let mut forged = frames[0].clone();
    let sig_at = forged
        .windows(13)
        .position(|w| w == b"\"signature\":\"")
        .expect("signature field")
        + 13;
    forged[sig_at] = if forged[sig_at] == b'0' { b'1' } else { b'0' };
    let outbound = encode_relay(&forged, &[], 1).unwrap();
    let parsed = decode_relay(&outbound).unwrap();
    assert!(matches!(
        env.relay_handler.validate_relay_frame(&parsed.inner_frame),
        Err(AcpReject::BadSignature(_))
    ));

    env.relay_one_hop(&frames[0]).unwrap();
    assert!(matches!(
        env.relay_one_hop(&frames[0]),
        Err(AcpReject::Replay { .. })
    ));
}

#[test]
fn loop_and_hop_abuse_fail_closed() {
    let env = Env::new();
    let deposit = env.deposit(50, 9);
    let ids = env.id_bytes(&deposit);
    let frame = &env.messages(1, deposit, 9, &ids)[0];

    assert_eq!(
        encode_relay(frame, &[env.source_node, env.source_node], 1)
            .unwrap_err()
            .to_string(),
        "protocol error: relay path loop"
    );
    let long_path: Vec<NodeId> = (1..=MAX_ACP_RELAY_PATH + 1)
        .map(|b| NodeId::from_digest_bytes([b as u8; 32]))
        .collect();
    assert!(encode_relay(frame, &long_path, 1).is_err());
    let mut framed = encode_relay(frame, &[], MAX_ACP_RELAY_PATH as u8 + 1).unwrap();
    let last = framed.len() - 1;
    framed[last] = MAX_ACP_RELAY_PATH as u8 + 1;
    assert_eq!(
        decode_relay(&framed).unwrap().hop_limit,
        MAX_ACP_RELAY_PATH as u8 + 1
    );
    assert_eq!(
        decode_relay(&framed[..framed.len() - 1]).unwrap_err(),
        RelayDecodeError::Malformed
    );
}
