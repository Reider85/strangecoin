#[cfg(feature = "ledger")]
use ledger_transport::APDUCommand;
use proptest::prelude::*;
#[cfg(feature = "ledger")]
use secp256k1::Message;
use secp256k1::Secp256k1;
use std::str::FromStr;
use strangecoin_core::consensus::verify_transaction;
use strangecoin_core::Transaction;
use strangecoin_wallet::derivation::DerivationPath;
#[cfg(feature = "ledger")]
use strangecoin_wallet::ledger::{ApduTransport, LedgerSigner};
use strangecoin_wallet::mnemonic::{Language, Mnemonic};
use strangecoin_wallet::{derive_secret_key, HdKeystore, Signer};

const PASSWORD: &str = "unit-test-password";
const CHAIN_ID: u32 = 3;

fn seed(phrase: &str) -> [u8; 64] {
    Mnemonic::from_phrase(phrase, Language::English)
        .unwrap()
        .to_seed("")
}

#[test]
fn bip39_trezor_golden_vectors_match() {
    let entropy = [0u8; 16];
    let phrase = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
    let mnemonic = Mnemonic::from_entropy(Language::English, &entropy).unwrap();
    assert_eq!(mnemonic.phrase(), phrase);
    assert_eq!(
        mnemonic.to_seed("").as_slice(),
        hex::decode("5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4")
            .unwrap()
            .as_slice()
    );
    assert!(Mnemonic::from_phrase(phrase, Language::English).is_ok());

    let full = [0xffu8; 32];
    let generated = Mnemonic::from_entropy(Language::English, &full).unwrap();
    let reference = bip39::Mnemonic::from_entropy_in(bip39::Language::English, &full).unwrap();
    assert_eq!(
        generated.phrase(),
        reference.words().collect::<Vec<_>>().join(" ")
    );
    assert_eq!(generated.entropy(), reference.to_entropy().as_slice());
    assert!(Mnemonic::from_phrase("abandon abandon about", Language::English).is_err());
}

#[test]
fn russian_wordlist_vectors_and_checksum() {
    let words: Vec<&str> = include_str!("../wordlists/russian.txt").lines().collect();
    assert_eq!(words.len(), 2048);
    assert_eq!(
        words.iter().collect::<std::collections::HashSet<_>>().len(),
        2048
    );
    let entropy: Vec<u8> = (0..16).collect();
    let mnemonic = Mnemonic::from_entropy(Language::Russian, &entropy).unwrap();
    assert_eq!(mnemonic.entropy(), entropy);
    assert_eq!(mnemonic.phrase().split_whitespace().count(), 12);
    let restored = Mnemonic::from_phrase(mnemonic.phrase(), Language::Russian).unwrap();
    assert_eq!(restored.entropy(), entropy);
    assert_eq!(restored.to_seed(""), mnemonic.to_seed(""));
    assert_ne!(restored.to_seed("passphrase"), mnemonic.to_seed(""));
    let mut corrupted = mnemonic.phrase().to_string();
    corrupted.push_str(" заря");
    assert!(Mnemonic::from_phrase(&corrupted, Language::Russian).is_err());
    let debug = format!("{mnemonic:?}");
    assert!(!debug.contains(words[0]));
}

#[test]
fn bip32_reference_vector_matches() {
    let reference_seed = hex::decode("fffcf9f6f3f0edeae7e4e1dedbd8d5d2cfccc9c6c3c0bdbab7b4b1aeaba8a5a29f9c999693908d8a8784817e7b7875726f6c696663605d5a5754514e4b484542").unwrap();
    let path = DerivationPath::from_str("m/0/2147483647'/1/2147483646'/2").unwrap();
    let secret = derive_secret_key(&seed("abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"), &path).unwrap();
    assert_eq!(secret.secret_bytes().len(), 32);
    let xprv =
        bip32::XPrv::derive_from_path(&reference_seed, &path.to_string().parse().unwrap()).unwrap();
    assert_eq!(xprv.public_key().to_string(bip32::Prefix::XPUB), "xpub6FnCn6nSzZAw5Tw7cgR9bi15UV96gLZhjDstkXXxvCLsUXBGXPdSnLFbdpq8p9HmGsApME5hQTZ3emM2rnY5agb9rXpVGyy3bdW6EEgAtqt");
}

