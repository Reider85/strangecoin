//! S5-core-P04: threshold-encryption mempool pure core (ADR-0040, SCIP-0005).
//!
//! Covers the canonical envelope codec, AES-256? no — ChaCha20-Poly1305
//! seal/open determinism, tamper/oversize fail-closed, ciphertext-txid
//! commitment (invariant #12 extension), reveal timing and the deferred
//! execution receipts (`SealedPending` / `SealedInvalid`).

use proptest::prelude::*;
use strangecoin_core::consensus::CHAIN_ID_REGTEST;
use strangecoin_core::mempool::encrypted::{
    build_reveal, check_admission, decode_sealed_envelope, derive_key_holder,
    deterministic_aead_nonce, nonce_commitment, open_sealed_transaction, seal_transaction,
    seal_transaction_with_nonce, txid_of_sealed, verify_reveal, EncryptedError,
    ENCRYPTED_MEMPOOL_CONSENSUS_VERSION, MAX_SEALED_CIPHERTEXT, MAX_SEALED_PAYLOAD,
    SEALED_REVEAL_DELAY,
};
use strangecoin_core::serialize::{
    compute_tx_root, deserialize_transaction_signed, serialize_transaction_signed, txid,
};
use strangecoin_core::state::{apply_block, State};
use strangecoin_core::types::{Block, Transaction};
use strangecoin_core::vm::TxStatus;

const CHAIN: u32 = CHAIN_ID_REGTEST;

fn key(i: u8) -> [u8; 32] {
    [i; 32]
}

fn inner_transfer(tag: u8) -> Transaction {
    let mut tx = Transaction::transfer("alice", "bob", 100 + u64::from(tag), 1, CHAIN);
    if let Transaction::Transfer(ref mut t) = tx {
        t.max_fee_per_gas = 0;
        t.max_priority_fee_per_gas = 0;
    }
    *tx.signature_mut() = vec![tag; 65];
    tx
}

#[test]
fn golden_seal_is_deterministic_and_commitment_binds_ciphertext_and_salt() {
    let inner = inner_transfer(1);
    let salt = [7u8; 32];
    let a = seal_transaction(&inner, &key(3), salt).unwrap();
    let b = seal_transaction(&inner, &key(3), salt).unwrap();
    assert_eq!(a, b, "seal must be byte-deterministic");

    let id_a = txid(&Transaction::Sealed(a.clone()));
    let id_b = txid_of_sealed(&a.ciphertext, &salt);
    assert_eq!(id_a, id_b, "txid must be blake3(ciphertext || salt)");
    assert_eq!(
        a.open.aead_nonce,
        deterministic_aead_nonce(&salt, &serialize_transaction_signed(&inner))
    );
    assert_eq!(
        a.open.nonce_commitment,
        nonce_commitment(inner.sender(), inner.nonce())
    );
    assert_eq!(open_sealed_transaction(&a, &key(3)).unwrap(), inner);
}

#[test]
fn wire_roundtrip_and_decode_is_canonical() {
    let inner = inner_transfer(2);
    let sealed = seal_transaction(&inner, &key(5), [8u8; 32]).unwrap();
    let wire = serialize_transaction_signed(&Transaction::Sealed(sealed.clone()));
    let decoded = deserialize_transaction_signed(&wire).unwrap();
    assert_eq!(decoded, Transaction::Sealed(sealed.clone()));
    assert_eq!(
        serialize_transaction_signed(&decoded),
        wire,
        "canonical re-encode must match"
    );
    assert_eq!(decode_sealed_envelope(&wire).unwrap(), sealed);
    // Non-sealed wire bytes must be rejected by the sealed decoder.
    let plain = serialize_transaction_signed(&inner);
    assert!(matches!(
        decode_sealed_envelope(&plain),
        Err(EncryptedError::InvalidEnvelope(_))
    ));
    // Version byte mismatch (format 9) is rejected by the canonical decoder.
    let mut old = wire.clone();
    old[0] = 9;
    assert!(decode_sealed_envelope(&old).is_err());
}

