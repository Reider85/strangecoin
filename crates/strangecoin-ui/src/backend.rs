//! Wallet / node data-source seam (UI-P03 + UI-P04, ADR-0031 Amendments C/D).
//!
//! The screen layer must not depend on the node monolith (that would invert
//! the strangler direction). `WalletBackend`, `DashboardBackend` and
//! `TxDetailBackend` are implemented in the node's `src/api/` module over
//! `BlockchainFacade` / `PeerManager`; deterministic mocks are used by UI unit
//! tests, the a11y gate and the gallery.
//!
//! Method names mirror the Stage-4 JSON-RPC seam (`eth_getBalance`,
//! `eth_getTransactionByHash`, `eth_call`, `eth_sendTransaction`,
//! `agent_signAndSubmitBatch`) without requiring an HTTP client in the UI
//! crate. `estimate_fee` mirrors `agent_estimateTaskCost`: with S5-core-P03
//! both quote the real EIP-1559 base fee + suggested tip (zero before SCIP-3
//! activation); `submit_batch` fails closed until AI-P04 replaces the mock.

use std::fmt;

use crate::fee::{FeeQuote, FEE_HISTORY_BLOCKS};

#[cfg(test)]
use std::sync::Arc;

/// Hex-encoded 32-byte transaction id (`0x` + 64 hex chars).
pub type TxHash = String;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WalletError {
    InvalidAddress(String),
    InvalidAmount(String),
    NotFound(String),
    Rejected(String),
    NotImplemented(&'static str),
    Backend(String),
}

impl fmt::Display for WalletError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidAddress(msg) => write!(f, "invalid address: {msg}"),
            Self::InvalidAmount(msg) => write!(f, "invalid amount: {msg}"),
            Self::NotFound(msg) => write!(f, "not found: {msg}"),
            Self::Rejected(msg) => write!(f, "rejected: {msg}"),
            Self::NotImplemented(what) => write!(f, "{what} is not implemented yet"),
            Self::Backend(msg) => write!(f, "backend error: {msg}"),
        }
    }
}

