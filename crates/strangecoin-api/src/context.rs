//! Shared execution context for the `agent_*` method layer (AI-P04).
//!
//! [`ApiContext`](crate::ApiContext) bundles everything a method needs —
//! session manager, challenge store, session subkeys, the node
//! [`AgentBackend`](crate::backend::AgentBackend) and the server config —
//! so method structs hold one `Arc` instead of five. The challenge store
//! implements the spec §5.1 session-open flow (issue → sign → consume,
//! single-use, TTL-bound).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use secp256k1::{PublicKey, SecretKey};
use serde_json::Value;
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::acp_relay::{AcpRelay, UnavailableRelay};
use crate::activity::{ActivityIndex, UnavailableIndex};
use crate::auth::AuthMiddleware;
use crate::backend::AgentBackend;
use crate::error::{AgentError, AgentResult};
use crate::paymaster::PaymasterBackend;
use crate::server::ServerConfig;
use crate::session::AgentSessionManager;
use strangecoin_core::types::AgentId;

/// Outstanding challenges cap — issuance refuses past it (DoS guard for
/// the unauthenticated challenge-issuance path).
pub const MAX_PENDING_CHALLENGES: usize = 10_000;

/// Injected height edge. Production reads the chain tip; tests substitute a
/// fixed or advanced value. No wall clock enters session/challenge TTL.
pub type HeightNow = Arc<dyn Fn() -> u64 + Send + Sync>;

/// Whether this node may sign agent batches. `None` is the honest default:
/// the node stores no agent signing key and fails closed before submitting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignerMode {
    None,
    NodeSeed,
}

/// Persisted record of one signed batch (AI-P06). The outer tx is the only
/// on-chain transaction; entry txids are derived from it.
#[derive(Debug, Clone)]
pub struct BatchRecord {
    pub batch_id: String,
    pub session_id: String,
    pub agent_id: AgentId,
    pub created_height: u64,
    pub outer_txid: String,
    pub txids: Vec<String>,
    pub entry_count: usize,
}

/// Storage seam for batch status/receipts. The node implements it over the
/// RocksDB `meta` CF; tests use [`InMemoryBatchStore`].
#[async_trait::async_trait]
pub trait BatchStore: Send + Sync {
    async fn put(&self, record: &BatchRecord) -> AgentResult<()>;
    async fn get(&self, batch_id: &str) -> AgentResult<Option<BatchRecord>>;
}

#[derive(Default)]
pub struct InMemoryBatchStore {
    records: RwLock<HashMap<String, BatchRecord>>,
}

#[async_trait::async_trait]
impl BatchStore for InMemoryBatchStore {
    async fn put(&self, record: &BatchRecord) -> AgentResult<()> {
        self.records
            .write()
            .await
            .insert(record.batch_id.clone(), record.clone());
        Ok(())
    }

    async fn get(&self, batch_id: &str) -> AgentResult<Option<BatchRecord>> {
        Ok(self.records.read().await.get(batch_id).cloned())
    }
}

/// Everything the `agent_*` method layer executes against.
pub struct ApiContext {
    /// Session lifecycle (create / lookup / TTL cleanup).
    pub session_manager: Arc<AgentSessionManager>,
    /// Bearer-token extraction + session-token verification.
    pub auth: Arc<AuthMiddleware>,
    /// Spec §5.1 challenge issue/consume store (single-use, TTL).
    pub challenges: Arc<ChallengeStore>,
    /// `session_id -> session-scoped batch subkey` (spec §5.2 — the server
    /// signs `agent_signAndSubmitBatch` outer txs with it; derived
    /// deterministically from the server seed, never from agent material).
    pub subkeys: Arc<RwLock<HashMap<String, SecretKey>>>,
    /// Node data plane (balances, mempool, simulation, chain scan).
    pub backend: Arc<dyn AgentBackend>,
    /// Server configuration (batch executor / escrow addresses, limits).
    pub config: Arc<ServerConfig>,
    /// Source for `agent_getActivity` — a typed error when unavailable.
    pub activity: Arc<dyn ActivityIndex>,
    /// Injected chain height for height-based TTL (auth edge, no clock).
    pub height_now: HeightNow,
    /// Batch status/receipt store (`meta` CF in the node).
    pub batch_store: Arc<dyn BatchStore>,
    /// Whether this node may sign batches with derived session subkeys.
    pub signer_mode: SignerMode,
    /// Trusted local ACP handler (AI-P09). `UnavailableRelay` by default.
    pub acp_relay: Arc<dyn AcpRelay>,
    /// ADR-0032: live paymaster policy + quota + on-chain deposit view.
    /// `None` fails closed — no sponsorship is ever fabricated.
    pub paymaster: Option<Arc<dyn PaymasterBackend>>,
    /// In-process sponsorship records keyed by `user_op_hash` hex. Records
    /// are honest chain-derived metadata; they are not persisted across a
    /// node restart (documented FBP in `docs/spec/agent_integration.md`).
    pub sponsorships: Arc<RwLock<HashMap<String, Value>>>,
}

