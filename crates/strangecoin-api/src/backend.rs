//! Node-side data plane every `agent_*` method is a pure function of
//! (AI-P04).
//!
//! Same strangler split as `strangecoin_net::BlockchainView` and
//! `strangecoin_mcp::McpBackend`: this crate owns the JSON-RPC protocol
//! shell, the trait impl lives in the root crate against
//! [`strangecoin::BlockchainFacade`] (gate 3 of prompt-stage3.md §8.3 —
//! business logic stays out of this crate; no consensus rules touched).
//!
//! S4-core-P01 adds [`ChainBackend`]: the read/write data plane behind the
//! `eth_*`/`sc_*` surface. It is deliberately separate from [`AgentBackend`]
//! (whose live wiring is AI-P06) so the JSON-RPC server never depends on
//! agent sessions or hardcoded activity fixtures.

use strangecoin_core::state::witness::StateWitness;
use strangecoin_core::types::{AccountState, Block, Transaction};
use strangecoin_core::vm::{ExecutionResult, Log, Receipt};
use tokio::sync::{broadcast, mpsc};

/// Backend failure — mapped onto [`crate::error::AgentError`] at the
/// method layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackendError {
    /// Address / txid unknown to the chain.
    NotFound(String),
    /// The node rejected the operation (mempool rules, insufficient
    /// balance, VM failure in a simulation…).
    Rejected(String),
    /// The node was built without the feature the operation needs
    /// (e.g. `vm-wasm` for simulations).
    Unsupported(String),
    /// Internal backend failure.
    Internal(String),
}

impl std::fmt::Display for BackendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BackendError::NotFound(what) => write!(f, "not found: {what}"),
            BackendError::Rejected(why) => write!(f, "rejected: {why}"),
            BackendError::Unsupported(what) => write!(f, "unsupported: {what}"),
            BackendError::Internal(why) => write!(f, "backend error: {why}"),
        }
    }
}

impl std::error::Error for BackendError {}

/// Confirmation state of a submitted transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TxConfirmation {
    /// In the mempool, not yet mined.
    Mempool,
    /// Included in a block at this height.
    Confirmed { height: u64 },
}

/// Outcome of a read-only [`AgentBackend::simulate_call`] — a dry-run
/// against a cloned state that is discarded (never committed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimOutcome {
    /// Gas the frame consumed (0 for an EOA target — the transfer-only
    /// path commits `gas_used = 0`, mirroring on-chain receipts).
    pub gas_used: u64,
    /// Whether the simulated frame succeeded.
    pub success: bool,
}

/// Pre-state injected into a [`simulate_call`](AgentBackend::simulate_call)
/// clone before the frame runs — lets the estimator simulate a *later*
/// step (e.g. the EscrowVault `release`) whose storage record and vault
/// balance only exist after the deposit it is paired with. Seeds are pure
/// data (no clock, no RNG) — the estimator stays deterministic.
#[derive(Debug, Clone, Default)]
pub struct StateSeed {
    /// `(storage key, record)` pairs written into the callee's storage map.
    pub storage: Vec<([u8; 32], Vec<u8>)>,
    /// `(address, balance)` overrides applied to the cloned account map.
    pub balances: Vec<(String, u64)>,
}

/// One chain transaction with its block context — the input to activity
/// classification ([`crate::methods`] filters + classifies; the backend
/// only fetches).
#[derive(Debug, Clone)]
pub struct TxRecord {
    /// Canonical txid (hex, no `0x` prefix).
    pub txid: String,
    /// Height of the containing block.
    pub height: u64,
    /// Block timestamp (chain time — deterministic, never wall clock).
    pub timestamp: u64,
    /// The transaction itself.
    pub tx: Transaction,
}

/// The node-side data plane every `agent_*` method is a pure function of.
///
/// Implemented for `BlockchainFacade` in the root crate behind the
/// `agent-api` feature (same strangler split as `McpBackend`).
/// EIP-1559 fee quote derived from the committed tip (S5-core-P03).
/// `active` is the SCIP-3 gate: before activation fee estimation is honest
/// zero and no base fee is charged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeeQuote {
    pub base_fee_per_gas: u64,
    pub suggested_tip_per_gas: u64,
    pub active: bool,
}

