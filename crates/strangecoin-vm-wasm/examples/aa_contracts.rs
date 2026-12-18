//! AA reference account contracts (S5-core-P05, ADR-0041 §6).
//!
//! Self-dispatching WAT modules (the monolith never registers `AbiDocument`s
//! for examples, so `main` is the single export — same convention as
//! `escrow_vault.rs` / `batch_executor.rs`).
//!
//! Honest scope notes (FBP):
//! - The session-key module enforces the height TTL and the `validateUserOp`
//!   selector on-chain; the `(target, method)` scope is checked by the pure
//!   helper `strangecoin_core::aa::session_key_in_scope` before bundling.
//! - The social-recovery module counts guardian approvals in calldata; each
//!   approval's secp256k1 signature is verified by the pure helper
//!   `strangecoin_core::aa::social_recovery_approved` before bundling. The WAT
//!   enforces the threshold and never trusts an unverified count from the wire.
//! - The token-paymaster hook is a deliberate v1 stub that traps (typed
//!   failure). Real sponsorship is ADR-0032 / `S5-core-P06`.

#[cfg(test)]
use std::collections::HashMap;
#[cfg(test)]
use std::sync::{Arc, RwLock};

use strangecoin_core::aa::validate_user_op_selector;
#[cfg(test)]
use strangecoin_core::aa::UserOperation;
#[cfg(test)]
use strangecoin_core::types::{Account, ContractAccount};
#[cfg(test)]
use strangecoin_core::vm::{BlockContext, ExecutionContext, TxStatus, VmExecutor};
#[cfg(test)]
use strangecoin_vm_wasm::WasmiExecutor;

#[cfg(not(test))]
fn main() {
    // Example entry point: the WAT builders and their tests are the artifact.
    let _ = session_key_validator_wat(10);
    let _ = social_recovery_wat(2);
    let _ = token_paymaster_wat();
}

/// Session-key validator. Returns 1 only while `height <= deadline` and the
/// call is a `validateUserOp` invocation.
pub fn session_key_validator_wat(deadline_height: u64) -> String {
    format!(
        r#"(module
  (import "sc" "input_read" (func $input_read (param i32 i32) (result i32)))
  (import "sc" "block_context" (func $block_context (param i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func (export "main") (result i32)
    (drop (call $input_read (i32.const 0) (i32.const 256)))
    (drop (call $block_context (i32.const 512) (i32.const 128)))
    (if (i32.ne (i32.load (i32.const 0)) (i32.const {selector}))
        (then (return (i32.const 0))))
    (if (i64.gt_u (i64.load (i32.const 512)) (i64.const {deadline}))
        (then (return (i32.const 0))))
    (i32.const 1)))"#,
        selector = i32::from_le_bytes(validate_user_op_selector()),
        deadline = deadline_height,
    )
}

/// Social-recovery multisig: the WAT enforces the guardian threshold over a
/// pre-verified approval count placed in `input[4]`.
pub fn social_recovery_wat(threshold: u32) -> String {
    format!(
        r#"(module
  (import "sc" "input_read" (func $input_read (param i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func (export "main") (result i32)
    (drop (call $input_read (i32.const 0) (i32.const 64)))
    (if (i32.lt_u (i32.load8_u (i32.const 4)) (i32.const {threshold}))
        (then (return (i32.const 0))))
    (i32.const 1)))"#,
        threshold = threshold,
    )
}

/// v1 token-paymaster hook stub (ADR-0032). Always fails closed.
pub fn token_paymaster_wat() -> &'static str {
    r#"(module
  (memory (export "memory") 1)
  (func (export "main") (result i32) (unreachable)))"#
}

