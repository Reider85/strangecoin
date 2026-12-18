//! Sealed transaction envelope codec and admission rules (ADR-0040 / SCIP-0005).
//!
//! Pure functions only: no I/O, no clock, no RNG. The AEAD nonce is derived
//! from the caller-supplied `salt`, so a given (key, salt, transaction) triple
//! always produces byte-identical ciphertext — the determinism gate V-21.

use chacha20poly1305::{
    aead::{Aead, Payload},
    ChaCha20Poly1305, KeyInit, Nonce,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

use crate::economics::fee_market::validate_tx_fee_fields;
use crate::types::Transaction;

/// Envelope codec version. Independent of the block `FORMAT_VERSION`: the
/// envelope is a mempool/wire object, while `Transaction::Sealed` embeds its
/// bytes under the block format version.
pub const ENVELOPE_FORMAT_VERSION: u8 = 1;
const COMMITMENT_DOMAIN: &[u8] = b"sc-sealed-nonce-commit-v1";
const KEY_DOMAIN: &[u8] = b"encrypted_mempool_v1";
/// 1 version + 4 chain_id + 8 + 8 fee bid + 4 length + 32 commitment + 32 salt.
pub const OPEN_PREFIX_LEN: usize = 89;
/// Maximum ciphertext so that the whole envelope stays under `MAX_TX_SIZE`
/// (256 KiB), the same cap as plaintext gossip (ADR-0040 §3).
pub const MAX_SEALED_CIPHERTEXT: usize = 256 * 1024 - OPEN_PREFIX_LEN;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EnvelopeError {
    #[error("sealed envelope truncated: need {need} bytes, got {got}")]
    Truncated { need: usize, got: usize },
    #[error("unsupported envelope format version {got}, expected {expected}")]
    UnsupportedVersion { got: u8, expected: u8 },
    #[error("sealed length mismatch: declared {declared}, actual {actual}")]
    LengthMismatch { declared: usize, actual: usize },
    #[error("sealed ciphertext exceeds cap {cap} bytes")]
    Oversize { cap: usize },
    #[error("trailing bytes after sealed envelope")]
    TrailingBytes,
    #[error("AEAD authentication failed (tampered ciphertext or open prefix)")]
    AuthenticationFailed,
    #[error("decrypted payload is not a canonical transaction: {0}")]
    InvalidPayload(&'static str),
    #[error("decrypted transaction does not match the open envelope: {0}")]
    OpenMismatch(&'static str),
    #[error("invalid sealed fee fields: {0}")]
    InvalidFees(String),
    #[error("salt reused with a different ciphertext (AEAD nonce reuse)")]
    SaltReuse,
    #[error("sealed envelope exceeds MAX_TX_SIZE once the open prefix is included")]
    EnvelopeOversize,
}

/// A sealed transaction: the open, fee-priced prefix plus the AEAD ciphertext
/// of the canonical signed plaintext transaction.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SealedTx {
    pub format_version: u8,
    pub chain_id: u32,
    pub max_fee_per_gas: u64,
    pub max_priority_fee_per_gas: u64,
    pub nonce_commitment: [u8; 32],
    pub salt: [u8; 32],
    pub ciphertext: Vec<u8>,
    /// Mutable-signature seam used by generic `Transaction` helpers; always
    /// empty for a sealed tx (its signed preimage lives inside the ciphertext).
    pub signature: Vec<u8>,
}

impl SealedTx {
    pub fn sealed_txid(&self) -> [u8; 32] {
        sealed_txid(&self.ciphertext, &self.salt)
    }

    /// Open prefix (AEAD associated data), exactly as written by the codec.
    pub fn open_prefix(&self) -> Vec<u8> {
        serialize_open_prefix(self)
    }

    pub fn effective_bid(&self, base_fee: u64) -> u64 {
        self.max_fee_per_gas
            .min(base_fee.saturating_add(self.max_priority_fee_per_gas))
    }
}

impl Serialize for SealedTx {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("SealedTx", 7)?;
        state.serialize_field("version", &self.format_version)?;
        state.serialize_field("chain_id", &self.chain_id)?;
        state.serialize_field("max_fee_per_gas", &self.max_fee_per_gas)?;
        state.serialize_field("max_priority_fee_per_gas", &self.max_priority_fee_per_gas)?;
        state.serialize_field("nonce_commitment", &hex::encode(self.nonce_commitment))?;
        state.serialize_field("salt", &hex::encode(self.salt))?;
        state.serialize_field("ciphertext", &hex::encode(&self.ciphertext))?;
        state.end()
    }
}

impl<'de> Deserialize<'de> for SealedTx {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Repr {
            version: u8,
            chain_id: u32,
            max_fee_per_gas: u64,
            max_priority_fee_per_gas: u64,
            nonce_commitment: String,
            salt: String,
            ciphertext: String,
        }
        let repr = Repr::deserialize(deserializer)?;
        let commitment = hex_to_array::<32>(&repr.nonce_commitment, "nonce_commitment")
            .map_err(serde::de::Error::custom)?;
        let salt = hex_to_array::<32>(&repr.salt, "salt").map_err(serde::de::Error::custom)?;
        let ciphertext = hex::decode(&repr.ciphertext).map_err(serde::de::Error::custom)?;
        Ok(Self {
            format_version: repr.version,
            chain_id: repr.chain_id,
            max_fee_per_gas: repr.max_fee_per_gas,
            max_priority_fee_per_gas: repr.max_priority_fee_per_gas,
            nonce_commitment: commitment,
            salt,
            ciphertext,
            signature: Vec::new(),
        })
    }
}

