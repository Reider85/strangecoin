//! Deterministic JSON shapes of the explorer REST surface.
//!
//! Structs (not ad-hoc maps) keep field order stable across runs, so two
//! identical requests produce byte-identical responses (invariant #23).

use serde::Serialize;
use serde_json::Value;

/// Deterministic cursor page. `next_cursor = null` means the end of the scan.
#[derive(Debug, Clone, Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
    pub limit: usize,
    /// True when a configured scan/limit bound stopped the page early.
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BlockSummary {
    pub height: u64,
    pub hash: String,
    pub parent_hash: String,
    pub timestamp: u64,
    pub tx_count: usize,
    pub state_root: String,
    pub transactions_root: String,
    pub size: u64,
    pub gas_used: u64,
    pub gas_limit: u64,
    pub gas_target: u64,
    pub base_fee_per_gas: u64,
    /// `receipts` only for the tip when real tip receipts exist; otherwise
    /// `reservations` (sum of `tx_gas_limit`, ADR-0024 Amendment F).
    pub gas_source: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct TxSummary {
    pub txid: String,
    pub height: u64,
    pub index: u32,
    /// `transfer` / `create` / `call` / `sealed` / `reveal` / `validator_deposit`.
    pub kind: &'static str,
    pub from: String,
    /// `null` for contract creation.
    pub to: Option<String>,
    pub value: u64,
    pub nonce: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TipReceipt {
    pub status: &'static str,
    pub gas_used: u64,
    pub log_count: usize,
}

/// Deterministic burn/tip split of one transaction (ADR-0039 §4, invariant #20).
#[derive(Debug, Clone, Serialize)]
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

#[derive(Debug, Clone, Serialize)]
pub struct FeePresets {
    pub low: u64,
    pub standard: u64,
    pub high: u64,
    pub base_fee_per_gas: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RewardSplit {
    pub burned: u64,
    pub miner: u64,
}

/// Deterministic fee-market projection over the last ≤16 blocks.
#[derive(Debug, Clone, Serialize)]
pub struct FeeView {
    pub active: bool,
    pub oldest_block: Option<u64>,
    pub base_fee_per_gas: Vec<u64>,
    pub gas_used_ratio: Vec<String>,
    pub reward: Vec<Vec<u64>>,
    pub presets: FeePresets,
    pub burn_total: u64,
    pub reward_split: RewardSplit,
    pub window_blocks: usize,
    pub source: &'static str,
}

/// Deterministic result of a read-only `eth_call` proxy (BF-S4-P01). The VM
/// frame is the same one used by `eth_call`/MCP; only `return_data` is returned
/// by the JSON-RPC surface, but the explorer also exposes the deterministic
/// gas/status projection of the same `ExecutionResult`.
#[derive(Debug, Clone, Serialize)]
pub struct CallView {
    /// `0x`-prefixed hex return data.
    pub return_data: String,
    pub gas_used: u64,
    /// `success` / `reverted` / `out_of_gas` / `failed`.
    pub status: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct TxDetail {
    pub txid: String,
    /// `null` for a mempool transaction.
    pub height: Option<u64>,
    pub index: Option<u32>,
    pub block_hash: Option<String>,
    pub kind: &'static str,
    pub from: String,
    pub to: Option<String>,
    pub value: u64,
    pub nonce: u64,
    pub input: String,
    pub gas_limit: u64,
    /// Tip-only by ADR-0024; `null` for historical/pending transactions.
    pub receipt: Option<TipReceipt>,
    /// Explicit honesty flag — never fabricate a historical receipt.
    pub receipt_available: bool,
    /// Burn/tip decomposition; `available=false` without a real tip receipt.
    pub fee_breakdown: FeeBreakdown,
    /// Sponsor badge derived from EntryPoint `0x08` bundle paymaster data
    /// (S5-ui-P02 / ADR-0024 Amendment G); `null` when unsponsored.
    pub sponsor: Option<SponsorBadge>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SponsorBadge {
    pub sponsored: bool,
    pub paymaster: Option<String>,
    pub op_hash: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UserOpView {
    pub hash: String,
    pub sender: Option<String>,
    pub nonce: Option<u64>,
    pub max_fee_per_gas: u64,
    pub max_priority_fee_per_gas: u64,
    /// `submitted` / `pooled` / `bundled` / `included` / `rejected`.
    pub state: &'static str,
    pub height: u64,
    pub reason: Option<String>,
    /// Paymaster address decoded from `paymaster_and_data`, never fabricated.
    pub sponsor: Option<String>,
    pub receipt_available: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct UserOpsView {
    pub items: Vec<UserOpView>,
    pub next_cursor: Option<u64>,
    pub limit: usize,
    /// `"pool+lifecycle"` when a live lifecycle digest is wired, otherwise
    /// `"pool-only"`.
    pub source: &'static str,
    /// True only when lifecycle history covers the requested range.
    pub historical_available: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct UserOpDetail {
    pub hash: String,
    pub pool: Option<UserOpView>,
    pub lifecycle: Vec<UserOpView>,
    pub receipt: Option<TipReceipt>,
    pub sponsor: Option<SponsorBadge>,
    pub historical_available: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PaymasterView {
    pub address: String,
    pub contract: Option<String>,
    pub enabled: bool,
    pub deposit_floor: u64,
    pub quota_window_blocks: u64,
    pub per_agent_quota: u64,
    pub agent: Option<String>,
    pub agent_deposit: Option<u64>,
    pub quota_used: Option<u64>,
    pub policy_available: bool,
    pub deposit_available: bool,
    pub quota_available: bool,
    /// `"chain+config"`, `"config-only"` or `"unavailable"`.
    pub source: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScanInfo {
    pub max_blocks: u64,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AddressView {
    pub address: String,
    pub balance: u64,
    pub nonce: u64,
    /// `eoa` / `contract` / `unknown`.
    pub account_type: &'static str,
    pub chain_id: u64,
    pub txs: Vec<TxSummary>,
    /// Bounded scan: no address index exists until S4-core-P07.
    pub scan: ScanInfo,
    pub address_index_available: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContractView {
    pub address: String,
    pub code_size: usize,
    pub code_hash: Option<String>,
    pub storage_root: Option<String>,
    /// JSON ABI (Stage 1.5) is tooling-side, not persisted on chain.
    pub abi: Option<Value>,
    pub abi_available: bool,
    pub source_verified: bool,
    pub verification_available: bool,
    /// Unified schema marker: always `"unavailable"` (no on-chain ABI or
    /// verifier result is persisted). Never `null`, never fabricated.
    pub verification: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct EventView {
    pub address: String,
    pub topics: Vec<String>,
    pub data: String,
    pub block_number: u64,
    pub tx_hash: String,
    pub log_index: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct EventsView {
    pub items: Vec<EventView>,
    pub next_cursor: Option<String>,
    pub limit: usize,
    /// True only when the requested range is fully covered by the source.
    /// Always false for the `tip-only` source.
    pub historical_available: bool,
    /// True when the requested range extends beyond the source's coverage.
    pub truncated: bool,
    /// Oldest height the source can serve; `null` for an empty source.
    pub available_from: Option<u64>,
    /// `"index"` (live indexer) or `"tip-only"` (tip receipts fallback).
    pub source: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchHit {
    /// `tx` / `block` / `address`.
    pub kind: &'static str,
    pub id: String,
    /// SPA deep link, e.g. `/tx/0x…`.
    pub url: String,
    /// Present for block hits.
    pub height: Option<u64>,
    /// Address hits are existence-checked via the O(1) account lookup, but
    /// their transaction history still comes from a bounded scan.
    pub scan_truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchResponse {
    pub query: String,
    pub hit: Option<SearchHit>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HealthView {
    pub status: &'static str,
    pub version: &'static str,
    pub chain_id: u64,
    pub tip: Option<u64>,
}
