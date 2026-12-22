//! AI-P05 КГ — three-agent ACP task chain with two real on-chain escrows.
//!
//! A hires B, B subcontracts C. Both escrows are deposited into the WASM
//! `EscrowVault`, then settled by the node's `AcpHandler` (envelope signature →
//! replay nonce → escrow txid #24 → settlement) with an in-process, chain-
//! backed **MOCK (test-only)** `EscrowSettlement` adapter — the same pattern as
//! `tests/acp_messages.rs`. Messages are built and signed by the *SDK*
//! `AcpClient`, so this test covers SDK↔node wire parity and the economic end
//! state.
//!
//! Honest FBP (ADR-0028 Amendment B, closed by AI-P08): production now uses
//! `RealEscrowVault`; this test keeps its explicitly mock-labelled adapter so
//! the SDK e2e stays independent of node wiring. No fake balances — every
//! assertion reads the real facade state after mined transactions.
//!
//! Determinism: fixed 0x:sized seeds, injected heights (crafted blocks), no
//! sleeps, no RNG, no wall clock.

#![cfg(all(feature = "net", feature = "vm-wasm"))]

mod common;

use std::sync::Arc;

use common::*;
use strangecoin::BlockchainFacade;
use strangecoin_core::address::{derive_contract_address, encode_address};
use strangecoin_core::consensus::CHAIN_ID_REGTEST;
use strangecoin_core::escrow::{self, EscrowDepositParams};
use strangecoin_core::serialize::txid;
use strangecoin_core::types::Transaction;
use strangecoin_core::vm::TxStatus;
use strangecoin_net::discovery::addr_gossip::AddrEntry;
use strangecoin_net::{
    AcpHandler, AcpHandlerConfig, AcpKind, BlockchainView, EscrowAction, EscrowSettlement,
    MemoryNonceStore, NodeId, NodeKeypair, PeerManager, PeerManagerConfig,
};
use strangecoin_sdk::AcpClient;

#[path = "../crates/strangecoin-vm-wasm/examples/escrow_vault.rs"]
mod escrow_vault;

const GRANT: u64 = 10_000;
const SEED_B: u64 = 1_000;
const ESCROW_AB: u64 = 50;
const ESCROW_BC: u64 = 30;

/// Fund B from A through a real signed transfer + mined block (the grant
/// helper only works once per chain).
fn transfer(
    bc: &BlockchainFacade,
    from: &str,
    from_sk: &secp256k1::SecretKey,
    to: &str,
    amount: u64,
) {
    let nonce = bc.get_nonce(from) + 1;
    let mut tx = Transaction::transfer(from, to, amount, nonce, CHAIN_ID_REGTEST);
    sign_transaction(&mut tx, from_sk);
    bc.apply_tx(tx).expect("seed transfer accepted");
    mine_current(bc);
}

fn agent(seed: u8) -> (String, secp256k1::SecretKey) {
    let sk = secp256k1::SecretKey::from_slice(&[seed; 32]).expect("fixed seed");
    let pk = secp256k1::PublicKey::from_secret_key(&secp256k1::Secp256k1::new(), &sk);
    (
        encode_address(&pk, CHAIN_ID_REGTEST).expect("regtest address"),
        sk,
    )
}

fn node_id(seed: u8) -> NodeId {
    NodeKeypair::from_seed([seed; 32]).node_id()
}

/// **MOCK (test-only)** chain-backed settlement adapter; production uses
/// `RealEscrowVault` since AI-P08 (ADR-0030 Amendment A).
struct ChainEscrowVault {
    bc: BlockchainFacade,
    vault: String,
    submitter: String,
    submitter_sk: secp256k1::SecretKey,
}

impl ChainEscrowVault {
    fn submit(&self, data: Vec<u8>) -> Result<(), String> {
        let nonce = self.bc.get_nonce(&self.submitter) + 1;
        let mut tx = Transaction::call(
            &self.submitter,
            &self.vault,
            data,
            0,
            300_000,
            nonce,
            CHAIN_ID_REGTEST,
        );
        sign_transaction(&mut tx, &self.submitter_sk);
        let id = txid(&tx);
        self.bc.apply_tx(tx).map_err(|err| err.to_string())?;
        mine_current(&self.bc);
        match self
            .bc
            .tip_receipts()
            .iter()
            .find(|receipt| receipt.txid == id)
        {
            Some(receipt) if receipt.status == TxStatus::Success => Ok(()),
            Some(receipt) => Err(format!("escrow reverted: {:?}", receipt.status)),
            None => Err("escrow tx missing from tip".into()),
        }
    }
}

impl EscrowSettlement for ChainEscrowVault {
    fn release(&self, action: &EscrowAction) -> Result<(), String> {
        let EscrowAction::Release {
            id_bytes,
            signature_a,
            signature_b,
            ..
        } = action
        else {
            return Err("release got a refund action".into());
        };
        self.submit(escrow::encode_release(id_bytes, signature_a, signature_b))
    }

