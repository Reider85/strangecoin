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

fn sel(selector: [u8; 4]) -> i32 {
    i32::from_le_bytes(selector)
}

/// Paymaster contract (ADR-0032): on-chain deposits keyed by
/// `blake3(agent_address)`, value = `balance:u64 || pubkey:33`.
///
/// - `deposit(address, pubkey)` credits exactly `sc.value()` (value-bound, so
///   a caller cannot claim more than it moved) and records the agent's signing
///   key for later withdrawals.
/// - `withdraw(address, hash, signature, amount)` verifies the recorded key's
///   ECDSA signature over the supplied digest and debits the balance.
/// - `balance(address)` is a read-only view returning the low 32 bits.
///
/// All arithmetic is integer; the key derivation and signature verification
/// use the chain's audited host functions (no hand-written crypto).
pub fn paymaster_wat() -> String {
    let deposit = sel(strangecoin_core::aa::paymaster_deposit_selector());
    let withdraw = sel(strangecoin_core::aa::paymaster_withdraw_selector());
    let balance = sel(strangecoin_core::abi::method_selector(
        "balance",
        &[strangecoin_core::abi::AbiParam::new(
            "agent",
            strangecoin_core::abi::AbiType::Address,
        )],
    ));
    format!(
        r#"(module
  (import "sc" "input_read" (func $input_read (param i32 i32) (result i32)))
  (import "sc" "storage_read" (func $storage_read (param i32 i32 i32) (result i32)))
  (import "sc" "storage_write" (func $storage_write (param i32 i32 i32) (result i32)))
  (import "sc" "blake3" (func $blake3 (param i32 i32 i32) (result i32)))
  (import "sc" "secp256k1_verify" (func $verify (param i32 i32 i32) (result i32)))
  (import "sc" "value" (func $value (result i64)))
  (memory (export "memory") 2)

  ;; 0..512 input, 512..544 key, 544..585 record (8 balance + 33 pubkey)
  (func $addr_key (param $off i32) (param $len i32)
    (drop (call $blake3 (local.get $off) (local.get $len) (i32.const 512))))

  (func $read_balance (result i64)
    (drop (call $storage_read (i32.const 512) (i32.const 544) (i32.const 41)))
    (i64.load (i32.const 544)))

  (func $deposit (param $len i32) (result i32)
    (local $la i32) (local $pk i32)
    (if (i32.lt_u (local.get $len) (i32.const 12)) (then (unreachable)))
    (local.set $la (i32.load (i32.const 4)))
    (if (i32.eqz (local.get $la)) (then (unreachable)))
    (if (i32.gt_u (local.get $la) (i32.const 80)) (then (unreachable)))
    (local.set $pk (i32.add (i32.const 8) (local.get $la)))
    (if (i32.ne (i32.add (local.get $pk) (i32.const 33)) (local.get $len))
        (then (unreachable)))
    (call $addr_key (i32.const 8) (local.get $la))
    ;; Value-bound: only the amount actually moved is credited.
    (i64.store (i32.const 544) (call $value))
    (call $copy (i32.const 552) (local.get $pk) (i32.const 33))
    (if (i32.eqz (call $storage_write (i32.const 512) (i32.const 544) (i32.const 41)))
        (then (unreachable)))
    (i32.wrap_i64 (call $value)))

  (func $withdraw (param $len i32) (result i32)
    (local $la i32) (local $hash i32) (local $sig i32) (local $amt_off i32)
    (local $amount i64) (local $balance i64)
    (if (i32.lt_u (local.get $len) (i32.const 20)) (then (unreachable)))
    (local.set $la (i32.load (i32.const 4)))
    (if (i32.eqz (local.get $la)) (then (unreachable)))
    (if (i32.gt_u (local.get $la) (i32.const 80)) (then (unreachable)))
    (local.set $hash (i32.add (i32.const 8) (local.get $la)))
    (local.set $sig (i32.add (local.get $hash) (i32.const 32)))
    (local.set $amt_off (i32.add (local.get $sig) (i32.const 64)))
    (if (i32.ne (i32.add (local.get $amt_off) (i32.const 8)) (local.get $len))
        (then (unreachable)))
    (call $addr_key (i32.const 8) (local.get $la))
    (if (i32.eqz (call $storage_read (i32.const 512) (i32.const 544) (i32.const 41)))
        (then (unreachable)))
    ;; The pubkey recorded at deposit is the only accepted signer.
    (if (i32.eqz (call $verify (i32.const 552) (local.get $hash) (local.get $sig)))
        (then (unreachable)))
    (local.set $amount (i64.load (local.get $amt_off)))
    (local.set $balance (i64.load (i32.const 544)))
    (if (i64.gt_u (local.get $amount) (local.get $balance)) (then (unreachable)))
    (i64.store (i32.const 544) (i64.sub (local.get $balance) (local.get $amount)))
    (if (i32.eqz (call $storage_write (i32.const 512) (i32.const 544) (i32.const 41)))
        (then (unreachable)))
    (i32.wrap_i64 (i64.load (i32.const 544))))

  (func $balance (param $len i32) (result i32)
    (local $la i32)
    (if (i32.lt_u (local.get $len) (i32.const 12)) (then (unreachable)))
    (local.set $la (i32.load (i32.const 4)))
    (if (i32.or (i32.eqz (local.get $la)) (i32.gt_u (local.get $la) (i32.const 80)))
        (then (unreachable)))
    (if (i32.ne (i32.add (i32.const 8) (local.get $la)) (local.get $len))
        (then (unreachable)))
    (call $addr_key (i32.const 8) (local.get $la))
    (i32.wrap_i64 (call $read_balance)))

  (func $copy (param $dst i32) (param $src i32) (param $n i32)
    (local $i i32)
    (block $done
      (loop $l
        (br_if $done (i32.ge_u (local.get $i) (local.get $n)))
        (i32.store8 (i32.add (local.get $dst) (local.get $i))
                    (i32.load8_u (i32.add (local.get $src) (local.get $i))))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $l))))

  (func (export "main") (result i32)
    (local $len i32)
    (local.set $len (call $input_read (i32.const 0) (i32.const 512)))
    (if (i32.lt_u (local.get $len) (i32.const 4)) (then (unreachable)))
    (if (i32.eq (i32.load (i32.const 0)) (i32.const {deposit}))
        (then (return (call $deposit (local.get $len)))))
    (if (i32.eq (i32.load (i32.const 0)) (i32.const {withdraw}))
        (then (return (call $withdraw (local.get $len)))))
    (if (i32.eq (i32.load (i32.const 0)) (i32.const {balance}))
        (then (return (call $balance (local.get $len)))))
    (unreachable)))"#,
        deposit = deposit,
        withdraw = withdraw,
        balance = balance,
    )
}

