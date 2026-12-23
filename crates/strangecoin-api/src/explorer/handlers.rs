//! GET handlers. Every function is a pure projection of `ChainBackend`
//! reads — no clock, no RNG, no write path.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::Json;
use serde_json::Value;
use strangecoin_core::aa::{decode_bundle, paymaster_address, user_op_hash, UserOperation};
use strangecoin_core::economics::fee_market::{
    decompose_fee, effective_gas_price, tx_gas_limit, FEE_HISTORY_BLOCKS,
    FEE_MARKET_CONSENSUS_VERSION,
};
use strangecoin_core::serialize::{serialize_block, txid};
use strangecoin_core::types::{Account, Block, Transaction};
use strangecoin_core::vm::{Receipt, TxStatus, BLOCK_GAS_LIMIT};

use super::types::*;
use super::{
    ApiError, ApiResult, ExplorerConfig, ExplorerState, UserOpLifecycleRow, HARD_MAX_LIMIT,
    MAX_CALL_DATA_BYTES,
};
use crate::backend::BackendError;
use crate::event_index::{EventQuery, IndexedLog};

type Params = HashMap<String, String>;

fn parse_limit(params: &Params, config: &ExplorerConfig) -> ApiResult<usize> {
    let raw = params.get("limit");
    let limit = match raw {
        None => config.max_limit,
        Some(value) => value.parse::<usize>().map_err(|_| {
            ApiError::bad_request(format!("limit must be a positive integer, got {value}"))
        })?,
    };
    if limit == 0 {
        return Err(ApiError::bad_request("limit must be positive"));
    }
    Ok(limit.min(config.max_limit).min(HARD_MAX_LIMIT))
}

fn parse_u64_param(params: &Params, name: &str) -> ApiResult<Option<u64>> {
    match params.get(name) {
        None => Ok(None),
        Some(value) => value
            .parse::<u64>()
            .map(Some)
            .map_err(|_| ApiError::bad_request(format!("{name} must be a u64, got {value}"))),
    }
}

fn decode_hash(value: &str) -> ApiResult<[u8; 32]> {
    let bytes = hex::decode(value.strip_prefix("0x").unwrap_or(value))
        .map_err(|err| ApiError::bad_request(format!("bad 32-byte hash: {err}")))?;
    bytes
        .as_slice()
        .try_into()
        .map_err(|_| ApiError::bad_request("hash must be 32 bytes"))
}

fn hex_data(bytes: &[u8]) -> String {
    format!("0x{}", hex::encode(bytes))
}

fn quantity_u64(value: &Value) -> u64 {
    let raw = value.as_str().unwrap_or("0x0");
    let raw = raw.strip_prefix("0x").unwrap_or(raw);
    u64::from_str_radix(raw, 16).unwrap_or(0)
}

fn block_summary(block: &Block, tip_receipts: &[Receipt]) -> BlockSummary {
    let (gas_used, gas_source) = if !tip_receipts.is_empty() {
        (tip_receipts.iter().map(|r| r.gas_used).sum(), "receipts")
    } else {
        (
            block
                .transactions
                .iter()
                .filter(|tx| !tx.is_coinbase())
                .map(tx_gas_limit)
                .sum(),
            "reservations",
        )
    };
    BlockSummary {
        height: block.index,
        hash: format!("0x{}", block.hash),
        parent_hash: format!("0x{}", block.previous_hash),
        timestamp: block.timestamp,
        tx_count: block.transactions.len(),
        state_root: hex_data(&block.state_root),
        transactions_root: hex_data(&block.tx_root),
        size: serialize_block(block).len() as u64,
        gas_used,
        gas_limit: BLOCK_GAS_LIMIT,
        gas_target: (BLOCK_GAS_LIMIT / 2).max(1),
        base_fee_per_gas: block.base_fee_per_gas,
        gas_source,
    }
}

fn fee_breakdown(
    tx: &Transaction,
    base_fee_per_gas: u64,
    receipt: &Receipt,
    active: bool,
) -> FeeBreakdown {
    let effective_gas_price = effective_gas_price(tx, base_fee_per_gas);
    let gas_used = receipt.gas_used;
    let total_fees = if tx.is_coinbase() {
        0
    } else {
        effective_gas_price.saturating_mul(gas_used)
    };
    let (burned_fee, miner_tip) = decompose_fee(total_fees, base_fee_per_gas, gas_used);
    FeeBreakdown {
        max_fee_per_gas: tx.max_fee_per_gas(),
        max_priority_fee_per_gas: tx.max_priority_fee_per_gas(),
        base_fee_per_gas,
        effective_gas_price,
        gas_used,
        burned_fee,
        miner_tip,
        available: active,
    }
}

