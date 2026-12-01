use crate::error::{Result, WalletError};
use pbkdf2::pbkdf2_hmac;
use sha2::{Digest, Sha512};
use std::collections::HashMap;
use std::fmt;
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;

const RU_WORDS: &str = include_str!("../wordlists/russian.txt");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Language {
    English,
    Russian,
}

impl Language {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Russian => "ru",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "en" | "english" | "English" => Ok(Self::English),
            "ru" | "russian" | "Russian" => Ok(Self::Russian),
            other => Err(WalletError::Mnemonic(format!(
                "unsupported language: {other}"
            ))),
        }
    }

    fn words(self) -> Vec<String> {
        match self {
            Self::English => bip39::Language::English
                .word_list()
                .iter()
                .map(|w| w.nfkd().collect::<String>())
                .collect(),
            Self::Russian => RU_WORDS
                .lines()
                .map(|w| w.nfkd().collect::<String>())
                .collect(),
        }
    }
}

fn index_map(language: Language) -> &'static HashMap<String, usize> {
    static EN: OnceLock<HashMap<String, usize>> = OnceLock::new();
    static RU: OnceLock<HashMap<String, usize>> = OnceLock::new();
    let cell = match language {
        Language::English => &EN,
        Language::Russian => &RU,
    };
    cell.get_or_init(|| {
        language
            .words()
            .into_iter()
            .enumerate()
            .map(|(i, w)| (w, i))
            .collect()
    })
}

pub struct Mnemonic {
    phrase: String,
    language: Language,
    entropy: Vec<u8>,
}

impl fmt::Debug for Mnemonic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mnemonic")
            .field("language", &self.language)
            .field("words", &(self.entropy.len() * 8 / 32 * 3))
            .finish_non_exhaustive()
    }
}

impl Mnemonic {
    pub fn generate(language: Language, word_count: usize) -> Result<Self> {
        let entropy_len = match word_count {
            12 => 16,
            15 => 20,
            18 => 24,
            21 => 28,
            24 => 32,
            other => {
                return Err(WalletError::Mnemonic(format!(
                    "unsupported word count: {other}"
                )))
            }
        };
        let mut entropy = vec![0u8; entropy_len];
        secp256k1::rand::RngCore::fill_bytes(&mut secp256k1::rand::rngs::OsRng, &mut entropy);
        Self::from_entropy(language, &entropy)
    }

    pub fn from_entropy(language: Language, entropy: &[u8]) -> Result<Self> {
        let words = language.words();
        let phrase = encode(entropy, &words)?;
        let normalized: String = phrase.nfkd().collect();
        let parsed = match language {
            Language::English => {
                bip39::Mnemonic::from_entropy_in(bip39::Language::English, entropy)
                    .map_err(|e| WalletError::Mnemonic(e.to_string()))?
            }
            Language::Russian => {
                let decoded = decode(&normalized, language)?;
                if decoded != entropy {
                    return Err(WalletError::Mnemonic("roundtrip mismatch".into()));
                }
                return Ok(Self {
                    phrase: normalized,
                    language,
                    entropy: entropy.to_vec(),
                });
            }
        };
        if parsed.words().collect::<Vec<_>>().join(" ") != phrase {
            return Err(WalletError::Mnemonic("english encoding mismatch".into()));
        }
        Ok(Self {
            phrase: normalized,
            language,
            entropy: entropy.to_vec(),
        })
    }

    pub fn from_phrase(phrase: &str, language: Language) -> Result<Self> {
        let normalized: String = phrase.nfkd().collect();
        let entropy = match language {
            Language::English => {
                bip39::Mnemonic::parse_in(bip39::Language::English, normalized.clone())
                    .map_err(|e| WalletError::Mnemonic(e.to_string()))?
                    .to_entropy()
            }
            Language::Russian => decode(&normalized, language)?,
        };
        Ok(Self {
            phrase: normalized,
            language,
            entropy,
        })
    }

    pub fn phrase(&self) -> &str {
        &self.phrase
    }

    pub fn language(&self) -> Language {
        self.language
    }

    pub fn entropy(&self) -> &[u8] {
        &self.entropy
    }

    pub fn to_seed(&self, passphrase: &str) -> [u8; 64] {
        match self.language {
            Language::English => {
                bip39::Mnemonic::parse_in(bip39::Language::English, self.phrase.clone())
                    .expect("already validated")
                    .to_seed(passphrase)
            }
            Language::Russian => {
                let normalized: String = format!("mnemonic{passphrase}").nfkd().collect();
                let mut seed = [0u8; 64];
                pbkdf2_hmac::<Sha512>(
                    self.phrase.as_bytes(),
                    normalized.as_bytes(),
                    2048,
                    &mut seed,
                );
                seed
            }
        }
    }
}

fn encode(entropy: &[u8], words: &[String]) -> Result<String> {
    let bits_len = entropy.len() * 8;
    let checksum_len = bits_len / 32;
    if !(16..=32).contains(&entropy.len())
        || !entropy.len().is_multiple_of(4)
        || words.len() != 2048
    {
        return Err(WalletError::Mnemonic("invalid entropy or wordlist".into()));
    }
    let digest = sha2::Sha256::digest(entropy);
    let mut bits = Vec::with_capacity(bits_len + checksum_len);
    for byte in entropy {
        for i in (0..8).rev() {
            bits.push((byte >> i) & 1);
        }
    }
    for i in (8 - checksum_len..8).rev() {
        bits.push((digest[0] >> i) & 1);
    }
    let result = bits
        .chunks(11)
        .map(|chunk| {
            let index = chunk.iter().fold(0usize, |acc, b| (acc << 1) | *b as usize);
            words[index].clone()
        })
        .collect::<Vec<_>>()
        .join(" ");
    Ok(result)
}

fn decode(phrase: &str, language: Language) -> Result<Vec<u8>> {
    let parts = phrase.split_whitespace().collect::<Vec<_>>();
    if !matches!(parts.len(), 12 | 15 | 18 | 21 | 24) {
        return Err(WalletError::Mnemonic(format!(
            "invalid word count: {}",
            parts.len()
        )));
    }
    let map = index_map(language);
    let mut bits = Vec::with_capacity(parts.len() * 11);
    for part in &parts {
        let index = map
            .get(*part)
            .ok_or_else(|| WalletError::Mnemonic(format!("word not in {language:?} list")))?;
        for i in (0..11).rev() {
            bits.push(((index >> i) & 1) as u8);
        }
    }
    let entropy_len = parts.len() * 4 / 3;
    let checksum_len = entropy_len / 4;
    let digest = {
        let mut entropy = vec![0u8; entropy_len];
        for (i, byte) in entropy.iter_mut().enumerate() {
            for j in 0..8 {
                *byte |= bits[i * 8 + j] << (7 - j);
            }
        }
        let digest = sha2::Sha256::digest(&entropy);
        for i in 0..checksum_len {
            if bits[entropy_len * 8 + i] != ((digest[0] >> (7 - i)) & 1) {
                return Err(WalletError::Mnemonic("invalid checksum".into()));
            }
        }
        entropy
    };
    Ok(digest)
}
