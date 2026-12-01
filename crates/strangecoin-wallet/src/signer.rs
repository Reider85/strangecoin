use crate::error::Result;
use crate::keystore::HdKeystore;
use strangecoin_core::Transaction;

pub trait Signer {
    fn sign_transaction(&self, tx: &mut Transaction, path: &str) -> Result<()>;
}

impl Signer for HdKeystore {
    fn sign_transaction(&self, tx: &mut Transaction, path: &str) -> Result<()> {
        HdKeystore::sign_transaction(self, tx, path)
    }
}
