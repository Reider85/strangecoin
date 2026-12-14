use std::collections::HashMap;

use strangecoin_core::consensus::CHAIN_ID_REGTEST;
use strangecoin_core::state::sparse_merkle::SparseMerkleTrie;
use strangecoin_core::state::witness::{
    build_witness, build_witness_v2, deserialize_state_witness, deserialize_state_witness_v2,
    serialize_state_witness, serialize_state_witness_v2, verify_block_stateless,
    verify_block_stateless_with_vm, witness_format_version, AccountProof, AccountProofV2,
    StateWitness, StateWitnessV2, StorageProof, WITNESS_FORMAT_VERSION, WITNESS_FORMAT_VERSION_V2,
};
use strangecoin_core::state::{apply_block, contract_storage_root, State};
use strangecoin_core::types::{Account, Block, ContractAccount, Transaction};
use strangecoin_core::vm::{
    ExecutionContext, ExecutionResult, Opcode, VmError, VmExecutor, BLOCK_GAS_LIMIT,
};
use strangecoin_core::CoreError;

use proptest::prelude::*;

fn coinbase(receiver: &str, amount: u64) -> Transaction {
    Transaction::coinbase("coinbase", receiver, amount, 3)
}

fn transfer(sender: &str, receiver: &str, amount: u64, nonce: u64) -> Transaction {
    Transaction::transfer(sender, receiver, amount, nonce, 3)
}

