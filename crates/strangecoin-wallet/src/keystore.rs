use crate::derivation::{derive_secret_key, derive_xpub, encode_address};
use crate::error::{Result, WalletError};
use crate::mnemonic::Mnemonic;
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use pbkdf2::password_hash::{rand_core::RngCore, PasswordHasher, SaltString};
use pbkdf2::Pbkdf2;
use secp256k1::PublicKey;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use strangecoin_core::Transaction;

const KEYSTORE_VERSION: &str = "2.0";

#[derive(Clone, Serialize, Deserialize)]
pub struct HdKeystoreFile {
    pub version: String,
    pub language: String,
    pub public_key: String,
    pub encrypted_seed: String,
    pub salt: String,
    pub nonce: String,
    pub derivation_path: String,
}

pub struct HdKeystore {
    file: HdKeystoreFile,
    seed: [u8; 64],
}

impl fmt::Debug for HdKeystore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HdKeystore")
            .field("version", &self.file.version)
            .field("derivation_path", &self.file.derivation_path)
            .finish_non_exhaustive()
    }
}

impl HdKeystore {
    pub fn new(
        mnemonic: &Mnemonic,
        passphrase: &str,
        password: &str,
        data_dir: &Path,
        path: &str,
    ) -> Result<Self> {
        let seed = mnemonic.to_seed(passphrase);
        let derivation_path = path.parse()?;
        let secret = derive_secret_key(&seed, &derivation_path)?;
        let dir = keystore_dir(data_dir)?;
        let (encrypted_seed, salt, nonce) = encrypt(&seed, password)?;
        let file = HdKeystoreFile {
            version: KEYSTORE_VERSION.to_string(),
            language: mnemonic.language().as_str().to_string(),
            public_key: STANDARD.encode(
                PublicKey::from_secret_key(&secp256k1::Secp256k1::new(), &secret).serialize(),
            ),
            encrypted_seed,
            salt,
            nonce,
            derivation_path: path.to_string(),
        };
        fs::write(
            dir.join(keystore_name(&file.public_key)),
            serde_json::to_string_pretty(&file)?,
        )?;
        Ok(Self { file, seed })
    }

    pub fn load(password: &str, keystore_path: &Path) -> Result<Self> {
        let file: HdKeystoreFile = serde_json::from_str(&fs::read_to_string(keystore_path)?)?;
        if file.version != KEYSTORE_VERSION {
            return Err(WalletError::Keystore(format!(
                "unsupported HD keystore version: {}",
                file.version
            )));
        }
        let seed = decrypt(&file.encrypted_seed, &file.salt, &file.nonce, password)?;
        Ok(Self { file, seed })
    }

    pub fn path_for(data_dir: &Path, public_key: &str) -> Result<PathBuf> {
        Ok(keystore_dir(data_dir)?.join(keystore_name(public_key)))
    }