    fn refund(&self, _action: &EscrowAction) -> Result<(), String> {
        Err("unexpected refund in the happy-path chain".into())
    }
}

fn facade_view(bc: &BlockchainFacade) -> Arc<dyn BlockchainView> {
    Arc::new(bc.clone())
}

fn handler(
    bc: &BlockchainFacade,
    vault: &str,
    pm: &Arc<PeerManager>,
    settle: &ChainEscrowVault,
) -> AcpHandler {
    AcpHandler::new(
        facade_view(bc),
        Arc::new(MemoryNonceStore::new()),
        Arc::new(ChainEscrowVault {
            bc: settle.bc.clone(),
            vault: settle.vault.clone(),
            submitter: settle.submitter.clone(),
            submitter_sk: settle.submitter_sk,
        }),
        Arc::clone(pm),
        AcpHandlerConfig {
            network_id: CHAIN_ID_REGTEST,
            escrow_contract: Some(vault.to_string()),
        },
    )
}

fn deploy_vault(bc: &BlockchainFacade, addr: &str, sk: &secp256k1::SecretKey) -> String {
    let pre_nonce = bc.get_nonce(addr);
    let mut create = Transaction::create(
        addr,
        escrow_vault::escrow_vault_wat().into_bytes(),
        Vec::new(),
        0,
        pre_nonce,
        CHAIN_ID_REGTEST,
    );
    sign_transaction(&mut create, sk);
    craft_block_with(bc, vec![create]);
    let vault = derive_contract_address(addr, pre_nonce, CHAIN_ID_REGTEST).expect("vault address");
    assert!(bc.get_account(&vault).expect("vault account").is_contract());
    vault
}

/// Deposit into the vault from `depositor` for `(performer_a, performer_b)`.
fn deposit(
    bc: &BlockchainFacade,
    vault: &str,
    depositor: &str,
    depositor_sk: &secp256k1::SecretKey,
    performer_a: strangecoin_net::AgentId,
    performer_b: strangecoin_net::AgentId,
    amount: u64,
) -> [u8; 32] {
    let performer_b_addr = address_of(performer_b);
    let calldata = escrow::encode_deposit(&EscrowDepositParams {
        agent_a: depositor,
        agent_b: &performer_b_addr,
        pk_a: performer_a.0,
        pk_b: performer_b.0,
        amount,
        deadline_block: 100_000,
    })
    .expect("deposit calldata");
    let nonce = bc.get_nonce(depositor) + 1;
    let mut call = Transaction::call(
        depositor,
        vault,
        calldata,
        amount,
        300_000,
        nonce,
        CHAIN_ID_REGTEST,
    );
    sign_transaction(&mut call, depositor_sk);
    let id = txid(&call);
    bc.apply_tx(call).expect("deposit accepted");
    mine_current(bc);
    id
}

fn address_of(id: strangecoin_net::AgentId) -> String {
    let pk = secp256k1::PublicKey::from_slice(&id.0).expect("compressed agent pubkey");
    encode_address(&pk, CHAIN_ID_REGTEST).expect("regtest address")
}

fn id_bytes(bc: &BlockchainFacade, deposit_txid: &[u8; 32]) -> [u8; 8] {
    let data = match bc.get_tx(deposit_txid).expect("deposit mined") {
        Transaction::Call(call) => call.data,
        other => panic!("escrow must be a Call, got {other:?}"),
    };
    escrow::escrow_id_bytes(&data)
}