fn tx_kind(tx: &Transaction) -> &'static str {
    match tx {
        Transaction::Transfer(_) => "transfer",
        Transaction::Create(_) => "create",
        Transaction::Call(_) => "call",
        Transaction::Sealed(_) => "sealed",
        Transaction::Reveal(_) => "reveal",
        Transaction::ValidatorDeposit(_) => "validator_deposit",
    }
}

fn tx_summary(tx: &Transaction, height: u64, index: u32) -> TxSummary {
    TxSummary {
        txid: hex_data(&txid(tx)),
        height,
        index,
        kind: tx_kind(tx),
        from: tx.sender().to_string(),
        to: tx.receiver().map(str::to_string),
        value: tx.value(),
        nonce: tx.nonce(),
    }
}

fn tx_input(tx: &Transaction) -> String {
    match tx {
        Transaction::Transfer(_) => "0x".into(),
        Transaction::Create(create) => {
            hex_data(&[create.init_code.clone(), create.init_args.clone()].concat())
        }
        Transaction::Call(call) => hex_data(&call.data),
        Transaction::Sealed(sealed) => hex_data(&sealed.ciphertext),
        Transaction::Reveal(reveal) => hex_data(&reveal.plaintext),
        Transaction::ValidatorDeposit(_) => "0x".into(),
    }
}

fn status_str(status: TxStatus) -> &'static str {
    match status {
        TxStatus::Success => "success",
        TxStatus::Reverted => "reverted",
        TxStatus::OutOfGas => "out_of_gas",
        TxStatus::Failed => "failed",
        // S5-core-P04 (ADR-0040 §4): honest sealed-path statuses.
        TxStatus::SealedPending => "sealed_pending",
        TxStatus::SealedInvalid => "sealed_invalid",
    }
}

/// Gas quantity for the read-only call proxy. Mirrors `eth_call`: an optional
/// `0x` prefix, at most 16 hex digits, radix 16, default `BLOCK_GAS_LIMIT`.
fn parse_gas_param(params: &Params) -> ApiResult<u64> {
    match params.get("gas") {
        None => Ok(BLOCK_GAS_LIMIT),
        Some(value) => {
            let raw = value.strip_prefix("0x").unwrap_or(value);
            if raw.is_empty() || raw.len() > 16 {
                return Err(ApiError::bad_request("gas must be a u64 quantity"));
            }
            u64::from_str_radix(raw, 16)
                .map_err(|_| ApiError::bad_request("gas must be a u64 quantity"))
        }
    }
}

fn backend_error(err: BackendError) -> ApiError {
    match err {
        BackendError::NotFound(message) => ApiError::not_found(message),
        BackendError::Rejected(message) | BackendError::Internal(message) => {
            ApiError::internal(message)
        }
        BackendError::Unsupported(message) => ApiError::internal(message),
    }
}

fn indexed_event(log: IndexedLog) -> EventView {
    EventView {
        address: log.address,
        topics: log.topics,
        data: log.data,
        block_number: log.height,
        tx_hash: log.tx_hash,
        log_index: log.log_index as usize,
    }
}

/// `GET /api/v1/blocks?cursor=<height>&limit=<n>` — descending height pages.
pub async fn blocks(
    State(state): State<ExplorerState>,
    Query(params): Query<Params>,
) -> ApiResult<Json<Page<BlockSummary>>> {
    let config = Arc::clone(&state.config);
    let limit = parse_limit(&params, &config)?;
    let tip = state.backend.tip_height().unwrap_or(0);
    let mut height = parse_u64_param(&params, "cursor")?.unwrap_or(tip);
    if height > tip {
        return Err(ApiError::bad_request("cursor is above the chain tip"));
    }
    let tip_receipts = state.backend.tip_receipts();
    let mut items = Vec::with_capacity(limit);
    let mut scanned = 0u64;
    while items.len() < limit && scanned < config.scan_blocks {
        if let Some(block) = state.backend.block_by_height(height) {
            let receipts: &[Receipt] = if height == tip { &tip_receipts } else { &[] };
            items.push(block_summary(&block, receipts));
        }
        if height == 0 {
            break;
        }
        height -= 1;
        scanned += 1;
    }
    let has_more = height > 0 && state.backend.block_by_height(height).is_some();
    let truncated = scanned >= config.scan_blocks && height > 0;
    Ok(Json(Page {
        items,
        next_cursor: has_more.then(|| height.to_string()),
        limit,
        truncated,
    }))
}

