//! Node-layer threshold-encryption mempool (S5-core-P04, ADR-0040, SCIP-0005).
//!
//! The pure envelope codec, AEAD seal/open and admission/reveal rules live in
//! `strangecoin_core::mempool::encrypted` (0 I/O). This module adds the
//! node-side state: a bounded pool of sealed carriers, deferred reveal
//! bookkeeping and the [`Decryptor`] seam.
//!
//! Determinism: the pool orders everything by commitment bytes, never by
//! insertion time or RNG. The AEAD nonce is derived deterministically by the
//! core `seal_transaction`. Reveals are gated by block height only.

use std::collections::HashMap;

use strangecoin_core::mempool::encrypted::{
    build_reveal, check_admission, derive_key_holder, open_sealed_transaction, seal_transaction,
    txid_of_sealed, EncryptedError, SEALED_REVEAL_DELAY,
};
use strangecoin_core::types::{RevealTx, SealedTx, Transaction};

/// Bounded number of pending sealed carriers (ADR-0040 §6). Mirrors the
/// plain mempool cap spirit; denied sealers get the typed `PoolFull` error.
pub const MAX_PENDING_SEALED: usize = 1024;

/// Decryptor seam: the production path is [`TrustedKeyHolder`]; tests inject a
/// mock to prove the mining path never sees plaintext before the reveal
/// boundary (ADR-0040 §3, КГ isolation test).
pub trait Decryptor: Send + Sync {
    /// Seal a plain inner transaction into a carrier.
    fn seal(&self, inner: &Transaction, salt: [u8; 32]) -> Result<SealedTx, EncryptedError>;
    /// Open a carrier (used by tests/RPC tooling; never by block assembly).
    fn open(&self, sealed: &SealedTx) -> Result<Transaction, EncryptedError>;
    /// Build the reveal released at `sealed_height + SEALED_REVEAL_DELAY`.
    fn build_reveal(
        &self,
        sealed: &SealedTx,
        sealed_height: u64,
    ) -> Result<RevealTx, EncryptedError>;
}

/// v1 trusted key holder: deterministic subkey of the node seed
/// (`blake3(node_seed || "encrypted_mempool_v1")`, ADR-0040 §3). The key is
/// never written to `config.toml`.
#[derive(Clone)]
pub struct TrustedKeyHolder {
    key: [u8; 32],
}

impl TrustedKeyHolder {
    pub fn from_seed(node_seed: &[u8; 32]) -> Self {
        Self {
            key: derive_key_holder(node_seed),
        }
    }

    pub fn key(&self) -> &[u8; 32] {
        &self.key
    }
}

impl Decryptor for TrustedKeyHolder {
    fn seal(&self, inner: &Transaction, salt: [u8; 32]) -> Result<SealedTx, EncryptedError> {
        seal_transaction(inner, &self.key, salt)
    }

    fn open(&self, sealed: &SealedTx) -> Result<Transaction, EncryptedError> {
        open_sealed_transaction(sealed, &self.key)
    }

    fn build_reveal(
        &self,
        sealed: &SealedTx,
        sealed_height: u64,
    ) -> Result<RevealTx, EncryptedError> {
        build_reveal(sealed, &self.key, sealed_height)
    }
}

/// Node-side encrypted pool: sealed carriers + queued reveals.
///
/// Isolation: block assembly only reads [`Self::pending_carriers`] (ciphertext
/// envelopes) and [`Self::ready_reveals`] (already released at the height
/// boundary). Nothing in this structure ever stores an opened payload before
/// the key holder releases it at `H + N`.
#[derive(Clone)]
pub struct EncryptedMempool {
    chain_id: u32,
    base_fee_per_gas: u64,
    fee_active: bool,
    envelopes: HashMap<[u8; 32], SealedTx>,
    reveals: HashMap<[u8; 32], RevealTx>,
}

