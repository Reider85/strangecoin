//! S5-core-P07 (ADR-0042 / SCIP-0007): validator-deposit codec, state-root
//! commitment (invariant #19), conservation and the pre-activation gate.

use strangecoin_core::consensus::CHAIN_ID_REGTEST;
use strangecoin_core::economics::staking::{
    stake_account_key, MIN_STAKE_ATOMIC, STAKE_ACCOUNT_PREFIX, STAKING_CONSENSUS_VERSION,
};
use strangecoin_core::error::CoreError;
use strangecoin_core::serialize::{
    deserialize_transaction_signed, serialize_transaction, serialize_transaction_signed, txid,
    TX_TAG_VALIDATOR_DEPOSIT,
};
use strangecoin_core::state::{apply_block, compute_state_root, root_after, unapply_block, State};
use strangecoin_core::types::{Block, Transaction};

const SUPPLY: u64 = 100 * MIN_STAKE_ATOMIC;

fn genesis() -> Block {
    let mut block = Block {
        index: 0,
        timestamp: 0,
        transactions: vec![Transaction::coinbase(
            "genesis",
            "alice",
            SUPPLY,
            CHAIN_ID_REGTEST,
        )],
        previous_hash: String::new(),
        hash: "genesis_hash".to_string(),
        nonce: 0,
        target: "ff".to_string(),
        consensus_version: 1,
        state_root: [0u8; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
        scip_signals: 0,
        base_fee_per_gas: 0,
    };
    block.tx_root = strangecoin_core::serialize::compute_tx_root(&block.transactions);
    block
}

fn deposit_block(index: u64, amount: u64, version: u32) -> Block {
    let mut block = Block {
        index,
        timestamp: index * 600,
        transactions: vec![
            Transaction::coinbase("coinbase", "miner", 0, CHAIN_ID_REGTEST),
            Transaction::validator_deposit("alice", "sc1validator", amount, 1, CHAIN_ID_REGTEST),
        ],
        previous_hash: format!("prev_{}", index - 1),
        hash: format!("hash_{}", index),
        nonce: 0,
        target: "ff".to_string(),
        consensus_version: version,
        state_root: [0u8; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
        scip_signals: 0,
        base_fee_per_gas: 0,
    };
    block.tx_root = strangecoin_core::serialize::compute_tx_root(&block.transactions);
    block
}

#[test]
fn validator_deposit_codec_is_tagged_and_round_trips() {
    let mut tx = Transaction::validator_deposit(
        "alice",
        "sc1validator",
        MIN_STAKE_ATOMIC,
        7,
        CHAIN_ID_REGTEST,
    );
    *tx.signature_mut() = vec![0xab; 65];
    let bytes = serialize_transaction(&tx);
    assert_eq!(bytes[0], 11, "shared FORMAT_VERSION must be 11");
    assert_eq!(bytes[1], TX_TAG_VALIDATOR_DEPOSIT);
    let decoded = deserialize_transaction_signed(&serialize_transaction_signed(&tx)).unwrap();
    assert_eq!(decoded, tx);
    assert_eq!(decoded.sender(), "alice");
    assert_eq!(decoded.receiver(), Some("sc1validator"));
    assert_eq!(decoded.value(), MIN_STAKE_ATOMIC);
    assert_ne!(txid(&tx), [0u8; 32]);
}

#[test]
fn deposit_is_committed_by_the_state_root_and_conserves_supply() {
    let genesis_state = apply_block(&State::new(), &genesis(), CHAIN_ID_REGTEST).unwrap();
    let supply_before = genesis_state.total_supply();
    let block = deposit_block(1, MIN_STAKE_ATOMIC, STAKING_CONSENSUS_VERSION);

    let expected_root = root_after(&genesis_state, &block, CHAIN_ID_REGTEST, true).unwrap();
    let applied = apply_block(&genesis_state, &block, CHAIN_ID_REGTEST).unwrap();
    assert_eq!(expected_root, compute_state_root(&applied.balances));

    let stake_key = stake_account_key("sc1validator");
    assert!(stake_key.starts_with(STAKE_ACCOUNT_PREFIX));
    assert_eq!(applied.get_balance(&stake_key), MIN_STAKE_ATOMIC);
    assert_eq!(
        applied.get_balance("alice"),
        supply_before - MIN_STAKE_ATOMIC
    );
    assert_eq!(applied.total_supply(), supply_before, "no mint on deposit");
    assert_eq!(applied.get_nonce("alice"), 1);
    assert_eq!(applied.receipts.len(), 2);
    assert_eq!(applied.receipts[1].value_transfers[0].to, stake_key);

    let restored = unapply_block(&applied, &block, CHAIN_ID_REGTEST).unwrap();
    assert_eq!(
        restored, genesis_state,
        "deposit rollback is an exact inverse"
    );
}

#[test]
fn deposit_before_activation_is_rejected() {
    let genesis_state = apply_block(&State::new(), &genesis(), CHAIN_ID_REGTEST).unwrap();
    let block = deposit_block(1, MIN_STAKE_ATOMIC, STAKING_CONSENSUS_VERSION - 1);
    assert!(matches!(
        apply_block(&genesis_state, &block, CHAIN_ID_REGTEST),
        Err(CoreError::StakingNotActive { height: 1 })
    ));
}

#[test]
fn deposit_bounds_are_enforced_during_apply() {
    let genesis_state = apply_block(&State::new(), &genesis(), CHAIN_ID_REGTEST).unwrap();
    let too_small = deposit_block(1, MIN_STAKE_ATOMIC - 1, STAKING_CONSENSUS_VERSION);
    assert!(matches!(
        apply_block(&genesis_state, &too_small, CHAIN_ID_REGTEST),
        Err(CoreError::BelowMinStake { .. })
    ));

    let too_large = deposit_block(1, 10 * MIN_STAKE_ATOMIC, STAKING_CONSENSUS_VERSION);
    assert!(matches!(
        apply_block(&genesis_state, &too_large, CHAIN_ID_REGTEST),
        Err(CoreError::AboveMaxStake { .. })
    ));
}

#[test]
fn ordinary_transfers_cannot_touch_the_reserved_stake_namespace() {
    let genesis_state = apply_block(&State::new(), &genesis(), CHAIN_ID_REGTEST).unwrap();
    for receiver in ["stake/sc1validator", "stake/"] {
        let mut block = deposit_block(1, MIN_STAKE_ATOMIC, STAKING_CONSENSUS_VERSION);
        block.transactions[1] = Transaction::transfer("alice", receiver, 1, 1, CHAIN_ID_REGTEST);
        block.tx_root = strangecoin_core::serialize::compute_tx_root(&block.transactions);
        assert!(matches!(
            apply_block(&genesis_state, &block, CHAIN_ID_REGTEST),
            Err(CoreError::UnsupportedTxType { .. })
        ));
    }
}

#[test]
fn validator_deposit_is_not_supported_at_genesis_or_by_stateless_witness() {
    let deposit = Transaction::validator_deposit(
        "alice",
        "sc1validator",
        MIN_STAKE_ATOMIC,
        1,
        CHAIN_ID_REGTEST,
    );
    let mut genesis_block = genesis();
    genesis_block.transactions.push(deposit);
    assert!(matches!(
        apply_block(&State::new(), &genesis_block, CHAIN_ID_REGTEST),
        Err(CoreError::UnsupportedTxType { .. })
    ));

    let block = deposit_block(1, MIN_STAKE_ATOMIC, STAKING_CONSENSUS_VERSION);
    let state = apply_block(&State::new(), &genesis(), CHAIN_ID_REGTEST).unwrap();
    let witness_err = strangecoin_core::build_witness(&state, &block).unwrap_err();
    assert!(matches!(witness_err, CoreError::UnsupportedTxType { .. }));
}