/// `GET /api/v1/blocks/{height_or_hash}/txs?cursor=<index>&limit=<n>`.
pub async fn block_transactions(
    State(state): State<ExplorerState>,
    Path(height_or_hash): Path<String>,
    Query(params): Query<Params>,
) -> ApiResult<Json<Page<TxSummary>>> {
    let config = Arc::clone(&state.config);
    let limit = parse_limit(&params, &config)?;
    let block = if height_or_hash.chars().all(|c| c.is_ascii_digit()) {
        let height = height_or_hash
            .parse::<u64>()
            .map_err(|_| ApiError::bad_request("invalid block height"))?;
        state.backend.block_by_height(height)
    } else if height_or_hash.len() == 64 || height_or_hash.starts_with("0x") {
        state.backend.block_by_hash(&height_or_hash)
    } else {
        return Err(ApiError::bad_request(
            "block selector must be a height or a 32-byte hash",
        ));
    };
    let Some(block) = block else {
        return Err(ApiError::not_found("block not found"));
    };
    let skip = parse_u64_param(&params, "cursor")?.unwrap_or(0) as usize;
    let items = block
        .transactions
        .iter()
        .enumerate()
        .skip(skip)
        .take(limit)
        .map(|(index, tx)| tx_summary(tx, block.index, index as u32))
        .collect::<Vec<_>>();
    let remaining = block.transactions.len().saturating_sub(skip + items.len());
    let next_cursor = (remaining > 0).then(|| (skip + items.len()).to_string());
    Ok(Json(Page {
        items,
        next_cursor,
        limit,
        truncated: remaining > 0,
    }))
}

/// `GET /api/v1/txs/{txid}` — O(1) confirmed tx lookup, then mempool.
pub async fn transaction(
    State(state): State<ExplorerState>,
    Path(txid_hex): Path<String>,
) -> ApiResult<Json<TxDetail>> {
    let id = decode_hash(&txid_hex)?;
    let tip = state.backend.tip_height().unwrap_or(0);
    let (tx, height, index, block_hash) = if let Some(entry) = state.backend.confirmed_tx(&id) {
        let hash = state
            .backend
            .block_by_height(entry.height)
            .map(|block| format!("0x{}", block.hash));
        (entry.tx, Some(entry.height), Some(entry.index), hash)
    } else if let Some(pending) = state.backend.pending_tx(&id) {
        (pending, None, None, None)
    } else {
        return Err(ApiError::not_found("transaction not found"));
    };
    let raw_receipt = state
        .backend
        .tip_receipt(&id)
        .filter(|_| height == Some(tip));
    let block = height.and_then(|h| state.backend.block_by_height(h));
    let active = block
        .as_ref()
        .is_some_and(|b| b.consensus_version >= FEE_MARKET_CONSENSUS_VERSION);
    let breakdown = match (&raw_receipt, &block) {
        (Some(receipt), Some(block)) => fee_breakdown(&tx, block.base_fee_per_gas, receipt, active),
        _ => FeeBreakdown {
            max_fee_per_gas: tx.max_fee_per_gas(),
            max_priority_fee_per_gas: tx.max_priority_fee_per_gas(),
            base_fee_per_gas: 0,
            effective_gas_price: 0,
            gas_used: 0,
            burned_fee: 0,
            miner_tip: 0,
            available: false,
        },
    };
    let receipt_available = raw_receipt.is_some();
    let receipt = raw_receipt.map(|r| TipReceipt {
        status: status_str(r.status),
        gas_used: r.gas_used,
        log_count: r.logs.len(),
    });
    Ok(Json(TxDetail {
        txid: hex_data(&id),
        height,
        index,
        block_hash,
        kind: tx_kind(&tx),
        from: tx.sender().to_string(),
        to: tx.receiver().map(str::to_string),
        value: tx.value(),
        nonce: tx.nonce(),
        input: tx_input(&tx),
        gas_limit: tx_gas_limit(&tx),
        receipt,
        receipt_available,
        fee_breakdown: breakdown,
        sponsor: sponsor_from_tx(&tx),
    }))
}

/// Derive a sponsor badge from real EntryPoint `0x08` bundle calldata
/// (S5-ui-P02 / ADR-0024 Amendment G). Never fabricates a badge.
fn sponsor_from_tx(tx: &Transaction) -> Option<SponsorBadge> {
    let Transaction::Call(call) = tx else {
        return None;
    };
    if call.to != "0x08" {
        return None;
    }
    let ops = decode_bundle(&call.data).ok()?;
    let (op, paymaster) = ops
        .iter()
        .find_map(|op| paymaster_address(op).map(|paymaster| (op, paymaster)))?;
    Some(SponsorBadge {
        sponsored: true,
        paymaster: Some(paymaster),
        op_hash: Some(format!("0x{}", hex::encode(user_op_hash(op)))),
    })
}

