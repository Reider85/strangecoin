//! S5-core-P04 / ADR-0040 / SCIP-0005: sealed-envelope reveal boundary.
//!
//! The mining path sees only the open fee bid; the plaintext is opened at
//! exactly inclusion + N confirmations and validated as a normal transaction
//! before changing state. Failures produce an honest `SealedInvalid` receipt.

use secp256k1::{ecdsa::RecoverableSignature, Message, Secp256k1, SecretKey};
use strangecoin_core::mempool::encrypted::{
    derive_key, open_sealed, seal_transaction, sealed_txid, serialize_sealed_envelope,
    validate_salt_uniqueness, EnvelopeError,
};
use strangecoin_core::serialize::{serialize_transaction, txid};
use strangecoin_core::state::{apply_block_with_sealed, State};
use strangecoin_core::types::{Block, Transaction};
use strangecoin_core::vm::{ExecutionContext, ExecutionResult, Opcode, VmError, VmExecutor};
use strangecoin_core::TxStatus;

const HOLDER_SEED: [u8; 32] = [9u8; 32];
const SALT: [u8; 32] = [7u8; 32];

struct NoVm;

impl VmExecutor for NoVm {
    type Error = VmError;

    fn execute(&self, _ctx: ExecutionContext) -> Result<ExecutionResult, Self::Error> {
        Err(VmError::HostFunctionError {
            name: "no_vm".to_string(),
            reason: "transfer-only reveal test".to_string(),
        })
    }

    fn gas_cost(&self, _opcode: Opcode) -> u64 {
        0
    }

    fn register_code(&mut self, _address: &str, _wasm: Vec<u8>) -> Result<(), VmError> {
        Ok(())
    }
}

fn keypair() -> (String, SecretKey) {
    let secp = Secp256k1::new();
    let mut sk_bytes = [7u8; 32];
    sk_bytes[0] = 42;
    let sk = SecretKey::from_slice(&sk_bytes).unwrap();
    let pk = secp256k1::PublicKey::from_secret_key(&secp, &sk);
    let addr = strangecoin_core::address::encode_address(&pk, 3).unwrap();
    (addr, sk)
}

fn sign(tx: &mut Transaction, sk: &SecretKey) {
    let secp = Secp256k1::new();
    let digest = blake3::hash(&serialize_transaction(tx));
    let msg = Message::from_digest_slice(digest.as_bytes()).unwrap();
    let sig: RecoverableSignature = secp.sign_ecdsa_recoverable(&msg, sk);
    let (rec_id, bytes) = sig.serialize_compact();
    let mut out = bytes.to_vec();
    out.push(rec_id.to_i32() as u8);
    *tx.signature_mut() = out;
}

fn transfer(addr: &str, sk: &SecretKey, nonce: u64) -> Transaction {
    let mut tx = Transaction::transfer(addr, "bob", 100, nonce, 3);
    sign(&mut tx, sk);
    tx
}

