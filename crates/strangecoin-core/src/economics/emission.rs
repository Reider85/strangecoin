use crate::consensus;

pub const TAIL_RATE_NUMERATOR: u64 = 6;
pub const TAIL_RATE_DENOMINATOR: u64 = 1000;
pub const BLOCKS_PER_YEAR: u64 = 365 * 24 * 6;
pub const HALVING_INTERVAL: u64 = 210_000;
pub const MAX_SUPPLY_PRE_TAIL: u64 = 21_000_000 * 100_000_000;
pub const INITIAL_REWARD: u64 = 50 * 100_000_000;

/// Consensus version allocated to SCIP-4 by `STAGE5_SCIP_VERSIONS`
/// (ADR-0037 / ADR-0038). Kept as a pure constant so `core` never needs the
/// node's activation registry: the hash-committed header version carries the
/// gate.
pub const TAIL_EMISSION_CONSENSUS_VERSION: u32 = 3;

const REGTEST_REWARD: u64 = 0;

/// Legacy always-on wrapper: the Stage 0 formula (mainnet/testnet tail floor,
/// regtest zero) used by pre-Stage-5 callers and forecasts. New consensus
/// paths must use [`block_reward_at_height_with_gate`] with the gate derived
/// from the activated consensus version.
pub fn block_reward_at_height_for_chain(height: u64, total_supply: u64, chain_id: u32) -> u64 {
    if chain_id == consensus::CHAIN_ID_REGTEST {
        return REGTEST_REWARD;
    }
    block_reward_at_height_with_gate(height, total_supply, chain_id, true)
}

/// S5-core-P02: pure reward function with the SCIP-4 activation gate.
///
/// `false` — halving schedule only (regtest: the historical zero reward).
/// `true`  — `max(halving_schedule, tail_rate × total_supply)` on every chain;
/// the regtest zero short-circuit intentionally stops at activation so that
/// the switch is observable on devnet (ADR-0038 §4).
pub fn block_reward_at_height_with_gate(
    height: u64,
    total_supply: u64,
    chain_id: u32,
    tail_active: bool,
) -> u64 {
    if !tail_active {
        return if chain_id == consensus::CHAIN_ID_REGTEST {
            REGTEST_REWARD
        } else {
            halving_schedule(height)
        };
    }
    halving_schedule(height).max(calculate_tail_reward(total_supply))
}

fn halving_schedule(height: u64) -> u64 {
    let halvings = height / HALVING_INTERVAL;
    if halvings >= 64 {
        return 0;
    }
    INITIAL_REWARD >> halvings
}

