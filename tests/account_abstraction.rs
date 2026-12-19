//! S5-core-P05 / ADR-0041 / SCIP-0006 end-to-end evidence.
//!
//! Covers SCIP-6 activation gating, UserOp pool isolation (#32), paymaster
//! solvency-before-inclusion (#33), bundle → block → receipt, bounded
//! validation gas, and the unchanged `agent_signAndSubmitBatch` batch codec.

use strangecoin::error::StrangecoinError;
use strangecoin::governance::STAGE5_SCIP_VERSIONS;
use strangecoin::test_support::{craft_block_at, create_test_blockchain, TestDir};
use strangecoin_core::aa::{
    encode_user_op, user_op_hash, UserGasLimits, UserOperation, VALIDATE_USER_OP_GAS_LIMIT,
};
use strangecoin_core::error::CoreError;

fn op(nonce: u64, tip: u64) -> UserOperation {
    UserOperation {
        sender: "sc1aaaccount".to_string(),
        nonce,
        init_code: Vec::new(),
        call_data: vec![1, 2, 3, 4],
        gas_limits: UserGasLimits {
            validation: 1_000,
            execution: 21_000,
        },
        max_fee_per_gas: 1_000,
        max_priority_fee_per_gas: tip,
        paymaster_and_data: Vec::new(),
        signature: vec![0; 64],
    }
}

/// Activate the Stage 5 consensus versions in allocation order on regtest.
fn activate_stage5(facade: &strangecoin::BlockchainFacade) {
    let base = facade.tip().map(|block| block.index + 1).unwrap_or(1);
    // All at the same height: `consensus_rules()` resolves ties by max
    // consensus version (5), so the very next block is AA-active.
    for (id, _version) in STAGE5_SCIP_VERSIONS {
        facade
            .force_scip_activation(*id, base)
            .expect("regtest SCIP override");
    }
    facade.set_aa_mode(true);
    facade.set_bundler_key(Some(secp256k1::SecretKey::from_slice(&[0xA1; 32]).unwrap()));
}

#[test]
fn entry_point_userops_are_gated_by_scip6_activation() {
    let dir = TestDir::new("aa-activation");
    let facade = create_test_blockchain(dir.path());
    facade.set_devnet_enabled(true).unwrap();
    facade.set_aa_mode(true);
    assert!(matches!(
        facade.submit_user_op(op(1, 10)),
        Err(StrangecoinError::AaNotActive { .. })
    ));
    activate_stage5(&facade);
    let id = facade.submit_user_op(op(1, 10)).expect("active AA pool");
    assert_eq!(id, user_op_hash(&op(1, 10)));
}

#[test]
fn userop_pool_is_isolated_from_the_transaction_pool() {
    let dir = TestDir::new("aa-isolation");
    let facade = create_test_blockchain(dir.path());
    facade.set_devnet_enabled(true).unwrap();
    activate_stage5(&facade);
    assert!(facade.submit_user_op(op(1, 10)).is_ok());
    assert_eq!(facade.user_op_pool_len(), 1);
    assert!(
        facade.mempool_transactions().is_empty(),
        "candidate #32: a UserOp must never enter the tx mempool"
    );
    assert!(facade.user_op_by_hash(&user_op_hash(&op(1, 10))).is_some());
}

#[test]
fn paymaster_solvency_is_checked_before_inclusion() {
    let dir = TestDir::new("aa-solvency");
    let facade = create_test_blockchain(dir.path());
    facade.set_devnet_enabled(true).unwrap();
    activate_stage5(&facade);

    let mut sponsored = op(1, 10);
    // ADR-0032: paymasterAndData is the canonical sponsor envelope whose
    // deposit is read from on-chain contract storage (candidate #33).
    let addr = "sc1paymaster";
    sponsored.paymaster_and_data =
        strangecoin_core::aa::encode_paymaster_data(addr, 0, [0u8; 65], &[]).unwrap();

    assert!(matches!(
        facade.submit_user_op(sponsored.clone()),
        Err(StrangecoinError::InvalidUserOp(_))
    ));
    facade.seed_paymaster_deposit(addr, &sponsored.sender, 22_000, [1u8; 33]);
    assert!(facade.submit_user_op(sponsored).is_ok());
}

#[test]
fn validation_gas_is_bounded_and_bundle_reaches_a_block_receipt() {
    let dir = TestDir::new("aa-bundle");
    let facade = create_test_blockchain(dir.path());
    facade.set_devnet_enabled(true).unwrap();
    let bundler_key = strangecoin::devnet_core::dev_account_secret(0).unwrap();
    let bundler_address = strangecoin::devnet_core::dev_account_address(0).unwrap();
    facade
        .devnet_prefund(std::slice::from_ref(&bundler_address), 10_000, 1)
        .unwrap();
    facade.dev_set_tip_base_fee(1).unwrap();
    activate_stage5(&facade);
    facade.set_bundler_key(Some(bundler_key));

    let mut greedy = op(1, 10);
    greedy.gas_limits.validation = VALIDATE_USER_OP_GAS_LIMIT + 1;
    assert!(matches!(
        facade.submit_user_op(greedy),
        Err(StrangecoinError::InvalidUserOp(_))
    ));

    // Small bounds keep the fee reservation under the regtest prefund budget.
    let mut accepted = op(1, 0);
    accepted.gas_limits = UserGasLimits {
        validation: 100,
        execution: 1_000,
    };
    accepted.max_fee_per_gas = 1;
    accepted.max_priority_fee_per_gas = 0;
    let id = facade.submit_user_op(accepted.clone()).unwrap();
    let plan = strangecoin::bundler::plan_bundle(
        vec![accepted],
        facade.chain_id(),
        facade.get_nonce(&bundler_address) + 1,
        0,
        &bundler_key,
    )
    .expect("signed bundle");
    assert!(strangecoin_core::consensus::verify_transaction(&plan.transaction).is_ok());
    craft_block_at(&facade, vec![plan.transaction], 1);
    let receipt = facade.user_op_receipt(&id).expect("tip-only receipt");
    assert_eq!(receipt.block_height, facade.tip().unwrap().index);
    // No account code is installed at the op sender: EntryPoint delegated
    // validation fails honestly (never a fabricated success).
    assert_ne!(receipt.status, strangecoin_core::TxStatus::Success);
}

#[test]
fn codec_and_batch_semantics_are_stable() {
    let original = op(7, 10);
    let bytes = encode_user_op(&original).unwrap();
    assert_eq!(
        strangecoin_core::aa::decode_user_op(&bytes).unwrap(),
        original
    );
    // Batch path stays independent of the new EntryPoint path; selector
    // stability itself is pinned in core (`batch::tests` golden vector).
    assert_ne!(
        strangecoin_core::batch::execute_selector(),
        strangecoin_core::aa::entry_point_selector()
    );
    let _ = CoreError::UserOpNotActive { height: 1 };
}
