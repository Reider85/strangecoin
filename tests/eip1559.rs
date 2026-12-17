//! S5-core-P03: EIP-1559 dynamic base fee market (ADR-0039, SCIP-0003).
//!
//! Covers the Р С™Р вЂњ: Р’В±1/8 + floor base-fee movement, invariant #20 tamper
//! rejection in consensus, deterministic fee-history/gas-price outputs,
//! tip-based RBF, burn accounting against total supply and the
//! `agent_estimateTaskCost` РІвЂ вЂќ `eth_gasPrice` parity (no fixed constant).

mod common;

use common::*;
use proptest::prelude::*;
use serde_json::json;
use strangecoin::blockchain::block_executor::{now_secs, validate_and_apply, BlockView};
use strangecoin::consensus::CHAIN_ID_REGTEST;
use strangecoin::mempool::{InsertOutcome, Mempool};
use strangecoin::Transaction;
use strangecoin_api::backend::AgentBackend;
use strangecoin_api::eth;
use strangecoin_core::economics::fee_market::{
    next_base_fee, tx_gas_limit, DEFAULT_BASE_FEE_FLOOR, FEE_MARKET_CONSENSUS_VERSION,
    TRANSFER_GAS_COST,
};
use strangecoin_core::state::{apply_block, compute_state_root, receipts_root, State};
use strangecoin_core::types::{Account, Block};
use strangecoin_core::vm::BLOCK_GAS_LIMIT;

const SCIP_FEE_MARKET: u32 = 3;

proptest! {
    /// A 1000-block demand sweep never changes the base fee by more than
    /// `max(1, parent/8)` and never drops below the floor.
    #[test]
    fn base_fee_is_bounded_by_one_eighth_and_floored(
        start in 1u64..1_000_000_000,
        loads in prop::collection::vec(0u64..=BLOCK_GAS_LIMIT, 1000)
    ) {
        let mut base = start;
        for used in loads {
            let next = next_base_fee(base, used, BLOCK_GAS_LIMIT, DEFAULT_BASE_FEE_FLOOR);
            let allowance = (base / 8).max(1);
            prop_assert!(next >= base.saturating_sub(allowance).max(DEFAULT_BASE_FEE_FLOOR));
            prop_assert!(next <= base.saturating_add(allowance));
            base = next;
        }
    }
}

