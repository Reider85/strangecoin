//! BF-S3-P02: canonical binary `Account` codec — golden vectors, round-trip
//! property tests and fail-closed decode negatives (ADR-0024 Amendment A).

use proptest::prelude::*;
use strangecoin_core::serialize::{ACCOUNT_CONTRACT_LEN, ACCOUNT_EOA_LEN};
use strangecoin_core::types::{Account, ContractAccount};
use strangecoin_core::{decode_account, encode_account, ACCOUNT_FORMAT_VERSION};

#[test]
fn eoa_golden_vector() {
    let account = Account::eoa(42, 7);
    let encoded = encode_account(&account);
    assert_eq!(
        hex::encode(&encoded),
        "0200000000000000002a0000000000000007"
    );
    assert_eq!(encoded.len(), ACCOUNT_EOA_LEN);
    assert_eq!(decode_account(&encoded), Ok(account));
}

#[test]
fn contract_golden_vector() {
    let account = Account::Contract(ContractAccount {
        code_hash: [0xaa; 32],
        storage_root: [0xbb; 32],
        nonce: 1,
        balance: 1000,
    });
    let expected = format!(
        "0201{}{}{}{}",
        hex::encode(1000u64.to_be_bytes()),
        hex::encode(1u64.to_be_bytes()),
        "aa".repeat(32),
        "bb".repeat(32)
    );
    let encoded = encode_account(&account);
    assert_eq!(hex::encode(&encoded), expected);
    assert_eq!(encoded.len(), ACCOUNT_CONTRACT_LEN);
    assert_eq!(decode_account(&encoded), Ok(account));
}

proptest! {
    #[test]
    fn account_roundtrip_eoa(balance in any::<u64>(), nonce in any::<u64>()) {
        let account = Account::eoa(balance, nonce);
        prop_assert_eq!(decode_account(&encode_account(&account)), Ok(account));
    }

    #[test]
    fn account_roundtrip_contract(
        balance in any::<u64>(),
        nonce in any::<u64>(),
        code_hash in prop::collection::vec(any::<u8>(), 32),
        storage_root in prop::collection::vec(any::<u8>(), 32),
    ) {
        let account = Account::Contract(ContractAccount {
            code_hash: code_hash.try_into().unwrap(),
            storage_root: storage_root.try_into().unwrap(),
            nonce,
            balance,
        });
        prop_assert_eq!(decode_account(&encode_account(&account)), Ok(account));
    }

    #[test]
    fn account_encoding_is_deterministic(balance in any::<u64>(), nonce in any::<u64>()) {
        let account = Account::eoa(balance, nonce);
        prop_assert_eq!(encode_account(&account), encode_account(&account));
    }
}

#[test]
fn strict_binary_decoder_rejects_legacy_json_and_bad_versions() {
    assert!(decode_account(br#"{"balance":42,"nonce":7}"#).is_err());
    assert_eq!(ACCOUNT_FORMAT_VERSION, 2);

    let mut bytes = encode_account(&Account::eoa(42, 7));
    bytes[0] = 1;
    assert!(decode_account(&bytes).is_err());
    bytes[0] = ACCOUNT_FORMAT_VERSION;
    bytes[1] = 9;
    assert!(decode_account(&bytes).is_err());
}

#[test]
fn truncated_and_extended_encodings_are_rejected() {
    for account in [
        Account::eoa(u64::MAX, 7),
        Account::Contract(ContractAccount {
            code_hash: [1; 32],
            storage_root: [2; 32],
            nonce: 7,
            balance: 42,
        }),
    ] {
        let encoded = encode_account(&account);
        for end in 0..encoded.len() {
            assert!(
                decode_account(&encoded[..end]).is_err(),
                "prefix of length {end} must fail"
            );
        }
        let mut extended = encoded.clone();
        extended.push(0);
        assert!(decode_account(&extended).is_err());
    }
}