pub trait AgentBackend: Send + Sync {
    /// Confirmed balance at the current tip, atomic units.
    fn get_balance(&self, address: &str) -> u64;
    /// Confirmed balance adjusted by mempool effects (BF-S4-P07). Backends
    /// without a mempool view return `Unsupported`; the API layer turns that
    /// into an explicit marker instead of a fabricated `pending` value.
    fn pending_balance(&self, address: &str) -> Result<u64, BackendError> {
        Err(BackendError::Unsupported(format!(
            "pending balance is not available for {address} from this backend"
        )))
    }
    /// Confirmed nonce (account state).
    fn get_nonce(&self, address: &str) -> u64;
    /// Next mempool-valid nonce: `account.nonce + pending + 1` (BUG-S0-025
    /// 1-based mempool convention).
    fn next_nonce(&self, address: &str) -> u64;
    /// Chain id the node validates (invariant #10) — binds addresses and
    /// signed payloads.
    fn chain_id(&self) -> u32;
    /// Current tip height.
    fn tip_height(&self) -> u64;
    /// Validate + queue a signed transaction in the mempool. The txid is
    /// computed by the caller (`serialize::txid`) so rejections can still
    /// report it.
    fn submit_tx(&self, tx: Transaction) -> Result<[u8; 32], BackendError>;
    /// ADR-0032: submit a sponsored `UserOperation` to the isolated pool.
    /// Backends without the AA surface fail closed with `Unsupported`.
    fn submit_user_op(
        &self,
        _op: strangecoin_core::UserOperation,
    ) -> Result<[u8; 32], BackendError> {
        Err(BackendError::Unsupported(
            "UserOperation pool is not available on this backend".into(),
        ))
    }
    /// Confirmation state of a txid (hex, `0x`-prefix optional): mempool
    /// vs confirmed-at-height vs unknown.
    fn tx_confirmation(&self, txid_hex: &str) -> Result<TxConfirmation, BackendError>;
    /// Dry-run one call frame against a **cloned** state (discarded after
    /// the run — non-read-only so contracts that write storage, e.g. the
    /// EscrowVault deposit, simulate faithfully). `value` seeds `sc.value()`.
    fn simulate_call(
        &self,
        from: &str,
        to: &str,
        data: Vec<u8>,
        value: u64,
        gas_limit: u64,
    ) -> Result<SimOutcome, BackendError>;
    /// Most-recent-first transactions whose sender or receiver is
    /// `address`, scanned over the last `max_blocks` heights (bounded —
    /// the Stage 4 indexer S4-core-P07 replaces this scan).
    fn txs_involving(&self, address: &str, max_blocks: u64) -> Vec<TxRecord>;

    /// S5-core-P03: current EIP-1559 fee quote. Default = honest
    /// "not available" (mocks without chain state must not fabricate fees).
    fn current_fee(&self) -> Option<FeeQuote> {
        None
    }
}

/// In-memory [`AgentBackend`] for tests and offline tooling — a scripted
/// chain: balances/nonces set directly, submitted txs recorded, activity
/// supplied as a fixture. Not for production (no validation, no VM).
#[derive(Default)]
pub struct MockBackend {
    /// address -> (balance, nonce).
    pub accounts: std::collections::HashMap<String, (u64, u64)>,
    /// Submitted txids in submit order.
    pub submitted: Vec<[u8; 32]>,
    /// Fixture activity, returned verbatim by [`txs_involving`](AgentBackend::txs_involving).
    pub activity: Vec<TxRecord>,
    /// Chain id reported by [`chain_id`](AgentBackend::chain_id).
    pub chain_id: u32,
    /// Tip height reported by [`tip_height`](AgentBackend::tip_height).
    pub tip: u64,
    /// Gas reported by [`simulate_call`](AgentBackend::simulate_call).
    pub simulated_gas: u64,
}

impl MockBackend {
    /// Empty mock on the given chain id.
    pub fn new(chain_id: u32) -> Self {
        MockBackend {
            chain_id,
            ..Default::default()
        }
    }

    /// Credit `balance` and set `nonce` for `address`.
    pub fn set_account(&mut self, address: &str, balance: u64, nonce: u64) {
        self.accounts.insert(address.to_string(), (balance, nonce));
    }
}