fn hex_to_array<const N: usize>(value: &str, field: &str) -> Result<[u8; N], String> {
    let bytes = hex::decode(value).map_err(|e| format!("{field}: {e}"))?;
    let len = bytes.len();
    bytes
        .try_into()
        .map_err(|_| format!("{field}: expected {N} bytes, got {len}"))
}

/// `txid = blake3(ciphertext || salt)` (ADR-0040 §2, invariant #12 extension).
pub fn sealed_txid(ciphertext: &[u8], salt: &[u8; 32]) -> [u8; 32] {
    let mut preimage = Vec::with_capacity(ciphertext.len() + 32);
    preimage.extend_from_slice(ciphertext);
    preimage.extend_from_slice(salt);
    *blake3::hash(&preimage).as_bytes()
}

/// One-way commitment over `(sender, nonce)` — replay detection without
/// revealing the sender in the clear part of the envelope.
pub fn compute_nonce_commitment(tx: &Transaction) -> [u8; 32] {
    let mut preimage = Vec::new();
    preimage.extend_from_slice(COMMITMENT_DOMAIN);
    preimage.extend_from_slice(tx.sender().as_bytes());
    preimage.extend_from_slice(&tx.nonce().to_be_bytes());
    *blake3::hash(&preimage).as_bytes()
}

/// Deterministic AEAD nonce = `blake3(salt)[0..12]` (ADR-0040 §1).
pub fn derive_nonce(salt: &[u8; 32]) -> Nonce {
    let digest = blake3::hash(salt);
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&digest.as_bytes()[..12]);
    Nonce::from(nonce)
}

/// v1 trusted-key-holder subkey: `blake3(node_seed || "encrypted_mempool_v1")`.
pub fn derive_key(node_seed: &[u8; 32]) -> [u8; 32] {
    let mut preimage = Vec::with_capacity(32 + KEY_DOMAIN.len());
    preimage.extend_from_slice(node_seed);
    preimage.extend_from_slice(KEY_DOMAIN);
    *blake3::hash(&preimage).as_bytes()
}

fn serialize_open_prefix(sealed: &SealedTx) -> Vec<u8> {
    let mut out = Vec::with_capacity(OPEN_PREFIX_LEN);
    out.push(sealed.format_version);
    out.extend_from_slice(&sealed.chain_id.to_be_bytes());
    out.extend_from_slice(&sealed.max_fee_per_gas.to_be_bytes());
    out.extend_from_slice(&sealed.max_priority_fee_per_gas.to_be_bytes());
    out.extend_from_slice(&(sealed.ciphertext.len() as u32).to_be_bytes());
    out.extend_from_slice(&sealed.nonce_commitment);
    out.extend_from_slice(&sealed.salt);
    out
}

