//! S5-core-P04 e2e (ADR-0040 / SCIP-0005): devnet encrypted mempool.
//!
//! seal → include → reveal at inclusion + N → execute; replay by sealed
//! commitment is rejected, malformed ciphertext yields an honest
//! `SealedInvalid` receipt, and the mining path sees only the open fee bid.

mod common;

use common::*;
use secp256k1::{ecdsa::RecoverableSignature, Message, Secp256k1, SecretKey};
use strangecoin::devnet_core::{
    dev_account_address, dev_account_secret, prefund_devnet, DEVNET_ONLY_MNEMONIC,
};
use strangecoin::mempool::sealed::{install_holder, SealedHolder};
use strangecoin::test_support::craft_block_at;
use strangecoin::Transaction;
use strangecoin_api::backend::AgentBackend;
use strangecoin_core::mempool::encrypted::{
    derive_key, seal_transaction, sealed_txid, validate_salt_uniqueness, EnvelopeError,
};
use strangecoin_core::serialize::serialize_transaction;
use strangecoin_core::TxStatus;

const SCIP_SEALED: u32 = 5;
const CONFIRMATIONS: u64 = 2;

fn holder_key() -> [u8; 32] {
    derive_key(blake3::hash(DEVNET_ONLY_MNEMONIC.as_bytes()).as_bytes())
}

