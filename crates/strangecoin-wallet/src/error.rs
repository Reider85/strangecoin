use thiserror::Error;

#[derive(Debug, Error)]
pub enum WalletError {
    #[error("mnemonic: {0}")]
    Mnemonic(String),
    #[error("derivation: {0}")]
    Derivation(String),
    #[error("keystore: {0}")]
    Keystore(String),
    #[error("secp256k1: {0}")]
    Secp256k1(#[from] secp256k1::Error),
    #[error("bip32: {0}")]
    Bip32(String),
    #[error("core: {0}")]
    Core(#[from] strangecoin_core::CoreError),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("ledger: {0}")]
    Ledger(String),
}

impl From<bip32::Error> for WalletError {
    fn from(error: bip32::Error) -> Self {
        Self::Bip32(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, WalletError>;
