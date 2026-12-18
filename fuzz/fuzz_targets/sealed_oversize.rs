//! S5-core-P04 (ADR-0040 §3): envelope size caps must be total.
//!
//! The whole envelope (open prefix + ciphertext) may never exceed
//! `MAX_TX_SIZE`; oversized inputs must be rejected without panicking or
//! allocating more than the declared bound.

#![no_main]

use libfuzzer_sys::fuzz_target;
use strangecoin_core::mempool::encrypted::{
    validate_sealed_admission, EnvelopeError, SealedTx, MAX_SEALED_CIPHERTEXT, OPEN_PREFIX_LEN,
};

fuzz_target!(|data: &[u8]| {
    let raw = if data.len() >= 2 {
        u16::from_le_bytes([data[0], data[1]]) as usize
    } else {
        0
    };
    let len = raw.saturating_mul(OPEN_PREFIX_LEN) % (MAX_SEALED_CIPHERTEXT + 2);
    let envelope = SealedTx {
        format_version: 1,
        chain_id: 3,
        max_fee_per_gas: u64::MAX,
        max_priority_fee_per_gas: 0,
        nonce_commitment: [0u8; 32],
        salt: [0u8; 32],
        ciphertext: vec![0u8; len],
        signature: Vec::new(),
    };
    let outcome = validate_sealed_admission(&envelope, 0, false);
    if len > MAX_SEALED_CIPHERTEXT {
        assert!(
            matches!(outcome, Err(EnvelopeError::EnvelopeOversize)),
            "oversized sealed envelope must fail closed"
        );
    }
});
