//! AI-P08 (ADR-0030 Amendment A) — real EscrowVault settlement and the
//! persistent ACP lifecycle state machine.
//!
//! КГ: funds really move on-chain; double settle / foreign task / missing
//! txid are typed errors; restart recovers the state machine; the automatic
//! timeout is height-based and deterministic.

#![cfg(all(feature = "net", feature = "vm-wasm"))]

mod common;

use std::sync::Arc;

use common::*;
use strangecoin::acp::RealEscrowVault;
use strangecoin::storage::MetaLifecycleStore;
use strangecoin::BlockchainFacade;
use strangecoin_core::address::encode_address;
use strangecoin_core::consensus::CHAIN_ID_REGTEST;
use strangecoin_core::escrow::{self, EscrowDepositParams};
use strangecoin_core::serialize::txid;
use strangecoin_core::types::Transaction;
use strangecoin_net::discovery::addr_gossip::AddrEntry;
use strangecoin_net::{
    task_hash, AcpEnvelope, AcpHandler, AcpHandlerConfig, AcpKind, AcpLifecycleStore, AcpMessage,
    AcpNegotiate, AcpReject, AcpSettle, AcpTask, AgentId, BlockchainView, LifecycleKey,
    LifecycleRecord, LifecycleState, MemoryNonceStore, NodeId, NodeKeypair, PeerManager,
    PeerManagerConfig,
};

fn agent(pubkey_byte: u8) -> (String, secp256k1::SecretKey) {
    let sk = secp256k1::SecretKey::from_slice(&[pubkey_byte; 32]).expect("fixed seed");
    let pk = secp256k1::PublicKey::from_secret_key(&secp256k1::Secp256k1::new(), &sk);
    (
        encode_address(&pk, CHAIN_ID_REGTEST).expect("regtest address"),
        sk,
    )
}

fn id(sk: &secp256k1::SecretKey) -> AgentId {
    AgentId(secp256k1::PublicKey::from_secret_key(&secp256k1::Secp256k1::new(), sk).serialize())
}

fn sign_escrow(id_bytes: &[u8; 8], sk: &secp256k1::SecretKey) -> [u8; 64] {
    use secp256k1::Message;
    let digest = escrow::escrow_signature_message(id_bytes);
    secp256k1::Secp256k1::new()
        .sign_ecdsa(&Message::from_digest(digest), sk)
        .serialize_compact()
}

fn wire(message: AcpMessage, sender: &secp256k1::SecretKey) -> Vec<u8> {
    AcpEnvelope::sign(message, id(sender), sender)
        .expect("sign")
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
    handler: AcpHandler,
    store: MetaLifecycleStore,
    node_a: NodeId,
    task_spec: serde_json::Value,
}

impl Env {
    fn new() -> Self {
        let dir = TestDir::new("acp_settlement");
        let bc = create_test_blockchain(dir.path());
        bc.set_allow_grant_blocks(true);
        bc.set_allow_zero_state_root(true);
        let (addr_a, sk_a) = agent(0xA1);
        let (addr_b, sk_b) = agent(0xB2);
        assert!(bc
            .grant_initial_balance_to_first_wallet(&addr_a)
            .expect("grant"));
        let vault = strangecoin::devnet_core::deploy_escrow_vault(&bc).expect("deploy vault");
        let node_a = NodeKeypair::from_seed([0xA1; 32]).node_id();
        let pm = Arc::new(PeerManager::new(
            PeerManagerConfig::default(),
            NodeKeypair::from_seed([0xEE; 32]),
        ));
        pm.learn_addrs(vec![AddrEntry {
            node_id: node_a,
            addr: "10.99.0.2:8081".parse().expect("addr"),
        }]);
        let vault_adapter = Arc::new(RealEscrowVault::new(
            Arc::new(bc.clone()),
            vault.clone(),
            CHAIN_ID_REGTEST,
            [0xAB; 32],
        ));
        let store = MetaLifecycleStore::new(bc.storage_engine());
        let handler = AcpHandler::new(
            Arc::new(bc.clone()) as Arc<dyn BlockchainView>,
            Arc::new(MemoryNonceStore::new()),
            vault_adapter.clone(),
            pm,
            AcpHandlerConfig {
                network_id: CHAIN_ID_REGTEST,
                escrow_contract: Some(vault.clone()),
            },
        )
        .with_lifecycle(
            Arc::new(MetaLifecycleStore::new(bc.storage_engine())),
            vault_adapter,
        );
        Self {
            _dir: dir,
            bc,
            vault,
            addr_a,
            sk_a,
            addr_b,
            sk_b,
            handler,
            store,
            node_a,
            task_spec: serde_json::json!({"description": "summarize document X"}),
        }
    }

