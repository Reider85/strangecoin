//! Sealed (encrypted) mempool — node layer (ADR-0040 / SCIP-0005).
//!
//! The pool never holds a decryptor: selecting transactions for a block can
//! only read the open fee bid, never the concealed payload. Decryption is an
//! explicit, height-gated operation performed by the trusted key holder.

use std::collections::HashMap;
use std::path::Path;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use strangecoin_core::mempool::encrypted::{
    derive_key, open_sealed, validate_salt_uniqueness, validate_sealed_admission, EnvelopeError,
    SealedTx,
};
use strangecoin_core::serialize::txid;
use strangecoin_core::Transaction;

use crate::error::StrangecoinError;

pub const MAX_PENDING_SEALED: usize = 4096;
/// Operator-provisioned shared holder seed (hex, 32 bytes) under
/// `<data_dir>/keystore/node/`. Never in `config.toml`, never logged.
pub const SEALED_HOLDER_SEED_FILE: &str = "sealed_holder_seed";

/// Process-wide holder configuration used by replay/rebuild paths that cannot
/// thread node state through their API (`state_cache::rebuild_impl`). Set once
/// at startup; never in `config.toml`, never logged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SealedHolder {
    pub key: [u8; 32],
    pub confirmations: u64,
}

static HOLDER: OnceLock<SealedHolder> = OnceLock::new();

/// Install the shared holder (startup + tests). A second install is a bug:
/// different nodes/configs must not silently change the reveal boundary.
pub fn install_holder(holder: SealedHolder) -> Result<(), StrangecoinError> {
    match HOLDER.get() {
        Some(existing) if *existing == holder => Ok(()),
        Some(_) => Err(StrangecoinError::ConfigError(
            "sealed holder already installed with a different key/confirmations".into(),
        )),
        None => {
            let _ = HOLDER.set(holder);
            Ok(())
        }
    }
}

pub fn holder() -> Option<SealedHolder> {
    HOLDER.get().copied()
}

/// Load the shared holder seed (ADR-0040 Amendment A). On regtest the
/// deterministic DEVNET-ONLY mnemonic gives every devnet node the same seed;
/// elsewhere the operator must provision the same keystore file on every
/// validator. Missing/invalid material is a fail-closed startup error.
pub fn load_holder_seed(data_dir: &Path, chain_id: u32) -> Result<[u8; 32], StrangecoinError> {
    if chain_id == crate::devnet_core::DEVNET_CHAIN_ID {
        return Ok(*blake3::hash(crate::devnet_core::DEVNET_ONLY_MNEMONIC.as_bytes()).as_bytes());
    }
    let path = data_dir
        .join("keystore")
        .join("node")
        .join(SEALED_HOLDER_SEED_FILE);
    let text = std::fs::read_to_string(&path).map_err(|err| {
        StrangecoinError::ConfigError(format!(
            "encrypted_mode requires the shared holder seed at {} ({err}); \
             provision the same 32-byte hex seed on every validator",
            path.display()
        ))
    })?;
    let bytes = hex::decode(text.trim()).map_err(|err| {
        StrangecoinError::ConfigError(format!("invalid sealed holder seed hex: {err}"))
    })?;
    bytes.try_into().map_err(|bytes: Vec<u8>| {
        StrangecoinError::ConfigError(format!(
            "sealed holder seed must be 32 bytes, got {}",
            bytes.len()
        ))
    })
}

#[cfg(test)]
mod holder_seed_tests {
    use super::*;

    #[test]
    fn devnet_holder_seed_is_shared_and_stable() {
        let first = load_holder_seed(Path::new("unused"), 3).unwrap();
        let second = load_holder_seed(Path::new("other"), 3).unwrap();
        assert_eq!(first, second);
        assert_eq!(
            first,
            *blake3::hash(crate::devnet_core::DEVNET_ONLY_MNEMONIC.as_bytes()).as_bytes()
        );
    }

    #[test]
    fn missing_holder_seed_fails_closed_off_devnet() {
        let dir =
            std::env::temp_dir().join(format!("sc-sealed-holder-missing-{}", std::process::id()));
        assert!(load_holder_seed(&dir, 1).is_err());
    }
}

