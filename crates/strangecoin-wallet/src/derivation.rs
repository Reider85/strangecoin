use crate::error::{Result, WalletError};
use bip32::{ChildNumber, Prefix, XPrv, XPub};
use secp256k1::{PublicKey, SecretKey};
use sha2::{Digest, Sha256};
use std::fmt;
use std::str::FromStr;

pub const COIN_TYPE: u32 = 1234;
pub const HARDENED_FLAG: u32 = 1 << 31;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DerivationPath {
    children: Vec<ChildNumber>,
}

impl fmt::Display for DerivationPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "m")?;
        for child in &self.children {
            write!(f, "/{child}")?;
        }
        Ok(())
    }
}

impl FromStr for DerivationPath {
    type Err = WalletError;

    fn from_str(value: &str) -> Result<Self> {
        let mut children = Vec::new();
        let body = value
            .strip_prefix("m/")
            .ok_or_else(|| WalletError::Derivation(format!("path must start with m/: {value}")))?;
        if body.is_empty() {
            return Ok(Self { children });
        }
        for part in body.split('/') {
            children.push(
                part.parse::<ChildNumber>()
                    .map_err(|e| WalletError::Derivation(format!("bad child {part}: {e}")))?,
            );
        }
        Ok(Self { children })
    }
}

impl DerivationPath {
    pub fn from_children(children: Vec<ChildNumber>) -> Self {
        Self { children }
    }

    pub fn children(&self) -> &[ChildNumber] {
        &self.children
    }

    pub fn push(&mut self, child: ChildNumber) {
        self.children.push(child);
    }

    pub fn bip44(account: u32, change: u32, index: u32) -> Result<Self> {
        Ok(Self {
            children: vec![
                ChildNumber::new(44, true)?,
                ChildNumber::new(COIN_TYPE, true)?,
                ChildNumber::new(account, true)?,
                ChildNumber::new(change, false)?,
                ChildNumber::new(index, false)?,
            ],
        })
    }

    pub fn agent_root(agent_id: &str) -> Result<Self> {
        Ok(Self {
            children: vec![
                ChildNumber::new(44, true)?,
                ChildNumber::new(COIN_TYPE, true)?,
                hardened_index(agent_id.as_bytes())?,
            ],
        })
    }

    pub fn agent_subkey(agent_id: &str, sub_id: u32) -> Result<Self> {
        let mut path = Self::agent_root(agent_id)?;
        path.push(ChildNumber::new(0, false)?);
        path.push(ChildNumber::new(sub_id, false)?);
        Ok(path)
    }

    pub fn agent_session(agent_id: &str, session_id: &str) -> Result<Self> {
        let mut path = Self::agent_root(agent_id)?;
        path.push(ChildNumber::new(1, false)?);
        let mut seed = agent_id.as_bytes().to_vec();
        seed.extend_from_slice(b"/session/");
        seed.extend_from_slice(session_id.as_bytes());
        let digest = Sha256::digest(&seed);
        let index = u32::from_be_bytes(
            digest[0..4]
                .try_into()
                .map_err(|_| WalletError::Derivation("failed to hash session id".into()))?,
        );
        path.push(ChildNumber::new(index & (HARDENED_FLAG - 1), false)?);
        Ok(path)
    }
}

fn hardened_index(input: &[u8]) -> Result<ChildNumber> {
    let digest = Sha256::digest(input);
    let index = u32::from_be_bytes(
        digest[0..4]
            .try_into()
            .map_err(|_| WalletError::Derivation("failed to hash identifier".into()))?,
    ) & (HARDENED_FLAG - 1);
    Ok(ChildNumber::new(index, true)?)
}

pub fn derive_secret_key(seed: &[u8; 64], path: &DerivationPath) -> Result<SecretKey> {
    let bip32_path = path
        .to_string()
        .parse::<bip32::DerivationPath>()
        .map_err(|e| WalletError::Derivation(e.to_string()))?;
    let xprv = XPrv::derive_from_path(seed, &bip32_path)
        .map_err(|e| WalletError::Derivation(e.to_string()))?;
    Ok(SecretKey::from_slice(&xprv.private_key().to_bytes())?)
}

pub fn derive_xpub(seed: &[u8; 64], path: &DerivationPath) -> Result<String> {
    let bip32_path = path
        .to_string()
        .parse::<bip32::DerivationPath>()
        .map_err(|e| WalletError::Derivation(e.to_string()))?;
    let xprv = XPrv::derive_from_path(seed, &bip32_path)
        .map_err(|e| WalletError::Derivation(e.to_string()))?;
    Ok(xprv.public_key().to_string(Prefix::XPUB))
}

pub fn derive_public_key_from_xpub(xpub: &str, suffix: &DerivationPath) -> Result<PublicKey> {
    let mut key =
        XPub::from_str(xpub).map_err(|e| WalletError::Derivation(format!("bad xpub: {e}")))?;
    for child in suffix.children() {
        if child.is_hardened() {
            return Err(WalletError::Derivation(
                "cannot derive hardened child from xpub".into(),
            ));
        }
        key = key
            .derive_child(*child)
            .map_err(|e| WalletError::Derivation(e.to_string()))?;
    }
    Ok(PublicKey::from_slice(&key.to_bytes())?)
}

pub fn encode_address(secret: &SecretKey, chain_id: u32) -> Result<String> {
    let public = PublicKey::from_secret_key(&secp256k1::Secp256k1::new(), secret);
    Ok(strangecoin_core::address::encode_address(
        &public, chain_id,
    )?)
}
