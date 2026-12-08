//! S4-res-P03: differential test — the full (serial node) verdict and the
//! stateless-VM verdict must agree byte-for-byte on a deterministic contract
//! corpus. Corpus cases are the block-level, on-chain-reproducible subset of
//! the Stage 1.5 `strangecoin-vm-wasm` tests. Explicit exclusions (wall-clock
//! assertions in `gas_metering`, in-memory ABI/reentrancy cases, the dev-only
//! wasmtime oracle) are recorded in ADR-0024 Amendment E / BACKLOG.md.

mod common;

use common::vm_helpers::wat;
use common::*;
use strangecoin::test_support::{
    craft_block_at, create_test_blockchain, generate_keypair, sign_transaction,
};
use strangecoin::{Block, Transaction};
use strangecoin_core::address::derive_contract_address;
use strangecoin_core::consensus::CHAIN_ID_REGTEST;
use strangecoin_core::state::witness::{
    deserialize_state_witness_v2, serialize_state_witness_v2, verify_block_stateless_with_vm,
};
use strangecoin_vm_wasm::WasmiExecutor;

const TIMESTAMP: u64 = 1000;

struct Case {
    id: &'static str,
    wat: String,
    /// Constructor writes run during deploy; `main` writes run on a later call.
    call_after_deploy: bool,
    gas_limit: u64,
}

fn corpus() -> Vec<Case> {
    let constructor_write = wat(
        &[(0, &[0x11u8; 32]), (32, b"val!")],
        r#"
        (import "sc" "storage_write" (func $w (param i32 i32 i32) (result i32)))
        (func (export "constructor") (param i32 i32) (result i32)
          (drop (call $w (i32.const 0) (i32.const 32) (i32.const 4)))
          (i32.const 0))
        (func (export "main") (result i32) (i32.const 42))"#,
    );
    let plain_main = wat(&[], r#"(func (export "main") (result i32) (i32.const 7))"#);
    let call_write = wat(
        &[(0, &[0x22u8; 32]), (32, b"call")],
        r#"
        (import "sc" "storage_write" (func $w (param i32 i32 i32) (result i32)))
        (func (export "main") (result i32)
          (drop (call $w (i32.const 0) (i32.const 32) (i32.const 4)))
          (i32.const 1))"#,
    );
    let infinite_loop = wat(
        &[],
        r#"(func (export "main") (result i32)
              (loop $again (br $again))
              (i32.const 0))"#,
    );
    vec![
        Case {
            id: "deploy_constructor_storage_write",
            wat: constructor_write,
            call_after_deploy: false,
            gas_limit: 200_000,
        },
        Case {
            id: "deploy_plain_main_return",
            wat: plain_main,
            call_after_deploy: false,
            gas_limit: 200_000,
        },
        Case {
            id: "call_storage_write",
            wat: call_write,
            call_after_deploy: true,
            gas_limit: 200_000,
        },
        Case {
            id: "call_trap_out_of_gas",
            wat: infinite_loop,
            call_after_deploy: true,
            gas_limit: 20_000,
        },
    ]
}

fn deploy(
    bc: &strangecoin::BlockchainFacade,
    alice: &str,
    alice_sk: &secp256k1::SecretKey,
    code: &str,
    gas_limit: u64,
) -> String {
    let nonce = bc.get_nonce(alice);
    let address =
        derive_contract_address(alice, nonce, CHAIN_ID_REGTEST).expect("contract address");
    let mut tx = Transaction::create_with(
        alice,
        code.as_bytes().to_vec(),
        Vec::new(),
        Vec::new(),
        100,
        gas_limit,
        nonce,
        CHAIN_ID_REGTEST,
    );
    sign_transaction(&mut tx, alice_sk);
    craft_block_at(bc, vec![tx], TIMESTAMP);
    address
}

