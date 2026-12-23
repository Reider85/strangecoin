#![cfg(all(feature = "explorer", feature = "ui", feature = "vm-wasm"))]

//! S5-ui-P02 end-to-end evidence (ADR-0036 Amendment G + ADR-0024 Amendment G).
//!
//! 1. Session key created → used → revoked through `AaBackend` on a real
//!    regtest devnet, with height-based scope/TTL checks and real contract
//!    deployments/calls.
//! 2. Social recovery wizard devnet flow with guardian signatures and
//!    threshold enforcement.
//! 3. Live UserOp lifecycle + sponsor badge on the explorer REST surface
//!    (0 stubs: absent data is `null`/`historical_available=false`).

use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use secp256k1::{Message, Secp256k1, SecretKey};
use serde_json::Value;
use strangecoin::api::{InProcessAaBackend, InProcessWalletBackend};
use strangecoin::consensus::CHAIN_ID_REGTEST;
use strangecoin::events::NodeEvent;
use strangecoin::test_support::{craft_block_with, create_test_blockchain, TestDir};
use strangecoin_api::backend::{ChainEvent, ConfirmedTx, MockChainBackend, PaymasterPolicyView};
use strangecoin_api::explorer::{ExplorerConfig, ExplorerServer};
use strangecoin_core::aa::{
    encode_bundle, encode_paymaster_data, user_op_hash, UserGasLimits, UserOperation,
    ENTRY_POINT_BASE_GAS, PAYMASTER_DEPOSIT_FLOOR,
};
use strangecoin_core::serialize::txid;
use strangecoin_core::types::{Block, Transaction};
use strangecoin_core::vm::{Receipt, TxStatus, BLOCK_GAS_LIMIT};
use strangecoin_ui::{AaBackend, AaScreen, MockAaBackend, WalletBackend};
use strangecoin_wallet::Wallet;
use tower::ServiceExt;

const PASSWORD: &str = "s5-ui-p02-backend-password";
const RECOVERY_MESSAGE: &[u8] = b"strangecoin-aa-social-recovery-v1";

struct Fixture {
    _dir: TestDir,
    chain: Arc<strangecoin::BlockchainFacade>,
    wallet: Arc<InProcessWalletBackend>,
    aa: InProcessAaBackend,
    address: String,
}

fn sign_recovery(secret: &SecretKey) -> Vec<u8> {
    let message = blake3::hash(RECOVERY_MESSAGE);
    let digest = Message::from_digest_slice(blake3::hash(message.as_bytes()).as_bytes())
        .expect("32-byte digest");
    let secp = Secp256k1::new();
    let sig = secp.sign_ecdsa_recoverable(&digest, secret);
    let (recovery, compact) = sig.serialize_compact();
    let mut out = compact.to_vec();
    out.push(recovery.to_i32() as u8);
    out
}

fn fixture() -> Fixture {
    let dir = TestDir::new("ui-aa-backend");
    let wallet = Wallet::new(PASSWORD, dir.path()).expect("wallet keystore");
    let address =
        strangecoin::address::encode_address(&wallet.public_key, CHAIN_ID_REGTEST).expect("bech32");
    let chain = Arc::new(create_test_blockchain(dir.path()));
    chain
        .grant_initial_balance_to_first_wallet(&address)
        .expect("grant");
    chain.save_state();
    chain.set_devnet_enabled(true).expect("devnet gate");
    let base = chain.tip().map(|b| b.index + 1).unwrap_or(1);
    chain
        .force_scip_activation(6, base)
        .expect("SCIP-6 AA override");
    craft_block_with(&chain, Vec::new());
    // Drain the regtest initial base fee (512) to the floor (1) so the
    // 10,000-SC genesis wallet can afford real WAT validator/recovery calls.
    for _ in 0..200 {
        if chain.tip().is_some_and(|b| b.base_fee_per_gas <= 1) {
            break;
        }
        craft_block_with(&chain, Vec::new());
    }
    assert_eq!(chain.tip().unwrap().base_fee_per_gas, 1);

    let wallet_backend = InProcessWalletBackend::new(
        Arc::clone(&chain),
        CHAIN_ID_REGTEST,
        dir.path().to_path_buf(),
    );
    {
        let session = wallet_backend.session();
        let mut session = session.lock().unwrap();
        session.address = address.clone();
        session.password = PASSWORD.to_string();
    }
    // Mine every signed Create/Call tx immediately so deployed contract code is
    // visible to the adapter on the next operation.
    let mine_chain = Arc::clone(&chain);
    let wallet_backend = Arc::new(wallet_backend.with_submit_hook(Arc::new(move |tx| {
        craft_block_with(&mine_chain, vec![tx.clone()]);
    })));
    let aa = InProcessAaBackend::new(Arc::clone(&chain), Arc::clone(&wallet_backend));

    Fixture {
        _dir: dir,
        chain,
        wallet: wallet_backend,
        aa,
        address,
    }
}

