//! Deterministic fee-market presets and underestimation checks (S5-ui-P01).
//!
//! Pure integer arithmetic mirroring `strangecoin_core::economics::fee_market`
//! without depending on the core crate (UI stays headless). No clock, no RNG,
//! no prediction: presets are nearest-rank percentiles of the tip block's
//! `eth_feeHistory` reward row, with exact parity against RPC/MCP/agent quotes.

use serde::{Deserialize, Serialize};

/// Same window cap as `core::economics::fee_market::FEE_HISTORY_BLOCKS`.
pub const FEE_HISTORY_BLOCKS: usize = 16;
/// Low / standard / high priority-tip percentiles (order is significant).
pub const FEE_PRESET_PERCENTILES: [u64; 3] = [25, 50, 75];

/// Deterministic nearest-rank percentile over an already-sorted sample,
/// byte-identical to `core::economics::fee_market::nearest_rank_percentile`.
pub fn nearest_rank_percentile(sorted: &[u64], percentile: u64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let pct = percentile.clamp(1, 100) as usize;
    let rank = (pct * sorted.len()).div_ceil(100);
    sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeePresets {
    pub low: u64,
    pub standard: u64,
    pub high: u64,
    pub base_fee_per_gas: u64,
    pub active: bool,
}

impl FeePresets {
    /// Build presets from `[p25, p50, p75]` tip percentiles of the tip block.
    /// Before SCIP-3 activation every value is honestly zero.
    pub fn from_percentiles(base_fee_per_gas: u64, tip_percentiles: &[u64], active: bool) -> Self {
        if !active {
            return Self::default();
        }
        let low = tip_percentiles.first().copied().unwrap_or(0);
        let standard = tip_percentiles.get(1).copied().unwrap_or(0);
        let high = tip_percentiles.get(2).copied().unwrap_or(0);
        FeePresets {
            low: base_fee_per_gas.saturating_add(low),
            standard: base_fee_per_gas.saturating_add(standard),
            high: base_fee_per_gas.saturating_add(high),
            base_fee_per_gas,
            active: true,
        }
    }
}

/// Honest quote from the chain; `active=false` means SCIP-3 is not activated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FeeQuote {
    pub base_fee_per_gas: u64,
    pub suggested_tip_per_gas: u64,
    pub presets: FeePresets,
    pub active: bool,
}

impl FeeQuote {
    pub fn inactive() -> Self {
        Self::default()
    }

    /// Deterministic quote from a base fee and the sorted tip sample of the
    /// tip block (`suggested_tip = p50`, matching `eth_gasPrice` and MCP).
    pub fn from_tips(base_fee_per_gas: u64, mut tips: Vec<u64>, active: bool) -> Self {
        if !active {
            return Self::inactive();
        }
        tips.sort_unstable();
        let p25 = nearest_rank_percentile(&tips, 25);
        let p50 = nearest_rank_percentile(&tips, 50);
        let p75 = nearest_rank_percentile(&tips, 75);
        FeeQuote {
            base_fee_per_gas,
            suggested_tip_per_gas: p50,
            presets: FeePresets::from_percentiles(base_fee_per_gas, &[p25, p50, p75], true),
            active: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeeWarning {
    None,
    PriorityExceedsMaxFee,
    BelowBaseFee,
    BelowSuggested,
}

/// Mirrors `core::economics::fee_market::validate_tx_fee_fields` plus a
/// non-blocking hint when the user's cap is below the deterministic standard
/// preset. Pure function of `(max_fee, tip, quote)`.
pub fn check_fee_fields(max_fee: u64, tip: u64, quote: &FeeQuote) -> FeeWarning {
    if tip > max_fee {
        return FeeWarning::PriorityExceedsMaxFee;
    }
    if quote.active && max_fee < quote.base_fee_per_gas {
        return FeeWarning::BelowBaseFee;
    }
    if quote.active && max_fee < quote.presets.standard {
        return FeeWarning::BelowSuggested;
    }
    FeeWarning::None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_rank_matches_core_formula() {
        let sorted = [1, 2, 3, 4, 5, 6, 7, 8];
        assert_eq!(nearest_rank_percentile(&sorted, 25), 2);
        assert_eq!(nearest_rank_percentile(&sorted, 50), 4);
        assert_eq!(nearest_rank_percentile(&sorted, 75), 6);
        assert_eq!(nearest_rank_percentile(&[], 50), 0);
    }

    #[test]
    fn presets_are_inactive_before_activation() {
        let quote = FeeQuote::from_tips(512, vec![10, 20], false);
        assert!(!quote.active);
        assert_eq!(quote.presets, FeePresets::default());
        assert_eq!(check_fee_fields(0, 0, &quote), FeeWarning::None);
    }

    #[test]
    fn warning_detects_underestimation() {
        let quote = FeeQuote::from_tips(512, vec![10, 20, 30], true);
        assert_eq!(quote.suggested_tip_per_gas, 20);
        assert_eq!(quote.presets.low, 522);
        assert_eq!(quote.presets.standard, 532);
        assert_eq!(quote.presets.high, 542);
        assert_eq!(check_fee_fields(500, 10, &quote), FeeWarning::BelowBaseFee);
        assert_eq!(
            check_fee_fields(512, 600, &quote),
            FeeWarning::PriorityExceedsMaxFee
        );
        assert_eq!(check_fee_fields(520, 8, &quote), FeeWarning::BelowSuggested);
        assert_eq!(check_fee_fields(542, 30, &quote), FeeWarning::None);
    }
}
