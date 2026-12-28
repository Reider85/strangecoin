//! EIP-1559 dynamic fee market (S5-core-P03, ADR-0039, SCIP-0003).
//!
//! Pure functions only: no I/O, no clock, no RNG, no floats. All intermediate
//! arithmetic uses `u128` so a full `u64` gas price cannot overflow the
//! ±1/8 adjustment or the burn/tip split. The burn leg is a balance deduction
//! with no credit anywhere (total supply falls through `State::total_supply`);
//! there is deliberately no null-address account.
//!
//! `FEE_MARKET_CONSENSUS_VERSION` is the pre-mainnet allocation for SCIP-3 in
//! `STAGE5_SCIP_VERSIONS`. The pure core derives the gate from the
//! hash-committed `Block::consensus_version`; the node derives the same
//! predicate from its registry-driven `ConsensusManager::expected_version`.

use crate::error::CoreError;
use crate::types::{Block, Transaction};

/// SCIP-3 consensus version (ADR-0037 allocation, ADR-0038 gate pattern).
pub const FEE_MARKET_CONSENSUS_VERSION: u32 = 2;

/// EIP-1559 maximum base-fee change per block: ±1/8.
pub const BASE_FEE_MAX_CHANGE_DENOM: u64 = 8;

/// Transfers carry no `gas_limit` field; they consume a fixed gas budget so
/// that transfer-only traffic moves the base fee and pays a real fee.
pub const TRANSFER_GAS_COST: u64 = 21_000;

/// Fallback base-fee floor when a genesis does not supply one.
pub const DEFAULT_BASE_FEE_FLOOR: u64 = 1;

/// Fallback initial base fee when a genesis does not supply one (1 gwei).
pub const DEFAULT_INITIAL_BASE_FEE_PER_GAS: u64 = 1_000_000_000;

/// Regtest/devnet start at one atomic unit so fee motion is observable in
/// short runs (ADR-0039 §6); deterministic, not a wall-clock-derived value.
pub const REGTEST_INITIAL_BASE_FEE_PER_GAS: u64 = 512;

/// Number of recent blocks sampled by `eth_maxPriorityFeePerGas` /
/// `eth_feeHistory` (ADR-0039 §5). Fixed so the estimate is deterministic.
pub const FEE_HISTORY_BLOCKS: usize = 16;

/// Canonical EIP-1559 `gasUsedRatio` string shared by `eth_feeHistory` and MCP
/// `fee_history` (BF-S5-002). Four decimal digits, integer-only (no floats):
/// `0.0000`..`0.9999` below the limit and exactly `"1.0000"` on a full block
/// (`format!("0.{bps:04}")` would emit `"0.10000"` = 0.1 for `bps == 10_000`).
pub fn gas_used_ratio_str(gas: u64, gas_limit: u64) -> String {
    let limit = gas_limit.max(1) as u128;
    let used = (gas as u128).min(limit);
    let bps = (used * 10_000 / limit) as u64;
    if bps >= 10_000 {
        "1.0000".to_string()
    } else {
        format!("0.{bps:04}")
    }
}

/// Compute the next block's base fee from the parent's base fee and gas use.
///
/// `target = gas_limit / 2`; a block at the target leaves the fee unchanged,
/// an empty block lowers it and a full block raises it. With `gas_used <=
/// gas_limit` the change is bounded by `max(1, parent / 8)`, i.e. ±12.5%.
/// The result is clamped to `[floor, u64::MAX]`.
pub fn next_base_fee(parent: u64, parent_gas_used: u64, gas_limit: u64, floor: u64) -> u64 {
    let limit = gas_limit.max(1) as u128;
    let target = (limit / 2).max(1);
    let used = (parent_gas_used as u128).min(limit);
    let delta = ((parent as u128) / (BASE_FEE_MAX_CHANGE_DENOM as u128)).max(1);
    let difference = used.abs_diff(target);
    let change = delta * difference / target;
    let next = if used > target {
        (parent as u128).saturating_add(change)
    } else {
        (parent as u128).saturating_sub(change)
    };
    next.max(floor as u128).min(u64::MAX as u128) as u64
}

/// Price actually paid per gas unit by `tx`: the fee cap, reduced when
/// `base_fee + tip` would exceed it. The base-fee part is burned, the rest is
/// the miner tip.
pub fn effective_gas_price(tx: &Transaction, base_fee: u64) -> u64 {
    tx.max_fee_per_gas()
        .min(base_fee.saturating_add(tx.max_priority_fee_per_gas()))
}

