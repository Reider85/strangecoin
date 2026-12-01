//! HD wallet layer for Strangecoin (S4-core-P02).
//!
//! BIP-39 mnemonics (English via `bip39`, Russian via the vendored Trezor
//! `russian.txt` wordlist), BIP-44 derivation with SLIP-44 placeholder coin
//! type `1234'`, AES-GCM/PBKDF2 keystore integration and feature-gated Ledger
//! signing. Full extraction of the legacy `src/wallet.rs` is deferred to
//! S4-res-P04; this crate intentionally contains only the HD layer.

pub mod derivation;
pub mod error;
pub mod keystore;
#[cfg(feature = "ledger")]
pub mod ledger;
pub mod mnemonic;
pub mod signer;

pub use derivation::{
    derive_public_key_from_xpub, derive_secret_key, derive_xpub, encode_address, DerivationPath,
    COIN_TYPE,
};
pub use error::{Result, WalletError};
pub use keystore::{HdKeystore, HdKeystoreFile};
pub use mnemonic::{Language, Mnemonic};
pub use signer::Signer;

#[cfg(feature = "ledger")]
pub use ledger::{HidTransport, LedgerSigner};
