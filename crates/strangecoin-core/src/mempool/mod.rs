//! Mempool-domain pure rules shared by the node and the wire layer.
//!
//! Sealed (threshold-encrypted) transactions live here as pure codec/validation
//! functions (ADR-0040, SCIP-0005); all I/O — the pool, the trusted key holder
//! and the gossip path — stays in the node/net crates.

pub mod encrypted;

pub use encrypted::{
    compute_nonce_commitment, derive_key, derive_nonce, deserialize_sealed_envelope, open_sealed,
    seal_transaction, sealed_txid, serialize_sealed_envelope, validate_salt_uniqueness,
    validate_sealed_admission, EnvelopeError, SealedTx, ENVELOPE_FORMAT_VERSION,
    MAX_SEALED_CIPHERTEXT, OPEN_PREFIX_LEN,
};