/// Reject malformed fee fields before they can enter the mempool or a block.
pub fn validate_tx_fee_fields(
    tx: &Transaction,
    base_fee: u64,
    fee_active: bool,
) -> Result<(), CoreError> {
    let max = tx.max_fee_per_gas();
    let priority = tx.max_priority_fee_per_gas();
    if priority > max {
        return Err(CoreError::InvalidFeeFields {
            reason: format!("max_priority_fee_per_gas {priority} exceeds max_fee_per_gas {max}"),
        });
    }
    if fee_active && max < base_fee {
        return Err(CoreError::InvalidFeeFields {
            reason: format!("max_fee_per_gas {max} below base fee {base_fee}"),
        });
    }
    Ok(())
}

/// Split a paid fee into (burned, miner). The split is exact:
/// `burned + miner == total_fees` for every input (invariant #20).
pub fn decompose_fee(total_fees: u64, base_fee: u64, gas_used: u64) -> (u64, u64) {
    let burned = base_fee
        .checked_mul(gas_used)
        .map(|v| v.min(total_fees))
        .unwrap_or(total_fees);
    (burned, total_fees.saturating_sub(burned))
}

/// Consensus check for the block's base fee and transaction fee fields.
///
/// The burn/tip split itself is verified by the hash-committed state root
/// after `apply_*`; this function rejects a forged header base fee (even with
/// a recomputed hash) and malformed fee fields before state application.
/// Before SCIP-3 activates the header field is inert and intentionally left
/// unconstrained — there is no fee market to validate yet.
pub fn validate_block_fees(
    parent_base_fee: u64,
    parent_gas_used: u64,
    block: &Block,
    gas_limit: u64,
    floor: u64,
    fee_active: bool,
) -> Result<(), CoreError> {
    if fee_active {
        let expected = next_base_fee(parent_base_fee, parent_gas_used, gas_limit, floor);
        if block.base_fee_per_gas != expected {
            return Err(CoreError::BaseFeeMismatch {
                expected,
                got: block.base_fee_per_gas,
            });
        }
    }
    for tx in &block.transactions {
        if tx.is_coinbase() {
            continue;
        }
        validate_tx_fee_fields(tx, block.base_fee_per_gas, fee_active)?;
    }
    Ok(())
}

/// Deterministic nearest-rank percentile over an already-sorted sample.
/// Used by `eth_feeHistory` and `eth_maxPriorityFeePerGas` so fee estimates
/// are pure functions of recent block data (no clock, no RNG).
pub fn nearest_rank_percentile(sorted: &[u64], percentile: u64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let pct = percentile.clamp(1, 100) as usize;
    let rank = (pct * sorted.len()).div_ceil(100);
    sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
}

/// Gas a transaction can consume (used to reserve the fee cap on insert).
pub fn tx_gas_limit(tx: &Transaction) -> u64 {
    match tx {
        Transaction::Transfer(_) => TRANSFER_GAS_COST,
        Transaction::Create(create) => create.gas_limit,
        Transaction::Call(call) => call.gas_limit,
        // S5-core-P04: the declared open-part budget of a sealed/ reveal.
        Transaction::Sealed(sealed) => sealed.open.gas_limit,
        Transaction::Reveal(reveal) => reveal.open.gas_limit,
        // S5-core-P07: deposits are consensus bookkeeping, gas-free.
        Transaction::ValidatorDeposit(_) => 0,
    }
}