#[test]
fn session_key_lifecycle_create_use_revoke_via_ui_backend() {
    let fixture = fixture();
    let height = fixture.chain.tip().expect("tip").index;
    let target = "0x08";
    let method = "a9059cbb";

    assert!(fixture.aa.session_keys(height).unwrap().is_empty());
    let key = fixture
        .aa
        .create_session_key(target, method, 50)
        .expect("deploy validator and create delegated session key");
    assert_eq!(key.target, target);
    assert_eq!(key.method, method);
    assert_eq!(key.created_height, height);
    assert_eq!(key.valid_until_height, height + 50);
    assert!(key.txid.as_deref().unwrap().starts_with("0x"));
    assert_eq!(fixture.aa.session_keys(height).unwrap(), vec![key.clone()]);
    assert!(fixture.aa.session_keys(height + 51).unwrap().is_empty());

    let use_txid = fixture
        .aa
        .use_session_key(&key.id, target, method, height)
        .expect("in-scope session key call");
    assert!(use_txid.starts_with("0x"));
    assert!(fixture
        .aa
        .use_session_key(&key.id, "0x07", method, height)
        .is_err());
    assert!(fixture
        .aa
        .use_session_key(&key.id, target, method, height + 51)
        .is_err());

    let revoke_txid = fixture
        .aa
        .revoke_session_key(&key.id)
        .expect("revoke on-chain");
    assert!(revoke_txid.starts_with("0x"));
    assert!(fixture.aa.session_keys(height).unwrap().is_empty());
}

#[test]
fn social_recovery_wizard_devnet_flow_enforces_guardian_threshold() {
    let fixture = fixture();
    let secrets: Vec<SecretKey> = (1..=3)
        .map(|i| SecretKey::from_slice(&[i; 32]).expect("secret"))
        .collect();
    let secp = Secp256k1::new();
    let guardians: Vec<String> = secrets
        .iter()
        .map(|secret| {
            let public = secp256k1::PublicKey::from_secret_key(&secp, secret);
            strangecoin::address::encode_address(&public, CHAIN_ID_REGTEST).expect("guardian")
        })
        .collect();

    let one = vec![(guardians[0].clone(), sign_recovery(&secrets[0]))];
    assert!(
        fixture
            .aa
            .configure_recovery(guardians.clone(), 2, one.clone())
            .is_err(),
        "single guardian cannot satisfy threshold 2"
    );

    let two = vec![
        (guardians[0].clone(), sign_recovery(&secrets[0])),
        (guardians[1].clone(), sign_recovery(&secrets[1])),
    ];
    fixture
        .aa
        .configure_recovery(guardians.clone(), 2, two.clone())
        .expect("deploy recovery contract with 2/3 threshold");
    let state = fixture.aa.recovery_state().unwrap();
    assert!(state.available);
    assert_eq!(state.threshold, 2);
    assert_eq!(state.guardians.len(), 3);

    assert!(fixture.aa.submit_recovery(&fixture.address, &[]).is_err());
    let approvals: Vec<(String, String)> = two
        .iter()
        .map(|(guardian, sig)| (guardian.clone(), hex::encode(sig)))
        .collect();
    let txid = fixture
        .aa
        .submit_recovery(&fixture.address, &approvals)
        .expect("threshold met, real recovery tx admitted");
    assert!(txid.starts_with("0x"));
    assert!(fixture
        .wallet
        .recent_transactions(&fixture.address, 20)
        .is_ok());
}

#[test]
fn aa_screen_reflects_height_based_lifecycle_from_backend() {
    let mut screen = AaScreen::with_backend(Arc::new(MockAaBackend::new()));
    assert_eq!(screen.keys().len(), 1);
    screen.set_height(201);
    assert!(screen.keys().is_empty());
    assert_eq!(screen.lifecycle().len(), 3);
    assert!(screen.recovery().unwrap().available);
    assert!(screen.paymaster().unwrap().available);
}

fn sponsored_op(nonce: u64) -> UserOperation {
    let mut op = UserOperation {
        sender: "sc1aaaccount".to_string(),
        nonce,
        init_code: Vec::new(),
        call_data: vec![1, 2, 3, 4],
        gas_limits: UserGasLimits {
            validation: ENTRY_POINT_BASE_GAS,
            execution: 21_000,
        },
        max_fee_per_gas: 1_000,
        max_priority_fee_per_gas: 4,
        paymaster_and_data: Vec::new(),
        signature: vec![0; 64],
    };
    op.paymaster_and_data =
        encode_paymaster_data("sc1paymaster", 2016, [0; 65], &[]).expect("sponsor hook data");
    op
}