#[test]
fn activation_switches_the_base_fee_and_burns_the_base_leg() {
    let keypairs = generate_keypairs(1);
    let address = keypairs[0].0.clone();
    let target = "ff".repeat(32);
    let mut parent = Block {
        scip_signals: 0,
        base_fee_per_gas: 512,
        index: 0,
        timestamp: 0,
        transactions: vec![Transaction::coinbase(
            "genesis",
            "miner",
            1000,
            CHAIN_ID_REGTEST,
        )],
        previous_hash: "0".repeat(64),
        hash: String::new(),
        nonce: 0,
        target: target.clone(),
        consensus_version: FEE_MARKET_CONSENSUS_VERSION,
        state_root: [0u8; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
    };
    parent.tx_root = strangecoin_core::serialize::compute_tx_root(&parent.transactions);
    parent.hash = hex::encode(strangecoin_core::serialize::block_hash(&parent));

    // SCIP-3 is active (header version 2): a funded sender with no receipts on
    // the parent gives parent gas 0 and an expected base fee of 448.
    let before = next_base_fee(
        parent.base_fee_per_gas,
        0,
        BLOCK_GAS_LIMIT,
        DEFAULT_BASE_FEE_FLOOR,
    );
    assert_eq!(before, 448);
    let mut parent_state = State::new();
    parent_state.set_balance(&address, 1_000_000_000);

    // 47 transfers (987_000 gas) push demand above the 50% target.
    let mut transactions = vec![Transaction::coinbase(
        "coinbase",
        "miner",
        0,
        CHAIN_ID_REGTEST,
    )];
    for index in 0..47u64 {
        let mut tx = Transaction::transfer(&address, "recipient", 0, index, CHAIN_ID_REGTEST);
        if let Transaction::Transfer(ref mut inner) = tx {
            inner.max_fee_per_gas = before;
        }
        sign_transaction(&mut tx, &keypairs[0].1);
        transactions.push(tx);
    }
    let mut child = Block {
        scip_signals: 0,
        base_fee_per_gas: before,
        index: 1,
        timestamp: 1,
        transactions,
        previous_hash: parent.hash.clone(),
        hash: String::new(),
        nonce: 0,
        target,
        consensus_version: FEE_MARKET_CONSENSUS_VERSION,
        state_root: [0u8; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
    };
    child.tx_root = strangecoin_core::serialize::compute_tx_root(&child.transactions);
    let pre_apply = apply_block(&parent_state, &child, CHAIN_ID_REGTEST).unwrap();
    child.state_root = compute_state_root(&pre_apply.balances);
    child.receipts_root = receipts_root(&pre_apply.receipts);
    child.hash = hex::encode(strangecoin_core::serialize::block_hash(&child));

    let view = BlockView::new(
        std::slice::from_ref(&parent),
        now_secs(),
        false,
        FEE_MARKET_CONSENSUS_VERSION,
        CHAIN_ID_REGTEST,
    );
    let supply_before = parent_state.total_supply();
    let balance_before = parent_state.get_balance(&address);
    let post = validate_and_apply(&parent_state, &child, &view).unwrap();
    let gas: u64 = child
        .transactions
        .iter()
        .filter(|tx| !tx.is_coinbase())
        .map(tx_gas_limit)
        .sum();
    let after = next_base_fee(
        child.base_fee_per_gas,
        gas,
        BLOCK_GAS_LIMIT,
        DEFAULT_BASE_FEE_FLOOR,
    );
    assert!(
        after > child.base_fee_per_gas,
        "high demand must raise the base fee"
    );
    let burned = before.saturating_mul(TRANSFER_GAS_COST).saturating_mul(47);
    assert_eq!(supply_before - post.total_supply(), burned);
    assert_eq!(balance_before - post.get_balance(&address), burned);
    assert_eq!(gas, 47 * TRANSFER_GAS_COST);
}

#[test]
fn tampered_base_fee_is_rejected_by_consensus() {
    let target = "ff".repeat(32);
    let mut parent = Block {
        scip_signals: 0,
        base_fee_per_gas: 4096,
        index: 0,
        timestamp: 0,
        transactions: vec![Transaction::coinbase(
            "genesis",
            "miner",
            1000,
            CHAIN_ID_REGTEST,
        )],
        previous_hash: "0".repeat(64),
        hash: String::new(),
        nonce: 0,
        target: target.clone(),
        consensus_version: FEE_MARKET_CONSENSUS_VERSION,
        state_root: [0u8; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
    };
    parent.tx_root = strangecoin_core::serialize::compute_tx_root(&parent.transactions);
    parent.hash = hex::encode(strangecoin_core::serialize::block_hash(&parent));

    let genesis_view = BlockView::new(
        &[],
        now_secs(),
        false,
        FEE_MARKET_CONSENSUS_VERSION,
        CHAIN_ID_REGTEST,
    );
    let parent_state = validate_and_apply(&State::new(), &parent, &genesis_view).unwrap();
    let expected = next_base_fee(
        parent.base_fee_per_gas,
        0,
        BLOCK_GAS_LIMIT,
        DEFAULT_BASE_FEE_FLOOR,
    );

    let mut child = Block {
        scip_signals: 0,
        base_fee_per_gas: expected,
        index: 1,
        timestamp: 1,
        transactions: vec![Transaction::coinbase(
            "coinbase",
            "miner",
            0,
            CHAIN_ID_REGTEST,
        )],
        previous_hash: parent.hash.clone(),
        hash: String::new(),
        nonce: 0,
        target,
        consensus_version: FEE_MARKET_CONSENSUS_VERSION,
        state_root: [0u8; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
    };
    child.tx_root = strangecoin_core::serialize::compute_tx_root(&child.transactions);
    let post = apply_block(&parent_state, &child, CHAIN_ID_REGTEST).unwrap();
    child.state_root = compute_state_root(&post.balances);
    child.receipts_root = receipts_root(&post.receipts);
    child.hash = hex::encode(strangecoin_core::serialize::block_hash(&child));
    let child_view = BlockView::new(
        std::slice::from_ref(&parent),
        now_secs(),
        false,
        FEE_MARKET_CONSENSUS_VERSION,
        CHAIN_ID_REGTEST,
    );
    validate_and_apply(&parent_state, &child, &child_view).expect("correct base fee applies");

    let mut tampered = child.clone();
    tampered.base_fee_per_gas += 1;
    tampered.hash = hex::encode(strangecoin_core::serialize::block_hash(&tampered));
    let err = validate_and_apply(&parent_state, &tampered, &child_view)
        .expect_err("forged base fee must be rejected");
    assert!(
        err.to_string().contains("base fee mismatch"),
        "unexpected error: {err}"
    );
}

#[test]
fn seeded_regtest_base_fee_does_not_gate_transactions_before_scip3() {
    let dir = TestDir::new("eip1559-pre-activation");
    let facade = create_test_blockchain(dir.path());
    assert_eq!(facade.tip().unwrap().base_fee_per_gas, 512);
    let (addr, key) = generate_keypair();
    facade.with_state_cache_mut(|sc| sc.credit(&addr, 1_000_000));
    let mut tx = Transaction::transfer(&addr, "recipient", 100, 1, CHAIN_ID_REGTEST);
    sign_transaction(&mut tx, &key);
    facade
        .apply_tx(tx)
        .expect("zero-fee tx must be admitted before SCIP-3 activation");
    assert_eq!(facade.mempool_len(), 1);
}

#[test]
fn rbf_replaces_by_tip_not_by_serialized_length() {
    let keypairs = generate_keypairs(1);
    let sender = keypairs[0].0.clone();
    let account = Account::eoa(10_000_000, 0);
    let mut pool = Mempool::new(CHAIN_ID_REGTEST);
    pool.set_base_fee(100);
    pool.set_fee_active(true);

    let mut original = Transaction::transfer(&sender, "receiver", 10, 1, CHAIN_ID_REGTEST);
    if let Transaction::Transfer(ref mut tx) = original {
        tx.max_fee_per_gas = 200;
        tx.max_priority_fee_per_gas = 10;
    }
    sign_transaction(&mut original, &keypairs[0].1);
    assert_eq!(
        pool.insert(original.clone(), &account).unwrap(),
        InsertOutcome::Accepted
    );

    let mut too_low = original.clone();
    if let Transaction::Transfer(ref mut tx) = too_low {
        tx.max_priority_fee_per_gas = 12;
    }
    sign_transaction(&mut too_low, &keypairs[0].1);
    assert!(pool.insert(too_low, &account).is_err());

    let mut bumped = original.clone();
    if let Transaction::Transfer(ref mut tx) = bumped {
        tx.max_priority_fee_per_gas = 14;
    }
    sign_transaction(&mut bumped, &keypairs[0].1);
    assert!(matches!(
        pool.insert(bumped, &account).unwrap(),
        InsertOutcome::Replaced(_)
    ));
}

#[test]
fn fee_history_and_gas_price_are_byte_identical() {
    let dir = TestDir::new("eip1559-rpc");
    let facade = create_test_blockchain(dir.path());
    facade.set_devnet_enabled(true).unwrap();
    facade
        .force_scip_activation(SCIP_FEE_MARKET, facade.tip_height() + 1)
        .unwrap();
    craft_block_at_with_signals(&facade, vec![], 1, 0);
    craft_block_at_with_signals(&facade, vec![], 2, 0);

    let first = serde_json::to_string(&eth::fee_history(&facade, 8, &[50, 100])).unwrap();
    let second = serde_json::to_string(&eth::fee_history(&facade, 8, &[50, 100])).unwrap();
    assert_eq!(first, second, "fee history must be deterministic");
    assert!(first.contains("baseFeePerGas"));
    assert!(first.contains("gasUsedRatio"));
    assert!(first.contains("reward"));

    let gas_price = eth::gas_price(&facade);
    let quote = facade.current_fee().expect("facade has a fee quote");
    assert_eq!(
        gas_price,
        quote
            .base_fee_per_gas
            .saturating_add(quote.suggested_tip_per_gas),
        "eth_gasPrice must match the agent fee quote"
    );
    let params = json!(["0x8", "latest", [50, 100]]);
    let dispatched = eth::dispatch("eth_feeHistory", Some(&params), &facade).unwrap();
    assert_eq!(serde_json::to_string(&dispatched).unwrap(), first);
}
