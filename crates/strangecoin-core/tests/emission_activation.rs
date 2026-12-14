use proptest::prelude::*;
use strangecoin_core::consensus::CHAIN_ID_MAINNET;
use strangecoin_core::economics::emission::{
    block_reward_at_height_with_gate, BLOCKS_PER_YEAR, HALVING_INTERVAL, INITIAL_REWARD,
    MAX_SUPPLY_PRE_TAIL, TAIL_EMISSION_CONSENSUS_VERSION, TAIL_RATE_DENOMINATOR,
    TAIL_RATE_NUMERATOR,
};
use strangecoin_core::state::apply_block;
use strangecoin_core::types::{Block, Transaction};

fn reference_tail_reward(supply: u64) -> u64 {
    let numerator = (supply as u128) * (TAIL_RATE_NUMERATOR as u128);
    let denominator = (TAIL_RATE_DENOMINATOR as u128) * (BLOCKS_PER_YEAR as u128);
    (numerator / denominator).min(u64::MAX as u128) as u64
}

proptest! {
    #[test]
    fn tail_reward_matches_u128_reference_for_every_supply(supply in any::<u64>()) {
        let reward = block_reward_at_height_with_gate(
            64 * HALVING_INTERVAL,
            supply,
            CHAIN_ID_MAINNET,
            true,
        );
        prop_assert_eq!(reward, reference_tail_reward(supply));
    }

    #[test]
    fn gated_reward_is_bounded_and_monotone_in_the_gate(
        supply in any::<u64>(),
        height in any::<u64>(),
    ) {
        let before = block_reward_at_height_with_gate(height, supply, CHAIN_ID_MAINNET, false);
        let after = block_reward_at_height_with_gate(height, supply, CHAIN_ID_MAINNET, true);
        prop_assert!(before <= after);
        prop_assert!(after <= INITIAL_REWARD.max(reference_tail_reward(supply)));
    }

    #[test]
    fn transition_height_uses_base_before_and_tail_after(
        supply in (MAX_SUPPLY_PRE_TAIL / 4)..=MAX_SUPPLY_PRE_TAIL,
        height in 0u64..1_000_000u64,
    ) {
        let halvings = height / HALVING_INTERVAL;
        let base = if halvings >= 64 { 0 } else { INITIAL_REWARD >> halvings };
        let tail = reference_tail_reward(supply);
        prop_assert_eq!(
            block_reward_at_height_with_gate(height, supply, CHAIN_ID_MAINNET, false),
            base,
        );
        prop_assert_eq!(
            block_reward_at_height_with_gate(height, supply, CHAIN_ID_MAINNET, true),
            base.max(tail),
        );
    }
}

#[test]
fn invariant_six_rejects_coinbase_above_the_gated_reward() {
    let height = 1_100_000;
    let supply = MAX_SUPPLY_PRE_TAIL;
    let expected = block_reward_at_height_with_gate(height, supply, CHAIN_ID_MAINNET, true);
    assert!(expected > block_reward_at_height_with_gate(height, supply, CHAIN_ID_MAINNET, false));

    let block = Block {
        scip_signals: 0,
        base_fee_per_gas: 0,
        index: height,
        timestamp: height * 600,
        transactions: vec![Transaction::coinbase(
            "coinbase",
            "miner",
            expected + 1,
            CHAIN_ID_MAINNET,
        )],
        previous_hash: "previous".into(),
        hash: "hash".into(),
        nonce: 0,
        target: "ff".into(),
        consensus_version: TAIL_EMISSION_CONSENSUS_VERSION,
        state_root: [0u8; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
    };
    assert!(apply_block(
        &strangecoin_core::state::State::new(),
        &block,
        CHAIN_ID_MAINNET
    )
    .is_err());
}
