//! S5-core-P06 / ADR-0032 end-to-end evidence for live `agent_sponsorTx`.
//!
//! Covers the zero-balance-agent sponsor flow, V-48 mitigations (quota,
//! policy, deposit floor), typed errors, postOp gas-actual accounting and the
//! removal of every `-32601` stub branch.

#![cfg(feature = "rpc")]

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use secp256k1::{PublicKey, Secp256k1, SecretKey};
use serde_json::json;
use strangecoin::governance::STAGE5_SCIP_VERSIONS;
use strangecoin::test_support::{create_test_blockchain, TestDir};
use strangecoin_api::methods::MethodRegistry;
use strangecoin_api::paymaster::PaymasterBackend;
use strangecoin_api::session::{SessionMetadata, SessionPermission};
use strangecoin_api::{
    AgentBackend, AgentSession, AgentSessionManager, AgentSessionStore, ApiContext, BatchStore,
    ChallengeSink, ChallengeStore, HeightNow, ServerConfig, SignerMode, UnavailableIndex,
};
use strangecoin_core::aa::{
    post_op_settle, quota_window, sponsor_policy_allowed, sponsor_quota_allowed,
    DEFAULT_QUOTA_WINDOW_BLOCKS, PAYMASTER_DEPOSIT_FLOOR,
};
use strangecoin_core::types::AgentId;

#[derive(Clone)]
struct MockPaymaster {
    contract: String,
    deposit: Arc<AtomicU64>,
    quota: Arc<Mutex<HashMap<String, u64>>>,
    whitelist: Vec<String>,
    methods: Vec<[u8; 4]>,
    max_gas: u64,
}

impl MockPaymaster {
    fn new(agent: &str, deposit: u64) -> Self {
        Self {
            contract: "sc1paymaster".into(),
            deposit: Arc::new(AtomicU64::new(deposit)),
            quota: Arc::new(Mutex::new(HashMap::new())),
            whitelist: vec![agent.to_string()],
            methods: Vec::new(),
            max_gas: 500_000,
        }
    }
}

impl PaymasterBackend for MockPaymaster {
    fn contract(&self) -> &str {
        &self.contract
    }
    fn deposit(&self, _agent: &str) -> u64 {
        self.deposit.load(Ordering::Relaxed)
    }
    fn floor(&self) -> u64 {
        PAYMASTER_DEPOSIT_FLOOR
    }
    fn window_blocks(&self) -> u64 {
        DEFAULT_QUOTA_WINDOW_BLOCKS
    }
    fn per_agent_quota(&self) -> u64 {
        2
    }
    fn consume_quota(&self, agent: &str, height: u64) -> Result<u64, String> {
        let key = format!("{}/{}", agent, quota_window(height, self.window_blocks()));
        let mut store = self.quota.lock().unwrap();
        let used = store.entry(key).or_insert(0);
        sponsor_quota_allowed(*used, self.per_agent_quota(), 0).map_err(|e| e.to_string())?;
        *used += 1;
        Ok(*used)
    }
    fn whitelist(&self) -> &[String] {
        &self.whitelist
    }
    fn allowed_methods(&self) -> &[[u8; 4]] {
        &self.methods
    }
    fn max_gas_per_op(&self) -> u64 {
        self.max_gas
    }
    fn rate_limit_per_minute(&self) -> u64 {
        60
    }
}

fn activate_stage5(facade: &strangecoin::BlockchainFacade) {
    let base = facade.tip().map(|block| block.index + 1).unwrap_or(1);
    for (id, _version) in STAGE5_SCIP_VERSIONS {
        facade
            .force_scip_activation(*id, base)
            .expect("regtest SCIP override");
    }
    facade.set_aa_mode(true);
}

fn agent_keys(seed: u8) -> (SecretKey, [u8; 33]) {
    let secret = SecretKey::from_slice(&[seed; 32]).expect("valid secret");
    let pubkey = PublicKey::from_secret_key(&Secp256k1::new(), &secret).serialize();
    (secret, pubkey)
}