fn genesis_block(txs: Vec<Transaction>) -> Block {
    Block {
        scip_signals: 0,
        base_fee_per_gas: 0,
        index: 0,
        timestamp: 0,
        transactions: txs,
        previous_hash: String::new(),
        hash: "genesis_hash".to_string(),
        nonce: 0,
        target: "ff".to_string(),
        consensus_version: 1,
        state_root: [0u8; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
    }
}

fn transfer_block(index: u64, txs: Vec<Transaction>, state: &State) -> Block {
    let mut all_txs = vec![coinbase("miner", 0)];
    all_txs.extend(txs);
    let mut block = Block {
        scip_signals: 0,
        base_fee_per_gas: 0,
        index,
        timestamp: index * 600,
        transactions: all_txs,
        previous_hash: format!("prev_{}", index - 1),
        hash: format!("hash_{}", index),
        nonce: 0,
        target: "ff".to_string(),
        consensus_version: 1,
        state_root: [0u8; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
    };
    let post = apply_block(state, &block, CHAIN_ID_REGTEST).unwrap();
    block.state_root = SparseMerkleTrie::compute_root(&post.balances);
    block
}

#[test]
fn build_witness_then_verify() {
    let mut state = State::new();
    state
        .balances
        .insert("alice".to_string(), Account::eoa(1000, 0));

    let genesis = genesis_block(vec![coinbase("alice", 1000)]);
    let after_genesis = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();
    let genesis_root = SparseMerkleTrie::compute_root(&after_genesis.balances);

    let mut genesis_block = genesis;
    genesis_block.state_root = genesis_root;

    let block = transfer_block(1, vec![transfer("alice", "bob", 100, 1)], &after_genesis);
    let witness = build_witness(&after_genesis, &block).unwrap();

    let result = verify_block_stateless(&genesis_root, &block, CHAIN_ID_REGTEST, &witness);
    assert!(result.is_ok());
}

#[test]
fn tampered_balance_rejected() {
    let mut state = State::new();
    state
        .balances
        .insert("alice".to_string(), Account::eoa(1000, 0));

    let genesis = genesis_block(vec![coinbase("alice", 1000)]);
    let after_genesis = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();
    let genesis_root = SparseMerkleTrie::compute_root(&after_genesis.balances);

    let mut genesis_block = genesis;
    genesis_block.state_root = genesis_root;

    let block = transfer_block(1, vec![transfer("alice", "bob", 100, 1)], &after_genesis);
    let mut witness = build_witness(&after_genesis, &block).unwrap();

    if let Some(alice_proof) = witness.proofs.get_mut("alice") {
        alice_proof.balance = 999999;
    }

    let result = verify_block_stateless(&genesis_root, &block, CHAIN_ID_REGTEST, &witness);
    assert!(result.is_err());
}

#[test]
fn witness_contains_only_touched_addresses() {
    let mut state = State::new();
    state
        .balances
        .insert("alice".to_string(), Account::eoa(5000, 0));
    state
        .balances
        .insert("charlie".to_string(), Account::eoa(3000, 0));

    let genesis = genesis_block(vec![coinbase("alice", 5000), coinbase("charlie", 3000)]);
    let after_genesis = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();
    let genesis_root = SparseMerkleTrie::compute_root(&after_genesis.balances);

    let mut genesis_block = genesis;
    genesis_block.state_root = genesis_root;

    let block = transfer_block(1, vec![transfer("alice", "bob", 100, 1)], &after_genesis);
    let witness = build_witness(&after_genesis, &block).unwrap();

    assert!(witness.proofs.contains_key("alice"));
    assert!(witness.proofs.contains_key("bob"));
    assert!(witness.proofs.contains_key("miner"));
    assert!(!witness.proofs.contains_key("charlie"));
    assert_eq!(witness.proofs.len(), 3);
}

#[test]
fn coinbase_only_block_witness() {
    let state = State::new();

    let genesis = genesis_block(vec![coinbase("alice", 1000)]);
    let after_genesis = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();
    let genesis_root = SparseMerkleTrie::compute_root(&after_genesis.balances);

    let mut genesis_block = genesis;
    genesis_block.state_root = genesis_root;

    let block = transfer_block(1, vec![], &after_genesis);
    let witness = build_witness(&after_genesis, &block).unwrap();

    assert!(witness.proofs.contains_key("miner"));
    assert_eq!(witness.proofs.len(), 1);

    let result = verify_block_stateless(&genesis_root, &block, CHAIN_ID_REGTEST, &witness);
    assert!(result.is_ok());
}

#[test]
fn wrong_parent_root_rejected() {
    let mut state = State::new();
    state
        .balances
        .insert("alice".to_string(), Account::eoa(1000, 0));

    let genesis = genesis_block(vec![coinbase("alice", 1000)]);
    let after_genesis = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();
    let genesis_root = SparseMerkleTrie::compute_root(&after_genesis.balances);

    let mut genesis_block = genesis;
    genesis_block.state_root = genesis_root;

    let block = transfer_block(1, vec![transfer("alice", "bob", 100, 1)], &after_genesis);
    let witness = build_witness(&after_genesis, &block).unwrap();

    let wrong_root = [0xff; 32];
    let result = verify_block_stateless(&wrong_root, &block, CHAIN_ID_REGTEST, &witness);
    assert!(result.is_err());
}

#[test]
fn chain_of_blocks_witness() {
    let mut state = State::new();
    state
        .balances
        .insert("alice".to_string(), Account::eoa(10000, 0));

    let genesis = genesis_block(vec![coinbase("alice", 10000)]);
    let after_genesis = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();
    let mut genesis_block = genesis;
    genesis_block.state_root = SparseMerkleTrie::compute_root(&after_genesis.balances);

    let block1 = transfer_block(1, vec![transfer("alice", "bob", 500, 1)], &after_genesis);
    let witness1 = build_witness(&after_genesis, &block1).unwrap();
    verify_block_stateless(
        &genesis_block.state_root,
        &block1,
        CHAIN_ID_REGTEST,
        &witness1,
    )
    .unwrap();

    let after_block1 = apply_block(&after_genesis, &block1, CHAIN_ID_REGTEST).unwrap();
    let block2 = transfer_block(2, vec![transfer("bob", "charlie", 200, 1)], &after_block1);
    let witness2 = build_witness(&after_block1, &block2).unwrap();
    verify_block_stateless(&block1.state_root, &block2, CHAIN_ID_REGTEST, &witness2).unwrap();
}

proptest! {
    #[test]
    fn proptest_witness_roundtrip(
        sender_bal in 1000u64..1_000_000u64,
        amount in 1u64..500u64,
    ) {
        let mut state = State::new();
        state.balances.insert(
            "alice".to_string(),
            Account::eoa(sender_bal, 0),
        );

        let genesis = genesis_block(vec![coinbase("alice", sender_bal)]);
        let after_genesis = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();
        let mut genesis_block = genesis;
        genesis_block.state_root = SparseMerkleTrie::compute_root(&after_genesis.balances);

        let block = transfer_block(1, vec![transfer("alice", "bob", amount, 1)], &after_genesis);
        let witness = build_witness(&after_genesis, &block).unwrap();

        let result = verify_block_stateless(&genesis_block.state_root, &block, CHAIN_ID_REGTEST, &witness);
        prop_assert!(result.is_ok(), "witness verification failed: {:?}", result.err());
    }

    #[test]
    fn proptest_tamper_detected(
        sender_bal in 1000u64..1_000_000u64,
        amount in 1u64..500u64,
    ) {
        let mut state = State::new();
        state.balances.insert(
            "alice".to_string(),
            Account::eoa(sender_bal, 0),
        );

        let genesis = genesis_block(vec![coinbase("alice", sender_bal)]);
        let after_genesis = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();
        let mut genesis_block = genesis;
        genesis_block.state_root = SparseMerkleTrie::compute_root(&after_genesis.balances);

        let block = transfer_block(1, vec![transfer("alice", "bob", amount, 1)], &after_genesis);
        let mut witness = build_witness(&after_genesis, &block).unwrap();

        if let Some(proof) = witness.proofs.get_mut("alice") {
            proof.balance ^= 1;
        }

        let result = verify_block_stateless(&genesis_block.state_root, &block, CHAIN_ID_REGTEST, &witness);
        prop_assert!(result.is_err(), "tampered witness should be rejected");
    }
}

/// BUG-S1-003: the post-root recompute must reject an arbitrary commitment.
#[test]
fn forged_state_root_rejected() {
    let mut state = State::new();
    state
        .balances
        .insert("alice".to_string(), Account::eoa(1000, 0));

    let genesis = genesis_block(vec![coinbase("alice", 1000)]);
    let after_genesis = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();
    let genesis_root = SparseMerkleTrie::compute_root(&after_genesis.balances);

    let block = transfer_block(1, vec![transfer("alice", "bob", 100, 1)], &after_genesis);
    let witness = build_witness(&after_genesis, &block).unwrap();

    let mut forged = block;
    forged.state_root = [0xaa; 32];
    let result = verify_block_stateless(&genesis_root, &forged, CHAIN_ID_REGTEST, &witness);
    assert!(matches!(
        result,
        Err(CoreError::PostStateRootMismatch { .. })
    ));
}

/// BUG-S1-003: a post-commitment that also tampers an untouched account is
/// rejected вЂ” the recompute is anchored to the parent root, so an untouched
/// leaf cannot diverge (the residual Option A would leave open).
#[test]
fn untouched_account_tamper_in_post_commitment_rejected() {
    let mut state = State::new();
    state
        .balances
        .insert("alice".to_string(), Account::eoa(5000, 0));
    state
        .balances
        .insert("charlie".to_string(), Account::eoa(3000, 0));

    let genesis = genesis_block(vec![coinbase("alice", 5000), coinbase("charlie", 3000)]);
    let after_genesis = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();
    let genesis_root = SparseMerkleTrie::compute_root(&after_genesis.balances);

    let block = transfer_block(1, vec![transfer("alice", "bob", 100, 1)], &after_genesis);
    let witness = build_witness(&after_genesis, &block).unwrap();

    let mut fake_post = apply_block(&after_genesis, &block, CHAIN_ID_REGTEST).unwrap();
    fake_post
        .balances
        .insert("charlie".to_string(), Account::eoa(999_999, 0));
    let mut forged = block;
    forged.state_root = SparseMerkleTrie::compute_root(&fake_post.balances);

    let result = verify_block_stateless(&genesis_root, &forged, CHAIN_ID_REGTEST, &witness);
    assert!(matches!(
        result,
        Err(CoreError::PostStateRootMismatch { .. })
    ));
}

/// BUG-S1-003 / SCIP-0002: a non-genesis zero state_root can never match the
/// recomputed root and is rejected by the stateless verifier.
#[test]
fn zero_state_root_on_non_genesis_rejected() {
    let mut state = State::new();
    state
        .balances
        .insert("alice".to_string(), Account::eoa(1000, 0));

    let genesis = genesis_block(vec![coinbase("alice", 1000)]);
    let after_genesis = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();
    let genesis_root = SparseMerkleTrie::compute_root(&after_genesis.balances);

    let block = transfer_block(1, vec![transfer("alice", "bob", 100, 1)], &after_genesis);
    let witness = build_witness(&after_genesis, &block).unwrap();

    let mut zeroed = block;
    zeroed.state_root = [0u8; 32];
    let result = verify_block_stateless(&genesis_root, &zeroed, CHAIN_ID_REGTEST, &witness);
    assert!(matches!(
        result,
        Err(CoreError::PostStateRootMismatch { .. })
    ));
}

/// BUG-S1-003: a witness missing a touched address is rejected before the
/// partial apply could default the account to (0, 0).
#[test]
fn missing_touched_address_rejected() {
    let mut state = State::new();
    state
        .balances
        .insert("alice".to_string(), Account::eoa(1000, 0));

    let genesis = genesis_block(vec![coinbase("alice", 1000)]);
    let after_genesis = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();
    let genesis_root = SparseMerkleTrie::compute_root(&after_genesis.balances);

    let block = transfer_block(1, vec![transfer("alice", "bob", 100, 1)], &after_genesis);
    let mut witness = build_witness(&after_genesis, &block).unwrap();
    witness.proofs.remove("bob");

    let result = verify_block_stateless(&genesis_root, &block, CHAIN_ID_REGTEST, &witness);
    assert!(matches!(result, Err(CoreError::WitnessVerificationFailed)));
}

/// BUG-S1-003: genesis keeps the invariant #19 exemption вЂ” a zero state_root
/// on index 0 is tolerated (same rule as `root_after` / SCIP-0002).
#[test]
fn genesis_zero_state_root_is_tolerated() {
    let state = State::new();
    let genesis = genesis_block(vec![coinbase("alice", 1000)]);
    let empty_root = SparseMerkleTrie::compute_root(&state.balances);
    let witness = build_witness(&state, &genesis).unwrap();

    let result = verify_block_stateless(&empty_root, &genesis, CHAIN_ID_REGTEST, &witness);
    assert!(result.is_ok());

    let mut forged = genesis;
    forged.state_root = [0xbb; 32];
    let result = verify_block_stateless(&empty_root, &forged, CHAIN_ID_REGTEST, &witness);
    assert!(matches!(
        result,
        Err(CoreError::PostStateRootMismatch { .. })
    ));
}

proptest! {
    /// BUG-S1-003: any bit-flip of the committed post-root is rejected.
    #[test]
    fn proptest_forged_state_root_rejected(
        sender_bal in 1000u64..1_000_000u64,
        amount in 1u64..500u64,
        flip in 0usize..32,
    ) {
        let mut state = State::new();
        state.balances.insert(
            "alice".to_string(),
            Account::eoa(sender_bal, 0),
        );

        let genesis = genesis_block(vec![coinbase("alice", sender_bal)]);
        let after_genesis = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();
        let genesis_root = SparseMerkleTrie::compute_root(&after_genesis.balances);

        let block = transfer_block(1, vec![transfer("alice", "bob", amount, 1)], &after_genesis);
        let witness = build_witness(&after_genesis, &block).unwrap();

        let mut forged = block;
        forged.state_root[flip] ^= 0xff;
        let result = verify_block_stateless(&genesis_root, &forged, CHAIN_ID_REGTEST, &witness);
        prop_assert!(
            matches!(result, Err(CoreError::PostStateRootMismatch { .. })),
            "forged post-root must be rejected, got {:?}",
            result
        );
    }
}

// ---------------------------------------------------------------- wire codec
// S3-P11: canonical binary StateWitness encoding. The codec is a pure byte
// function (no time/RNG/I/O) and sorts proofs by address so one witness
// always encodes to the same bytes вЂ” Stage 3 determinism checklist.

/// A deterministic hand-built witness covering both account shapes (EOA and
/// contract) вЂ” the fixture for round-trip and golden-vector tests.
fn codec_fixture() -> StateWitness {
    let mut proofs = HashMap::new();
    proofs.insert(
        "alice".to_string(),
        AccountProof {
            balance: 1000,
            nonce: 1,
            code_hash: None,
            storage_root: None,
            key_hash: [0xaa; 32],
            proof: vec![[0x11; 32], [0x22; 32]],
        },
    );
    proofs.insert(
        "bob".to_string(),
        AccountProof {
            balance: 5,
            nonce: 0,
            code_hash: Some([0xcc; 32]),
            storage_root: Some([0xdd; 32]),
            key_hash: [0xbb; 32],
            proof: vec![[0x33; 32]],
        },
    );
    StateWitness {
        pre_state_root: [0x77; 32],
        proofs,
    }
}

#[test]
fn witness_codec_roundtrip() {
    let witness = codec_fixture();
    let bytes = serialize_state_witness(&witness);
    assert_eq!(bytes[0], WITNESS_FORMAT_VERSION);

    let decoded = deserialize_state_witness(&bytes).unwrap();
    assert_eq!(decoded, witness);
    // Encoding the decoded value reproduces the exact same bytes.
    assert_eq!(serialize_state_witness(&decoded), bytes);
}

/// One witness в†’ one byte string, regardless of `HashMap` insertion (and
/// therefore iteration) order вЂ” the sorted-by-address layout is what makes
/// the wire form canonical.
#[test]
fn witness_codec_is_order_independent() {
    let witness = codec_fixture();

    let mut reversed = StateWitness {
        pre_state_root: witness.pre_state_root,
        proofs: HashMap::new(),
    };
    let mut entries: Vec<(String, AccountProof)> = witness.proofs.clone().into_iter().collect();
    entries.sort_by(|a, b| b.0.cmp(&a.0)); // insert in descending order
    for (addr, proof) in entries {
        reversed.proofs.insert(addr, proof);
    }
    assert_eq!(
        serialize_state_witness(&witness),
        serialize_state_witness(&reversed),
        "same witness content must encode identically"
    );
}

/// Golden vector (BUG-S1-007-style pin): any change to the witness wire
/// layout must fail this test and bump `WITNESS_FORMAT_VERSION`.
#[test]
fn witness_codec_golden_vector() {
    let expected = concat!(
        "01",                                                               // WITNESS_FORMAT_VERSION
        "7777777777777777777777777777777777777777777777777777777777777777", // pre_state_root
        "00000002",                                                         // proof count
        "00000005",
        "616c696365",                                                       // "alice"
        "00000000000003e8",                                                 // balance 1000
        "0000000000000001",                                                 // nonce 1
        "00",                                                               // code_hash: None
        "00",                                                               // storage_root: None
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", // key_hash
        "00000002",                                                         // 2 proof hashes
        "1111111111111111111111111111111111111111111111111111111111111111",
        "2222222222222222222222222222222222222222222222222222222222222222",
        "00000003",
        "626f62",           // "bob"
        "0000000000000005", // balance 5
        "0000000000000000", // nonce 0
        "01",
        "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc", // code_hash
        "01",
        "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd", // storage_root
        "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", // key_hash
        "00000001",                                                         // 1 proof hash
        "3333333333333333333333333333333333333333333333333333333333333333",
    );

    let witness = codec_fixture();
    let actual = hex::encode(serialize_state_witness(&witness));
    assert_eq!(actual, expected);
    let decoded = deserialize_state_witness(&hex::decode(expected).unwrap()).unwrap();
    assert_eq!(decoded, witness);
}

#[test]
fn witness_codec_rejects_unknown_version() {
    let mut bytes = serialize_state_witness(&codec_fixture());
    bytes[0] = WITNESS_FORMAT_VERSION + 1;
    assert_eq!(
        deserialize_state_witness(&bytes),
        Err("Unknown witness format version")
    );
}

#[test]
fn witness_codec_rejects_unsorted_addresses() {
    // Assemble a two-entry witness that lists "zeta" before "alpha" вЂ” a
    // shuffled encoding is not canonical, so decode must reject it.
    let mut bytes = Vec::new();
    bytes.push(WITNESS_FORMAT_VERSION);
    bytes.extend_from_slice(&[0u8; 32]); // pre_state_root
    bytes.extend_from_slice(&2u32.to_be_bytes());
    for address in ["zeta", "alpha"] {
        bytes.extend_from_slice(&(address.len() as u32).to_be_bytes());
        bytes.extend_from_slice(address.as_bytes());
        bytes.extend_from_slice(&0u64.to_be_bytes()); // balance
        bytes.extend_from_slice(&0u64.to_be_bytes()); // nonce
        bytes.push(0); // code_hash: None
        bytes.push(0); // storage_root: None
        bytes.extend_from_slice(&[0u8; 32]); // key_hash
        bytes.extend_from_slice(&0u32.to_be_bytes()); // no proof hashes
    }
    assert_eq!(
        deserialize_state_witness(&bytes),
        Err("Proof addresses not in strictly ascending order")
    );
}

#[test]
fn witness_codec_rejects_truncated_and_trailing_bytes() {
    let bytes = serialize_state_witness(&codec_fixture());

    let mut truncated = bytes.clone();
    truncated.truncate(bytes.len() - 5);
    assert!(deserialize_state_witness(&truncated).is_err());

    let mut trailing = bytes.clone();
    trailing.push(0xff);
    assert_eq!(
        deserialize_state_witness(&trailing),
        Err("Trailing bytes after witness")
    );
}

#[test]
fn witness_codec_rejects_absurd_proof_count() {
    let mut bytes = Vec::new();
    bytes.push(WITNESS_FORMAT_VERSION);
    bytes.extend_from_slice(&[0u8; 32]);
    bytes.extend_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(
        deserialize_state_witness(&bytes),
        Err("Proof count exceeds buffer")
    );
}

/// A witness that travelled through the wire codec still verifies вЂ” the
/// decode path must not drop or reorder anything `verify_block_stateless`
/// depends on.
#[test]
fn decoded_real_witness_still_verifies() {
    let mut state = State::new();
    state
        .balances
        .insert("alice".to_string(), Account::eoa(1000, 0));

    let genesis = genesis_block(vec![coinbase("alice", 1000)]);
    let after_genesis = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();
    let genesis_root = SparseMerkleTrie::compute_root(&after_genesis.balances);

    let block = transfer_block(1, vec![transfer("alice", "bob", 100, 1)], &after_genesis);
    let witness = build_witness(&after_genesis, &block).unwrap();

    let decoded = deserialize_state_witness(&serialize_state_witness(&witness)).unwrap();
    let result = verify_block_stateless(&genesis_root, &block, CHAIN_ID_REGTEST, &decoded);
    assert!(result.is_ok());
}

// ------------------------------------------------- BF-S3-P03: contract blocks

/// Contract header that never passes through the no-VM `apply_block` helper:
/// that helper rejects Create/Call itself, which would hide the typed
/// stateless error under test here.
fn contract_block(index: u64, tx: Transaction) -> Block {
    Block {
        scip_signals: 0,
        base_fee_per_gas: 0,
        index,
        timestamp: index * 600,
        transactions: vec![coinbase("miner", 0), tx],
        previous_hash: format!("prev_{}", index - 1),
        hash: format!("hash_{}", index),
        nonce: 0,
        target: "ff".to_string(),
        consensus_version: 1,
        state_root: [0x11; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
    }
}

fn pre_state_with_contract() -> (State, [u8; 32]) {
    let mut state = State::new();
    state
        .balances
        .insert("alice".to_string(), Account::eoa(1000, 0));
    state.balances.insert(
        "contract".to_string(),
        Account::Contract(ContractAccount {
            code_hash: [0x22; 32],
            storage_root: [0x33; 32],
            balance: 0,
            nonce: 0,
        }),
    );
    let root = SparseMerkleTrie::compute_root(&state.balances);
    (state, root)
}

/// Variant B is fail-closed: a Call block gets a dedicated error even though
/// its witness proofs are well-formed and `build_witness` supports it.
#[test]
fn contract_call_block_is_explicitly_rejected_stateless() {
    let (state, root) = pre_state_with_contract();
    let block = contract_block(
        1,
        Transaction::call(
            "alice",
            "contract",
            vec![],
            10,
            200_000,
            1,
            CHAIN_ID_REGTEST,
        ),
    );
    let witness = build_witness(&state, &block).expect("proof building must work for Call");

    let result = verify_block_stateless(&root, &block, CHAIN_ID_REGTEST, &witness);
    assert!(
        matches!(result, Err(CoreError::ContractBlockUnsupported)),
        "contract Call must be typed-rejected, got {:?}",
        result
    );
}

#[test]
fn contract_create_block_is_explicitly_rejected_stateless() {
    let (state, root) = pre_state_with_contract();
    let block = contract_block(
        1,
        Transaction::create("alice", vec![0x00], vec![], 0, 1, CHAIN_ID_REGTEST),
    );
    let witness = build_witness(&state, &block).expect("proof building must work for Create");

    let result = verify_block_stateless(&root, &block, CHAIN_ID_REGTEST, &witness);
    assert!(
        matches!(result, Err(CoreError::ContractBlockUnsupported)),
        "contract Create must be typed-rejected, got {:?}",
        result
    );
}

/// The type guard runs before witness inspection: no tampering can turn a
/// contract block into a `WitnessVerificationFailed` (or worse, an `Ok`).
#[test]
fn contract_block_rejection_precedes_witness_validation() {
    let (state, root) = pre_state_with_contract();
    let block = contract_block(
        1,
        Transaction::call(
            "alice",
            "contract",
            vec![],
            10,
            200_000,
            1,
            CHAIN_ID_REGTEST,
        ),
    );
    let witness = build_witness(&state, &block).unwrap();

    let mut stripped = witness.clone();
    stripped.proofs.clear();
    let mut wrong_root = witness;
    wrong_root.pre_state_root = [0xff; 32];

    for candidate in [stripped, wrong_root] {
        let result = verify_block_stateless(&root, &block, CHAIN_ID_REGTEST, &candidate);
        assert!(
            matches!(result, Err(CoreError::ContractBlockUnsupported)),
            "contract rejection must take precedence, got {:?}",
            result
        );
    }
}

// ------------------------------------------------------- witness v2 (S4-res-P03)

/// A runtime-free executor for paths that never execute a contract frame
/// (gas-bound failures, transfer-only blocks, proof-failure tests).
struct NoopVm;

impl VmExecutor for NoopVm {
    type Error = VmError;

    fn execute(&self, _ctx: ExecutionContext) -> Result<ExecutionResult, Self::Error> {
        Err(VmError::HostFunctionError {
            name: "noop".to_string(),
            reason: "no VM runtime in this test".to_string(),
        })
    }

    fn gas_cost(&self, _opcode: Opcode) -> u64 {
        0
    }

    fn register_code(&mut self, _address: &str, _wasm: Vec<u8>) -> Result<(), VmError> {
        Ok(())
    }
}

fn codec_fixture_v2() -> StateWitnessV2 {
    let mut proofs = HashMap::new();
    proofs.insert(
        "alice".to_string(),
        AccountProofV2 {
            balance: 1000,
            nonce: 1,
            code_hash: None,
            storage_root: None,
            key_hash: [0xaa; 32],
            proof: vec![[0x11; 32]; 256],
            code: None,
            storage: Vec::new(),
        },
    );
    proofs.insert(
        "contract".to_string(),
        AccountProofV2 {
            balance: 5,
            nonce: 0,
            code_hash: Some([0xcc; 32]),
            storage_root: Some([0xdd; 32]),
            key_hash: [0xbb; 32],
            proof: vec![[0x33; 32]; 256],
            code: Some(vec![0, 97, 115, 109]),
            storage: vec![
                StorageProof {
                    slot_key: [0x01; 32],
                    value: vec![7, 8],
                    proof: vec![[0x44; 32]; 256],
                },
                StorageProof {
                    slot_key: [0x02; 32],
                    value: vec![9],
                    proof: vec![[0x55; 32]; 256],
                },
            ],
        },
    );
    StateWitnessV2 {
        pre_state_root: [0x77; 32],
        proofs,
    }
}

#[test]
fn witness_v2_codec_roundtrip_and_decoder_dispatch() {
    let witness = codec_fixture_v2();
    let bytes = serialize_state_witness_v2(&witness);
    assert_eq!(bytes[0], WITNESS_FORMAT_VERSION_V2);
    assert_eq!(witness_format_version(&bytes), Some(2));
    assert_eq!(witness_format_version(&[]), None);

    let decoded = deserialize_state_witness_v2(&bytes).unwrap();
    assert_eq!(decoded, witness);
    assert_eq!(serialize_state_witness_v2(&decoded), bytes);

    // v1 bodies stay byte-stable and decode read-only (no code/slots).
    let v1_bytes = serialize_state_witness(&codec_fixture());
    let converted = deserialize_state_witness_v2(&v1_bytes).unwrap();
    assert_eq!(serialize_state_witness_v2(&converted)[0], 2);
    assert!(converted
        .proofs
        .values()
        .all(|proof| proof.code.is_none() && proof.storage.is_empty()));
    assert_eq!(
        deserialize_state_witness_v2(&[3u8; 40]),
        Err("Unknown witness format version")
    );
}

#[test]
fn witness_v2_codec_golden_vector() {
    let empty = StateWitnessV2 {
        pre_state_root: [0x77; 32],
        proofs: HashMap::new(),
    };
    let expected = concat!(
        "02", // WITNESS_FORMAT_VERSION_V2
        "7777777777777777777777777777777777777777777777777777777777777777",
        "00000000", // proof count
    );
    let encoded = hex::encode(serialize_state_witness_v2(&empty));
    assert_eq!(encoded, expected);
    assert_eq!(
        deserialize_state_witness_v2(&hex::decode(expected).unwrap()).unwrap(),
        empty
    );
}

#[test]
fn witness_v2_codec_is_order_independent() {
    let witness = codec_fixture_v2();
    let mut reversed = StateWitnessV2 {
        pre_state_root: witness.pre_state_root,
        proofs: HashMap::new(),
    };
    let mut entries: Vec<(String, AccountProofV2)> = witness.proofs.clone().into_iter().collect();
    entries.sort_by(|a, b| b.0.cmp(&a.0));
    for (address, mut proof) in entries {
        proof.storage.reverse();
        reversed.proofs.insert(address, proof);
    }
    assert_eq!(
        serialize_state_witness_v2(&witness),
        serialize_state_witness_v2(&reversed)
    );
}

#[test]
fn witness_v2_codec_rejects_noncanonical_bodies() {
    let bytes = serialize_state_witness_v2(&codec_fixture_v2());

    let mut trailing = bytes.clone();
    trailing.push(0xff);
    assert_eq!(
        deserialize_state_witness_v2(&trailing),
        Err("Trailing bytes after witness")
    );

    let mut truncated = bytes.clone();
    truncated.truncate(truncated.len() - 5);
    assert!(deserialize_state_witness_v2(&truncated).is_err());

    // A v2 body whose header claims an absurd account count is rejected
    // before any allocation.
    let mut absurd = vec![WITNESS_FORMAT_VERSION_V2];
    absurd.extend_from_slice(&[0u8; 32]);
    absurd.extend_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(
        deserialize_state_witness_v2(&absurd),
        Err("Proof count exceeds buffer")
    );
}

/// Real contract pre-state with one non-empty storage slot, used to exercise
/// the v2 proof checks without needing a VM frame.
fn contract_pre_state() -> (State, [u8; 32], Vec<u8>, HashMap<String, Vec<u8>>) {
    let code = vec![0, 97, 115, 109];
    let code_hash = *blake3::hash(&code).as_bytes();
    let mut entries = HashMap::new();
    entries.insert([0x01; 32], vec![7u8, 8]);
    let storage_root = contract_storage_root(&entries);
    let mut state = State::new();
    state.balances.insert(
        "contract".to_string(),
        Account::Contract(ContractAccount {
            code_hash,
            storage_root,
            nonce: 1,
            balance: 100,
        }),
    );
    state
        .contract_storage
        .write()
        .unwrap()
        .insert("contract".to_string(), entries);
    let mut codes = HashMap::new();
    codes.insert("contract".to_string(), code.clone());
    (state, storage_root, code, codes)
}

#[test]
fn witness_v2_verifies_transfer_block_and_fails_closed_on_tampering() {
    let (state, _storage_root, code, codes) = contract_pre_state();
    let genesis = genesis_block(Vec::new());
    let after_genesis = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();
    let root = SparseMerkleTrie::compute_root(&after_genesis.balances);
    let block = transfer_block(
        1,
        vec![Transaction::transfer(
            "contract",
            "alice",
            1,
            1,
            CHAIN_ID_REGTEST,
        )],
        &after_genesis,
    );
    let witness = build_witness_v2(&after_genesis, &block, CHAIN_ID_REGTEST, &codes).unwrap();
    assert_eq!(witness.proofs["contract"].code, Some(code.clone()));
    assert_eq!(witness.proofs["contract"].storage.len(), 1);

    verify_block_stateless_with_vm(&root, &block, CHAIN_ID_REGTEST, &witness, &mut NoopVm).unwrap();

    let mut bad_code = witness.clone();
    bad_code.proofs.get_mut("contract").unwrap().code = Some(vec![1, 2, 3]);
    assert!(matches!(
        verify_block_stateless_with_vm(&root, &block, CHAIN_ID_REGTEST, &bad_code, &mut NoopVm),
        Err(CoreError::WitnessCodeHashMismatch { .. })
    ));

    let mut bad_sibling = witness.clone();
    let slot = &mut bad_sibling.proofs.get_mut("contract").unwrap().storage[0];
    slot.proof[0][0] ^= 0xff;
    assert!(matches!(
        verify_block_stateless_with_vm(&root, &block, CHAIN_ID_REGTEST, &bad_sibling, &mut NoopVm),
        Err(CoreError::WitnessStorageProofFailed { .. })
    ));

    let mut missing_slot = witness.clone();
    missing_slot
        .proofs
        .get_mut("contract")
        .unwrap()
        .storage
        .clear();
    // An empty slot vector conflicts with the non-zero storage_root.
    assert!(matches!(
        verify_block_stateless_with_vm(&root, &block, CHAIN_ID_REGTEST, &missing_slot, &mut NoopVm),
        Err(CoreError::WitnessStorageProofFailed { .. })
    ));
}

#[test]
fn witness_v2_verify_path_is_gas_bounded() {
    let state = State::new();
    let genesis = genesis_block(Vec::new());
    let after_genesis = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();
    let root = SparseMerkleTrie::compute_root(&after_genesis.balances);
    let mut block = transfer_block(1, vec![], &after_genesis);
    block.transactions.push(Transaction::call(
        "alice",
        "contract",
        Vec::new(),
        0,
        BLOCK_GAS_LIMIT + 1,
        0,
        CHAIN_ID_REGTEST,
    ));
    let witness: StateWitnessV2 = build_witness(&after_genesis, &block).unwrap().into();
    assert!(matches!(
        verify_block_stateless_with_vm(&root, &block, CHAIN_ID_REGTEST, &witness, &mut NoopVm),
        Err(CoreError::WitnessGasLimitExceeded { .. })
    ));
}