/// Fixed-point tail reward: `u128` intermediates (no floats, no `u64`
/// overflow) with a saturating cast back to the consensus `u64` amount.
fn calculate_tail_reward(total_supply: u64) -> u64 {
    let numerator = (total_supply as u128) * (TAIL_RATE_NUMERATOR as u128);
    let denominator = (TAIL_RATE_DENOMINATOR as u128) * (BLOCKS_PER_YEAR as u128);
    (numerator / denominator).min(u64::MAX as u128) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    const COIN: u64 = 100_000_000;

    #[test]
    fn test_genesis_reward() {
        assert_eq!(
            block_reward_at_height_for_chain(0, 0, consensus::CHAIN_ID_MAINNET),
            50 * COIN
        );
    }

    #[test]
    fn test_first_halving() {
        assert_eq!(
            block_reward_at_height_for_chain(HALVING_INTERVAL, 0, consensus::CHAIN_ID_MAINNET),
            25 * COIN
        );
    }

    #[test]
    fn test_second_halving() {
        assert_eq!(
            block_reward_at_height_for_chain(2 * HALVING_INTERVAL, 0, consensus::CHAIN_ID_MAINNET),
            12 * COIN + 50_000_000
        );
    }

    #[test]
    fn test_tail_emission_activates() {
        let tail_reward = calculate_tail_reward(MAX_SUPPLY_PRE_TAIL);
        let reward_at_tail = block_reward_at_height_for_chain(
            1_100_000,
            MAX_SUPPLY_PRE_TAIL,
            consensus::CHAIN_ID_MAINNET,
        );
        assert!(reward_at_tail >= tail_reward);
        assert_eq!(reward_at_tail, tail_reward);
    }

    #[test]
    fn test_tail_reward_calculation() {
        let supply = MAX_SUPPLY_PRE_TAIL;
        let expected = (supply * TAIL_RATE_NUMERATOR) / (TAIL_RATE_DENOMINATOR * BLOCKS_PER_YEAR);
        assert_eq!(calculate_tail_reward(supply), expected);
    }

    #[test]
    fn test_reward_decreases_with_halving() {
        let r0 = block_reward_at_height_for_chain(0, 0, consensus::CHAIN_ID_MAINNET);
        let r1 = block_reward_at_height_for_chain(HALVING_INTERVAL, 0, consensus::CHAIN_ID_MAINNET);
        let r2 =
            block_reward_at_height_for_chain(2 * HALVING_INTERVAL, 0, consensus::CHAIN_ID_MAINNET);
        assert!(r0 > r1);
        assert!(r1 > r2);
    }

    #[test]
    fn test_tail_is_floor() {
        let height = 10_000_000;
        let supply = MAX_SUPPLY_PRE_TAIL;
        let reward = block_reward_at_height_for_chain(height, supply, consensus::CHAIN_ID_MAINNET);
        let tail = calculate_tail_reward(supply);
        assert_eq!(reward, tail);
    }

    #[test]
    fn test_halving_eventually_zero() {
        assert_eq!(
            block_reward_at_height_for_chain(64 * HALVING_INTERVAL, 0, consensus::CHAIN_ID_MAINNET),
            0
        );
    }

    #[test]
    fn test_tail_reward_positive() {
        assert!(calculate_tail_reward(MAX_SUPPLY_PRE_TAIL) > 0);
    }

    #[test]
    fn test_regtest_zero_reward() {
        assert_eq!(
            block_reward_at_height_for_chain(0, 0, consensus::CHAIN_ID_REGTEST),
            REGTEST_REWARD
        );
        assert_eq!(
            block_reward_at_height_for_chain(100, 10000, consensus::CHAIN_ID_REGTEST),
            REGTEST_REWARD
        );
        assert_eq!(
            block_reward_at_height_for_chain(1000, 1_000_000, consensus::CHAIN_ID_REGTEST),
            REGTEST_REWARD
        );
    }

    #[test]
    fn activation_gate_switches_the_formula_at_the_boundary() {
        let height = 1_100_000;
        let supply = MAX_SUPPLY_PRE_TAIL;
        let before =
            block_reward_at_height_with_gate(height, supply, consensus::CHAIN_ID_MAINNET, false);
        let after =
            block_reward_at_height_with_gate(height, supply, consensus::CHAIN_ID_MAINNET, true);
        assert_eq!(before, halving_schedule(height));
        assert_eq!(after, calculate_tail_reward(supply));
        assert!(before < after);
    }

    #[test]
    fn u64_max_supply_does_not_overflow() {
        let reward = block_reward_at_height_with_gate(
            64 * HALVING_INTERVAL,
            u64::MAX,
            consensus::CHAIN_ID_MAINNET,
            true,
        );
        let expected = ((u64::MAX as u128) * (TAIL_RATE_NUMERATOR as u128))
            / ((TAIL_RATE_DENOMINATOR as u128) * (BLOCKS_PER_YEAR as u128));
        assert_eq!(reward, expected as u64);
    }

    #[test]
    fn zero_supply_tail_is_zero_after_activation() {
        let height = 64 * HALVING_INTERVAL;
        assert_eq!(
            block_reward_at_height_with_gate(height, 0, consensus::CHAIN_ID_MAINNET, true,),
            0
        );
    }

    #[test]
    fn regtest_zero_reward_applies_only_before_activation() {
        let before =
            block_reward_at_height_with_gate(1, 10_000, consensus::CHAIN_ID_REGTEST, false);
        let after = block_reward_at_height_with_gate(1, 10_000, consensus::CHAIN_ID_REGTEST, true);
        assert_eq!(before, REGTEST_REWARD);
        assert_eq!(after, INITIAL_REWARD.max(calculate_tail_reward(10_000)));
        assert!(after > before);
    }

    #[test]
    fn legacy_wrapper_keeps_regtest_zero() {
        assert_eq!(
            block_reward_at_height_for_chain(
                1_100_000,
                MAX_SUPPLY_PRE_TAIL,
                consensus::CHAIN_ID_REGTEST
            ),
            REGTEST_REWARD
        );
    }

    #[test]
    fn gate_is_monotone_in_supply() {
        let height = 64 * HALVING_INTERVAL;
        let small = block_reward_at_height_with_gate(
            height,
            MAX_SUPPLY_PRE_TAIL / 2,
            consensus::CHAIN_ID_MAINNET,
            true,
        );
        let large = block_reward_at_height_with_gate(
            height,
            MAX_SUPPLY_PRE_TAIL,
            consensus::CHAIN_ID_MAINNET,
            true,
        );
        assert!(small <= large);
    }
}
