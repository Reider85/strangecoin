//! Golden vectors for the UserOperation codec (S5-core-P05, ADR-0041).
//!
//! Literal hex, never a runtime-computed expectation: a change to
//! `encode_user_op` requires `USER_OP_FORMAT_VERSION` bump + ADR + regeneration
//! of these vectors (precedent `serialize_golden.rs` / `witness.rs`).

use strangecoin_core::aa::{
    decode_user_op, encode_user_op, user_op_hash, UserGasLimits, UserOperation,
    USER_OP_FORMAT_VERSION,
};

fn fixture() -> UserOperation {
    UserOperation {
        sender: "a".to_string(),
        nonce: 1,
        init_code: Vec::new(),
        call_data: Vec::new(),
        gas_limits: UserGasLimits {
            validation: 1,
            execution: 2,
        },
        max_fee_per_gas: 3,
        max_priority_fee_per_gas: 1,
        paymaster_and_data: Vec::new(),
        signature: Vec::new(),
    }
}

const GOLDEN_V1: &str = concat!(
    "01",               // format version
    "0000000161",       // sender = "a"
    "0000000000000001", // nonce = 1
    "00000000",         // init_code length = 0
    "00000000",         // call_data length = 0
    "0000000000000001", // validation gas = 1
    "0000000000000002", // execution gas = 2
    "0000000000000003", // max_fee_per_gas = 3
    "0000000000000001", // max_priority_fee_per_gas = 1
    "00000000",         // paymasterAndData length = 0
    "00000000",         // signature length = 0
);

#[test]
fn user_op_v1_golden_is_stable() {
    assert_eq!(USER_OP_FORMAT_VERSION, 1);
    let bytes = encode_user_op(&fixture()).unwrap();
    assert_eq!(hex::encode(&bytes), GOLDEN_V1);
    let golden = hex::decode(GOLDEN_V1).unwrap();
    assert_eq!(decode_user_op(&golden).unwrap(), fixture());
    assert_eq!(decode_user_op(&bytes).unwrap(), fixture());
}

#[test]
fn user_op_hash_is_a_pure_commitment_over_canonical_bytes() {
    let bytes = encode_user_op(&fixture()).unwrap();
    assert_eq!(user_op_hash(&fixture()), *blake3::hash(&bytes).as_bytes());
    assert_eq!(user_op_hash(&fixture()), user_op_hash(&fixture()));
}

#[test]
fn user_op_decode_rejects_malformed_input() {
    let good = hex::decode(GOLDEN_V1).unwrap();
    let mut wrong_version = good.clone();
    wrong_version[0] = 2;
    assert!(decode_user_op(&wrong_version).is_err());
    assert!(decode_user_op(&good[..good.len() - 1]).is_err());
    let mut trailing = good;
    trailing.push(0);
    assert!(decode_user_op(&trailing).is_err());
    assert!(decode_user_op(&[0x01]).is_err());
}