/// Gas consumed by a transaction for fee purposes (transfers use the fixed
/// [`TRANSFER_GAS_COST`]; calls and creates report their receipt's `gas_used`).
/// A sealed carrier charges no fee at inclusion (ADR-0040 §4); a reveal's
/// inner execution reports its receipt gas.
pub fn tx_gas_cost(tx: &Transaction, receipt_gas_used: u64) -> u64 {
    match tx {
        Transaction::Transfer(_) => TRANSFER_GAS_COST,
        Transaction::Sealed(_) => 0,
        Transaction::ValidatorDeposit(_) => 0,
        Transaction::Create(_) | Transaction::Call(_) | Transaction::Reveal(_) => receipt_gas_used,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Transaction;

    const LIMIT: u64 = 1_000_000;

    #[test]
    fn gas_used_ratio_str_formats_full_block_as_one() {
        assert_eq!(gas_used_ratio_str(0, LIMIT), "0.0000");
        assert_eq!(gas_used_ratio_str(LIMIT / 2, LIMIT), "0.5000");
        assert_eq!(gas_used_ratio_str(999_990, LIMIT), "0.9999");
        assert_eq!(gas_used_ratio_str(LIMIT, LIMIT), "1.0000");
        assert_eq!(gas_used_ratio_str(LIMIT + 1, LIMIT), "1.0000");
        assert_eq!(gas_used_ratio_str(u64::MAX, LIMIT), "1.0000");
        assert_eq!(gas_used_ratio_str(LIMIT, 0), "1.0000");
    }

    #[test]
    fn next_base_fee_never_moves_more_than_one_eighth() {
        let mut base = 1_000_000_000u64;
        for step in 0..1000u64 {
            let used = (step * 997) % (LIMIT + 1);
            let next = next_base_fee(base, used, LIMIT, 1);
            let allowance = (base / 8).max(1);
            assert!(next <= base.saturating_add(allowance), "step {step}");
            assert!(next >= base.saturating_sub(allowance), "step {step}");
            base = next;
        }
    }

    #[test]
    fn next_base_fee_rises_on_full_and_falls_on_empty_blocks() {
        let full = next_base_fee(1_000, LIMIT, LIMIT, 1);
        assert!(full > 1_000);
        let empty = next_base_fee(1_000, 0, LIMIT, 1);
        assert!(empty < 1_000);
        let target = next_base_fee(1_000, LIMIT / 2, LIMIT, 1);
        assert_eq!(target, 1_000);
    }

    #[test]
    fn next_base_fee_respects_floor_and_never_underflows() {
        assert_eq!(next_base_fee(1, 0, LIMIT, 7), 7);
        assert_eq!(next_base_fee(0, 0, LIMIT, 1), 1);
        assert_eq!(next_base_fee(u64::MAX, LIMIT, LIMIT, 1), u64::MAX);
    }

    #[test]
    fn decompose_fee_preserves_invariant_20() {
        for (total, base, gas) in [
            (0u64, 0u64, 0u64),
            (1, 1, 1),
            (1_000, 10, 50),
            (u64::MAX, u64::MAX, u64::MAX),
            (u64::MAX, 1, u64::MAX),
        ] {
            let (burned, miner) = decompose_fee(total, base, gas);
            assert_eq!(burned.saturating_add(miner), total);
        }
    }

    #[test]
    fn effective_price_caps_at_max_fee() {
        let tx = Transaction::transfer("sc1sender", "sc1receiver", 10, 0, 1);
        let mut tx = tx;
        if let Transaction::Transfer(ref mut inner) = tx {
            inner.max_fee_per_gas = 100;
            inner.max_priority_fee_per_gas = 30;
        }
        assert_eq!(effective_gas_price(&tx, 10), 40);
        assert_eq!(effective_gas_price(&tx, 200), 100);
    }

    #[test]
    fn validate_fee_fields_rejects_priority_above_cap_and_cap_below_base() {
        let mut tx = Transaction::transfer("a", "b", 1, 0, 1);
        if let Transaction::Transfer(ref mut inner) = tx {
            inner.max_fee_per_gas = 10;
            inner.max_priority_fee_per_gas = 11;
        }
        assert!(validate_tx_fee_fields(&tx, 5, true).is_err());
        if let Transaction::Transfer(ref mut inner) = tx {
            inner.max_priority_fee_per_gas = 1;
        }
        assert!(validate_tx_fee_fields(&tx, 20, true).is_err());
        assert!(validate_tx_fee_fields(&tx, 20, false).is_ok());
    }

    #[test]
    fn nearest_rank_percentiles_are_deterministic() {
        let values = [1u64, 2, 3, 4, 5, 6, 7, 8, 9, 10];
        assert_eq!(nearest_rank_percentile(&values, 50), 5);
        assert_eq!(nearest_rank_percentile(&values, 100), 10);
        assert_eq!(nearest_rank_percentile(&values, 1), 1);
        assert_eq!(nearest_rank_percentile(&[], 50), 0);
    }

    #[test]
    fn transfer_gas_cost_is_fixed() {
        let tx = Transaction::transfer("a", "b", 1, 0, 1);
        assert_eq!(tx_gas_cost(&tx, 0), TRANSFER_GAS_COST);
    }
}