fn block(index: u64, transactions: Vec<Transaction>) -> Block {
    let mut txs = vec![Transaction::coinbase("coinbase", "miner", 0, 3)];
    txs.extend(transactions);
    Block {
        scip_signals: 0,
        base_fee_per_gas: 0,
        index,
        timestamp: 1000 + index * 600,
        transactions: txs,
        previous_hash: format!("prev_{}", index.saturating_sub(1)),
        hash: format!("hash_{index}"),
        nonce: 0,
        target: "ff".to_string(),
        consensus_version: 4,
        state_root: [0u8; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
    }
}

fn reveal_with(
    key: [u8; 32],
) -> impl Fn(&strangecoin_core::mempool::encrypted::SealedTx) -> Option<Transaction> {
    move |sealed| open_sealed(sealed, &key).ok()
}

#[test]
fn reveal_happens_exactly_at_inclusion_plus_n() {
    let (addr, sk) = keypair();
    let key = derive_key(&HOLDER_SEED);
    let plain = transfer(&addr, &sk, 1);
    let sealed = seal_transaction(&plain, &key, SALT).unwrap();
    let expected_id = sealed_txid(&sealed.ciphertext, &sealed.salt);

    let source = block(1, vec![Transaction::Sealed(sealed)]);
    let middle = block(2, vec![]);
    let target = block(3, vec![]);
    let chain = vec![source, middle, target.clone()];

    let mut parent = State::new();
    parent.set_balance(&addr, 1000);
    parent.set_nonce(&addr, 0);

    let early = apply_block_with_sealed(
        &parent,
        &chain[1],
        &chain[..2],
        3,
        &mut NoVm,
        2,
        reveal_with(key),
        || NoVm,
    )
    .unwrap();
    assert_eq!(early.get_balance(&addr), 1000, "no reveal before H+N");
    assert!(!early.receipts.iter().any(|r| r.txid == expected_id));

    let revealed = apply_block_with_sealed(
        &parent,
        &target,
        &chain,
        3,
        &mut NoVm,
        2,
        reveal_with(key),
        || NoVm,
    )
    .unwrap();
    assert_eq!(revealed.get_balance(&addr), 900);
    assert_eq!(revealed.get_balance("bob"), 100);
    assert_eq!(revealed.get_nonce(&addr), 1);
    let receipt = revealed
        .receipts
        .iter()
        .find(|r| r.txid == expected_id)
        .expect("receipt keyed by sealed txid");
    assert_eq!(receipt.status, TxStatus::Success);
    assert_eq!(receipt.block_height, 3);
}

#[test]
fn invalid_decrypt_and_bad_signature_are_honest_sealed_invalid() {
    let (addr, sk) = keypair();
    let key = derive_key(&HOLDER_SEED);
    let plain = transfer(&addr, &sk, 1);
    let sealed = seal_transaction(&plain, &key, SALT).unwrap();
    let id = sealed_txid(&sealed.ciphertext, &sealed.salt);
    let source = block(1, vec![Transaction::Sealed(sealed.clone())]);
    let target = block(3, vec![]);
    let chain = vec![source, target.clone()];
    let mut parent = State::new();
    parent.set_balance(&addr, 1000);
    parent.set_nonce(&addr, 0);

    let wrong_key = apply_block_with_sealed(
        &parent,
        &target,
        &chain,
        3,
        &mut NoVm,
        2,
        reveal_with(derive_key(&[8u8; 32])),
        || NoVm,
    )
    .unwrap();
    assert_eq!(wrong_key.get_balance(&addr), 1000);
    assert_eq!(wrong_key.get_balance("bob"), 0);
    assert_eq!(
        wrong_key
            .receipts
            .iter()
            .find(|r| r.txid == id)
            .unwrap()
            .status,
        TxStatus::SealedInvalid
    );

    let mut unsigned = transfer(&addr, &sk, 1);
    *unsigned.signature_mut() = vec![0u8; 65];
    let bad = seal_transaction(&unsigned, &key, [3u8; 32]).unwrap();
    let bad_id = sealed_txid(&bad.ciphertext, &bad.salt);
    let source = block(1, vec![Transaction::Sealed(bad)]);
    let chain = vec![source, target.clone()];
    let state = apply_block_with_sealed(
        &parent,
        &target,
        &chain,
        3,
        &mut NoVm,
        2,
        reveal_with(key),
        || NoVm,
    )
    .unwrap();
    assert_eq!(
        state
            .receipts
            .iter()
            .find(|r| r.txid == bad_id)
            .unwrap()
            .status,
        TxStatus::SealedInvalid
    );
    assert_eq!(state.get_balance(&addr), 1000);
}

#[test]
fn nonce_mismatch_is_rejected_after_decrypt() {
    let (addr, sk) = keypair();
    let key = derive_key(&HOLDER_SEED);
    let plain = transfer(&addr, &sk, 9);
    let sealed = seal_transaction(&plain, &key, SALT).unwrap();
    let id = sealed_txid(&sealed.ciphertext, &sealed.salt);
    let source = block(1, vec![Transaction::Sealed(sealed)]);
    let target = block(3, vec![]);
    let chain = vec![source, target.clone()];
    let mut parent = State::new();
    parent.set_balance(&addr, 1000);
    parent.set_nonce(&addr, 0);
    let state = apply_block_with_sealed(
        &parent,
        &target,
        &chain,
        3,
        &mut NoVm,
        2,
        reveal_with(key),
        || NoVm,
    )
    .unwrap();
    assert_eq!(state.get_balance(&addr), 1000);
    assert_eq!(
        state.receipts.iter().find(|r| r.txid == id).unwrap().status,
        TxStatus::SealedInvalid
    );
}

#[test]
fn replay_is_byte_identical() {
    let (addr, sk) = keypair();
    let key = derive_key(&HOLDER_SEED);
    let sealed = seal_transaction(&transfer(&addr, &sk, 1), &key, SALT).unwrap();
    let source = block(1, vec![Transaction::Sealed(sealed)]);
    let target = block(3, vec![]);
    let chain = vec![source, target.clone()];
    let mut parent = State::new();
    parent.set_balance(&addr, 1000);
    parent.set_nonce(&addr, 0);
    let first = apply_block_with_sealed(
        &parent,
        &target,
        &chain,
        3,
        &mut NoVm,
        2,
        reveal_with(key),
        || NoVm,
    )
    .unwrap();
    let second = apply_block_with_sealed(
        &parent,
        &target,
        &chain,
        3,
        &mut NoVm,
        2,
        reveal_with(key),
        || NoVm,
    )
    .unwrap();
    assert_eq!(first.balances, second.balances);
    assert_eq!(first.receipts, second.receipts);
}

#[test]
fn salt_reuse_with_a_different_ciphertext_is_rejected() {
    let (addr, sk) = keypair();
    let key = derive_key(&HOLDER_SEED);
    let first = seal_transaction(&transfer(&addr, &sk, 1), &key, SALT).unwrap();
    let second = seal_transaction(&transfer(&addr, &sk, 2), &key, SALT).unwrap();
    assert!(matches!(
        validate_salt_uniqueness(Some(&first), &second),
        Err(EnvelopeError::SaltReuse)
    ));
    assert!(validate_salt_uniqueness(Some(&first), &first).is_ok());
}

#[test]
fn sealed_commitment_is_over_ciphertext_and_salt() {
    let (addr, sk) = keypair();
    let key = derive_key(&HOLDER_SEED);
    let tx = transfer(&addr, &sk, 1);
    let sealed = seal_transaction(&tx, &key, SALT).unwrap();
    let mut preimage = sealed.ciphertext.clone();
    preimage.extend_from_slice(&sealed.salt);
    assert_eq!(
        sealed_txid(&sealed.ciphertext, &sealed.salt),
        *blake3::hash(&preimage).as_bytes()
    );
    assert_eq!(
        txid(&Transaction::Sealed(sealed.clone())),
        sealed.sealed_txid()
    );
    // Canonical envelope round-trip for the golden vector below.
    let bytes = serialize_sealed_envelope(&sealed);
    assert_eq!(
        strangecoin_core::mempool::encrypted::deserialize_sealed_envelope(&bytes).unwrap(),
        sealed
    );
    assert_eq!(
        hex::encode(sealed.sealed_txid()),
        "9b4d977f1c91b11f84ffcaa68f05cbe556da135461fd957e9967dc724679da93"
    );
    assert_eq!(
        hex::encode(&bytes),
        "010000000300000000000000000000000000000000000000c66ebde857dcc01521bc95e4a8427716de588cf09fcda09b8c6eeaaa5f1fc76fd607070707070707070707070707070707070707070707070707070707070707075337e51e58a102727b4b14176cb12fa34111224405258f9b97347ca057627e7f52fdbed168fe0083f7350b5a21901d956802782d9ecbc0849c25aa2b804ef76d0e5fa193cd612d9b037fc7fa11e895ea790bb6c44a46b2dd734bf186b4a4b4a0868c2d13426c0397742abff2586d8b8b2e2f6fb1b3cd31399de406f8b3d2cabb42e18776ecb1501ee522e5501a9359c7c6654ac01dc978be577b85049b303eb7473b47e56745a7f8da82a29ed197cbbce6dbce3e86377a25d87a53b2cc5d277d1c27faafe841"
    );
}