impl AgentBackend for MockBackend {
    fn get_balance(&self, address: &str) -> u64 {
        self.accounts.get(address).map(|(b, _)| *b).unwrap_or(0)
    }

    fn get_nonce(&self, address: &str) -> u64 {
        self.accounts.get(address).map(|(_, n)| *n).unwrap_or(0)
    }

    fn next_nonce(&self, address: &str) -> u64 {
        self.get_nonce(address) + 1
    }

    fn chain_id(&self) -> u32 {
        self.chain_id
    }

    fn tip_height(&self) -> u64 {
        self.tip
    }

    fn submit_tx(&self, _tx: Transaction) -> Result<[u8; 32], BackendError> {
        // Recorded by the caller in tests via `submitted` when needed;
        // the mock is immutable through `&self` (interior mutability would
        // hide test assertions — tests push into `submitted` directly).
        Ok([0u8; 32])
    }

    fn tx_confirmation(&self, txid_hex: &str) -> Result<TxConfirmation, BackendError> {
        let bytes = hex::decode(txid_hex.strip_prefix("0x").unwrap_or(txid_hex))
            .map_err(|e| BackendError::NotFound(format!("bad txid hex: {e}")))?;
        let txid: [u8; 32] = bytes
            .as_slice()
            .try_into()
            .map_err(|_| BackendError::NotFound("txid must be 32 bytes".into()))?;
        if self.submitted.contains(&txid) {
            Ok(TxConfirmation::Mempool)
        } else {
            Err(BackendError::NotFound(format!("txid {txid_hex}")))
        }
    }

    fn simulate_call(
        &self,
        _from: &str,
        _to: &str,
        _data: Vec<u8>,
        _value: u64,
        _gas_limit: u64,
    ) -> Result<SimOutcome, BackendError> {
        Ok(SimOutcome {
            gas_used: self.simulated_gas,
            success: true,
        })
    }

    fn txs_involving(&self, _address: &str, _max_blocks: u64) -> Vec<TxRecord> {
        self.activity.clone()
    }
}

/// Confirmed transaction plus its O(1) S3-P09 location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmedTx {
    /// Canonical transaction.
    pub tx: Transaction,
    /// Height of the containing block.
    pub height: u64,
    /// Index inside the block.
    pub index: u32,
}

/// Live event delivered by the node's EventBus to WS subscriptions.
/// Deterministic: carries only chain-derived heights/hashes/logs — never
/// wall-clock timestamps or RNG.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChainEvent {
    /// A block was applied (`NodeEvent::BlockApplied`).
    NewHead { height: u64, hash: String },
    /// Logs of a block that is still the tip (receipts are tip-only, ADR-0024).
    Logs {
        height: u64,
        txid: [u8; 32],
        logs: Vec<Log>,
    },
    /// A transaction entered the mempool (`NodeEvent::TxAccepted`).
    PendingTransaction { txid: [u8; 32] },
    /// An on-chain SCIP activation was finalized (S5-core-P01, ADR-0037).
    /// Height-derived, never wall-clock.
    ScipActivated {
        scip_id: u32,
        activation_height: u64,
    },
    /// SCIP-4 activated tail emission (S5-core-P02 / ADR-0038). Published
    /// once at the activation height, height-derived only.
    TailEmissionActivated { activation_height: u64 },
    /// S5-ui-P02 / S5-mcp-P02: a real UserOp admission/bundle/receipt state
    /// transition. Height-derived only; mirrors `NodeEvent::UserOpLifecycle`.
    UserOpLifecycle {
        hash_hex: String,
        state: String,
        height: u64,
        sender: Option<String>,
        nonce: Option<u64>,
        reason: Option<String>,
    },
}

/// S5-ui-P02 (ADR-0024 Amendment G): node-local paymaster policy and optional
/// per-agent on-chain deposit/quota. Policy is operator config, never chain
/// state; the explorer flags them separately.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PaymasterPolicyView {
    pub contract: String,
    pub enabled: bool,
    pub deposit_floor: u64,
    pub quota_window_blocks: u64,
    pub per_agent_quota: u64,
    pub max_gas_per_op: u64,
    pub rate_limit_per_minute: u64,
    pub agent: Option<String>,
    pub agent_deposit: Option<u64>,
    pub quota_used: Option<u64>,
}