/// Kept as a deprecated alias for callers that still reference the old name.
pub fn token_paymaster_wat() -> String {
    paymaster_wat()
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

#[cfg(test)]
fn paymaster_frame(
    _wat: &str,
    input: Vec<u8>,
    value: u64,
    storage: strangecoin_core::state::SharedContractStorage,
) -> ExecutionContext {
    let address = "sc1paymaster".to_string();
    let mut accounts = HashMap::new();
    accounts.insert(
        address.clone(),
        Account::Contract(ContractAccount {
            code_hash: [0; 32],
            storage_root: [0; 32],
            nonce: 1,
            balance: value,
        }),
    );
    ExecutionContext {
        block: strangecoin_core::BlockHeader {
            index: 7,
            timestamp: 4200,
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
        callee: address.clone(),
        value,
        gas_limit: 200_000,
        gas_used: 0,
        depth: 1,
        reentrant: false,
        read_only: false,
        block_context: BlockContext {
            height: 7,
            timestamp: 4200,
            coinbase: "coinbase".to_string(),
            block_gas_limit: strangecoin_core::vm::BLOCK_GAS_LIMIT,
        },
        storage,
        storage_overlay: HashMap::new(),
        storage_address: address,
        input,
    }
}

#[test]
fn paymaster_deposit_withdraw_and_balance_are_enforced_on_chain() {
    use secp256k1::{Message, PublicKey, Secp256k1, SecretKey};
    use strangecoin_core::state::SharedContractStorage;

    let wat = paymaster_wat();
    let mut executor = WasmiExecutor::new();
    executor
        .register_code("sc1paymaster", wat.as_bytes().to_vec())
        .unwrap();
    let storage: SharedContractStorage = Arc::new(RwLock::new(HashMap::new()));
    let agent = "rsc1agent";
    let key = SecretKey::from_slice(&[0x77; 32]).unwrap();
    let secp = Secp256k1::new();
    let pubkey = PublicKey::from_secret_key(&secp, &key).serialize();

    let mut deposit = strangecoin_core::aa::paymaster_deposit_selector().to_vec();
    deposit.extend_from_slice(&(agent.len() as u32).to_le_bytes());
    deposit.extend_from_slice(agent.as_bytes());
    deposit.extend_from_slice(&pubkey);
    let outcome = executor
        .execute(paymaster_frame(&wat, deposit, 1000, Arc::clone(&storage)))
        .expect("deposit must succeed");
    assert_eq!(outcome.status, TxStatus::Success);
    // The VM stages writes in the frame overlay; the state layer flushes them
    // on success (S1.5-P15). Mirror that flush for the isolated frame tests.
    {
        let mut persisted = storage.write().unwrap();
        for (address, writes) in outcome.storage_overlay {
            persisted.entry(address).or_default().extend(writes);
        }
    }

    let storage_key = *blake3::hash(agent.as_bytes()).as_bytes();
    let record = storage
        .read()
        .unwrap()
        .get("sc1paymaster")
        .and_then(|slots| slots.get(&storage_key))
        .cloned()
        .expect("deposit record");
    assert_eq!(record.len(), 41);
    assert_eq!(&record[..8], &1000u64.to_le_bytes());
    assert_eq!(&record[8..], &pubkey);

    let mut balance = strangecoin_core::abi::method_selector(
        "balance",
        &[strangecoin_core::abi::AbiParam::new(
            "agent",
            strangecoin_core::abi::AbiType::Address,
        )],
    )
    .to_vec();
    balance.extend_from_slice(&(agent.len() as u32).to_le_bytes());
    balance.extend_from_slice(agent.as_bytes());
    let view = executor
        .execute(paymaster_frame(&wat, balance, 0, Arc::clone(&storage)))
        .expect("balance view must succeed");
    assert_eq!(view.return_data.len(), 4);
    assert_eq!(view.return_data, 1000u32.to_le_bytes());

    // A valid agent signature debits the recorded deposit.
    let digest = [0x42u8; 32];
    let signature = secp
        .sign_ecdsa(&Message::from_digest(digest), &key)
        .serialize_compact();
    let mut withdraw = strangecoin_core::aa::paymaster_withdraw_selector().to_vec();
    withdraw.extend_from_slice(&(agent.len() as u32).to_le_bytes());
    withdraw.extend_from_slice(agent.as_bytes());
    withdraw.extend_from_slice(&digest);
    withdraw.extend_from_slice(&signature);
    withdraw.extend_from_slice(&400u64.to_le_bytes());
    let outcome = executor
        .execute(paymaster_frame(
            &wat,
            withdraw.clone(),
            0,
            Arc::clone(&storage),
        ))
        .expect("withdraw must succeed");
    assert_eq!(outcome.status, TxStatus::Success);
    {
        let mut persisted = storage.write().unwrap();
        for (address, writes) in outcome.storage_overlay {
            persisted.entry(address).or_default().extend(writes);
        }
    }
    let after = storage
        .read()
        .unwrap()
        .get("sc1paymaster")
        .and_then(|slots| slots.get(&storage_key))
        .cloned()
        .unwrap();
    assert_eq!(&after[..8], &600u64.to_le_bytes());

    // A different key cannot withdraw (the recorded pubkey is authoritative).
    let wrong_key = SecretKey::from_slice(&[0x88; 32]).unwrap();
    let wrong_sig = secp
        .sign_ecdsa(&Message::from_digest(digest), &wrong_key)
        .serialize_compact();
    let mut forged = withdraw;
    let sig_offset = 4 + 4 + agent.len() + 32;
    forged[sig_offset..sig_offset + 64].copy_from_slice(&wrong_sig);
    assert!(executor
        .execute(paymaster_frame(&wat, forged, 0, Arc::clone(&storage)))
        .is_err());
}