#[test]
fn three_agent_acp_chain_settle() {
    let dir = TestDir::new("agents_three_party");
    let bc = create_test_blockchain(dir.path());
    let (addr_a, sk_a) = agent(0xA1);
    let (addr_b, sk_b) = agent(0xB2);
    let (addr_c, sk_c) = agent(0xC3);
    assert!(bc.grant_initial_balance_to_first_wallet(&addr_a).unwrap());
    transfer(&bc, &addr_a, &sk_a, &addr_b, SEED_B);

    let vault = deploy_vault(&bc, &addr_a, &sk_a);
    let client_a = AcpClient::new(sk_a).unwrap();
    let client_b = AcpClient::new(sk_b).unwrap();
    let client_c = AcpClient::new(sk_c).unwrap();
    let (id_a, id_b, id_c) = (client_a.id(), client_b.id(), client_c.id());

    let escrow_ab = deposit(&bc, &vault, &addr_a, &sk_a, id_a, id_b, ESCROW_AB);
    let escrow_bc = deposit(&bc, &vault, &addr_b, &sk_b, id_b, id_c, ESCROW_BC);
    assert_eq!(bc.get_balance(&vault), ESCROW_AB + ESCROW_BC);

    let pm = Arc::new(PeerManager::new(
        PeerManagerConfig::default(),
        NodeKeypair::from_seed([0xEE; 32]),
    ));
    for (seed, addr) in [
        (0xA1u8, "10.99.0.1:8081"),
        (0xB2, "10.99.0.2:8081"),
        (0xC3, "10.99.0.3:8081"),
    ] {
        pm.learn_addrs(vec![AddrEntry {
            node_id: node_id(seed),
            addr: addr.parse().unwrap(),
        }]);
    }
    let settle = ChainEscrowVault {
        bc: bc.clone(),
        vault: vault.clone(),
        submitter: addr_a.clone(),
        submitter_sk: sk_a,
    };
    let h_b = handler(&bc, &vault, &pm, &settle); // receives A → B
    let h_a = handler(&bc, &vault, &pm, &settle); // receives B → A
    let h_c = handler(&bc, &vault, &pm, &settle); // receives B → C
    let h_b2 = handler(&bc, &vault, &pm, &settle); // receives C → B

    let spec = serde_json::json!({"description": "summarize document X"});

    // A → B: negotiate, quote, task, settle.
    let env = AcpClient::verify(&client_a.negotiate(id_b, 1, spec.clone(), None).unwrap());
    assert!(env.is_ok());
    h_b.handle(
        &client_a
            .negotiate(id_b, 1, spec.clone(), None)
            .unwrap()
            .encode_wire(),
        node_id(0xA1),
    )
    .expect("A→B negotiate accepted");
    h_a.handle(
        &client_b
            .quote(
                id_a,
                id_b,
                1,
                spec.clone(),
                strangecoin_net::AcpQuote {
                    amount_sc: ESCROW_AB,
                    deadline_blocks: 1000,
                    fee_quote: None,
                },
            )
            .unwrap()
            .encode_wire(),
        node_id(0xB2),
    )
    .expect("B→A quote accepted");
    h_b.handle(
        &client_a
            .task(id_b, 2, spec.clone(), escrow_ab, 100_000)
            .unwrap()
            .encode_wire(),
        node_id(0xA1),
    )
    .expect("A→B task accepted");
    let bytes_ab = id_bytes(&bc, &escrow_ab);
    h_b.handle(
        &client_a
            .settle(
                id_b,
                3,
                escrow_ab,
                &bytes_ab,
                client_b.sign_escrow_id(&bytes_ab),
            )
            .unwrap()
            .encode_wire(),
        node_id(0xA1),
    )
    .expect("A→B settle accepted, escrow released on-chain");

    // B → C: subcontract, same four-step cycle.
    h_c.handle(
        &client_b
            .negotiate(id_c, 1, spec.clone(), None)
            .unwrap()
            .encode_wire(),
        node_id(0xB2),
    )
    .expect("B→C negotiate accepted");
    h_b2.handle(
        &client_c
            .quote(
                id_b,
                id_c,
                1,
                spec.clone(),
                strangecoin_net::AcpQuote {
                    amount_sc: ESCROW_BC,
                    deadline_blocks: 1000,
                    fee_quote: None,
                },
            )
            .unwrap()
            .encode_wire(),
        node_id(0xC3),
    )
    .expect("C→B quote accepted");
    h_c.handle(
        &client_b
            .task(id_c, 2, spec.clone(), escrow_bc, 100_000)
            .unwrap()
            .encode_wire(),
        node_id(0xB2),
    )
    .expect("B→C task accepted");
    let bytes_bc = id_bytes(&bc, &escrow_bc);
    h_c.handle(
        &client_b
            .settle(
                id_c,
                3,
                escrow_bc,
                &bytes_bc,
                client_c.sign_escrow_id(&bytes_bc),
            )
            .unwrap()
            .encode_wire(),
        node_id(0xB2),
    )
    .expect("B→C settle accepted, sub-escrow released on-chain");

    // Verifier: final on-chain state, both escrows drained, no fake numbers.
    assert_eq!(bc.get_balance(&vault), 0, "both escrows released");
    assert_eq!(
        bc.get_balance(&addr_c),
        ESCROW_BC,
        "C got the subcontract pay"
    );
    assert_eq!(
        bc.get_balance(&addr_b),
        SEED_B - ESCROW_BC + ESCROW_AB,
        "B paid the subcontractor and received the main pay"
    );
    assert_eq!(bc.get_balance(&addr_a), GRANT - SEED_B - ESCROW_AB);
}

/// The SDK's canonical wire helper agrees with the node's message kind.
#[test]
fn sdk_acp_messages_use_the_node_tags() {
    let client = AcpClient::new(secp256k1::SecretKey::from_slice(&[9u8; 32]).unwrap()).unwrap();
    let env = client
        .negotiate(client.id(), 1, serde_json::json!({"t": 1}), None)
        .unwrap();
    assert_eq!(env.message.kind(), AcpKind::Negotiate);
    assert_eq!(env.encode_wire()[0], strangecoin_net::MSG_ACP_NEGOTIATE);
    assert_eq!(
        strangecoin_net::AcpEnvelope::decode_wire(&env.encode_wire()).unwrap(),
        env
    );
}