/// Deterministic `sc_getScipStatus` snapshot (S5-core-P01). Work values are
/// canonical U256 limbs; `support_bps` is floor(support × 10000 / total),
/// clamped to 10000 — no floats anywhere in the RPC path.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ScipStatus {
    pub scip_id: u32,
    pub window_index: u64,
    pub start_height: u64,
    pub end_height: u64,
    pub support_work: [u64; 4],
    pub total_work: [u64; 4],
    pub support_bps: u64,
    pub threshold_bps: u64,
    pub activated: bool,
    pub activation_height: Option<u64>,
    pub consensus_version: Option<u32>,
}

/// One recorded validator deposit (S5-core-P07, ADR-0042). Chain-derived only.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ValidatorDepositView {
    pub validator: String,
    pub amount: u64,
}

/// Deterministic `sc_getValidatorSet` snapshot (S5-core-P07 / ADR-0042).
/// `pos_active` is always false in Stage 5 — deposits are recorded, but no PoS
/// consensus phase, rewards or slashing are active (Stage 7).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ValidatorSetInfo {
    pub pos_active: bool,
    pub scip_id: u32,
    pub activated: bool,
    pub activation_height: Option<u64>,
    pub validators: Vec<ValidatorDepositView>,
}

/// Deterministic `sc_getEmissionInfo` snapshot (S5-core-P02 / ADR-0038).
/// Every field is a pure function of height, supply and the SCIP registry;
/// the reward uses the same pure core function as block validation.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct EmissionInfo {
    pub height: u64,
    pub phase: &'static str,
    pub activation_height: Option<u64>,
    pub block_reward: u64,
    pub tail_rate_num: u64,
    pub tail_rate_den: u64,
    pub total_supply: u64,
}

/// Data plane for the `eth_*`/`sc_*` JSON-RPC surface.
///
/// Every read is a pure function of chain state (invariant #23); writes only
/// relay already-signed transactions into the mempool — no consensus decisions
/// happen here. Implemented for `BlockchainFacade` in the root crate.
pub trait ChainBackend: Send + Sync {
    /// Chain id used for replay protection (`eth_chainId`).
    fn chain_id(&self) -> u32;
    /// Current tip height. `None` only for a genesis-less chain.
    fn tip_height(&self) -> Option<u64>;
    /// Block by canonical height (S3-P09 Blocks CF point-get).
    fn block_by_height(&self, height: u64) -> Option<Block>;
    /// Block by hash (S3-P09 hash→height index).
    fn block_by_hash(&self, hash_hex: &str) -> Option<Block>;
    /// Confirmed account balance at the tip.
    fn get_balance(&self, address: &str) -> u64;
    /// Confirmed account nonce at the tip.
    fn get_nonce(&self, address: &str) -> u64;
    /// Full account state (EOA or contract).
    fn get_account(&self, address: &str) -> Option<AccountState>;
    /// Deployed WASM code of a contract, if any.
    fn get_code(&self, address: &str) -> Option<Vec<u8>>;
    /// One contract storage slot.
    fn get_storage_at(&self, address: &str, slot: &[u8; 32]) -> Option<[u8; 32]>;
    /// Confirmed transaction + location by txid.
    fn confirmed_tx(&self, txid: &[u8; 32]) -> Option<ConfirmedTx>;
    /// Mempool transaction by txid.
    fn pending_tx(&self, txid: &[u8; 32]) -> Option<Transaction>;
    /// Receipt of a transaction in the current tip (tip-only by ADR-0024).
    fn tip_receipt(&self, txid: &[u8; 32]) -> Option<Receipt>;
    /// All receipts of the current tip (empty right after a restart).
    fn tip_receipts(&self) -> Vec<Receipt>;
    /// Mempool entries in a deterministic order.
    fn mempool_entries(&self) -> Vec<Transaction>;
    /// Validate + queue a signed transaction; returns its txid.
    fn submit_tx(&self, tx: Transaction) -> Result<[u8; 32], BackendError>;
    /// Read-only VM call at tip state (`eth_call`).
    fn call(
        &self,
        address: &str,
        calldata: Vec<u8>,
        gas_limit: u64,
    ) -> Result<ExecutionResult, BackendError>;
    /// Canonical state witness of a block (`sc_getWitness`).
    fn witness(&self, height: u64) -> Result<StateWitness, BackendError>;
    /// Subscribe to node events for `eth_subscribe`.
    fn subscribe_events(&self) -> mpsc::Receiver<ChainEvent>;
    /// Fixed gas price (Stage 5 fee market is not active).
    fn gas_price(&self) -> u64;