    pub fn list(data_dir: &Path) -> Result<Vec<PathBuf>> {
        let mut paths = fs::read_dir(keystore_dir(data_dir)?)
            .map_err(WalletError::Io)?
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("hd_") && n.ends_with(".json"))
                    .unwrap_or(false)
            })
            .collect::<Vec<_>>();
        paths.sort();
        Ok(paths)
    }

    pub fn file(&self) -> &HdKeystoreFile {
        &self.file
    }

    pub fn derivation_path(&self) -> &str {
        &self.file.derivation_path
    }

    pub fn address(&self, chain_id: u32) -> Result<String> {
        let path = self.file.derivation_path.parse()?;
        encode_address(&derive_secret_key(&self.seed, &path)?, chain_id)
    }

    pub fn export_xpub(&self) -> Result<String> {
        derive_xpub(&self.seed, &self.file.derivation_path.parse()?)
    }

    pub fn derive_secret(&self, path: &str) -> Result<secp256k1::SecretKey> {
        derive_secret_key(&self.seed, &path.parse()?)
    }

    pub fn derive_public_key(&self, path: &str) -> Result<secp256k1::PublicKey> {
        Ok(secp256k1::PublicKey::from_secret_key(
            &secp256k1::Secp256k1::new(),
            &self.derive_secret(path)?,
        ))
    }

    pub fn derive_address(&self, path: &str, chain_id: u32) -> Result<String> {
        encode_address(&self.derive_secret(path)?, chain_id)
    }

    pub fn sign_transaction(&self, tx: &mut Transaction, password_path: &str) -> Result<()> {
        let secret = derive_secret_key(&self.seed, &password_path.parse()?)?;
        let unsigned = strangecoin_core::serialize::serialize_transaction(tx);
        let digest = blake3::hash(&unsigned);
        let secp = secp256k1::Secp256k1::new();
        let msg = secp256k1::Message::from_digest_slice(digest.as_bytes())?;
        let signature = secp.sign_ecdsa_recoverable(&msg, &secret);
        let (recovery_id, compact) = signature.serialize_compact();
        let mut out = compact.to_vec();
        out.push(recovery_id.to_i32() as u8);
        *tx.signature_mut() = out;
        Ok(())
    }

    pub fn change_password(&mut self, old: &str, new: &str, path: &Path) -> Result<()> {
        let seed = decrypt(
            &self.file.encrypted_seed,
            &self.file.salt,
            &self.file.nonce,
            old,
        )
        .map_err(|_| WalletError::Keystore("old password rejected".into()))?;
        let (encrypted_seed, salt, nonce) = encrypt(&seed, new)?;
        self.file.encrypted_seed = encrypted_seed;
        self.file.salt = salt;
        self.file.nonce = nonce;
        fs::write(path, serde_json::to_string_pretty(&self.file)?)?;
        self.seed = seed;
        Ok(())
    }
}

fn keystore_dir(data_dir: &Path) -> Result<PathBuf> {
    let dir = data_dir.join("keystore");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn keystore_name(public_key: &str) -> String {
    let sanitized = public_key.replace(['/', '+', '='], "_");
    format!("hd_{sanitized}.json")
}

fn encrypt(seed: &[u8; 64], password: &str) -> Result<(String, String, String)> {
    let mut rng = secp256k1::rand::rngs::OsRng;
    let salt = SaltString::generate(&mut rng);
    let derived = Pbkdf2
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| WalletError::Keystore(e.to_string()))?;
    let hash = derived
        .hash
        .ok_or_else(|| WalletError::Keystore("PBKDF2 produced no output".into()))?;
    let cipher = Aes256Gcm::new_from_slice(hash.as_bytes())
        .map_err(|e| WalletError::Keystore(e.to_string()))?;
    let mut nonce_bytes = [0u8; 12];
    rng.fill_bytes(&mut nonce_bytes);
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), seed.as_ref())
        .map_err(|e| WalletError::Keystore(e.to_string()))?;
    Ok((
        STANDARD.encode(ciphertext),
        salt.to_string(),
        STANDARD.encode(nonce_bytes),
    ))
}

fn decrypt(encrypted: &str, salt: &str, nonce: &str, password: &str) -> Result<[u8; 64]> {
    let salt =
        SaltString::from_b64(salt).map_err(|e| WalletError::Keystore(format!("bad salt: {e}")))?;
    let derived = Pbkdf2
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| WalletError::Keystore(e.to_string()))?;
    let hash = derived
        .hash
        .ok_or_else(|| WalletError::Keystore("PBKDF2 produced no output".into()))?;
    let cipher = Aes256Gcm::new_from_slice(hash.as_bytes())
        .map_err(|e| WalletError::Keystore(e.to_string()))?;
    let ciphertext = STANDARD
        .decode(encrypted)
        .map_err(|e| WalletError::Keystore(e.to_string()))?;
    let nonce_bytes = STANDARD
        .decode(nonce)
        .map_err(|e| WalletError::Keystore(e.to_string()))?;
    let plaintext = cipher
        .decrypt(Nonce::from_slice(&nonce_bytes), ciphertext.as_ref())
        .map_err(|_| WalletError::Keystore("invalid password or corrupted keystore".into()))?;
    plaintext
        .try_into()
        .map_err(|_| WalletError::Keystore("invalid seed length".into()))
}