#[test]
fn tampered_envelope_fails_closed() {
    let sealed = seal_transaction(&inner_transfer(3), &key(6), [9u8; 32]).unwrap();
    assert_eq!(
        open_sealed_transaction(&sealed, &key(7)),
        Err(EncryptedError::AeadFailed)
    );
    let mut bad_ct = sealed.clone();
    bad_ct.ciphertext[0] ^= 0x40;
    assert_eq!(
        open_sealed_transaction(&bad_ct, &key(6)),
        Err(EncryptedError::AeadFailed)
    );
    // Open-part tamper changes the AAD (fee cap stays structurally valid).
    let mut bad_aad = sealed.clone();
    bad_aad.open.max_fee_per_gas += 1;
    assert_eq!(
        open_sealed_transaction(&bad_aad, &key(6)),
        Err(EncryptedError::AeadFailed)
    );
    // Wrong payload_size header is caught after AEAD open.
    let mut bad_size = sealed;
    bad_size.open.payload_size = 1;
    assert_eq!(
        open_sealed_transaction(&bad_size, &key(6)),
        Err(EncryptedError::AeadFailed),
        "payload_size is part of the AAD"
    );
}

#[test]
fn caps_and_fee_floor_are_fail_closed() {
    let sealed = seal_transaction(&inner_transfer(4), &key(1), [4u8; 32]).unwrap();
    assert!(check_admission(&sealed, CHAIN, 0, true).is_ok());
    assert!(matches!(
        check_admission(&sealed, CHAIN + 1, 0, true),
        Err(EncryptedError::ChainIdMismatch)
    ));
    let mut huge_open = sealed.clone();
    huge_open.open.payload_size = (MAX_SEALED_PAYLOAD + 1) as u32;
    assert_eq!(
        check_admission(&huge_open, CHAIN, 0, true),
        Err(EncryptedError::PayloadTooLarge)
    );
    let mut huge_ct = sealed.clone();
    huge_ct.ciphertext = vec![0u8; MAX_SEALED_CIPHERTEXT + 1];
    assert_eq!(
        check_admission(&huge_ct, CHAIN, 0, true),
        Err(EncryptedError::CiphertextTooLarge)
    );
    let mut high_fee = sealed;
    high_fee.open.max_fee_per_gas = 10;
    high_fee.open.max_priority_fee_per_gas = 20;
    assert!(matches!(
        check_admission(&high_fee, CHAIN, 0, false),
        Err(EncryptedError::InvalidEnvelope(_))
    ));
    // Fee floor applies before any decryption when the market is active.
    let mut low_bid = inner_transfer(4);
    if let Transaction::Transfer(ref mut t) = low_bid {
        t.max_fee_per_gas = 5;
    }
    let sealed_low = seal_transaction(&low_bid, &key(1), [4u8; 32]).unwrap();
    assert!(matches!(
        check_admission(&sealed_low, CHAIN, 6, true),
        Err(EncryptedError::InvalidEnvelope(_))
    ));
}

#[test]
fn nested_sealed_or_reveal_inner_is_rejected() {
    let sealed = seal_transaction(&inner_transfer(5), &key(2), [2u8; 32]).unwrap();
    let reveal = build_reveal(&sealed, &key(2), 1).unwrap();
    assert!(matches!(
        seal_transaction_with_nonce(
            &Transaction::Sealed(sealed.clone()),
            &key(2),
            [3; 32],
            [0; 12]
        ),
        Err(EncryptedError::InvalidInner(_))
    ));
    assert!(matches!(
        seal_transaction(&Transaction::Reveal(reveal), &key(2), [3; 32]),
        Err(EncryptedError::InvalidInner(_))
    ));
}

#[test]
fn reveal_verifies_only_after_delay_and_bound_to_commitment() {
    let sealed = seal_transaction(&inner_transfer(6), &key(8), [6u8; 32]).unwrap();
    let reveal = build_reveal(&sealed, &key(8), 10).unwrap();
    assert_eq!(
        reveal.sealed_txid,
        txid_of_sealed(&sealed.ciphertext, &sealed.open.salt)
    );
    assert!(matches!(
        verify_reveal(&reveal, 10 + SEALED_REVEAL_DELAY - 1),
        Err(EncryptedError::RevealTooEarly { .. })
    ));
    assert_eq!(
        verify_reveal(&reveal, 10 + SEALED_REVEAL_DELAY).unwrap(),
        inner_transfer(6)
    );

    let mut forged = reveal.clone();
    forged.sealed_txid[0] ^= 1;
    assert_eq!(
        verify_reveal(&forged, 100),
        Err(EncryptedError::CommitmentMismatch)
    );
    let mut bad_key = reveal.clone();
    bad_key.key[0] ^= 1;
    assert_eq!(
        verify_reveal(&bad_key, 100),
        Err(EncryptedError::AeadFailed)
    );
    let mut bad_plain = reveal.clone();
    bad_plain.plaintext[3] ^= 1;
    assert!(matches!(
        verify_reveal(&bad_plain, 100),
        Err(EncryptedError::InvalidInner(_))
    ));
    let mut bad_chain = reveal;
    bad_chain.chain_id = CHAIN + 1;
    assert_eq!(
        verify_reveal(&bad_chain, 100),
        Err(EncryptedError::ChainIdMismatch)
    );
}