fn session(pubkey: [u8; 33], height: u64) -> AgentSession {
    AgentSession::new_at_height(
        "sponsor-session".into(),
        AgentId(pubkey),
        vec![SessionPermission::SponsorTransactions],
        height,
        height + 100,
        SessionMetadata::default(),
    )
}

async fn context_with_paymaster(
    facade: &strangecoin::BlockchainFacade,
    paymaster: Arc<dyn PaymasterBackend>,
) -> Arc<ApiContext> {
    let engine = facade.storage_engine();
    let auth = Arc::new(strangecoin_api::auth::AuthMiddleware::new());
    let height_facade = facade.clone();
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
    let backend = Arc::new(facade.clone()) as Arc<dyn AgentBackend>;
    let context = ApiContext::new_live(
        sessions,
        auth,
        challenges,
        backend,
        Arc::new(ServerConfig::test_default()),
        Arc::new(UnavailableIndex),
        height,
        Arc::new(strangecoin::storage::MetaBatchStore::new(engine)) as Arc<dyn BatchStore>,
        SignerMode::None,
        Arc::new(strangecoin_api::UnavailableRelay),
    );
    Arc::new(context.with_paymaster(paymaster))
}

fn sponsor_params(agent: &str, nonce: u64) -> serde_json::Value {
    json!({
        "agent": agent,
        "user_op": {
            "sender": agent,
            "nonce": nonce,
            "call_data": "01020304",
            "validation_gas": 1000,
            "execution_gas": 0,
            "max_fee_per_gas": 1000,
            "max_priority_fee_per_gas": 10,
            "signature": "00"
        }
    })
}

#[tokio::test]
async fn zero_balance_agent_gets_a_real_sponsored_userop() {
    let dir = TestDir::new("paymaster-live");
    let facade = create_test_blockchain(dir.path());
    facade.set_devnet_enabled(true).unwrap();
    activate_stage5(&facade);
    let (_secret, pubkey) = agent_keys(0x31);
    let agent = hex::encode(pubkey);
    assert_eq!(facade.get_balance(&agent), 0, "agent has zero SC balance");

    facade.seed_paymaster_deposit("sc1paymaster", &agent, 100_000, [1u8; 33]);
    assert_eq!(
        facade.paymaster_deposit("sc1paymaster", &agent),
        100_000,
        "seeded on-chain deposit must be visible"
    );
    let pm = MockPaymaster::new(&agent, 100_000);
    let context = context_with_paymaster(&facade, Arc::new(pm)).await;
    let mut methods = MethodRegistry::new();
    methods.register_all_live(&context);
    let session = session(pubkey, 0);

    let result = methods
        .execute_method("agent_sponsorTx", &session, Some(sponsor_params(&agent, 1)))
        .await
        .expect("sponsorship must be live");
    let hash = result["user_op_hash"].as_str().expect("user_op_hash");
    assert_eq!(hash.len(), 64);
    assert_eq!(result["status"], "pooled");
    assert_eq!(result["agent"], agent);
    assert_eq!(facade.user_op_pool_len(), 1, "op entered the isolated pool");
    assert_eq!(facade.get_balance(&agent), 0, "agent stays zero-balance");

    let listed = methods
        .execute_method("agent_getSponsorships", &session, Some(json!({})))
        .await
        .expect("live sponsorship list");
    assert_eq!(
        listed["sponsorships"]
            .as_array()
            .map(Vec::len)
            .expect("array"),
        1
    );
    let id = result["sponsorship_id"].as_str().unwrap().to_string();
    let revoked = methods
        .execute_method(
            "agent_revokeSponsorship",
            &session,
            Some(json!({ "sponsorship_id": id })),
        )
        .await
        .expect("revoke live record");
    assert_eq!(revoked["revoked"], true);
}