impl ApiContext {
    /// Assemble a test/offline context with honest unavailable defaults.
    pub fn new(
        session_manager: Arc<AgentSessionManager>,
        auth: Arc<AuthMiddleware>,
        backend: Arc<dyn AgentBackend>,
        config: Arc<ServerConfig>,
    ) -> Self {
        ApiContext {
            session_manager,
            auth,
            challenges: Arc::new(ChallengeStore::new(config.challenge_ttl_sec)),
            subkeys: Arc::new(RwLock::new(HashMap::new())),
            backend,
            config,
            activity: Arc::new(UnavailableIndex),
            height_now: Arc::new(|| 0),
            batch_store: Arc::new(InMemoryBatchStore::default()),
            signer_mode: SignerMode::None,
            acp_relay: Arc::new(UnavailableRelay),
            paymaster: None,
            sponsorships: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Assemble the live node context (AI-P06). Every data source is
    /// injected: no method may fall back to fixture data.
    #[allow(clippy::too_many_arguments)]
    pub fn new_live(
        session_manager: Arc<AgentSessionManager>,
        auth: Arc<AuthMiddleware>,
        challenges: Arc<ChallengeStore>,
        backend: Arc<dyn AgentBackend>,
        config: Arc<ServerConfig>,
        activity: Arc<dyn ActivityIndex>,
        height_now: HeightNow,
        batch_store: Arc<dyn BatchStore>,
        signer_mode: SignerMode,
        acp_relay: Arc<dyn AcpRelay>,
    ) -> Self {
        ApiContext {
            session_manager,
            auth,
            challenges,
            subkeys: Arc::new(RwLock::new(HashMap::new())),
            backend,
            config,
            activity,
            height_now,
            batch_store,
            signer_mode,
            acp_relay,
            paymaster: None,
            sponsorships: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Install the live paymaster backend (ADR-0032).
    pub fn with_paymaster(mut self, paymaster: Arc<dyn PaymasterBackend>) -> Self {
        self.paymaster = Some(paymaster);
        self
    }

    /// Deterministic test context: fixed subkey seed, mock-friendly config.
    pub fn for_tests(backend: Arc<dyn AgentBackend>) -> Arc<Self> {
        let config = Arc::new(ServerConfig::test_default());
        let session_manager = Arc::new(AgentSessionManager::new(
            Arc::new(crate::session::InMemorySessionStore::new()),
            AuthMiddleware::new().auth().clone(),
            Duration::from_secs(config.session_timeout),
            config.max_sessions_per_agent,
        ));
        Arc::new(ApiContext::new(
            session_manager,
            Arc::new(AuthMiddleware::new()),
            backend,
            config,
        ))
    }
}

/// One outstanding authentication challenge (spec §5.1).
#[derive(Debug, Clone)]
pub struct ChallengeRecord {
    pub challenge_id: String,
    /// The agent pubkey the challenge was issued for.
    pub agent_pubkey: [u8; 33],
    /// The 32-byte value the client must sign.
    pub challenge: [u8; 32],
    /// Wall-clock expiry (legacy in-memory mode only).
    pub expires_at: DateTime<Utc>,
    pub created_height: u64,
    /// Height-based expiry (live mode; `None` = legacy wall clock).
    pub expires_at_height: Option<u64>,
}

/// Durable seam for height-based challenges (the node's `meta` CF).
#[async_trait::async_trait]
pub trait ChallengeSink: Send + Sync {
    async fn put(&self, record: &ChallengeRecord) -> AgentResult<()>;
    async fn take(&self, id: &str) -> AgentResult<Option<ChallengeRecord>>;
    async fn sweep(&self, height: u64) -> AgentResult<usize>;
}

#[derive(Default)]
pub struct InMemoryChallengeSink {
    records: RwLock<HashMap<String, ChallengeRecord>>,
}

#[async_trait::async_trait]
impl ChallengeSink for InMemoryChallengeSink {
    async fn put(&self, record: &ChallengeRecord) -> AgentResult<()> {
        self.records
            .write()
            .await
            .insert(record.challenge_id.clone(), record.clone());
        Ok(())
    }

    async fn take(&self, id: &str) -> AgentResult<Option<ChallengeRecord>> {
        Ok(self.records.write().await.remove(id))
    }

    async fn sweep(&self, height: u64) -> AgentResult<usize> {
        let mut records = self.records.write().await;
        let before = records.len();
        records.retain(|_, rec| rec.expires_at_height.is_none_or(|h| h > height));
        Ok(before - records.len())
    }
}

/// Single-use, TTL-bound challenge store for the session-open flow.
///
/// Legacy in-memory mode uses wall-clock TTL and `Uuid::v4` (auth edge,
/// not consensus). Live mode uses an injected height and an optional
/// durable [`ChallengeSink`] — no wall clock in the TTL decision.
pub struct ChallengeStore {
    ttl: Duration,
    inner: RwLock<HashMap<String, ChallengeRecord>>,
    ttl_blocks: Option<u64>,
    height_now: Option<HeightNow>,
    sink: Option<Arc<dyn ChallengeSink>>,
}

impl ChallengeStore {
    /// Store with the given challenge lifetime (seconds).
    pub fn new(ttl_secs: u64) -> Self {
        ChallengeStore {
            ttl: Duration::from_secs(ttl_secs.max(1)),
            inner: RwLock::new(HashMap::new()),
            ttl_blocks: None,
            height_now: None,
            sink: None,
        }
    }

    /// Live height-based store: TTL is measured in block heights, and
    /// challenges are mirrored into `sink` before being returned.
    pub fn new_height(
        ttl_blocks: u64,
        height_now: HeightNow,
        sink: Arc<dyn ChallengeSink>,
    ) -> Self {
        ChallengeStore {
            ttl: Duration::from_secs(u64::MAX),
            inner: RwLock::new(HashMap::new()),
            ttl_blocks: Some(ttl_blocks.max(1)),
            height_now: Some(height_now),
            sink: Some(sink),
        }
    }

    /// Issue a challenge for `agent_pubkey`: returns `(challenge_id,
    /// challenge)` — the client signs `blake3(challenge)` (the recover
    /// helper hashes the message) with the agent keypair.
    pub async fn issue(&self, agent_pubkey: [u8; 33]) -> AgentResult<(String, [u8; 32])> {
        let mut inner = self.inner.write().await;
        if inner.len() >= MAX_PENDING_CHALLENGES {
            return Err(AgentError::RateLimitExceeded);
        }
        let id = Uuid::new_v4().to_string();
        let mut challenge = [0u8; 32];
        challenge[..16].copy_from_slice(Uuid::new_v4().as_bytes());
        challenge[16..].copy_from_slice(Uuid::new_v4().as_bytes());
        inner.insert(
            id.clone(),
            ChallengeRecord {
                challenge_id: id.clone(),
                agent_pubkey,
                challenge,
                expires_at: Utc::now() + chrono::Duration::from_std(self.ttl).unwrap_or_default(),
                created_height: 0,
                expires_at_height: None,
            },
        );
        Ok((id, challenge))
    }

    /// Live challenge issuance: single-use, height-TTL, durably mirrored.
    /// The random bytes come from the auth edge (never consensus state);
    /// the *expiry* is a pure function of the injected height.
    pub async fn issue_at(&self, agent_pubkey: [u8; 33]) -> AgentResult<(String, [u8; 32])> {
        let ttl = self.ttl_blocks.ok_or_else(|| {
            AgentError::InternalError("challenge store is not height-based".into())
        })?;
        let height = self
            .height_now
            .as_ref()
            .ok_or_else(|| AgentError::InternalError("height edge is missing".into()))?(
        );
        if self.inner.read().await.len() >= MAX_PENDING_CHALLENGES {
            return Err(AgentError::RateLimitExceeded);
        }
        let mut challenge = [0u8; 32];
        challenge[..16].copy_from_slice(Uuid::new_v4().as_bytes());
        challenge[16..].copy_from_slice(Uuid::new_v4().as_bytes());
        let id = hex::encode(blake3::hash(&challenge).as_bytes());
        let record = ChallengeRecord {
            challenge_id: id.clone(),
            agent_pubkey,
            challenge,
            expires_at: DateTime::<Utc>::MAX_UTC,
            created_height: height,
            expires_at_height: Some(height.saturating_add(ttl)),
        };
        if let Some(sink) = &self.sink {
            sink.put(&record).await?;
        }
        self.inner.write().await.insert(id.clone(), record);
        Ok((id, challenge))
    }

    /// Live challenge consumption: durable take first, single-use, height
    /// TTL and pubkey binding. No wall clock is read.
    pub async fn consume_at(&self, id: &str, agent_pubkey: [u8; 33]) -> AgentResult<[u8; 32]> {
        let height = self
            .height_now
            .as_ref()
            .ok_or_else(|| AgentError::InternalError("height edge is missing".into()))?(
        );
        let record = match &self.sink {
            Some(sink) => sink.take(id).await?,
            None => self.inner.write().await.remove(id),
        }
        .ok_or_else(|| AgentError::AuthenticationFailed("unknown or used challenge".into()))?;
        self.inner.write().await.remove(id);
        if record.expires_at_height.is_none_or(|h| height >= h) {
            return Err(AgentError::AuthenticationFailed("challenge expired".into()));
        }
        if record.agent_pubkey != agent_pubkey {
            return Err(AgentError::AuthenticationFailed(
                "challenge issued for a different key".into(),
            ));
        }
        Ok(record.challenge)
    }

    /// Drop expired challenges at the given height (deterministic sweep).
    pub async fn sweep_at(&self, height: u64) -> AgentResult<usize> {
        if let Some(sink) = &self.sink {
            sink.sweep(height).await?;
        }
        let mut inner = self.inner.write().await;
        let before = inner.len();
        inner.retain(|_, rec| rec.expires_at_height.is_none_or(|h| h > height));
        Ok(before - inner.len())
    }

    /// Consume a challenge: single-use (removed), TTL-checked, bound to
    /// `agent_pubkey`. Returns the challenge bytes for signature
    /// verification on success.
    pub async fn consume(&self, id: &str, agent_pubkey: [u8; 33]) -> AgentResult<[u8; 32]> {
        let mut inner = self.inner.write().await;
        let record = inner
            .remove(id)
            .ok_or_else(|| AgentError::AuthenticationFailed("unknown or used challenge".into()))?;
        if Utc::now() > record.expires_at {
            return Err(AgentError::AuthenticationFailed("challenge expired".into()));
        }
        if record.agent_pubkey != agent_pubkey {
            return Err(AgentError::AuthenticationFailed(
                "challenge issued for a different key".into(),
            ));
        }
        Ok(record.challenge)
    }

    /// Drop expired challenges (called by the server's sweep task and
    /// directly by deterministic tests — no sleeps).
    pub async fn sweep(&self) {
        let mut inner = self.inner.write().await;
        let now = Utc::now();
        inner.retain(|_, rec| rec.expires_at > now);
    }
}

/// Derive the session-scoped batch subkey (spec §5.2): deterministic
/// `blake3(server_seed ‖ domain ‖ session_id ‖ counter)` clamped into a
/// valid secp256k1 scalar. No RNG — same seed + session id → same key
/// (Stage 2 determinism checklist pattern; the *session id* itself is
/// uuid-v4 like every existing session).
pub fn derive_session_subkey(server_seed: &[u8; 32], session_id: &str) -> SecretKey {
    let secp = secp256k1::Secp256k1::new();
    let mut counter = 0u32;
    loop {
        let mut hasher = blake3::Hasher::new();
        hasher.update(server_seed);
        hasher.update(b"agent_session_subkey_v1");
        hasher.update(session_id.as_bytes());
        hasher.update(&counter.to_le_bytes());
        let digest = hasher.finalize();
        if let Ok(sk) = SecretKey::from_slice(digest.as_bytes()) {
            // Defensive: also require the derived pubkey to serialize back
            // (always true for a valid SecretKey — keeps secp happy).
            let _ = PublicKey::from_secret_key(&secp, &sk);
            return sk;
        }
        counter = counter.wrapping_add(1); // astronomically rare retry
    }
}

/// Sentinel for records whose authority is a block height, not wall clock.
/// Exposed so the node can build `ChallengeRecord`s without a direct
/// `chrono` dependency.
pub fn far_future_datetime() -> DateTime<Utc> {
    DateTime::<Utc>::MAX_UTC
}

/// Bech32 address of a session subkey on `chain_id`.
pub fn subkey_address(sk: &SecretKey, chain_id: u32) -> AgentResult<String> {
    let secp = secp256k1::Secp256k1::new();
    let pk = PublicKey::from_secret_key(&secp, sk);
    strangecoin_core::address::encode_address(&pk, chain_id)
        .map_err(|e| AgentError::InternalError(format!("subkey address: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn challenge_lifecycle_single_use_and_bound() {
        let store = ChallengeStore::new(300);
        let pk = [7u8; 33];
        let (id, challenge) = store.issue(pk).await.expect("issue");
        assert_eq!(challenge.len(), 32);

        // First consume wins; the record is gone afterwards.
        let got = store.consume(&id, pk).await.expect("consume");
        assert_eq!(got, challenge);
        assert!(
            store.consume(&id, pk).await.is_err(),
            "challenge must be single-use"
        );
    }

    #[tokio::test]
    async fn challenge_rejects_wrong_key_and_unknown_id() {
        let store = ChallengeStore::new(300);
        let (id, _) = store.issue([1u8; 33]).await.expect("issue");
        assert!(store.consume(&id, [2u8; 33]).await.is_err(), "wrong key");
        assert!(
            store.consume("no-such-id", [1u8; 33]).await.is_err(),
            "unknown id"
        );
    }

    #[tokio::test]
    async fn challenge_sweep_drops_expired() {
        // TTL of 1s → expired after the sleep below.
        let store = ChallengeStore::new(1);
        let (id, _) = store.issue([1u8; 33]).await.expect("issue");
        tokio::time::sleep(Duration::from_millis(1_100)).await;
        store.sweep().await;
        assert!(
            store.consume(&id, [1u8; 33]).await.is_err(),
            "expired challenge must not survive the sweep"
        );
    }

    #[tokio::test]
    async fn challenge_issuance_is_capped() {
        let store = ChallengeStore::new(300);
        for _ in 0..MAX_PENDING_CHALLENGES {
            store.issue([1u8; 33]).await.expect("issue under cap");
        }
        assert!(store.issue([1u8; 33]).await.is_err(), "cap must refuse");
    }

    #[test]
    fn subkey_derivation_is_deterministic_and_seed_bound() {
        let seed = [0x42u8; 32];
        let a = derive_session_subkey(&seed, "agent_1");
        let b = derive_session_subkey(&seed, "agent_1");
        let c = derive_session_subkey(&seed, "agent_2");
        let d = derive_session_subkey(&[0x43u8; 32], "agent_1");
        assert_eq!(a.secret_bytes(), b.secret_bytes(), "same input → same key");
        assert_ne!(a.secret_bytes(), c.secret_bytes(), "session id bound");
        assert_ne!(a.secret_bytes(), d.secret_bytes(), "seed bound");
    }

    #[test]
    fn subkey_address_is_valid_bech32_on_chain() {
        let sk = derive_session_subkey(&[9u8; 32], "agent_x");
        let addr = subkey_address(&sk, 3).expect("regtest address");
        assert!(addr.starts_with("rsc1"), "regtest HRP, got {addr}");
    }
}