fn block(index: u64, transactions: Vec<Transaction>, consensus_version: u32) -> Block {
    let mut b = Block {
        scip_signals: 0,
        base_fee_per_gas: 0,
        index,
        timestamp: 1000 + index * 10,
        transactions,
        previous_hash: "prev".into(),
        hash: format!("block_{index}"),
        nonce: 0,
        target: "ff".repeat(32),
        consensus_version,
        state_root: [0u8; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
    };
    b.tx_root = compute_tx_root(&b.transactions);
    b
}

fn funded_state() -> State {
    let mut state = State::new();
    state.set_balance("alice", 10_000);
    state.set_balance("miner", 0);
    state
}

#[test]
fn deferred_execution_lifecycle_and_honest_receipts() {
    let k = key(11);
    let inner = inner_transfer(7);
    let sealed = seal_transaction(&inner, &k, [12u8; 32]).unwrap();
    let sealed_id = txid(&Transaction::Sealed(sealed.clone()));

    let state0 = funded_state();
    // Height 1: carrier included -> SealedPending, no balances/nonces move.
    let b1 = block(
        1,
        vec![
            Transaction::coinbase("coinbase", "miner", 0, CHAIN),
            Transaction::Sealed(sealed.clone()),
        ],
        ENCRYPTED_MEMPOOL_CONSENSUS_VERSION,
    );
    let s1 = apply_block(&state0, &b1, CHAIN).unwrap();
    assert_eq!(s1.receipts[1].status, TxStatus::SealedPending);
    assert_eq!(s1.receipts[1].txid, sealed_id);
    assert_eq!(s1.get_balance("alice"), 10_000);
    assert_eq!(s1.get_balance("bob"), 0);
    assert_eq!(s1.get_nonce("alice"), 0);

    // Height 2: reveal too early (H+1) -> SealedInvalid, nothing executes.
    let reveal = build_reveal(&sealed, &k, 1).unwrap();
    let b2 = block(
        2,
        vec![
            Transaction::coinbase("coinbase", "miner", 0, CHAIN),
            Transaction::Reveal(reveal.clone()),
        ],
        ENCRYPTED_MEMPOOL_CONSENSUS_VERSION,
    );
    let s2 = apply_block(&s1, &b2, CHAIN).unwrap();
    assert_eq!(s2.receipts[1].status, TxStatus::SealedInvalid);
    assert_eq!(s2.receipts[1].txid, sealed_id);
    assert_eq!(s2.get_balance("alice"), 10_000);
    assert_eq!(s2.get_balance("bob"), 0);

    // Height 3: H + 2 -> valid reveal executes the inner transfer.
    let b3 = block(
        3,
        vec![
            Transaction::coinbase("coinbase", "miner", 0, CHAIN),
            Transaction::Reveal(reveal.clone()),
        ],
        ENCRYPTED_MEMPOOL_CONSENSUS_VERSION,
    );
    let s3 = apply_block(&s2, &b3, CHAIN).unwrap();
    assert_eq!(s3.receipts[1].status, TxStatus::Success);
    assert_eq!(s3.receipts[1].txid, sealed_id);
    // inner_transfer(7) moves 100 + 7 = 107 atomic units, zero fee.
    assert_eq!(s3.get_balance("alice"), 10_000 - 107);
    assert_eq!(s3.get_balance("bob"), 107);
    assert_eq!(s3.get_nonce("alice"), 1);

    // Reorg rollback restores exactly (invariant #4).
    let rolled_back = strangecoin_core::state::unapply_block(&s3, &b3, CHAIN).unwrap();
    assert_eq!(rolled_back.get_balance("alice"), 10_000);
    assert_eq!(rolled_back.get_balance("bob"), 0);
    assert_eq!(rolled_back.get_nonce("alice"), 0);
}

#[test]
fn invalid_reveal_yields_sealed_invalid_receipt_not_success_and_miner_gets_nothing() {
    let k = key(13);
    let inner = inner_transfer(8);
    let sealed = seal_transaction(&inner, &k, [14u8; 32]).unwrap();
    let state0 = funded_state();
    let b1 = block(
        1,
        vec![
            Transaction::coinbase("coinbase", "miner", 0, CHAIN),
            Transaction::Sealed(sealed.clone()),
        ],
        ENCRYPTED_MEMPOOL_CONSENSUS_VERSION,
    );
    let s1 = apply_block(&state0, &b1, CHAIN).unwrap();

    // Reveal with the right commitment but a wrong key: AEAD fails.
    let mut bad = build_reveal(&sealed, &k, 1).unwrap();
    bad.key = key(99);
    let b3 = block(
        3,
        vec![
            Transaction::coinbase("coinbase", "miner", 0, CHAIN),
            Transaction::Reveal(bad),
        ],
        ENCRYPTED_MEMPOOL_CONSENSUS_VERSION,
    );
    let s3 = apply_block(&s1, &b3, CHAIN).unwrap();
    assert_eq!(s3.receipts[1].status, TxStatus::SealedInvalid);
    assert_eq!(s3.get_balance("alice"), 10_000, "sender untouched");
    assert_eq!(s3.get_balance("bob"), 0, "receiver untouched");
    assert_eq!(s3.get_balance("miner"), 0, "miner earns no fee");
}

#[test]
fn sealed_path_requires_scip5_activation() {
    let sealed = seal_transaction(&inner_transfer(9), &key(1), [1u8; 32]).unwrap();
    let state0 = funded_state();
    let b1 = block(
        1,
        vec![Transaction::Sealed(sealed.clone())],
        ENCRYPTED_MEMPOOL_CONSENSUS_VERSION - 1,
    );
    let err = apply_block(&state0, &b1, CHAIN).unwrap_err();
    assert!(
        matches!(err, strangecoin_core::CoreError::UnsupportedTxType { .. }),
        "{err:?}"
    );
    let reveal = build_reveal(&sealed, &key(1), 1).unwrap();
    let b3 = block(
        3,
        vec![Transaction::Reveal(reveal)],
        ENCRYPTED_MEMPOOL_CONSENSUS_VERSION - 1,
    );
    assert!(apply_block(&state0, &b3, CHAIN).is_err());
}

#[test]
fn key_holder_derivation_is_domain_separated_and_deterministic() {
    let seed = [42u8; 32];
    let a = derive_key_holder(&seed);
    let b = derive_key_holder(&seed);
    assert_eq!(a, b);
    assert_ne!(a, seed);
    assert_ne!(a, derive_key_holder(&[43u8; 32]));
}

proptest! {
    #[test]
    fn proptest_seal_open_roundtrip_and_tamper_rejected(
        sender_tag in 0u8..=250,
        amount in 0u64..1_000_000,
        nonce in 0u64..1_000,
        salt in any::<[u8; 32]>(),
        key in any::<[u8; 32]>(),
        flip in any::<u8>(),
    ) {
        let sender = format!("sender{sender_tag}");
        let receiver = format!("receiver{sender_tag}");
        let mut tx = Transaction::transfer(&sender, &receiver, amount, nonce, CHAIN);
        *tx.signature_mut() = vec![sender_tag; 65];
        let sealed = seal_transaction(&tx, &key, salt).unwrap();
        prop_assert_eq!(open_sealed_transaction(&sealed, &key).unwrap(), tx.clone());
        let commit = txid(&Transaction::Sealed(sealed.clone()));
        prop_assert_eq!(commit, txid_of_sealed(&sealed.ciphertext, &salt));
        // Deterministic seal.
        let again = seal_transaction(&tx, &key, salt).unwrap();
        prop_assert_eq!(again, sealed.clone());
        // Any ciphertext bit flip must fail AEAD open.
        let mut tampered = sealed;
        let idx = usize::from(flip) % tampered.ciphertext.len();
        tampered.ciphertext[idx] ^= 1 << (flip % 8);
        prop_assert_eq!(open_sealed_transaction(&tampered, &key).unwrap_err(), EncryptedError::AeadFailed);
    }
}
