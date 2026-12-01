use std::path::Path;

use strangecoin_core::Transaction;
use strangecoin_wallet::{HdKeystore, Mnemonic, Signer as WalletSigner, WalletError};

use crate::error::Result;

pub struct InMemorySigner {
    secret: secp256k1::SecretKey,
    address: String,
}

impl InMemorySigner {
    pub fn new(secret: secp256k1::SecretKey, chain_id: u32) -> Result<Self> {
        let secp = secp256k1::Secp256k1::new();
        let public = secp256k1::PublicKey::from_secret_key(&secp, &secret);
        let address = strangecoin_core::address::encode_address(&public, chain_id)?;
        Ok(Self { secret, address })
    }

    pub fn from_bytes(bytes: [u8; 32], chain_id: u32) -> Result<Self> {
        let secret = secp256k1::SecretKey::from_slice(&bytes).map_err(WalletError::Secp256k1)?;
        Self::new(secret, chain_id)
    }

    pub fn address(&self) -> &str {
        &self.address
    }
}

impl WalletSigner for InMemorySigner {
    fn sign_transaction(
        &self,
        tx: &mut Transaction,
        _path: &str,
    ) -> std::result::Result<(), WalletError> {
        let unsigned = strangecoin_core::serialize::serialize_transaction(tx);
        let digest = blake3::hash(&unsigned);
        let message = secp256k1::Message::from_digest_slice(digest.as_bytes())
            .map_err(WalletError::Secp256k1)?;
        let secp = secp256k1::Secp256k1::new();
        let signature = secp.sign_ecdsa_recoverable(&message, &self.secret);
        let (recovery, compact) = signature.serialize_compact();
        let mut encoded = compact.to_vec();
        encoded.push(recovery.to_i32() as u8);
        *tx.signature_mut() = encoded;
        Ok(())
    }
}

pub struct Wallet {
    keystore: HdKeystore,
    chain_id: u32,
    path: String,
}

impl Wallet {
    pub fn new(
        mnemonic: &Mnemonic,
        passphrase: &str,
        password: &str,
        data_dir: &Path,
        path: &str,
        chain_id: u32,
    ) -> Result<Self> {
        let keystore = HdKeystore::new(mnemonic, passphrase, password, data_dir, path)?;
        Ok(Self {
            keystore,
            chain_id,
            path: path.to_string(),
        })
    }

    pub fn load(password: &str, keystore_path: &Path, chain_id: u32) -> Result<Self> {
        let keystore = HdKeystore::load(password, keystore_path)?;
        let path = keystore.derivation_path().to_string();
        Ok(Self {
            keystore,
            chain_id,
            path,
        })
    }

    pub fn address(&self) -> Result<String> {
        Ok(self.keystore.address(self.chain_id)?)
    }

    pub fn derive_address(&self, path: &str) -> Result<String> {
        Ok(self.keystore.derive_address(path, self.chain_id)?)
    }

    pub fn derivation_path(&self) -> &str {
        &self.path
    }

    pub fn sign(&self, tx: &mut Transaction) -> Result<()> {
        Ok(self.keystore.sign_transaction(tx, &self.path)?)
    }

    pub fn signer(&self) -> &dyn WalletSigner {
        &self.keystore
    }
}

impl WalletSigner for Wallet {
    fn sign_transaction(
        &self,
        tx: &mut Transaction,
        _path: &str,
    ) -> std::result::Result<(), WalletError> {
        self.keystore.sign_transaction(tx, &self.path)
    }
}
