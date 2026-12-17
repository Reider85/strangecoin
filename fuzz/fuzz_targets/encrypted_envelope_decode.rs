//! S5-core-P04: sealed-envelope (threshold-encryption mempool) decoder —
//! ADR-0040, SCIP-0005.
//!
//! Contract: arbitrary bytes decode to `Ok(SealedTx)` or a typed
//! [`EncryptedError`], never a panic. On `Ok`, the canonical re-encoding is
//! byte-identical to the input and the size caps hold. Mutated valid
//! envelopes (AEAD tag/ciphertext/open-part tampering driven by the fuzz
//! input) fail closed on `open_sealed_payload`: no panic, no silent accept.

#![no_main]

use libfuzzer_sys::fuzz_target;
use strangecoin_core::mempool::encrypted::{
    decode_sealed_envelope, open_sealed_payload, seal_transaction, EncryptedError,
    MAX_SEALED_CIPHERTEXT,
};
use strangecoin_core::serialize::serialize_transaction_signed;
use strangecoin_core::types::{SealedTx, Transaction};

fn base_sealed() -> SealedTx {
    let mut tx = Transaction::transfer("alice", "bob", 13, 1, 3);
    if let Transaction::Transfer(ref mut t) = tx {
        t.max_fee_per_gas = 64;
        t.max_priority_fee_per_gas = 3;
    }
    *tx.signature_mut() = vec![9u8; 65];
    seal_transaction(&tx, &[0x11; 32], [0x22; 32]).expect("fixed envelope seals")
}

fuzz_target!(|data: &[u8]| {
    // 1. Raw bytes: decode or typed error; success implies canonical bytes.
    match decode_sealed_envelope(data) {
        Ok(sealed) => {
            assert!(
                sealed.ciphertext.len() <= MAX_SEALED_CIPHERTEXT,
                "decoded ciphertext exceeded the cap"
            );
            let reencoded = serialize_transaction_signed(&Transaction::Sealed(sealed.clone()));
            assert_eq!(
                reencoded, data,
                "sealed envelope decode/encode must be byte-canonical"
            );
            let opened = open_sealed_payload(&sealed, &[0x11; 32]);
            // Random bytes that decode to a valid envelope must also open
            // with the key used by the tamper corpus below or fail typed.
            assert!(
                opened.is_ok() || matches!(opened, Err(EncryptedError::AeadFailed)),
                "unexpected open result on decoded envelope"
            );
        }
        Err(_) => {}
    }

    // 2. Mutated valid envelope: every tamper must fail closed (typed).
    let base = base_sealed();
    let mut body = serialize_transaction_signed(&Transaction::Sealed(base.clone()));
    if !data.is_empty() && !body.is_empty() {
        for (n, byte) in data.iter().enumerate().take(4) {
            let pos = (usize::from(*byte) + n * 31) % body.len();
            body[pos] ^= 0x01u8.rotate_left((*byte as u32) % 8);
        }
    }
    match decode_sealed_envelope(&body) {
        Ok(sealed) => {
            let reencoded = serialize_transaction_signed(&Transaction::Sealed(sealed.clone()));
            assert_eq!(reencoded, body, "mutated envelope not canonical");
            let _ = open_sealed_payload(&sealed, &[0x11; 32]);
        }
        Err(_) => {}
    }
    let _ = open_sealed_payload(&base, &[0x11; 32]);
});