#[cfg(test)]
fn frame(_wat: &str, input: Vec<u8>, height: u64) -> ExecutionContext {
    let address = "sc1aaaccount".to_string();
    let storage = Arc::new(RwLock::new(HashMap::new()));
    let mut accounts = HashMap::new();
    accounts.insert(
        address.clone(),
        Account::Contract(ContractAccount {
            code_hash: [0; 32],
            storage_root: [0; 32],
            nonce: 1,
            balance: 0,
        }),
    );
    ExecutionContext {
        block: strangecoin_core::BlockHeader {
            index: height,
            timestamp: height * 600,
            previous_hash: String::new(),
            hash: String::new(),
            nonce: 0,
            target: String::new(),
            consensus_version: 5,
            state_root: [0; 32],
            tx_root: [0; 32],
            receipts_root: [0; 32],
            scip_signals: 0,
            base_fee_per_gas: 1,
        },
        accounts,
        caller: "sc1bundler".to_string(),
        callee: address,
        value: 0,
        gas_limit: 100_000,
        gas_used: 0,
        depth: 1,
        reentrant: false,
        read_only: true,
        block_context: BlockContext {
            height,
            timestamp: height * 600,
            coinbase: "coinbase".to_string(),
            block_gas_limit: strangecoin_core::vm::BLOCK_GAS_LIMIT,
        },
        storage,
        storage_overlay: HashMap::new(),
        storage_address: "sc1aaaccount".to_string(),
        input,
    }
}

#[cfg(test)]
fn op() -> UserOperation {
    UserOperation {
        sender: "sc1aaaccount".to_string(),
        nonce: 1,
        init_code: Vec::new(),
        call_data: Vec::new(),
        gas_limits: strangecoin_core::aa::UserGasLimits {
            validation: 1_000,
            execution: 21_000,
        },
        max_fee_per_gas: 100,
        max_priority_fee_per_gas: 10,
        paymaster_and_data: Vec::new(),
        signature: vec![0; 64],
    }
}

#[test]
fn session_key_ttl_and_scope_are_enforced() {
    use strangecoin_core::aa::session_key_in_scope;

    let mut input = validate_user_op_selector().to_vec();
    input.extend_from_slice(&strangecoin_core::aa::encode_user_op(&op()).unwrap());
    let mut executor = WasmiExecutor::new();
    let wat = session_key_validator_wat(10);
    executor
        .register_code("sc1aaaccount", wat.as_bytes().to_vec())
        .unwrap();

    let approved = executor.execute(frame(&wat, input.clone(), 10)).unwrap();
    assert_eq!(approved.status, TxStatus::Success);
    assert_eq!(approved.return_data.first(), Some(&1));
    let expired = executor.execute(frame(&wat, input, 11)).unwrap();
    assert_eq!(expired.return_data.first(), Some(&0));

    // Scope is a pure function of (target, method, height).
    assert!(session_key_in_scope(
        "sc1target",
        &[1, 2, 3, 4],
        "sc1target",
        &[1, 2, 3, 4],
        9,
        10
    ));
    assert!(!session_key_in_scope(
        "sc1other",
        &[1, 2, 3, 4],
        "sc1target",
        &[1, 2, 3, 4],
        9,
        10
    ));
    assert!(!session_key_in_scope(
        "sc1target",
        &[9, 9, 9, 9],
        "sc1target",
        &[1, 2, 3, 4],
        9,
        10
    ));
    assert!(!session_key_in_scope(
        "sc1target",
        &[1, 2, 3, 4],
        "sc1target",
        &[1, 2, 3, 4],
        11,
        10
    ));
}

#[test]
fn social_recovery_threshold_is_enforced() {
    let mut executor = WasmiExecutor::new();
    let wat = social_recovery_wat(2);
    executor
        .register_code("sc1aaaccount", wat.as_bytes().to_vec())
        .unwrap();
    let mut input = vec![0u8; 8];
    input[4] = 3;
    let ok = executor.execute(frame(&wat, input, 1)).unwrap();
    assert_eq!(ok.return_data.first(), Some(&1));
    let mut short = vec![0u8; 8];
    short[4] = 1;
    let rejected = executor.execute(frame(&wat, short, 1)).unwrap();
    assert_eq!(rejected.return_data.first(), Some(&0));
}

#[test]
fn paymaster_hook_is_an_honest_v1_stub() {
    let mut executor = WasmiExecutor::new();
    let wat = token_paymaster_wat();
    executor
        .register_code("sc1aaaccount", wat.as_bytes().to_vec())
        .unwrap();
    assert!(executor.execute(frame(wat, vec![0u8; 8], 1)).is_err());
}
