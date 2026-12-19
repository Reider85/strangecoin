//! S5-core-P07 / ADR-0042 / SCIP-0007 end-to-end evidence.
//!
//! Covers the pre-activation rejection, the state-root-committed deposit ledger
//! (invariant #19), conservation, honest `sc_getValidatorSet`/`sc_getDeposit`
//! responses, and the pure-core withdrawal function.

use serde_json::json;
use strangecoin::error::StrangecoinError;
use strangecoin::governance::STAGE5_SCIP_VERSIONS;
use strangecoin::test_support::{craft_block_at, create_test_blockchain, TestDir};
use strangecoin_api::backend::MockChainBackend;
use strangecoin_api::sc::dispatch;
use strangecoin_core::economics::staking::{
    apply_deposit, apply_withdrawal, stake_account_key, WithdrawalIntent, MIN_STAKE_ATOMIC,
    STAKING_CONSENSUS_VERSION,
};
use strangecoin_core::state::compute_state_root;
use strangecoin_core::Transaction;

fn activate_stage5(facade: &strangecoin::BlockchainFacade) {
    let base = facade.tip().map(|block| block.index + 1).unwrap_or(1);
    for (id, _version) in STAGE5_SCIP_VERSIONS {
        facade
            .force_scip_activation(*id, base)
            .expect("regtest SCIP override");
    }
}

const PREFUND: u64 = 20_000 * 100_000_000;

fn funded_facade(tag: &str) -> (TestDir, strangecoin::BlockchainFacade, String, String) {
    let dir = TestDir::new(tag);
    let facade = create_test_blockchain(dir.path());
    facade.set_devnet_enabled(true).unwrap();
    let payer = strangecoin::devnet_core::dev_account_address(0).unwrap();
    let validator = strangecoin::devnet_core::dev_account_address(1).unwrap();
    facade.with_state_cache_mut(|cache| cache.credit("initial_wallet_address", PREFUND));
    facade
        .devnet_prefund(std::slice::from_ref(&payer), PREFUND, 1)
        .unwrap();
    (dir, facade, payer, validator)
}

#[test]
fn validator_deposit_is_gated_and_committed_to_the_state_root() {
    let (_dir, facade, payer, validator) = funded_facade("staking-activation");
    let supply_before = facade.total_supply();
    let chain_id = facade.chain_id();
    let mut tx = Transaction::validator_deposit(&payer, &validator, MIN_STAKE_ATOMIC, 1, chain_id);
    if let Transaction::ValidatorDeposit(ref mut deposit) = tx {
        deposit.max_fee_per_gas = 1;
        deposit.max_priority_fee_per_gas = 0;
    }
    strangecoin::test_support::sign_transaction(
        &mut tx,
        &strangecoin::devnet_core::dev_account_secret(0).unwrap(),
    );

    assert!(matches!(
        facade.apply_tx(tx.clone()),
        Err(StrangecoinError::StakingNotActive { .. })
    ));

    activate_stage5(&facade);
    facade.dev_set_tip_base_fee(1).unwrap();
    facade
        .apply_tx(tx.clone())
        .expect("deposit admitted after SCIP-7");
    let parent_state = facade.with_state_cache_mut(|cache| cache.to_state());
    craft_block_at(&facade, vec![tx], 2);

    let stake_key = stake_account_key(&validator);
    assert_eq!(facade.get_balance(&stake_key), MIN_STAKE_ATOMIC);
    assert_eq!(facade.get_balance(&payer), PREFUND - MIN_STAKE_ATOMIC);
    assert_eq!(
        facade.total_supply(),
        supply_before,
        "deposit mints nothing"
    );
    assert_eq!(facade.get_nonce(&payer), 1);

    let tip = facade.tip().expect("crafted block is the tip");
    assert_eq!(tip.consensus_version, STAKING_CONSENSUS_VERSION);
    let expected_root =
        strangecoin_core::state::root_after(&parent_state, &tip, facade.chain_id(), true)
            .expect("pure core recomputes the committed root");
    assert_eq!(tip.state_root, expected_root);
    let applied =
        strangecoin_core::state::apply_block(&parent_state, &tip, facade.chain_id()).unwrap();
    assert_eq!(tip.state_root, compute_state_root(&applied.balances));

    let set = facade.validator_set();
    assert_eq!(set.len(), 1);
    assert_eq!(set[0].validator, validator);
    assert_eq!(set[0].amount, MIN_STAKE_ATOMIC);
    assert_eq!(facade.validator_deposit(&validator), MIN_STAKE_ATOMIC);
    assert_eq!(facade.validator_deposit("sc1unknown"), 0);
}

#[test]
fn validator_set_rpc_reports_real_deposits_and_pos_inactive() {
    let mut backend = MockChainBackend::default();
    backend.accounts.insert(
        stake_account_key("sc1validator"),
        strangecoin_core::Account::eoa(MIN_STAKE_ATOMIC, 0),
    );
    let set = dispatch("sc_getValidatorSet", None, &backend).unwrap();
    assert_eq!(set["pos_active"], false);
    assert_eq!(set["scip_id"], 7);
    assert_eq!(set["validators"][0]["validator"], "sc1validator");
    assert_eq!(
        serde_json::to_string(&set).unwrap(),
        serde_json::to_string(&dispatch("sc_getValidatorSet", None, &backend).unwrap()).unwrap(),
        "RPC output must be byte-identical",
    );
    let deposit = dispatch("sc_getDeposit", Some(&json!(["sc1validator"])), &backend).unwrap();
    assert_eq!(deposit["deposited"], true);
    assert_eq!(deposit["amount"], format!("0x{:x}", MIN_STAKE_ATOMIC));
    let unknown = dispatch("sc_getDeposit", Some(&json!(["sc1none"])), &backend).unwrap();
    assert_eq!(unknown["deposited"], false);
    assert_eq!(unknown["amount"], "0x0");
}

#[test]
fn pure_core_withdrawal_is_free_and_exact() {
    let staked = apply_deposit(0, MIN_STAKE_ATOMIC).unwrap();
    let intent = WithdrawalIntent {
        validator: "sc1validator".to_string(),
        amount: MIN_STAKE_ATOMIC,
        requested_height: 0,
    };
    assert_eq!(apply_withdrawal(staked, &intent).unwrap(), 0);
    assert!(apply_withdrawal(
        staked,
        &WithdrawalIntent {
            amount: MIN_STAKE_ATOMIC + 1,
            ..intent
        }
    )
    .is_err());
}