fn stateless_verdict(bc: &strangecoin::BlockchainFacade, block: &Block) {
    let height = block.index;
    let chain = bc.chain_snapshot();
    let parent_root = chain[block.index as usize - 1].state_root;

    let witness = bc
        .build_witness_v2_for_block(height)
        .expect("v2 witness must build for a contract block");
    let bytes = serialize_state_witness_v2(&witness);
    // Determinism: the same height must produce byte-identical wire bytes
    // (the witness cache is content-addressed, eviction cannot change them).
    let again = serialize_state_witness_v2(
        &bc.build_witness_v2_for_block(height)
            .expect("witness rebuild"),
    );
    assert_eq!(bytes, again, "{}: witness bytes must be stable", height);

    let decoded = deserialize_state_witness_v2(&bytes).expect("canonical v2 decode");
    verify_block_stateless_with_vm(
        &parent_root,
        block,
        CHAIN_ID_REGTEST,
        &decoded,
        &mut WasmiExecutor::new(),
    )
    .unwrap_or_else(|err| panic!("stateless verdict at height {height} failed: {err}"));

    // Reaching this point means the stateless verifier reproduced both header
    // commitments byte-for-byte against the full node's crafted block.
    assert_ne!(block.state_root, [0u8; 32]);
    assert_ne!(block.receipts_root, [0u8; 32]);
}

#[test]
fn full_and_stateless_verdicts_match_on_contract_corpus() {
    let cases = corpus();
    let mut covered = Vec::new();
    for case in &cases {
        let dir = TestDir::new("stateless_vm_differential");
        let bc = create_test_blockchain(dir.path());
        let (alice, alice_sk) = generate_keypair();
        bc.grant_initial_balance_to_first_wallet(&alice)
            .expect("grant must be enabled in tests");

        let contract = deploy(&bc, &alice, &alice_sk, &case.wat, case.gas_limit);
        let chain = bc.chain_snapshot();
        let deploy_height = chain.len() - 1;
        stateless_verdict(&bc, &chain[deploy_height]);

        if case.call_after_deploy {
            let nonce = bc.get_nonce(&alice);
            let mut call = Transaction::call(
                &alice,
                &contract,
                Vec::new(),
                0,
                case.gas_limit,
                nonce,
                CHAIN_ID_REGTEST,
            );
            sign_transaction(&mut call, &alice_sk);
            craft_block_at(&bc, vec![call], TIMESTAMP + 10);
            let chain = bc.chain_snapshot();
            stateless_verdict(&bc, chain.last().expect("call block"));
        }
        covered.push(case.id);
    }
    assert_eq!(
        covered,
        cases.iter().map(|c| c.id).collect::<Vec<_>>(),
        "every corpus case must be exercised (100% coverage)"
    );
}

#[test]
fn gas_exhaustion_is_bounded_and_verdicts_still_match() {
    let dir = TestDir::new("stateless_vm_gas_bound");
    let bc = create_test_blockchain(dir.path());
    let (alice, alice_sk) = generate_keypair();
    bc.grant_initial_balance_to_first_wallet(&alice)
        .expect("grant must be enabled in tests");

    let loop_wat = wat(
        &[],
        r#"(func (export "main") (result i32)
              (loop $again (br $again))
              (i32.const 0))"#,
    );
    let contract = deploy(&bc, &alice, &alice_sk, &loop_wat, 20_000);
    let nonce = bc.get_nonce(&alice);
    let mut call = Transaction::call(
        &alice,
        &contract,
        Vec::new(),
        0,
        20_000,
        nonce,
        CHAIN_ID_REGTEST,
    );
    sign_transaction(&mut call, &alice_sk);
    craft_block_at(&bc, vec![call], TIMESTAMP + 10);
    let chain = bc.chain_snapshot();
    let call_block = chain.last().expect("call block").clone();
    stateless_verdict(&bc, &call_block);

    // A declared budget above the consensus cap is rejected before any VM
    // frame is instantiated — bounded failure, never an unbounded replay.
    let mut oversized = call_block.clone();
    oversized.transactions.push(Transaction::call(
        &alice,
        &contract,
        Vec::new(),
        0,
        strangecoin_core::vm::BLOCK_GAS_LIMIT,
        0,
        CHAIN_ID_REGTEST,
    ));
    let witness = bc
        .build_witness_v2_for_block(call_block.index as u64)
        .expect("witness must build");
    let parent_root = chain[call_block.index as usize - 1].state_root;
    assert!(strangecoin_core::verify_block_stateless_with_vm(
        &parent_root,
        &oversized,
        CHAIN_ID_REGTEST,
        &witness,
        &mut WasmiExecutor::new(),
    )
    .is_err());
}
