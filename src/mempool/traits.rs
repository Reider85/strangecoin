//! `MempoolTrait` adapters for the existing pools (ADR-0041 §4).
//!
//! The trait itself lives in the pure core; the node pools implement it with
//! their own context/error types. This gives one contract for all three pools
//! without changing any existing insertion semantics.

use strangecoin_core::mempool::MempoolTrait;
use strangecoin_core::types::SealedTx;

use strangecoin_core::mempool::encrypted::EncryptedError;

use super::encrypted::EncryptedMempool;
use super::{InsertOutcome, Mempool, TxId};
use crate::error::StrangecoinError;
use crate::{AccountState, Transaction};

impl MempoolTrait for Mempool {
    type Item = Transaction;
    type Id = TxId;
    type Outcome = InsertOutcome;
    type Error = StrangecoinError;
    type Context = AccountState;

    fn insert(
        &mut self,
        tx: Transaction,
        context: &AccountState,
    ) -> Result<InsertOutcome, StrangecoinError> {
        Mempool::insert(self, tx, context)
    }

    fn get_pending(&self, max_count: usize) -> Vec<Transaction> {
        Mempool::get_pending(self, max_count)
    }

    fn remove(&mut self, id: &TxId) -> bool {
        // The existing pool's `remove` is idempotent; report whether it was
        // present so the trait contract is honest.
        let present = Mempool::contains(self, id);
        Mempool::remove(self, id);
        present
    }

    fn len(&self) -> usize {
        Mempool::len(self)
    }

    fn contains(&self, id: &TxId) -> bool {
        Mempool::contains(self, id)
    }
}

impl MempoolTrait for EncryptedMempool {
    type Item = SealedTx;
    type Id = [u8; 32];
    type Outcome = [u8; 32];
    type Error = EncryptedError;
    type Context = ();

    fn insert(&mut self, sealed: SealedTx, _context: &()) -> Result<[u8; 32], EncryptedError> {
        EncryptedMempool::insert_sealed(self, sealed)
    }

    fn get_pending(&self, max_count: usize) -> Vec<SealedTx> {
        EncryptedMempool::pending_carriers(self, max_count)
    }

    fn remove(&mut self, id: &[u8; 32]) -> bool {
        let present = EncryptedMempool::envelope(self, id).is_some();
        EncryptedMempool::remove_envelope(self, id);
        present
    }

    fn len(&self) -> usize {
        EncryptedMempool::len(self)
    }

    fn contains(&self, id: &[u8; 32]) -> bool {
        EncryptedMempool::envelope(self, id).is_some()
    }
}