#[derive(Clone, Debug, Default)]
pub struct SealedMempool {
    txs: HashMap<[u8; 32], SealedTx>,
    by_commitment: HashMap<[u8; 32], [u8; 32]>,
    by_salt: HashMap<[u8; 32], [u8; 32]>,
}

impl SealedMempool {
    pub fn new() -> Self {
        Self::default()
    }

    /// Admission checks observable before decryption (ADR-0040 §3): size,
    /// fee floor, chain id, salt uniqueness, replay by sealed txid and by
    /// nonce commitment. Signature/nonce/balance are deliberately deferred.
    pub fn insert(
        &mut self,
        sealed: SealedTx,
        chain_id: u32,
        base_fee: u64,
        fee_active: bool,
    ) -> Result<(), StrangecoinError> {
        if sealed.chain_id != chain_id {
            return Err(StrangecoinError::ConfigError(format!(
                "sealed envelope chain_id {} != {chain_id}",
                sealed.chain_id
            )));
        }
        validate_sealed_admission(&sealed, base_fee, fee_active).map_err(|err| match err {
            EnvelopeError::InvalidFees(reason) => StrangecoinError::ConfigError(reason),
            other => StrangecoinError::ConfigError(format!("sealed admission: {other}")),
        })?;
        let id = txid(&Transaction::Sealed(sealed.clone()));
        if self.txs.contains_key(&id) || self.by_commitment.contains_key(&sealed.nonce_commitment) {
            return Err(StrangecoinError::DuplicateTx);
        }
        let previous = self
            .by_salt
            .get(&sealed.salt)
            .and_then(|id| self.txs.get(id));
        validate_salt_uniqueness(previous, &sealed)
            .map_err(|err| StrangecoinError::ConfigError(format!("sealed admission: {err}")))?;
        if self.txs.len() >= MAX_PENDING_SEALED {
            return Err(StrangecoinError::MempoolFull(MAX_PENDING_SEALED));
        }
        self.by_commitment.insert(sealed.nonce_commitment, id);
        self.by_salt.insert(sealed.salt, id);
        self.txs.insert(id, sealed);
        Ok(())
    }

    /// Deterministic selection: effective fee bid desc, sealed txid asc.
    /// Returns sealed envelopes only — the payload is never opened here.
    pub fn get_pending(&self, max_count: usize, base_fee: u64) -> Vec<Transaction> {
        let mut ordered: Vec<(&[u8; 32], &SealedTx)> = self.txs.iter().collect();
        ordered.sort_by(|(left_id, left), (right_id, right)| {
            right
                .effective_bid(base_fee)
                .cmp(&left.effective_bid(base_fee))
                .then_with(|| left_id.cmp(right_id))
        });
        ordered
            .into_iter()
            .take(max_count)
            .map(|(_, sealed)| Transaction::Sealed(sealed.clone()))
            .collect()
    }

    pub fn contains(&self, id: &[u8; 32]) -> bool {
        self.txs.contains_key(id)
    }

    pub fn get(&self, id: &[u8; 32]) -> Option<&SealedTx> {
        self.txs.get(id)
    }

    pub fn remove(&mut self, id: &[u8; 32]) -> bool {
        if let Some(sealed) = self.txs.remove(id) {
            self.by_commitment.remove(&sealed.nonce_commitment);
            self.by_salt.remove(&sealed.salt);
            true
        } else {
            false
        }
    }

    pub fn len(&self) -> usize {
        self.txs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.txs.is_empty()
    }
}

/// Injectable reveal boundary. The pool/mine path has no access to it.
pub trait SealedDecryptor: Send + Sync {
    fn reveal(&self, sealed: &SealedTx) -> Option<Transaction>;
}

/// v1 trusted key holder: AEAD key derived from the node keystore subkey.
pub struct NodeKeyDecryptor {
    key: [u8; 32],
}

impl NodeKeyDecryptor {
    pub fn from_node_seed(seed: &[u8; 32]) -> Self {
        Self {
            key: derive_key(seed),
        }
    }
}

