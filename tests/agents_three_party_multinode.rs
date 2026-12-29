//! S5-acp-P02: three-agent ACP task chain ACROSS real Noise P2P nodes with
//! third-peer relay, two real on-chain EscrowVault deposits, tip convergence
//! and a live `agent_sponsorTx` sponsorship (ADR-0028 Amendment H).
//!
//! Honest FBP (documented in ADR-0028 Amendment H): EntryPoint 0x08 does not
//! dispatch `UserOperation.call_data`, so the on-chain `release` is submitted
//! by the deterministic node relayer as in AI-P08; the zero-balance agent's
//! sponsorship is a real `agent_sponsorTx` with live quota/deposit/policy
//! checks, never a fabricated settlement.

#![cfg(all(feature = "net", feature = "vm-wasm", feature = "rpc"))]

use std::sync::Arc;

use secp256k1::{PublicKey, Secp256k1, SecretKey};
use serde_json::json;
use strangecoin::blockchain::node_paymaster::NodePaymaster;
use strangecoin::config::PaymasterConfig;
use strangecoin::devnet_core::DEVNET_ONLY_MNEMONIC;
use strangecoin::devnet_multi::{MultiNodeDevnet, MultiNodeDevnetConfig};
use strangecoin::governance::STAGE5_SCIP_VERSIONS;
use strangecoin::storage::PaymasterQuota;
use strangecoin::test_support::random_port;
use strangecoin::BlockchainFacade;
use strangecoin_api::auth::AuthMiddleware;
use strangecoin_api::eth;
use strangecoin_api::methods::MethodRegistry;
use strangecoin_api::session::{SessionMetadata, SessionPermission};
use strangecoin_api::{
    AgentBackend, AgentSession, AgentSessionManager, AgentSessionStore, ApiContext, BatchStore,
    ChallengeSink, ChallengeStore, HeightNow, ServerConfig, SignerMode, UnavailableIndex,
};
use strangecoin_core::consensus::CHAIN_ID_REGTEST;
use strangecoin_core::escrow::{encode_deposit, escrow_id_bytes, EscrowDepositParams};
use strangecoin_core::types::{AgentId, Transaction};
use strangecoin_net::{AcpEnvelope, AcpFeeQuote, AcpQuote, AgentId as NetAgentId};
use strangecoin_sdk::AcpClient;
use strangecoin_wallet::{derive_secret_key, encode_address, DerivationPath, Language, Mnemonic};

const ESCROW_AB: u64 = 50;
const ESCROW_BC: u64 = 30;
const FUND: u64 = 1000;

fn ports_available(base: u16, span: u16) -> bool {
    (0..=span).all(|i| std::net::TcpListener::bind(("0.0.0.0", base + i)).is_ok())
}

fn free_port_ranges(span: u16) -> (u16, u16) {
    loop {
        let p = random_port();
        let r = random_port();
        if p as u32 + span as u32 > u16::MAX as u32 || r as u32 + span as u32 > u16::MAX as u32 {
            continue;
        }
        if (p + span < r || r + span < p) && ports_available(p, span) && ports_available(r, span) {
            return (p, r);
        }
    }
}

fn agent_secret(index: usize) -> SecretKey {
    let mnemonic = Mnemonic::from_phrase(DEVNET_ONLY_MNEMONIC, Language::English).unwrap();
    let seed = mnemonic.to_seed("");
    let path = DerivationPath::agent_root(&format!("agent-{index}")).unwrap();
    derive_secret_key(&seed, &path).unwrap()
}

fn agent_identity(index: usize) -> (SecretKey, String, NetAgentId) {
    let secret = agent_secret(index);
    let address = encode_address(&secret, CHAIN_ID_REGTEST).unwrap();
    let secp = Secp256k1::signing_only();
    let public = PublicKey::from_secret_key(&secp, &secret);
    (secret, address, NetAgentId(public.serialize()))
}

fn address_of(id: NetAgentId) -> String {
    let pk = PublicKey::from_slice(&id.0).expect("compressed agent pubkey");
    strangecoin_core::address::encode_address(&pk, CHAIN_ID_REGTEST).expect("regtest address")
}