fn enrich_lifecycle_row(state: &ExplorerState, row: &UserOpLifecycleRow) -> UserOpView {
    let id = decode_hash(&row.hash).ok();
    let op = id.and_then(|bytes| state.backend.user_op_by_hash(&bytes));
    UserOpView {
        hash: row.hash.clone(),
        sender: row
            .sender
            .clone()
            .or_else(|| op.as_ref().map(|o| o.sender.clone())),
        nonce: row.nonce.or_else(|| op.as_ref().map(|o| o.nonce)),
        max_fee_per_gas: op.as_ref().map(|o| o.max_fee_per_gas).unwrap_or(0),
        max_priority_fee_per_gas: op.as_ref().map(|o| o.max_priority_fee_per_gas).unwrap_or(0),
        state: row.state,
        height: row.height,
        reason: row.reason.clone(),
        sponsor: op.as_ref().and_then(paymaster_address),
        receipt_available: id
            .and_then(|bytes| state.backend.user_op_receipt(&bytes))
            .is_some(),
    }
}

fn lifecycle_snapshot(state: &ExplorerState) -> Vec<UserOpLifecycleRow> {
    state
        .lifecycle
        .lock()
        .map(|rows| rows.clone())
        .unwrap_or_default()
}

/// `GET /api/v1/userops?cursor=&limit=` — pooled UserOps plus bounded lifecycle
/// digest (S5-ui-P02 / ADR-0024 Amendment G).
pub async fn userops(
    State(state): State<ExplorerState>,
    Query(params): Query<Params>,
) -> ApiResult<Json<UserOpsView>> {
    let limit = parse_limit(&params, &state.config)?;
    let cursor = parse_u64_param(&params, "cursor")?.unwrap_or(0);
    let tip = state.backend.tip_height().unwrap_or(0);
    let lifecycle = lifecycle_snapshot(&state);
    let mut rows: BTreeMap<(String, &'static str, u64, Option<String>), UserOpView> =
        BTreeMap::new();
    for row in &lifecycle {
        let view = enrich_lifecycle_row(&state, row);
        rows.insert(
            (
                view.hash.clone(),
                view.state,
                view.height,
                view.reason.clone(),
            ),
            view,
        );
    }
    let mut pooled: Vec<UserOpView> = state
        .backend
        .user_op_pool_entries()
        .iter()
        .map(|op| user_op_view(op, "pooled", tip, None, &state))
        .collect();
    pooled.sort_by(|a, b| a.hash.cmp(&b.hash));
    for view in pooled {
        let key = (
            view.hash.clone(),
            view.state,
            view.height,
            view.reason.clone(),
        );
        rows.entry(key).or_insert(view);
    }
    let mut items: Vec<UserOpView> = rows.into_values().collect();
    items.sort_by(|a, b| {
        b.height
            .cmp(&a.height)
            .then_with(|| a.hash.cmp(&b.hash))
            .then_with(|| a.state.cmp(&b.state))
    });
    let start = (cursor as usize).min(items.len());
    let end = start.saturating_add(limit).min(items.len());
    let page = items[start..end].to_vec();
    let next_cursor = (end < items.len()).then_some(end as u64);
    Ok(Json(UserOpsView {
        items: page,
        next_cursor,
        limit,
        source: if lifecycle.is_empty() {
            "pool-only"
        } else {
            "pool+lifecycle"
        },
        historical_available: !lifecycle.is_empty(),
    }))
}

fn user_op_view(
    op: &UserOperation,
    state: &'static str,
    height: u64,
    reason: Option<String>,
    backend: &ExplorerState,
) -> UserOpView {
    let bytes = user_op_hash(op);
    UserOpView {
        hash: hex_data(&bytes),
        sender: Some(op.sender.clone()),
        nonce: Some(op.nonce),
        max_fee_per_gas: op.max_fee_per_gas,
        max_priority_fee_per_gas: op.max_priority_fee_per_gas,
        state,
        height,
        reason,
        sponsor: paymaster_address(op),
        receipt_available: backend.backend.user_op_receipt(&bytes).is_some(),
    }
}

/// `GET /api/v1/userops/{hash}` — one UserOperation's pool entry, lifecycle and
/// tip-only receipt (S5-ui-P02 / ADR-0024 Amendment G).
pub async fn userop_detail(
    State(state): State<ExplorerState>,
    Path(hash_hex): Path<String>,
) -> ApiResult<Json<UserOpDetail>> {
    let id = decode_hash(&hash_hex)?;
    let normalized = hex_data(&id);
    let tip = state.backend.tip_height().unwrap_or(0);
    let pool = state
        .backend
        .user_op_by_hash(&id)
        .map(|op| user_op_view(&op, "pooled", tip, None, &state));
    let lifecycle: Vec<UserOpView> = lifecycle_snapshot(&state)
        .iter()
        .filter(|row| row.hash.eq_ignore_ascii_case(&normalized))
        .map(|row| enrich_lifecycle_row(&state, row))
        .collect();
    let raw_receipt = state.backend.user_op_receipt(&id);
    let receipt = raw_receipt.as_ref().map(|r| TipReceipt {
        status: status_str(r.status),
        gas_used: r.gas_used,
        log_count: r.logs.len(),
    });
    if pool.is_none() && lifecycle.is_empty() && raw_receipt.is_none() {
        return Err(ApiError::not_found("user operation not found"));
    }
    let sponsor = pool.as_ref().and_then(|view| {
        view.sponsor.as_ref().map(|paymaster| SponsorBadge {
            sponsored: true,
            paymaster: Some(paymaster.clone()),
            op_hash: Some(view.hash.clone()),
        })
    });
    let historical_available = !lifecycle.is_empty();
    Ok(Json(UserOpDetail {
        hash: normalized,
        pool,
        lifecycle,
        receipt,
        sponsor,
        historical_available,
    }))
}

/// `GET /api/v1/paymaster/{address}?agent=` — chain deposit and node-local
/// policy/quota with explicit availability flags (ADR-0024 Amendment G).
pub async fn paymaster(
    State(state): State<ExplorerState>,
    Path(address): Path<String>,
    Query(params): Query<Params>,
) -> ApiResult<Json<PaymasterView>> {
    let agent = params
        .get("agent")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let Some(policy) = state.backend.paymaster_policy(agent.as_deref()) else {
        return Ok(Json(PaymasterView {
            address,
            contract: None,
            enabled: false,
            deposit_floor: 0,
            quota_window_blocks: 0,
            per_agent_quota: 0,
            agent,
            agent_deposit: None,
            quota_used: None,
            policy_available: false,
            deposit_available: false,
            quota_available: false,
            source: "unavailable",
        }));
    };
    let source = if policy.agent_deposit.is_some() {
        "chain+config"
    } else {
        "config-only"
    };
    Ok(Json(PaymasterView {
        address,
        contract: Some(policy.contract),
        enabled: policy.enabled,
        deposit_floor: policy.deposit_floor,
        quota_window_blocks: policy.quota_window_blocks,
        per_agent_quota: policy.per_agent_quota,
        agent: policy.agent,
        agent_deposit: policy.agent_deposit,
        quota_used: policy.quota_used,
        policy_available: true,
        deposit_available: policy.agent_deposit.is_some(),
        quota_available: policy.quota_used.is_some(),
        source,
    }))
}

/// `GET /api/v1/fees` — EIP-1559 history, deterministic presets and burn/tip
/// split (ADR-0024 Amendment F, ADR-0036 Amendment F). Presets are exact
/// percentiles of the tip block's `eth_feeHistory` reward row; no prediction.
pub async fn fees(State(state): State<ExplorerState>) -> ApiResult<Json<FeeView>> {
    let history = crate::eth::fee_history(
        state.backend.as_ref(),
        FEE_HISTORY_BLOCKS as u64,
        &[25, 50, 75],
    );
    let tip = state.backend.tip_height().unwrap_or(0);
    let active = state
        .backend
        .block_by_height(tip)
        .is_some_and(|b| b.consensus_version >= FEE_MARKET_CONSENSUS_VERSION);
    let oldest_block = history.get("oldestBlock").map(|value| quantity_u64(value));
    let base_fee_per_gas: Vec<u64> = history
        .get("baseFeePerGas")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().map(|value| quantity_u64(value)).collect())
        .unwrap_or_default();
    let gas_used_ratio: Vec<String> = history
        .get("gasUsedRatio")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|v| v.as_str().unwrap_or("0.0000").to_string())
                .collect()
        })
        .unwrap_or_default();
    let reward: Vec<Vec<u64>> = history
        .get("reward")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|row| {
                    row.as_array()
                        .map(|cells| cells.iter().map(quantity_u64).collect())
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default();
    let base_fee = base_fee_per_gas.last().copied().unwrap_or(0);
    let tip_percentiles = reward.last().cloned().unwrap_or_default();
    let presets = if active {
        FeePresets {
            low: base_fee.saturating_add(tip_percentiles.first().copied().unwrap_or(0)),
            standard: base_fee.saturating_add(tip_percentiles.get(1).copied().unwrap_or(0)),
            high: base_fee.saturating_add(tip_percentiles.get(2).copied().unwrap_or(0)),
            base_fee_per_gas: base_fee,
        }
    } else {
        FeePresets {
            low: 0,
            standard: 0,
            high: 0,
            base_fee_per_gas: 0,
        }
    };
    let mut burned = 0u64;
    let mut miner = 0u64;
    let mut source = "reservations";
    if active {
        let tip_receipts = state.backend.tip_receipts();
        let first = oldest_block.unwrap_or(tip);
        let window_len = tip.saturating_sub(first).saturating_add(1) as usize;
        if window_len == 1 && !tip_receipts.is_empty() {
            source = "receipts";
        }
        for height in first..=tip {
            let Some(block) = state.backend.block_by_height(height) else {
                continue;
            };
            let base_fee = block.base_fee_per_gas;
            if height == tip && !tip_receipts.is_empty() {
                for receipt in &tip_receipts {
                    let Some(tx) = block
                        .transactions
                        .iter()
                        .find(|tx| txid(tx) == receipt.txid)
                    else {
                        continue;
                    };
                    let total_fees =
                        effective_gas_price(tx, base_fee).saturating_mul(receipt.gas_used);
                    let (b, m) = decompose_fee(total_fees, base_fee, receipt.gas_used);
                    burned = burned.saturating_add(b);
                    miner = miner.saturating_add(m);
                }
            } else {
                for tx in block.transactions.iter().filter(|tx| !tx.is_coinbase()) {
                    let gas = tx_gas_limit(tx);
                    let total_fees = effective_gas_price(tx, base_fee).saturating_mul(gas);
                    let (b, m) = decompose_fee(total_fees, base_fee, gas);
                    burned = burned.saturating_add(b);
                    miner = miner.saturating_add(m);
                }
            }
        }
    }
    let window_blocks = reward.len();
    Ok(Json(FeeView {
        active,
        oldest_block,
        base_fee_per_gas,
        gas_used_ratio,
        reward: if active {
            reward
        } else {
            reward.iter().map(|_| vec![0, 0, 0]).collect()
        },
        presets,
        burn_total: burned,
        reward_split: RewardSplit { burned, miner },
        window_blocks,
        source,
    }))
}