impl std::error::Error for WalletError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxStatus {
    Success,
    Pending,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxRecord {
    pub txid: TxHash,
    pub kind: String,
    pub from: String,
    pub to: Option<String>,
    pub amount: u64,
    pub fee: u64,
    pub status: TxStatus,
    pub height: Option<u64>,
    pub timestamp: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbiMethod {
    pub name: String,
    pub inputs: Vec<String>,
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractRecord {
    pub address: String,
    pub name: String,
    pub abi: String,
    pub methods: Vec<AbiMethod>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchCall {
    pub to: String,
    pub amount: u64,
    pub calldata: Vec<u8>,
}

/// Backend contract used by every wallet screen tab.
///
/// All methods are synchronous: egui's `App::update` is synchronous and the
/// in-process adapter performs point-gets on the storage engine. Network
/// clients can wrap a blocking JSON-RPC client behind the same trait.
pub trait WalletBackend: Send + Sync {
    fn wallet_address(&self) -> String;
    fn validate_address(&self, address: &str) -> bool;

    /// `eth_getBalance`
    fn get_balance(&self, address: &str) -> Result<u64, WalletError>;

    /// `agent_estimateTaskCost` / `eth_gasPrice` seam (S5-ui-P01). Honest zero
    /// before SCIP-3 activation; mocks keep the inactive default.
    fn fee_quote(&self) -> FeeQuote {
        FeeQuote::inactive()
    }

    /// Deterministic standard unit price (`base_fee + p50 tip`).
    fn estimate_fee(&self) -> u64 {
        self.fee_quote().presets.standard
    }

    /// Recent transactions involving `address`, newest first.
    fn recent_transactions(
        &self,
        address: &str,
        limit: usize,
    ) -> Result<Vec<TxRecord>, WalletError>;

    /// `eth_getTransactionByHash`
    fn get_transaction(&self, txid: &str) -> Result<Option<TxRecord>, WalletError>;

    fn deployed_contracts(&self) -> Result<Vec<ContractRecord>, WalletError>;

    /// `eth_call` — read-only VM execution, never mutates state.
    fn call_contract(
        &self,
        address: &str,
        method: &str,
        args: &[String],
    ) -> Result<Vec<u8>, WalletError>;

    /// `eth_sendTransaction` — transfer; the adapter owns the signing key.
    fn submit_transaction(&self, to: &str, amount: u64, fee: u64) -> Result<TxHash, WalletError>;

    /// EIP-1559 transfer with explicit `max_fee_per_gas` and
    /// `max_priority_fee_per_gas`. Default keeps the legacy single-fee surface.
    fn submit_transaction_with_fee(
        &self,
        to: &str,
        amount: u64,
        max_fee: u64,
        tip: u64,
    ) -> Result<TxHash, WalletError> {
        let _ = tip;
        self.submit_transaction(to, amount, max_fee)
    }

    /// Contract write (`eth_sendTransaction` with calldata).
    fn submit_call(
        &self,
        to: &str,
        method: &str,
        args: &[String],
        value: u64,
    ) -> Result<TxHash, WalletError>;

    /// `agent_signAndSubmitBatch`. Explicitly unavailable until AI-P04.
    fn submit_batch(&self, _calls: &[BatchCall]) -> Result<Vec<TxHash>, WalletError> {
        Err(WalletError::NotImplemented(
            "batch send (agent_signAndSubmitBatch) is available after AI-P04",
        ))
    }
}

/// Deterministic in-memory backend for UI tests, snapshots and the gallery.
pub struct MockWalletBackend {
    address: String,
    balance: u64,
    transactions: Vec<TxRecord>,
    contracts: Vec<ContractRecord>,
    last_error: Option<WalletError>,
    next_txid: u64,
}

impl MockWalletBackend {
    pub fn new(address: impl Into<String>) -> Self {
        Self {
            address: address.into(),
            balance: 1000,
            transactions: Vec::new(),
            contracts: Vec::new(),
            last_error: None,
            next_txid: 1,
        }
    }

    pub fn with_balance(mut self, balance: u64) -> Self {
        self.balance = balance;
        self
    }

    pub fn with_transactions(mut self, transactions: Vec<TxRecord>) -> Self {
        self.transactions = transactions;
        self
    }

    pub fn with_contracts(mut self, contracts: Vec<ContractRecord>) -> Self {
        self.contracts = contracts;
        self
    }

    pub fn with_error(mut self, error: WalletError) -> Self {
        self.last_error = Some(error);
        self
    }

    pub fn transactions(&self) -> &[TxRecord] {
        &self.transactions
    }
}

impl WalletBackend for MockWalletBackend {
    fn wallet_address(&self) -> String {
        self.address.clone()
    }

    fn validate_address(&self, address: &str) -> bool {
        !address.trim().is_empty()
    }

    fn get_balance(&self, _address: &str) -> Result<u64, WalletError> {
        if let Some(err) = &self.last_error {
            return Err(err.clone());
        }
        Ok(self.balance)
    }

    fn recent_transactions(
        &self,
        _address: &str,
        limit: usize,
    ) -> Result<Vec<TxRecord>, WalletError> {
        Ok(self.transactions.iter().take(limit).cloned().collect())
    }

    fn get_transaction(&self, txid: &str) -> Result<Option<TxRecord>, WalletError> {
        Ok(self.transactions.iter().find(|tx| tx.txid == txid).cloned())
    }

    fn deployed_contracts(&self) -> Result<Vec<ContractRecord>, WalletError> {
        Ok(self.contracts.clone())
    }

    fn call_contract(
        &self,
        _address: &str,
        _method: &str,
        _args: &[String],
    ) -> Result<Vec<u8>, WalletError> {
        Ok(Vec::new())
    }

    fn submit_transaction(
        &self,
        _to: &str,
        _amount: u64,
        _fee: u64,
    ) -> Result<TxHash, WalletError> {
        if let Some(err) = &self.last_error {
            return Err(err.clone());
        }
        Ok(format!("0x{:064x}", self.next_txid))
    }

    fn submit_call(
        &self,
        _to: &str,
        _method: &str,
        _args: &[String],
        _value: u64,
    ) -> Result<TxHash, WalletError> {
        Ok(format!("0x{:064x}", self.next_txid))
    }
}

// ---------------------------------------------------------------------------
// UI-P04: node dashboard + transaction detail data-source seams.
// ---------------------------------------------------------------------------

/// One row of the Peers panel (ADR-0022 scoring bands are rendered by the
/// screen, not by the backend).
#[derive(Debug, Clone, PartialEq)]
pub struct PeerRow {
    pub node_id: String,
    pub addr: String,
    pub latency_ms: u64,
    pub score: f32,
    pub direction: String,
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncStatus {
    pub current_height: u64,
    pub tip_height: u64,
    /// Integer percentage (0..=100) — no floating-point rounding in state.
    pub sync_percent: u64,
    pub headers_queue: usize,
    pub blocks_queue: usize,
    /// `idle` / `headers-first` / `blocks` / `catch-up`.
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MempoolRow {
    pub txid: String,
    pub sender: String,
    pub receiver: String,
    pub amount: u64,
    pub fee: u64,
    pub gas: u64,
    pub rbf_conflict: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FeeBreakdown {
    pub max_fee_per_gas: u64,
    pub max_priority_fee_per_gas: u64,
    pub base_fee_per_gas: u64,
    pub effective_gas_price: u64,
    pub gas_used: u64,
    pub burned_fee: u64,
    pub miner_tip: u64,
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockRow {
    pub height: u64,
    pub hash: String,
    pub tx_count: usize,
    pub gas_used: u64,
    pub gas_limit: u64,
    pub gas_target: u64,
    pub base_fee_per_gas: u64,
    /// `receipts` for the tip when real receipts exist, else `reservations`.
    pub gas_source: &'static str,
    pub miner: String,
    pub timestamp: u64,
    /// Header + tx list for the block detail modal.
    pub txids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DashboardSnapshot {
    pub peers: Vec<PeerRow>,
    pub sync: SyncStatus,
    pub mempool: Vec<MempoolRow>,
    /// Authoritative mempool size (rows are capped to the top 10).
    pub mempool_count: usize,
    pub blocks: Vec<BlockRow>,
    pub total_fee: u64,
    /// Live fee-market quote (inactive/zero before SCIP-3 activation).
    pub fee_quote: FeeQuote,
    /// Presets window size (≤ `FEE_HISTORY_BLOCKS`).
    pub fee_history_blocks: usize,
}

/// Pull-based seam: the launcher calls `snapshot()` once per rendered frame.
/// It stays synchronous because egui's `App::update` is synchronous and the
/// in-process adapter reads node state through point-gets / lock-free clones.
pub trait DashboardBackend: Send + Sync {
    fn snapshot(&self) -> DashboardSnapshot;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxEventLog {
    pub address: String,
    pub topics: Vec<String>,
    pub data: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxOverview {
    pub txid: String,
    pub kind: String,
    pub from: String,
    pub to: String,
    pub amount: u64,
    pub fee: u64,
    pub gas_used: u64,
    pub status: TxStatus,
    pub block_height: Option<u64>,
    pub timestamp: u64,
    pub input: String,
    /// Burn/tip decomposition (ADR-0039, invariant #20); `available=false`
    /// when no tip receipt exists or SCIP-3 is not active.
    pub fee_breakdown: FeeBreakdown,
    /// Paymaster address decoded from a real EntryPoint bundle; `None` when
    /// the transaction is unsponsored (S5-ui-P02 / ADR-0024 Amendment G).
    pub sponsor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxReceipt {
    pub status: TxStatus,
    pub gas_used: u64,
    pub gas_limit: u64,
    pub logs: Vec<TxEventLog>,
    pub revert_reason: Option<String>,
    /// Receipts are derived and only retained for the tip block (ADR-0024).
    /// `false` means "unavailable", never fabricated.
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WitnessProof {
    pub pre_state_root: String,
    pub account_proofs: Vec<String>,
    pub storage_proofs: Vec<String>,
    /// Hex encoding of the canonical `StateWitness` wire codec (S3-P11).
    pub raw: String,
    /// A witness is block-level; `false` means none could be reconstructed.
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxDetailData {
    pub overview: Option<TxOverview>,
    pub receipt: Option<TxReceipt>,
    pub witness: Option<WitnessProof>,
    pub events: Vec<TxEventLog>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxVerifyResult {
    pub verified: bool,
    pub message: String,
    /// The proof is built on demand (O(height) replay) and returned with the
    /// verification result — never eagerly on screen open.
    pub witness: Option<WitnessProof>,
}

/// Transaction audit seam. `verify` is lazy: the screen only calls it after
/// an explicit button press because witness reconstruction is an O(height)
/// replay (S3-P11 documented limitation).
pub trait TxDetailBackend: Send + Sync {
    fn load(&self, txid: &str) -> Result<TxDetailData, WalletError>;
    fn verify(&self, txid: &str) -> Result<TxVerifyResult, WalletError>;
}

/// Deterministic dashboard fixture (no wall clock, no RNG).
pub struct MockDashboardBackend {
    snapshot: DashboardSnapshot,
}

impl MockDashboardBackend {
    pub fn new() -> Self {
        Self {
            snapshot: DashboardSnapshot {
                peers: vec![
                    PeerRow {
                        node_id: "peer-a".to_string(),
                        addr: "127.0.0.1:8333".to_string(),
                        latency_ms: 12,
                        score: 0.82,
                        direction: "outbound".to_string(),
                        capabilities: vec!["Noise".to_string(), "Erlay".to_string()],
                    },
                    PeerRow {
                        node_id: "peer-b".to_string(),
                        addr: "127.0.0.1:8334".to_string(),
                        latency_ms: 320,
                        score: 0.35,
                        direction: "inbound".to_string(),
                        capabilities: vec!["Noise".to_string()],
                    },
                    PeerRow {
                        node_id: "peer-c".to_string(),
                        addr: "127.0.0.1:8335".to_string(),
                        latency_ms: 900,
                        score: 0.05,
                        direction: "inbound".to_string(),
                        capabilities: Vec::new(),
                    },
                ],
                sync: SyncStatus {
                    current_height: 42,
                    tip_height: 42,
                    sync_percent: 100,
                    headers_queue: 0,
                    blocks_queue: 0,
                    state: "idle".to_string(),
                },
                mempool: vec![
                    MempoolRow {
                        txid: "0x0000000000000000000000000000000000000000000000000000000000000001"
                            .to_string(),
                        sender: "sc1sender".to_string(),
                        receiver: "sc1receiver".to_string(),
                        amount: 100,
                        fee: 7,
                        gas: 21000,
                        rbf_conflict: true,
                    },
                    MempoolRow {
                        txid: "0x0000000000000000000000000000000000000000000000000000000000000002"
                            .to_string(),
                        sender: "sc1sender".to_string(),
                        receiver: "sc1receiver".to_string(),
                        amount: 50,
                        fee: 3,
                        gas: 21000,
                        rbf_conflict: false,
                    },
                ],
                mempool_count: 2,
                blocks: (0..10)
                    .map(|index| BlockRow {
                        height: 42 - index,
                        hash: format!("block-{:02}", 42 - index),
                        tx_count: 2,
                        gas_used: 42000,
                        gas_limit: 1_000_000,
                        gas_target: 500_000,
                        base_fee_per_gas: 512,
                        gas_source: "reservations",
                        miner: "sc1miner".to_string(),
                        timestamp: 1_700_000_000 + (42 - index) * 60,
                        txids: vec![format!("0x{:064x}", 42 - index)],
                    })
                    .collect(),
                total_fee: 10,
                fee_quote: FeeQuote::from_tips(512, vec![2, 4, 6, 10], true),
                fee_history_blocks: FEE_HISTORY_BLOCKS,
            },
        }
    }

    pub fn with_snapshot(mut self, snapshot: DashboardSnapshot) -> Self {
        self.snapshot = snapshot;
        self
    }
}

impl Default for MockDashboardBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl DashboardBackend for MockDashboardBackend {
    fn snapshot(&self) -> DashboardSnapshot {
        self.snapshot.clone()
    }
}

/// Deterministic transaction-detail fixture for the a11y gate and gallery.
pub struct MockTxDetailBackend {
    data: Vec<TxDetailData>,
    verify_result: TxVerifyResult,
}

impl MockTxDetailBackend {
    pub fn new() -> Self {
        let txid = "0x0000000000000000000000000000000000000000000000000000000000000001";
        Self {
            data: vec![TxDetailData {
                overview: Some(TxOverview {
                    txid: txid.to_string(),
                    kind: "transfer".to_string(),
                    from: "sc1sender".to_string(),
                    to: "sc1receiver".to_string(),
                    amount: 100,
                    fee: 7,
                    gas_used: 21000,
                    status: TxStatus::Success,
                    block_height: Some(42),
                    timestamp: 1_700_000_000,
                    input: "0x".to_string(),
                    fee_breakdown: FeeBreakdown {
                        max_fee_per_gas: 516,
                        max_priority_fee_per_gas: 4,
                        base_fee_per_gas: 512,
                        effective_gas_price: 516,
                        gas_used: 21000,
                        burned_fee: 10_752_000,
                        miner_tip: 84_000,
                        available: true,
                    },
                    sponsor: None,
                }),
                receipt: Some(TxReceipt {
                    status: TxStatus::Success,
                    gas_used: 21000,
                    gas_limit: 30000,
                    logs: vec![TxEventLog {
                        address: "sc1contract".to_string(),
                        topics: vec!["0x01".to_string()],
                        data: "0xdeadbeef".to_string(),
                    }],
                    revert_reason: None,
                    available: true,
                }),
                witness: Some(WitnessProof {
                    pre_state_root: "0x00".to_string(),
                    account_proofs: vec!["0xabcd".to_string()],
                    storage_proofs: vec!["0xef01".to_string()],
                    raw: "0x00".to_string(),
                    available: true,
                }),
                events: vec![TxEventLog {
                    address: "sc1contract".to_string(),
                    topics: vec!["0x01".to_string()],
                    data: "0xdeadbeef".to_string(),
                }],
            }],
            verify_result: TxVerifyResult {
                verified: true,
                message: "verified".to_string(),
                witness: None,
            },
        }
    }

    pub fn with_data(mut self, data: Vec<TxDetailData>) -> Self {
        self.data = data;
        self
    }

    pub fn with_verify_result(mut self, result: TxVerifyResult) -> Self {
        self.verify_result = result;
        self
    }
}

impl Default for MockTxDetailBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl TxDetailBackend for MockTxDetailBackend {
    fn load(&self, txid: &str) -> Result<TxDetailData, WalletError> {
        self.data
            .iter()
            .find(|data| {
                data.overview
                    .as_ref()
                    .is_some_and(|overview| overview.txid == txid)
            })
            .cloned()
            .ok_or_else(|| WalletError::NotFound(txid.to_string()))
    }

    fn verify(&self, txid: &str) -> Result<TxVerifyResult, WalletError> {
        self.load(txid)?;
        Ok(self.verify_result.clone())
    }
}

// ---------------------------------------------------------------------------
// UI-P05: agent activity + operator settings data-source seams.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActivityEventType {
    AcpNegotiate,
    AcpTask,
    AcpSettle,
    AcpRevoke,
    BatchedTx,
    SponsorTx,
    Transfer,
}

impl ActivityEventType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AcpNegotiate => "ACP_NEGOTIATE",
            Self::AcpTask => "ACP_TASK",
            Self::AcpSettle => "ACP_SETTLE",
            Self::AcpRevoke => "ACP_REVOKE",
            Self::BatchedTx => "batched_tx",
            Self::SponsorTx => "sponsor_tx",
            Self::Transfer => "transfer",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityRecord {
    pub id: String,
    pub timestamp: u64,
    pub agent_address: String,
    pub event_type: ActivityEventType,
    pub details: String,
    pub txid: Option<String>,
    pub acp_message: Option<String>,
    /// `false` means the row is an explicit unavailable marker (indexer unavailable);
    /// sponsor rows are live since S5-core-P06 / ADR-0032.
    pub available: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActivityFilterSpec {
    pub agent_address: Option<String>,
    pub event_types: Vec<ActivityEventType>,
    pub from: Option<u64>,
    pub to: Option<u64>,
}

/// Pull-based seam mirroring `agent_getActivity`. Sorted newest-first by the
/// adapter; the screen never sorts timestamps itself.
pub trait AgentActivityBackend: Send + Sync {
    fn activities(&self) -> Result<Vec<ActivityRecord>, WalletError>;
}

pub struct MockAgentActivityBackend {
    activities: Vec<ActivityRecord>,
}

impl MockAgentActivityBackend {
    pub fn new() -> Self {
        let mut activities: Vec<ActivityRecord> = [
            (1, ActivityEventType::AcpNegotiate, true),
            (2, ActivityEventType::AcpTask, true),
            (3, ActivityEventType::AcpSettle, true),
            (4, ActivityEventType::AcpRevoke, true),
            (5, ActivityEventType::BatchedTx, true),
            (6, ActivityEventType::SponsorTx, true),
            (7, ActivityEventType::Transfer, true),
        ]
        .into_iter()
        .map(|(index, event_type, available)| ActivityRecord {
            id: format!("activity-{index:02}"),
            timestamp: 1_700_000_000 + index * 60,
            agent_address: format!("sc1agent{index}"),
            event_type,
            details: format!("{} #{index}", event_type.as_str()),
            txid: if available {
                Some(format!("0x{index:064x}"))
            } else {
                None
            },
            acp_message: None,
            available,
        })
        .collect();
        activities.reverse();
        Self { activities }
    }

    pub fn with_activities(mut self, activities: Vec<ActivityRecord>) -> Self {
        self.activities = activities;
        self
    }
}

impl Default for MockAgentActivityBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl AgentActivityBackend for MockAgentActivityBackend {
    fn activities(&self) -> Result<Vec<ActivityRecord>, WalletError> {
        Ok(self.activities.clone())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkSettings {
    pub listen_addr: String,
    pub seeds: Vec<String>,
    pub max_peers: u32,
    pub network_id: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SettingsPeerRow {
    pub node_id: String,
    pub addr: String,
    pub score: f32,
    pub banned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeystoreEntry {
    pub label: String,
    pub address: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeystoreSettings {
    pub operator: Vec<KeystoreEntry>,
    pub agents: Vec<KeystoreEntry>,
    /// `false` while ADR-0028 keystore isolation is design-only.
    pub available: bool,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigSettings {
    pub raw: String,
    pub validation: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpSettings {
    pub enabled: bool,
    pub transport: String,
    pub http_listen: String,
    pub clients: Vec<String>,
    pub available: bool,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpSessionRow {
    pub agent_a: String,
    pub agent_b: String,
    pub escrow_txid: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpSettings {
    pub enabled: bool,
    pub sessions: Vec<AcpSessionRow>,
    pub available: bool,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SettingsSnapshot {
    pub network: NetworkSettings,
    pub peers: Vec<SettingsPeerRow>,
    pub keystore: KeystoreSettings,
    pub config: ConfigSettings,
    pub mcp: McpSettings,
    pub acp: AcpSettings,
}

/// Operator surface. Mutating methods fail closed by default: a mock or a
/// read-only adapter must never report a successful ban/save/toggle.
pub trait SettingsBackend: Send + Sync {
    fn snapshot(&self) -> SettingsSnapshot;

    fn validate_config(&self, _raw: &str) -> Result<(), String> {
        Err("config validation is not available".to_string())
    }

    fn save_config(&self, raw: &str) -> Result<(), String> {
        self.validate_config(raw)
    }

    fn set_peer_ban(&self, _node_id: &str, _banned: bool) -> Result<(), String> {
        Err("peer ban control is not available".to_string())
    }

    fn add_seed(&self, _addr: &str) -> Result<(), String> {
        Err("seed management is not available".to_string())
    }

    fn set_mcp_enabled(&self, _enabled: bool) -> Result<(), String> {
        Err("MCP toggle is not available at runtime".to_string())
    }

    fn set_acp_enabled(&self, _enabled: bool) -> Result<(), String> {
        Err("ACP toggle is not available at runtime".to_string())
    }
}

pub struct MockSettingsBackend {
    snapshot: SettingsSnapshot,
}

impl MockSettingsBackend {
    pub fn new() -> Self {
        Self {
            snapshot: SettingsSnapshot {
                network: NetworkSettings {
                    listen_addr: "127.0.0.1:8333".to_string(),
                    seeds: vec!["seed.example:8333".to_string()],
                    max_peers: 32,
                    network_id: "main".to_string(),
                },
                peers: vec![
                    SettingsPeerRow {
                        node_id: "peer-a".to_string(),
                        addr: "127.0.0.1:8334".to_string(),
                        score: 0.82,
                        banned: false,
                    },
                    SettingsPeerRow {
                        node_id: "peer-b".to_string(),
                        addr: "127.0.0.1:8335".to_string(),
                        score: 0.05,
                        banned: true,
                    },
                ],
                keystore: KeystoreSettings {
                    operator: vec![KeystoreEntry {
                        label: "operator".to_string(),
                        address: "sc1operator".to_string(),
                        kind: "secp256k1".to_string(),
                    }],
                    agents: vec![KeystoreEntry {
                        label: "agent-1".to_string(),
                        address: "sc1agent1".to_string(),
                        kind: "session".to_string(),
                    }],
                    available: true,
                    note: String::new(),
                },
                config: ConfigSettings {
                    raw: "[network]\nnetwork_id = \"main\"\n".to_string(),
                    validation: String::new(),
                },
                mcp: McpSettings {
                    enabled: false,
                    transport: "stdio".to_string(),
                    http_listen: "127.0.0.1:8080".to_string(),
                    clients: Vec::new(),
                    available: false,
                    note: "no connected-client registry".to_string(),
                },
                acp: AcpSettings {
                    enabled: false,
                    sessions: Vec::new(),
                    available: false,
                    note: "no live session registry".to_string(),
                },
            },
        }
    }

    pub fn with_snapshot(mut self, snapshot: SettingsSnapshot) -> Self {
        self.snapshot = snapshot;
        self
    }
}

impl Default for MockSettingsBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingsBackend for MockSettingsBackend {
    fn snapshot(&self) -> SettingsSnapshot {
        self.snapshot.clone()
    }
}

// ---------------------------------------------------------------------------
// S5-ui-P02 (ADR-0036 Amendment G): Account Abstraction UX data-source seam.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionKeyRecord {
    pub id: String,
    pub label: String,
    /// Allowed target address (or `0x08` EntryPoint).
    pub target: String,
    /// Allowed 4-byte method selector (hex, without `0x`).
    pub method: String,
    /// Inclusive height window start.
    pub created_height: u64,
    /// Inclusive height-based TTL (never a wall-clock timestamp).
    pub valid_until_height: u64,
    pub revoked: bool,
    /// On-chain txid of the create/revoke call, when submitted.
    pub txid: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryGuardian {
    pub address: String,
    pub approved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryState {
    pub guardians: Vec<RecoveryGuardian>,
    pub threshold: u32,
    pub approvals: u32,
    /// `false` means no guardian/recovery contract is configured — never
    /// fabricate a recovery flow.
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserOpLifecycleRow {
    pub hash: String,
    /// `submitted` / `pooled` / `bundled` / `included` / `rejected`.
    pub state: &'static str,
    pub height: u64,
    pub sender: Option<String>,
    pub reason: Option<String>,
    pub sponsor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymasterQuotaView {
    pub available: bool,
    pub contract: String,
    pub enabled: bool,
    pub deposit_floor: u64,
    pub quota_window_blocks: u64,
    pub per_agent_quota: u64,
    pub quota_used: u64,
    pub deposit: Option<u64>,
}

/// Pull/mutate seam for AA UX. Session keys are wallet-side delegations backed
/// by real contract calls on the node adapter; no protocol-level registry is
/// assumed. Every unavailable branch returns a typed error, never fake state.
pub trait AaBackend: Send + Sync {
    fn session_keys(&self, height: u64) -> Result<Vec<SessionKeyRecord>, WalletError>;
    fn create_session_key(
        &self,
        target: &str,
        method: &str,
        ttl_blocks: u64,
    ) -> Result<SessionKeyRecord, WalletError>;
    fn use_session_key(
        &self,
        id: &str,
        target: &str,
        method: &str,
        height: u64,
    ) -> Result<String, WalletError>;
    fn revoke_session_key(&self, id: &str) -> Result<String, WalletError>;
    fn recovery_state(&self) -> Result<RecoveryState, WalletError>;
    fn submit_recovery(
        &self,
        new_owner: &str,
        approvals: &[(String, String)],
    ) -> Result<String, WalletError>;
    fn userop_lifecycle(&self) -> Result<Vec<UserOpLifecycleRow>, WalletError>;
    fn paymaster(&self, agent: &str) -> Result<PaymasterQuotaView, WalletError>;
}

/// Deterministic mock AA backend for UI unit tests, a11y probes and gallery.
pub struct MockAaBackend {
    height: u64,
    keys: Vec<SessionKeyRecord>,
    next_key: u64,
    recovery: RecoveryState,
    lifecycle: Vec<UserOpLifecycleRow>,
    paymaster: PaymasterQuotaView,
}

impl MockAaBackend {
    pub fn new() -> Self {
        Self {
            height: 100,
            keys: vec![SessionKeyRecord {
                id: "sk-01".into(),
                label: "agent-01".into(),
                target: "0x08".into(),
                method: "a9059cbb".into(),
                created_height: 90,
                valid_until_height: 200,
                revoked: false,
                txid: Some(format!("0x{:064x}", 1)),
            }],
            next_key: 2,
            recovery: RecoveryState {
                guardians: vec![
                    RecoveryGuardian {
                        address: "sc1guardian1".into(),
                        approved: true,
                    },
                    RecoveryGuardian {
                        address: "sc1guardian2".into(),
                        approved: true,
                    },
                    RecoveryGuardian {
                        address: "sc1guardian3".into(),
                        approved: false,
                    },
                ],
                threshold: 2,
                approvals: 2,
                available: true,
            },
            lifecycle: vec![
                UserOpLifecycleRow {
                    hash: format!("0x{:064x}", 11),
                    state: "submitted",
                    height: 98,
                    sender: Some("sc1agent".into()),
                    reason: None,
                    sponsor: Some("sc1paymaster".into()),
                },
                UserOpLifecycleRow {
                    hash: format!("0x{:064x}", 11),
                    state: "pooled",
                    height: 98,
                    sender: Some("sc1agent".into()),
                    reason: None,
                    sponsor: Some("sc1paymaster".into()),
                },
                UserOpLifecycleRow {
                    hash: format!("0x{:064x}", 12),
                    state: "rejected",
                    height: 99,
                    sender: Some("sc1agent".into()),
                    reason: Some("QuotaExceeded".into()),
                    sponsor: None,
                },
            ],
            paymaster: PaymasterQuotaView {
                available: true,
                contract: "sc1paymaster".into(),
                enabled: true,
                deposit_floor: 1_000,
                quota_window_blocks: 2_016,
                per_agent_quota: 10,
                quota_used: 2,
                deposit: Some(5_000),
            },
        }
    }

    pub fn with_height(mut self, height: u64) -> Self {
        self.height = height;
        self
    }
}

impl Default for MockAaBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl AaBackend for MockAaBackend {
    fn session_keys(&self, height: u64) -> Result<Vec<SessionKeyRecord>, WalletError> {
        Ok(self
            .keys
            .iter()
            .filter(|key| crate::aa::session_key_active(key, height))
            .cloned()
            .collect())
    }

    fn create_session_key(
        &self,
        target: &str,
        method: &str,
        ttl_blocks: u64,
    ) -> Result<SessionKeyRecord, WalletError> {
        if ttl_blocks == 0 || method.len() != 8 || hex::decode(method).is_err() {
            return Err(WalletError::Rejected(
                "session key needs a 4-byte selector and positive height TTL".into(),
            ));
        }
        Ok(SessionKeyRecord {
            id: format!("sk-{:02}", self.next_key),
            label: format!("session-{}", self.next_key),
            target: target.to_string(),
            method: method.to_ascii_lowercase(),
            created_height: self.height,
            valid_until_height: self.height.saturating_add(ttl_blocks),
            revoked: false,
            txid: Some(format!("0x{:064x}", self.next_key)),
        })
    }

    fn use_session_key(
        &self,
        id: &str,
        target: &str,
        method: &str,
        height: u64,
    ) -> Result<String, WalletError> {
        let key = self
            .keys
            .iter()
            .find(|key| key.id == id)
            .ok_or_else(|| WalletError::NotFound(id.to_string()))?;
        if !crate::aa::session_key_scope_ok(key, target, method, height) {
            return Err(WalletError::Rejected("session key out of scope".into()));
        }
        Ok(format!("0x{:064x}", height))
    }

    fn revoke_session_key(&self, id: &str) -> Result<String, WalletError> {
        if !self.keys.iter().any(|key| key.id == id) {
            return Err(WalletError::NotFound(id.to_string()));
        }
        Ok(format!("0x{:064x}", self.next_key))
    }

    fn recovery_state(&self) -> Result<RecoveryState, WalletError> {
        Ok(self.recovery.clone())
    }

    fn submit_recovery(
        &self,
        new_owner: &str,
        approvals: &[(String, String)],
    ) -> Result<String, WalletError> {
        if new_owner.is_empty() || !self.recovery.available {
            return Err(WalletError::Rejected("recovery is unavailable".into()));
        }
        let count = approvals
            .iter()
            .filter(|(guardian, _)| {
                self.recovery
                    .guardians
                    .iter()
                    .any(|g| g.address == *guardian)
            })
            .count() as u32;
        if count < self.recovery.threshold {
            return Err(WalletError::Rejected("guardian threshold not met".into()));
        }
        Ok(format!("0x{:064x}", self.next_key))
    }

    fn userop_lifecycle(&self) -> Result<Vec<UserOpLifecycleRow>, WalletError> {
        Ok(self.lifecycle.clone())
    }

    fn paymaster(&self, _agent: &str) -> Result<PaymasterQuotaView, WalletError> {
        Ok(self.paymaster.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_backend_is_deterministic_and_fails_batch_closed() {
        let backend = MockWalletBackend::new("sc1test");
        assert_eq!(backend.wallet_address(), "sc1test");
        assert_eq!(backend.get_balance("sc1test"), Ok(1000));
        assert_eq!(backend.estimate_fee(), 0);
        assert!(backend
            .submit_batch(&[])
            .unwrap_err()
            .to_string()
            .contains("AI-P04"));
    }

    #[test]
    fn shared_backend_type_erasure_works() {
        let backend: Arc<dyn WalletBackend> = Arc::new(MockWalletBackend::new("sc1test"));
        assert!(backend.validate_address("sc1test"));
        assert_eq!(
            backend.submit_transaction("sc1other", 1, 0).unwrap().len(),
            66
        );
    }

    #[test]
    fn dashboard_mock_is_deterministic_and_sorted_by_peer_id() {
        let backend: Arc<dyn DashboardBackend> = Arc::new(MockDashboardBackend::new());
        let first = backend.snapshot();
        let second = backend.snapshot();
        assert_eq!(first, second);
        assert_eq!(first.peers.len(), 3);
        assert_eq!(first.blocks.len(), 10);
        assert!(first.peers.windows(2).all(|w| w[0].node_id < w[1].node_id));
    }

    #[test]
    fn tx_detail_mock_is_deterministic_and_fails_closed_for_unknown_tx() {
        let backend: Arc<dyn TxDetailBackend> = Arc::new(MockTxDetailBackend::new());
        let txid = "0x0000000000000000000000000000000000000000000000000000000000000001";
        assert_eq!(backend.load(txid).unwrap(), backend.load(txid).unwrap());
        assert!(backend.verify(txid).unwrap().verified);
        assert!(matches!(
            backend.load("unknown"),
            Err(WalletError::NotFound(_))
        ));
        assert!(backend.verify("unknown").is_err());
    }

    #[test]
    fn agent_activity_mock_is_deterministic_and_sponsor_is_live() {
        let backend: Arc<dyn AgentActivityBackend> = Arc::new(MockAgentActivityBackend::new());
        let first = backend.activities().unwrap();
        assert_eq!(first, backend.activities().unwrap());
        assert_eq!(first.len(), 7);
        assert!(first.windows(2).all(|w| w[0].timestamp >= w[1].timestamp));
        // ADR-0032: the sponsor row is live data, never an unavailable marker.
        assert!(first.iter().all(|row| row.available));
        assert!(first
            .iter()
            .any(|row| row.event_type == ActivityEventType::SponsorTx && row.txid.is_some()));
    }

    #[test]
    fn settings_mock_is_deterministic_and_mutations_fail_closed() {
        let backend: Arc<dyn SettingsBackend> = Arc::new(MockSettingsBackend::new());
        assert_eq!(backend.snapshot(), backend.snapshot());
        let snapshot = backend.snapshot();
        assert!(snapshot
            .peers
            .windows(2)
            .all(|w| w[0].node_id < w[1].node_id));
        assert!(backend.save_config("[network]\n").is_err());
        assert!(backend.set_peer_ban("peer-a", true).is_err());
        assert!(backend.add_seed("seed.example:8333").is_err());
        assert!(backend.set_mcp_enabled(true).is_err());
        assert!(backend.set_acp_enabled(true).is_err());
    }

    #[test]
    fn aa_mock_is_deterministic_and_enforces_scope() {
        let backend: Arc<dyn AaBackend> = Arc::new(MockAaBackend::new());
        assert_eq!(
            backend.session_keys(100).unwrap(),
            backend.session_keys(100).unwrap()
        );
        assert!(backend.session_keys(201).unwrap().is_empty());
        assert!(backend
            .use_session_key("sk-01", "0x08", "a9059cbb", 100)
            .is_ok());
        assert!(backend
            .use_session_key("sk-01", "0x07", "a9059cbb", 100)
            .is_err());
        assert_eq!(
            backend.recovery_state().unwrap(),
            backend.recovery_state().unwrap()
        );
        assert_eq!(backend.userop_lifecycle().unwrap().len(), 3);
        assert!(backend.paymaster("sc1agent").unwrap().available);
    }
}