    fn deposit(&self, amount: u64, deadline_block: u64) -> [u8; 32] {
        let calldata = escrow::encode_deposit(&EscrowDepositParams {
            agent_a: &self.addr_a,
            agent_b: &self.addr_b,
            pk_a: id(&self.sk_a).0,
            pk_b: id(&self.sk_b).0,
            amount,
            deadline_block,
        })
        .expect("deposit calldata");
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
        self.bc.apply_tx(tx).expect("deposit accepted");
        mine_current(&self.bc);
        txid
    }

    fn negotiate(&self, nonce: u64) -> AcpMessage {
        AcpMessage::Negotiate(AcpNegotiate {
            agent_id_a: id(&self.sk_a),
            agent_id_b: id(&self.sk_b),
            agent_nonce: nonce,
            task_spec: self.task_spec.clone(),
            // A quote response must come from B; this is A's request.
            quote: None,
        })
    }

    fn task(&self, nonce: u64, escrow_txid: [u8; 32], deadline: u64) -> AcpMessage {
        AcpMessage::Task(AcpTask {
            agent_id_a: id(&self.sk_a),
            agent_id_b: id(&self.sk_b),
            agent_nonce: nonce,
            task_spec: self.task_spec.clone(),
            escrow_txid,
            deadline_block: deadline,
        })
    }

    fn settle(&self, nonce: u64, escrow_txid: [u8; 32], id_bytes: &[u8; 8]) -> AcpMessage {
        AcpMessage::Settle(AcpSettle {
            agent_id_a: id(&self.sk_a),
            agent_id_b: id(&self.sk_b),
            agent_nonce: nonce,
            escrow_txid,
            settle_signature_a: sign_escrow(id_bytes, &self.sk_a),
            settle_signature_b: sign_escrow(id_bytes, &self.sk_b),
        })
    }

    fn key(&self) -> LifecycleKey {
        LifecycleKey::new(id(&self.sk_a), id(&self.sk_b), task_hash(&self.task_spec))
    }
}

fn id_bytes(chain: &BlockchainFacade, txid: &[u8; 32]) -> [u8; 8] {
    match chain.get_tx(txid).expect("deposit tx mined") {
        Transaction::Call(call) => escrow::escrow_id_bytes(&call.data),
        other => panic!("deposit must be a Call, got {other:?}"),
    }
}

#[test]
fn settlement_moves_real_funds_and_state_is_persisted() {
    let env = Env::new();
    let deadline = 9;
    let deposit = env.deposit(50, deadline);
    let ids = id_bytes(&env.bc, &deposit);

    env.handler
        .handle(&wire(env.negotiate(1), &env.sk_a), env.node_a)
        .expect("negotiate");
    let accepted = env
        .handler
        .handle(&wire(env.task(2, deposit, deadline), &env.sk_a), env.node_a)
        .expect("task");
    assert_eq!(accepted.kind, AcpKind::Task);
    let persisted = env
        .store
        .get(&env.key())
        .unwrap()
        .expect("TASKED persisted");
    assert_eq!(persisted.state, LifecycleState::Tasked);
    assert_eq!(persisted.escrow_txid, Some(deposit));
    assert_eq!(persisted.id_bytes, Some(ids));

    let before_b = env.bc.get_balance(&env.addr_b);
    env.handler
        .handle(&wire(env.settle(3, deposit, &ids), &env.sk_a), env.node_a)
        .expect("settle");
    assert_eq!(
        env.bc.get_balance(&env.addr_b),
        before_b + 50,
        "B paid on-chain"
    );
    assert_eq!(env.bc.get_balance(&env.vault), 0, "vault drained");
    let settled = env
        .store
        .get(&env.key())
        .unwrap()
        .expect("SETTLED persisted");
    assert_eq!(settled.state, LifecycleState::Settled);
    let restarted = MetaLifecycleStore::new(env.bc.storage_engine());
    assert_eq!(
        restarted
            .get(&env.key())
            .unwrap()
            .map(|record| record.state),
        Some(LifecycleState::Settled),
        "restart recovers the state machine"
    );
}