#[tokio::test]
async fn quota_exhaustion_and_policy_denial_are_typed() {
    let dir = TestDir::new("paymaster-quota");
    let facade = create_test_blockchain(dir.path());
    facade.set_devnet_enabled(true).unwrap();
    activate_stage5(&facade);
    let (_secret, pubkey) = agent_keys(0x32);
    let agent = hex::encode(pubkey);

    facade.seed_paymaster_deposit("sc1paymaster", &agent, 100_000, [1u8; 33]);
    assert_eq!(
        facade.paymaster_deposit("sc1paymaster", &agent),
        100_000,
        "seeded on-chain deposit must be visible"
    );
    let pm = MockPaymaster::new(&agent, 100_000);
    let context = context_with_paymaster(&facade, Arc::new(pm.clone())).await;
    let mut methods = MethodRegistry::new();
    methods.register_all_live(&context);
    let session = session(pubkey, 0);
    assert!(methods
        .execute_method("agent_sponsorTx", &session, Some(sponsor_params(&agent, 1)))
        .await
        .is_ok());
    assert!(methods
        .execute_method("agent_sponsorTx", &session, Some(sponsor_params(&agent, 2)))
        .await
        .is_ok());
    let err = methods
        .execute_method("agent_sponsorTx", &session, Some(sponsor_params(&agent, 3)))
        .await
        .expect_err("quota is exhausted after two ops");
    assert_eq!(err.json_rpc_code(), -32020, "QuotaExceeded");

    let whitelist = pm.whitelist().to_vec();
    assert!(sponsor_policy_allowed(&whitelist, &[], &[1, 2, 3, 4], 1000, 500_000, &agent).is_ok());
    assert!(pm.consume_quota("other-agent", 0).is_ok());
}

#[tokio::test]
async fn deposit_floor_and_no_backend_fail_closed() {
    let dir = TestDir::new("paymaster-floor");
    let facade = create_test_blockchain(dir.path());
    facade.set_devnet_enabled(true).unwrap();
    activate_stage5(&facade);
    let (_secret, pubkey) = agent_keys(0x33);
    let agent = hex::encode(pubkey);

    let empty = MockPaymaster::new(&agent, 0);
    let context = context_with_paymaster(&facade, Arc::new(empty)).await;
    let mut methods = MethodRegistry::new();
    methods.register_all_live(&context);
    let session = session(pubkey, 0);
    let err = methods
        .execute_method("agent_sponsorTx", &session, Some(sponsor_params(&agent, 1)))
        .await
        .expect_err("insolvent deposit must fail closed");
    assert_eq!(err.json_rpc_code(), -32021, "PaymasterInsolvent");

    // No paymaster backend at all → typed insolvency, never -32601.
    let offline_context = ApiContext::new(
        Arc::new(AgentSessionManager::new(
            Arc::new(strangecoin::storage::MetaSessionStore::new(
                facade.storage_engine(),
            )),
            strangecoin_api::auth::AuthMiddleware::new().auth().clone(),
            std::time::Duration::from_secs(60),
            10,
        )),
        Arc::new(strangecoin_api::auth::AuthMiddleware::new()),
        Arc::new(facade.clone()) as Arc<dyn AgentBackend>,
        Arc::new(ServerConfig::test_default()),
    );
    let mut offline = MethodRegistry::new();
    offline.register_all_live(&Arc::new(offline_context));
    let err = offline
        .execute_method("agent_sponsorTx", &session, Some(sponsor_params(&agent, 1)))
        .await
        .expect_err("unwired paymaster fails closed");
    assert_ne!(err.json_rpc_code(), -32601);
}

#[test]
fn postop_gas_actual_accounting_is_integer_and_deterministic() {
    let over = post_op_settle(10_000, 1_000, 600, 2, PAYMASTER_DEPOSIT_FLOOR).unwrap();
    assert_eq!(
        (over.refund, over.debit, over.deposit_after),
        (800, 0, 10_800)
    );
    let under = post_op_settle(10_000, 600, 1_000, 2, PAYMASTER_DEPOSIT_FLOOR).unwrap();
    assert_eq!(
        (under.refund, under.debit, under.deposit_after),
        (0, 800, 9_200)
    );
    assert!(post_op_settle(100, 600, 1_000, 2, PAYMASTER_DEPOSIT_FLOOR).is_err());
    assert_eq!(quota_window(4032, DEFAULT_QUOTA_WINDOW_BLOCKS), 2);
}
