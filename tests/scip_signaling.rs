//! S5-core-P01: SCIP on-chain signaling + activation registry (ADR-0037).
//!
//! Covers the КГ: 2016-block window + ≥75% work threshold (property),
//! reorg-safe closed windows, deterministic `sc_getScipStatus`, regtest-only
//! override, monotone/final activations and restart recovery.

mod common;

use common::*;
use proptest::prelude::*;
use std::collections::BTreeMap;
use strangecoin::blockchain::consensus_manager::ConsensusManager;
use strangecoin::consensus::{CHAIN_ID_MAINNET, CHAIN_ID_TESTNET};
use strangecoin::governance::{
    activation_height_for, evaluate_window, passes_threshold, registry_from_headers, window_bounds,
    ActivationRecord, ActivationRegistry, GovernanceError, DEFAULT_ACTIVATION_DELAY,
    SCIP_SUPPORT_DEN, SCIP_SUPPORT_NUM, SCIP_WINDOW_BLOCKS,
};
use strangecoin_api::backend::ChainBackend;
use strangecoin_core::serialize::{
    deserialize_header, header_hash, serialize_header, HEADER_WIRE_LEN,
};
use strangecoin_core::types::BlockHeader;

const SCIP_FEE_MARKET: u32 = 3;

fn signal_bit(id: u32) -> u64 {
    1u64 << id
}

fn window_headers(signaled: usize, signals: u64) -> Vec<BlockHeader> {
    (0..SCIP_WINDOW_BLOCKS)
        .map(|i| BlockHeader {
            index: i,
            timestamp: i * 600,
            previous_hash: "00".repeat(32),
            hash: String::new(),
            nonce: 0,
            target: hex::encode([0x0f; 32]),
            consensus_version: 1,
            state_root: [0; 32],
            tx_root: [0; 32],
            receipts_root: [0; 32],
            scip_signals: if (i as usize) < signaled { signals } else { 0 },
            base_fee_per_gas: 0,
        })
        .collect()
}

proptest! {
    /// ≥75% of cumulative work — not of block count. All headers here carry
    /// equal work, so the boundary must match the exact integer inequality.
    #[test]
    fn work_weighted_threshold_is_exact_at_every_count(signaled in 0u32..=SCIP_WINDOW_BLOCKS as u32) {
        let tally = evaluate_window(&window_headers(signaled as usize, signal_bit(SCIP_FEE_MARKET)), SCIP_FEE_MARKET);
        let expected = u64::from(signaled) * SCIP_SUPPORT_DEN as u64
            >= SCIP_WINDOW_BLOCKS * SCIP_SUPPORT_NUM as u64;
        prop_assert_eq!(passes_threshold(&tally), expected);
        prop_assert_eq!(tally.blocks, SCIP_WINDOW_BLOCKS as u32);
    }
}

#[test]
fn threshold_reached_in_one_window_activates_at_close_plus_delay() {
    let known = [(SCIP_FEE_MARKET, 2u32)];
    let (start, end) = window_bounds(0);
    assert_eq!((start, end), (0, 2015));

    let below = registry_from_headers(
        &window_headers(1511, signal_bit(SCIP_FEE_MARKET)),
        &ActivationRegistry::default(),
        &known,
        4,
    )
    .unwrap();
    assert!(below.activations.is_empty());

    let above = registry_from_headers(
        &window_headers(1512, signal_bit(SCIP_FEE_MARKET)),
        &ActivationRegistry::default(),
        &known,
        4,
    )
    .unwrap();
    assert_eq!(above.activations.len(), 1);
    assert_eq!(above.activations[0].activation_height, 2020);
    assert_eq!(above.activations[0].consensus_version, 2);
    assert_eq!(above.closed_windows.len(), 1);
    assert_eq!(activation_height_for(0, DEFAULT_ACTIVATION_DELAY), 4032);
}

#[test]
fn reorg_through_window_boundary_cannot_change_a_closed_window() {
    let known = [(SCIP_FEE_MARKET, 2u32)];
    let original = window_headers(1512, signal_bit(SCIP_FEE_MARKET));
    let registry =
        registry_from_headers(&original, &ActivationRegistry::default(), &known, 4).unwrap();
    let frozen = registry.closed_windows.get(&0).unwrap().clone();

    // A fork that rewrites the SAME window with different signal bits must
    // conflict — closed windows are frozen and never re-tallied.
    let fork = window_headers(1511, signal_bit(SCIP_FEE_MARKET));
    let mut tallies = BTreeMap::new();
    tallies.insert(SCIP_FEE_MARKET, evaluate_window(&fork, SCIP_FEE_MARKET));
    let mut conflict = registry.clone();
    assert_eq!(
        conflict.freeze_window(0, tallies.clone()),
        Err(GovernanceError::ClosedWindowConflict(0, SCIP_FEE_MARKET))
    );
    assert_eq!(
        registry_from_headers(&fork, &registry, &known, 4),
        Err(GovernanceError::ClosedWindowConflict(0, SCIP_FEE_MARKET))
    );

    // Replaying the identical window is idempotent (restart, not a fork).
    let replay = registry_from_headers(&original, &registry, &known, 4).unwrap();
    assert_eq!(replay, registry);
    assert_eq!(frozen, replay.closed_windows[&0]);
}