/// Canonical wire/storage encoding: open prefix followed by ciphertext.
pub fn serialize_sealed_envelope(sealed: &SealedTx) -> Vec<u8> {
    let mut out = serialize_open_prefix(sealed);
    out.extend_from_slice(&sealed.ciphertext);
    out
}

pub fn deserialize_sealed_envelope(bytes: &[u8]) -> Result<SealedTx, EnvelopeError> {
    if bytes.len() < OPEN_PREFIX_LEN {
        return Err(EnvelopeError::Truncated {
            need: OPEN_PREFIX_LEN,
            got: bytes.len(),
        });
    }
    let format_version = bytes[0];
    if format_version != ENVELOPE_FORMAT_VERSION {
        return Err(EnvelopeError::UnsupportedVersion {
            got: format_version,
            expected: ENVELOPE_FORMAT_VERSION,
        });
    }
    let mut offset = 1usize;
    let chain_id = read_u32(bytes, &mut offset);
    let max_fee_per_gas = read_u64(bytes, &mut offset);
    let max_priority_fee_per_gas = read_u64(bytes, &mut offset);
    let declared = read_u32(bytes, &mut offset) as usize;
    let mut nonce_commitment = [0u8; 32];
    nonce_commitment.copy_from_slice(&bytes[offset..offset + 32]);
    offset += 32;
    let mut salt = [0u8; 32];
    salt.copy_from_slice(&bytes[offset..offset + 32]);
    offset += 32;
    if declared != bytes.len() - offset {
        return Err(EnvelopeError::LengthMismatch {
            declared,
            actual: bytes.len() - offset,
        });
    }
    if declared > MAX_SEALED_CIPHERTEXT {
        return Err(EnvelopeError::Oversize {
            cap: MAX_SEALED_CIPHERTEXT,
        });
    }
    if offset + declared != bytes.len() {
        return Err(EnvelopeError::TrailingBytes);
    }
    Ok(SealedTx {
        format_version,
        chain_id,
        max_fee_per_gas,
        max_priority_fee_per_gas,
        nonce_commitment,
        salt,
        ciphertext: bytes[offset..].to_vec(),
        signature: Vec::new(),
    })
}

fn read_u32(bytes: &[u8], offset: &mut usize) -> u32 {
    let mut buf = [0u8; 4];
    buf.copy_from_slice(&bytes[*offset..*offset + 4]);
    *offset += 4;
    u32::from_be_bytes(buf)
}

fn read_u64(bytes: &[u8], offset: &mut usize) -> u64 {
    let mut buf = [0u8; 8];
    buf.copy_from_slice(&bytes[*offset..*offset + 8]);
    *offset += 8;
    u64::from_be_bytes(buf)
}

/// Admission checks observable before decryption. Signature, nonce-chain and
/// balance are deliberately NOT checked here (ADR-0040 §3).
pub fn validate_sealed_admission(
    sealed: &SealedTx,
    base_fee: u64,
    fee_active: bool,
) -> Result<(), EnvelopeError> {
    if sealed.format_version != ENVELOPE_FORMAT_VERSION {
        return Err(EnvelopeError::UnsupportedVersion {
            got: sealed.format_version,
            expected: ENVELOPE_FORMAT_VERSION,
        });
    }
    if sealed.ciphertext.len() > MAX_SEALED_CIPHERTEXT
        || OPEN_PREFIX_LEN
            .checked_add(sealed.ciphertext.len())
            .is_none_or(|total| total > 256 * 1024)
    {
        return Err(EnvelopeError::EnvelopeOversize);
    }
    let as_tx = Transaction::Sealed(sealed.clone());
    validate_tx_fee_fields(&as_tx, base_fee, fee_active)
        .map_err(|e| EnvelopeError::InvalidFees(e.to_string()))
}

