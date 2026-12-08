//! Wallet layer for Strangecoin (S4-core-P02 HD, S4-res-P04 full extraction).
//!
//! BIP-39 mnemonics (English via `bip39`, Russian via the vendored Trezor
//! `russian.txt` wordlist), BIP-44 derivation with SLIP-44 placeholder coin
//! type `1234'`, AES-GCM/PBKDF2 keystore integration and feature-gated Ledger
//! signing. S4-res-P04 moved the legacy EOA keystore out of `src/wallet.rs`
//! into [`legacy`] and the Ed25519 node identity into [`node_identity`]
//! (feature-gated), so the monolith no longer carries wallet implementation.

pub mod derivation;
pub mod error;
pub mod keystore;
#[cfg(feature = "ledger")]
pub mod ledger;
pub mod legacy;
pub mod mnemonic;
#[cfg(feature = "node-identity")]
pub mod node_identity;
pub mod signer;

pub use derivation::{
    derive_public_key_from_xpub, derive_secret_key, derive_xpub, encode_address, DerivationPath,
    COIN_TYPE,
};
pub use error::{Result, WalletError};
pub use keystore::{HdKeystore, HdKeystoreFile};
pub use legacy::{Keystore, Wallet};
pub use mnemonic::{Language, Mnemonic};
#[cfg(feature = "node-identity")]
pub use node_identity::{load_or_create_node_keypair, node_key_path, NodeKeypair};
pub use signer::Signer;

#[cfg(feature = "ledger")]
pub use ledger::{HidTransport, LedgerSigner};