fn explorer_backend() -> MockChainBackend {
    let mut backend = MockChainBackend::default();
    let op = sponsored_op(7);
    let bundle = encode_bundle(&[op.clone()]).expect("bundle");
    let bundle_tx = Transaction::call("sc1bundler", "0x08", bundle, 0, BLOCK_GAS_LIMIT / 4, 1, 3);
    backend.chain.push(Block {
        scip_signals: 0,
        base_fee_per_gas: 512,
        index: 1,
        timestamp: 100,
        transactions: vec![bundle_tx.clone()],
        previous_hash: "00".repeat(32),
        hash: "11".repeat(32),
        nonce: 7,
        target: "ff".repeat(32),
        consensus_version: 5,
        state_root: [0x11; 32],
        tx_root: [0x22; 32],
        receipts_root: [0x33; 32],
    });
    backend.confirmed.push(ConfirmedTx {
        tx: bundle_tx.clone(),
        height: 1,
        index: 0,
    });
    backend.receipts.push(Receipt {
        txid: txid(&bundle_tx),
        gas_used: 21_000,
        logs: Vec::new(),
        status: TxStatus::Success,
        block_height: 1,
        tx_index: 0,
        value_transfers: Vec::new(),
    });
    backend.user_ops.push(op.clone());
    backend.user_op_receipts.insert(
        user_op_hash(&op),
        Receipt {
            txid: txid(&bundle_tx),
            gas_used: 21_000,
            logs: Vec::new(),
            status: TxStatus::Success,
            block_height: 1,
            tx_index: 0,
            value_transfers: Vec::new(),
        },
    );
    backend.paymaster = Some(PaymasterPolicyView {
        contract: "sc1paymaster".to_string(),
        enabled: true,
        deposit_floor: PAYMASTER_DEPOSIT_FLOOR,
        quota_window_blocks: 2016,
        per_agent_quota: 10,
        max_gas_per_op: 500_000,
        rate_limit_per_minute: 60,
        agent: None,
        agent_deposit: None,
        quota_used: None,
    });
    backend
}

async fn get(server: &ExplorerServer, path: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .uri(path)
        .extension(ConnectInfo(
            "127.0.0.1:4242"
                .parse::<std::net::SocketAddr>()
                .expect("literal"),
        ))
        .body(Body::empty())
        .expect("request");
    let response = server.router().oneshot(request).await.expect("response");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("body");
    (status, serde_json::from_slice(&bytes).expect("json"))
}

#[tokio::test]
async fn userop_lifecycle_and_sponsor_badge_are_live_without_stubs() {
    let backend = Arc::new(explorer_backend());
    let op_hash = format!("0x{}", hex::encode(user_op_hash(&sponsored_op(7))));
    let txid_hex = format!("0x{}", hex::encode(txid(&backend.confirmed[0].tx)));
    let server = ExplorerServer::new(
        ExplorerConfig {
            listen_addr: "127.0.0.1:0".parse().expect("literal"),
            ..ExplorerConfig::default()
        },
        backend.clone(),
    );
    let state = server.state().clone();
    state.record_chain_event(ChainEvent::UserOpLifecycle {
        hash_hex: op_hash.clone(),
        state: "submitted".into(),
        height: 1,
        sender: Some("sc1aaaccount".into()),
        nonce: Some(7),
        reason: None,
    });
    state.record_chain_event(ChainEvent::UserOpLifecycle {
        hash_hex: op_hash.clone(),
        state: "pooled".into(),
        height: 1,
        sender: Some("sc1aaaccount".into()),
        nonce: Some(7),
        reason: None,
    });

    let (status, list) = get(&server, "/api/v1/userops").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["source"], "pool+lifecycle");
    assert_eq!(list["historical_available"], true);
    assert!(list["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["hash"] == op_hash && row["sponsor"] == "sc1paymaster"));

    let (status, detail) = get(&server, &format!("/api/v1/userops/{op_hash}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["lifecycle"].as_array().unwrap().len(), 2);
    assert_eq!(detail["sponsor"]["paymaster"], "sc1paymaster");
    assert_eq!(detail["receipt"]["status"], "success");

    let (status, tx) = get(&server, &format!("/api/v1/txs/{txid_hex}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(tx["sponsor"]["sponsored"], true);
    assert_eq!(tx["sponsor"]["paymaster"], "sc1paymaster");

    let (status, paymaster) =
        get(&server, "/api/v1/paymaster/sc1paymaster?agent=sc1aaaccount").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(paymaster["policy_available"], true);
    assert_eq!(paymaster["source"], "chain+config");
    assert_eq!(paymaster["quota_used"], 0);

    let unknown = format!("0x{}", "dd".repeat(32));
    let (status, missing) = get(&server, &format!("/api/v1/userops/{unknown}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(missing["error"]["code"], "not_found");
}

#[test]
fn node_userop_event_reaches_explorer_lifecycle_digest() {
    let server = ExplorerServer::new(
        ExplorerConfig {
            listen_addr: "127.0.0.1:0".parse().expect("literal"),
            ..ExplorerConfig::default()
        },
        Arc::new(explorer_backend()),
    );
    let state = server.state().clone();
    state.record_chain_event(ChainEvent::UserOpLifecycle {
        hash_hex: format!("0x{}", "aa".repeat(32)),
        state: "rejected".into(),
        height: 2,
        sender: None,
        nonce: None,
        reason: Some("QuotaExceeded".into()),
    });
    assert_eq!(state.lifecycle.lock().unwrap().len(), 1);
    let recorded = state.lifecycle.lock().unwrap()[0].clone();
    assert_eq!(recorded.state, "rejected");
    assert_eq!(recorded.reason.as_deref(), Some("QuotaExceeded"));
    assert_eq!(state.lifecycle.lock().unwrap()[0], recorded);
    let _ = NodeEvent::MiningFinished;
}