fn deposit_on(
    devnet: &MultiNodeDevnet,
    index: usize,
    depositor: &str,
    depositor_sk: &SecretKey,
    performer_a: NetAgentId,
    performer_b: NetAgentId,
    amount: u64,
) -> [u8; 32] {
    let facade = devnet.facade(index).unwrap();
    let vault = &devnet.escrow_vault;
    let calldata = encode_deposit(&EscrowDepositParams {
        agent_a: depositor,
        agent_b: &address_of(performer_b),
        pk_a: performer_a.0,
        pk_b: performer_b.0,
        amount,
        deadline_block: 100_000,
    })
    .expect("deposit calldata");
    let nonce = facade.get_nonce(depositor) + 1;
    let mut call = Transaction::call(
        depositor,
        vault,
        calldata,
        amount,
        300_000,
        nonce,
        CHAIN_ID_REGTEST,
    );
    strangecoin::test_support::sign_transaction(&mut call, depositor_sk);
    let txid = strangecoin_core::serialize::txid(&call);
    devnet.apply_and_mine_on(index, call).unwrap();
    txid
}

fn id_bytes(facade: &BlockchainFacade, deposit_txid: &[u8; 32]) -> [u8; 8] {
    let data = match facade.get_tx(deposit_txid).expect("deposit mined") {
        Transaction::Call(call) => call.data,
        other => panic!("escrow must be a Call, got {other:?}"),
    };
    escrow_id_bytes(&data)
}

fn fee_quote_from(facade: &BlockchainFacade, gas_units: u64) -> AcpFeeQuote {
    let height = facade.tip().map(|b| b.index).unwrap_or(0);
    AcpFeeQuote {
        gas_units,
        base_fee_per_gas: facade.tip().map(|b| b.base_fee_per_gas).unwrap_or(0),
        suggested_tip_per_gas: eth::suggested_tip(facade),
        escrow_cost_sc: "0".into(),
        height,
        deadline_height: height + 64,
        sponsor_verdict: None,
    }
}

/// Attempt-bounded poll limit for ACP delivery and mesh drain (BF-S5-007:
/// state-based conditions, no wall-clock sleeps).
const MAX_DELIVERY_POLLS: u32 = 160;

/// `(sender, counterparty, nonce)` of a wire ACP envelope — the exact key
/// `MetaNonceStore` uses for its write-ahead delivery marker.
fn acp_frame_identity(frame: &[u8]) -> (NetAgentId, NetAgentId, u64) {
    let envelope = AcpEnvelope::decode_wire(frame).expect("valid ACP wire frame");
    let sender = envelope.sender_agent_id;
    let (a, b) = envelope.message.pair();
    let counterparty = if sender == a { b } else { a };
    (sender, counterparty, envelope.message.nonce())
}

async fn relay_frame(devnet: &MultiNodeDevnet, origin: usize, frame: &[u8]) {
    let (sender, counterparty, nonce) = acp_frame_identity(frame);
    // Node 0 is the relay-capable seed/funder for every non-origin peer.
    // It forwards with `hop_limit = 0` to all relay-capable peers except
    // `origin`; poll their write-ahead nonce instead of a fixed sleep.
    devnet.send_acp_via_relay(origin, 0, frame).unwrap();
    for node in 0..devnet.node_count() {
        if node != origin && node != 0 {
            devnet
                .wait_for_acp_nonce(node, sender, counterparty, nonce, MAX_DELIVERY_POLLS)
                .await
                .unwrap();
        }
    }
}

async fn direct_frame(devnet: &MultiNodeDevnet, origin: usize, target: usize, frame: &[u8]) {
    let (sender, counterparty, nonce) = acp_frame_identity(frame);
    devnet.send_acp_direct(origin, target, frame).unwrap();
    devnet
        .wait_for_acp_nonce(target, sender, counterparty, nonce, MAX_DELIVERY_POLLS)
        .await
        .unwrap();
}