/// `GET /api/v1/addresses/{address}` — bounded height scan (no address index
/// exists before S4-core-P07); the window and truncation are reported.
pub async fn address(
    State(state): State<ExplorerState>,
    Path(address): Path<String>,
) -> ApiResult<Json<AddressView>> {
    if address.is_empty() || address.len() > 256 {
        return Err(ApiError::bad_request("invalid address length"));
    }
    let config = Arc::clone(&state.config);
    let account = state.backend.get_account(&address);
    let account_type = match &account {
        Some(Account::Eoa(_)) => "eoa",
        Some(Account::Contract(_)) => "contract",
        None => "unknown",
    };
    let mut txs = Vec::new();
    let mut truncated = false;
    let balance = state.backend.get_balance(&address);
    let nonce = state.backend.get_nonce(&address);
    if let Some(tip) = state.backend.tip_height() {
        let floor = tip.saturating_sub(config.scan_blocks.saturating_sub(1));
        let mut height = tip;
        loop {
            if let Some(block) = state.backend.block_by_height(height) {
                for (index, tx) in block.transactions.iter().enumerate() {
                    if tx.sender() == address || tx.receiver() == Some(address.as_str()) {
                        if txs.len() >= config.max_limit {
                            truncated = true;
                            break;
                        }
                        txs.push(tx_summary(tx, height, index as u32));
                    }
                }
            }
            if truncated || height <= floor || height == 0 {
                truncated |= height > floor && height > 0;
                break;
            }
            height -= 1;
        }
    }
    Ok(Json(AddressView {
        address,
        balance,
        nonce,
        account_type,
        chain_id: u64::from(state.backend.chain_id()),
        txs,
        scan: ScanInfo {
            max_blocks: config.scan_blocks,
            truncated,
        },
        address_index_available: false,
    }))
}