#[test]
fn activations_are_monotone_and_final() {
    let mut registry = ActivationRegistry::default();
    let record = ActivationRecord {
        scip_id: SCIP_FEE_MARKET,
        consensus_version: 2,
        activation_height: 2020,
    };
    registry.register(record).unwrap();
    registry.register(record).unwrap();
    assert_eq!(
        registry.register(ActivationRecord {
            activation_height: 9999,
            ..record
        }),
        Err(GovernanceError::NonMonotonicActivation(SCIP_FEE_MARKET))
    );
    assert_eq!(
        registry.revoke(SCIP_FEE_MARKET),
        Err(GovernanceError::RevocationForbidden(SCIP_FEE_MARKET))
    );
    let rules = registry.consensus_rules();
    let manager = ConsensusManager::with_registry(registry);
    assert_eq!(manager.expected_version(2019), 1);
    assert_eq!(manager.expected_version(2020), 2);
    assert!(rules.activations.contains_key(&2020));
}

#[test]
fn devnet_override_is_regtest_only_and_persists_across_restart() {
    let dir = TestDir::new("scip");
    let facade = create_test_blockchain(dir.path());
    // Refuse without the explicit devnet flag even on regtest.
    assert!(facade.force_scip_activation(SCIP_FEE_MARKET, 10).is_err());
    facade.set_devnet_enabled(true).unwrap();
    facade.force_scip_activation(SCIP_FEE_MARKET, 10).unwrap();
    // A second activation with a different height is rejected (monotone).
    assert!(facade.force_scip_activation(SCIP_FEE_MARKET, 20).is_err());
    assert_eq!(facade.scip_registry().activations[0].activation_height, 10);

    let rules = facade.rules();
    assert_eq!(rules.expected_version(9), 1);
    assert_eq!(rules.expected_version(10), 2);

    drop(facade);
    let reopened = create_test_blockchain(dir.path());
    assert_eq!(
        reopened.scip_registry().activations[0].activation_height,
        10,
        "activation must survive restart via the meta CF"
    );

    // Fail-closed outside regtest (and on a non-devnet node).
    for chain_id in [CHAIN_ID_MAINNET, CHAIN_ID_TESTNET] {
        let other_dir = TestDir::new("scip");
        let other = create_test_blockchain_for_network(other_dir.path(), chain_id);
        assert!(
            other.force_scip_activation(SCIP_FEE_MARKET, 10).is_err(),
            "SCIP-{SCIP_FEE_MARKET} override must fail on chain_id {chain_id}"
        );
    }
}

#[test]
fn scip_status_is_byte_identical_and_honest() {
    let dir = TestDir::new("scip");
    let facade = create_test_blockchain(dir.path());
    facade.set_devnet_enabled(true).unwrap();
    facade.force_scip_activation(SCIP_FEE_MARKET, 10).unwrap();

    let first =
        serde_json::to_string(&ChainBackend::scip_status(&facade, SCIP_FEE_MARKET).unwrap())
            .unwrap();
    let second =
        serde_json::to_string(&ChainBackend::scip_status(&facade, SCIP_FEE_MARKET).unwrap())
            .unwrap();
    assert_eq!(first, second);
    assert!(first.contains("\"activation_height\":10"));
    assert!(ChainBackend::scip_status(&facade, 0).is_none());
}

#[test]
fn signal_bits_are_committed_to_the_canonical_header() {
    let dir = TestDir::new("scip");
    let facade = create_test_blockchain(dir.path());
    let before = facade.tip_height().unwrap();
    craft_block_at_with_signals(&facade, vec![], 1, signal_bit(SCIP_FEE_MARKET));
    assert_eq!(facade.tip_height().unwrap(), before + 1);

    let block = facade
        .chain_snapshot()
        .pop()
        .expect("crafted block must be in the in-memory chain");
    assert_eq!(block.scip_signals, signal_bit(SCIP_FEE_MARKET));
    let bytes = serialize_header(&block.header());
    assert_eq!(bytes.len(), HEADER_WIRE_LEN);
    let decoded = deserialize_header(&bytes).unwrap();
    assert_eq!(decoded.scip_signals, signal_bit(SCIP_FEE_MARKET));
    assert_eq!(decoded.hash, hex::encode(header_hash(&block.header())));

    // The signal bit changes the PoW commitment, so a forged unset bit is
    // rejected by the header-hash check on the next block.
    let mut tampered = block.clone();
    tampered.scip_signals = 0;
    assert_ne!(
        strangecoin_core::serialize::block_hash(&tampered),
        strangecoin_core::serialize::block_hash(&block)
    );
}