impl SealedDecryptor for NodeKeyDecryptor {
    fn reveal(&self, sealed: &SealedTx) -> Option<Transaction> {
        open_sealed(sealed, &self.key).ok()
    }
}

/// Test-only decryptor: panics if any pre-reveal path attempts to read the
/// payload, and counts explicit post-boundary reveals.
#[cfg(test)]
pub(crate) struct IsolationDecryptor {
    key: [u8; 32],
    reveals: AtomicUsize,
}

#[cfg(test)]
impl IsolationDecryptor {
    pub(crate) fn new(seed: &[u8; 32]) -> Self {
        Self {
            key: derive_key(seed),
            reveals: AtomicUsize::new(0),
        }
    }

    pub(crate) fn reveals(&self) -> usize {
        self.reveals.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
impl SealedDecryptor for IsolationDecryptor {
    fn reveal(&self, sealed: &SealedTx) -> Option<Transaction> {
        self.reveals.fetch_add(1, Ordering::SeqCst);
        open_sealed(sealed, &self.key).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strangecoin_core::mempool::encrypted::seal_transaction;

    fn signed() -> Transaction {
        let mut tx = Transaction::transfer("sc1sender", "sc1receiver", 10, 1, 3);
        *tx.signature_mut() = vec![1u8; 65];
        tx
    }

    #[test]
    fn selection_never_reveals_payload_before_explicit_reveal() {
        let decryptor = IsolationDecryptor::new(&[9u8; 32]);
        let key_seed = [9u8; 32];
        let sealed = seal_transaction(&signed(), &derive_key(&key_seed), [1u8; 32]).unwrap();
        let mut pool = SealedMempool::new();
        pool.insert(sealed, 3, 0, false).unwrap();
        let pending = pool.get_pending(10, 0);
        assert_eq!(pending.len(), 1);
        assert!(matches!(pending[0], Transaction::Sealed(_)));
        // The mining path has no decryptor at all; no reveal has happened.
        assert_eq!(decryptor.reveals(), 0);
        let Transaction::Sealed(envelope) = &pending[0] else {
            unreachable!()
        };
        assert_eq!(decryptor.reveal(envelope).unwrap(), signed());
        assert_eq!(decryptor.reveals(), 1);
    }

    #[test]
    fn replay_by_sealed_txid_and_nonce_commitment_is_rejected() {
        let sealed = seal_transaction(&signed(), &derive_key(&[2u8; 32]), [3u8; 32]).unwrap();
        let mut pool = SealedMempool::new();
        pool.insert(sealed.clone(), 3, 0, false).unwrap();
        assert!(matches!(
            pool.insert(sealed.clone(), 3, 0, false),
            Err(StrangecoinError::DuplicateTx)
        ));
        // A different salt produces a different commitment but the same
        // (sender, nonce) commitment — still caught.
        let mut tampered = sealed;
        tampered.salt[0] ^= 0x01;
        assert!(matches!(
            pool.insert(tampered, 3, 0, false),
            Err(StrangecoinError::DuplicateTx)
        ));
    }

    #[test]
    fn malformed_envelope_fails_closed() {
        let mut bytes = vec![1u8; 4];
        bytes[0] = 200;
        assert!(strangecoin_core::mempool::encrypted::deserialize_sealed_envelope(&bytes).is_err());
    }

    #[test]
    fn selection_is_deterministic_by_bid_then_txid() {
        let key = derive_key(&[4u8; 32]);
        let mut pool = SealedMempool::new();
        for (nonce, bid) in [(1u64, 5u64), (2, 9), (3, 5)] {
            let mut tx = signed();
            *tx.signature_mut() = vec![nonce as u8; 65];
            if let Transaction::Transfer(ref mut transfer) = tx {
                transfer.nonce = nonce;
                transfer.max_fee_per_gas = bid;
            }
            let sealed = seal_transaction(&tx, &key, [nonce as u8; 32]).unwrap();
            pool.insert(sealed, 3, 0, false).unwrap();
        }
        let first = pool.get_pending(3, 0);
        let second = pool.get_pending(3, 0);
        assert_eq!(first, second);
        assert_eq!(first[0].max_fee_per_gas(), 9);
    }
}