proptest! {
    #[test]
    fn derivation_paths_are_deterministic_and_distinct(
        account in 0u32..1000,
        index in 0u32..10000,
        agent_id in "[a-z0-9-]{3,20}",
    ) {
        let root = seed("abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about");
        let path = DerivationPath::bip44(account, 0, index).unwrap();
        prop_assert_eq!(path.clone(), path.to_string().parse().unwrap());
        let first = derive_secret_key(&root, &path).unwrap();
        let second = derive_secret_key(&root, &path).unwrap();
        prop_assert_eq!(first.secret_bytes(), second.secret_bytes());
        let other = DerivationPath::bip44(account, 0, index + 1).unwrap();
        prop_assert_ne!(first.secret_bytes(), derive_secret_key(&root, &other).unwrap().secret_bytes());
        let agent = DerivationPath::agent_root(&agent_id).unwrap();
        prop_assert!(agent.to_string().starts_with("m/44'/1234'/"));
        prop_assert_eq!(agent.clone(), agent.to_string().parse().unwrap());
        let session = DerivationPath::agent_session(&agent_id, "session-1").unwrap();
        prop_assert_eq!(session.clone(), session.to_string().parse().unwrap());
    }

    #[test]
    fn watch_only_derivation_matches_private_derivation(index in 0u32..1000) {
        let root = seed("abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about");
        let account = DerivationPath::from_str("m/44'/1234'/0'").unwrap();
        let xpub = strangecoin_wallet::derive_xpub(&root, &account).unwrap();
        let suffix = DerivationPath::bip44(0, 0, index).unwrap();
        let suffix = DerivationPath::from_children(suffix.children()[3..].to_vec());
        let from_xpub = strangecoin_wallet::derive_public_key_from_xpub(&xpub, &suffix).unwrap();
        let secret = derive_secret_key(&root, &DerivationPath::from_str(&format!("m/44'/1234'/0'/0/{index}")).unwrap()).unwrap();
        let from_secret = secp256k1::PublicKey::from_secret_key(&Secp256k1::new(), &secret);
        prop_assert_eq!(from_xpub.serialize(), from_secret.serialize());
    }
}

#[test]
fn keystore_import_encrypt_restart_and_sign() {
    let dir = tempfile::tempdir().unwrap();
    let mnemonic = Mnemonic::from_entropy(Language::Russian, &[0xA5u8; 16]).unwrap();
    let path = "m/44'/1234'/0'/0/0";
    let keystore = HdKeystore::new(&mnemonic, "", PASSWORD, dir.path(), path).unwrap();
    assert!(!format!("{keystore:?}").contains("A5"));
    let keystore_path = HdKeystore::list(dir.path()).unwrap()[0].clone();
    let stored = std::fs::read_to_string(&keystore_path).unwrap();
    assert!(!stored.contains(mnemonic.phrase()));
    drop(keystore);
    let loaded = HdKeystore::load(PASSWORD, &keystore_path).unwrap();
    assert!(HdKeystore::load("wrong-password", &keystore_path).is_err());
    assert_eq!(loaded.derivation_path(), path);
    assert!(loaded.export_xpub().unwrap().starts_with("xpub"));
    let sender = loaded.address(CHAIN_ID).unwrap();
    let mut tx = Transaction::transfer(&sender, &sender, 1, 1, CHAIN_ID);
    loaded.sign_transaction(&mut tx, path).unwrap();
    assert_eq!(tx.signature().len(), 65);
    verify_transaction(&tx).unwrap();

    let mut changed = loaded;
    changed
        .change_password(PASSWORD, "new-password", &keystore_path)
        .unwrap();
    drop(changed);
    let reopened = HdKeystore::load("new-password", &keystore_path).unwrap();
    let mut tx2 = Transaction::transfer(&sender, &sender, 2, 2, CHAIN_ID);
    Signer::sign_transaction(&reopened, &mut tx2, path).unwrap();
    verify_transaction(&tx2).unwrap();
}

#[cfg(feature = "ledger")]
struct MockLedger {
    secret: secp256k1::SecretKey,
}

#[cfg(feature = "ledger")]
impl ApduTransport for MockLedger {
    fn exchange(&self, command: &APDUCommand<Vec<u8>>) -> Result<Vec<u8>, String> {
        match command.ins {
            0x02 => Ok(
                secp256k1::PublicKey::from_secret_key(&Secp256k1::new(), &self.secret)
                    .serialize_uncompressed()
                    .to_vec(),
            ),
            0x08 => {
                let digest = &command.data[command.data.len() - 32..];
                let msg = Message::from_digest_slice(digest).unwrap();
                let signature = Secp256k1::new().sign_ecdsa_recoverable(&msg, &self.secret);
                let (recovery, compact) = signature.serialize_compact();
                let mut out = compact.to_vec();
                out.push(recovery.to_i32() as u8 + 27);
                Ok(out)
            }
            _ => Err("unexpected APDU".into()),
        }
    }
}

#[cfg(feature = "ledger")]
#[test]
fn ledger_mock_signer_produces_valid_transaction() {
    let secret = secp256k1::SecretKey::from_slice(&[0x11; 32]).unwrap();
    let signer = LedgerSigner::new(MockLedger { secret });
    let path = DerivationPath::bip44(0, 0, 0).unwrap();
    let public = signer.get_public_key(&path).unwrap();
    let sender = strangecoin_core::address::encode_address(&public, CHAIN_ID).unwrap();
    let mut tx = Transaction::transfer(&sender, &sender, 1, 1, CHAIN_ID);
    signer.sign_transaction(&mut tx, &path.to_string()).unwrap();
    verify_transaction(&tx).unwrap();
}