/// `GET /api/v1/contracts/{address}` — code/storage-root view. JSON ABI and
/// source-verification status stay `null`/`false` until an indexer exists.
pub async fn contract(
    State(state): State<ExplorerState>,
    Path(address): Path<String>,
) -> ApiResult<Json<ContractView>> {
    if address.is_empty() || address.len() > 256 {
        return Err(ApiError::bad_request("invalid address length"));
    }
    let account = state.backend.get_account(&address);
    let (code_hash, storage_root) = match &account {
        Some(Account::Contract(contract)) => (
            Some(hex_data(&contract.code_hash)),
            Some(hex_data(&contract.storage_root)),
        ),
        _ => (None, None),
    };
    let code = state.backend.get_code(&address).unwrap_or_default();
    if account.is_none() && code.is_empty() {
        return Err(ApiError::not_found("contract not found"));
    }
    Ok(Json(ContractView {
        address,
        code_size: code.len(),
        code_hash: code_hash
            .or_else(|| (!code.is_empty()).then(|| hex_data(blake3::hash(&code).as_bytes()))),
        storage_root,
        abi: None,
        abi_available: false,
        source_verified: false,
        verification_available: false,
        verification: "unavailable",
    }))
}

/// `GET /api/v1/contracts/{address}/call?data=&gas=` — read-only VM proxy
/// (BF-S4-P01). Reuses the exact `ChainBackend::call` seam used by `eth_call`
/// and MCP; write variants are refused by the GET-only router (405).
pub async fn call_contract(
    State(state): State<ExplorerState>,
    Path(address): Path<String>,
    Query(params): Query<Params>,
) -> ApiResult<Json<CallView>> {
    if address.is_empty() || address.len() > 256 {
        return Err(ApiError::bad_request("invalid address length"));
    }
    let calldata_hex = params
        .get("data")
        .or_else(|| params.get("input"))
        .map(String::as_str)
        .unwrap_or("0x");
    let raw = calldata_hex.strip_prefix("0x").unwrap_or(calldata_hex);
    if raw.len() % 2 != 0 {
        return Err(ApiError::bad_request(
            "calldata hex has an odd number of digits",
        ));
    }
    if raw.len() / 2 > MAX_CALL_DATA_BYTES {
        return Err(ApiError::bad_request(format!(
            "calldata exceeds {MAX_CALL_DATA_BYTES} bytes"
        )));
    }
    let calldata = hex::decode(raw)
        .map_err(|err| ApiError::bad_request(format!("bad calldata hex: {err}")))?;
    let gas = parse_gas_param(&params)?;
    let timeout = Duration::from_millis(state.config.call_timeout_ms);
    let backend = Arc::clone(&state.backend);
    let result = tokio::time::timeout(timeout, async move {
        tokio::task::spawn_blocking(move || backend.call(&address, calldata, gas)).await
    })
    .await;
    let result = match result {
        Ok(Ok(result)) => result.map_err(backend_error)?,
        Ok(Err(err)) => return Err(ApiError::internal(format!("call task failed: {err}"))),
        Err(_) => return Err(ApiError::internal("read-only call timed out")),
    };
    Ok(Json(CallView {
        return_data: hex_data(&result.return_data),
        gas_used: result.gas_used,
        status: status_str(result.status),
    }))
}