impl Default for EncryptedMempool {
    fn default() -> Self {
        Self::new(strangecoin_core::consensus::CHAIN_ID_REGTEST)
    }
}

impl EncryptedMempool {
    pub fn new(chain_id: u32) -> Self {
        Self {
            chain_id,
            base_fee_per_gas: 0,
            fee_active: false,
            envelopes: HashMap::new(),
            reveals: HashMap::new(),
        }
    }

    pub fn set_base_fee(&mut self, base_fee_per_gas: u64) {
        self.base_fee_per_gas = base_fee_per_gas;
    }

    pub fn set_fee_active(&mut self, fee_active: bool) {
        self.fee_active = fee_active;
    }

    /// Admit a sealed carrier after pre-decryption validation (size caps,
    /// ciphertext-txid dedup, fee floor, chain id — ADR-0040 §6).
    pub fn insert_sealed(&mut self, sealed: SealedTx) -> Result<[u8; 32], EncryptedError> {
        let txid = check_admission(
            &sealed,
            self.chain_id,
            self.base_fee_per_gas,
            self.fee_active,
        )?;
        if self.envelopes.contains_key(&txid) {
            return Err(EncryptedError::DuplicateSealed);
        }
        if self.envelopes.len() >= MAX_PENDING_SEALED {
            return Err(EncryptedError::PoolFull);
        }
        self.envelopes.insert(txid, sealed);
        Ok(txid)
    }

    /// Queue a reveal (idempotent by ciphertext commitment).
    pub fn insert_reveal(&mut self, reveal: RevealTx) -> Result<[u8; 32], EncryptedError> {
        let sealed_txid = reveal.sealed_txid;
        if self.reveals.contains_key(&sealed_txid) {
            return Err(EncryptedError::DuplicateSealed);
        }
        if self.envelopes.len() + self.reveals.len() >= MAX_PENDING_SEALED {
            return Err(EncryptedError::PoolFull);
        }
        self.reveals.insert(sealed_txid, reveal);
        Ok(sealed_txid)
    }

    pub fn envelope(&self, txid: &[u8; 32]) -> Option<&SealedTx> {
        self.envelopes.get(txid)
    }

    pub fn reveal(&self, sealed_txid: &[u8; 32]) -> Option<&RevealTx> {
        self.reveals.get(sealed_txid)
    }

    pub fn remove_envelope(&mut self, txid: &[u8; 32]) {
        self.envelopes.remove(txid);
    }

    pub fn remove_reveal(&mut self, sealed_txid: &[u8; 32]) {
        self.reveals.remove(sealed_txid);
    }

    pub fn len(&self) -> usize {
        self.envelopes.len() + self.reveals.len()
    }

    pub fn is_empty(&self) -> bool {
        self.envelopes.is_empty() && self.reveals.is_empty()
    }

    /// Deterministic carrier selection for block assembly: committed
    /// ciphertext envelopes sorted by ciphertext-txid (no plaintext access).
    pub fn pending_carriers(&self, max_count: usize) -> Vec<SealedTx> {
        let mut ids: Vec<&[u8; 32]> = self.envelopes.keys().collect();
        ids.sort();
        ids.into_iter()
            .take(max_count)
            .filter_map(|id| self.envelopes.get(id).cloned())
            .collect()
    }

    /// Reveals whose carrier is old enough at `height` (`sealed_height +
    /// SEALED_REVEAL_DELAY <= height`), sorted by commitment bytes.
    pub fn ready_reveals(&self, height: u64, max_count: usize) -> Vec<RevealTx> {
        let mut ready: Vec<&RevealTx> = self
            .reveals
            .values()
            .filter(|reveal| {
                reveal
                    .sealed_height
                    .saturating_add(SEALED_REVEAL_DELAY)
                    <= height
            })
            .collect();
        ready.sort_by_key(|reveal| reveal.sealed_txid);
        ready.into_iter().take(max_count).cloned().collect()
    }