fn tip(facade: &strangecoin::BlockchainFacade) -> u64 {
    AgentBackend::tip_height(facade)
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

fn signed_transfer(nonce: u64) -> Transaction {
    let mut tx = Transaction::transfer(
        &dev_account_address(0).unwrap(),
        &dev_account_address(1).unwrap(),
        100,
        nonce,
        3,
    );
    if let Transaction::Transfer(ref mut transfer) = tx {
        transfer.max_fee_per_gas = 1_000_000;
        transfer.max_priority_fee_per_gas = 1;
    }
    sign(&mut tx, &dev_account_secret(0).unwrap());
    tx
}

fn setup() -> strangecoin::BlockchainFacade {
    let dir = TestDir::new("sealed-mempool");
    let facade = create_test_blockchain(dir.path());
    facade.set_devnet_enabled(true).unwrap();
    prefund_devnet(&facade).unwrap();
    // A sealed bid reserves `max_fee_per_gas × gas_limit`; the prefund amount
    // is only 1000, so fund the sender for the fee path explicitly.
    facade.credit_balance(&dev_account_address(0).unwrap(), 1_000_000_000_000);
    let activation = tip(&facade) + 1;
    facade
        .force_scip_activation(SCIP_SEALED, activation)
        .unwrap();
    install_holder(SealedHolder {
        key: holder_key(),
        confirmations: CONFIRMATIONS,
    })
    .unwrap();
    facade.set_sealed_mode(true, CONFIRMATIONS, Some(holder_key()));
    while tip(&facade) < activation {
        craft_block_at(&facade, vec![], tip(&facade) + 1);
    }
    facade
}

#[test]
fn sealed_envelope_is_revealed_only_after_n_confirmations() {
    let facade = setup();
    let key = holder_key();
    let sealed = seal_transaction(&signed_transfer(1), &key, [7u8; 32]).unwrap();
    let id = sealed_txid(&sealed.ciphertext, &sealed.salt);
    let opened = strangecoin_core::mempool::encrypted::open_sealed(&sealed, &key)
        .unwrap_or_else(|err| panic!("open failed: {err}"));
    strangecoin_core::consensus::verify_transaction(&opened)
        .unwrap_or_else(|err| panic!("post-decrypt verify failed: {err}"));
    let _ = opened;
    facade
        .apply_tx(Transaction::Sealed(sealed.clone()))
        .expect("sealed envelope admitted after SCIP-5 activation");
    assert_eq!(facade.sealed_len(), 1);

    // The mining path can select the envelope but cannot see its payload.
    let pending = facade.sealed_pending(10);
    assert!(matches!(pending[0], Transaction::Sealed(_)));
    assert_eq!(facade.sealed_len(), 1, "selection is read-only");

    let inclusion = tip(&facade) + 1;
    craft_block_at(&facade, vec![Transaction::Sealed(sealed)], inclusion);
    assert_eq!(tip(&facade), inclusion);
    assert_eq!(facade.sealed_len(), 0, "included envelope leaves the pool");

    craft_block_at(&facade, vec![], inclusion + 1);
    let before = facade
        .tip_receipts()
        .into_iter()
        .find(|r| r.txid == id)
        .map(|r| r.status);
    assert_ne!(
        before,
        Some(TxStatus::Success),
        "payload must not execute before N confirmations"
    );

    let sender_before = facade.get_balance(&dev_account_address(0).unwrap());
    let receiver_before = facade.get_balance(&dev_account_address(1).unwrap());
    craft_block_at(&facade, vec![], inclusion + CONFIRMATIONS);
    let receipt = facade
        .tip_receipts()
        .into_iter()
        .find(|r| r.txid == id)
        .expect("receipt keyed by sealed txid after reveal");
    assert_eq!(receipt.status, TxStatus::Success);
    assert_eq!(receipt.block_height, inclusion + CONFIRMATIONS);
    let sender_after = facade.get_balance(&dev_account_address(0).unwrap());
    assert!(
        sender_after < sender_before.saturating_sub(100),
        "revealed transfer debits the sender and pays the bid fee"
    );
    assert_eq!(
        facade.get_balance(&dev_account_address(1).unwrap()),
        receiver_before + 100,
        "revealed transfer credits the receiver"
    );
}

#[test]
fn replay_and_salt_reuse_are_rejected_and_bad_ciphertext_is_honest() {
    let facade = setup();
    let key = holder_key();
    let sealed = seal_transaction(&signed_transfer(1), &key, [9u8; 32]).unwrap();
    let id = sealed_txid(&sealed.ciphertext, &sealed.salt);

    facade
        .apply_tx(Transaction::Sealed(sealed.clone()))
        .unwrap();
    assert!(facade
        .apply_tx(Transaction::Sealed(sealed.clone()))
        .is_err());

    let salt_twin = seal_transaction(&signed_transfer(2), &key, [9u8; 32]).unwrap();
    assert!(matches!(
        validate_salt_uniqueness(Some(&sealed), &salt_twin),
        Err(EnvelopeError::SaltReuse)
    ));
    assert!(facade.apply_tx(Transaction::Sealed(salt_twin)).is_err());

    // Same valid plaintext sealed under a different holder key: admission
    // succeeds, reveal fails, receipt is honest SealedInvalid.
    let bad = seal_transaction(&signed_transfer(3), &derive_key(&[1u8; 32]), [11u8; 32]).unwrap();
    let bad_id = sealed_txid(&bad.ciphertext, &bad.salt);
    facade.apply_tx(Transaction::Sealed(bad.clone())).unwrap();
    let balance_before = facade.get_balance(&dev_account_address(0).unwrap());
    let inclusion = tip(&facade) + 1;
    craft_block_at(&facade, vec![Transaction::Sealed(bad)], inclusion);
    craft_block_at(&facade, vec![], inclusion + 1);
    craft_block_at(&facade, vec![], inclusion + CONFIRMATIONS);
    let receipt = facade
        .tip_receipts()
        .into_iter()
        .find(|r| r.txid == bad_id)
        .expect("failed reveal still produces a receipt");
    assert_eq!(receipt.status, TxStatus::SealedInvalid);
    assert_ne!(receipt.status, TxStatus::Success);
    assert_eq!(
        facade.get_balance(&dev_account_address(0).unwrap()),
        balance_before,
        "invalid reveal must not move funds"
    );

    // Canonical-chain replay of an included sealed txid is rejected by the
    // O(1) index, even after the pool entry was consumed.
    assert!(facade.apply_tx(Transaction::Sealed(sealed)).is_err());
    assert_ne!(id, bad_id);
}