/// `GET /api/v1/events?contract=&topic=&from_block=&to_block=&cursor=&limit=`.
/// Prefers a live `EventLogIndex` (history below tip); without one it projects
/// tip receipts and marks every incomplete range explicitly (BF-S4-P01).
pub async fn events(
    State(state): State<ExplorerState>,
    Query(params): Query<Params>,
) -> ApiResult<Json<EventsView>> {
    let config = Arc::clone(&state.config);
    let limit = parse_limit(&params, &config)?;
    let skip = parse_u64_param(&params, "cursor")?.unwrap_or(0) as usize;
    let tip = state.backend.tip_height().unwrap_or(0);
    let from = parse_u64_param(&params, "from_block")?.unwrap_or(tip);
    let to = parse_u64_param(&params, "to_block")?.unwrap_or(tip);
    let contract = params.get("contract").map(String::as_str);
    let topic = params
        .get("topic")
        .map(|value| decode_hash(value))
        .transpose()?;

    // Live index first: `limit: 0` asks the source for the full filtered range
    // so the deterministic cursor pagination below stays local and bounded.
    let query = EventQuery {
        from_height: Some(from),
        to_height: Some(to),
        contract: contract.map(str::to_string),
        topic,
        limit: 0,
    };
    if let Ok(page) = state.events.events(&query) {
        let available_from = page.available_from;
        let indexed_through = page.indexed_through.unwrap_or(tip);
        let truncated = available_from.is_none()
            || from < available_from.unwrap_or(tip)
            || to > indexed_through;
        let total = page.logs.len();
        let items = page
            .logs
            .into_iter()
            .skip(skip)
            .take(limit)
            .map(indexed_event)
            .collect::<Vec<_>>();
        let next_cursor = (skip + limit < total).then(|| (skip + limit).to_string());
        return Ok(Json(EventsView {
            items,
            next_cursor,
            limit,
            historical_available: !truncated,
            truncated,
            available_from,
            source: "index",
        }));
    }

    // Typed unavailability (or no indexer wired): tip receipts only. Never
    // claim historical availability for a range the source cannot serve.
    if from > tip || to < tip || from > to {
        return Ok(Json(EventsView {
            items: Vec::new(),
            next_cursor: None,
            limit,
            historical_available: false,
            truncated: true,
            available_from: Some(tip),
            source: "tip-only",
        }));
    }
    let mut matching = Vec::new();
    let mut log_index = 0usize;
    for receipt in state.backend.tip_receipts() {
        if receipt.block_height < from || receipt.block_height > to {
            log_index += receipt.logs.len();
            continue;
        }
        for log in &receipt.logs {
            let address_ok = contract
                .map(|wanted| wanted == log.address.as_str())
                .unwrap_or(true);
            let topic_ok = topic
                .map(|wanted| log.topics.contains(&wanted))
                .unwrap_or(true);
            if address_ok && topic_ok {
                matching.push(EventView {
                    address: log.address.clone(),
                    topics: log.topics.iter().map(|topic| hex_data(topic)).collect(),
                    data: hex_data(&log.data),
                    block_number: receipt.block_height,
                    tx_hash: hex_data(&receipt.txid),
                    log_index,
                });
            }
            log_index += 1;
        }
    }
    let total = matching.len();
    let items = matching
        .into_iter()
        .skip(skip)
        .take(limit)
        .collect::<Vec<_>>();
    let next_cursor = (skip + limit < total).then(|| (skip + limit).to_string());
    Ok(Json(EventsView {
        items,
        next_cursor,
        limit,
        historical_available: false,
        truncated: from < tip || to > tip,
        available_from: Some(tip),
        source: "tip-only",
    }))
}

