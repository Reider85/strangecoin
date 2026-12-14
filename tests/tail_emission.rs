//! S5-core-P02: tail emission activation through the SCIP mechanism (ADR-0038).
//!
//! Covers the КГ: signaling threshold for SCIP-4, formula switch at the
//! activation height on devnet, deterministic `sc_getEmissionInfo`, one-shot
//! EventBus event and invariant #6 (covered by the core property suite).

mod common;

use common::*;
use strangecoin::consensus::CHAIN_ID_REGTEST;
use strangecoin::events::NodeEvent;
use strangecoin::governance::{
    evaluate_window, passes_threshold, registry_from_headers, window_bounds, ActivationRegistry,
    SCIP_WINDOW_BLOCKS, STAGE5_SCIP_VERSIONS,
};
use strangecoin::Transaction;
use strangecoin_api::backend::ChainBackend;
use strangecoin_api::sc::dispatch;
use strangecoin_core::economics::emission::{
    block_reward_at_height_with_gate, TAIL_EMISSION_CONSENSUS_VERSION,
};
use strangecoin_core::types::BlockHeader;

const SCIP_TAIL_EMISSION: u32 = 4;

fn signal_bit(id: u32) -> u64 {
    1u64 << id
}

fn window_headers(signaled: u64) -> Vec<BlockHeader> {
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
            scip_signals: if i < signaled {
                signal_bit(SCIP_TAIL_EMISSION)
            } else {
                0
            },
            base_fee_per_gas: 0,
        })
        .collect()
}

#[test]
fn scip4_signaling_window_activates_tail_at_close_plus_delay() {
    let (start, end) = window_bounds(0);
    assert_eq!((start, end), (0, 2015));

    assert!(!passes_threshold(&evaluate_window(
        &window_headers(1511),
        SCIP_TAIL_EMISSION
    )));
    assert!(passes_threshold(&evaluate_window(
        &window_headers(1512),
        SCIP_TAIL_EMISSION
    )));

    let registry = registry_from_headers(
        &window_headers(1512),
        &ActivationRegistry::default(),
        STAGE5_SCIP_VERSIONS,
        4,
    )
    .unwrap();
    let record = registry
        .record_for(SCIP_TAIL_EMISSION)
        .expect("SCIP-4 must activate at the ≥75% threshold");
    assert_eq!(record.activation_height, 2020);
    assert_eq!(record.consensus_version, TAIL_EMISSION_CONSENSUS_VERSION);
}

#[test]
fn activation_gate_switches_reward_phase_and_event_once() {
    let dir = TestDir::new("tail-emission");
    let facade = create_test_blockchain(dir.path());
    let keypairs = generate_keypairs(1);
    let addr = keypairs[0].0.clone();
    assert!(facade.grant_initial_balance_to_first_wallet(&addr).unwrap());
    facade.set_devnet_enabled(true).unwrap();

    let activation_height = facade.tip_height().unwrap() + 3;
    facade
        .force_scip_activation(SCIP_TAIL_EMISSION, activation_height)
        .unwrap();
    let events = facade.event_bus().subscribe();

    for height in (facade.tip_height().unwrap() + 1)..=activation_height {
        let active = height >= activation_height;
        let supply_before = facade.total_supply();
        let expected =
            block_reward_at_height_with_gate(height, supply_before, CHAIN_ID_REGTEST, active);

        // S5-core-P03: SCIP-3 is also active at the tail activation height.
        // A zero-value Call to a plain EOA has `gas_used = 0`, so it keeps
        // this P02 reward test independent of the EIP-1559 fee charge while
        // still satisfying the mempool's base-fee floor on the fee cap.
        let base_fee = facade
            .chain_snapshot()
            .last()
            .map(|block| block.base_fee_per_gas)
            .unwrap_or(0);
        let mut tx = Transaction::call(
            &addr,
            "recipient",
            Vec::new(),
            0,
            1,
            height - 1,
            CHAIN_ID_REGTEST,
        );
        if let Transaction::Call(ref mut call) = tx {
            call.max_fee_per_gas = base_fee;
        }
        sign_transaction(&mut tx, &keypairs[0].1);
        facade.apply_tx(tx).unwrap();
        mine_current(&facade);

        let issued = facade.total_supply() - supply_before;
        assert_eq!(
            issued, expected,
            "height {height} reward must use the gated formula"
        );
        if active {
            assert!(issued > 0, "activation must make devnet coinbase non-zero");
        } else {
            assert_eq!(issued, 0, "pre-activation regtest reward stays zero");
        }

        let version = if active {
            TAIL_EMISSION_CONSENSUS_VERSION
        } else {
            1
        };
        assert_eq!(facade.rules().expected_version(height), version);
        assert_eq!(
            facade
                .scip_registry()
                .is_activated(SCIP_TAIL_EMISSION, height),
            active
        );

        let info = ChainBackend::emission_info(&facade, height).unwrap();
        assert_eq!(info.height, height);
        assert_eq!(info.phase, if active { "tail" } else { "initial" });
        assert_eq!(info.block_reward, expected);
    }

    let published: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).collect();
    let activations: Vec<_> = published
        .iter()
        .filter(|event| matches!(event, NodeEvent::TailEmissionActivated { .. }))
        .collect();
    assert_eq!(
        activations.len(),
        1,
        "activation event must fire exactly once"
    );
    assert!(matches!(
        activations[0],
        NodeEvent::TailEmissionActivated { activation_height: h } if *h == activation_height
    ));

    assert!(facade.validate_chain(), "chain stays valid across the fork");
}

#[test]
fn emission_info_rpc_is_deterministic_and_forecasts_both_phases() {
    let dir = TestDir::new("tail-rpc");
    let facade = create_test_blockchain(dir.path());
    facade.set_devnet_enabled(true).unwrap();
    facade
        .force_scip_activation(SCIP_TAIL_EMISSION, 10)
        .unwrap();

    let initial = dispatch(
        "sc_getEmissionInfo",
        Some(&serde_json::json!(["0x9"])),
        &facade,
    )
    .unwrap()
    .to_string();
    let tail = dispatch(
        "sc_getEmissionInfo",
        Some(&serde_json::json!(["0xa"])),
        &facade,
    )
    .unwrap()
    .to_string();
    let repeated = dispatch(
        "sc_getEmissionInfo",
        Some(&serde_json::json!(["0xa"])),
        &facade,
    )
    .unwrap()
    .to_string();
    assert_eq!(tail, repeated, "repeated forecast must be byte-identical");
    assert!(initial.contains("\"phase\":\"initial\""));
    assert!(tail.contains("\"phase\":\"tail\""));
    assert!(tail.contains("\"activationHeight\":\"0xa\""));
    assert_ne!(initial, tail);
}

#[test]
fn version_order_guard_rejects_a_higher_version_activating_before_tail() {
    let dir = TestDir::new("tail-order");
    let facade = create_test_blockchain(dir.path());
    facade.set_devnet_enabled(true).unwrap();
    facade.force_scip_activation(6, 10).unwrap();
    assert!(
        facade
            .force_scip_activation(SCIP_TAIL_EMISSION, 20)
            .is_err(),
        "SCIP-6 (version 5) must not activate before SCIP-4 (version 3)"
    );
}
