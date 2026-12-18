//! Threshold-encryption mempool — pure core (S5-core-P04, ADR-0040, SCIP-0005).
//!
//! Covers the envelope codec helpers, deterministic AEAD seal/open over
//! ChaCha20-Poly1305 (the same audited primitive and version already in the
//! lock graph via `snow =0.10.2`, direct exact pin `=0.11.0`), admission
//! rules (size caps, ciphertext-txid commitment, nonce commitment, fee bid)
//! and [`verify_reveal`] for the deferred-execution state transition.
//!
//! Determinism: no wall clock, no RNG, no I/O. `seal_transaction` derives the
//! AEAD nonce deterministically from `blake3(salt || plaintext)`; every
//! output is a pure function of the inputs.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};

use crate::economics::fee_market::tx_gas_limit;
use crate::serialize::{
    deserialize_transaction_signed, serialize_sealed_open, serialize_transaction_signed,
};
use crate::types::{RevealTx, SealedOpen, SealedTx, Transaction};
use crate::vm::BLOCK_GAS_LIMIT;

/// SCIP-5 consensus version (ADR-0037 allocation in `STAGE5_SCIP_VERSIONS`).
pub const ENCRYPTED_MEMPOOL_CONSENSUS_VERSION: u32 = 4;

/// Number of confirmations before an included carrier may be opened
/// (height-based; ADR-0040 §4).
pub const SEALED_REVEAL_DELAY: u64 = 2;

/// Maximum opened plaintext / inner signed transaction size.
///
/// Sized (`128 KiB − 256 B`) so both the sealed carrier (payload + 134 B) and
/// the reveal (2 × payload + 210 B, the ciphertext is duplicated for pure
/// verification) stay within the network `MAX_TX_SIZE` cap (`256 KiB`) —
/// enforced by `validate_and_apply` before any other consensus check.
pub const MAX_SEALED_PAYLOAD: usize = 128 * 1024 - 256;

/// ChaCha20-Poly1305 authentication tag size appended to the ciphertext.
pub const AEAD_TAG_LEN: usize = 16;

/// Ciphertext cap: payload cap plus the AEAD tag.
pub const MAX_SEALED_CIPHERTEXT: usize = MAX_SEALED_PAYLOAD + AEAD_TAG_LEN;

/// Domain separator for the deterministic AEAD nonce derivation.
const NONCE_DOMAIN: &[u8] = b"strangecoin sealed mempool nonce v1";

/// Errors of the sealed-envelope path (typed, fail-closed).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EncryptedError {
    #[error("invalid sealed envelope: {0}")]
    InvalidEnvelope(&'static str),
    #[error("sealed payload exceeds the 256 KiB cap")]
    PayloadTooLarge,
    #[error("sealed ciphertext exceeds the cap")]
    CiphertextTooLarge,
    #[error("AEAD open failed (tampered ciphertext, AAD or wrong key)")]
    AeadFailed,
    #[error("reveal too early: height {height} < {sealed_height} + {delay}")]
    RevealTooEarly {
        sealed_height: u64,
        height: u64,
        delay: u64,
    },
    #[error("sealed ciphertext commitment mismatch")]
    CommitmentMismatch,
    #[error("nonce commitment mismatch")]
    NonceCommitmentMismatch,
    #[error("opened inner transaction does not match the open fee bid")]
    FeeBidMismatch,
    #[error("chain id mismatch")]
    ChainIdMismatch,
    #[error("invalid inner transaction: {0}")]
    InvalidInner(&'static str),
    #[error("duplicate sealed transaction (ciphertext commitment replay)")]
    DuplicateSealed,
    #[error("encrypted mempool is full")]
    PoolFull,
    #[error("encrypted mempool mode is disabled")]
    Disabled,
}

/// Domain separator for the v1 trusted key holder subkey (ADR-0040 §3).
const KEY_HOLDER_DOMAIN: &[u8] = b"encrypted_mempool_v1";

/// Derive the v1 trusted key holder key from the node seed. Pure and
/// deterministic: the key never appears in `config.toml`.
pub fn derive_key_holder(node_seed: &[u8; 32]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(node_seed);
    hasher.update(KEY_HOLDER_DOMAIN);
    *hasher.finalize().as_bytes()
}

/// Decode a sealed envelope from its canonical wire bytes (RPC/wire path).
/// Accepts only the `Sealed` variant and validates the envelope caps.
pub fn decode_sealed_envelope(bytes: &[u8]) -> Result<SealedTx, EncryptedError> {
    let tx = deserialize_transaction_signed(bytes).map_err(EncryptedError::InvalidEnvelope)?;
    match tx {
        Transaction::Sealed(sealed) => {
            validate_sealed_envelope(&sealed)?;
            Ok(sealed)
        }
        _ => Err(EncryptedError::InvalidEnvelope(
            "wire bytes are not a sealed transaction",
        )),
    }
}

/// Build the reveal transaction the trusted key holder releases at
/// `sealed_height + SEALED_REVEAL_DELAY` (or later). Carries the exact
/// opened plaintext and the symmetric key so the pure core can verify the
/// commitment/AEAD tag without chain access.
pub fn build_reveal(
    sealed: &SealedTx,
    key: &[u8; 32],
    sealed_height: u64,
) -> Result<RevealTx, EncryptedError> {
    let plaintext = open_sealed_payload(sealed, key)?;
    let sealed_txid = txid_of_sealed(&sealed.ciphertext, &sealed.open.salt);
    Ok(RevealTx {
        chain_id: sealed.open.chain_id,
        sealed_txid,
        sealed_height,
        open: sealed.open.clone(),
        ciphertext: sealed.ciphertext.clone(),
        key: *key,
        plaintext,
        signature: Vec::new(),
    })
}

/// Ciphertext commitment `blake3(ciphertext || salt)` (SCIP-0005 §1,
/// invariant #12 extension).
pub fn txid_of_sealed(ciphertext: &[u8], salt: &[u8; 32]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(ciphertext);
    hasher.update(salt);
    *hasher.finalize().as_bytes()
}

/// Open nonce commitment `blake3(sender || nonce_be)` (ADR-0040 §2).
pub fn nonce_commitment(sender: &str, nonce: u64) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(sender.as_bytes());
    hasher.update(&nonce.to_be_bytes());
    *hasher.finalize().as_bytes()
}