/// `GET /api/v1/search?q=…` — O(1) for txid/block-hash/height, bounded and
/// explicitly non-exhaustive for addresses until S4-core-P07 lands.
pub async fn search(
    State(state): State<ExplorerState>,
    Query(params): Query<Params>,
) -> ApiResult<Json<SearchResponse>> {
    let query = params
        .get("q")
        .or_else(|| params.get("query"))
        .map(String::as_str)
        .unwrap_or("")
        .trim();
    if query.is_empty() || query.len() > 256 {
        return Err(ApiError::bad_request("q must be 1..=256 characters"));
    }
    let hex = query.strip_prefix("0x").unwrap_or(query);
    let hit = if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        let id = decode_hash(query)?;
        if state.backend.confirmed_tx(&id).is_some() {
            Some(SearchHit {
                kind: "tx",
                id: hex_data(&id),
                url: format!("/tx/{}", hex_data(&id)),
                height: None,
                scan_truncated: false,
            })
        } else if let Some(block) = state.backend.block_by_hash(query) {
            Some(SearchHit {
                kind: "block",
                id: format!("0x{}", block.hash),
                url: format!("/block/0x{}", block.hash),
                height: Some(block.index),
                scan_truncated: false,
            })
        } else {
            None
        }
    } else if query.chars().all(|c| c.is_ascii_digit()) {
        query
            .parse::<u64>()
            .ok()
            .and_then(|height| state.backend.block_by_height(height))
            .map(|block| SearchHit {
                kind: "block",
                id: block.index.to_string(),
                url: format!("/block/{}", block.index),
                height: Some(block.index),
                scan_truncated: false,
            })
    } else if query.starts_with("sc1") || query.starts_with("tsc1") || query.starts_with("rsc1") {
        // BF-S4-P01: a bech32 prefix alone is not a hit. Confirm the account
        // exists via the O(1) state lookup; otherwise report unknown-address.
        state.backend.get_account(query).map(|_| SearchHit {
            kind: "address",
            id: query.to_string(),
            url: format!("/address/{query}"),
            height: None,
            scan_truncated: true,
        })
    } else {
        None
    };
    Ok(Json(SearchResponse {
        query: query.to_string(),
        hit,
    }))
}

/// `GET /health` — deliberately no wall-clock timestamp (invariant #23).
pub async fn health(State(state): State<ExplorerState>) -> Json<HealthView> {
    Json(HealthView {
        status: "healthy",
        version: env!("CARGO_PKG_VERSION"),
        chain_id: u64::from(state.backend.chain_id()),
        tip: state.backend.tip_height(),
    })
}