/// Pure replay/nonce-safety rule (ADR-0040 §1/§3): a salt may be used only once
/// per holder key. Reusing it for a different ciphertext reuses the ChaCha20
/// `(key, nonce)` pair and is rejected; re-submitting the identical envelope
/// is an ordinary duplicate handled by the sealed-txid rule.
pub fn validate_salt_uniqueness(
    previous: Option<&SealedTx>,
    candidate: &SealedTx,
) -> Result<(), EnvelopeError> {
    if let Some(previous) = previous {
        if previous.salt == candidate.salt && previous.ciphertext != candidate.ciphertext {
            return Err(EnvelopeError::SaltReuse);
        }
    }
    Ok(())
}

/// Seal a canonical signed transaction. The plaintext bytes are the full
/// `serialize_transaction_signed` output; the open prefix is the AEAD AAD.
pub fn seal_transaction(
    tx: &Transaction,
    key: &[u8; 32],
    salt: [u8; 32],
) -> Result<SealedTx, EnvelopeError> {
    if matches!(tx, Transaction::Sealed(_)) {
        return Err(EnvelopeError::InvalidPayload("nested sealed transaction"));
    }
    let plaintext = crate::serialize::serialize_transaction_signed(tx);
    if plaintext
        .len()
        .checked_add(16)
        .is_none_or(|total| total > MAX_SEALED_CIPHERTEXT)
    {
        return Err(EnvelopeError::EnvelopeOversize);
    }
    let cipher = ChaCha20Poly1305::new_from_slice(key)
        .map_err(|_| EnvelopeError::InvalidPayload("bad key length"))?;
    let candidate = SealedTx {
        format_version: ENVELOPE_FORMAT_VERSION,
        chain_id: tx.chain_id(),
        max_fee_per_gas: tx.max_fee_per_gas(),
        max_priority_fee_per_gas: tx.max_priority_fee_per_gas(),
        nonce_commitment: compute_nonce_commitment(tx),
        salt,
        // The AAD binds `sealed_len`; ChaCha20-Poly1305 expands the payload by
        // exactly 16 tag bytes, so fix the length before computing the AAD.
        ciphertext: vec![0u8; plaintext.len() + 16],
        signature: Vec::new(),
    };
    let aad = serialize_open_prefix(&candidate);
    let ciphertext = cipher
        .encrypt(
            &derive_nonce(&salt),
            Payload {
                msg: &plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| EnvelopeError::AuthenticationFailed)?;
    Ok(SealedTx {
        ciphertext,
        ..candidate
    })
}

/// Decrypt a sealed envelope and verify that the recovered transaction agrees
/// with the open fee/chain/nonce fields. Any mismatch is fail-closed.
pub fn open_sealed(sealed: &SealedTx, key: &[u8; 32]) -> Result<Transaction, EnvelopeError> {
    let cipher = ChaCha20Poly1305::new_from_slice(key)
        .map_err(|_| EnvelopeError::InvalidPayload("bad key length"))?;
    let plaintext = cipher
        .decrypt(
            &derive_nonce(&sealed.salt),
            Payload {
                msg: &sealed.ciphertext,
                aad: &serialize_open_prefix(sealed),
            },
        )
        .map_err(|_| EnvelopeError::AuthenticationFailed)?;
    let tx = crate::serialize::deserialize_transaction_signed(&plaintext)
        .map_err(EnvelopeError::InvalidPayload)?;
    if matches!(tx, Transaction::Sealed(_)) {
        return Err(EnvelopeError::InvalidPayload("nested sealed transaction"));
    }
    if tx.chain_id() != sealed.chain_id {
        return Err(EnvelopeError::OpenMismatch("chain_id"));
    }
    if tx.max_fee_per_gas() != sealed.max_fee_per_gas
        || tx.max_priority_fee_per_gas() != sealed.max_priority_fee_per_gas
    {
        return Err(EnvelopeError::OpenMismatch("fee bid"));
    }
    if compute_nonce_commitment(&tx) != sealed.nonce_commitment {
        return Err(EnvelopeError::OpenMismatch("nonce commitment"));
    }
    Ok(tx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Transaction;
    use proptest::prelude::*;

    fn sample_tx() -> Transaction {
        let mut tx = Transaction::transfer("sc1sender", "sc1receiver", 100, 7, 3);
        *tx.signature_mut() = vec![1, 2, 3, 4];
        tx
    }

    #[test]
    fn round_trip_is_byte_identical_and_deterministic() {
        let key = derive_key(&[9u8; 32]);
        let salt = [7u8; 32];
        let sealed = seal_transaction(&sample_tx(), &key, salt).unwrap();
        let again = seal_transaction(&sample_tx(), &key, salt).unwrap();
        assert_eq!(sealed, again);
        let bytes = serialize_sealed_envelope(&sealed);
        assert_eq!(deserialize_sealed_envelope(&bytes).unwrap(), sealed);
        assert_eq!(open_sealed(&sealed, &key).unwrap(), sample_tx());
        assert_eq!(sealed_txid(&sealed.ciphertext, &salt), sealed.sealed_txid());
    }

    #[test]
    fn tampered_open_prefix_and_ciphertext_fail_closed() {
        let key = derive_key(&[1u8; 32]);
        let mut sealed = seal_transaction(&sample_tx(), &key, [2u8; 32]).unwrap();
        sealed.max_fee_per_gas += 1;
        assert!(matches!(
            open_sealed(&sealed, &key),
            Err(EnvelopeError::AuthenticationFailed)
        ));
        let mut sealed = seal_transaction(&sample_tx(), &key, [2u8; 32]).unwrap();
        sealed.ciphertext[0] ^= 0x01;
        assert!(matches!(
            open_sealed(&sealed, &key),
            Err(EnvelopeError::AuthenticationFailed)
        ));
    }

    #[test]
    fn oversize_truncated_and_version_are_rejected() {
        let bytes = vec![0u8; OPEN_PREFIX_LEN - 1];
        assert!(matches!(
            deserialize_sealed_envelope(&bytes),
            Err(EnvelopeError::Truncated { .. })
        ));
        let mut bytes = vec![0u8; OPEN_PREFIX_LEN];
        bytes[0] = 2;
        assert!(matches!(
            deserialize_sealed_envelope(&bytes),
            Err(EnvelopeError::UnsupportedVersion { .. })
        ));
        let key = derive_key(&[3u8; 32]);
        let mut sealed = seal_transaction(&sample_tx(), &key, [4u8; 32]).unwrap();
        sealed.ciphertext = vec![0u8; MAX_SEALED_CIPHERTEXT + 1];
        assert!(matches!(
            validate_sealed_admission(&sealed, 0, true),
            Err(EnvelopeError::EnvelopeOversize)
        ));
        // Exactly at the cap the envelope is still admissible.
        sealed.ciphertext = vec![0u8; MAX_SEALED_CIPHERTEXT];
        assert!(validate_sealed_admission(&sealed, 0, false).is_ok());
    }

    #[test]
    fn fee_floor_is_checked_before_decryption() {
        let key = derive_key(&[5u8; 32]);
        let sealed = seal_transaction(&sample_tx(), &key, [6u8; 32]).unwrap();
        assert!(validate_sealed_admission(&sealed, 0, false).is_ok());
        assert!(matches!(
            validate_sealed_admission(&sealed, 1, true),
            Err(EnvelopeError::InvalidFees(_))
        ));
    }

    proptest! {
        #[test]
        fn envelope_roundtrip_for_any_salt(salt in prop::array::uniform32(any::<u8>())) {
            let key = derive_key(&[8u8; 32]);
            let sealed = seal_transaction(&sample_tx(), &key, salt).unwrap();
            let bytes = serialize_sealed_envelope(&sealed);
            prop_assert_eq!(deserialize_sealed_envelope(&bytes).unwrap(), sealed.clone());
            prop_assert_eq!(open_sealed(&sealed, &key).unwrap(), sample_tx());
        }
    }
}