    /// On-chain SCIP signaling status. Default = honest "not available"
    /// for backends that do not track governance (tests/mocks).
    fn scip_status(&self, _scip_id: u32) -> Option<ScipStatus> {
        None
    }

    /// Tail-emission phase and deterministic reward forecast. Default =
    /// honest "not available" for backends without chain state (mocks).
    fn emission_info(&self, _height: u64) -> Option<EmissionInfo> {
        None
    }

    /// S4-core-P04 (devnet only): instantly craft `blocks` empty blocks.
    ///
    /// The default is an honest `Unsupported` — every regular node backend
    /// stays a pure read bridge plus signed-tx relay. Only a local devnet
    /// (regtest `chain_id = 3`, `devnet_enabled`) overrides this.
    fn devnet_mine(&self, _blocks: u64) -> Result<Vec<Block>, BackendError> {
        Err(BackendError::Unsupported(
            "instant mining is only available on a local devnet (chain_id 3)".into(),
        ))
    }

    /// S5-core-P04: admit a sealed carrier into the encrypted mempool
    /// (`sc_sendSealedTransaction`). Pre-decryption validation only. Default =
    /// honest "unavailable" for backends without an encrypted pool.
    fn submit_sealed(
        &self,
        _sealed: strangecoin_core::types::SealedTx,
    ) -> Result<[u8; 32], BackendError> {
        Err(BackendError::Unsupported(
            "encrypted mempool is not available on this backend".into(),
        ))
    }

    /// S5-core-P04: look up a pending sealed envelope by commitment.
    fn sealed_envelope(&self, _txid: &[u8; 32]) -> Option<strangecoin_core::types::SealedTx> {
        None
    }

    /// S5-core-P04: trace a sealed transaction's status by ciphertext-txid.
    fn sealed_status(&self, _sealed_txid: &[u8; 32]) -> Option<SealedStatus> {
        None
    }

    /// S5-core-P05: admit a UserOperation into the isolated pool. Default =
    /// honest "unavailable" for backends without AA state.
    fn submit_user_op(
        &self,
        _op: strangecoin_core::aa::UserOperation,
    ) -> Result<[u8; 32], BackendError> {
        Err(BackendError::Unsupported(
            "UserOperation pool is not available on this backend".into(),
        ))
    }

    /// S5-core-P05: pending UserOperation by hash (`eth_getUserOperationByHash`).
    fn user_op_by_hash(&self, _hash: &[u8; 32]) -> Option<strangecoin_core::aa::UserOperation> {
        None
    }

    /// S5-core-P05: tip-only UserOperation receipt (no fabricated logs/gas).
    fn user_op_receipt(&self, _hash: &[u8; 32]) -> Option<Receipt> {
        None
    }

    /// S5-core-P05: deterministic UserOp pool view (`sc_getUserOpPool`).
    fn user_op_pool_entries(&self) -> Vec<strangecoin_core::aa::UserOperation> {
        Vec::new()
    }

    /// S5-core-P07: real validator deposits with honest `pos_active: false`.
    /// Default = honest "not available" for backends without staking state.
    fn validator_set(&self) -> Option<ValidatorSetInfo> {
        None
    }

    /// S5-core-P07: a single recorded deposit (`sc_getDeposit`).
    fn validator_deposit(&self, _validator: &str) -> Option<ValidatorDepositView> {
        None
    }

    /// S5-ui-P02 (ADR-0024 Amendment G): node-local `[paymaster]` policy plus
    /// optional per-agent on-chain deposit / height-window quota. Default =
    /// honest "not available" for backends without paymaster wiring.
    fn paymaster_policy(&self, _agent: Option<&str>) -> Option<PaymasterPolicyView> {
        None
    }
}

