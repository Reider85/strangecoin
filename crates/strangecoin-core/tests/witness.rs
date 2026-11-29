use std::collections::HashMap;

use strangecoin_core::consensus::CHAIN_ID_REGTEST;
use strangecoin_core::state::sparse_merkle::SparseMerkleTrie;
use strangecoin_core::state::witness::{
    build_witness, deserialize_state_witness, serialize_state_witness, verify_block_stateless,
    AccountProof, StateWitness, WITNESS_FORMAT_VERSION,
};
use strangecoin_core::state::{apply_block, State};
use strangecoin_core::types::{Account, Block, ContractAccount, Transaction};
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