/// Deterministic AEAD nonce derived from salt + plaintext (no RNG).
pub fn deterministic_aead_nonce(salt: &[u8; 32], plaintext: &[u8]) -> [u8; 12] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(NONCE_DOMAIN);
    hasher.update(salt);
    hasher.update(plaintext);
    let hash = hasher.finalize();
    let mut out = [0u8; 12];
    out.copy_from_slice(&hash.as_bytes()[..12]);
    out
}

fn aad_of(open: &SealedOpen) -> Vec<u8> {
    serialize_sealed_open(open)
}

fn seal_raw(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, EncryptedError> {
    let cipher = ChaCha20Poly1305::new(&Key::from(*key));
    let nonce_arr = Nonce::from(*nonce);
    cipher
        .encrypt(
            &nonce_arr,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| EncryptedError::AeadFailed)
}

fn open_raw(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    ciphertext: &[u8],
) -> Result<Vec<u8>, EncryptedError> {
    let cipher = ChaCha20Poly1305::new(&Key::from(*key));
    let nonce_arr = Nonce::from(*nonce);
    cipher
        .decrypt(
            &nonce_arr,
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| EncryptedError::AeadFailed)
}

/// Structural validation of the open part (caps + fee sanity).
pub fn validate_open(open: &SealedOpen) -> Result<(), EncryptedError> {
    if open.payload_size as usize > MAX_SEALED_PAYLOAD {
        return Err(EncryptedError::PayloadTooLarge);
    }
    if open.gas_limit > BLOCK_GAS_LIMIT {
        return Err(EncryptedError::InvalidEnvelope(
            "gas_limit exceeds block gas limit",
        ));
    }
    if open.max_priority_fee_per_gas > open.max_fee_per_gas {
        return Err(EncryptedError::InvalidEnvelope(
            "max_priority_fee_per_gas exceeds max_fee_per_gas",
        ));
    }
    Ok(())
}

/// Structural validation of a sealed carrier envelope.
pub fn validate_sealed_envelope(sealed: &SealedTx) -> Result<(), EncryptedError> {
    validate_open(&sealed.open)?;
    if sealed.ciphertext.len() > MAX_SEALED_CIPHERTEXT {
        return Err(EncryptedError::CiphertextTooLarge);
    }
    if sealed.ciphertext.len() < AEAD_TAG_LEN {
        return Err(EncryptedError::InvalidEnvelope(
            "ciphertext shorter than AEAD tag",
        ));
    }
    Ok(())
}

/// Pure admission rule (ADR-0040 §6, SCIP-0005 §2): size caps, chain id,
/// fee bid and fee floor are all checked before any decryption. Returns the
/// ciphertext commitment (`txid`) the pool dedups on.
pub fn check_admission(
    sealed: &SealedTx,
    chain_id: u32,
    base_fee: u64,
    fee_active: bool,
) -> Result<[u8; 32], EncryptedError> {
    validate_sealed_envelope(sealed)?;
    if sealed.open.chain_id != chain_id {
        return Err(EncryptedError::ChainIdMismatch);
    }
    if fee_active && sealed.open.max_fee_per_gas < base_fee {
        return Err(EncryptedError::InvalidEnvelope(
            "fee bid below the current base fee",
        ));
    }
    Ok(txid_of_sealed(&sealed.ciphertext, &sealed.open.salt))
}

/// Seal a plain inner transaction into a carrier with a caller-supplied AEAD
/// nonce (tests / deterministic tooling).
pub fn seal_transaction_with_nonce(
    inner: &Transaction,
    key: &[u8; 32],
    salt: [u8; 32],
    aead_nonce: [u8; 12],
) -> Result<SealedTx, EncryptedError> {
    if !matches!(
        inner,
        Transaction::Transfer(_) | Transaction::Create(_) | Transaction::Call(_)
    ) {
        return Err(EncryptedError::InvalidInner(
            "only plain Transfer/Create/Call can be sealed",
        ));
    }
    let plaintext = serialize_transaction_signed(inner);
    if plaintext.len() > MAX_SEALED_PAYLOAD {
        return Err(EncryptedError::PayloadTooLarge);
    }
    let gas_limit = tx_gas_limit(inner);
    if gas_limit > BLOCK_GAS_LIMIT {
        return Err(EncryptedError::InvalidEnvelope(
            "gas_limit exceeds block gas limit",
        ));
    }
    let open = SealedOpen {
        chain_id: inner.chain_id(),
        max_fee_per_gas: inner.max_fee_per_gas(),
        max_priority_fee_per_gas: inner.max_priority_fee_per_gas(),
        gas_limit,
        payload_size: plaintext.len() as u32,
        nonce_commitment: nonce_commitment(inner.sender(), inner.nonce()),
        salt,
        aead_nonce,
    };
    validate_open(&open)?;
    let aad = aad_of(&open);
    let ciphertext = seal_raw(key, &aead_nonce, &aad, &plaintext)?;
    let sealed = SealedTx {
        open,
        ciphertext,
        signature: Vec::new(),
    };
    validate_sealed_envelope(&sealed)?;
    Ok(sealed)
}

/// Seal a plain inner transaction with the deterministic AEAD nonce
/// (`deterministic_aead_nonce(salt, plaintext)`).
pub fn seal_transaction(
    inner: &Transaction,
    key: &[u8; 32],
    salt: [u8; 32],
) -> Result<SealedTx, EncryptedError> {
    let plaintext = serialize_transaction_signed(inner);
    if plaintext.len() > MAX_SEALED_PAYLOAD {
        return Err(EncryptedError::PayloadTooLarge);
    }
    let nonce = deterministic_aead_nonce(&salt, &plaintext);
    seal_transaction_with_nonce(inner, key, salt, nonce)
}

/// Open the sealed payload bytes (AEAD decrypt + size check).
pub fn open_sealed_payload(sealed: &SealedTx, key: &[u8; 32]) -> Result<Vec<u8>, EncryptedError> {
    validate_sealed_envelope(sealed)?;
    if sealed.ciphertext.len() < AEAD_TAG_LEN {
        return Err(EncryptedError::InvalidEnvelope(
            "ciphertext shorter than AEAD tag",
        ));
    }
    let aad = aad_of(&sealed.open);
    let plaintext = open_raw(key, &sealed.open.aead_nonce, &aad, &sealed.ciphertext)?;
    if plaintext.len() != sealed.open.payload_size as usize {
        return Err(EncryptedError::InvalidEnvelope(
            "opened payload size does not match the open part",
        ));
    }
    Ok(plaintext)
}

fn parse_inner_checked(payload: &[u8], open: &SealedOpen) -> Result<Transaction, EncryptedError> {
    let inner = deserialize_transaction_signed(payload).map_err(EncryptedError::InvalidInner)?;
    match inner {
        Transaction::Transfer(_) | Transaction::Create(_) | Transaction::Call(_) => {}
        _ => {
            return Err(EncryptedError::InvalidInner(
                "nested sealed/reveal transaction",
            ))
        }
    }
    if inner.chain_id() != open.chain_id {
        return Err(EncryptedError::ChainIdMismatch);
    }
    if inner.max_fee_per_gas() != open.max_fee_per_gas
        || inner.max_priority_fee_per_gas() != open.max_priority_fee_per_gas
        || tx_gas_limit(&inner) != open.gas_limit
    {
        return Err(EncryptedError::FeeBidMismatch);
    }
    if nonce_commitment(inner.sender(), inner.nonce()) != open.nonce_commitment {
        return Err(EncryptedError::NonceCommitmentMismatch);
    }
    Ok(inner)
}

/// Open a carrier and verify the inner transaction against the open part
/// (chain id, fee bid, nonce commitment). Signature validity is the normal
/// post-decryption `verify_transaction` rule.
pub fn open_sealed_transaction(
    sealed: &SealedTx,
    key: &[u8; 32],
) -> Result<Transaction, EncryptedError> {
    let payload = open_sealed_payload(sealed, key)?;
    parse_inner_checked(&payload, &sealed.open)
}

/// Pure reveal verification used by the state transition (ADR-0040 §4).
///
/// Checks the reveal delay, the ciphertext commitment, the AEAD tag over the
/// open-part AAD, the declared plaintext size and the inner-transaction
/// bindings. Any error maps to an honest `SealedInvalid` receipt — the block
/// still applies and the inner transaction never executes.
pub fn verify_reveal(reveal: &RevealTx, reveal_height: u64) -> Result<Transaction, EncryptedError> {
    validate_open(&reveal.open)?;
    if reveal.open.chain_id != reveal.chain_id {
        return Err(EncryptedError::ChainIdMismatch);
    }
    if reveal.ciphertext.len() > MAX_SEALED_CIPHERTEXT {
        return Err(EncryptedError::CiphertextTooLarge);
    }
    if reveal.plaintext.len() > MAX_SEALED_PAYLOAD {
        return Err(EncryptedError::PayloadTooLarge);
    }
    let expected_txid = txid_of_sealed(&reveal.ciphertext, &reveal.open.salt);
    if expected_txid != reveal.sealed_txid {
        return Err(EncryptedError::CommitmentMismatch);
    }
    let earliest = reveal
        .sealed_height
        .checked_add(SEALED_REVEAL_DELAY)
        .ok_or(EncryptedError::RevealTooEarly {
            sealed_height: reveal.sealed_height,
            height: reveal_height,
            delay: SEALED_REVEAL_DELAY,
        })?;
    if reveal_height < earliest {
        return Err(EncryptedError::RevealTooEarly {
            sealed_height: reveal.sealed_height,
            height: reveal_height,
            delay: SEALED_REVEAL_DELAY,
        });
    }
    let sealed = SealedTx {
        open: reveal.open.clone(),
        ciphertext: reveal.ciphertext.clone(),
        signature: Vec::new(),
    };
    let payload = open_sealed_payload(&sealed, &reveal.key)?;
    if payload != reveal.plaintext {
        return Err(EncryptedError::InvalidInner(
            "revealed plaintext does not match the decrypted payload",
        ));
    }
    parse_inner_checked(&payload, &reveal.open)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::serialize::txid;

    const CHAIN: u32 = 3;

    fn key() -> [u8; 32] {
        let mut k = [0u8; 32];
        for (i, b) in k.iter_mut().enumerate() {
            *b = i as u8;
        }
        k
    }

    fn inner() -> Transaction {
        let mut tx = Transaction::transfer("sender1", "receiver1", 100, 1, CHAIN);
        if let Transaction::Transfer(ref mut t) = tx {
            t.max_fee_per_gas = 100;
            t.max_priority_fee_per_gas = 10;
        }
        *tx.signature_mut() = vec![1, 2, 3, 4];
        tx
    }

    #[test]
    fn seal_open_roundtrip_and_commitment() {
        let salt = [7u8; 32];
        let sealed = seal_transaction(&inner(), &key(), salt).unwrap();
        assert_eq!(
            sealed.open.payload_size as usize,
            serialize_transaction_signed(&inner()).len()
        );
        assert_eq!(
            txid(&Transaction::Sealed(sealed.clone())),
            txid_of_sealed(&sealed.ciphertext, &salt)
        );
        let opened = open_sealed_transaction(&sealed, &key()).unwrap();
        assert_eq!(opened, inner());
    }

    #[test]
    fn deterministic_seal_is_byte_identical() {
        let salt = [9u8; 32];
        let a = seal_transaction(&inner(), &key(), salt).unwrap();
        let b = seal_transaction(&inner(), &key(), salt).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn wrong_key_or_tampered_ciphertext_fails_aead() {
        let sealed = seal_transaction(&inner(), &key(), [3u8; 32]).unwrap();
        let mut wrong_key = key();
        wrong_key[0] ^= 1;
        assert_eq!(
            open_sealed_transaction(&sealed, &wrong_key),
            Err(EncryptedError::AeadFailed)
        );
        let mut tampered = sealed.clone();
        tampered.ciphertext[0] ^= 0x80;
        assert_eq!(
            open_sealed_transaction(&tampered, &key()),
            Err(EncryptedError::AeadFailed)
        );
    }

    #[test]
    fn tampered_open_part_breaks_aad() {
        let sealed = seal_transaction(&inner(), &key(), [4u8; 32]).unwrap();
        let mut tampered = sealed.clone();
        tampered.open.max_priority_fee_per_gas = 1; // AAD changes
        assert_eq!(
            open_sealed_transaction(&tampered, &key()),
            Err(EncryptedError::AeadFailed)
        );
    }

    #[test]
    fn admission_rejects_caps_and_fee_floor() {
        let sealed = seal_transaction(&inner(), &key(), [5u8; 32]).unwrap();
        assert!(check_admission(&sealed, CHAIN, 50, true).is_ok());
        assert_eq!(
            check_admission(&sealed, CHAIN, 101, true),
            Err(EncryptedError::InvalidEnvelope(
                "fee bid below the current base fee"
            ))
        );
        assert!(check_admission(&sealed, CHAIN, 101, false).is_ok());
        assert_eq!(
            check_admission(&sealed, CHAIN + 1, 50, true),
            Err(EncryptedError::ChainIdMismatch)
        );
        let mut huge = sealed.clone();
        huge.open.payload_size = (MAX_SEALED_PAYLOAD + 1) as u32;
        assert_eq!(
            check_admission(&huge, CHAIN, 0, false),
            Err(EncryptedError::PayloadTooLarge)
        );
        let mut huge_ct = sealed.clone();
        huge_ct.ciphertext = vec![0u8; MAX_SEALED_CIPHERTEXT + 1];
        assert_eq!(
            check_admission(&huge_ct, CHAIN, 0, false),
            Err(EncryptedError::CiphertextTooLarge)
        );
    }

    #[test]
    fn reveal_verifies_after_delay_only() {
        let salt = [11u8; 32];
        let sealed = seal_transaction(&inner(), &key(), salt).unwrap();
        let sealed_txid = txid_of_sealed(&sealed.ciphertext, &salt);
        let reveal = RevealTx {
            chain_id: CHAIN,
            sealed_txid,
            sealed_height: 10,
            open: sealed.open.clone(),
            ciphertext: sealed.ciphertext.clone(),
            key: key(),
            plaintext: serialize_transaction_signed(&inner()),
            signature: Vec::new(),
        };
        assert!(matches!(
            verify_reveal(&reveal, 11),
            Err(EncryptedError::RevealTooEarly { .. })
        ));
        assert_eq!(verify_reveal(&reveal, 12).unwrap(), inner());
    }

    #[test]
    fn reveal_rejects_commitment_and_plaintext_tamper() {
        let salt = [12u8; 32];
        let sealed = seal_transaction(&inner(), &key(), salt).unwrap();
        let sealed_txid = txid_of_sealed(&sealed.ciphertext, &salt);
        let mut reveal = RevealTx {
            chain_id: CHAIN,
            sealed_txid,
            sealed_height: 0,
            open: sealed.open.clone(),
            ciphertext: sealed.ciphertext.clone(),
            key: key(),
            plaintext: serialize_transaction_signed(&inner()),
            signature: Vec::new(),
        };
        let mut forged = reveal.clone();
        forged.sealed_txid[0] ^= 1;
        assert_eq!(
            verify_reveal(&forged, 100),
            Err(EncryptedError::CommitmentMismatch)
        );
        let mut bad_plain = reveal.clone();
        bad_plain.plaintext[0] ^= 1;
        assert!(matches!(
            verify_reveal(&bad_plain, 100),
            Err(EncryptedError::InvalidInner(_))
        ));
        reveal.chain_id = CHAIN + 1;
        assert_eq!(
            verify_reveal(&reveal, 100),
            Err(EncryptedError::ChainIdMismatch)
        );
    }
}