/// S5-core-P04 lifecycle status of a sealed transaction, derived from the
/// chain and the local pool (never fabricated).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedStatus {
    pub sealed_txid: [u8; 32],
    /// `pending_pool` (carrier in the encrypted pool), `sealed_pending`
    /// (carrier included, waiting for `H + N`), `revealed` (reveal included,
    /// inner executed), `sealed_invalid` (reveal failed; inner not executed)
    /// or `reveal_queued` (reveal ready in the local pool).
    pub state: String,
    pub sealed_height: Option<u64>,
    pub reveal_height: Option<u64>,
    pub gas_used: Option<u64>,
}

/// Deterministic in-memory [`ChainBackend`] for protocol tests and fuzzing.
/// Not for production: no validation, no real VM, no RocksDB.
pub struct MockChainBackend {
    pub chain: Vec<Block>,
    pub accounts: std::collections::HashMap<String, AccountState>,
    pub confirmed: Vec<ConfirmedTx>,
    pub receipts: Vec<Receipt>,
    pub mempool: Vec<Transaction>,
    pub codes: std::collections::HashMap<String, Vec<u8>>,
    pub storage: std::collections::HashMap<(String, [u8; 32]), [u8; 32]>,
    pub witnesses: std::collections::HashMap<u64, StateWitness>,
    pub submitted: std::sync::Mutex<Vec<[u8; 32]>>,
    /// Gas price returned by `eth_gasPrice` (fixed until Stage 5).
    pub price: u64,
    /// S5-ui-P02: deterministic UserOp pool and tip receipts for tests.
    pub user_ops: Vec<strangecoin_core::aa::UserOperation>,
    pub user_op_receipts: std::collections::HashMap<[u8; 32], Receipt>,
    pub paymaster: Option<PaymasterPolicyView>,
    event_tx: broadcast::Sender<ChainEvent>,
}

impl Default for MockChainBackend {
    fn default() -> Self {
        let (event_tx, _) = broadcast::channel(64);
        MockChainBackend {
            chain: Vec::new(),
            accounts: std::collections::HashMap::new(),
            confirmed: Vec::new(),
            receipts: Vec::new(),
            mempool: Vec::new(),
            codes: std::collections::HashMap::new(),
            storage: std::collections::HashMap::new(),
            witnesses: std::collections::HashMap::new(),
            submitted: std::sync::Mutex::new(Vec::new()),
            price: 0,
            user_ops: Vec::new(),
            user_op_receipts: std::collections::HashMap::new(),
            paymaster: None,
            event_tx,
        }
    }
}

impl MockChainBackend {
    /// Emit a deterministic chain event to all current subscriptions.
    pub fn emit(&self, event: ChainEvent) {
        let _ = self.event_tx.send(event);
    }
}

impl ChainBackend for MockChainBackend {
    fn chain_id(&self) -> u32 {
        1337
    }

    fn tip_height(&self) -> Option<u64> {
        self.chain.iter().map(|b| b.index).max()
    }

    fn block_by_height(&self, height: u64) -> Option<Block> {
        self.chain.iter().find(|b| b.index == height).cloned()
    }

    fn block_by_hash(&self, hash_hex: &str) -> Option<Block> {
        self.chain
            .iter()
            .find(|b| {
                b.hash
                    .eq_ignore_ascii_case(hash_hex.trim_start_matches("0x"))
            })
            .cloned()
    }

    fn get_balance(&self, address: &str) -> u64 {
        self.accounts.get(address).map(|a| a.balance()).unwrap_or(0)
    }

    fn get_nonce(&self, address: &str) -> u64 {
        self.accounts.get(address).map(|a| a.nonce()).unwrap_or(0)
    }

    fn get_account(&self, address: &str) -> Option<AccountState> {
        self.accounts.get(address).cloned()
    }

    fn get_code(&self, address: &str) -> Option<Vec<u8>> {
        self.codes.get(address).cloned()
    }

    fn get_storage_at(&self, address: &str, slot: &[u8; 32]) -> Option<[u8; 32]> {
        self.storage.get(&(address.to_string(), *slot)).copied()
    }

