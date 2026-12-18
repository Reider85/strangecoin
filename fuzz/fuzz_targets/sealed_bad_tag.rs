//! S5-core-P04 (ADR-0040): malformed AEAD tags must fail closed without panic.
//!
//! Arbitrary ciphertext is opened with a fixed holder key. A successful
//! decrypt must still yield a transaction whose sealed commitment matches the
//! envelope; any tag failure is an ordinary typed error.

#![no_main]

use libfuzzer_sys::fuzz_target;
use strangecoin_core::mempool::encrypted::{derive_key, open_sealed, sealed_txid, SealedTx};
use strangecoin_core::serialize::txid;
use strangecoin_core::Transaction;

fuzz_target!(|data: &[u8]| {
    let mut salt = [0u8; 32];
    let ciphertext = if data.len() >= 32 {
        salt.copy_from_slice(&data[..32]);
        &data[32..]
    } else {
        &data[..]
    };
    let sealed = SealedTx {
        format_version: 1,
        chain_id: 3,
        max_fee_per_gas: 0,
        max_priority_fee_per_gas: 0,
        nonce_commitment: [0u8; 32],
        salt,
        ciphertext: ciphertext.to_vec(),
        signature: Vec::new(),
    };
    if open_sealed(&sealed, &derive_key(&[9u8; 32])).is_ok() {
        assert_eq!(
            txid(&Transaction::Sealed(sealed.clone())),
            sealed_txid(&sealed.ciphertext, &sealed.salt),
            "revealed envelope commitment must stay canonical"
        );
    }
});