#[tokio::test]
async fn three_agent_task_chain_across_nodes_with_relay_and_sponsored_settle() {
    if std::env::var("STRANGECOIN_TEST_LOG").is_ok() {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(
                tracing_subscriber::EnvFilter::try_from_default_env()
                    .unwrap_or_else(|_| "debug".into()),
            )
            .try_init();
    }
    let (p2p, rpc) = free_port_ranges(3);
    let devnet = MultiNodeDevnet::start(MultiNodeDevnetConfig {
        nodes: 4,
        agents: 3,
        fund: FUND,
        base_p2p_port: p2p,
        base_rpc_port: rpc,
        data_dir: None,
    })
    .await
    .expect("4-node P2P devnet");
    assert_eq!(devnet.node_count(), 4);
    assert_eq!(devnet.records.len(), 3);
    assert_eq!(devnet.records[0].node, 1);
    assert_eq!(devnet.records[1].node, 2);
    assert_eq!(devnet.records[2].node, 3);
    assert_eq!(devnet.heights(), vec![devnet.heights()[0]; 4]);

    // Real P2P tip propagation: mine on node 0, wait for convergence.
    let before = devnet.heights()[0];
    devnet.mine_on(0, 1).unwrap();
    let target = devnet.wait_for_tip_convergence(160).await.unwrap();
    assert!(target > before, "P2P propagated the mined block");

    let (sk_a, addr_a, id_a) = agent_identity(0);
    let (sk_b, addr_b, id_b) = agent_identity(1);
    let (_sk_c, addr_c, id_c) = agent_identity(2);
    assert_eq!(devnet.records[0].address, addr_a);
    assert_eq!(devnet.records[1].address, addr_b);
    assert_eq!(devnet.records[2].address, addr_c);
    let client_a = AcpClient::new(sk_a).unwrap();
    let client_b = AcpClient::new(sk_b).unwrap();
    let client_c = AcpClient::new(agent_secret(2)).unwrap();

    let escrow_ab = deposit_on(&devnet, 1, &addr_a, &sk_a, id_a, id_b, ESCROW_AB);
    devnet.wait_for_tip_convergence(160).await.unwrap();
    let escrow_bc = deposit_on(&devnet, 2, &addr_b, &sk_b, id_b, id_c, ESCROW_BC);
    let tip = devnet.wait_for_tip_convergence(160).await.unwrap();
    for node in 0..4 {
        assert_eq!(
            devnet
                .facade(node)
                .unwrap()
                .get_balance(&devnet.escrow_vault),
            ESCROW_AB + ESCROW_BC,
            "both deposits visible on node {node}"
        );
    }

    // A(node-1) → B(node-2), relayed through node-0; fee_quote carries an
    // absolute deadline height and real EIP-1559 fields.
    let spec = json!({"description": "summarize document X"});
    let quote_ab = AcpQuote {
        amount_sc: ESCROW_AB,
        deadline_blocks: 1000,
        fee_quote: Some(fee_quote_from(&devnet.facade(2).unwrap(), 21_000)),
    };
    assert!(quote_ab.fee_quote.as_ref().unwrap().deadline_height > tip);
    relay_frame(
        &devnet,
        1,
        &client_a
            .negotiate(id_b, 1, spec.clone(), None)
            .unwrap()
            .encode_wire(),
    )
    .await;
    relay_frame(
        &devnet,
        2,
        &client_b
            .quote(id_a, id_b, 1, spec.clone(), quote_ab)
            .unwrap()
            .encode_wire(),
    )
    .await;
    relay_frame(
        &devnet,
        1,
        &client_a
            .task(id_b, 2, spec.clone(), escrow_ab, 100_000)
            .unwrap()
            .encode_wire(),
    )
    .await;
    let bytes_ab = id_bytes(&devnet.facade(1).unwrap(), &escrow_ab);
    direct_frame(
        &devnet,
        1,
        2,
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
    )
    .await;
    devnet.wait_for_tip_convergence(160).await.unwrap();
    assert_eq!(
        devnet.facade(2).unwrap().get_balance(&addr_b),
        FUND - ESCROW_BC + ESCROW_AB,
        "A→B settle released escrow to B on B's node"
    );

    // B(node-2) → C(node-3), subcontract relayed through node-0.
    let quote_bc = AcpQuote {
        amount_sc: ESCROW_BC,
        deadline_blocks: 1000,
        fee_quote: Some(fee_quote_from(&devnet.facade(3).unwrap(), 21_000)),
    };
    relay_frame(
        &devnet,
        2,
        &client_b
            .negotiate(id_c, 1, spec.clone(), None)
            .unwrap()
            .encode_wire(),
    )
    .await;
    relay_frame(
        &devnet,
        3,
        &client_c
            .quote(id_b, id_c, 1, spec.clone(), quote_bc)
            .unwrap()
            .encode_wire(),
    )
    .await;
    relay_frame(
        &devnet,
        2,
        &client_b
            .task(id_c, 2, spec.clone(), escrow_bc, 100_000)
            .unwrap()
            .encode_wire(),
    )
    .await;
    let bytes_bc = id_bytes(&devnet.facade(2).unwrap(), &escrow_bc);
    direct_frame(
        &devnet,
        2,
        3,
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
    )
    .await;
    devnet.wait_for_tip_convergence(160).await.unwrap();

    for node in 0..4 {
        let facade = devnet.facade(node).unwrap();
        assert_eq!(
            facade.get_balance(&devnet.escrow_vault),
            0,
            "both escrows released on node {node}"
        );
        assert_eq!(
            facade.get_balance(&addr_c),
            FUND + ESCROW_BC,
            "C pay on node {node}"
        );
        assert_eq!(
            facade.get_balance(&addr_b),
            FUND - ESCROW_BC + ESCROW_AB,
            "B pay on node {node}"
        );
        assert_eq!(
            facade.get_balance(&addr_a),
            FUND - ESCROW_AB,
            "A balance on node {node}"
        );
    }

    // Sponsored settle leg (hybrid FBP): a zero-balance agent gets a real
    // `agent_sponsorTx` with live quota/deposit/policy on the funder node.
    // Stop the P2P mesh first so no in-flight adoption can replace the
    // in-memory paymaster deposit seeded below.
    devnet.shutdown();
    devnet
        .wait_for_mesh_shutdown(MAX_DELIVERY_POLLS)
        .await
        .unwrap();
    let funder = devnet.facade(0).unwrap();
    for (id, _version) in STAGE5_SCIP_VERSIONS {
        funder
            .force_scip_activation(*id, funder.tip_height() + 1)
            .unwrap();
    }
    funder.set_aa_mode(true);
    let zero_secret = SecretKey::from_slice(&[0x31; 32]).unwrap();
    let zero_pk = PublicKey::from_secret_key(&Secp256k1::new(), &zero_secret).serialize();
    let zero_addr = hex::encode(zero_pk);
    assert_eq!(funder.get_balance(&zero_addr), 0);
    // `agent_sponsorTx` solubility reads `pm.deposit(&paymaster)` (contract-keyed
    // deposit in the production `NodePaymaster`), so seed both the agent and
    // the contract slot on this devnet facade.
    funder.seed_paymaster_deposit("sc1paymaster", &zero_addr, 100_000, [1u8; 33]);
    funder.seed_paymaster_deposit("sc1paymaster", "sc1paymaster", 100_000, [1u8; 33]);
    let paymaster = Arc::new(NodePaymaster::new(
        Arc::clone(&funder),
        Arc::new(PaymasterQuota::new(funder.storage_engine())),
        PaymasterConfig {
            enabled: true,
            whitelist: vec![zero_addr.clone()],
            allowed_methods: vec!["01020304".into()],
            ..PaymasterConfig::default()
        },
    ));
    let engine = funder.storage_engine();
    let auth = Arc::new(AuthMiddleware::new());
    let height_facade = Arc::clone(&funder);
    let height: HeightNow = Arc::new(move || height_facade.tip().map(|b| b.index).unwrap_or(0));
    let challenges = Arc::new(ChallengeStore::new_height(
        100,
        Arc::clone(&height),
        Arc::new(strangecoin::storage::MetaChallengeSink::new(Arc::clone(
            &engine,
        ))) as Arc<dyn ChallengeSink>,
    ));
    let sessions = Arc::new(AgentSessionManager::new_height_based(
        Arc::new(strangecoin::storage::MetaSessionStore::new(Arc::clone(
            &engine,
        ))) as Arc<dyn AgentSessionStore>,
        auth.auth().clone(),
        100,
        10,
        Arc::clone(&height),
    ));
    let context = ApiContext::new_live(
        sessions,
        auth,
        challenges,
        funder.clone() as Arc<dyn AgentBackend>,
        Arc::new(ServerConfig::test_default()),
        Arc::new(UnavailableIndex),
        height,
        Arc::new(strangecoin::storage::MetaBatchStore::new(engine)) as Arc<dyn BatchStore>,
        SignerMode::None,
        Arc::new(strangecoin_api::UnavailableRelay),
    )
    .with_paymaster(paymaster);
    let context = Arc::new(context);
    let mut methods = MethodRegistry::new();
    methods.register_all_live(&context);
    let session = AgentSession::new_at_height(
        "sponsor".into(),
        AgentId(zero_pk),
        vec![
            SessionPermission::SponsorTransactions,
            SessionPermission::ReadAccount,
        ],
        0,
        1000,
        SessionMetadata::default(),
    );
    let sponsored = methods
        .execute_method(
            "agent_sponsorTx",
            &session,
            Some(json!({
                "agent": zero_addr,
                "user_op": {
                    "sender": zero_addr,
                    "nonce": 1,
                    "call_data": "01020304",
                    "validation_gas": 1000,
                    "execution_gas": 0,
                    "max_fee_per_gas": 1000,
                    "max_priority_fee_per_gas": 10,
                    "signature": "00"
                }
            })),
        )
        .await
        .expect("zero-balance agent gets a live sponsored UserOp");
    assert_eq!(sponsored["status"], "pooled");
    assert_eq!(
        funder.get_balance(&zero_addr),
        0,
        "agent stays zero-balance"
    );

    let cost = methods
        .execute_method(
            "agent_estimateTaskCost",
            &session,
            Some(json!({"task_spec": {"type": "transfer", "amount": 1}})),
        )
        .await
        .expect("fee-aware cost with sponsor quote");
    assert_eq!(cost["sponsor_quote"]["available"], true);
    assert_eq!(cost["fee_quote"]["height"], funder.tip_height());
    devnet.shutdown();
}