    fn confirmed_tx(&self, txid: &[u8; 32]) -> Option<ConfirmedTx> {
        self.confirmed
            .iter()
            .find(|entry| strangecoin_core::serialize::txid(&entry.tx) == *txid)
            .cloned()
    }

    fn pending_tx(&self, txid: &[u8; 32]) -> Option<Transaction> {
        self.mempool
            .iter()
            .find(|tx| strangecoin_core::serialize::txid(tx) == *txid)
            .cloned()
    }

    fn tip_receipt(&self, txid: &[u8; 32]) -> Option<Receipt> {
        self.receipts.iter().find(|r| r.txid == *txid).cloned()
    }

    fn tip_receipts(&self) -> Vec<Receipt> {
        self.receipts.clone()
    }

    fn mempool_entries(&self) -> Vec<Transaction> {
        let mut entries = self.mempool.clone();
        entries.sort_by_key(|tx| {
            (
                tx.sender().to_string(),
                tx.nonce(),
                hex::encode(strangecoin_core::serialize::txid(tx)),
            )
        });
        entries
    }

    fn submit_tx(&self, tx: Transaction) -> Result<[u8; 32], BackendError> {
        let id = strangecoin_core::serialize::txid(&tx);
        self.submitted
            .lock()
            .map_err(|_| BackendError::Internal("poisoned submitted lock".into()))?
            .push(id);
        Ok(id)
    }

    fn call(
        &self,
        address: &str,
        _calldata: Vec<u8>,
        _gas_limit: u64,
    ) -> Result<ExecutionResult, BackendError> {
        if !self.accounts.contains_key(address) {
            return Err(BackendError::NotFound(format!("no account `{address}`")));
        }
        Ok(ExecutionResult {
            gas_used: 0,
            logs: Vec::new(),
            status: strangecoin_core::vm::TxStatus::Success,
            return_data: Vec::new(),
            storage_overlay: Default::default(),
            value_transfers: Vec::new(),
        })
    }

    fn witness(&self, height: u64) -> Result<StateWitness, BackendError> {
        self.witnesses
            .get(&height)
            .cloned()
            .ok_or_else(|| BackendError::NotFound(format!("no witness at height {height}")))
    }

    fn subscribe_events(&self) -> mpsc::Receiver<ChainEvent> {
        let (tx, rx) = mpsc::channel(64);
        let mut source = self.event_tx.subscribe();
        tokio::spawn(async move {
            while let Ok(event) = source.recv().await {
                if tx.send(event).await.is_err() {
                    break;
                }
            }
        });
        rx
    }

    fn gas_price(&self) -> u64 {
        self.price
    }

    fn validator_set(&self) -> Option<ValidatorSetInfo> {
        Some(ValidatorSetInfo {
            pos_active: false,
            scip_id: 7,
            activated: false,
            activation_height: None,
            validators: strangecoin_core::economics::staking::validator_set(&self.accounts)
                .into_iter()
                .map(|d| ValidatorDepositView {
                    validator: d.validator,
                    amount: d.amount,
                })
                .collect(),
        })
    }

    fn validator_deposit(&self, validator: &str) -> Option<ValidatorDepositView> {
        let amount = strangecoin_core::economics::staking::deposit_of(&self.accounts, validator);
        (amount > 0).then(|| ValidatorDepositView {
            validator: validator.to_string(),
            amount,
        })
    }

    fn user_op_by_hash(&self, hash: &[u8; 32]) -> Option<strangecoin_core::aa::UserOperation> {
        self.user_ops.iter().find(|op| &op.hash() == hash).cloned()
    }

    fn user_op_receipt(&self, hash: &[u8; 32]) -> Option<Receipt> {
        self.user_op_receipts.get(hash).cloned()
    }

    fn user_op_pool_entries(&self) -> Vec<strangecoin_core::aa::UserOperation> {
        self.user_ops.clone()
    }

    fn paymaster_policy(&self, agent: Option<&str>) -> Option<PaymasterPolicyView> {
        let mut view = self.paymaster.clone()?;
        view.agent = agent.map(str::to_string);
        if agent.is_some() {
            view.agent_deposit = view.agent_deposit.or(Some(0));
            view.quota_used = view.quota_used.or(Some(0));
        }
        Some(view)
    }
}