#[test]
fn double_settle_foreign_task_and_missing_txid_are_typed_errors() {
    let env = Env::new();
    let deadline = 9;
    let deposit = env.deposit(50, deadline);
    let ids = id_bytes(&env.bc, &deposit);
    env.handler
        .handle(&wire(env.negotiate(1), &env.sk_a), env.node_a)
        .unwrap();
    env.handler
        .handle(&wire(env.task(2, deposit, deadline), &env.sk_a), env.node_a)
        .unwrap();
    env.handler
        .handle(&wire(env.settle(3, deposit, &ids), &env.sk_a), env.node_a)
        .unwrap();

    // Second settle: lifecycle rejects a non-TASKED record before any tx.
    let double = env
        .handler
        .handle(&wire(env.settle(4, deposit, &ids), &env.sk_a), env.node_a)
        .unwrap_err();
    assert!(
        matches!(double, AcpReject::Lifecycle(_)),
        "double settle must be a typed lifecycle error, got {double:?}"
    );
    assert_eq!(env.bc.get_balance(&env.addr_b), 50, "no second payment");

    // Non-existent txid is the existing escrow #24 fail-closed path.
    let missing = env
        .handler
        .handle(
            &wire(env.settle(5, [0x77; 32], &ids), &env.sk_a),
            env.node_a,
        )
        .unwrap_err();
    assert!(
        matches!(missing, AcpReject::Escrow(_)),
        "missing deposit txid must be typed, got {missing:?}"
    );

    // A task hash / escrow that belongs to another task cannot be settled
    // through this record: the transition table rejects the id mismatch.
    let mut foreign = env.key();
    foreign.task_hash = [0x44; 32];
    let record = LifecycleRecord {
        key: foreign,
        state: LifecycleState::Tasked,
        escrow_txid: Some(deposit),
        id_bytes: Some([0x55; 8]),
        deadline_block: deadline,
        created_height: 1,
        updated_height: 2,
    };
    env.store.put(&record).unwrap();
    let foreign_settle = env
        .handler
        .handle(&wire(env.settle(6, deposit, &ids), &env.sk_a), env.node_a)
        .unwrap_err();
    assert!(
        matches!(foreign_settle, AcpReject::Lifecycle(_)),
        "foreign task hash must be a typed error, got {foreign_settle:?}"
    );
}

#[test]
fn timeout_is_height_based_and_auto_refunds_once() {
    let env = Env::new();
    let deadline = 9;
    let deposit = env.deposit(50, deadline);
    env.handler
        .handle(&wire(env.negotiate(1), &env.sk_a), env.node_a)
        .unwrap();
    env.handler
        .handle(&wire(env.task(2, deposit, deadline), &env.sk_a), env.node_a)
        .unwrap();

    // Height is the only authority: at/before the deadline no sweep runs.
    assert_eq!(env.handler.sweep_timeouts_at(deadline, 10).unwrap(), 0);
    assert_eq!(env.bc.get_balance(&env.vault), 50);

    while env.bc.tip().map(|block| block.index).unwrap_or(0) < deadline {
        let next = env.bc.tip().map(|block| block.index).unwrap_or(0) + 1;
        craft_block_at(&env.bc, Vec::new(), next);
    }
    let before_a = env.bc.get_balance(&env.addr_a);
    assert_eq!(env.handler.sweep_timeouts_at(deadline + 1, 10).unwrap(), 1);
    assert_eq!(env.bc.get_balance(&env.addr_a), before_a + 50);
    assert_eq!(env.bc.get_balance(&env.vault), 0);
    let record = env.store.get(&env.key()).unwrap().expect("record");
    assert_eq!(record.state, LifecycleState::Timeout);
    // Idempotent: the terminal state is not swept again.
    assert_eq!(env.handler.sweep_timeouts_at(deadline + 2, 1).unwrap(), 0);
}