    /// Deterministic ordering helper for reporting: `(txid, pending)` list.
    pub fn has_reveal(&self, sealed_txid: &[u8; 32]) -> bool {
        self.reveals.contains_key(sealed_txid)
    }
}

/// Lifecycle view of one sealed transaction (derived from chain + pool).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedLifecycle {
    /// `pending_pool`, `reveal_queued`, `sealed_pending`, `revealed`,
    /// `sealed_invalid`.
    pub state: String,
    pub sealed_height: Option<u64>,
    pub reveal_height: Option<u64>,
    pub gas_used: Option<u64>,
}

/// Commitment of a carrier (ciphertext-txid) from its components.
pub fn carrier_txid(sealed: &SealedTx) -> [u8; 32] {
    txid_of_sealed(&sealed.ciphertext, &sealed.open.salt)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHAIN: u32 = 3;

    fn holder() -> TrustedKeyHolder {
        TrustedKeyHolder::from_seed(&[42u8; 32])
    }

    fn inner() -> Transaction {
        let mut tx = Transaction::transfer("alice", "bob", 10, 1, CHAIN);
        if let Transaction::Transfer(ref mut t) = tx {
            t.max_fee_per_gas = 100;
            t.max_priority_fee_per_gas = 5;
        }
        *tx.signature_mut() = vec![1, 2, 3];
        tx
    }

    #[test]
    fn sealed_carrier_is_stored_without_plaintext_and_deduped() {
        let h = holder();
        let mut pool = EncryptedMempool::new(CHAIN);
        let sealed = h.seal(&inner(), [7u8; 32]).unwrap();
        let txid = pool.insert_sealed(sealed.clone()).unwrap();
        assert_eq!(txid, carrier_txid(&sealed));
        assert_eq!(pool.insert_sealed(sealed.clone()), Err(EncryptedError::DuplicateSealed));
        // The pool only exposes envelopes before the reveal boundary.
        let carriers = pool.pending_carriers(10);
        assert_eq!(carriers.len(), 1);
        assert!(pool.ready_reveals(100, 10).is_empty());
        assert!(pool.reveal(&txid).is_none());
    }

    #[test]
    fn reveal_is_ready_only_at_height_plus_delay() {
        let h = holder();
        let sealed = h.seal(&inner(), [8u8; 32]).unwrap();
        let txid = carrier_txid(&sealed);
        let reveal = h.build_reveal(&sealed, 10).unwrap();
        let mut pool = EncryptedMempool::new(CHAIN);
        pool.insert_reveal(reveal).unwrap();
        assert!(pool.ready_reveals(11, 10).is_empty());
        assert_eq!(pool.ready_reveals(12, 10).len(), 1);
        assert!(pool.has_reveal(&txid));
        pool.remove_reveal(&txid);
        assert!(pool.ready_reveals(12, 10).is_empty());
    }

    #[test]
    fn pool_caps_and_fee_floor_are_fail_closed() {
        let h = holder();
        let sealed = h.seal(&inner(), [9u8; 32]).unwrap();
        let mut pool = EncryptedMempool::new(CHAIN);
        pool.set_fee_active(true);
        pool.set_base_fee(101);
        assert!(matches!(
            pool.insert_sealed(sealed.clone()),
            Err(EncryptedError::InvalidEnvelope(_))
        ));
        pool.set_base_fee(50);
        assert!(pool.insert_sealed(sealed).is_ok());
    }

    #[test]
    fn deterministic_nonce_and_key_derivation() {
        let h1 = TrustedKeyHolder::from_seed(&[1u8; 32]);
        let h2 = TrustedKeyHolder::from_seed(&[1u8; 32]);
        assert_eq!(h1.key(), h2.key());
        let a = h1.seal(&inner(), [3u8; 32]).unwrap();
        let b = h2.seal(&inner(), [3u8; 32]).unwrap();
        assert_eq!(a.ciphertext, b.ciphertext);
    }
}
